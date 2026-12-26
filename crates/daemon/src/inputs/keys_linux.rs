//! Key presses from evdev. Only runs after the user turned key input on.
//! Only positions of presses go to the engine; no text, no log, no file.
use super::{Event, StopFn};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::Sender;

const EV_KEY: u16 = 1;

/// Real keyboards have the letters A and Z; power buttons and mice do not.
fn is_keyboard(event: &str) -> bool {
    let caps = std::fs::read_to_string(format!("/sys/class/input/{event}/device/capabilities/key")).unwrap_or_default();
    let low = caps.split_whitespace().last().and_then(|w| u64::from_str_radix(w, 16).ok()).unwrap_or(0);
    low >> 30 & 1 == 1 && low >> 44 & 1 == 1
}

pub fn start(tx: Sender<Event>) -> Result<StopFn, String> {
    let mut files = vec![];
    let mut denied = false;
    for e in std::fs::read_dir("/dev/input").into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("event") && is_keyboard(&name) {
            match File::open(e.path()) {
                Ok(f) => files.push(f),
                Err(_) => denied = true,
            }
        }
    }
    if files.is_empty() {
        return Err(if denied {
            "no permission to see key presses; see 'Key-reactive modes' in the README".into()
        } else {
            "no keyboard found".into()
        });
    }
    let (mut stop, stopped) = UnixStream::pair().map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(move || {
            loop {
                let mut fds: Vec<libc::pollfd> = std::iter::once(stopped.as_raw_fd())
                    .chain(files.iter().map(|f| f.as_raw_fd()))
                    .map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 })
                    .collect();
                // SAFETY: `fds` is a valid array for the whole call.
                let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, -1) };
                if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                if n < 0 || fds[0].revents != 0 {
                    return;
                }
                let mut gone = vec![];
                for (i, p) in fds[1..].iter().enumerate().filter(|(_, p)| p.revents != 0) {
                    let mut buf = [0u8; size_of::<libc::input_event>() * 32];
                    let Ok(len @ 1..) = files[i].read(&mut buf) else {
                        gone.push(i);
                        continue;
                    };
                    let _ = p;
                    for ev in buf[..len].chunks_exact(size_of::<libc::input_event>()) {
                        let ev = &ev[size_of::<libc::timeval>()..];
                        let kind = u16::from_ne_bytes([ev[0], ev[1]]);
                        let code = u16::from_ne_bytes([ev[2], ev[3]]);
                        let value = i32::from_ne_bytes([ev[4], ev[5], ev[6], ev[7]]);
                        if kind == EV_KEY
                            && value == 1
                            && let Some((x, y)) = lumora_core::keys::position(code)
                            && tx.send(Event::Key(x, y)).is_err()
                        {
                            return;
                        }
                    }
                }
                // Unplugged keyboards would make poll return forever.
                for i in gone.into_iter().rev() {
                    files.remove(i);
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Box::new(move || drop(stop.write_all(b"x"))))
}
