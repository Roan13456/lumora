//! Key presses through Raw Input. Only runs after the user turned key input on.
//! Only positions of presses go to the engine; no text, no log, no file.
use super::{Event, StopFn};
use std::sync::mpsc::{Sender, channel};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

pub fn start(tx: Sender<Event>) -> Result<StopFn, String> {
    let (ready, wait) = channel();
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None,
            );
            let result = window.and_then(|hwnd| {
                let dev = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 6, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
                RegisterRawInputDevices(&[dev], size_of::<RAWINPUTDEVICE>() as u32)
            });
            let failed = result.is_err();
            let _ = ready.send(result.map(|_| GetCurrentThreadId()).map_err(|e| e.to_string()));
            if failed {
                return;
            }
            let mut down = [false; 256];
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                if msg.message == WM_INPUT {
                    let mut raw = RAWINPUT::default();
                    let mut size = size_of::<RAWINPUT>() as u32;
                    let got = GetRawInputData(
                        HRAWINPUT(msg.lParam.0 as _), RID_INPUT, Some(&mut raw as *mut _ as _), &mut size,
                        size_of::<RAWINPUTHEADER>() as u32,
                    );
                    if got != u32::MAX && raw.header.dwType == RIM_TYPEKEYBOARD.0 {
                        let k = raw.data.keyboard;
                        let code = scancode_to_evdev(k.MakeCode, k.Flags & 2 != 0) as usize & 255;
                        let pressed = k.Flags & 1 == 0;
                        let first = pressed && !down[code];
                        down[code] = pressed;
                        if first
                            && let Some((x, y)) = lumora_core::keys::position(code as u16)
                            && tx.send(Event::Key(x, y)).is_err()
                        {
                            return;
                        }
                    }
                }
                DispatchMessageW(&msg);
            }
        })
        .map_err(|e| e.to_string())?;
    let thread = wait.recv().map_err(|e| e.to_string())??;
    Ok(Box::new(move || unsafe {
        let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0));
    }))
}

/// Same numbers, except for the extended keys.
fn scancode_to_evdev(code: u16, extended: bool) -> u16 {
    if !extended {
        return code;
    }
    match code {
        0x1c => 96,
        0x1d => 97,
        0x38 => 100,
        0x48 => 103,
        0x4b => 105,
        0x4d => 106,
        0x50 => 108,
        0x5b => 125,
        _ => 0,
    }
}
