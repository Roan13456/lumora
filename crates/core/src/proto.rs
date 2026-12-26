//! IPC messages: one JSON object per line, one reply per request.
use crate::{Device, EffectSpec, Rgb};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Status,
    Devices,
    /// `target` is "*", "<device>" or "<device>/<zone number>".
    Set { target: String, effect: EffectSpec },
    /// Remove an override so the target follows its parent again.
    Clear { target: String },
    Brightness { target: String, value: u8 },
    Power { on: bool },
    Profiles,
    SaveProfile { name: String },
    LoadProfile { name: String },
    DeleteProfile { name: String },
    Rescan,
    GetConfig,
    SetConfig { config: Config },
    /// Colors currently shown, for live previews.
    Frame,
    Quit,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub data: Value,
}

impl Response {
    pub fn data(v: impl Serialize) -> Response {
        Response { ok: true, error: String::new(), data: serde_json::to_value(v).unwrap_or_default() }
    }
    pub fn from_result(r: Result<(), String>) -> Response {
        match r {
            Ok(()) => Response { ok: true, error: String::new(), data: Value::Null },
            Err(error) => Response { ok: false, error, data: Value::Null },
        }
    }
    pub fn parse<T: DeserializeOwned>(self) -> Result<T, String> {
        if !self.ok {
            return Err(self.error);
        }
        serde_json::from_value(self.data).map_err(|e| e.to_string())
    }
}

/// What the lights should do. Saved as the current state and as profiles.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub on: bool,
    pub effects: BTreeMap<String, EffectSpec>,
    pub brightness: BTreeMap<String, u8>,
}
impl Default for Scene {
    fn default() -> Self {
        // No "*" entry: until the user picks something, their lights are left alone.
        Scene { on: true, effects: BTreeMap::new(), brightness: BTreeMap::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Strobe is refused until the user has accepted the flashing-light warning.
    pub allow_strobe: bool,
    /// Key-reactive modes have to see key presses, so they are opt-in.
    pub allow_key_input: bool,
    pub openrgb: OpenRgbConfig,
    /// Plugins that must not run.
    pub disabled_plugins: Vec<String>,
}
impl Default for Config {
    fn default() -> Self {
        Config {
            allow_strobe: false,
            allow_key_input: false,
            openrgb: OpenRgbConfig::default(),
            disabled_plugins: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenRgbConfig {
    pub host: String,
    pub port: u16,
    /// Start this OpenRGB program with `--server` if no server is running.
    /// Empty = never start it. Its memory comes on top of Lumora's.
    pub launch: String,
    /// Stop the OpenRGB we started once the lights are static, and start it
    /// again for the next change. Turn off for devices that forget their color
    /// when no program talks to them.
    pub stop_when_idle: bool,
}
impl Default for OpenRgbConfig {
    fn default() -> Self {
        OpenRgbConfig { host: "127.0.0.1".into(), port: 6742, launch: String::new(), stop_when_idle: true }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    pub scene: Scene,
    /// Name of the profile the scene came from, if unchanged since.
    pub profile: Option<String>,
    /// Frames per second being rendered; 0 = asleep.
    pub fps: u32,
    pub memory_kb: u64,
    /// Memory of an OpenRGB process started by the service.
    pub helper_memory_kb: u64,
    /// Problems worth showing, e.g. missing permissions.
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceEntry {
    pub plugin: String,
    #[serde(flatten)]
    pub device: Device,
}

pub type Frame = BTreeMap<String, Vec<Rgb>>;
