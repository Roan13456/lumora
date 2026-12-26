//! Client for the OpenRGB SDK server, which already supports most desktop
//! hardware (motherboards, RAM, GPUs, coolers, fans, strips, keyboards, mice)
//! and several laptops.
//!
//! Speaks protocol 5; newer servers talk down to it. Protocol reference:
//! OpenRGB Documentation/OpenRGBSDK.md
use lumora_core::plugin::{EventSink, Plugin, PluginEvent, Result};
use lumora_core::{Device, DeviceKind, Layout, Rgb, Zone, device::clean_id, proto::OpenRgbConfig};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const PROTOCOL: u32 = 5;
const MAX_PACKET: u32 = 8 * 1024 * 1024;
const COUNT: u32 = 0;
const DATA: u32 = 1;
const VERSION: u32 = 40;
const CLIENT_NAME: u32 = 50;
const LIST_UPDATED: u32 = 100;
const UPDATE_LEDS: u32 = 1050;
const CUSTOM_MODE: u32 = 1100;
const UPDATE_MODE: u32 = 1101;

/// Process id of an OpenRGB started by us, 0 if none. For honest memory totals.
pub static HELPER_PID: AtomicU32 = AtomicU32::new(0);

struct Conn {
    stream: TcpStream,
    replies: Receiver<(u32, Vec<u8>)>,
    alive: Arc<AtomicBool>,
    version: u32,
}

/// How to put colors on a controller.
enum Method {
    PerLed,
    /// Only one color for the whole device, stored in its "Static" mode.
    ModeColor { index: u32, head: Vec<u8>, count: u16 },
}

struct Controller {
    index: u32,
    leds: usize,
    method: Method,
    ready: bool,
}

pub struct OpenRgb {
    cfg: OpenRgbConfig,
    conn: Option<Conn>,
    controllers: HashMap<String, Controller>,
    child: Option<Child>,
    retries: u32,
    /// Devices of the server we stopped to save memory.
    parked: Option<Vec<Device>>,
    known: Vec<Device>,
    events: Option<EventSink>,
}

impl OpenRgb {
    pub fn new(cfg: OpenRgbConfig) -> Self {
        OpenRgb { cfg, conn: None, controllers: HashMap::new(), child: None, retries: 0, parked: None, known: vec![], events: None }
    }

    fn connect(&mut self, events: &EventSink) -> io::Result<()> {
        let addr = (self.cfg.host.as_str(), self.cfg.port).to_socket_addrs()?.next().ok_or(io::ErrorKind::NotFound)?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(800))?;
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut rx = stream.try_clone()?;
        let (tx, replies) = channel();
        let alive = Arc::new(AtomicBool::new(true));
        let (flag, events) = (alive.clone(), events.clone());
        std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
            while let Ok((id, body)) = read_packet(&mut rx) {
                match id {
                    LIST_UPDATED => events(PluginEvent::DevicesChanged),
                    COUNT | DATA | VERSION => {
                        if tx.send((id, body)).is_err() {
                            return;
                        }
                    }
                    _ => {} // acknowledgements, progress, names
                }
            }
            // Dropped by the server (not by us): look again.
            if flag.swap(false, Ordering::Relaxed) {
                events(PluginEvent::DevicesChanged);
            }
        })?;
        let mut c = Conn { stream, replies, alive, version: 0 };
        c.send(0, VERSION, &PROTOCOL.to_le_bytes())?;
        // Protocol 0 servers do not answer this.
        if let Ok(b) = c.reply(VERSION, Duration::from_secs(1)) {
            c.version = le32(&b, 0).min(PROTOCOL);
        }
        c.send(0, CLIENT_NAME, b"Lumora\0")?;
        self.conn = Some(c);
        self.retries = 0;
        self.parked = None;
        Ok(())
    }

    fn launch(&mut self) {
        if self.cfg.launch.is_empty() || self.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
            return;
        }
        let mut cmd = Command::new(&self.cfg.launch);
        cmd.args(["--server", "--noautoconnect", "--server-host", "127.0.0.1", "--server-port"])
            .arg(self.cfg.port.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        match cmd.spawn() {
            Ok(c) => {
                HELPER_PID.store(c.id(), Ordering::Relaxed);
                self.child = Some(c);
            }
            Err(e) => eprintln!("cannot start OpenRGB: {e}"),
        }
    }

    /// At boot OpenRGB may start after us. Try a few more times, then stop;
    /// there is no endless polling. "Rescan" starts over.
    fn retry_later(&mut self, events: &EventSink) {
        const DELAYS: [u64; 6] = [1, 2, 4, 10, 30, 60];
        if let Some(&s) = DELAYS.get(self.retries as usize) {
            self.retries += 1;
            let events = events.clone();
            let _ = std::thread::Builder::new().stack_size(64 * 1024).spawn(move || {
                std::thread::sleep(Duration::from_secs(s));
                events(PluginEvent::DevicesChanged);
            });
        }
    }

    fn enumerate(&mut self) -> Result<Vec<Device>> {
        let c = self.conn.as_mut().ok_or("not connected")?;
        let wait = Duration::from_secs(3);
        c.send(0, COUNT, &[]).map_err(|e| e.to_string())?;
        let n = le32(&c.reply(COUNT, wait)?, 0).min(256);
        self.controllers.clear();
        let mut out: Vec<Device> = vec![];
        for index in 0..n {
            let body = if c.version == 0 { vec![] } else { c.version.to_le_bytes().to_vec() };
            c.send(index, DATA, &body).map_err(|e| e.to_string())?;
            let data = c.reply(DATA, wait)?;
            let Some((mut dev, ctl)) = parse_controller(&data, c.version, index) else {
                eprintln!("openrgb: cannot read controller {index}");
                continue;
            };
            let Some(ctl) = ctl else { continue };
            // Two identical RAM sticks need two ids.
            let base = dev.id.clone();
            let mut i = 2;
            while self.controllers.contains_key(&dev.id) {
                dev.id = format!("{base}-{i}");
                i += 1;
            }
            self.controllers.insert(dev.id.clone(), ctl);
            out.push(dev);
        }
        Ok(out)
    }
}

impl Plugin for OpenRgb {
    fn id(&self) -> &str {
        "openrgb"
    }

    fn detect(&mut self, events: &EventSink) -> Result<Vec<Device>> {
        self.events = Some(events.clone());
        if self.conn.as_ref().is_none_or(|c| !c.alive.load(Ordering::Relaxed)) {
            self.conn = None;
            self.controllers.clear();
            if self.connect(events).is_err() {
                self.launch();
                self.retry_later(events);
                // While our own server restarts, its devices stay listed.
                return Ok(self.parked.clone().unwrap_or_default());
            }
        }
        let r = self.enumerate();
        match &r {
            Ok(devices) => self.known.clone_from(devices),
            Err(_) => self.conn = None,
        }
        r
    }

    fn idle(&mut self) {
        if self.child.is_some() && self.conn.is_some() && self.cfg.stop_when_idle && !self.known.is_empty() {
            self.conn = None;
            self.stop_child();
            self.parked = Some(self.known.clone());
        }
    }

    fn write(&mut self, id: &str, colors: &[Rgb]) -> Result<()> {
        if self.conn.is_none() && self.parked.is_some() {
            // Accept the colors for now; once the server is back, `detect` runs
            // and the engine sends the then-current colors.
            if self.child.is_none() {
                self.launch();
                self.retries = 0;
                if let Some(e) = self.events.clone() {
                    self.retry_later(&e);
                }
            }
            return Ok(());
        }
        let c = self.conn.as_mut().ok_or("OpenRGB is not connected")?;
        let ctl = self.controllers.get_mut(id).ok_or("unknown device")?;
        let r = match &ctl.method {
            Method::PerLed => {
                let mode = if ctl.ready { Ok(()) } else { c.send(ctl.index, CUSTOM_MODE, &[]) };
                let mut b = Vec::with_capacity(6 + ctl.leds * 4);
                b.extend((6 + ctl.leds as u32 * 4).to_le_bytes());
                b.extend((ctl.leds as u16).to_le_bytes());
                for i in 0..ctl.leds {
                    let c = colors.get(i).copied().unwrap_or_default();
                    b.extend([c.0, c.1, c.2, 0]);
                }
                mode.and_then(|_| c.send(ctl.index, UPDATE_LEDS, &b))
            }
            Method::ModeColor { index, head, count } => {
                let color = colors.first().copied().unwrap_or_default();
                let mut b = vec![0; 4];
                b.extend(index.to_le_bytes());
                b.extend(head);
                b.extend(count.to_le_bytes());
                (0..*count).for_each(|_| b.extend([color.0, color.1, color.2, 0]));
                let len = b.len() as u32;
                b[..4].copy_from_slice(&len.to_le_bytes());
                c.send(ctl.index, UPDATE_MODE, &b)
            }
        };
        ctl.ready = r.is_ok();
        r.map_err(|e| format!("OpenRGB: {e}"))
    }

    fn resume(&mut self) {
        self.controllers.values_mut().for_each(|c| c.ready = false);
    }
}

impl OpenRgb {
    fn stop_child(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
            HELPER_PID.store(0, Ordering::Relaxed);
        }
    }
}

impl Drop for OpenRgb {
    fn drop(&mut self) {
        self.conn = None;
        self.stop_child();
    }
}

impl Conn {
    fn send(&mut self, dev: u32, id: u32, body: &[u8]) -> io::Result<()> {
        let mut p = Vec::with_capacity(16 + body.len());
        p.extend(b"ORGB");
        for v in [dev, id, body.len() as u32] {
            p.extend(v.to_le_bytes());
        }
        p.extend(body);
        self.stream.write_all(&p)
    }
    fn reply(&mut self, want: u32, wait: Duration) -> Result<Vec<u8>> {
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.replies.recv_timeout(left) {
                Ok((id, b)) if id == want && (id == DATA || b.len() >= 4) => return Ok(b),
                Ok(_) => {}
                Err(_) => return Err("OpenRGB did not answer".into()),
            }
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Relaxed);
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

fn le32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}

fn read_packet(r: &mut impl Read) -> io::Result<(u32, Vec<u8>)> {
    let mut h = [0; 16];
    r.read_exact(&mut h)?;
    let size = le32(&h, 12);
    if &h[..4] != b"ORGB" || size > MAX_PACKET {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut b = vec![0; size as usize];
    r.read_exact(&mut b)?;
    Ok((le32(&h, 8), b))
}

/// Bounds-checked reader; the server is another program, so nothing is trusted.
struct Cur<'a>(&'a [u8]);
impl<'a> Cur<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.bytes(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }
    fn str(&mut self) -> Option<String> {
        let n = self.u16()? as usize;
        let b = self.bytes(n)?;
        Some(String::from_utf8_lossy(b).trim_end_matches('\0').to_string())
    }
}

/// `None`: malformed. `(device, None)`: nothing we can control on it.
fn parse_controller(data: &[u8], ver: u32, index: u32) -> Option<(Device, Option<Controller>)> {
    let mut c = Cur(data);
    c.u32()?; // total size
    let kind = match c.u32()? {
        0 => DeviceKind::Motherboard,
        1 => DeviceKind::Ram,
        2 => DeviceKind::Gpu,
        3 => DeviceKind::Cooler,
        4 => DeviceKind::Strip,
        5 => DeviceKind::Keyboard,
        6 => DeviceKind::Mouse,
        _ => DeviceKind::Other,
    };
    let name = c.str()?;
    for _ in 0..if ver >= 1 { 5 } else { 4 } {
        c.str()?; // vendor, description, version, serial, location
    }

    let modes = c.u16()?;
    c.u32()?; // active mode
    let (mut direct, mut per_led, mut fixed) = (false, false, None);
    for i in 0..modes {
        let start = c.0;
        let mode = c.str()?;
        // value, flags, speed min/max, [brightness min/max], colors min/max, speed, [brightness], direction
        c.bytes(4 * if ver >= 3 { 11 } else { 8 })?;
        let color_mode = c.u32()?;
        let head = start[..start.len() - c.0.len()].to_vec();
        let count = c.u16()?;
        c.bytes(count as usize * 4)?;
        match (mode.as_str(), color_mode) {
            ("Direct", 1) => direct = true,
            ("Custom" | "Static", 1) => per_led = true,
            ("Static", 2) if count > 0 => fixed = Some(Method::ModeColor { index: i as u32, head, count }),
            _ => {}
        }
    }

    let mut zones = vec![];
    for _ in 0..c.u16()? {
        let name = c.str()?;
        c.bytes(12)?; // type, min, max
        let leds = c.u32()? as usize;
        let matrix = c.u16()? as usize;
        let mut m = Cur(c.bytes(matrix)?);
        let mut layout = Layout::Line;
        if let (Some(h), Some(w)) = (m.u32(), m.u32()) {
            let map: Vec<i32> = std::iter::from_fn(|| m.u32()).map(|v| v as i32).collect();
            if w > 0 && (w as usize).checked_mul(h as usize) == Some(map.len()) {
                layout = Layout::Matrix { width: w as usize, height: h as usize, map };
            }
        }
        if ver >= 4 {
            for _ in 0..c.u16()? {
                c.str()?;
                c.bytes(12)?;
            }
        }
        if ver >= 5 {
            c.u32()?;
        }
        // Zones without LEDs are ARGB headers whose size was not set in OpenRGB.
        if leds > 0 {
            zones.push(Zone { layout, ..Zone::line(name, leds) });
        }
    }
    let leds = c.u16()? as usize;

    // SMBus devices take many milliseconds per update.
    let slow = matches!(kind, DeviceKind::Ram | DeviceKind::Gpu | DeviceKind::Motherboard);
    let max_fps = match (direct, slow) {
        (true, false) => 30,
        (true, true) => 10,
        // Other modes may be saved to the controller's flash, so never animate them.
        (false, _) => 0,
    };
    let method = if (direct || per_led) && leds > 0 { Some(Method::PerLed) } else { fixed };
    if zones.is_empty() && method.is_some() {
        zones.push(Zone::line("All", 1));
    }
    let dev = Device { id: clean_id(&name), name, kind, zones, max_fps };
    let ok = dev.validate().is_ok();
    Some((dev, method.filter(|_| ok).map(|method| Controller { index, leds, method, ready: false })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncated_data_never_panics() {
        let mut b = vec![0u8; 4];
        b.extend(5u32.to_le_bytes());
        for s in ["Kbd", "v", "d", "1", "s", "l"] {
            b.extend((s.len() as u16 + 1).to_le_bytes());
            b.extend(s.as_bytes());
            b.push(0);
        }
        b.extend(1u16.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend(7u16.to_le_bytes());
        b.extend(b"Direct\0");
        b.extend([0; 44]);
        b.extend(1u32.to_le_bytes());
        b.extend(0u16.to_le_bytes());
        b.extend(1u16.to_le_bytes()); // one zone
        b.extend(2u16.to_le_bytes());
        b.extend(b"z\0");
        b.extend([0; 12]);
        b.extend(3u32.to_le_bytes());
        b.extend([0; 2 + 2 + 4]);
        b.extend(3u16.to_le_bytes());
        let (d, c) = parse_controller(&b, 5, 0).unwrap();
        assert_eq!((d.id.as_str(), d.zones[0].leds, d.max_fps), ("kbd", 3, 30));
        assert!(c.is_some());
        for n in 0..b.len() {
            let _ = parse_controller(&b[..n], 5, 0);
        }
    }
}
