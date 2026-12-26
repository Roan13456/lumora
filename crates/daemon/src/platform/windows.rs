//! One hidden window handles the tray icon, wake-up and log-off messages.
use super::{UiState, icon, open_gui, request};
use crate::engine::Event;
use lumora_core::proto::Request;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const TRAY: u32 = WM_APP + 1;
const OPEN: usize = 1;
const POWER: usize = 2;
const QUIT: usize = 3;
const PROFILE: usize = 100;

struct Shared {
    tx: Sender<Event>,
    state: Arc<Mutex<UiState>>,
    tray: bool,
    taskbar_created: u32,
}
static SHARED: OnceLock<Shared> = OnceLock::new();

pub struct Ui(Arc<Mutex<UiState>>);
impl Ui {
    pub fn update(&mut self, s: UiState) {
        *self.0.lock().unwrap() = s; // the menu is built when it is opened
    }
}

pub fn init() {}

pub fn start(tx: Sender<Event>, tray: bool) -> Ui {
    let state = Arc::new(Mutex::new(UiState::default()));
    let ui = Ui(state.clone());
    let (ready, wait) = channel();
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || unsafe {
        // Explorer sends this message after a crash; icons must then be added again.
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SHARED.set(Shared { tx, state, tray, taskbar_created });
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: w!("LumoraService"),
            ..Default::default()
        };
        RegisterClassW(&class);
        // A normal hidden window, because message-only windows get no broadcasts.
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0), class.lpszClassName, w!("Lumora"), WINDOW_STYLE(0), 0, 0, 0, 0, None, None,
            Some(instance.into()), None,
        );
        if let Ok(hwnd) = hwnd
            && tray
        {
            tray_icon(hwnd, NIM_ADD);
        }
        let _ = ready.send(());
        let mut msg = MSG::default();
        while hwnd.is_ok() && GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            DispatchMessageW(&msg);
        }
    });
    let _ = wait.recv();
    ui
}

unsafe fn tray_icon(hwnd: HWND, action: NOTIFY_ICON_MESSAGE) {
    let px = icon(32);
    let bgra: Vec<u8> = px.iter().flat_map(|(c, a)| [c.2, c.1, c.0, *a]).collect();
    let mask = [0u8; 32 * 4];
    unsafe {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: CreateIcon(None, 32, 32, 1, 32, mask.as_ptr(), bgra.as_ptr()).unwrap_or_default(),
            ..Default::default()
        };
        for (d, s) in data.szTip.iter_mut().zip("Lumora".encode_utf16()) {
            *d = s;
        }
        let _ = Shell_NotifyIconW(action, &data);
        let _ = DestroyIcon(data.hIcon); // the shell keeps its own copy
    }
}

unsafe fn show_menu(hwnd: HWND, shared: &Shared) {
    let state = shared.state.lock().unwrap().clone();
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, MF_STRING, OPEN, w!("Open Lumora"));
        let _ = AppendMenuW(menu, MF_STRING | check(state.on), POWER, w!("Lights on"));
        if !state.profiles.is_empty()
            && let Ok(sub) = CreatePopupMenu()
        {
            for (i, p) in state.profiles.iter().enumerate() {
                let current = check(state.current.as_ref() == Some(p));
                let _ = AppendMenuW(sub, MF_STRING | current, PROFILE + i, &HSTRING::from(p));
            }
            let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Profiles"));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, QUIT, w!("Quit"));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let _ = SetForegroundWindow(hwnd); // or the menu would stay open
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, at.x, at.y, None, hwnd, None).0 as usize;
        let _ = DestroyMenu(menu);
        match picked {
            OPEN => open_gui(),
            POWER => request(&shared.tx, Request::Power { on: !state.on }),
            QUIT => {
                tray_icon(hwnd, NIM_DELETE);
                let _ = shared.tx.send(Event::Quit);
            }
            i if i >= PROFILE => {
                if let Some(name) = state.profiles.get(i - PROFILE) {
                    request(&shared.tx, Request::LoadProfile { name: name.clone() });
                }
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let Some(shared) = SHARED.get() else { return DefWindowProcW(hwnd, msg, w, l) };
        match msg {
            TRAY => match l.0 as u32 {
                WM_LBUTTONUP => open_gui(),
                WM_RBUTTONUP => show_menu(hwnd, shared),
                _ => {}
            },
            WM_POWERBROADCAST => {
                if w.0 as u32 == PBT_APMRESUMEAUTOMATIC {
                    let _ = shared.tx.send(Event::Resumed);
                }
                return LRESULT(1);
            }
            WM_ENDSESSION => {
                if w.0 != 0 {
                    let _ = shared.tx.send(Event::Quit);
                    // Windows ends the process soon after this returns: let the save finish.
                    std::thread::sleep(std::time::Duration::from_millis(400));
                }
            }
            m if m == shared.taskbar_created && shared.tray => tray_icon(hwnd, NIM_ADD),
            _ => return DefWindowProcW(hwnd, msg, w, l),
        }
        LRESULT(0)
    }
}

pub fn memory_kb(pid: u32) -> u64 {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let mut c = PROCESS_MEMORY_COUNTERS::default();
        let _ = K32GetProcessMemoryInfo(h, &mut c, size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
        let _ = CloseHandle(h);
        c.WorkingSetSize as u64 / 1024
    }
}
