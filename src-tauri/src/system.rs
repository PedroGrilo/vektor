//! Hardware/OS inventory and live stats for the dashboard.

use std::sync::Mutex;

use serde::Serialize;
use sysinfo::{ProcessesToUpdate, System};

use crate::error::Result;
use crate::journal::{Hive, RegValue};
use crate::win::registry;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Amd,
    Intel,
    Nvidia,
    Other,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuInfo {
    pub name: String,
    pub vendor: Vendor,
    pub cores: u32,
    pub threads: u32,
    pub zen_gen: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub name: String,
    pub vendor: Vendor,
    pub driver_version: Option<String>,
    /// Version as the vendor's site shows it (NVIDIA: "560.94").
    pub driver_label: Option<String>,
    /// Driver release date, YYYY-MM-DD.
    pub driver_date: Option<String>,
    pub vram_mb: Option<u64>,
}

/// NVIDIA's Windows driver version 32.0.15.6094 is release 560.94: the last
/// five digits of the last two fields.
pub fn nvidia_release(win_version: &str) -> Option<String> {
    let parts: Vec<&str> = win_version.trim().split('.').collect();
    if parts.len() != 4 || !parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let digits = format!("{}{:0>4}", parts[2], parts[3]);
    let tail = &digits[digits.len().checked_sub(5)?..];
    Some(format!("{}.{}", &tail[..3], &tail[3..]))
}

/// The registry's DriverDate is "M-D-YYYY".
pub fn driver_date_iso(raw: &str) -> Option<String> {
    let mut it = raw.trim().split(['-', '/']).map(|p| p.parse::<u32>().ok());
    let (m, d, y) = (it.next()??, it.next()??, it.next()??);
    if it.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1990..=2100).contains(&y) {
        return None;
    }
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    pub os_name: String,
    pub os_build: String,
    pub hostname: String,
    pub cpu: CpuInfo,
    pub gpus: Vec<GpuInfo>,
    pub ram_total_gb: f64,
    pub is_admin: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveStats {
    pub cpu_usage: f32,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub process_count: u32,
    pub cs2_running: bool,
    /// Game of the active Game Mode session, if any.
    pub active_game: Option<String>,
}

/// Is there a process of `exe` (file name) right now?
pub fn is_running(exe: &str) -> bool {
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing());
    sys.processes().values().any(|p| p.name().eq_ignore_ascii_case(exe))
}

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

pub fn info() -> Result<SystemInfo> {
    let mut sys = System::new();
    sys.refresh_cpu_all();
    sys.refresh_memory();

    let first = sys.cpus().first();
    let name = first.map(|c| c.brand().trim().to_string()).unwrap_or_default();
    let vendor_id = first.map(|c| c.vendor_id().to_string()).unwrap_or_default();
    let vendor = match vendor_id.as_str() {
        "AuthenticAMD" => Vendor::Amd,
        "GenuineIntel" => Vendor::Intel,
        _ => Vendor::Other,
    };
    let threads = sys.cpus().len() as u32;
    let cpu = CpuInfo {
        name,
        vendor,
        cores: System::physical_core_count().map(|c| c as u32).unwrap_or(threads),
        threads,
        zen_gen: if vendor == Vendor::Amd { zen_generation() } else { None },
    };

    Ok(SystemInfo {
        os_name: System::long_os_version().unwrap_or_else(|| "Desconhecido".into()),
        os_build: System::kernel_version().unwrap_or_default(),
        hostname: System::host_name().unwrap_or_default(),
        cpu,
        gpus: gpus(),
        ram_total_gb: round1(sys.total_memory() as f64 / GIB),
        is_admin: is_admin(),
    })
}

/// Persistent System so CPU usage is measured between consecutive calls.
static LIVE: Mutex<Option<System>> = Mutex::new(None);

pub fn live_stats() -> Result<LiveStats> {
    let mut guard = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let sys = guard.get_or_insert_with(System::new);
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    // Names only: the default refresh also reads CPU, memory, disk and exe path of
    // every process, which is wasted work on a 2 s poll.
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing());
    let cs2_running = sys.processes().values().any(|p| p.name().eq_ignore_ascii_case("cs2.exe"));
    Ok(LiveStats {
        cpu_usage: sys.global_cpu_usage(),
        ram_used_gb: round1(sys.used_memory() as f64 / GIB),
        ram_total_gb: round1(sys.total_memory() as f64 / GIB),
        process_count: sys.processes().len() as u32,
        cs2_running,
        active_game: crate::session::active_game(),
    })
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Map AMD family/model to a Zen generation.
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
pub fn zen_gen_from(family: u32, model: u32) -> Option<u8> {
    match family {
        0x17 if model >= 0x30 => Some(2),
        0x17 => Some(1),
        0x19 => match model {
            0x00..=0x0F | 0x20..=0x2F | 0x40..=0x5F => Some(3),
            0x10..=0x1F | 0x60..=0x7F | 0xA0..=0xAF => Some(4),
            _ => None,
        },
        0x1A => Some(5),
        _ => None,
    }
}

#[cfg(target_arch = "x86_64")]
fn zen_generation() -> Option<u8> {
    // CPUID leaf 1 is available on every x86_64 CPU.
    let r = std::arch::x86_64::__cpuid(1);
    let base_family = (r.eax >> 8) & 0xF;
    let ext_family = (r.eax >> 20) & 0xFF;
    let base_model = (r.eax >> 4) & 0xF;
    let ext_model = (r.eax >> 16) & 0xF;
    let family = if base_family == 0xF { base_family + ext_family } else { base_family };
    let model = (ext_model << 4) | base_model;
    zen_gen_from(family, model)
}

#[cfg(not(target_arch = "x86_64"))]
fn zen_generation() -> Option<u8> {
    None
}

/// Names of the graphics cards Windows can use right now.
#[cfg(windows)]
fn present_gpus() -> Vec<String> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    // SAFETY: plain COM calls; an adapter past the last one is reported as an error.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return Vec::new() };
        (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok())
            .filter_map(|a| a.GetDesc1().ok())
            .map(|d| String::from_utf16_lossy(&d.Description).trim_end_matches('\0').trim().to_string())
            .collect()
    }
}

#[cfg(not(windows))]
fn present_gpus() -> Vec<String> {
    Vec::new()
}

/// The registry remembers every card the PC has had, in no useful order. Keep the ones
/// that are there now (all of them when that is not known), the most powerful first: a
/// Ryzen's or an Intel's built-in graphics must not pass for the PC's graphics card.
fn sort_gpus(mut all: Vec<GpuInfo>, present: &[String]) -> Vec<GpuInfo> {
    let here = |g: &GpuInfo| present.iter().any(|p| p.eq_ignore_ascii_case(g.name.trim()));
    if all.iter().any(here) {
        all.retain(here);
    }
    all.sort_by_key(|g| std::cmp::Reverse(g.vram_mb));
    all
}

const DISPLAY_CLASS: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

/// Display adapters from the device class registry key (one subkey per adapter: 0000, 0001, ...).
fn gpus() -> Vec<GpuInfo> {
    let mut out: Vec<GpuInfo> = Vec::new();
    for sub in registry::subkeys(Hive::Hklm, DISPLAY_CLASS) {
        if !sub.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let key = format!(r"{DISPLAY_CLASS}\{sub}");
        let s = |n: &str| match registry::read(Hive::Hklm, &key, n) {
            Ok(Some(RegValue::Sz(v))) => Some(v),
            _ => None,
        };
        let Some(name) = s("DriverDesc") else { continue };
        // Skip virtual/remote adapters.
        let lower = name.to_lowercase();
        if lower.contains("basic display") || lower.contains("remote") || lower.contains("virtual") {
            continue;
        }
        let vram_mb = match registry::read(Hive::Hklm, &key, "HardwareInformation.qwMemorySize") {
            Ok(Some(RegValue::Qword(b))) => Some(b / (1024 * 1024)),
            Ok(Some(RegValue::Dword(b))) => Some(u64::from(b) / (1024 * 1024)),
            _ => None,
        };
        let vendor = if lower.contains("nvidia") {
            Vendor::Nvidia
        } else if lower.contains("amd") || lower.contains("radeon") {
            Vendor::Amd
        } else if lower.contains("intel") {
            Vendor::Intel
        } else {
            Vendor::Other
        };
        let driver_version = s("DriverVersion");
        let driver_label = match vendor {
            Vendor::Nvidia => driver_version.as_deref().and_then(nvidia_release),
            _ => None,
        };
        let driver_date = s("DriverDate").as_deref().and_then(driver_date_iso);
        let gpu = GpuInfo { name, vendor, driver_version, driver_label, driver_date, vram_mb };
        match out.iter_mut().find(|g| g.name == gpu.name) {
            // The same card listed twice (it was in another slot): the newer driver is the real one.
            Some(old) if old.driver_date < gpu.driver_date => *old = gpu,
            Some(_) => {}
            None => out.push(gpu),
        }
    }
    sort_gpus(out, &present_gpus())
}

#[cfg(windows)]
pub fn is_admin() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut core::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_admin() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::zen_gen_from;

    #[test]
    fn zen_generations() {
        assert_eq!(zen_gen_from(0x17, 0x71), Some(2)); // Matisse
        assert_eq!(zen_gen_from(0x19, 0x21), Some(3)); // Vermeer
        assert_eq!(zen_gen_from(0x19, 0x50), Some(3)); // Cezanne
        assert_eq!(zen_gen_from(0x19, 0x61), Some(4)); // Raphael
        assert_eq!(zen_gen_from(0x1A, 0x44), Some(5)); // Granite Ridge
    }
}

#[cfg(test)]
mod driver_tests {
    use super::*;

    #[test]
    fn nvidia_versions() {
        assert_eq!(nvidia_release("32.0.15.6094").as_deref(), Some("560.94"));
        assert_eq!(nvidia_release("31.0.15.5222").as_deref(), Some("552.22"));
        assert_eq!(nvidia_release("27.21.14.5671").as_deref(), Some("456.71"));
        assert_eq!(nvidia_release("32.0.15.0601").as_deref(), Some("506.01"));
        assert_eq!(nvidia_release("garbage"), None);
        assert_eq!(nvidia_release("1.2.3"), None);
    }

    #[test]
    fn the_real_card_comes_first() {
        let gpu = |name: &str, vram_mb: Option<u64>| GpuInfo {
            name: name.into(),
            vendor: Vendor::Other,
            driver_version: None,
            driver_label: None,
            driver_date: None,
            vram_mb,
        };
        let names = |v: Vec<GpuInfo>| v.into_iter().map(|g| g.name).collect::<Vec<_>>();
        let all = || vec![gpu("AMD Radeon(TM) Graphics", Some(512)), gpu("GeForce GTX 1080 Ti", Some(11264)), gpu("GeForce RTX 4070", Some(12282))];
        // The 1080 Ti was sold; Windows still remembers it.
        let present = ["AMD Radeon(TM) Graphics".to_string(), "geforce rtx 4070".into(), "Microsoft Basic Render Driver".into()];
        assert_eq!(names(sort_gpus(all(), &present)), ["GeForce RTX 4070", "AMD Radeon(TM) Graphics"]);
        // Not known which are there: better one too many than none.
        assert_eq!(sort_gpus(all(), &[]).len(), 3);
        assert_eq!(names(sort_gpus(vec![gpu("a", None), gpu("b", Some(1))], &[])), ["b", "a"]);
    }

    #[test]
    fn driver_dates() {
        assert_eq!(driver_date_iso("8-14-2024").as_deref(), Some("2024-08-14"));
        assert_eq!(driver_date_iso("12-1-2025").as_deref(), Some("2025-12-01"));
        assert_eq!(driver_date_iso("13-1-2025"), None);
        assert_eq!(driver_date_iso("x"), None);
    }
}
