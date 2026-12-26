//! Shared by the service, CLI, GUI and plugins: colors, device model, plugin
//! interface, effects and the IPC protocol.
pub mod color;
pub mod device;
pub mod effects;
pub mod ipc;
pub mod keys;
pub mod plugin;
pub mod proto;

pub use color::Rgb;
pub use device::{Device, DeviceKind, Layout, Led, Zone};
pub use effects::{Direction, EffectSpec, Mode};
