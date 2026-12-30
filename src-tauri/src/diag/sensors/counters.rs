//! Windows' performance counters: processor, memory, disk and, when there is no
//! NVIDIA or AMD driver to ask, the graphics chip. The English names work on
//! every language of Windows.

use windows::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT, PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE,
    PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::{HSTRING, PCWSTR};

use super::{Gpu, Machine};

/// pdh.h: do not cut percentages at 100 (a boosting processor runs above its base speed).
const PDH_FMT_NOCAP100: u32 = 0x8000;
const FORMAT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | PDH_FMT_NOCAP100);
const TOTAL: &str = "_Total";
const MB: f64 = 1024.0 * 1024.0;

pub struct Counters {
    query: PDH_HQUERY,
    core_time: Option<PDH_HCOUNTER>,
    core_speed: Option<PDH_HCOUNTER>,
    pages_in: Option<PDH_HCOUNTER>,
    disk_read: Option<PDH_HCOUNTER>,
    vram: Option<PDH_HCOUNTER>,
    /// Only without a driver of its own: listing every process' GPU engines is slow.
    gpu_3d: Option<PDH_HCOUNTER>,
}

// SAFETY: PDH handles can be used from any thread, one call at a time.
unsafe impl Send for Counters {}

fn valid(v: &PDH_FMT_COUNTERVALUE) -> Option<f64> {
    if v.CStatus != PDH_CSTATUS_VALID_DATA && v.CStatus != PDH_CSTATUS_NEW_DATA {
        return None;
    }
    // SAFETY: requested with PDH_FMT_DOUBLE, so the double is the live field.
    let d = unsafe { v.Anonymous.doubleValue };
    d.is_finite().then_some(d)
}

fn single(c: Option<PDH_HCOUNTER>) -> Option<f64> {
    let mut v = PDH_FMT_COUNTERVALUE::default();
    // SAFETY: valid counter and out-pointer.
    (unsafe { PdhGetFormattedCounterValue(c?, FORMAT, None, &mut v) } == 0).then(|| valid(&v)).flatten()
}

/// (instance, value) of a counter added with a wildcard.
fn instances(c: Option<PDH_HCOUNTER>) -> Vec<(String, f64)> {
    let Some(c) = c else { return Vec::new() };
    let (mut bytes, mut count) = (0u32, 0u32);
    // SAFETY: the first call only asks for the size.
    if unsafe { PdhGetFormattedCounterArrayW(c, FORMAT, &mut bytes, &mut count, None) } != PDH_MORE_DATA {
        return Vec::new();
    }
    // The names are stored after the items, in the same buffer.
    let mut buf: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = Vec::with_capacity((bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()));
    // SAFETY: `buf` has room for `bytes` bytes, and PDH fills `count` items whose
    // names point into it; they are read before it is freed.
    unsafe {
        if PdhGetFormattedCounterArrayW(c, FORMAT, &mut bytes, &mut count, Some(buf.as_mut_ptr())) != 0 {
            return Vec::new();
        }
        std::slice::from_raw_parts(buf.as_ptr(), count as usize)
            .iter()
            .filter_map(|i| Some((i.szName.to_string().ok()?, valid(&i.FmtValue)?)))
            .collect()
    }
}

/// Largest value over the real instances, without the totals.
fn max(v: &[(String, f64)]) -> Option<f64> {
    v.iter().filter(|(n, _)| !n.ends_with(TOTAL)).map(|(_, x)| *x).max_by(f64::total_cmp)
}

fn memory() -> Option<MEMORYSTATUSEX> {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: the structure declares its own size.
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok().map(|()| m)
}

impl Counters {
    pub fn open(with_gpu: bool) -> Option<Counters> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: valid out-pointer.
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        let add = |path: &str| {
            let mut c = PDH_HCOUNTER::default();
            // SAFETY: open query, live string and out-pointer.
            (unsafe { PdhAddEnglishCounterW(query, &HSTRING::from(path), 0, &mut c) } == 0).then_some(c)
        };
        let c = Counters {
            query,
            core_time: add(r"\Processor Information(*)\% Processor Time"),
            core_speed: add(r"\Processor Information(*)\% Processor Performance"),
            pages_in: add(r"\Memory\Pages Input/sec"),
            disk_read: add(r"\PhysicalDisk(*)\Avg. Disk sec/Read"),
            vram: add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            gpu_3d: with_gpu.then(|| add(r"\GPU Engine(*engtype_3D)\Utilization Percentage")).flatten(),
        };
        // These are rates: the first reading needs a starting point.
        // SAFETY: open query.
        unsafe { PdhCollectQueryData(query) };
        Some(c)
    }

    pub fn read(&self) -> (Machine, Gpu) {
        // SAFETY: open query.
        let collected = unsafe { PdhCollectQueryData(self.query) } == 0;
        let get = |c: Option<PDH_HCOUNTER>| c.filter(|_| collected);
        let times = instances(get(self.core_time));
        let gpu_3d = instances(get(self.gpu_3d));
        let mem = memory();
        let machine = Machine {
            cpu: times.iter().find(|(n, _)| n == TOTAL).map(|(_, v)| v.min(100.0) as f32),
            cpu_core: max(&times).map(|v| v.min(100.0) as f32),
            cpu_speed: max(&instances(get(self.core_speed))).filter(|v| *v > 0.0).map(|v| v as f32),
            ram_free_mb: mem.map(|m| (m.ullAvailPhys as f64 / MB) as f32),
            commit: mem
                .filter(|m| m.ullTotalPageFile > 0)
                .map(|m| (100.0 - m.ullAvailPageFile as f64 * 100.0 / m.ullTotalPageFile as f64) as f32),
            paging: single(get(self.pages_in)).map(|v| v as f32),
            disk_ms: max(&instances(get(self.disk_read))).map(|v| (v * 1000.0) as f32),
            // Not something Windows knows.
            cpu_temp: None,
            gpu_power_polled: false,
        };
        let gpu = Gpu {
            usage: self.gpu_3d.map(|_| gpu_3d.iter().map(|(_, v)| v).sum::<f64>().min(100.0) as f32),
            vram_used_mb: max(&instances(get(self.vram))).map(|v| (v / MB) as f32),
            ..Default::default()
        };
        (machine, gpu)
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        // SAFETY: opened in `open`; closes the counters too.
        unsafe { PdhCloseQuery(self.query) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_are_not_cores() {
        let v = [("_Total", 100.0), ("0,_Total", 99.0), ("0,0", 40.0), ("0,1", 70.0)].map(|(n, x)| (n.to_string(), x));
        assert_eq!(max(&v), Some(70.0));
        assert_eq!(max(&[]), None);
    }
}
