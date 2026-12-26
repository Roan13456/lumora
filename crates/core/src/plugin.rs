use crate::{Device, Rgb};
use std::sync::Arc;

pub type Result<T> = std::result::Result<T, String>;

/// Something a plugin noticed on its own, so the service never has to poll.
#[derive(Clone, Debug)]
pub enum PluginEvent {
    /// Devices were added or removed; the service will call `detect` again.
    DevicesChanged,
}
pub type EventSink = Arc<dyn Fn(PluginEvent) + Send + Sync>;

/// A device driver. See docs/PLUGINS.md.
///
/// All calls come from one thread. `write` should return quickly and is only
/// called when at least one color changed.
pub trait Plugin: Send {
    fn id(&self) -> &str;
    /// Finds devices. Called at start, on rescan and after `DevicesChanged`.
    /// "Nothing found" is `Ok(vec![])`; `Err` is shown to the user.
    fn detect(&mut self, events: &EventSink) -> Result<Vec<Device>>;
    /// Sets every LED of a device, zones concatenated in order.
    fn write(&mut self, device_id: &str, colors: &[Rgb]) -> Result<()>;
    /// Nothing has changed for a while. Helpers may be shut down; the next
    /// `write` has to bring them back.
    fn idle(&mut self) {}
    /// The computer woke up. Controllers may have lost their state.
    fn resume(&mut self) {}
}
