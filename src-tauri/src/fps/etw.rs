//! Frames of the game's process, from the Microsoft-Windows-DXGI provider. Each
//! `Present_Start` event is one frame handed to the swap chain — the same
//! signal PresentMon uses. Nothing is injected into the game; Windows reports
//! the presents.
//!
//! Covers DirectX 10/11/12 games (CS2's default renderer). Vulkan does not go
//! through DXGI, so a game started with `-vulkan` reports no frames.

use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};

use windows::Win32::System::Diagnostics::Etw::EVENT_RECORD;
use windows::core::GUID;

use crate::error::Result;
use crate::win::etw::{self, Config, Trace};

/// Microsoft-Windows-DXGI
const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const PRESENT_START: u16 = 42;

static PID: AtomicU32 = AtomicU32::new(0);
static FREQ: AtomicI64 = AtomicI64::new(0);

unsafe extern "system" fn on_event(rec: *mut EVENT_RECORD) {
    // SAFETY: ETW passes a valid record for the duration of the callback.
    let Some(r) = (unsafe { rec.as_ref() }) else { return };
    let h = &r.EventHeader;
    if h.EventDescriptor.Id == PRESENT_START && h.ProcessId == PID.load(Ordering::Relaxed) && h.ProviderId == DXGI {
        super::on_present(h.TimeStamp, FREQ.load(Ordering::Relaxed));
    }
}

const NAME: &str = "Vektor-FPS";

/// End the session of a Vektor that died while recording. Windows keeps it running,
/// and costing, without anyone to read it.
pub fn stop_leftover() {
    etw::stop_leftover(NAME);
}

pub struct Session {
    _trace: Trace,
}

impl Session {
    /// Start counting the presents of process `pid`.
    pub fn start(pid: u32) -> Result<Session> {
        let (_, freq) = etw::clock()?;
        PID.store(pid, Ordering::Relaxed);
        FREQ.store(freq, Ordering::Relaxed);
        let trace = Trace::start(&Config {
            name: NAME,
            providers: &[DXGI],
            kernel: None,
            buffer_kb: 64,
            min_buffers: 0,
            callback: on_event,
        })?;
        Ok(Session { _trace: trace })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Ignore presents still queued while the trace shuts down.
        PID.store(0, Ordering::Relaxed);
    }
}
