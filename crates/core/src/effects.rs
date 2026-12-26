//! All lighting modes. Rendering is a function of time, LED positions and live
//! inputs; nothing here touches hardware.
use crate::{Led, Rgb};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::TAU;

macro_rules! modes {
    ($($variant:ident $group:literal $label:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Mode { #[default] $($variant),* }
        impl Mode {
            pub const ALL: &'static [Mode] = &[$(Mode::$variant),*];
            pub fn group(self) -> &'static str { match self { $(Mode::$variant => $group),* } }
            pub fn label(self) -> &'static str { match self { $(Mode::$variant => $label),* } }
        }
    };
}
modes! {
    Static "Basic" "Static",
    Breathing "Basic" "Breathing",
    ColorCycle "Basic" "Color cycle",
    Strobe "Basic" "Strobe",
    Wave "Wave" "Wave",
    RainbowWave "Rainbow" "Rainbow wave",
    RainbowSwirl "Rainbow" "Rainbow swirl",
    SpinningFans "Rainbow" "Spinning fans",
    Fire "Nature" "Fire",
    Rain "Nature" "Rain",
    Lightning "Nature" "Lightning",
    Ocean "Nature" "Ocean",
    Aurora "Nature" "Aurora",
    StarryNight "Nature" "Starry night",
    KeyRipple "Gaming" "Key ripple",
    KeyFade "Gaming" "Key fade",
    Heatmap "Gaming" "Key heatmap",
    Comet "Gaming" "Comet",
    MatrixRain "Gaming" "Matrix rain",
    Music "Smart" "Music visualizer",
    ScreenMatch "Smart" "Screen color match",
    CpuTemperature "Smart" "CPU temperature",
    GpuTemperature "Smart" "GPU temperature",
}

impl Mode {
    /// The name used in JSON and on the command line, e.g. "rainbow-wave".
    pub fn cli_name(self) -> String {
        self.label().to_lowercase().replace(' ', "-")
    }
    pub fn from_cli(s: &str) -> Option<Mode> {
        let s = s.to_lowercase().replace(['_', ' '], "-");
        Mode::ALL.iter().copied().find(|m| m.cli_name() == s)
    }
    /// Frames per second while the mode is moving, see [`is_moving`].
    pub fn fps(self) -> f32 {
        match self {
            Mode::Ocean | Mode::Aurora | Mode::StarryNight | Mode::Breathing | Mode::ColorCycle => 20.0,
            _ => 30.0,
        }
    }
    pub fn needs_keys(self) -> bool {
        matches!(self, Mode::KeyRipple | Mode::KeyFade | Mode::Heatmap)
    }
    pub fn has_direction(self) -> bool {
        matches!(self, Mode::Wave | Mode::RainbowWave | Mode::Comet)
    }
    pub fn default_colors(self) -> &'static [Rgb] {
        const C: Rgb = Rgb(0, 170, 255);
        const P: Rgb = Rgb(150, 0, 255);
        match self {
            Mode::Static | Mode::Breathing | Mode::Comet | Mode::KeyFade => &[C],
            Mode::Strobe => &[Rgb::WHITE],
            Mode::Wave => &[C, P],
            Mode::Rain => &[Rgb(40, 120, 255)],
            Mode::Lightning => &[Rgb(200, 215, 255)],
            Mode::Ocean => &[Rgb(0, 20, 90), Rgb(0, 150, 160)],
            Mode::Aurora => &[Rgb(0, 220, 110), Rgb(110, 0, 200)],
            Mode::StarryNight => &[Rgb(255, 250, 220)],
            Mode::MatrixRain => &[Rgb(0, 255, 60)],
            Mode::Heatmap | Mode::CpuTemperature | Mode::GpuTemperature => {
                &[Rgb(0, 60, 255), Rgb(0, 255, 80), Rgb(255, 160, 0), Rgb(255, 0, 0)]
            }
            Mode::Music => &[Rgb(0, 255, 120), Rgb(255, 220, 0), Rgb(255, 0, 60)],
            _ => &[], // full rainbow, or the mode's own palette
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Left,
    #[default]
    Right,
    Up,
    Down,
    Diagonal,
    CenterOut,
}
impl Direction {
    pub const ALL: [Direction; 6] = {
        use Direction::*;
        [Left, Right, Up, Down, Diagonal, CenterOut]
    };
    pub fn label(self) -> &'static str {
        ["left", "right", "up", "down", "diagonal", "center-out"][self as usize]
    }
    /// Distance along the direction of travel, 0..1.
    fn along(self, l: &Led) -> f32 {
        match self {
            Direction::Right => l.x,
            Direction::Left => 1.0 - l.x,
            Direction::Down => l.y,
            Direction::Up => 1.0 - l.y,
            Direction::Diagonal => (l.x + l.y) / 2.0,
            Direction::CenterOut => (l.x - 0.5).hypot(l.y - 0.5) * std::f32::consts::SQRT_2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EffectSpec {
    pub mode: Mode,
    /// Empty = the mode's own colors.
    pub colors: Vec<Rgb>,
    /// 0..=100; 50 is normal.
    pub speed: u8,
    pub direction: Direction,
}
impl Default for EffectSpec {
    fn default() -> Self {
        EffectSpec { mode: Mode::Static, colors: vec![], speed: 50, direction: Direction::Right }
    }
}
impl EffectSpec {
    pub fn new(mode: Mode) -> Self {
        EffectSpec { mode, ..Default::default() }
    }
    pub fn solid(c: Rgb) -> Self {
        EffectSpec { colors: vec![c], ..Default::default() }
    }
    fn rate(&self) -> f32 {
        0.25 * 16f32.powf(self.speed.min(100) as f32 / 100.0)
    }
    fn palette(&self) -> &[Rgb] {
        if self.colors.is_empty() { self.mode.default_colors() } else { &self.colors }
    }
}

pub const BANDS: usize = 16;
pub const SCREEN_W: usize = 16;
pub const SCREEN_H: usize = 9;

#[derive(Clone, Copy, Debug)]
pub struct KeyPress {
    pub x: f32,
    pub y: f32,
    pub at: f32,
    /// Counts up with every press, so that each one can get its own color.
    pub number: u32,
    /// The same, but at most three times per second, for lights that change as
    /// a whole: fast typing must not make them flicker.
    pub calm_number: u32,
}

/// Live data for the reactive modes. The service only fills what is in use.
/// Key data stays in memory: it is never saved or sent anywhere.
#[derive(Default)]
pub struct Inputs {
    /// Recent presses, oldest first.
    pub presses: Vec<KeyPress>,
    /// Presses per key position (thousandths) for the heatmap.
    pub key_counts: HashMap<(u16, u16), u32>,
    number: u32,
    calm_number: u32,
    calm_at: f32,
    /// Sound level per frequency band, 0..1, bass first.
    pub bands: [f32; BANDS],
    /// Screen colors, row by row. Empty until the first capture.
    pub screen: Vec<Rgb>,
    pub cpu_temp: Option<f32>,
    pub gpu_temp: Option<f32>,
}

const PRESS_LIFE: f32 = 2.0;

impl Inputs {
    pub fn press(&mut self, x: f32, y: f32, at: f32) {
        self.expire(at);
        if self.presses.len() >= 32 {
            self.presses.remove(0);
        }
        self.number = self.number.wrapping_add(1);
        // `at` can start over from zero, see the service.
        if !(0.0..0.34).contains(&(at - self.calm_at)) {
            self.calm_number = self.calm_number.wrapping_add(1);
            self.calm_at = at;
        }
        self.presses.push(KeyPress { x, y, at, number: self.number, calm_number: self.calm_number });
        *self.key_counts.entry(((x * 1000.0) as u16, (y * 1000.0) as u16)).or_default() += 1;
    }
    pub fn expire(&mut self, now: f32) {
        self.presses.retain(|p| now - p.at < PRESS_LIFE);
    }
}

/// Whether the mode's output can change without new input.
pub fn is_moving(spec: &EffectSpec, inputs: &Inputs) -> bool {
    match spec.mode {
        // Most of these are redrawn when a new reading arrives.
        Mode::Static | Mode::Music | Mode::ScreenMatch => false,
        Mode::CpuTemperature | Mode::GpuTemperature => false,
        Mode::KeyRipple | Mode::KeyFade | Mode::Heatmap => !inputs.presses.is_empty(),
        _ => true,
    }
}

/// Renders the effect at time `t` (seconds).
pub fn render(spec: &EffectSpec, t: f32, leds: &[Led], inp: &Inputs, out: &mut Vec<Rgb>) {
    let pal = spec.palette();
    let first = pal.first().copied().unwrap_or(Rgb::WHITE);
    let rate = spec.rate();
    let s = t * rate;
    let max_count = inp.key_counts.values().copied().max().unwrap_or(0).max(1) as f32;
    // One light for the entire device, e.g. a keyboard with a single zone.
    let whole = leds.len() == 1 && leds[0].half_w > 0.45;
    out.clear();
    out.extend(leds.iter().enumerate().map(|(i, l)| match spec.mode {
        Mode::Static => pal[i % pal.len()],
        Mode::Breathing => {
            let phase = s * 0.25;
            let c = pal[phase as usize % pal.len()];
            c.scale((0.5 - 0.5 * (phase * TAU).cos()).powf(1.6))
        }
        Mode::ColorCycle => gradient(pal, s * 0.1),
        // At most 3 flashes per second, the WCAG 2.3.1 limit.
        Mode::Strobe => {
            let f = (rate * 1.5).clamp(0.5, 3.0);
            if (t * f).fract() < 0.5 { pal[(t * f) as usize % pal.len()] } else { Rgb::BLACK }
        }
        Mode::Wave | Mode::RainbowWave => gradient(pal, spec.direction.along(l) - s * 0.3),
        Mode::RainbowSwirl => {
            let r = (l.x - 0.5).hypot(l.y - 0.5);
            gradient(pal, l.angle + r - s * 0.25)
        }
        Mode::SpinningFans => {
            // Three blades with soft edges.
            let blade = (l.angle * 3.0 - s * 1.2).rem_euclid(1.0);
            gradient(pal, l.angle - s * 0.4).scale(0.12 + 0.88 * blade * blade)
        }
        Mode::Fire => {
            let n = noise(l.x * 6.0, l.y * 3.0 + s * 2.2, s * 0.8) * 0.65 + noise(l.x * 13.0, l.y * 7.0 + s * 4.0, s) * 0.35;
            let height = if l.col == 0 && l.x == l.y { 0.25 } else { 1.0 - l.y };
            let heat = (n * 1.5 + 0.25 - height * 0.9).clamp(0.0, 1.0);
            if pal.is_empty() {
                Rgb::BLACK
                    .mix(Rgb(200, 20, 0), heat * 2.5)
                    .mix(Rgb(255, 110, 0), heat * 2.5 - 0.8)
                    .mix(Rgb(255, 210, 60), heat * 2.5 - 1.7)
            } else {
                pal[((heat * pal.len() as f32) as usize).min(pal.len() - 1)].scale(heat * 1.6)
            }
        }
        Mode::Rain => {
            let k = falling(l, s * 0.55, 0.22);
            first.scale(0.06).mix(first, k)
        }
        Mode::MatrixRain => {
            let k = falling(l, s * 0.3, 0.6);
            first.scale(k * k).mix(Rgb(200, 255, 210), (k - 0.93) * 14.0)
        }
        Mode::Lightning => {
            // One soft-edged strike per window of 2 s or more, so it never flickers.
            let window = (5.0 / rate).max(2.0);
            let n = (t / window).floor();
            let age = t - n * window - hash(n, 1.0) * window * 0.4;
            let flash = if age < 0.0 { 0.0 } else { (age / 0.08).min(1.0) * (-age * 3.5).exp() * 1.3 };
            let near = 1.0 - ((l.x - hash(n, 2.0)).abs() - l.half_w).max(0.0) * 0.8;
            Rgb(4, 6, 22).mix(first, flash * near)
        }
        Mode::Ocean => {
            let w = (l.x * 7.0 + s * 0.9).sin() + (l.y * 5.0 - s * 0.6 + l.x * 3.0).sin() + (l.x * 13.0 - s * 1.3).sin() * 0.5;
            let k = 0.5 + w / 5.0;
            let c = first.mix(pal[1 % pal.len()], k);
            c.mix(Rgb(200, 255, 255), (k - 0.88) * 4.0)
        }
        Mode::Aurora => {
            let hue = noise(l.x * 2.5 + s * 0.15, 0.0, s * 0.12);
            let curtain = noise(l.x * 6.0 - s * 0.3, l.y * 1.2, s * 0.35);
            first.mix(pal[1 % pal.len()], hue * 1.8 - 0.4).scale(0.08 + 1.3 * (curtain - 0.25).max(0.0))
        }
        Mode::StarryNight => {
            let (a, b) = (hash(i as f32, 3.0), hash(i as f32, 7.0));
            let tw = (s * (0.3 + b * 0.7) + a * 20.0).sin().max(0.0).powi(6);
            let star = if a < 0.45 { tw } else { 0.0 };
            Rgb(2, 3, 16).mix(first, star)
        }
        // One light for the whole keyboard cannot show where a key was. It
        // glows in a new color per press and stays lit while typing goes on.
        Mode::KeyRipple if whole => {
            let (mut c, mut k) = (Rgb::BLACK, 0f32);
            for (n, p) in inp.presses.iter().enumerate() {
                let age = t - p.at;
                let own = nth_color(pal, p.calm_number);
                c = if n == 0 { own } else { c.mix(own, age / 0.3) };
                k = k.max(glow(age, rate));
            }
            c.scale(k)
        }
        Mode::KeyRipple => {
            let (mut c, mut k) = (Rgb::BLACK, 0f32);
            for p in &inp.presses {
                let age = t - p.at;
                let ring = (distance(l, p) - age * 0.8 * rate).abs();
                let own = (1.0 - ring / 0.12).max(0.0) * (1.0 - age / PRESS_LIFE).max(0.0);
                if own > k {
                    (c, k) = (nth_color(pal, p.number), own);
                }
            }
            c.scale(k)
        }
        Mode::KeyFade => {
            let near = inp.presses.iter().filter(|p| whole || distance(l, p) < 0.04);
            let k = near.map(|p| glow(t - p.at, rate)).fold(0.0, f32::max);
            pick(pal, l.x, first).scale(k)
        }
        // With a single light: the faster the typing, the hotter.
        Mode::Heatmap if whole => {
            // Each press swells and fades slowly, so single keys do not flicker.
            let swell = |p: &KeyPress| 0.5 - 0.5 * ((t - p.at) / PRESS_LIFE * TAU).cos();
            let recent: f32 = inp.presses.iter().map(swell).sum();
            ramp(pal, (recent / 7.0).min(1.0))
        }
        Mode::Heatmap => {
            let mut sum = 0f32;
            for (&(x, y), &n) in &inp.key_counts {
                let d = distance_to(l, x as f32 / 1000.0, y as f32 / 1000.0);
                sum = sum.max(n as f32 / max_count * (1.0 - d / 0.07).max(0.0));
            }
            ramp(pal, sum)
        }
        Mode::Comet => {
            let head = (s * 0.5).rem_euclid(1.5);
            let behind = head - spec.direction.along(l);
            let k = if (0.0..0.45).contains(&behind) { 1.0 - behind / 0.45 } else { 0.0 };
            pal[(s / 3.0) as usize % pal.len()].scale(k * k)
        }
        Mode::Music => {
            let level = inp.bands[((l.x * BANDS as f32) as usize).min(BANDS - 1)];
            let c = ramp(pal, l.x);
            // Bars on a matrix, brightness on a strip.
            if l.x == l.y { c.scale(level) } else { ramp(pal, 1.0 - l.y).scale((level - (1.0 - l.y)) * 6.0 + 0.5) }
        }
        Mode::ScreenMatch => {
            let x = ((l.x * SCREEN_W as f32) as usize).min(SCREEN_W - 1);
            // A strip follows the bottom edge of the picture.
            let y = if l.x == l.y { SCREEN_H - 1 } else { ((l.y * SCREEN_H as f32) as usize).min(SCREEN_H - 1) };
            inp.screen.get(y * SCREEN_W + x).copied().unwrap_or_default()
        }
        Mode::CpuTemperature | Mode::GpuTemperature => {
            let temp = if spec.mode == Mode::CpuTemperature { inp.cpu_temp } else { inp.gpu_temp };
            // Dim white when there is no reading, rather than a made-up temperature.
            temp.map_or(Rgb(24, 24, 24), |c| ramp(pal, (c - 35.0) / 55.0))
        }
    }));
}

/// Looping gradient through the palette; an empty palette is the full rainbow.
fn gradient(pal: &[Rgb], pos: f32) -> Rgb {
    let pos = pos.rem_euclid(1.0);
    if pal.is_empty() {
        return Rgb::hsv(pos, 1.0, 1.0);
    }
    if pal.len() == 1 {
        return pal[0].scale(0.1 + 0.9 * (0.5 - 0.5 * (pos * TAU).cos()));
    }
    let f = pos * pal.len() as f32;
    let i = f as usize % pal.len();
    pal[i].mix(pal[(i + 1) % pal.len()], f.fract())
}

/// Non-looping gradient, 0 = first color, 1 = last.
fn ramp(pal: &[Rgb], k: f32) -> Rgb {
    let f = k.clamp(0.0, 1.0) * (pal.len() - 1) as f32;
    let i = f as usize;
    pal[i].mix(pal[(i + 1).min(pal.len() - 1)], f.fract())
}

fn pick(pal: &[Rgb], k: f32, one: Rgb) -> Rgb {
    if pal.len() > 1 { ramp(pal, k) } else { one }
}

/// Color of the n-th key press: the user's colors in turn, or else a hue far
/// from the previous one (steps of the golden ratio).
fn nth_color(pal: &[Rgb], n: u32) -> Rgb {
    if pal.is_empty() { gradient(pal, (n % 10_000) as f32 * 0.618_034) } else { pal[n as usize % pal.len()] }
}

/// Brightness after a key press: up fast, a short hold that bridges the gaps
/// while typing, then a fade.
fn glow(age: f32, rate: f32) -> f32 {
    const HOLD: f32 = 0.4;
    let fade = (1.0 / rate).min(PRESS_LIFE - HOLD);
    (0.5 + age * 5.0).min(1.0) * (1.0 - (age - HOLD) / fade).clamp(0.0, 1.0)
}

fn distance(l: &Led, p: &KeyPress) -> f32 {
    distance_to(l, p.x, p.y)
}

/// Distance from a key to the area an LED covers (keyboards are about 3:1).
fn distance_to(l: &Led, x: f32, y: f32) -> f32 {
    let dx = ((l.x - x).abs() - l.half_w).max(0.0);
    let dy = if l.x == l.y { 0.0 } else { (l.y - y).abs() / 3.0 };
    dx.hypot(dy)
}

/// Drops falling down each column with a fading tail.
fn falling(l: &Led, s: f32, tail: f32) -> f32 {
    let c = l.col as f32;
    let head = (s * (0.7 + 0.6 * hash(c, 5.0)) + hash(c, 9.0) * 1.7).rem_euclid(1.0 + tail);
    let above = head - l.y;
    if (0.0..tail).contains(&above) { 1.0 - above / tail } else { 0.0 }
}

fn hash(a: f32, b: f32) -> f32 {
    let mut h = (a as i32 as u32).wrapping_mul(0x9E37_79B1) ^ (b as i32 as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}

/// Smooth 3D value noise, 0..1.
fn noise(x: f32, y: f32, z: f32) -> f32 {
    let (xi, yi, zi) = (x.floor(), y.floor(), z.floor());
    let ease = |v: f32| v * v * (3.0 - 2.0 * v);
    let (fx, fy, fz) = (ease(x - xi), ease(y - yi), ease(z - zi));
    let at = |dx: f32, dy: f32, dz: f32| hash((xi + dx) + (yi + dy) * 157.0, zi + dz);
    let lerp = |a: f32, b: f32, k: f32| a + (b - a) * k;
    let plane = |dz| {
        lerp(lerp(at(0., 0., dz), at(1., 0., dz), fx), lerp(at(0., 1., dz), at(1., 1., dz), fx), fy)
    };
    lerp(plane(0.0), plane(1.0), fz)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Layout, Zone};

    fn matrix() -> Vec<Led> {
        let (w, h) = (20, 6);
        let map = (0..(w * h) as i32).collect();
        Zone { leds: w * h, layout: Layout::Matrix { width: w, height: h, map }, ..Zone::line("k", 0) }.geometry()
    }
    fn draw(s: &EffectSpec, t: f32, l: &[Led], i: &Inputs) -> Vec<Rgb> {
        let mut o = vec![];
        render(s, t, l, i, &mut o);
        o
    }
    fn light(c: &[Rgb]) -> f32 {
        c.iter().map(|c| c.0 as f32 * 0.2126 + c.1 as f32 * 0.7152 + c.2 as f32 * 0.0722).sum::<f32>() / 255.0 / c.len() as f32
    }

    #[test]
    fn every_mode_works_on_every_shape_and_palette() {
        let mut inp = Inputs { cpu_temp: Some(60.0), gpu_temp: None, bands: [0.7; BANDS], ..Default::default() };
        inp.press(0.5, 0.5, 9.9);
        let shapes = [matrix(), Zone::line("a", 30).geometry(), Zone::line("b", 1).geometry(), vec![]];
        for &mode in Mode::ALL {
            for colors in [vec![], vec![Rgb::WHITE], vec![Rgb(255, 0, 0), Rgb(0, 0, 255), Rgb(0, 255, 0)]] {
                for speed in [0, 50, 100, 255] {
                    for direction in Direction::ALL {
                        for l in &shapes {
                            let s = EffectSpec { mode, colors: colors.clone(), speed, direction };
                            for t in [0.0, 10.0, 500_000.0] {
                                assert_eq!(draw(&s, t, l, &inp).len(), l.len(), "{mode:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn names_round_trip() {
        for &m in Mode::ALL {
            assert_eq!(Mode::from_cli(&m.cli_name()), Some(m));
        }
        assert_eq!(serde_json::to_string(&Mode::RainbowWave).unwrap(), "\"rainbow_wave\"");
    }

    #[test]
    fn waves_travel_in_their_direction() {
        // Follow the brightest point of a one-color wave for a short time.
        let l = matrix();
        for (d, dx, dy) in [
            (Direction::Right, 1.0, 0.0),
            (Direction::Left, -1.0, 0.0),
            (Direction::Down, 0.0, 1.0),
            (Direction::Up, 0.0, -1.0),
            (Direction::Diagonal, 1.0, 1.0),
        ] {
            let s = EffectSpec { mode: Mode::Wave, colors: vec![Rgb::WHITE], direction: d, ..Default::default() };
            let peak = |t| {
                let c = draw(&s, t, &l, &Inputs::default());
                let top = c.iter().map(|c| c.0).max().unwrap();
                let p: Vec<_> = l.iter().zip(&c).filter(|(_, c)| c.0 == top).map(|(l, _)| l).collect();
                let n = p.len() as f32;
                (p.iter().map(|l| l.x).sum::<f32>() / n, p.iter().map(|l| l.y).sum::<f32>() / n)
            };
            let (a, b) = (peak(2.3), peak(3.2));
            assert!((b.0 - a.0) * dx >= 0.0 && (b.1 - a.1) * dy >= 0.0, "{d:?} {a:?} {b:?}");
            assert!(((b.0 - a.0) * dx + (b.1 - a.1) * dy) > 0.1, "{d:?} {a:?} {b:?}");
        }
    }

    /// WCAG 2.3.1: no more than 3 flashes in any second, in any mode, at any speed.
    /// Counts swings of 10% or more of full brightness, up and down again.
    fn flashes(second: &[f32]) -> u32 {
        let (mut low, mut high, mut flashes, mut up) = (second[0], second[0], 0, false);
        for &b in second {
            low = low.min(b);
            high = high.max(b);
            if !up && b > low + 0.1 {
                (up, high) = (true, b);
            } else if up && b < high - 0.1 {
                (up, low) = (false, b);
                flashes += 1;
            }
        }
        flashes
    }

    #[test]
    fn nothing_flashes_faster_than_three_per_second() {
        let l = matrix();
        for &mode in Mode::ALL.iter().filter(|m| **m != Mode::Music && **m != Mode::ScreenMatch) {
            for speed in [50, 100] {
                let s = EffectSpec { mode, speed, ..Default::default() };
                let v: Vec<f32> = (0..1800).map(|i| light(&draw(&s, i as f32 / 60.0, &l, &Inputs::default()))).collect();
                for second in v.windows(60) {
                    let flashes = flashes(second);
                    assert!(flashes <= 3, "{mode:?} at speed {speed}: {flashes} flashes");
                }
            }
        }
    }

    #[test]
    fn ripple_on_three_zone_keyboard_starts_where_pressed() {
        let l: Vec<Led> = (0..3)
            .flat_map(|i| Zone { span: (i as f32 / 3.0, (i + 1) as f32 / 3.0), ..Zone::line("z", 1) }.geometry())
            .collect();
        let mut inp = Inputs::default();
        inp.press(0.1, 0.5, 1.0);
        let c = draw(&EffectSpec::new(Mode::KeyRipple), 1.02, &l, &inp);
        assert!(c[0].2 > 150 && c[2] == Rgb::BLACK, "{c:?}");
        inp.expire(10.0);
        assert!(!is_moving(&EffectSpec::new(Mode::KeyRipple), &inp));
    }

    /// Types `per_second` keys for three seconds and returns the colors of a
    /// keyboard with a single light, 60 per second, for five seconds.
    fn type_on_one_zone(mode: Mode, per_second: f32) -> Vec<Rgb> {
        let l = Zone::line("All", 1).geometry();
        let (mut inp, mut next, mut out) = (Inputs::default(), 0.0, vec![]);
        for i in 0..300 {
            let t = 1.0 + i as f32 / 60.0;
            if t - 1.0 >= next && t < 4.0 {
                inp.press([0.17, 0.5, 0.83][i % 3], 0.5, t);
                next += 1.0 / per_second;
            }
            inp.expire(t);
            out.push(draw(&EffectSpec::new(mode), t, &l, &inp)[0]);
        }
        out
    }

    #[test]
    fn one_zone_ripple_has_a_new_color_per_press_and_fades() {
        let c = type_on_one_zone(Mode::KeyRipple, 1.0);
        let hue = |c: Rgb| {
            let m = c.0.max(c.1).max(c.2) as f32;
            [c.0, c.1, c.2].map(|v| (v as f32 / m * 4.0).round() as u8)
        };
        let (a, b, d) = (hue(c[25]), hue(c[85]), hue(c[145]));
        assert!(a != b && b != d && a != d, "{a:?} {b:?} {d:?}");
        assert_eq!(c[299], Rgb::BLACK);
    }

    #[test]
    fn typing_never_flickers_a_one_zone_keyboard() {
        for mode in [Mode::KeyRipple, Mode::KeyFade, Mode::Heatmap] {
            for rate in [2.0, 3.0, 4.0, 6.0, 9.0, 14.0] {
                let v: Vec<f32> = type_on_one_zone(mode, rate).iter().map(|c| light(&[*c])).collect();
                let most = v.windows(60).map(flashes).max().unwrap();
                assert!(most <= 3, "{mode:?} at {rate} keys per second: {most} flashes");
            }
        }
    }

    #[test]
    fn one_zone_heatmap_follows_typing_speed() {
        let red = |r| type_on_one_zone(Mode::Heatmap, r)[170].0;
        assert!(red(8.0) > 200 && red(1.0) < 60, "{} {}", red(8.0), red(1.0));
    }
}
