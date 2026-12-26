use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::{fmt, str::FromStr};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const BLACK: Rgb = Rgb(0, 0, 0);
    pub const WHITE: Rgb = Rgb(255, 255, 255);

    /// `h` in turns (wraps), `s` and `v` in 0..=1.
    pub fn hsv(h: f32, s: f32, v: f32) -> Rgb {
        let f = |n: f32| {
            let k = (n + h.rem_euclid(1.0) * 6.0) % 6.0;
            v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        Rgb(unit(f(5.0)), unit(f(3.0)), unit(f(1.0)))
    }

    pub fn scale(self, k: f32) -> Rgb {
        let k = k.clamp(0.0, 1.0);
        let f = |c: u8| (c as f32 * k + 0.5) as u8;
        Rgb(f(self.0), f(self.1), f(self.2))
    }

    pub fn mix(self, other: Rgb, k: f32) -> Rgb {
        let k = k.clamp(0.0, 1.0);
        let f = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k + 0.5) as u8;
        Rgb(f(self.0, other.0), f(self.1, other.1), f(self.2, other.2))
    }
}

fn unit(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

impl FromStr for Rgb {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let named = match s.to_ascii_lowercase().as_str() {
            "red" => "ff0000",
            "green" => "00ff00",
            "blue" => "0000ff",
            "white" => "ffffff",
            "black" | "off" => "000000",
            "yellow" => "ffff00",
            "orange" => "ff6000",
            "purple" => "8000ff",
            "pink" => "ff40a0",
            "cyan" => "00ffff",
            "magenta" => "ff00ff",
            _ => "",
        };
        let h = if named.is_empty() { s.trim_start_matches('#') } else { named };
        if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("'{s}' is not a color (use a name or RRGGBB)"));
        }
        let n = u32::from_str_radix(h, 16).unwrap();
        Ok(Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hsv_primaries_and_parse() {
        assert_eq!(Rgb::hsv(0.0, 1.0, 1.0), Rgb(255, 0, 0));
        assert_eq!(Rgb::hsv(1.0 / 3.0, 1.0, 1.0), Rgb(0, 255, 0));
        assert_eq!(Rgb::hsv(-1.0 / 3.0, 1.0, 1.0), Rgb(0, 0, 255));
        assert_eq!("#FF8000".parse(), Ok(Rgb(255, 128, 0)));
        assert_eq!("red".parse(), Ok(Rgb(255, 0, 0)));
        assert!("ff80".parse::<Rgb>().is_err());
        assert!("é1234".parse::<Rgb>().is_err());
    }
}
