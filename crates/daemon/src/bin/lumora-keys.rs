//! lumora-keys - lets Lumora react to key presses without letting it, or any
//! other program of the user, see what is typed.
//!
//! systemd starts one per connection to /run/lumora-keys.sock, as a throwaway
//! user that may only read input devices, and it ends with the connection.
//! For each key press it writes one byte: 0 = left, 1 = middle, 2 = right third
//! of the keyboard. Which key it was never leaves this program.
#[cfg(target_os = "linux")]
#[path = "../inputs/evdev.rs"]
mod evdev;

#[cfg(target_os = "linux")]
fn main() {
    use std::io::Write;
    let Ok(files) = evdev::open() else {
        eprintln!("cannot read any keyboard");
        std::process::exit(1);
    };
    let mut out = std::io::stdout();
    evdev::run(files, 0, |x, _| {
        let third = (x * 3.0).clamp(0.0, 2.0) as u8;
        out.write_all(&[third]).and_then(|_| out.flush()).is_ok()
    });
}

#[cfg(not(target_os = "linux"))]
fn main() {}
