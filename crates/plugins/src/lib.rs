//! Built-in device plugins. Each file is one plugin; add yours to [`builtin`],
//! or ship it as a separate program (see `external` and docs/PLUGINS.md).
pub mod external;
#[cfg(target_os = "linux")]
pub mod linux_leds;
pub mod openrgb;

use lumora_core::{plugin::Plugin, proto::Config};

pub fn builtin(cfg: &Config) -> Vec<Box<dyn Plugin>> {
    let mut v: Vec<Box<dyn Plugin>> = vec![Box::new(openrgb::OpenRgb::new(cfg.openrgb.clone()))];
    #[cfg(target_os = "linux")]
    v.push(Box::new(linux_leds::LinuxLeds::new("/sys/class/leds")));
    v.extend(external::load(&lumora_core::ipc::config_dir().join("plugins")));
    v.retain(|p| !cfg.disabled_plugins.iter().any(|d| d == p.id()));
    v
}
