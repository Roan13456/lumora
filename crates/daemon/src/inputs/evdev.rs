//! Reads key presses from the kernel. Used by the service itself when it may,
//! and by the small `lumora-keys` helper.
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};

const EV_KEY: u16 = 1;

pub enum OpenError {
    Denied,
    NoKeyboard,
}

/// Real keyboards have the letters A and Z; power buttons and mice do not.
fn is_keyboard(event: &str) -> bool {
    let caps = std::fs::read_to_string(format!("/sys/class/input/{event}/device/capabilities/key")).unwrap_or_default();
    let low = caps.split_whitespace().last().and_then(|w| u64::from_str_radix(w, 16).ok()).unwrap_or(0);
    low >> 30 & 1 == 1 && low >> 44 & 1 == 1
}

pub fn open() -> Result<Vec<File>, OpenError> {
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
    match (files.is_empty(), denied) {
        (false, _) => Ok(files),
        (_, true) => Err(OpenError::Denied),
        _ => Err(OpenError::NoKeyboard),
    }
}

/// Calls `press` with the position of each pressed key until it returns false
/// or something happens on `stop` (data or hang-up).
pub fn run(mut files: Vec<File>, stop: RawFd, mut press: impl FnMut(f32, f32) -> bool) {
    loop {
        let mut fds: Vec<libc::pollfd> = std::iter::once(stop)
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
        for (i, _) in fds[1..].iter().enumerate().filter(|(_, p)| p.revents != 0) {
            let mut buf = [0u8; size_of::<libc::input_event>() * 32];
            let Ok(len @ 1..) = files[i].read(&mut buf) else {
                gone.push(i);
                continue;
            };
            for ev in buf[..len].chunks_exact(size_of::<libc::input_event>()) {
                let ev = &ev[size_of::<libc::timeval>()..];
                let kind = u16::from_ne_bytes([ev[0], ev[1]]);
                let code = u16::from_ne_bytes([ev[2], ev[3]]);
                let value = i32::from_ne_bytes([ev[4], ev[5], ev[6], ev[7]]);
                if kind == EV_KEY
                    && value == 1
                    && let Some((x, y)) = lumora_core::keys::position(code)
                    && !press(x, y)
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
}
