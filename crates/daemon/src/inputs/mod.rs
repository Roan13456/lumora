//! Live inputs for the reactive modes. Each one runs only while a mode that
//! needs it is showing, and reports to the engine only when values change.
mod audio;
mod gpu;
#[cfg_attr(windows, path = "keys_windows.rs")]
#[cfg_attr(unix, path = "keys_linux.rs")]
mod keys;
#[cfg_attr(windows, path = "screen_windows.rs")]
#[cfg_attr(unix, path = "screen_linux.rs")]
mod screen;
mod temps;

use crate::engine::Event;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Ends an input when called.
type StopFn = Box<dyn FnOnce() + Send>;

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Wanted {
    pub keys: bool,
    pub audio: bool,
    pub screen: bool,
    pub cpu: bool,
    pub gpu: bool,
}

pub struct Workers {
    tx: Sender<Event>,
    now: Wanted,
    keys: Option<StopFn>,
    audio: Option<StopFn>,
    screen: Option<StopFn>,
    temps: Option<StopFn>,
}

impl Workers {
    pub fn new(tx: Sender<Event>) -> Self {
        Workers { tx, now: Wanted::default(), keys: None, audio: None, screen: None, temps: None }
    }

    /// Returns the names of inputs that were started or stopped.
    pub fn set(&mut self, want: Wanted) -> Vec<&'static str> {
        let mut changed = vec![];
        let tx = &self.tx;
        let mut apply = |name, slot: &mut Option<StopFn>, same: bool, on: bool, start: &dyn Fn() -> Result<StopFn, String>| {
            if same {
                return;
            }
            changed.push(name);
            if let Some(stop) = slot.take() {
                stop();
            }
            if on {
                match start() {
                    Ok(s) => *slot = Some(s),
                    Err(e) => drop(tx.send(Event::InputFailed(name, e))),
                }
            }
        };
        let old = self.now;
        apply("keys", &mut self.keys, old.keys == want.keys, want.keys, &|| keys::start(tx.clone()));
        apply("audio", &mut self.audio, old.audio == want.audio, want.audio, &|| audio::start(tx.clone()));
        apply("screen", &mut self.screen, old.screen == want.screen, want.screen, &|| screen::start(tx.clone()));
        let temps = |w: Wanted| (w.cpu, w.gpu);
        apply("temperature", &mut self.temps, temps(old) == temps(want), want.cpu || want.gpu, &|| {
            temps::start(tx.clone(), want.cpu, want.gpu)
        });
        self.now = want;
        changed
    }

    pub fn stop_all(&mut self) {
        self.set(Wanted::default());
    }
}

/// A sleep that can be cut short.
#[derive(Default)]
struct Stopper(Mutex<bool>, Condvar);
impl Stopper {
    /// True when it is time to end.
    fn wait(&self, d: Duration) -> bool {
        let g = self.0.lock().unwrap();
        *self.1.wait_timeout_while(g, d, |stop| !*stop).unwrap().0
    }
    fn stop(&self) {
        *self.0.lock().unwrap() = true;
        self.1.notify_all();
    }
}

/// Runs `body` on a small thread until the returned function is called.
fn spawn(body: impl FnOnce(&Stopper) + Send + 'static) -> Result<StopFn, String> {
    let s = Arc::new(Stopper::default());
    let inner = s.clone();
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || body(&inner))
        .map_err(|e| e.to_string())?;
    Ok(Box::new(move || s.stop()))
}
