//! Key presses for the key-reactive modes. Only runs after the user turned key
//! input on. Only positions go to the engine; no text, no log, no file.
//!
//! If this user may not read the keyboard (the normal case), the presses come
//! from the `lumora-keys` system helper, which tells only the third of the
//! keyboard: left, middle or right.
#[path = "evdev.rs"]
mod evdev;

use super::{Event, StopFn};
use evdev::OpenError;
use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::Sender;

const HELPER: &str = "/run/lumora-keys.sock";

pub fn start(tx: Sender<Event>) -> Result<StopFn, String> {
    match evdev::open() {
        Ok(files) => {
            let (mut stop, stopped) = UnixStream::pair().map_err(|e| e.to_string())?;
            spawn(move || evdev::run(files, stopped.as_raw_fd(), |x, y| tx.send(Event::Key(x, y)).is_ok()))?;
            Ok(Box::new(move || drop(stop.write_all(b"x"))))
        }
        Err(OpenError::NoKeyboard) => Err("no keyboard found".into()),
        Err(OpenError::Denied) => from_helper(tx),
    }
}

fn from_helper(tx: Sender<Event>) -> Result<StopFn, String> {
    let path = std::env::var("LUMORA_KEYS_SOCKET").unwrap_or_else(|_| HELPER.into());
    let mut conn = UnixStream::connect(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => "key effects are not set up yet; use the \"Set up\" button in the Lumora window".into(),
        _ => format!("cannot reach the key helper: {e}"),
    })?;
    let stop = conn.try_clone().map_err(|e| e.to_string())?;
    spawn(move || {
        let mut buf = [0u8; 32];
        while let Ok(n @ 1..) = conn.read(&mut buf) {
            for third in &buf[..n] {
                let x = ((*third).min(2) as f32 + 0.5) / 3.0;
                if tx.send(Event::Key(x, 0.5)).is_err() {
                    return;
                }
            }
        }
    })?;
    Ok(Box::new(move || drop(stop.shutdown(Shutdown::Both))))
}

fn spawn(body: impl FnOnce() + Send + 'static) -> Result<(), String> {
    std::thread::Builder::new().stack_size(128 * 1024).spawn(body).map(drop).map_err(|e| e.to_string())
}
