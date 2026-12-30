//! Live FPS monitor for any DirectX game Vektor knows (CS2, the Game Mode
//! list and the games library). Frames are counted from Windows' own present
//! events (see `etw`), never by touching the game. A recording ends when the
//! user stops it or the game closes, and long enough ones go to the history
//! at `%ProgramData%\Vektor\fps_sessions.json`.

#[cfg(windows)]
mod etw;
pub mod stats;

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::error::{Error, Result};
use crate::journal;
use stats::{GraphPoint, Recorder, Summary};

const CS2_EXE: &str = "cs2.exe";
const CS2_NAME: &str = "Counter-Strike 2";
/// How often the list of known games is rebuilt.
const TARGETS_EVERY: u32 = 20;
const POLL: Duration = Duration::from_secs(3);
/// Shorter recordings (menu, a crash at launch) are not kept.
const MIN_SAVE_S: f64 = 30.0;
const MAX_SESSIONS: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FpsSession {
    pub id: String,
    pub date: String,
    pub game: String,
    pub duration_s: f64,
    pub avg_fps: f64,
    pub p1_fps: f64,
    pub p01_fps: f64,
    pub stutters: u64,
    /// map being played when the recording ended (from Game State Integration)
    #[serde(default)]
    pub map: Option<String>,
    /// Vektor's Game Mode was active
    #[serde(default)]
    pub game_mode: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FpsStatus {
    /// false outside Windows
    pub supported: bool,
    pub recording: bool,
    /// start recording whenever the game opens
    pub auto: bool,
    pub game_running: bool,
    /// game being recorded, or else the known game that is running
    pub game: Option<String>,
    pub since: Option<String>,
    pub fps_now: f64,
    pub live: Option<Summary>,
    pub graph: Vec<GraphPoint>,
    pub last: Option<FpsSession>,
    pub error: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Config {
    auto: bool,
}

/// A game the monitor can record: executable file name (lowercase) and display name.
#[derive(Debug, Clone, PartialEq)]
struct Target {
    exe: String,
    name: String,
}

struct Active {
    pid: u32,
    game: Target,
    since: String,
    #[cfg(windows)]
    _trace: etw::Session,
}

#[derive(Default)]
struct State {
    active: Option<Active>,
    /// Game process the user stopped manually: auto mode leaves it alone.
    suppressed_pid: Option<u32>,
    last: Option<FpsSession>,
    error: Option<String>,
}

static STATE: Mutex<State> = Mutex::new(State { active: None, suppressed_pid: None, last: None, error: None });
static REC: Mutex<Option<Recorder>> = Mutex::new(None);
static FILE_LOCK: Mutex<()> = Mutex::new(());
static TARGETS: Mutex<Vec<Target>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Called from the ETW thread for every present of the game.
#[cfg_attr(not(windows), allow(dead_code))]
fn on_present(tick: i64, freq: i64) {
    if let Some(r) = lock(&REC).as_mut() {
        r.push(tick, freq);
    }
    crate::diag::on_present(tick, freq);
}

// ---------- config & history files ----------

fn config_path() -> std::path::PathBuf {
    journal::data_dir().join("fps.json")
}

fn sessions_path() -> std::path::PathBuf {
    journal::data_dir().join("fps_sessions.json")
}

fn load_config() -> Config {
    std::fs::read(config_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_json<T: Serialize>(path: &std::path::Path, v: &T) -> Result<()> {
    crate::win::files::write_atomic(path, &serde_json::to_vec_pretty(v)?)
}

/// The file is untrusted input: malformed or non-finite entries are dropped.
fn parse_sessions(bytes: &[u8]) -> Vec<FpsSession> {
    let mut v: Vec<FpsSession> = serde_json::from_slice(bytes).unwrap_or_default();
    v.retain(|s| {
        !s.id.is_empty() && s.map.as_ref().is_none_or(|m| m.len() <= 64) && [s.duration_s, s.avg_fps, s.p1_fps, s.p01_fps].iter().all(|x| x.is_finite() && *x >= 0.0)
    });
    v.truncate(MAX_SESSIONS);
    v
}

fn load_sessions() -> Vec<FpsSession> {
    std::fs::read(sessions_path()).map(|b| parse_sessions(&b)).unwrap_or_default()
}

fn save_session(s: FpsSession) -> Result<()> {
    let _g = lock(&FILE_LOCK);
    let mut all = load_sessions();
    all.insert(0, s);
    all.truncate(MAX_SESSIONS);
    write_json(&sessions_path(), &all)
}

pub fn history() -> Result<Vec<FpsSession>> {
    let _g = lock(&FILE_LOCK);
    Ok(load_sessions())
}

pub fn delete(id: &str) -> Result<Vec<FpsSession>> {
    let _g = lock(&FILE_LOCK);
    let mut all = load_sessions();
    let before = all.len();
    all.retain(|s| s.id != id);
    if all.len() != before {
        write_json(&sessions_path(), &all)?;
    }
    Ok(all)
}

// ---------- recording ----------

/// CS2 first, then the Game Mode games, then every game in the library with an executable.
fn build_targets(session: &[(String, String)], library: &[(String, String)]) -> Vec<Target> {
    let mut out = vec![Target { exe: CS2_EXE.into(), name: CS2_NAME.into() }];
    for (exe, name) in session.iter().chain(library) {
        let exe = crate::games::file_name_lower(exe);
        if exe.ends_with(".exe") && !out.iter().any(|t| t.exe == exe) {
            out.push(Target { exe, name: name.clone() });
        }
    }
    out
}

fn refresh_targets() {
    let session: Vec<(String, String)> = crate::session::load_config().games.into_iter().map(|g| (g.exe, g.name)).collect();
    let library: Vec<(String, String)> = crate::games::list(false)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|g| Some((g.exe?, g.name)))
        .collect();
    *lock(&TARGETS) = build_targets(&session, &library);
}

fn targets() -> Vec<Target> {
    let t = lock(&TARGETS).clone();
    if t.is_empty() { build_targets(&[], &[]) } else { t }
}

/// First running known game, in the targets' order.
fn running_game(sys: &mut System, targets: &[Target]) -> Option<(u32, Target)> {
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let running: Vec<(String, u32)> =
        sys.processes().iter().map(|(pid, p)| (p.name().to_string_lossy().to_lowercase(), pid.as_u32())).collect();
    targets.iter().find_map(|t| running.iter().find(|(n, _)| *n == t.exe).map(|(_, pid)| (*pid, t.clone())))
}

fn alive(sys: &mut System, pid: u32) -> bool {
    let pid = Pid::from_u32(pid);
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, ProcessRefreshKind::nothing());
    sys.process(pid).is_some()
}

fn begin(st: &mut State, pid: u32, game: Target) -> Result<()> {
    #[cfg(windows)]
    {
        *lock(&REC) = Some(Recorder::default());
        let trace = etw::Session::start(pid).inspect_err(|_| *lock(&REC) = None)?;
        st.active = Some(Active { pid, game, since: crate::memory::now_iso8601(), _trace: trace });
        st.error = None;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (st, pid, game);
        Err(Error::Unsupported)
    }
}

/// Stop the trace and keep the result if it is long enough.
fn finish(st: &mut State) {
    let Some(active) = st.active.take() else { return };
    let game = active.game.clone();
    drop(active); // stops the ETW session before the recorder is read
    let Some(sum) = lock(&REC).take().and_then(|r| r.summary()) else { return };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let s = FpsSession {
        id: format!("f{nanos}"),
        date: crate::memory::now_iso8601(),
        game: game.name,
        duration_s: sum.duration_s,
        avg_fps: sum.avg_fps,
        p1_fps: sum.p1_fps,
        p01_fps: sum.p01_fps,
        stutters: sum.stutters,
        map: if game.exe == CS2_EXE { crate::matches::current_map() } else { None },
        game_mode: crate::session::active_game().is_some(),
    };
    if sum.duration_s >= MIN_SAVE_S
        && let Err(e) = save_session(s.clone())
    {
        st.error = Some(format!("não foi possível guardar a sessão: {e}"));
    }
    st.last = Some(s);
}

/// Whole-recording numbers so far, if recording.
pub fn live_summary() -> Option<Summary> {
    lock(&REC).as_ref().and_then(Recorder::summary)
}

pub fn status() -> FpsStatus {
    let running = running_game(&mut System::new(), &targets()).map(|(_, t)| t.name);
    let st = lock(&STATE);
    let auto = load_config().auto;
    let rec = lock(&REC);
    FpsStatus {
        supported: cfg!(windows),
        recording: st.active.is_some(),
        auto,
        game_running: st.active.is_some() || running.is_some(),
        game: st.active.as_ref().map(|a| a.game.name.clone()).or(running),
        since: st.active.as_ref().map(|a| a.since.clone()),
        fps_now: rec.as_ref().map(Recorder::fps_now).unwrap_or(0.0),
        live: rec.as_ref().and_then(Recorder::summary),
        graph: rec.as_ref().map(Recorder::graph).unwrap_or_default(),
        last: st.last.clone(),
        error: st.error.clone(),
    }
}

pub fn start() -> Result<FpsStatus> {
    {
        let mut st = lock(&STATE);
        if st.active.is_none() {
            let (pid, game) = running_game(&mut System::new(), &targets())
                .ok_or_else(|| Error::Unavailable("nenhum jogo conhecido está aberto".into()))?;
            begin(&mut st, pid, game)?;
            st.suppressed_pid = None;
        }
    }
    Ok(status())
}

pub fn stop() -> Result<FpsStatus> {
    {
        let mut st = lock(&STATE);
        st.suppressed_pid = st.active.as_ref().map(|a| a.pid);
        finish(&mut st);
    }
    Ok(status())
}

/// Record this process for the diagnosis, which recognised it by its window:
/// it may be a game this monitor does not know. A recording of the same process
/// that is already running simply goes on.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn record(pid: u32, exe: &str, name: &str) -> Result<()> {
    let mut st = lock(&STATE);
    if st.active.as_ref().is_some_and(|a| a.pid == pid) {
        return Ok(());
    }
    finish(&mut st);
    begin(&mut st, pid, Target { exe: exe.into(), name: name.into() })
}

/// The diagnosis is done with this process. Auto mode keeps recording it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn release(pid: u32) {
    let mut st = lock(&STATE);
    if st.active.as_ref().is_some_and(|a| a.pid == pid) && !load_config().auto {
        finish(&mut st);
    }
}

/// Vektor is closing: keep what was recorded and end the capture, which Windows
/// would otherwise leave running until the next restart.
pub fn on_exit() {
    finish(&mut lock(&STATE));
}

pub fn set_auto(auto: bool) -> Result<FpsStatus> {
    write_json(&config_path(), &Config { auto })?;
    Ok(status())
}

/// Background thread (non-Lite): ends recordings when the game closes and
/// starts them in auto mode.
pub fn spawn_watcher() {
    #[cfg(windows)]
    etw::stop_leftover();
    let _ = std::thread::Builder::new().name("vektor-fps-watch".into()).spawn(|| {
        let mut sys = System::new();
        let mut n = 0u32;
        loop {
            if n.is_multiple_of(TARGETS_EVERY) {
                refresh_targets();
            }
            n = n.wrapping_add(1);
            tick(&mut sys);
            std::thread::sleep(POLL);
        }
    });
}

fn tick(sys: &mut System) {
    let targets = targets();
    let mut st = lock(&STATE);
    if let Some(pid) = st.active.as_ref().map(|a| a.pid) {
        if !alive(sys, pid) {
            finish(&mut st);
            st.suppressed_pid = None;
        }
        return;
    }
    if !cfg!(windows) || !load_config().auto {
        return;
    }
    match running_game(sys, &targets) {
        Some((pid, game)) if st.suppressed_pid != Some(pid) => {
            if let Err(e) = begin(&mut st, pid, game) {
                // Don't retry every 3 s against the same process.
                st.suppressed_pid = Some(pid);
                st.error = Some(e.to_string());
            }
        }
        Some(_) => {}
        None => st.suppressed_pid = None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untrusted_sessions_file() {
        assert!(parse_sessions(b"garbage").is_empty());
        let json = br#"[
            {"id":"a","date":"x","game":"CS2","durationS":60,"avgFps":300,"p1Fps":150,"p01Fps":90,"stutters":3},
            {"id":"","date":"x","game":"CS2","durationS":60,"avgFps":300,"p1Fps":150,"p01Fps":90,"stutters":3},
            {"id":"b","date":"x","game":"CS2","durationS":60,"avgFps":-1,"p1Fps":150,"p01Fps":90,"stutters":3}
        ]"#;
        let v = parse_sessions(json);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].id, "a");
    }

    #[test]
    fn targets_cs2_first_and_deduplicated() {
        let session = [("cs2.exe".to_string(), "CS2".to_string()), ("C:\\Games\\Valorant.exe".to_string(), "Valorant".to_string())];
        let library = [("D:\\x\\VALORANT.EXE".to_string(), "Dup".to_string()), ("D:\\y\\r5apex.exe".to_string(), "Apex".to_string()), ("readme.txt".to_string(), "x".to_string())];
        let t = build_targets(&session, &library);
        let exes: Vec<&str> = t.iter().map(|t| t.exe.as_str()).collect();
        assert_eq!(exes, ["cs2.exe", "valorant.exe", "r5apex.exe"]);
        assert_eq!(t[0].name, "Counter-Strike 2");
        assert_eq!(t[1].name, "Valorant");
    }

    #[test]
    fn stop_without_recording_is_harmless() {
        let s = stop().unwrap();
        assert!(!s.recording);
    }
}
