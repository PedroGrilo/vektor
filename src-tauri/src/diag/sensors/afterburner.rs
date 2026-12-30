//! What only MSI Afterburner knows, when it is open: the processor temperature,
//! and whether it is itself polling the power draw of the graphics card, a
//! reading that makes games stutter on many NVIDIA cards.
//!
//! Windows has no way for a normal program to read it: every tool that shows it
//! installs a kernel driver, and the common one is blocked by Microsoft
//! Defender. Afterburner publishes its readings in shared memory for other
//! programs (layout from its SDK, `MAHMSharedMemory.h`), so Vektor uses them.

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Afterburner {
    /// Hottest core, °C.
    pub cpu_temp: Option<f32>,
    pub reads_gpu_power: bool,
}

const SIGNATURE: u32 = 0x4D41_484D; // "MAHM"; 0xDEADDEAD while Afterburner closes
/// szSrcName: the name in English, whatever the language of Afterburner.
const NAME: usize = 260;
const DATA_AT: usize = 1300;
const SOURCE_AT: usize = 1320;
const MIN_ENTRY: usize = 1324;
/// MONITORING_SOURCE_ID_CPU_TEMPERATURE: one entry per core, on some PCs one for all.
const CPU_TEMPERATURE: u32 = 0x80;

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// "Power", "Power percent", "GPU1 power"... but not "CPU power".
fn is_gpu_power(name: &[u8]) -> bool {
    let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    let name = String::from_utf8_lossy(&name[..len]).to_lowercase();
    name.starts_with("power") || (name.starts_with("gpu") && name.contains(" power"))
}

/// From a copy of the shared memory.
fn parse(b: &[u8]) -> Option<Afterburner> {
    if u32_at(b, 0)? != SIGNATURE {
        return None;
    }
    let (header, count, size) = (u32_at(b, 8)? as usize, u32_at(b, 12)? as usize, u32_at(b, 16)? as usize);
    if size < MIN_ENTRY {
        return None;
    }
    let mut out = Afterburner::default();
    for i in 0..count.min(1024) {
        let Some(e) = i.checked_mul(size).and_then(|at| b.get(header.checked_add(at)?..)?.get(..size)) else { break };
        if u32_at(e, SOURCE_AT) == Some(CPU_TEMPERATURE) {
            // Unavailable readings are published as FLT_MAX.
            let t = u32_at(e, DATA_AT).map(f32::from_bits).filter(|t| (1.0..130.0).contains(t));
            out.cpu_temp = out.cpu_temp.into_iter().chain(t).max_by(f32::total_cmp);
        }
        out.reads_gpu_power |= is_gpu_power(&e[..NAME]);
    }
    Some(out)
}

#[cfg(windows)]
pub fn read() -> Option<Afterburner> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Memory::{
        FILE_MAP_READ, MEMORY_BASIC_INFORMATION, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery,
    };
    use windows::core::w;

    // SAFETY: the view is read only within the size Windows reports for it, and
    // both the view and the handle are released before returning.
    unsafe {
        let map = OpenFileMappingW(FILE_MAP_READ.0, false, w!("MAHMSharedMemory")).ok()?;
        let view = MapViewOfFile(map, FILE_MAP_READ, 0, 0, 0);
        let mut out = None;
        if !view.Value.is_null() {
            let mut info = MEMORY_BASIC_INFORMATION::default();
            if VirtualQuery(Some(view.Value), &mut info, size_of_val(&info)) != 0 {
                // Copied first: Afterburner keeps writing to it.
                let mut copy = vec![0u8; info.RegionSize.min(4 << 20)];
                std::ptr::copy_nonoverlapping(view.Value.cast::<u8>(), copy.as_mut_ptr(), copy.len());
                out = parse(&copy);
            }
            let _ = UnmapViewOfFile(view);
        }
        let _ = CloseHandle(map);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared_memory(entries: &[(&str, u32, f32)]) -> Vec<u8> {
        let (header, size) = (32usize, 1324usize);
        let mut b = vec![0u8; header + entries.len() * size];
        for (at, v) in [(0, SIGNATURE), (4, 0x20000), (8, header as u32), (12, entries.len() as u32), (16, size as u32)] {
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (i, (name, source, value)) in entries.iter().enumerate() {
            let e = &mut b[header + i * size..];
            e[..name.len()].copy_from_slice(name.as_bytes());
            e[DATA_AT..DATA_AT + 4].copy_from_slice(&value.to_le_bytes());
            e[SOURCE_AT..SOURCE_AT + 4].copy_from_slice(&source.to_le_bytes());
        }
        b
    }

    fn cpu_temp(b: &[u8]) -> Option<f32> {
        parse(b).and_then(|a| a.cpu_temp)
    }

    #[test]
    fn takes_the_hottest_core() {
        let b = shared_memory(&[
            ("GPU temperature", 0x00, 61.0),
            ("CPU1 temperature", 0x80, 71.0),
            ("CPU2 temperature", 0x80, 78.5),
            ("CPU3 temperature", 0x80, f32::MAX),
            ("CPU usage", 0x90, 99.0),
        ]);
        assert_eq!(parse(&b), Some(Afterburner { cpu_temp: Some(78.5), reads_gpu_power: false }));
    }

    #[test]
    fn notices_when_gpu_power_is_polled() {
        let polls = |name| parse(&shared_memory(&[("GPU temperature", 0x00, 61.0), (name, 0x42, 50.0)])).unwrap().reads_gpu_power;
        assert!(["Power", "Power percent", "GPU1 power", "GPU2 power percent"].into_iter().all(polls));
        assert!(!["CPU power", "CPU1 power", "Core clock", "GPU usage", ""].into_iter().any(polls));
    }

    #[test]
    fn nothing_without_a_reading() {
        assert_eq!(cpu_temp(&shared_memory(&[("GPU temperature", 0x00, 61.0), ("CPU temperature", 0x80, f32::MAX)])), None);
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[0u8; 64]), None);
        let mut closing = shared_memory(&[("CPU temperature", 0x80, 70.0)]);
        closing[..4].copy_from_slice(&0xDEAD_DEADu32.to_le_bytes());
        assert_eq!(parse(&closing), None);
    }

    #[test]
    fn corrupt_sizes_are_harmless() {
        for (at, v) in [(8, u32::MAX), (12, u32::MAX), (16, u32::MAX), (16, 4), (8, 0)] {
            let mut b = shared_memory(&[("CPU temperature", 0x80, 70.0)]);
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
            let _ = parse(&b);
        }
        let b = shared_memory(&[("CPU1 temperature", 0x80, 70.0), ("CPU2 temperature", 0x80, 90.0)]);
        assert_eq!(cpu_temp(&b[..b.len() - 10]), Some(70.0));
    }

    /// Reads a mapping with the same name and layout that Afterburner creates.
    #[cfg(windows)]
    #[test]
    fn reads_a_live_mapping() {
        use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile};
        use windows::core::w;

        if read().is_some() {
            return; // the real Afterburner is running
        }
        let b = shared_memory(&[("Power", 0x42, 61.0), ("CPU temperature", 0x80, 83.0)]);
        // SAFETY: the mapping is as large as the bytes copied into it.
        unsafe {
            let map = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, b.len() as u32, w!("MAHMSharedMemory")).unwrap();
            let view = MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 0);
            std::ptr::copy_nonoverlapping(b.as_ptr(), view.Value.cast::<u8>(), b.len());
            assert_eq!(read(), Some(Afterburner { cpu_temp: Some(83.0), reads_gpu_power: true }));
            let _ = UnmapViewOfFile(view);
            let _ = CloseHandle(map);
        }
        assert_eq!(read(), None);
    }
}
