//! Tray icon, sleep/wake notifications and clean shutdown.
#[cfg(unix)]
mod linux;
#[cfg(windows)]
mod windows;
#[cfg(unix)]
pub use linux::*;
#[cfg(windows)]
pub use self::windows::*;

use crate::engine::Event;
use lumora_core::{Rgb, proto::Request};
use std::sync::mpsc::{Sender, channel};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiState {
    pub on: bool,
    pub profiles: Vec<String>,
    pub current: Option<String>,
}

fn request(tx: &Sender<Event>, r: Request) {
    let _ = tx.send(Event::Request(r, channel().0)); // the reply is not needed
}

/// Starts the settings window, which is a separate program that ends when closed.
fn open_gui() {
    let name = if cfg!(windows) { "lumora-gui.exe" } else { "lumora-gui" };
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(name))).filter(|p| p.exists());
    match std::process::Command::new(beside.unwrap_or_else(|| name.into())).spawn() {
        Ok(mut child) => drop(std::thread::Builder::new().stack_size(32 * 1024).spawn(move || child.wait())),
        Err(e) => eprintln!("cannot open the settings window: {e}"),
    }
}

/// A color wheel, as (color, alpha) pixels.
fn icon(size: usize) -> Vec<(Rgb, u8)> {
    let half = size as f32 / 2.0;
    (0..size * size)
        .map(|i| {
            let (x, y) = ((i % size) as f32 + 0.5 - half, (i / size) as f32 + 0.5 - half);
            let r = x.hypot(y) / half;
            let alpha = ((0.97 - r) * half).clamp(0.0, 1.0) * ((r - 0.42) * half).clamp(0.0, 1.0);
            (Rgb::hsv(y.atan2(x) / std::f32::consts::TAU, 0.85, 1.0), (alpha * 255.0) as u8)
        })
        .collect()
}
