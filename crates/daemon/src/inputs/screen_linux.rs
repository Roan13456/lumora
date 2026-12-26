//! Average screen colors on X11. Only nine one-pixel-high rows are fetched, so
//! even a 4K screen costs very little.
use super::{Event, StopFn};
use lumora_core::Rgb;
use lumora_core::effects::{SCREEN_H, SCREEN_W};
use std::sync::mpsc::Sender;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, ImageFormat};

pub fn start(tx: Sender<Event>) -> Result<StopFn, String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return Err("screen color match does not work on Wayland yet; log in with an X11 session to use it".into());
    }
    let (conn, screen) = x11rb::connect(None).map_err(|e| format!("cannot read the screen: {e}"))?;
    super::spawn(move |stop| {
        let mut last = vec![];
        while !stop.wait(Duration::from_millis(100)) {
            let Some(grid) = capture(&conn, screen) else {
                let _ = tx.send(Event::InputFailed("screen", "reading the screen failed".into()));
                return;
            };
            if grid != last {
                last.clone_from(&grid);
                if tx.send(Event::Screen(grid)).is_err() {
                    return;
                }
            }
        }
    })
}

fn capture(conn: &impl Connection, screen: usize) -> Option<Vec<Rgb>> {
    let root = conn.setup().roots[screen].root;
    let g = conn.get_geometry(root).ok()?.reply().ok()?;
    // Send all requests first, then collect: one round trip instead of nine.
    let rows: Vec<_> = (0..SCREEN_H)
        .map(|r| {
            let y = (g.height as usize * (2 * r + 1) / (2 * SCREEN_H)) as i16;
            conn.get_image(ImageFormat::Z_PIXMAP, root, 0, y, g.width, 1, !0).ok()
        })
        .collect::<Option<_>>()?;
    let mut out = Vec::with_capacity(SCREEN_W * SCREEN_H);
    for row in rows {
        let data = row.reply().ok()?.data;
        let pixels = data.len() / 4; // 24-bit color is sent as B G R x
        for c in 0..SCREEN_W {
            let range = c * pixels / SCREEN_W..(c + 1) * pixels / SCREEN_W;
            let (mut sum, mut n) = ([0u32; 3], 0);
            for p in range.step_by(4) {
                (0..3).for_each(|i| sum[i] += data[p * 4 + i] as u32);
                n += 1;
            }
            let avg = |i: usize| (sum[i] / n.max(1)) as u8;
            out.push(Rgb(avg(2), avg(1), avg(0)));
        }
    }
    Some(out)
}
