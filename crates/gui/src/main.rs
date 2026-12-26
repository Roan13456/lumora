//! lumora-gui - the settings window. It only talks to the service, holds no
//! state of its own and ends completely when closed.
#![cfg_attr(windows, windows_subsystem = "windows")]

use eframe::egui::{self, Color32, RichText, Sense, Ui, vec2};
use lumora_core::proto::{Config, DeviceEntry, Frame, Request, Status};
use lumora_core::{Direction, EffectSpec, Layout, Mode, Rgb, ipc::Client};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
mod setup;

const PREVIEW: Duration = Duration::from_millis(66);
const REFRESH: Duration = Duration::from_secs(2);

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("lumora")
            .with_inner_size([940.0, 640.0])
            .with_min_inner_size([720.0, 480.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Lumora",
        options,
        Box::new(|cc| {
            style(&cc.egui_ctx);
            #[allow(unused_mut)]
            let mut app = App::new();
            #[cfg(target_os = "linux")]
            if std::env::args().any(|a| a == "--setup") {
                app.setup.start(&cc.egui_ctx);
            }
            Ok(Box::new(app))
        }),
    )
}

fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.slider_width = 220.0;
        s.visuals.panel_fill = Color32::from_rgb(20, 21, 26);
        s.visuals.selection.bg_fill = Color32::from_rgb(58, 84, 180);
        s.visuals.weak_text_color = Some(Color32::from_rgb(160, 163, 175));
        s.visuals.selection.stroke.color = Color32::WHITE;
    });
}

#[derive(PartialEq)]
enum Page {
    Lights,
    Settings,
}

struct App {
    client: Option<Client>,
    status: Option<Status>,
    devices: Vec<DeviceEntry>,
    profiles: Vec<String>,
    config: Config,
    frame: Frame,
    target: String,
    page: Page,
    error: String,
    new_profile: String,
    launch: Option<String>,
    ask_strobe: bool,
    ask_keys: Option<Mode>,
    next_refresh: Instant,
    #[cfg(target_os = "linux")]
    setup: setup::Setup,
}

impl App {
    fn new() -> Self {
        let mut a = App {
            client: None,
            status: None,
            devices: vec![],
            profiles: vec![],
            config: Config::default(),
            frame: Frame::default(),
            target: "*".into(),
            page: Page::Lights,
            error: String::new(),
            new_profile: String::new(),
            launch: None,
            ask_strobe: false,
            ask_keys: None,
            next_refresh: Instant::now(),
            #[cfg(target_os = "linux")]
            setup: setup::Setup::new(),
        };
        a.refresh();
        a
    }

    fn get<T: serde::de::DeserializeOwned>(&mut self, r: Request) -> Option<T> {
        if self.client.is_none() {
            self.client = Client::connect().ok();
        }
        match self.client.as_mut()?.call(&r) {
            Ok(resp) => match resp.parse() {
                Ok(v) => Some(v),
                Err(e) => {
                    self.error = e;
                    None
                }
            },
            Err(_) => {
                self.client = None;
                self.status = None;
                None
            }
        }
    }

    fn send(&mut self, r: Request) -> bool {
        self.error.clear();
        let ok = self.get::<()>(r).is_some();
        self.refresh();
        ok
    }

    fn refresh(&mut self) {
        self.next_refresh = Instant::now() + REFRESH;
        self.status = self.get(Request::Status);
        if self.status.is_some() {
            self.devices = self.get(Request::Devices).unwrap_or_default();
            self.profiles = self.get(Request::Profiles).unwrap_or_default();
            self.config = self.get(Request::GetConfig).unwrap_or_default();
        }
    }

    /// The effect the selected target shows, looking up through its parents.
    fn effect(&self) -> Option<EffectSpec> {
        let e = &self.status.as_ref()?.scene.effects;
        let parent = self.target.split('/').next().unwrap_or("*");
        e.get(&self.target).or_else(|| e.get(parent)).or_else(|| e.get("*")).cloned()
    }

    fn apply(&mut self, effect: EffectSpec) {
        self.send(Request::Set { target: self.target.clone(), effect });
    }

    fn pick_mode(&mut self, mode: Mode) {
        if mode == Mode::Strobe && !self.config.allow_strobe {
            self.ask_strobe = true;
        } else if mode.needs_keys() && !self.config.allow_key_input {
            self.ask_keys = Some(mode);
        } else {
            let speed = self.effect().map_or(50, |e| e.speed);
            self.apply(EffectSpec { speed, ..EffectSpec::new(mode) });
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        if Instant::now() >= self.next_refresh {
            self.refresh();
        }
        // Repaint for the preview only while someone can see something move.
        let moving = self.status.as_ref().is_some_and(|s| s.fps > 0);
        let focused = ui.ctx().input(|i| i.focused);
        ui.ctx().request_repaint_after(if moving && focused { PREVIEW } else { REFRESH });
        if self.status.is_none() {
            self.offline(ui);
            return;
        }
        if self.page == Page::Lights {
            self.frame = self.get(Request::Frame).unwrap_or_default();
        }
        egui::Panel::top("top").show(ui, |ui| self.header(ui));
        egui::Panel::left("devices").default_size(240.0).show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                self.messages(ui);
                match self.page {
                    Page::Lights => self.lights(ui),
                    Page::Settings => self.settings(ui),
                }
            });
        });
        self.dialogs(ui);
    }
}

impl App {
    fn offline(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(180.0);
            ui.heading("The Lumora service is not running");
            ui.label("It runs in the background and controls the lights.");
            ui.add_space(8.0);
            if ui.button("Start it").clicked() {
                let name = if cfg!(windows) { "lumorad.exe" } else { "lumorad" };
                let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(name)));
                let path = beside.filter(|p| p.exists()).unwrap_or_else(|| name.into());
                self.error = std::process::Command::new(path).spawn().err().map_or(String::new(), |e| e.to_string());
                self.next_refresh = Instant::now() + Duration::from_millis(700);
                ui.ctx().request_repaint_after(Duration::from_millis(750));
            }
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        });
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.heading("Lumora");
            ui.add_space(12.0);
            let status = self.status.clone().unwrap();
            let mut on = status.scene.on;
            if ui.checkbox(&mut on, "Lights on").changed() {
                self.send(Request::Power { on });
            }
            ui.add_space(12.0);
            let mut chosen = None;
            egui::ComboBox::from_id_salt("profile")
                .selected_text(status.profile.as_deref().unwrap_or("Profiles"))
                .show_ui(ui, |ui| {
                    for p in &self.profiles {
                        if ui.selectable_label(status.profile.as_ref() == Some(p), p).clicked() {
                            chosen = Some(Request::LoadProfile { name: p.clone() });
                        }
                    }
                    if self.profiles.is_empty() {
                        ui.weak("No saved profiles yet");
                    }
                });
            if let Some(p) = &status.profile
                && ui.button("Delete").on_hover_text(format!("Delete the profile '{p}'")).clicked()
            {
                chosen = Some(Request::DeleteProfile { name: p.clone() });
            }
            if let Some(r) = chosen {
                self.send(r);
            }
            ui.add(egui::TextEdit::singleline(&mut self.new_profile).hint_text("New profile name").desired_width(130.0));
            let name = self.new_profile.trim().to_string();
            if ui.add_enabled(!name.is_empty(), egui::Button::new("Save")).clicked()
                && self.send(Request::SaveProfile { name })
            {
                self.new_profile.clear();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let open = self.page == Page::Settings;
                if ui.selectable_label(open, "Settings").clicked() {
                    self.page = if open { Page::Lights } else { Page::Settings };
                }
            });
        });
        ui.add_space(4.0);
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        let scene = self.status.as_ref().map(|s| s.scene.clone()).unwrap_or_default();
        let mut pick = None;
        let mut row = |ui: &mut Ui, id: String, text: RichText, current: &str| {
            let text = if id != "*" && scene.effects.contains_key(&id) { text.strong() } else { text };
            let r = ui.add_sized([ui.available_width(), 26.0], egui::Button::selectable(current == id, text));
            if r.clicked() {
                pick = Some(id);
            }
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            row(ui, "*".into(), RichText::new("All devices (synced)"), &self.target);
            for d in &self.devices {
                ui.separator();
                row(ui, d.device.id.clone(), RichText::new(&d.device.name), &self.target);
                let selected = self.target.split('/').next() == Some(&d.device.id);
                if selected && d.device.zones.len() > 1 {
                    for (i, z) in d.device.zones.iter().enumerate() {
                        row(ui, format!("{}/{i}", d.device.id), RichText::new(&z.name).small(), &self.target);
                    }
                }
            }
            if self.devices.is_empty() {
                ui.add_space(8.0);
                ui.label("No devices found.");
                ui.weak("For desktop parts, start OpenRGB's SDK server or set its program in Settings.");
            }
            ui.add_space(8.0);
            if ui.button("Look for devices again").clicked() {
                self.send(Request::Rescan);
            }
        });
        if let Some(t) = pick {
            self.target = t;
            self.page = Page::Lights;
        }
    }

    fn messages(&mut self, ui: &mut Ui) {
        #[cfg(target_os = "linux")]
        if self.setup.show(ui) {
            // Finished: look for the keyboard again and retry the key effects.
            self.send(Request::Rescan);
        }
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        for w in &self.status.as_ref().unwrap().warnings {
            ui.colored_label(ui.visuals().warn_fg_color, w);
        }
    }

    fn lights(&mut self, ui: &mut Ui) {
        self.preview(ui);
        ui.add_space(4.0);
        let current = self.effect();
        let scene = &self.status.as_ref().unwrap().scene;

        let mut level = scene.brightness.get(&self.target).copied().unwrap_or(100);
        let overridden = self.target != "*" && scene.effects.contains_key(&self.target);
        ui.horizontal(|ui| {
            ui.label("Brightness");
            if ui.add(egui::Slider::new(&mut level, 0..=100).suffix("%")).changed() {
                self.send(Request::Brightness { target: self.target.clone(), value: level });
            }
            if overridden && ui.button("Follow the other devices again").clicked() {
                self.send(Request::Clear { target: self.target.clone() });
            }
        });
        if let Some(e) = &current {
            self.options(ui, e.clone());
        } else {
            ui.weak("Pick a mode to take control of these lights. Until then Lumora leaves them as they are.");
        }
        let shown = self.devices.iter().map(|d| &d.device);
        let mut shown = shown.filter(|d| self.target == "*" || self.target.split('/').next() == Some(d.id.as_str()));
        if let Some(d) = shown.find(|d| d.kind == lumora_core::DeviceKind::Keyboard && d.led_count() == 1) {
            ui.weak(format!(
                "{} has a single light for all keys, so every effect changes the whole keyboard at once.",
                d.name
            ));
        }
        ui.separator();
        let mut group = "";
        let mut pick = None;
        for m in Mode::ALL {
            if m.group() == group {
                continue;
            }
            group = m.group();
            ui.label(RichText::new(group).strong());
            ui.horizontal_wrapped(|ui| {
                for m in Mode::ALL.iter().filter(|m| m.group() == group) {
                    let on = current.as_ref().is_some_and(|e| e.mode == *m);
                    if ui.add(egui::Button::new(m.label()).selected(on)).clicked() {
                        pick = Some(*m);
                    }
                }
            });
        }
        if let Some(m) = pick {
            self.pick_mode(m);
        }
    }

    fn options(&mut self, ui: &mut Ui, mut e: EffectSpec) {
        let before = e.clone();
        if e.mode != Mode::ScreenMatch {
            ui.horizontal_wrapped(|ui| {
                ui.label("Colors");
                let mut colors = if e.colors.is_empty() { e.mode.default_colors().to_vec() } else { e.colors.clone() };
                let shown = colors.clone();
                if colors.is_empty() {
                    ui.weak("built-in");
                }
                for c in &mut colors {
                    let mut rgb = [c.0, c.1, c.2];
                    ui.color_edit_button_srgb(&mut rgb);
                    *c = Rgb(rgb[0], rgb[1], rgb[2]);
                }
                if colors.len() < 8 && ui.button("+").on_hover_text("Add a color").clicked() {
                    colors.push(Rgb(255, 0, 80));
                }
                if colors.len() > 1 && ui.button("-").on_hover_text("Remove the last color").clicked() {
                    colors.pop();
                }
                if colors != shown {
                    e.colors = colors;
                }
                if !e.colors.is_empty() && e.mode != Mode::Static && ui.button("Reset").clicked() {
                    e.colors.clear();
                }
            });
        }
        let timed = !matches!(
            e.mode,
            Mode::Static | Mode::Heatmap | Mode::Music | Mode::ScreenMatch | Mode::CpuTemperature | Mode::GpuTemperature
        );
        if timed {
            ui.horizontal(|ui| {
                ui.label("Speed");
                ui.add(egui::Slider::new(&mut e.speed, 0..=100));
            });
        }
        if e.mode.has_direction() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Direction");
                for d in Direction::ALL {
                    ui.selectable_value(&mut e.direction, d, d.label());
                }
            });
        }
        if e != before {
            self.apply(e);
        }
    }

    /// Draws the LEDs as the service last sent them to the hardware.
    fn preview(&self, ui: &mut Ui) {
        let dev = self.target.split('/').next().unwrap_or("*");
        for d in self.devices.iter().filter(|d| dev == "*" || d.device.id == dev) {
            let colors = self.frame.get(&d.device.id).map(Vec::as_slice).unwrap_or_default();
            if dev == "*" {
                ui.small(&d.device.name);
            }
            let mut first = 0;
            // Single-LED zones (zone keyboards) share one row.
            let row = d.device.zones.iter().all(|z| z.leds == 1);
            let rows = |z: &lumora_core::Zone| match z.layout {
                Layout::Matrix { height, .. } => height as f32 * 16.0,
                Layout::Line => 16.0,
            };
            let height = if row { 26.0 } else { d.device.zones.iter().map(|z| rows(z) + 3.0).sum() };
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().min(560.0), height), Sense::hover());
            let mut top = rect.top();
            for z in &d.device.zones {
                let h = if row { height } else { rows(z) };
                for (i, l) in z.geometry().iter().enumerate() {
                    let c = colors.get(first + i).copied().unwrap_or(Rgb(35, 36, 42));
                    let (cy, hh) = match z.layout {
                        Layout::Matrix { height: n, .. } => (top + l.y * h, h / n as f32 / 2.0),
                        Layout::Line => (top + h / 2.0, h / 2.0),
                    };
                    let half = vec2((l.half_w * rect.width()).min(if row { f32::MAX } else { 14.0 }) - 1.0, hh - 1.0);
                    let r = egui::Rect::from_center_size(egui::pos2(rect.left() + l.x * rect.width(), cy), half * 2.0);
                    ui.painter().rect_filled(r, 3.0, Color32::from_rgb(c.0.max(18), c.1.max(18), c.2.max(22)));
                }
                first += z.leds;
                if !row {
                    top += h + 3.0;
                }
            }
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        let mut c = self.config.clone();
        ui.heading("Settings");
        ui.checkbox(&mut c.allow_key_input, "Allow key-reactive modes");
        ui.weak("Key ripple, key fade and the heatmap must see which keys you press. Lumora only uses their position, \
                 keeps it in memory and never saves or sends it.");
        let mut strobe = c.allow_strobe;
        if ui.checkbox(&mut strobe, "Allow strobe").changed() {
            if strobe {
                self.ask_strobe = true;
            } else {
                c.allow_strobe = false;
            }
        }
        ui.separator();
        ui.label(RichText::new("OpenRGB").strong());
        ui.weak("OpenRGB supports most desktop hardware. Lumora connects to its SDK server on this computer.");
        ui.horizontal(|ui| {
            ui.label("Start this program when needed");
            // Own buffer, because the settings are re-read every two seconds.
            let text = self.launch.get_or_insert_with(|| c.openrgb.launch.clone());
            let edit = ui.add(egui::TextEdit::singleline(text).hint_text("path to openrgb"));
            if edit.lost_focus() {
                c.openrgb.launch = text.trim().to_string();
                self.launch = None;
            }
        });
        ui.checkbox(&mut c.openrgb.stop_when_idle, "Stop it again while the lights are static (saves about 30 MB)");
        ui.weak("Turn this off if a device falls back to its own colors after a while.");
        if c != self.config {
            self.send(Request::SetConfig { config: c });
        }
        ui.separator();
        let s = self.status.as_ref().unwrap();
        let mb = |kb: u64| kb as f32 / 1024.0;
        ui.label(format!(
            "Service {}: {:.1} MB{}, {} frames per second",
            s.version,
            mb(s.memory_kb),
            if s.helper_memory_kb > 0 { format!(" + {:.1} MB for OpenRGB", mb(s.helper_memory_kb)) } else { String::new() },
            s.fps
        ));
        ui.weak("Lumora works offline. It has no telemetry, no accounts and does not check for updates.");
    }

    fn dialogs(&mut self, ui: &mut Ui) {
        if self.ask_strobe {
            let mut answer = None;
            egui::Modal::new(egui::Id::new("strobe")).show(ui.ctx(), |ui| {
                ui.set_max_width(400.0);
                ui.heading("Flashing lights");
                ui.label("Strobe can trigger seizures in people with photosensitive epilepsy, including people who \
                          never had one before. Do not use it when others can see it without warning them. \
                          Lumora limits it to 3 flashes per second.");
                ui.horizontal(|ui| {
                    if ui.button("Keep it off").clicked() {
                        answer = Some(false);
                    }
                    if ui.button("I understand, allow strobe").clicked() {
                        answer = Some(true);
                    }
                });
            });
            if let Some(yes) = answer {
                self.ask_strobe = false;
                if yes {
                    self.send(Request::SetConfig { config: Config { allow_strobe: true, ..self.config.clone() } });
                }
            }
        }
        if let Some(mode) = self.ask_keys {
            let mut answer = None;
            egui::Modal::new(egui::Id::new("keys")).show(ui.ctx(), |ui| {
                ui.set_max_width(400.0);
                ui.heading("Let Lumora see key presses?");
                ui.label("This mode reacts to the keys you press. Lumora uses only their position, keeps it in memory \
                          and never saves or sends it. You can turn this off in Settings.");
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        answer = Some(false);
                    }
                    if ui.button("Allow").clicked() {
                        answer = Some(true);
                    }
                });
            });
            if let Some(yes) = answer {
                self.ask_keys = None;
                if yes && self.send(Request::SetConfig { config: Config { allow_key_input: true, ..self.config.clone() } }) {
                    self.pick_mode(mode);
                }
            }
        }
    }
}
