//! NVIDIA sensors through NVML, the monitoring library that comes with the
//! driver (the one behind `nvidia-smi`). Prototypes and constants from nvml.h.
//!
//! Power draw is left out on purpose: on many NVIDIA cards, asking for it makes
//! the game stutter, which is exactly what this feature is trying to explain.

use std::ffi::{c_uint, c_ulonglong, c_void};

use libloading::Library;

use super::Gpu;

type Device = *mut c_void;
type Init = unsafe extern "C" fn() -> i32;
type GetCount = unsafe extern "C" fn(*mut c_uint) -> i32;
type GetHandle = unsafe extern "C" fn(c_uint, *mut Device) -> i32;
type GetTyped = unsafe extern "C" fn(Device, c_uint, *mut c_uint) -> i32;
type GetTemperatureV = unsafe extern "C" fn(Device, *mut TemperatureV1) -> i32;
type GetUtilization = unsafe extern "C" fn(Device, *mut Utilization) -> i32;
type GetMemory = unsafe extern "C" fn(Device, *mut Memory) -> i32;
type GetReasons = unsafe extern "C" fn(Device, *mut c_ulonglong) -> i32;

/// nvmlUtilization_t
#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: c_uint,
    memory: c_uint,
}

/// nvmlMemory_t
#[repr(C)]
#[derive(Default)]
struct Memory {
    total: c_ulonglong,
    free: c_ulonglong,
    used: c_ulonglong,
}

/// nvmlTemperature_v1_t
#[repr(C)]
struct TemperatureV1 {
    version: c_uint,
    sensor: c_uint,
    temperature: i32,
}

const SUCCESS: i32 = 0;
/// NVML_TEMPERATURE_GPU
const SENSOR_GPU: c_uint = 0;
/// NVML_CLOCK_GRAPHICS
const CLOCK_GRAPHICS: c_uint = 0;
/// NVML_STRUCT_VERSION(Temperature, 1): size of the structure, version in the top byte.
const TEMPERATURE_V1: c_uint = size_of::<TemperatureV1>() as c_uint | (1 << 24);

// nvmlClocksEventReason*: only the ones about heat. The power limit (0x4) is
// left out: every card sits at it under full load.
const SW_THERMAL: u64 = 0x20;
const HW_THERMAL: u64 = 0x40;

/// LOAD_LIBRARY_SEARCH_SYSTEM32: never the DLL next to the program.
const SEARCH_SYSTEM32: u32 = 0x800;

pub struct Nvml {
    devices: Vec<Device>,
    shutdown: Init,
    temperature: Option<GetTyped>,
    temperature_v: Option<GetTemperatureV>,
    utilization: Option<GetUtilization>,
    memory: Option<GetMemory>,
    clock: Option<GetTyped>,
    reasons: Option<GetReasons>,
    _lib: Library,
}

fn library() -> Option<Library> {
    use crate::win::files;
    use libloading::os::windows::Library as WinLibrary;
    use windows::Win32::UI::Shell::FOLDERID_ProgramFiles;
    // SAFETY: loading the NVIDIA driver's own library, from folders only administrators can write to.
    unsafe {
        WinLibrary::load_with_flags("nvml.dll", SEARCH_SYSTEM32)
            .or_else(|e| match files::known_folder(&FOLDERID_ProgramFiles) {
                // Where drivers from before 2018 put it.
                Some(p) => WinLibrary::load_with_flags(p.join(r"NVIDIA Corporation\NVSMI\nvml.dll"), 0),
                None => Err(e),
            })
            .ok()
            .map(Library::from)
    }
}

impl Nvml {
    pub fn load() -> Option<Nvml> {
        let lib = library()?;
        // SAFETY: the types match the prototypes in nvml.h; every out-pointer is a live local.
        unsafe {
            let init: Init = *lib.get(b"nvmlInit_v2\0").ok()?;
            let shutdown: Init = *lib.get(b"nvmlShutdown\0").ok()?;
            let count: GetCount = *lib.get(b"nvmlDeviceGetCount_v2\0").ok()?;
            let handle: GetHandle = *lib.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?;
            if init() != SUCCESS {
                return None;
            }
            let mut n = 0;
            if count(&mut n) != SUCCESS {
                n = 0;
            }
            let devices: Vec<Device> = (0..n.min(16))
                .filter_map(|i| {
                    let mut d: Device = std::ptr::null_mut();
                    (handle(i, &mut d) == SUCCESS && !d.is_null()).then_some(d)
                })
                .collect();
            if devices.is_empty() {
                shutdown();
                return None;
            }
            Some(Nvml {
                devices,
                shutdown,
                temperature: lib.get(b"nvmlDeviceGetTemperature\0").ok().map(|f| *f),
                temperature_v: lib.get(b"nvmlDeviceGetTemperatureV\0").ok().map(|f| *f),
                utilization: lib.get(b"nvmlDeviceGetUtilizationRates\0").ok().map(|f| *f),
                memory: lib.get(b"nvmlDeviceGetMemoryInfo\0").ok().map(|f| *f),
                clock: lib.get(b"nvmlDeviceGetClockInfo\0").ok().map(|f| *f),
                reasons: lib
                    .get(b"nvmlDeviceGetCurrentClocksEventReasons\0")
                    .or_else(|_| lib.get(b"nvmlDeviceGetCurrentClocksThrottleReasons\0"))
                    .ok()
                    .map(|f| *f),
                _lib: lib,
            })
        }
    }

    fn temperature(&self, d: Device) -> Option<f32> {
        if let Some(f) = self.temperature {
            let mut t = 0;
            // SAFETY: valid device and out-pointer.
            if unsafe { f(d, SENSOR_GPU, &mut t) } == SUCCESS {
                return Some(t as f32);
            }
        }
        let f = self.temperature_v?;
        let mut t = TemperatureV1 { version: TEMPERATURE_V1, sensor: SENSOR_GPU, temperature: 0 };
        // SAFETY: valid device and a structure of the version it declares.
        (unsafe { f(d, &mut t) } == SUCCESS).then_some(t.temperature as f32)
    }

    fn one(&self, d: Device) -> Gpu {
        let (mut util, mut mem) = (Utilization::default(), Memory::default());
        let (mut mhz, mut why) = (0, 0);
        const MB: f32 = 1024.0 * 1024.0;
        // SAFETY: valid device and live out-parameters of the types in nvml.h.
        unsafe {
            let memory = self.memory.is_some_and(|f| f(d, &mut mem) == SUCCESS);
            Gpu {
                usage: self.utilization.filter(|f| f(d, &mut util) == SUCCESS).map(|_| util.gpu as f32),
                temp: self.temperature(d),
                hotspot: None, // not in NVML
                mhz: self.clock.filter(|f| f(d, CLOCK_GRAPHICS, &mut mhz) == SUCCESS).map(|_| mhz as f32),
                watts: None,
                vram_used_mb: memory.then_some(mem.used as f32 / MB),
                vram_total_mb: memory.then_some(mem.total as f32 / MB),
                hot: self.reasons.filter(|f| f(d, &mut why) == SUCCESS).map(|_| why & (SW_THERMAL | HW_THERMAL) != 0),
            }
        }
    }

    pub fn read(&self) -> Vec<Gpu> {
        self.devices.iter().map(|d| self.one(*d)).collect()
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: matches the successful nvmlInit_v2 in `load`.
        unsafe {
            (self.shutdown)();
        }
    }
}
