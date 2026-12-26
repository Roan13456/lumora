//! The heart of the service: one thread that sleeps until something happens
//! or the next animation frame is due.
use crate::{inputs, platform, store};
use lumora_core::plugin::{EventSink, Plugin, PluginEvent};
use lumora_core::proto::{Config, DeviceEntry, Frame, Request, Response, Scene, Status};
use lumora_core::{Device, EffectSpec, Led, Mode, Rgb, effects, effects::Inputs};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

pub enum Event {
    Request(Request, Sender<Response>),
    Plugin(String, PluginEvent),
    Key(f32, f32),
    Bands([f32; effects::BANDS]),
    Screen(Vec<Rgb>),
    Temps { cpu: Option<f32>, gpu: Option<f32> },
    /// An input is unavailable: (input, reason).
    InputFailed(&'static str, String),
    Resumed,
    Quit,
}

/// After a change, wait this long before saving, so dragging a slider is one write.
const SAVE_DELAY: Duration = Duration::from_secs(3);
/// Some controllers reset a moment after wake-up, so colors are sent twice.
const RESUME_REPEAT: Duration = Duration::from_secs(4);
/// Lights unchanged for this long: plugins may shut down helper programs.
const IDLE_AFTER: Duration = Duration::from_secs(20);
const MAX_FPS: f32 = 30.0;

struct Slot {
    plugin: usize,
    device: Device,
    leds: Vec<Vec<Led>>,
    /// What the hardware shows now; empty = unknown.
    shown: Vec<Rgb>,
    last_write: Option<Instant>,
    due: Option<Instant>,
}

pub struct Engine {
    tx: Sender<Event>,
    ui: platform::Ui,
    config: Config,
    scene: Scene,
    profile: Option<String>,
    plugins: Vec<Box<dyn Plugin>>,
    slots: Vec<Slot>,
    inputs: Inputs,
    workers: inputs::Workers,
    warnings: BTreeMap<String, String>,
    epoch: Instant,
    save_at: Option<Instant>,
    resend_at: Option<Instant>,
    idle_at: Option<Instant>,
}

impl Engine {
    pub fn new(tx: Sender<Event>, ui: platform::Ui) -> Self {
        let config = store::load_config();
        Engine {
            workers: inputs::Workers::new(tx.clone()),
            plugins: lumora_plugins::builtin(&config),
            scene: store::load_scene(),
            tx,
            ui,
            config,
            profile: None,
            slots: vec![],
            inputs: Inputs::default(),
            warnings: BTreeMap::new(),
            epoch: Instant::now(),
            save_at: None,
            resend_at: None,
            idle_at: None,
        }
    }

    pub fn run(mut self, rx: Receiver<Event>) {
        for i in 0..self.plugins.len() {
            self.detect(i);
        }
        self.scene_changed(false);
        loop {
            let event = match self.next_wakeup() {
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
            };
            match event {
                Ok(e) => {
                    let mut next = Some(e);
                    // Handle everything queued before drawing once.
                    while let Some(e) = next {
                        if !self.handle(e) {
                            self.save_now();
                            return;
                        }
                        next = rx.try_recv().ok();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            if self.save_at.is_some_and(|t| t <= now) {
                self.save_now();
            }
            if self.resend_at.is_some_and(|t| t <= now) {
                self.resend_at = None;
                self.resend();
            }
            if self.idle_at.is_some_and(|t| t <= now) {
                self.idle_at = None;
                self.plugins.iter_mut().for_each(|p| p.idle());
            }
            self.draw(now);
        }
    }

    fn next_wakeup(&self) -> Option<Instant> {
        self.slots.iter().filter_map(|s| s.due).chain(self.save_at).chain(self.resend_at).chain(self.idle_at).min()
    }

    fn time(&self, at: Instant) -> f32 {
        at.duration_since(self.epoch).as_secs_f32()
    }

    // ---- events ------------------------------------------------------------

    fn handle(&mut self, e: Event) -> bool {
        match e {
            Event::Request(Request::Quit, reply) => {
                let _ = reply.send(Response::from_result(Ok(())));
                std::thread::sleep(Duration::from_millis(50)); // let the reply out
                return false;
            }
            Event::Quit => return false,
            Event::Request(r, reply) => drop(reply.send(self.request(r))),
            Event::Plugin(id, PluginEvent::DevicesChanged) => {
                if let Some(i) = self.plugins.iter().position(|p| p.id() == id) {
                    self.detect(i);
                    self.update_workers();
                }
            }
            Event::Key(x, y) => {
                let t = self.time(Instant::now());
                self.inputs.press(x, y, t);
                self.touch(|m| m.needs_keys());
            }
            Event::Bands(b) => {
                self.inputs.bands = b;
                self.touch(|m| m == Mode::Music);
            }
            Event::Screen(s) => {
                self.inputs.screen = s;
                self.touch(|m| m == Mode::ScreenMatch);
            }
            Event::Temps { cpu, gpu } => {
                (self.inputs.cpu_temp, self.inputs.gpu_temp) = (cpu, gpu);
                self.touch(|m| matches!(m, Mode::CpuTemperature | Mode::GpuTemperature));
            }
            Event::InputFailed(what, why) => drop(self.warnings.insert(what.into(), why)),
            Event::Resumed => {
                self.resend();
                self.resend_at = Some(Instant::now() + RESUME_REPEAT);
            }
        }
        true
    }

    fn request(&mut self, r: Request) -> Response {
        Response::from_result(match r {
            Request::Status => return Response::data(self.status()),
            Request::Devices => {
                let list = self.slots.iter().map(|s| DeviceEntry {
                    plugin: self.plugins[s.plugin].id().to_string(),
                    device: s.device.clone(),
                });
                return Response::data(list.collect::<Vec<_>>());
            }
            Request::Frame => {
                let f: Frame = self.slots.iter().map(|s| (s.device.id.clone(), s.shown.clone())).collect();
                return Response::data(f);
            }
            Request::Profiles => return Response::data(store::profiles()),
            Request::GetConfig => return Response::data(&self.config),
            Request::Set { target, mut effect } => self.check_target(&target).and_then(|_| {
                self.check_effect(&effect)?;
                effect.speed = effect.speed.min(100);
                effect.colors.truncate(16);
                if target == "*" {
                    self.scene.effects.clear(); // sync everything
                } else if !target.contains('/') {
                    let zones = format!("{target}/");
                    self.scene.effects.retain(|k, _| !k.starts_with(&zones));
                }
                self.scene.effects.insert(target, effect);
                self.scene.on = true;
                self.scene_changed(true);
                Ok(())
            }),
            Request::Clear { target } => {
                self.scene.effects.remove(&target);
                self.scene.brightness.remove(&target);
                self.scene_changed(true);
                Ok(())
            }
            Request::Brightness { target, value } => self.check_target(&target).map(|_| {
                self.scene.brightness.insert(target, value.min(100));
                self.scene_changed(true);
            }),
            Request::Power { on } => {
                self.scene.on = on;
                self.scene_changed(true);
                Ok(())
            }
            Request::SaveProfile { name } => store::save_profile(&name, &self.scene).map(|_| {
                self.profile = Some(name);
                self.update_ui();
            }),
            Request::LoadProfile { name } => store::load_profile(&name).and_then(|s| {
                s.effects.values().try_for_each(|e| self.check_effect(e))?;
                self.scene = s;
                self.scene_changed(true);
                self.profile = Some(name);
                self.update_ui();
                Ok(())
            }),
            Request::DeleteProfile { name } => store::delete_profile(&name).map(|_| {
                if self.profile.as_ref() == Some(&name) {
                    self.profile = None;
                }
                self.update_ui();
            }),
            Request::Rescan => {
                self.reload_plugins();
                Ok(())
            }
            Request::SetConfig { config } => store::save_config(&config).map(|_| {
                let plugins_changed =
                    config.openrgb != self.config.openrgb || config.disabled_plugins != self.config.disabled_plugins;
                self.config = config;
                if plugins_changed {
                    self.reload_plugins();
                } else {
                    self.scene_changed(false);
                }
            }),
            Request::Quit => Ok(()), // handled earlier
        })
    }

    fn check_target(&self, t: &str) -> Result<(), String> {
        let (dev, zone) = t.split_once('/').map_or((t, None), |(d, z)| (d, Some(z)));
        let known = dev == "*" && zone.is_none()
            || self.slots.iter().any(|s| {
                s.device.id == dev
                    && zone.is_none_or(|z| z.parse::<usize>().is_ok_and(|z| z < s.device.zones.len()))
            });
        if known { Ok(()) } else { Err(format!("unknown device or zone '{t}'")) }
    }

    fn check_effect(&self, e: &EffectSpec) -> Result<(), String> {
        if e.mode == Mode::Strobe && !self.config.allow_strobe {
            return Err("strobe is off: flashing lights can trigger seizures in people with photosensitive \
                        epilepsy. Allow it in the settings or with 'lumora config allow-strobe on'"
                .into());
        }
        if e.mode.needs_keys() && !self.config.allow_key_input {
            return Err("this mode has to see your key presses. Allow it in the settings or with \
                        'lumora config allow-key-input on'. Presses are kept in memory only"
                .into());
        }
        Ok(())
    }

    fn status(&self) -> Status {
        let active = self.slots.iter().filter(|s| s.due.is_some());
        let fps = active.map(|s| self.slot_fps(s)).fold(0.0, f32::max);
        let helper = lumora_plugins::openrgb::HELPER_PID.load(Ordering::Relaxed);
        Status {
            version: env!("CARGO_PKG_VERSION").into(),
            scene: self.scene.clone(),
            profile: self.profile.clone(),
            fps: fps as u32,
            memory_kb: platform::memory_kb(std::process::id()),
            helper_memory_kb: if helper == 0 { 0 } else { platform::memory_kb(helper) },
            warnings: self.warnings.values().cloned().collect(),
        }
    }

    // ---- devices -----------------------------------------------------------

    fn reload_plugins(&mut self) {
        self.slots.clear();
        self.warnings.clear();
        self.plugins.clear(); // drops connections first
        self.plugins = lumora_plugins::builtin(&self.config);
        for i in 0..self.plugins.len() {
            self.detect(i);
        }
        self.workers.stop_all(); // give failed inputs another chance
        self.scene_changed(false);
    }

    fn detect(&mut self, index: usize) {
        let id = self.plugins[index].id().to_string();
        let (tx, sender) = (self.tx.clone(), id.clone());
        let sink: EventSink = Arc::new(move |e| drop(tx.send(Event::Plugin(sender.clone(), e))));
        self.slots.retain(|s| s.plugin != index);
        self.warnings.remove(&id);
        match self.plugins[index].detect(&sink) {
            Ok(found) => {
                for device in found {
                    if let Err(e) = device.validate() {
                        self.warnings.insert(id.clone(), e);
                    } else if !self.slots.iter().any(|s| s.device.id == device.id) {
                        self.slots.push(Slot {
                            plugin: index,
                            leds: device.zones.iter().map(|z| z.geometry()).collect(),
                            device,
                            shown: vec![],
                            last_write: None,
                            due: Some(Instant::now()),
                        });
                    }
                }
            }
            Err(e) => drop(self.warnings.insert(id, e)),
        }
    }

    fn resend(&mut self) {
        self.plugins.iter_mut().for_each(|p| p.resume());
        for s in &mut self.slots {
            s.shown.clear();
            s.due = Some(Instant::now());
        }
    }

    // ---- scene -------------------------------------------------------------

    fn scene_changed(&mut self, by_user: bool) {
        if by_user {
            self.profile = None;
            self.save_at = Some(Instant::now() + SAVE_DELAY);
        }
        for s in &mut self.slots {
            s.due = Some(Instant::now());
        }
        self.update_workers();
        self.update_ui();
    }

    fn save_now(&mut self) {
        if self.save_at.take().is_some()
            && let Err(e) = store::save_scene(&self.scene)
        {
            self.warnings.insert("save".into(), e);
        }
    }

    fn update_ui(&mut self) {
        let state = platform::UiState { on: self.scene.on, profiles: store::profiles(), current: self.profile.clone() };
        self.ui.update(state);
    }

    fn zone_effect<'a>(scene: &'a Scene, dev: &str, zone: usize) -> Option<&'a EffectSpec> {
        let e = &scene.effects;
        e.get(&format!("{dev}/{zone}")).or_else(|| e.get(dev)).or_else(|| e.get("*"))
    }

    fn active_modes(&self) -> Vec<Mode> {
        let mut v = vec![];
        for s in self.slots.iter().filter(|_| self.scene.on) {
            v.extend((0..s.leds.len()).filter_map(|z| Self::zone_effect(&self.scene, &s.device.id, z)).map(|e| e.mode));
        }
        v
    }

    /// Starts the inputs that are in use and stops all others.
    fn update_workers(&mut self) {
        let modes = self.active_modes();
        let any = |f: fn(Mode) -> bool| modes.iter().any(|m| f(*m));
        let want = inputs::Wanted {
            keys: self.config.allow_key_input && any(Mode::needs_keys),
            audio: any(|m| m == Mode::Music),
            screen: any(|m| m == Mode::ScreenMatch),
            cpu: any(|m| m == Mode::CpuTemperature),
            gpu: any(|m| m == Mode::GpuTemperature),
        };
        if !want.keys {
            self.inputs.presses.clear();
            self.inputs.key_counts.clear();
        }
        for name in self.workers.set(want) {
            self.warnings.remove(name); // stopped or restarted: forget its old error
        }
    }

    /// New input arrived: redraw the devices that show it.
    fn touch(&mut self, uses: impl Fn(Mode) -> bool) {
        let now = Instant::now();
        for s in &mut self.slots {
            let shows = (0..s.leds.len())
                .any(|z| Self::zone_effect(&self.scene, &s.device.id, z).is_some_and(|e| uses(e.mode)));
            if shows && self.scene.on {
                let gap = Duration::from_secs_f32(1.0 / (s.device.max_fps.max(1) as f32).min(MAX_FPS));
                let earliest = s.last_write.map_or(now, |w| (w + gap).max(now));
                s.due = Some(s.due.map_or(earliest, |d| d.min(earliest)));
            }
        }
    }

    // ---- drawing -----------------------------------------------------------

    /// Frame rate the slot needs right now; 0 = nothing moves.
    fn slot_fps(&self, s: &Slot) -> f32 {
        if !self.scene.on {
            return 0.0;
        }
        let fps = (0..s.leds.len())
            .filter_map(|z| Self::zone_effect(&self.scene, &s.device.id, z))
            .filter(|e| effects::is_moving(e, &self.inputs))
            .map(|e| e.mode.fps())
            .fold(0.0, f32::max);
        fps.min(s.device.max_fps as f32).min(MAX_FPS)
    }

    fn draw(&mut self, now: Instant) {
        if self.slots.iter().all(|s| s.due.is_none_or(|d| d > now)) {
            return;
        }
        // f32 seconds lose precision after a day or so; start over long before that.
        if self.time(now) > 36_000.0 {
            self.epoch = now;
            self.inputs.presses.clear();
        }
        let t = self.time(now);
        self.inputs.expire(t);
        let mut zone_out = vec![];
        for i in 0..self.slots.len() {
            let s = &self.slots[i];
            if s.due.is_none_or(|d| d > now) {
                continue;
            }
            let id = &s.device.id;
            let level = |k: &str| self.scene.brightness.get(k).map_or(1.0, |b| *b as f32 / 100.0);
            let base = level("*") * level(id);
            let mut frame = Vec::with_capacity(s.device.led_count());
            let mut used = !self.scene.on;
            for (z, leds) in s.leds.iter().enumerate() {
                match Self::zone_effect(&self.scene, id, z).filter(|_| self.scene.on) {
                    None => frame.extend(leds.iter().map(|_| Rgb::BLACK)),
                    Some(e) => {
                        used = true;
                        let fallback;
                        let blocked = self.check_effect(e).is_err();
                        let e = if blocked || (s.device.max_fps == 0 && e.mode != Mode::Static) {
                            // Cannot animate this one: show the effect's main color.
                            let c = e.colors.first().or(e.mode.default_colors().first());
                            fallback = EffectSpec::solid(c.copied().unwrap_or(Rgb::WHITE));
                            &fallback
                        } else {
                            e
                        };
                        effects::render(e, t, leds, &self.inputs, &mut zone_out);
                        let k = base * level(&format!("{id}/{z}"));
                        frame.extend(zone_out.iter().map(|c| c.scale(k)));
                    }
                }
            }
            let fps = self.slot_fps(s);
            let s = &mut self.slots[i];
            // Frames land on a common grid, so synced devices stay in step.
            s.due = (fps > 0.0).then(|| {
                let n = (t * fps + 0.01).floor() + 1.0;
                self.epoch + Duration::from_secs_f32(n / fps)
            });
            // Without any effect the device keeps whatever it was showing.
            if used && s.shown != frame {
                s.last_write = Some(now);
                self.idle_at = Some(now + IDLE_AFTER);
                match self.plugins[s.plugin].write(&s.device.id, &frame) {
                    Ok(()) => {
                        s.shown = frame;
                        self.warnings.remove(&s.device.id);
                    }
                    Err(e) => {
                        // Do not hammer broken hardware; the next change or rescan tries again.
                        s.due = None;
                        self.warnings.insert(s.device.id.clone(), format!("{}: {e}", s.device.name));
                    }
                }
            }
        }
    }
}

