//! Real-time ETW sessions (Event Tracing for Windows). A [`Trace`] starts a
//! named session, delivers its events to a callback on a dedicated thread and
//! stops when dropped. Needs admin, which Vektor always has.
//!
//! Timestamps are raw QueryPerformanceCounter ticks, so events from different
//! sessions can be compared with each other.

use std::thread::JoinHandle;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD,
    EVENT_TRACE_CONTROL_QUERY, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_FLAG, EVENT_TRACE_LOGFILEW,
    EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EVENT_TRACE_SYSTEM_LOGGER_MODE, EnableTraceEx2, OpenTraceW,
    PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_RAW_TIMESTAMP, PROCESS_TRACE_MODE_REAL_TIME,
    PROCESSTRACE_HANDLE, ProcessTrace, StartTraceW, TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::{GUID, PCWSTR, PWSTR};

use crate::error::{Error, Result};

/// `PROCESSTRACE_HANDLE` returned by OpenTrace on failure (64-bit).
const INVALID_TRACE: u64 = u64::MAX;
/// `WNODE_HEADER.ClientContext`: timestamps in QueryPerformanceCounter ticks.
const CLOCK_QPC: u32 = 1;

pub type Callback = unsafe extern "system" fn(*mut EVENT_RECORD);

/// Kernel events for a private system-logger session (Windows 8+), so it never
/// takes the shared "NT Kernel Logger" away from another tool.
#[derive(Clone, Copy)]
pub struct Kernel {
    /// Any GUID of our own; it must not be `SystemTraceControlGuid`.
    pub session: GUID,
    pub flags: EVENT_TRACE_FLAG,
}

pub struct Config<'a> {
    pub name: &'a str,
    /// Manifest providers to enable.
    pub providers: &'a [GUID],
    pub kernel: Option<Kernel>,
    pub buffer_kb: u32,
    /// Buffers reserved up front (0 = let Windows choose). Events raised at high
    /// IRQL cannot allocate more on demand.
    pub min_buffers: u32,
    pub callback: Callback,
}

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
    b.p.FlushTimer = 1; // s
    b
}

/// End a session that outlived the program that started it.
pub fn stop_leftover(name: &str) {
    stop_by_name(&wide(name));
}

fn stop_by_name(name: &[u16]) {
    let mut p = props();
    // SAFETY: `name` is NUL-terminated and `p` is a correctly sized properties buffer.
    unsafe {
        let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), PCWSTR(name.as_ptr()), &mut p.p, EVENT_TRACE_CONTROL_STOP);
    }
}

/// Current time in ticks, and ticks per second.
pub fn clock() -> Result<(i64, i64)> {
    let (mut now, mut freq) = (0i64, 0i64);
    // SAFETY: plain out-parameters.
    unsafe {
        QueryPerformanceFrequency(&mut freq).and_then(|()| QueryPerformanceCounter(&mut now))
    }
    .map_err(|e| Error::msg(format!("relógio de alta precisão: {e}")))?;
    Ok((now, freq))
}

pub struct Trace {
    control: CONTROLTRACE_HANDLE,
    consumer: u64,
    thread: Option<JoinHandle<()>>,
}

impl Trace {
    pub fn start(cfg: &Config) -> Result<Trace> {
        let mut name = wide(cfg.name);
        // A session left behind by a crash keeps the name taken.
        stop_by_name(&name);

        let mut p = props();
        p.p.BufferSize = cfg.buffer_kb;
        p.p.MinimumBuffers = cfg.min_buffers;
        p.p.MaximumBuffers = cfg.min_buffers * 2;
        if let Some(k) = cfg.kernel {
            p.p.Wnode.Guid = k.session;
            p.p.LogFileMode |= EVENT_TRACE_SYSTEM_LOGGER_MODE;
            p.p.EnableFlags = k.flags;
        }
        let mut control = CONTROLTRACE_HANDLE::default();
        // SAFETY: valid name and properties buffer; `control` is an out-parameter.
        let r = unsafe { StartTraceW(&mut control, PCWSTR(name.as_ptr()), &mut p.p) };
        if r != ERROR_SUCCESS {
            return Err(Error::msg(format!("não foi possível iniciar a captura ETW (erro {})", r.0)));
        }
        for provider in cfg.providers {
            // SAFETY: `control` was just returned by StartTraceW.
            let r = unsafe {
                EnableTraceEx2(control, provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, 0, 0, 0, None)
            };
            if r != ERROR_SUCCESS {
                stop_by_name(&name);
                return Err(Error::msg(format!("não foi possível ligar um fornecedor ETW (erro {})", r.0)));
            }
        }

        let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_mut_ptr()), ..Default::default() };
        log.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
        log.Anonymous2.EventRecordCallback = Some(cfg.callback);
        // SAFETY: `log` is fully initialised and `name` outlives the call.
        let consumer = unsafe { OpenTraceW(&mut log) }.Value;
        if consumer == INVALID_TRACE {
            stop_by_name(&name);
            return Err(Error::msg("não foi possível abrir a captura ETW"));
        }

        let spawned = std::thread::Builder::new().name("vektor-etw".into()).spawn(move || {
            // SAFETY: blocks delivering events until the session stops or the handle closes.
            unsafe {
                let _ = ProcessTrace(&[PROCESSTRACE_HANDLE { Value: consumer }], None, None);
            }
        });
        // On failure, dropping the half-built Trace stops the session.
        let mut trace = Trace { control, consumer, thread: None };
        trace.thread = Some(spawned?);
        Ok(trace)
    }

    /// Events and buffers Windows had to throw away because we did not keep up.
    pub fn lost(&self) -> u64 {
        let mut p = props();
        // SAFETY: `control` is a live session handle and `p` a correctly sized buffer.
        let r = unsafe { ControlTraceW(self.control, PCWSTR::null(), &mut p.p, EVENT_TRACE_CONTROL_QUERY) };
        if r == ERROR_SUCCESS { u64::from(p.p.EventsLost) + u64::from(p.p.RealTimeBuffersLost) } else { 0 }
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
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
