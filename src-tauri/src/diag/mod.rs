//! Diagnosis: press start, play, and when the game closes, crashes or takes
//! the whole PC down with it, Vektor says what most likely caused it.
//!
//! While the game runs, `recorder` notes once a second what the PC is doing
//! (`sensors`), how late each frame was (`frames`), how long drivers kept the
//! processor to themselves (`latency`, the numbers LatencyMon shows) and which
//! USB devices came and went (`usb`). Afterwards the Windows event log
//! (`events`) says how it ended, `analysis` turns it all into causes and
//! `report` keeps the result.
//!
//! Everything comes from Windows and the graphics drivers: nothing is injected
//! into the game and no driver is installed.

// The recording only exists on Windows; the rest is tested on every system.
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

mod analysis;
mod events;
mod frames;
#[cfg(windows)]
mod kernel;
mod knowledge;
mod latency;
mod process;
#[cfg(windows)]
mod recorder;
mod report;
mod sensors;
mod usb;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::error::{Error, Result};
use crate::journal::ChangeEvent;
use analysis::Ended;
pub use events::Incident;
use events::IncidentKind;
use frames::FrameLog;
use latency::{Kind, LatencyLog};
pub use report::{Head, Mode, Report, newest};
use report::{Capture, RecentChange, Sample};

/// Records this long before the start can still belong to what happened.
const BEFORE_S: f64 = 5.0;
const DAY_S: f64 = 86_400.0;
/// Windows needs a while after starting to write down why the PC went down.
const BOOT_REPORTS_S: f64 = 120.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    #[default]
    Idle,
    /// Started, but the game is not in front yet.
    Waiting,
    Recording,
    /// Reading the event log and working out the causes.
    Analysing,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// false outside Windows
    pub supported: bool,
    pub phase: Phase,
    pub mode: Option<Mode>,
    pub game: Option<String>,
    /// Seconds of recording so far.
    pub elapsed_s: f64,
    /// The test ends by itself after this long.
    pub limit_s: Option<u32>,
    /// Benchmark: seconds left to get from the menu into the game.
    pub starts_in_s: Option<u32>,
    /// Latest reading.
    pub now: Option<Sample>,
    pub stutters: u32,
    pub worst_driver: Option<WorstDriver>,
    /// Newest report made since Vektor started.
    pub last_id: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorstDriver {
    pub name: String,
    pub label: String,
    pub ms: f64,
}

#[derive(Default)]
struct State {
    phase: Phase,
    mode: Option<Mode>,
    game: Option<String>,
    since: Option<Instant>,
    limit_s: Option<u32>,
    starts_in_s: Option<u32>,
    now: Option<Sample>,
    stutters: u32,
    worst_driver: Option<WorstDriver>,
    last_id: Option<String>,
    error: Option<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static STOP: AtomicBool = AtomicBool::new(false);
/// Fed by the ETW threads while a recording runs.
static FRAMES: Mutex<Option<FrameLog>> = Mutex::new(None);
static LATENCY: Mutex<Option<LatencyLog>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(lock(&STATE).get_or_insert_default())
}

/// A frame of the game being recorded, from the FPS monitor.
pub fn on_present(tick: i64, freq: i64) {
    if let Some(f) = lock(&FRAMES).as_mut() {
        f.push(tick, freq);
    }
}

/// A driver call that just ended, from the kernel session.
fn on_call(kind: Kind, cpu: u16, start: i64, end: i64, routine: u64) {
    if let Some(l) = lock(&LATENCY).as_mut() {
        l.record(kind, cpu, start, end, routine);
    }
}

fn unix_now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or_default()
}

fn new_id() -> String {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or_default();
    format!("d{ms}")
}

// ---------- what the UI asks for ----------

pub fn status() -> Status {
    with_state(|s| Status {
        supported: cfg!(windows),
        phase: s.phase,
        mode: s.mode,
        game: s.game.clone(),
        elapsed_s: s.since.filter(|_| s.phase == Phase::Recording).map_or(0.0, |t| t.elapsed().as_secs_f64()),
        limit_s: s.limit_s,
        starts_in_s: s.starts_in_s,
        now: s.now.clone(),
        stutters: s.stutters,
        worst_driver: s.worst_driver.clone(),
        last_id: s.last_id.clone(),
        error: s.error.clone(),
    })
}

/// Take the only slot there is, unless something is already running.
fn claim(phase: Phase, mode: Mode) -> bool {
    with_state(|s| {
        if s.phase != Phase::Idle {
            return false;
        }
        *s = State { phase, mode: Some(mode), last_id: s.last_id.take(), ..Default::default() };
        true
    })
}

fn release(result: Result<Option<String>>) {
    with_state(|s| {
        let last_id = s.last_id.take();
        let (id, error) = match result {
            Ok(id) => (id, None),
            Err(e) => (None, Some(e.to_string())),
        };
        *s = State { last_id: id.or(last_id), error, ..Default::default() };
    });
}

pub fn start(mode: Mode) -> Result<Status> {
    if !cfg!(windows) {
        return Err(Error::Unsupported);
    }
    if !claim(Phase::Waiting, mode) {
        return Err(Error::Unavailable("já há um diagnóstico a decorrer".into()));
    }
    STOP.store(false, Ordering::Relaxed);
    #[cfg(windows)]
    if let Err(e) = std::thread::Builder::new().name("vektor-diag".into()).spawn(move || release(recorder::run(mode))) {
        release(Err(e.into()));
    }
    Ok(status())
}

/// End the recording and analyse it, or give up waiting for a game.
pub fn stop() -> Result<Status> {
    STOP.store(true, Ordering::Relaxed);
    Ok(status())
}

pub fn history() -> Result<Vec<Head>> {
    Ok(report::history())
}

pub fn load(id: &str) -> Result<Report> {
    report::load(id)
}

pub fn delete(id: &str) -> Result<Vec<Head>> {
    report::delete(id)?;
    history()
}

/// Crashes, graphics resets and shutdowns Windows noted in the last week,
/// newest first, whether or not a diagnosis was running.
pub fn recent() -> Result<Vec<Incident>> {
    use IncidentKind::*;
    let now = unix_now();
    let mut v = events::incidents(&events::read(now - 7.0 * DAY_S, now));
    v.retain(|i| !matches!(i.kind, Restart | CpuLimited));
    v.reverse();
    v.truncate(50);
    Ok(v)
}

// ---------- the end of a recording ----------

/// Work out the causes and store the report.
fn conclude(mut c: Capture, ended: Ended, error_window: bool) -> Result<String> {
    c.outcome = analysis::outcome(&c, ended, error_window);
    c.changes = recent_changes(c.started);
    let findings = analysis::analyse(&c);
    let notes = analysis::notes(&c);
    let id = c.id.clone();
    report::save(&report::finish(c, findings, notes))?;
    report::clear_active();
    Ok(id)
}

/// Optimizations applied or reverted in Vektor in the week before.
fn recent_changes(before: f64) -> Vec<RecentChange> {
    let iso = |t: f64| crate::memory::iso8601_from_unix(t.max(0.0) as u64);
    let (from, to) = (iso(before - 7.0 * DAY_S), iso(before));
    // Same fixed format, so text order is time order.
    let week = crate::journal::change_log().into_iter().filter(|e| e.date >= from && e.date <= to);
    net_changes(week)
        .into_iter()
        .map(|e| RecentChange { title: crate::commands::describe_change(&e.id), date: e.date, applied: e.applied })
        .collect()
}

/// The changes that left something different: applying an optimization and
/// reverting it again cancel out. `log` is oldest first.
fn net_changes(log: impl IntoIterator<Item = ChangeEvent>) -> Vec<ChangeEvent> {
    let mut last: Vec<(ChangeEvent, bool)> = Vec::new();
    for e in log {
        let first = match last.iter().position(|(x, _)| x.id == e.id) {
            Some(i) => last.remove(i).1,
            None => e.applied,
        };
        last.push((e, first));
    }
    last.into_iter().filter(|(e, first)| e.applied == *first).map(|(e, _)| e).collect()
}

/// Of everything Windows noted since the recording started, what belongs to a
/// PC that went down at `end`: what came before, and the first explanation
/// written after it started again. Later restarts are other stories.
fn of_shutdown(all: Vec<Incident>, end: f64) -> Vec<Incident> {
    use IncidentKind::*;
    let down = |i: &Incident| matches!(i.kind, BlueScreen | PowerLoss | Frozen | Restart);
    let first = all.iter().find(|i| down(i) && i.time >= end - 60.0).map(|i| i.time);
    all.into_iter()
        .filter(|i| i.time <= end + 60.0 || first.is_some_and(|t| i.time <= t + 600.0 && (down(i) || i.kind == Hardware)))
        .collect()
}

/// Vektor is closing. Windows would keep our captures running, and costing,
/// without anyone to read them.
pub fn on_exit() {
    #[cfg(windows)]
    if with_state(|s| s.phase == Phase::Recording) {
        kernel::stop_leftover();
    }
}

/// At startup: a recording left on disk means the PC, or Vektor, went down in
/// the middle of it. Analyse what there is.
pub fn recover() {
    #[cfg(windows)]
    kernel::stop_leftover();
    let Some(capture) = report::leftover() else { return report::clear_active() };
    if !claim(Phase::Analysing, capture.mode) {
        return;
    }
    with_state(|s| s.game = capture.game.clone());
    let spawned = std::thread::Builder::new().name("vektor-diag".into()).spawn(move || release(finish_leftover(capture)));
    if let Err(e) = spawned {
        release(Err(e.into()));
    }
}

fn finish_leftover(mut c: Capture) -> Result<Option<String>> {
    let end = c.started + c.duration_s;
    let boot = sysinfo::System::boot_time() as f64;
    let restarted = boot > end - 1.0;
    let ended = if restarted { Ended::PcDown } else { Ended::VektorClosed };
    if !restarted && c.duration_s < 60.0 {
        report::clear_active();
        return Ok(None);
    }
    if restarted {
        let wait = boot + BOOT_REPORTS_S - unix_now();
        std::thread::sleep(std::time::Duration::from_secs_f64(wait.clamp(0.0, BOOT_REPORTS_S)));
    }
    let until = if restarted { unix_now() } else { end + 120.0 };
    let all = events::incidents(&events::read(c.started - BEFORE_S, until));
    c.incidents = if restarted { of_shutdown(all, end) } else { all };
    conclude(c, ended, false).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: f64, kind: IncidentKind) -> Incident {
        Incident { time, kind, title: String::new(), detail: String::new(), app: None, module: None, code: None, count: 1 }
    }

    #[test]
    fn only_the_first_shutdown_belongs_to_the_recording() {
        use IncidentKind::*;
        let end = 1000.0;
        let v = of_shutdown(
            vec![
                at(500.0, GpuReset),
                at(1300.0, BlueScreen),
                at(1310.0, Hardware),
                at(1320.0, Disk),       // the new start's own business
                at(90_000.0, PowerLoss), // the next day
            ],
            end,
        );
        assert_eq!(v.iter().map(|i| i.kind).collect::<Vec<_>>(), [GpuReset, BlueScreen, Hardware]);
        assert_eq!(of_shutdown(vec![at(500.0, GpuReset), at(5000.0, Disk)], end).len(), 1);
    }

    #[test]
    fn changes_that_cancel_out_are_left_out() {
        let e = |id: &str, applied| ChangeEvent { date: String::new(), id: id.into(), applied };
        let v = net_changes([e("tried", true), e("kept", true), e("tried", false), e("undone", false), e("back", false), e("back", true), e("kept", false), e("kept", true)]);
        assert_eq!(v.iter().map(|e| (e.id.as_str(), e.applied)).collect::<Vec<_>>(), [("undone", false), ("kept", true)]);
    }

    #[test]
    fn one_diagnosis_at_a_time() {
        assert!(claim(Phase::Waiting, Mode::Game));
        assert!(!claim(Phase::Waiting, Mode::Latency));
        assert_eq!(status().phase, Phase::Waiting);
        release(Ok(Some("d1".into())));
        assert_eq!((status().phase, status().last_id.as_deref()), (Phase::Idle, Some("d1")));
        // A failure is shown, and the last report stays reachable.
        assert!(claim(Phase::Waiting, Mode::Latency));
        release(Err(Error::Unsupported));
        assert!(status().error.is_some());
        assert_eq!(status().last_id.as_deref(), Some("d1"));
    }
}
