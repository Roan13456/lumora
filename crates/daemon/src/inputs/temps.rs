//! CPU and GPU temperature, read every two seconds while a mode shows them.
use super::{Event, StopFn, gpu::Nvml};
use std::sync::mpsc::Sender;
use std::time::Duration;

pub fn start(tx: Sender<Event>, cpu: bool, gpu: bool) -> Result<StopFn, String> {
    super::spawn(move |stop| {
        let cpu_sensor = if cpu { hwmon(&["coretemp", "k10temp", "zenpower", "cpu_thermal"]) } else { None };
        // Opening NVML would wake a sleeping laptop GPU, so check first.
        let nvml = if gpu && !nvidia_asleep() { Nvml::open() } else { None };
        let gpu_sensor = if gpu && nvml.is_none() { hwmon(&["amdgpu", "nouveau", "xe", "i915"]) } else { None };
        if cpu && cpu_sensor.is_none() {
            let why = if cfg!(windows) {
                "Windows offers no CPU temperature to normal programs; this mode works on Linux only for now"
            } else {
                "no CPU temperature sensor found"
            };
            let _ = tx.send(Event::InputFailed("temperature", why.into()));
        } else if gpu && nvml.is_none() && gpu_sensor.is_none() {
            let _ = tx.send(Event::InputFailed("temperature", "no GPU temperature found (the GPU may be asleep)".into()));
        }
        if cpu_sensor.is_none() && nvml.is_none() && gpu_sensor.is_none() {
            return;
        }
        let mut last = (None, None);
        loop {
            let read = |p: &Option<String>| {
                let text = std::fs::read_to_string(p.as_ref()?).ok()?;
                Some((text.trim().parse::<f32>().ok()? / 1000.0).round())
            };
            let now = (read(&cpu_sensor), nvml.as_ref().and_then(|n| n.temperature()).or_else(|| read(&gpu_sensor)));
            if now != last {
                last = now;
                if tx.send(Event::Temps { cpu: now.0, gpu: now.1 }).is_err() {
                    return;
                }
            }
            if stop.wait(Duration::from_secs(2)) {
                return;
            }
        }
    })
}

fn hwmon(names: &[&str]) -> Option<String> {
    let dirs: Vec<_> = std::fs::read_dir("/sys/class/hwmon").ok()?.flatten().map(|e| e.path()).collect();
    names.iter().find_map(|want| {
        let d = dirs.iter().find(|d| std::fs::read_to_string(d.join("name")).is_ok_and(|n| n.trim() == *want))?;
        let f = d.join("temp1_input");
        f.exists().then(|| f.to_string_lossy().into_owned())
    })
}

fn nvidia_asleep() -> bool {
    let devices = std::fs::read_dir("/sys/bus/pci/drivers/nvidia").into_iter().flatten().flatten();
    devices
        .filter_map(|e| std::fs::read_to_string(e.path().join("power/runtime_status")).ok())
        .any(|s| s.trim() == "suspended")
}
