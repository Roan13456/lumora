use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Keyboard,
    LightBar,
    Mouse,
    Motherboard,
    Ram,
    Gpu,
    Cooler,
    Strip,
    #[default]
    Other,
}

/// How the LEDs of a zone are arranged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// LEDs in a row: strips, light bars, fan rings.
    Line,
    /// `map` has width*height entries: LED index inside the zone, or -1 for a gap.
    Matrix { width: usize, height: usize, map: Vec<i32> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub name: String,
    pub leds: usize,
    pub layout: Layout,
    /// Horizontal part of the device this zone covers, e.g. (0.0, 0.33) for the
    /// left third of a 3-zone keyboard.
    #[serde(default = "full")]
    pub span: (f32, f32),
}
fn full() -> (f32, f32) {
    (0.0, 1.0)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    /// Stable between runs, because profiles refer to it. See [`clean_id`].
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: DeviceKind,
    pub zones: Vec<Zone>,
    /// Highest update rate the hardware copes with. 0 = static colors only
    /// (for example when every write would wear the controller's flash).
    #[serde(default = "fps")]
    pub max_fps: u32,
}
fn fps() -> u32 {
    30
}

/// One LED placed in the device's 0..1 space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Led {
    pub x: f32,
    pub y: f32,
    /// Half of the width this LED covers. Large on zone keyboards.
    pub half_w: f32,
    /// Position on a ring, in turns.
    pub angle: f32,
    pub col: u32,
}

impl Zone {
    pub fn line(name: impl Into<String>, leds: usize) -> Zone {
        Zone { name: name.into(), leds, layout: Layout::Line, span: full() }
    }

    pub fn geometry(&self) -> Vec<Led> {
        let (a, b) = self.span;
        let n = self.leds.max(1) as f32;
        // On a line y follows x, so vertical effects run along the strip.
        let mut out: Vec<Led> = (0..self.leds)
            .map(|i| {
                let x = a + (i as f32 + 0.5) / n * (b - a);
                Led { x, y: x, half_w: (b - a) / n / 2.0, angle: i as f32 / n, col: 0 }
            })
            .collect();
        if let Layout::Matrix { width, height, map } = &self.layout {
            let (w, h) = (*width as f32, *height as f32);
            for (cell, &led) in map.iter().enumerate().take(width * height) {
                let Some(o) = usize::try_from(led).ok().and_then(|i| out.get_mut(i)) else { continue };
                let col = cell % width;
                let x = (col as f32 + 0.5) / w;
                let y = ((cell / width) as f32 + 0.5) / h;
                let angle = ((y - 0.5).atan2(x - 0.5) / std::f32::consts::TAU).rem_euclid(1.0);
                *o = Led { x: a + x * (b - a), y, half_w: (b - a) / w / 2.0, angle, col: col as u32 };
            }
        }
        out
    }
}

impl Device {
    pub fn led_count(&self) -> usize {
        self.zones.iter().map(|z| z.leds).sum()
    }
    /// Rejects malformed descriptions, e.g. from a buggy third-party plugin.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.is_empty() || self.id != clean_id(&self.id) {
            return Err(format!("invalid device id '{}'", self.id));
        }
        if self.zones.iter().any(|z| z.leds > 4096) || self.zones.len() > 256 || self.led_count() > 16384 {
            return Err(format!("{}: too many LEDs", self.id));
        }
        for z in &self.zones {
            if let Layout::Matrix { width, height, map } = &z.layout
                && (*width == 0 || width.checked_mul(*height) != Some(map.len()))
            {
                return Err(format!("{}: zone '{}' has a bad matrix", self.id, z.name));
            }
        }
        Ok(())
    }
}

/// Lowercase letters, digits, '-', '.', ':' only. '/' separates device and zone in targets.
pub fn clean_id(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() || matches!(c, '.' | ':') {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matrix_and_span() {
        let z = Zone {
            name: "k".into(),
            leds: 3,
            layout: Layout::Matrix { width: 2, height: 2, map: vec![2, -1, 0, 1] },
            span: full(),
        };
        let g = z.geometry();
        assert_eq!((g[2].x, g[2].y), (0.25, 0.25));
        assert_eq!((g[1].x, g[1].y, g[1].col), (0.75, 0.75, 1));
        let z = Zone { span: (0.5, 1.0), ..Zone::line("r", 1) };
        assert_eq!(z.geometry()[0].x, 0.75);
    }
    #[test]
    fn ids() {
        assert_eq!(clean_id("ASUS Aura / GPU #1"), "asus-aura-gpu-1");
        let bad = Device { id: "a/b".into(), name: "x".into(), kind: DeviceKind::Other, zones: vec![], max_fps: 30 };
        assert!(bad.validate().is_err());
    }
}
