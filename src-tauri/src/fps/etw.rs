//! Real-time ETW session on the Microsoft-Windows-DXGI provider. Each
//! `Present_Start` event of the game's process is one frame handed to the
//! swap chain — the same signal PresentMon uses. Nothing is injected into the
//! game; Windows reports the presents. Needs admin (Vektor always runs elevated).
//!
//! Covers DirectX 10/11/12 games (CS2's default renderer). Vulkan does not go
//! through DXGI, so a game started with `-vulkan` reports no frames.

use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::thread::JoinHandle;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD,
    EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE,
    EnableTraceEx2, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_RAW_TIMESTAMP,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace, StartTraceW, TRACE_LEVEL_INFORMATION,
    WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::Performance::QueryPerformanceFrequency;
use windows::core::{GUID, PCWSTR, PWSTR};

use crate::error::{Error, Result};

const SESSION_NAME: &str = "Vektor-FPS";
/// Microsoft-Windows-DXGI
const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const PRESENT_START: u16 = 42;
/// `PROCESSTRACE_HANDLE` returned by OpenTrace on failure (64-bit).
const INVALID_TRACE: u64 = u64::MAX;
/// `WNODE_HEADER.ClientContext`: timestamps in QueryPerformanceCounter ticks.
const CLOCK_QPC: u32 = 1;

static PID: AtomicU32 = AtomicU32::new(0);
static FREQ: AtomicI64 = AtomicI64::new(0);

#[repr(C)]
struct Props {
    p: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn props() -> Box<Props> {
    // SAFETY: both fields are plain C data for which all-zero is valid.
    let mut b: Box<Props> = Box::new(unsafe { std::mem::zeroed() });
    b.p.Wnode.BufferSize = size_of::<Props>() as u32;
    b.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    b.p.Wnode.ClientContext = CLOCK_QPC;
    b.p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    b.p.LoggerNameOffset = std::mem::offset_of!(Props, name) as u32;
    b.p.BufferSize = 64; // KB
    b.p.FlushTimer = 1; // s
    b
}

fn stop_by_name(name: &[u16]) {
    let mut p = props();
    // SAFETY: `name` is NUL-terminated and `p` is a correctly sized properties buffer.
    unsafe {
        let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), PCWSTR(name.as_ptr()), &mut p.p, EVENT_TRACE_CONTROL_STOP);
    }
}

unsafe extern "system" fn on_event(rec: *mut EVENT_RECORD) {
    // SAFETY: ETW passes a valid record for the duration of the callback.
    let Some(r) = (unsafe { rec.as_ref() }) else { return };
    let h = &r.EventHeader;
    if h.EventDescriptor.Id == PRESENT_START && h.ProcessId == PID.load(Ordering::Relaxed) && h.ProviderId == DXGI {
        super::on_present(h.TimeStamp, FREQ.load(Ordering::Relaxed));
    }
}

pub struct Session {
    control: CONTROLTRACE_HANDLE,
    consumer: u64,
    thread: Option<JoinHandle<()>>,
}

impl Session {
    /// Start counting the presents of process `pid`.
    pub fn start(pid: u32) -> Result<Session> {
        let mut freq = 0i64;
        // SAFETY: plain out-parameter.
        unsafe { QueryPerformanceFrequency(&mut freq) }.map_err(|e| Error::msg(format!("relógio de alta precisão: {e}")))?;
        PID.store(pid, Ordering::Relaxed);
        FREQ.store(freq, Ordering::Relaxed);

        let mut name = wide(SESSION_NAME);
        // A session left behind by a crash keeps the name taken.
        stop_by_name(&name);

        let mut p = props();
        let mut control = CONTROLTRACE_HANDLE::default();
        // SAFETY: valid name and properties buffer; `control` is an out-parameter.
        let r = unsafe { StartTraceW(&mut control, PCWSTR(name.as_ptr()), &mut p.p) };
        if r != ERROR_SUCCESS {
            return Err(Error::msg(format!("não foi possível iniciar a captura ETW (erro {})", r.0)));
        }
        // SAFETY: `control` was just returned by StartTraceW.
        let r = unsafe {
            EnableTraceEx2(control, &DXGI, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, 0, 0, 0, None)
        };
        if r != ERROR_SUCCESS {
            stop_by_name(&name);
            return Err(Error::msg(format!("não foi possível ligar o fornecedor DXGI (erro {})", r.0)));
        }

        let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_mut_ptr()), ..Default::default() };
        log.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
        log.Anonymous2.EventRecordCallback = Some(on_event);
        // SAFETY: `log` is fully initialised and `name` outlives the call.
        let consumer = unsafe { OpenTraceW(&mut log) }.Value;
        if consumer == INVALID_TRACE {
            stop_by_name(&name);
            return Err(Error::msg("não foi possível abrir a captura ETW"));
        }

        let thread = std::thread::Builder::new().name("vektor-fps".into()).spawn(move || {
            // SAFETY: blocks delivering events until the session stops or the handle closes.
            unsafe {
                let _ = ProcessTrace(&[PROCESSTRACE_HANDLE { Value: consumer }], None, None);
            }
        })?;
        Ok(Session { control, consumer, thread: Some(thread) })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        PID.store(0, Ordering::Relaxed);
        let mut p = props();
        // SAFETY: handles came from StartTraceW / OpenTraceW and are released exactly once.
        unsafe {
            let _ = ControlTraceW(self.control, PCWSTR::null(), &mut p.p, EVENT_TRACE_CONTROL_STOP);
            let _ = CloseTrace(PROCESSTRACE_HANDLE { Value: self.consumer });
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
