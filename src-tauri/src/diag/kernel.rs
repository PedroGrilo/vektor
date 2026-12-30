//! Every interrupt (ISR) and deferred call (DPC) on the PC, from a private
//! kernel ETW session. It is the source LatencyMon and Windows Performance
//! Analyzer use, so the numbers can be compared with theirs.

use std::sync::atomic::{AtomicI64, Ordering};

use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
use windows::Win32::Security::SE_DEBUG_NAME;
use windows::Win32::System::Diagnostics::Etw::{EVENT_RECORD, EVENT_TRACE_FLAG_DPC, EVENT_TRACE_FLAG_INTERRUPT};
use windows::core::GUID;

use super::latency::{Kind, Module};
use crate::error::Result;
use crate::win::etw::{self, Config, Kernel, Trace};
use crate::win::privilege;

/// PerfInfo, the kernel's performance events.
const PERF_INFO: GUID = GUID::from_u128(0xce1dbfb4_137e_4da6_87b0_3f59aa102cbc);
/// This session's own identifier (random).
const SESSION: GUID = GUID::from_u128(0x5b1f0c0e_6d0a_4c55_9a3e_2f7f3b0a51d4);

// Threaded DPCs (66) are left out: they can be interrupted, so their duration
// is not time taken away from the game.
const ISR_MSI: u8 = 50;
const ISR: u8 = 67;
const DPC: u8 = 68;
const TIMER_DPC: u8 = 69;

/// Interrupts cannot wait for memory: buffers for over a second of a busy PC are
/// reserved up front (64 x 64 KB).
const BUFFER_KB: u32 = 64;
const BUFFERS: u32 = 64;

/// Calls that started before the session did have no reliable start time.
static SINCE: AtomicI64 = AtomicI64::new(0);

unsafe extern "system" fn on_event(rec: *mut EVENT_RECORD) {
    // SAFETY: ETW passes a valid record for the duration of the callback.
    let Some(r) = (unsafe { rec.as_ref() }) else { return };
    let h = &r.EventHeader;
    let kind = match h.EventDescriptor.Opcode {
        ISR | ISR_MSI => Kind::Isr,
        DPC | TIMER_DPC => Kind::Dpc,
        _ => return,
    };
    // Payload: start time (i64), routine address (u64), then fields we do not use.
    if h.ProviderId != PERF_INFO || r.UserDataLength < 16 || r.UserData.is_null() {
        return;
    }
    // SAFETY: the payload holds at least 16 bytes, checked above; the union in the
    // buffer context is plain integers.
    let (start, routine, cpu) = unsafe {
        let p = r.UserData.cast::<u8>();
        (p.cast::<i64>().read_unaligned(), p.add(8).cast::<u64>().read_unaligned(), r.BufferContext.Anonymous.ProcessorIndex)
    };
    if start >= SINCE.load(Ordering::Relaxed) {
        super::on_call(kind, cpu, start, h.TimeStamp, routine);
    }
}

const NAME: &str = "Vektor-Latency";

/// Windows keeps a session running, and costing, after a crash of its owner.
pub fn stop_leftover() {
    etw::stop_leftover(NAME);
}

pub fn start() -> Result<Trace> {
    SINCE.store(etw::clock()?.0, Ordering::Relaxed);
    Trace::start(&Config {
        name: NAME,
        providers: &[],
        kernel: Some(Kernel { session: SESSION, flags: EVENT_TRACE_FLAG_DPC | EVENT_TRACE_FLAG_INTERRUPT }),
        buffer_kb: BUFFER_KB,
        min_buffers: BUFFERS,
        callback: on_event,
    })
}

const SYSTEM_MODULE_INFORMATION: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(11);
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;

/// RTL_PROCESS_MODULE_INFORMATION (64-bit)
#[repr(C)]
struct RawModule {
    section: u64,
    mapped_base: u64,
    image_base: u64,
    image_size: u32,
    flags: u32,
    load_order: u16,
    init_order: u16,
    load_count: u16,
    name_offset: u16,
    path: [u8; 256],
}

/// RTL_PROCESS_MODULES: a count and then the modules, 8-byte aligned.
const MODULES_AT: usize = 8;

/// Drivers loaded right now, with the address range of each.
pub fn modules() -> Vec<Module> {
    // Windows 11 24H2 hides kernel addresses unless this privilege is on. It opens
    // every process on the PC, so it is only held for as long as the question takes.
    let held = privilege::enable(SE_DEBUG_NAME).unwrap_or(false);
    let list = read_modules();
    if held {
        let _ = privilege::disable(SE_DEBUG_NAME);
    }
    list
}

fn read_modules() -> Vec<Module> {
    let mut buf = vec![0u64; 32 * 1024];
    for _ in 0..4 {
        let bytes = (buf.len() * 8) as u32;
        let mut needed = 0u32;
        // SAFETY: `buf` is writable, 8-byte aligned and `bytes` long.
        let status = unsafe { NtQuerySystemInformation(SYSTEM_MODULE_INFORMATION, buf.as_mut_ptr().cast(), bytes, &mut needed) };
        if status.0 == STATUS_INFO_LENGTH_MISMATCH {
            // Some slack: a driver can load between the two calls.
            buf = vec![0u64; (needed.max(bytes) as usize) / 8 + 4096];
            continue;
        }
        if status.is_err() {
            return Vec::new();
        }
        let count = (buf[0] as u32 as usize).min((bytes as usize - MODULES_AT) / size_of::<RawModule>());
        // SAFETY: `count` entries fit in the buffer after the header, and every
        // bit pattern is a valid RawModule.
        let raw = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>().add(MODULES_AT).cast::<RawModule>(), count) };
        return raw
            .iter()
            .map(|m| {
                let len = m.path.iter().position(|b| *b == 0).unwrap_or(m.path.len());
                Module {
                    base: m.image_base,
                    end: m.image_base.saturating_add(u64::from(m.image_size)),
                    path: String::from_utf8_lossy(&m.path[..len]).into_owned(),
                }
            })
            .collect();
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::latency::{LatencyLog, UNKNOWN};
    use super::super::{LATENCY, lock};
    use super::*;

    /// Both tests that fill `LATENCY` take turns.
    static TURN: Mutex<()> = Mutex::new(());

    /// The real thing, wherever it is allowed (Windows as administrator, like the
    /// build server): calls come in, have a driver's name and sensible durations.
    #[test]
    fn measures_this_pc() {
        let _turn = lock(&TURN);
        *lock(&LATENCY) = Some(LatencyLog::new(etw::clock().unwrap().1, modules()));
        let trace = match start() {
            Ok(t) => t,
            Err(e) => return eprintln!("saltado, sem acesso à captura do kernel: {e}"),
        };
        std::thread::sleep(std::time::Duration::from_secs(3));
        drop(trace);
        let log = lock(&LATENCY).take().unwrap();
        let d = log.drivers();
        let calls = |name: Option<&str>| d.iter().filter(|d| name.is_none_or(|n| d.name == n)).map(|d| d.isr + d.dpc).sum::<u64>();
        assert!(calls(None) > 100, "só {} chamadas em 3 s", calls(None));
        assert!(calls(Some(UNKNOWN)) * 5 < calls(None), "{} de {} sem nome", calls(Some(UNKNOWN)), calls(None));
        assert!(d.iter().all(|d| log.max_ms(d) < 1000.0 && log.total_ms(d) < 3500.0 * 256.0), "{d:?}");
    }

    #[test]
    fn raw_layout_matches_windows() {
        assert_eq!(size_of::<RawModule>(), 296);
        assert_eq!(std::mem::offset_of!(RawModule, image_base), 16);
        assert_eq!(std::mem::offset_of!(RawModule, path), 40);
    }

    /// The callback with records laid out as the kernel writes them.
    #[test]
    fn reads_the_events_it_asked_for() {
        let _turn = lock(&TURN);
        const FREQ: i64 = 10_000_000;
        let module = Module { base: 0x1000, end: 0x2000, path: r"\SystemRoot\System32\drivers\ndis.sys".into() };
        *lock(&LATENCY) = Some(LatencyLog::new(FREQ, vec![module]));
        SINCE.store(1000, Ordering::Relaxed);
        let send = |provider: GUID, opcode: u8, start: i64, end: i64, bytes: u16| {
            // InitialTime, Routine, and the fields after them.
            let mut payload = [start as u64, 0x1800, 0];
            let mut r = EVENT_RECORD::default();
            r.EventHeader.ProviderId = provider;
            r.EventHeader.EventDescriptor.Opcode = opcode;
            r.EventHeader.TimeStamp = end;
            r.UserDataLength = bytes;
            r.UserData = payload.as_mut_ptr().cast();
            // SAFETY: `r` and its payload outlive the call.
            unsafe { on_event(&mut r) };
        };
        send(PERF_INFO, DPC, 2000, 2000 + 3 * FREQ / 1000, 16); // 3 ms
        send(PERF_INFO, TIMER_DPC, 2000, 2500, 20);
        send(PERF_INFO, ISR, 2000, 2100, 24);
        send(PERF_INFO, ISR_MSI, 2000, 2100, 24);
        // Ignored: threaded DPC, another provider, cut short, started before the session.
        send(PERF_INFO, 66, 2000, 9000, 16);
        send(SESSION, DPC, 2000, 9000, 16);
        send(PERF_INFO, DPC, 2000, 9000, 8);
        send(PERF_INFO, DPC, 10, 9000, 16);
        // SAFETY: a null record is refused before use.
        unsafe { on_event(std::ptr::null_mut()) };

        let log = lock(&LATENCY).take().unwrap();
        let d = log.drivers();
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].name.as_str(), d[0].dpc, d[0].isr), ("ndis.sys", 2, 2));
        assert!((log.max_ms(d[0]) - 3.0).abs() < 1e-6);
    }

    #[test]
    fn lists_the_kernel() {
        let v = modules();
        assert!(v.iter().any(|m| m.path.to_lowercase().ends_with("ntoskrnl.exe")), "{v:?}");
    }
}
