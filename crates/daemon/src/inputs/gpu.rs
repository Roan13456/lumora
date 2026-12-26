//! NVIDIA temperature through the driver's own NVML library, if installed.
use libloading::{Library, Symbol};
use std::ffi::c_void;

pub struct Nvml {
    lib: Library,
    device: *mut c_void,
}
// The handle is only used from the thread that owns the struct.
unsafe impl Send for Nvml {}

impl Nvml {
    pub fn open() -> Option<Nvml> {
        #[cfg(windows)]
        let name = "nvml.dll";
        #[cfg(unix)]
        let name = "libnvidia-ml.so.1";
        // SAFETY: signatures as documented in nvml.h.
        unsafe {
            let lib = Library::new(name).ok()?;
            let init: Symbol<unsafe extern "C" fn() -> i32> = lib.get(b"nvmlInit_v2\0").ok()?;
            if init() != 0 {
                return None;
            }
            let mut device = std::ptr::null_mut();
            let get: Symbol<unsafe extern "C" fn(u32, *mut *mut c_void) -> i32> =
                lib.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?;
            if get(0, &mut device) != 0 {
                return None;
            }
            Some(Nvml { lib, device })
        }
    }
    pub fn temperature(&self) -> Option<f32> {
        // SAFETY: as above; sensor 0 is NVML_TEMPERATURE_GPU.
        unsafe {
            let f: Symbol<unsafe extern "C" fn(*mut c_void, i32, *mut u32) -> i32> =
                self.lib.get(b"nvmlDeviceGetTemperature\0").ok()?;
            let mut t = 0;
            (f(self.device, 0, &mut t) == 0).then_some(t as f32)
        }
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe {
            if let Ok(f) = self.lib.get::<unsafe extern "C" fn() -> i32>(b"nvmlShutdown\0") {
                f();
            }
        }
    }
}
