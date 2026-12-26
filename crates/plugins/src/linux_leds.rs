//! Multicolor LEDs from the Linux kernel (`/sys/class/leds/*/multi_intensity`).
//!
//! This is how tuxedo-drivers and its forks expose Clevo keyboards and light
//! bars, and how several mainline laptop drivers work, so none of them needs
//! code of its own here.
use lumora_core::plugin::{EventSink, Plugin, Result};
use lumora_core::{Device, DeviceKind, Layout, Rgb, Zone, device::clean_id};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

struct Channel {
    dir: PathBuf,
    /// Position of red, green and blue in the file.
    order: [usize; 3],
    channels: usize,
    /// Value that means "full" for one color.
    range: u32,
    max_brightness: String,
    intensity: Option<File>,
    last: Option<Rgb>,
}

pub struct LinuxLeds {
    root: PathBuf,
    devices: HashMap<String, Vec<Channel>>,
}

impl LinuxLeds {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        LinuxLeds { root: root.into(), devices: HashMap::new() }
    }
}

fn read(p: &Path) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

/// "rgb:kbd_backlight_2" -> ("rgb:kbd_backlight", 2). The kernel adds these
/// suffixes when a driver registers several LEDs with one name.
fn split_index(name: &str) -> (&str, u32) {
    if let Some((base, n)) = name.rsplit_once('_')
        && let Ok(n) = n.parse()
    {
        return (base, n);
    }
    (name, 0)
}

fn open_channel(dir: PathBuf) -> Option<Channel> {
    let index = read(&dir.join("multi_index"))?;
    let names: Vec<&str> = index.split_whitespace().collect();
    let pos = |c| names.iter().position(|n| *n == c);
    let max: u32 = read(&dir.join("max_brightness"))?.parse().ok()?;
    Some(Channel {
        order: [pos("red")?, pos("green")?, pos("blue")?],
        channels: names.len(),
        // Drivers with few brightness steps still take 0..255 per color.
        range: max.max(255),
        max_brightness: max.to_string(),
        intensity: None,
        last: None,
        dir,
    })
}

impl Channel {
    fn write(&mut self, c: Rgb) -> std::io::Result<()> {
        if self.last == Some(c) {
            return Ok(());
        }
        if self.intensity.is_none() {
            self.intensity = Some(OpenOptions::new().write(true).open(self.dir.join("multi_intensity"))?);
            // Lumora dims by scaling colors, so the LED itself runs at full.
            fs::write(self.dir.join("brightness"), &self.max_brightness)?;
        }
        let mut v = vec![0u32; self.channels];
        for (slot, c) in self.order.iter().zip([c.0, c.1, c.2]) {
            v[*slot] = c as u32 * self.range / 255;
        }
        let text = v.iter().map(u32::to_string).collect::<Vec<_>>().join(" ") + "\n";
        self.intensity.as_ref().unwrap().write_all_at(text.as_bytes(), 0)?;
        self.last = Some(c);
        Ok(())
    }
}

impl Plugin for LinuxLeds {
    fn id(&self) -> &str {
        "linux-leds"
    }

    fn detect(&mut self, _: &EventSink) -> Result<Vec<Device>> {
        self.devices.clear();
        let mut groups: BTreeMap<String, Vec<(u32, Channel)>> = BTreeMap::new();
        for e in fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(c) = open_channel(e.path()) {
                let (base, n) = split_index(&name);
                groups.entry(base.to_string()).or_default().push((n, c));
            }
        }
        let mut found = vec![];
        for (base, mut leds) in groups {
            leds.sort_by_key(|l| l.0);
            let n = leds.len();
            let id = clean_id(&base);
            let (kind, name) = if base.contains("kbd") {
                (DeviceKind::Keyboard, "Laptop keyboard".to_string())
            } else if base.contains("lightbar") {
                (DeviceKind::LightBar, "Laptop light bar".to_string())
            } else {
                (DeviceKind::Other, base.clone())
            };
            // Row length of the per-key ITE drivers (6 rows of 21 or 20).
            let columns = [21, 20].into_iter().find(|c| kind == DeviceKind::Keyboard && n == 6 * c);
            let zones = if let Some(width) = columns {
                let layout = Layout::Matrix { width, height: 6, map: (0..n as i32).collect() };
                vec![Zone { layout, ..Zone::line("Keys", n) }]
            } else if n <= 8 {
                let label = |i| match (n, i) {
                    (1, _) => "All".into(),
                    (3, 0) => "Left".into(),
                    (3, 1) => "Center".into(),
                    (3, 2) => "Right".into(),
                    _ => format!("Zone {}", i + 1),
                };
                let part = |i: usize| i as f32 / n as f32;
                (0..n).map(|i| Zone { span: (part(i), part(i + 1)), ..Zone::line(label(i), 1) }).collect()
            } else {
                vec![Zone::line("LEDs", n)]
            };
            // Each write is a slow firmware or USB call, so stay well below 30.
            found.push(Device { id: id.clone(), name, kind, zones, max_fps: 12 });
            self.devices.insert(id, leds.into_iter().map(|l| l.1).collect());
        }
        Ok(found)
    }

    fn write(&mut self, id: &str, colors: &[Rgb]) -> Result<()> {
        let leds = self.devices.get_mut(id).ok_or("unknown device")?;
        for (led, c) in leds.iter_mut().zip(colors) {
            led.write(*c).map_err(|e| match e.kind() {
                ErrorKind::PermissionDenied => {
                    "no permission to change the laptop lighting; use the \"Set up\" button in the Lumora window".into()
                }
                _ => format!("{}: {e}", led.dir.display()),
            })?;
        }
        Ok(())
    }

    fn resume(&mut self) {
        for c in self.devices.values_mut().flatten() {
            c.last = None;
            c.intensity = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn three_zone_keyboard() {
        let root = std::env::temp_dir().join(format!("lumora-leds-{}", std::process::id()));
        for (n, idx, max) in [
            ("rgb:kbd_backlight", "red green blue", "255"),
            ("rgb:kbd_backlight_1", "red green blue", "255"),
            ("rgb:kbd_backlight_2", "blue green red", "50"),
            ("input3::capslock", "", "1"),
        ] {
            let d = root.join(n);
            fs::create_dir_all(&d).unwrap();
            if !idx.is_empty() {
                fs::write(d.join("multi_index"), idx).unwrap();
                fs::write(d.join("multi_intensity"), "").unwrap();
            }
            fs::write(d.join("max_brightness"), max).unwrap();
            fs::write(d.join("brightness"), "0").unwrap();
        }
        let mut p = LinuxLeds::new(&root);
        let sink: EventSink = Arc::new(|_| {});
        let d = p.detect(&sink).unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].zones.len(), d[0].kind), (3, DeviceKind::Keyboard));
        d[0].validate().unwrap();
        p.write(&d[0].id, &[Rgb(255, 0, 0), Rgb(0, 9, 0), Rgb(1, 2, 3)]).unwrap();
        assert_eq!(read(&root.join("rgb:kbd_backlight/multi_intensity")).unwrap(), "255 0 0");
        assert_eq!(read(&root.join("rgb:kbd_backlight_2/multi_intensity")).unwrap(), "3 2 1");
        assert_eq!(read(&root.join("rgb:kbd_backlight_2/brightness")).unwrap(), "50");
        fs::remove_dir_all(root).unwrap();
    }
}
