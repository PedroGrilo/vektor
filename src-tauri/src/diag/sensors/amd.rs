//! AMD sensors through ADL's "PMLog": the driver writes the readings into
//! shared memory once a second and Vektor only looks at it. Calls, structures
//! and sensor numbers from AMD's SDK (Sample/PMLog/PMLog.cpp, include/*.h).

use std::ffi::c_void;

use libloading::Library;

use super::Gpu;
use crate::win::adl::{self, ADL_OK, AdapterInfo};

/// ADL_PMLOG_MAX_SUPPORTED_SENSORS
const MAX_SENSORS: usize = 256;
const SAMPLE_MS: u32 = 1000;

// ADL_PMLOG_SENSORS
const GFX_CLOCK: u32 = 1;
const TEMP_EDGE: u32 = 8;
const GFX_ACTIVITY: u32 = 19;
const ASIC_POWER: u32 = 23;
const TEMP_HOTSPOT: u32 = 27;
const THROTTLER: u32 = 35;
const BOARD_POWER: u32 = 73;
/// ADL_PMLOG_THROTTLE_THERMAL
const THROTTLE_THERMAL: u32 = 1 << 1;

type Context = *mut c_void;
/// ADL_D3DKMT_HANDLE
type Kmt = u32;

/// ADLPMLogSupportInfo
#[repr(C)]
struct Support {
    sensors: [u16; MAX_SENSORS],
    reserved: [i32; 16],
}

/// ADLPMLogStartInput
#[repr(C)]
struct StartInput {
    sensors: [u16; MAX_SENSORS],
    /// Milliseconds.
    sample_rate: u32,
    reserved: [i32; 15],
}

/// ADLPMLogData, written by the driver.
#[repr(C)]
struct Data {
    version: u32,
    active_sample_rate: u32,
    last_updated: u64,
    /// (sensor, value), ends at sensor 0.
    values: [[u32; 2]; MAX_SENSORS],
    reserved: [u32; 256],
}

/// ADLPMLogStartOutput
#[repr(C)]
struct StartOutput {
    data: *const Data,
    reserved: [i32; 14],
}

type Create = unsafe extern "C" fn(adl::MallocCb, i32, *mut Context) -> i32;
type Destroy = unsafe extern "C" fn(Context) -> i32;
type AdapterCount = unsafe extern "C" fn(Context, *mut i32) -> i32;
type AdapterList = unsafe extern "C" fn(Context, *mut AdapterInfo, i32) -> i32;
type SupportGet = unsafe extern "C" fn(Context, i32, *mut Support) -> i32;
type DeviceCreate = unsafe extern "C" fn(Context, i32, *mut Kmt) -> i32;
type DeviceDestroy = unsafe extern "C" fn(Context, Kmt) -> i32;
type Start = unsafe extern "C" fn(Context, i32, *mut StartInput, *mut StartOutput, Kmt) -> i32;
type Stop = unsafe extern "C" fn(Context, i32, Kmt) -> i32;

struct Card {
    adapter: i32,
    device: Kmt,
    data: *const Data,
}

pub struct PmLog {
    context: Context,
    cards: Vec<Card>,
    stop: Stop,
    device_destroy: DeviceDestroy,
    destroy: Destroy,
    _lib: Library,
}

/// Values up to the end marker, by sensor.
fn read(values: impl Iterator<Item = [u32; 2]>) -> Gpu {
    let mut g = Gpu::default();
    let mut asic = None;
    for [sensor, value] in values.take_while(|v| v[0] != 0) {
        let v = value as f32;
        match sensor {
            GFX_CLOCK => g.mhz = Some(v),
            TEMP_EDGE => g.temp = Some(v),
            GFX_ACTIVITY => g.usage = Some(v),
            ASIC_POWER => asic = Some(v),
            BOARD_POWER => g.watts = Some(v),
            TEMP_HOTSPOT => g.hotspot = Some(v),
            THROTTLER => g.hot = Some(value & THROTTLE_THERMAL != 0),
            _ => {}
        }
    }
    g.watts = g.watts.or(asic);
    g.temp = g.temp.filter(|t| (1.0..130.0).contains(t));
    g.hotspot = g.hotspot.filter(|t| (1.0..140.0).contains(t));
    g
}

impl PmLog {
    pub fn load() -> Option<PmLog> {
        let lib = adl::library()?;
        // SAFETY: the types match the prototypes in AMD's PMLog sample; every pointer
        // is a live local. On any early return the context is destroyed by Drop.
        unsafe {
            let create: Create = *lib.get(b"ADL2_Main_Control_Create\0").ok()?;
            let count: AdapterCount = *lib.get(b"ADL2_Adapter_NumberOfAdapters_Get\0").ok()?;
            let list: AdapterList = *lib.get(b"ADL2_Adapter_AdapterInfo_Get\0").ok()?;
            let support: SupportGet = *lib.get(b"ADL2_Adapter_PMLog_Support_Get\0").ok()?;
            let device_create: DeviceCreate = *lib.get(b"ADL2_Device_PMLog_Device_Create\0").ok()?;
            let start: Start = *lib.get(b"ADL2_Adapter_PMLog_Start\0").ok()?;
            let mut log = PmLog {
                context: std::ptr::null_mut(),
                cards: Vec::new(),
                stop: *lib.get(b"ADL2_Adapter_PMLog_Stop\0").ok()?,
                device_destroy: *lib.get(b"ADL2_Device_PMLog_Device_Destroy\0").ok()?,
                destroy: *lib.get(b"ADL2_Main_Control_Destroy\0").ok()?,
                _lib: lib,
            };
            // 1 = only adapters with a display connected, as in the sample.
            if create(adl::alloc, 1, &mut log.context) != ADL_OK || log.context.is_null() {
                log.context = std::ptr::null_mut();
                return None;
            }
            let context = log.context;
            let mut buses = Vec::new();
            for a in adl::adapters(|n| count(context, n), |p, bytes| list(context, p, bytes)).ok()? {
                // The same card is listed once per display output.
                if a.i_bus_number < 0 || buses.contains(&a.i_bus_number) {
                    continue;
                }
                buses.push(a.i_bus_number);
                let adapter = a.i_adapter_index;
                let mut supported: Support = std::mem::zeroed();
                let mut device: Kmt = 0;
                if support(context, adapter, &mut supported) != ADL_OK || device_create(context, adapter, &mut device) != ADL_OK {
                    continue;
                }
                let mut input = StartInput { sensors: supported.sensors, sample_rate: SAMPLE_MS, reserved: [0; 15] };
                let mut output = StartOutput { data: std::ptr::null(), reserved: [0; 14] };
                if start(context, adapter, &mut input, &mut output, device) == ADL_OK && !output.data.is_null() {
                    log.cards.push(Card { adapter, device, data: output.data });
                } else {
                    (log.device_destroy)(context, device);
                }
            }
            (!log.cards.is_empty()).then_some(log)
        }
    }

    pub fn read(&self) -> Vec<Gpu> {
        self.cards
            .iter()
            .map(|c| {
                // SAFETY: ADL keeps this memory valid until PMLog_Stop (in Drop). The
                // driver writes to it at any time, hence the volatile reads.
                read((0..MAX_SENSORS).map(|i| unsafe { (&raw const (*c.data).values[i]).read_volatile() }))
            })
            .collect()
    }
}

impl Drop for PmLog {
    fn drop(&mut self) {
        // SAFETY: undoes, in reverse order, exactly what `load` got done.
        unsafe {
            for c in self.cards.drain(..) {
                (self.stop)(self.context, c.adapter, c.device);
                (self.device_destroy)(self.context, c.device);
            }
            if !self.context.is_null() {
                (self.destroy)(self.context);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_sdk() {
        assert_eq!(size_of::<Support>(), 512 + 64);
        assert_eq!(size_of::<StartInput>(), 512 + 4 + 60);
        assert_eq!(size_of::<StartOutput>(), 8 + 56);
        assert_eq!(std::mem::offset_of!(Data, values), 16);
        assert_eq!(size_of::<Data>(), 16 + 2048 + 1024);
    }

    #[test]
    fn picks_the_sensors_it_knows() {
        let v = [[1, 2450], [8, 67], [27, 88], [19, 98], [23, 210], [73, 245], [35, 0b010], [2, 1249], [0, 0], [8, 99]];
        let g = read(v.into_iter());
        assert_eq!((g.mhz, g.temp, g.hotspot, g.usage), (Some(2450.0), Some(67.0), Some(88.0), Some(98.0)));
        assert_eq!(g.watts, Some(245.0)); // the whole board, not just the chip
        assert_eq!(g.hot, Some(true));
    }

    #[test]
    fn missing_sensors_stay_unknown() {
        assert_eq!(read(std::iter::empty()), Gpu::default());
        let g = read([[23, 180], [35, 0b101], [8, 0]].into_iter());
        assert_eq!((g.watts, g.hot, g.temp), (Some(180.0), Some(false), None));
    }
}
