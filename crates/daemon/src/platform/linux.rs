use super::{UiState, icon, open_gui, request};
use crate::engine::Event;
use futures_util::StreamExt;
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, Submenu};
use lumora_core::proto::Request;
use std::sync::mpsc::Sender;
use std::thread;

pub struct Ui(Option<Handle<Tray>>);

impl Ui {
    pub fn update(&mut self, s: UiState) {
        if let Some(h) = &self.0 {
            h.update(|t| t.state = s);
        }
    }
}

fn signals() -> libc::sigset_t {
    // SAFETY: plain libc calls on a local set.
    unsafe {
        let mut set = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        set
    }
}

pub fn init() {
    // SAFETY: called before any other thread exists. SIGPIPE is already ignored by Rust.
    unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &signals(), std::ptr::null_mut()) };
    // Each thread would otherwise get its own malloc arena; two are plenty here.
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2)
    };
}

pub fn start(tx: Sender<Event>, tray: bool) -> Ui {
    let quit = tx.clone();
    let _ = thread::Builder::new().stack_size(32 * 1024).spawn(move || {
        let mut sig = 0;
        // SAFETY: the signals are blocked in every thread, see `init`.
        unsafe { libc::sigwait(&signals(), &mut sig) };
        let _ = quit.send(Event::Quit);
    });
    let wake = tx.clone();
    let _ = thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        // Its own small runtime: the tray library runs a separate one.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
        if let Err(e) = runtime.map_err(zbus::Error::from).and_then(|r| r.block_on(watch_sleep(wake))) {
            eprintln!("cannot watch for wake-up: {e}");
        }
    });
    let handle = tray.then(|| Tray { tx, state: UiState::default() }.assume_sni_available(true).spawn());
    Ui(handle.and_then(|r| r.inspect_err(|e| eprintln!("no tray icon: {e}")).ok()))
}

async fn watch_sleep(tx: Sender<Event>) -> zbus::Result<()> {
    let bus = zbus::Connection::system().await?;
    let login = zbus::Proxy::new(
        &bus,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await?;
    let mut signals = login.receive_signal("PrepareForSleep").await?;
    while let Some(m) = signals.next().await {
        // true = about to sleep, false = woke up
        if m.body().deserialize::<bool>().is_ok_and(|sleeping| !sleeping) && tx.send(Event::Resumed).is_err() {
            break;
        }
    }
    Ok(())
}

pub fn memory_kb(pid: u32) -> u64 {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"));
    line.and_then(|l| l.trim().trim_end_matches(" kB").parse().ok()).unwrap_or(0)
}

pub struct Tray {
    tx: Sender<Event>,
    state: UiState,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "lumora".into()
    }
    fn title(&self) -> String {
        "Lumora".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let data = icon(32).into_iter().flat_map(|(c, a)| [a, c.0, c.1, c.2]).collect();
        vec![ksni::Icon { width: 32, height: 32, data }]
    }
    fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
        open_gui();
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let profile = |name: &String| {
            let n = name.clone();
            CheckmarkItem {
                label: name.clone(),
                checked: self.state.current.as_ref() == Some(name),
                activate: Box::new(move |t: &mut Self, _| request(&t.tx, Request::LoadProfile { name: n.clone() })),
                ..Default::default()
            }
            .into()
        };
        vec![
            StandardItem { label: "Open Lumora".into(), activate: Box::new(|_, _| open_gui()), ..Default::default() }.into(),
            CheckmarkItem {
                label: "Lights on".into(),
                checked: self.state.on,
                activate: Box::new(|t: &mut Self, _| request(&t.tx, Request::Power { on: !t.state.on })),
                ..Default::default()
            }
            .into(),
            Submenu {
                label: "Profiles".into(),
                enabled: !self.state.profiles.is_empty(),
                submenu: self.state.profiles.iter().map(profile).collect(),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|t: &mut Self, _| drop(t.tx.send(Event::Quit))),
                ..Default::default()
            }
            .into(),
        ]
    }
}
