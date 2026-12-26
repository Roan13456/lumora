//! Average colors of the main screen. Windows shrinks the picture to 64x36
//! before it is copied, so little data is moved.
use super::{Event, StopFn};
use lumora_core::Rgb;
use lumora_core::effects::{SCREEN_H, SCREEN_W};
use std::sync::mpsc::Sender;
use std::time::Duration;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

const K: usize = 4;
const W: usize = SCREEN_W * K;
const H: usize = SCREEN_H * K;

pub fn start(tx: Sender<Event>) -> Result<StopFn, String> {
    super::spawn(move |stop| unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, W as i32, H as i32);
        let old = SelectObject(mem, bmp.into());
        SetStretchBltMode(mem, COLORONCOLOR);
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: W as i32,
            biHeight: -(H as i32), // top row first
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let mut px = vec![[0u8; 4]; W * H];
        let mut last = vec![];
        while !stop.wait(Duration::from_millis(100)) {
            let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            // Fails while the screen is locked or a UAC prompt is open: keep the old colors.
            if !StretchBlt(mem, 0, 0, W as i32, H as i32, Some(screen), 0, 0, w, h, SRCCOPY).as_bool()
                || GetDIBits(mem, bmp, 0, H as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS) == 0
            {
                continue;
            }
            let grid: Vec<Rgb> = (0..SCREEN_W * SCREEN_H)
                .map(|i| {
                    let (cx, cy) = (i % SCREEN_W * K, i / SCREEN_W * K);
                    let mut sum = [0u32; 3];
                    for p in (0..K * K).map(|j| px[(cy + j / K) * W + cx + j % K]) {
                        (0..3).for_each(|c| sum[c] += p[c] as u32);
                    }
                    let avg = |c: usize| (sum[c] / (K * K) as u32) as u8;
                    Rgb(avg(2), avg(1), avg(0))
                })
                .collect();
            if grid != last {
                last.clone_from(&grid);
                if tx.send(Event::Screen(grid)).is_err() {
                    break;
                }
            }
        }
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
    })
}
