//! The recording: find the game, note once a second what it and the PC are
//! doing, notice how it ends. Runs on its own thread; the UI only sees `STATE`.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;

use super::analysis::{self, Ended};
use super::events::{self, IncidentKind};
use super::frames::FrameLog;
use super::latency::LatencyLog;
use super::process::{self, Game, Known, Process};
use super::report::{ActiveFile, Capture, Driver, Mode, Outcome, Pc, Sample};
use super::sensors::Sensors;
use super::usb::{UsbEvent, Watcher};
use super::{BEFORE_S, FRAMES, LATENCY, Phase, STOP, WorstDriver, conclude, kernel, knowledge, lock, unix_now, with_state};
use crate::error::Result;
use crate::win::etw::{Trace, clock};

const TICK: Duration = Duration::from_secs(1);
/// How often to look for the game while waiting.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// An unknown full-screen program has to stay in front for this many looks.
const LOOKS_TO_TRUST: u32 = 4;
const BENCHMARK_S: u32 = 180;
const LATENCY_S: u32 = 60;
/// Benchmark: time to get from the menu into the game.
const SETTLE_S: u32 = 15;
/// Something that ran for less than this and closed normally was a launcher.
const LAUNCHER_S: f64 = 60.0;
const MAX_S: u32 = 12 * 3600;
// In seconds of recording:
const SYNC_EVERY: u32 = 5;
const SAVE_EVERY: u32 = 30;
const PROGRAMS_EVERY: u32 = 2;
const MODULES_EVERY: u32 = 5;
const HANDOFF_EVERY: u32 = 3;
/// After this long without frames, an unknown full-screen window is not a game.
const PROVE_IT_S: u32 = 20;
/// A launcher hands over to its game in the first minutes. Later, another
/// window in front is just the user doing something else.
const HANDOFF_S: u32 = 300;
/// Later than this, the PC was asleep: go on from now instead of catching up.
const ASLEEP: Duration = Duration::from_secs(5);
/// Drivers kept in the report.
const MAX_DRIVERS: usize = 25;
/// Moments without image kept in the report, longest first.
const MAX_FREEZES: usize = 20;

fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

/// Heard over a full-screen game.
fn beep() {
    // SAFETY: plain call.
    unsafe {
        let _ = MessageBeep(MB_ICONASTERISK);
    }
}

/// Everything slow to prepare, done before the game needs the PC.
struct Station {
    sensors: Sensors,
    programs: Programs,
    pc: Pc,
}

impl Station {
    fn new() -> Station {
        let info = crate::system::info().ok();
        let gpu = info.as_ref().and_then(|i| i.gpus.iter().max_by_key(|g| g.vram_mb).cloned());
        let vram_mb = gpu.as_ref().and_then(|g| g.vram_mb);
        let pc = info.map_or_else(Pc::default, |i| Pc {
            os: i.os_name,
            cpu: i.cpu.name,
            gpu: gpu.as_ref().map(|g| g.name.clone()).unwrap_or_default(),
            gpu_driver: gpu.and_then(|g| g.driver_label.or(g.driver_version)),
            ram_gb: i.ram_total_gb.round(),
        });
        Station { sensors: Sensors::new(vram_mb), programs: Programs::new(), pc }
    }
}

/// The whole test. `None` when it was given up before there was anything to record.
pub fn run(mode: Mode) -> Result<Option<String>> {
    let mut station = Station::new();
    if mode == Mode::Latency {
        let mut r = Recording::begin(&station, mode, None)?;
        let ended = r.run(&mut station, &[]).unwrap_or(Ended::Stopped);
        return finish(r, ended).map(Some);
    }
    let known = process::known_games();
    // Windows that turned out not to be games.
    let mut ignored: Vec<u32> = Vec::new();
    loop {
        with_state(|s| {
            s.phase = Phase::Waiting;
            s.game = None;
            s.now = None;
        });
        let Some(game) = wait_for_game(&known, &ignored) else { return Ok(None) };
        with_state(|s| s.game = Some(game.name.clone()));
        if mode == Mode::Benchmark && !settle(&game) {
            if stopped() {
                return Ok(None);
            }
            continue;
        }
        let (pid, trusted) = (game.pid, game.known);
        let mut r = Recording::begin(&station, mode, Some(game))?;
        match r.run(&mut station, &known) {
            None => {
                if !trusted {
                    ignored.push(pid);
                }
                r.discard();
            }
            Some(Ended::Exit) if was_launcher(&mut r, &known) => r.discard(),
            Some(ended) => return finish(r, ended).map(Some),
        }
    }
}

fn wait_for_game(known: &[Known], ignored: &[u32]) -> Option<Game> {
    let mut candidate: Option<(u32, u32)> = None;
    while !stopped() {
        let front = process::foreground().and_then(|f| process::identify(&f, known)).filter(|g| !ignored.contains(&g.pid));
        match front {
            Some(game) if game.known => return Some(game),
            Some(game) => {
                let looks = candidate.filter(|c| c.0 == game.pid).map_or(1, |c| c.1 + 1);
                if looks >= LOOKS_TO_TRUST {
                    return Some(game);
                }
                candidate = Some((game.pid, looks));
            }
            None => candidate = None,
        }
        std::thread::sleep(LOOK_EVERY);
    }
    None
}

/// Count down to the start of a benchmark. False: stopped, or the game closed.
fn settle(game: &Game) -> bool {
    let process = Process::open(game.pid);
    for left in (1..=SETTLE_S).rev() {
        with_state(|s| s.starts_in_s = Some(left));
        let gone = match &process {
            Some(p) => p.wait(1000),
            None => {
                std::thread::sleep(TICK);
                false
            }
        };
        if gone || stopped() {
            with_state(|s| s.starts_in_s = None);
            return false;
        }
    }
    with_state(|s| s.starts_in_s = None);
    true
}

/// It closed by itself, without a problem, before there was a game to speak of.
fn was_launcher(r: &mut Recording, known: &[Known]) -> bool {
    let error_window = r.read_events(Ended::Exit);
    let c = &r.capture;
    if analysis::outcome(c, Ended::Exit, error_window) != Outcome::Closed {
        return false;
    }
    c.duration_s < LAUNCHER_S || (!has_frames() && known_in_front(known).is_some())
}

fn has_frames() -> bool {
    lock(&FRAMES).as_ref().is_some_and(|f| f.summary().is_some())
}

fn known_in_front(known: &[Known]) -> Option<Game> {
    process::foreground().and_then(|f| process::identify(&f, known)).filter(|g| g.known)
}

struct Recording {
    capture: Capture,
    file: Option<ActiveFile>,
    game: Option<Game>,
    process: Option<Process>,
    trace: Option<Trace>,
    usb: Option<Watcher>,
    /// Clock at the start, and its ticks per second.
    start: i64,
    freq: i64,
    limit_s: u32,
    purges: u64,
    /// Whether the game's own error window showed up, once the events were read.
    error_window: Option<bool>,
}

impl Recording {
    fn begin(station: &Station, mode: Mode, game: Option<Game>) -> Result<Recording> {
        let (start, freq) = clock()?;
        let capture = Capture {
            id: super::new_id(),
            mode,
            date: crate::memory::now_iso8601(),
            started: unix_now(),
            duration_s: 0.0,
            game: game.as_ref().map(|g| g.name.clone()),
            exe: game.as_ref().map(|g| g.exe.clone()),
            outcome: Outcome::default(),
            exit_code: None,
            pc: station.pc.clone(),
            frames: None,
            stutters: Vec::new(),
            freezes: Vec::new(),
            drivers: Vec::new(),
            usb: Vec::new(),
            incidents: Vec::new(),
            changes: Vec::new(),
            lost_events: 0,
            gpu_power_polled: false,
            samples: Vec::new(),
        };
        let limit = match mode {
            Mode::Game => None,
            Mode::Benchmark => Some(BENCHMARK_S),
            Mode::Latency => Some(LATENCY_S),
        };
        *lock(&LATENCY) = Some(LatencyLog::new(freq, kernel::modules()));
        let trace = kernel::start().ok();
        if let Some(g) = &game {
            *lock(&FRAMES) = Some(FrameLog::default());
            // Without frames there is still everything else.
            let _ = crate::fps::record(g.pid, &g.exe, &g.name);
        }
        let recording = Recording {
            file: ActiveFile::create(&capture).ok(),
            process: game.as_ref().and_then(|g| Process::open(g.pid)),
            game,
            trace,
            usb: Watcher::start(),
            start,
            freq,
            limit_s: limit.unwrap_or(MAX_S),
            purges: crate::memory::load_counters().purge_count,
            error_window: None,
            capture,
        };
        with_state(|s| {
            s.phase = Phase::Recording;
            s.since = Some(Instant::now());
            s.limit_s = limit;
            s.stutters = 0;
            s.worst_driver = None;
        });
        if mode == Mode::Benchmark {
            beep();
        }
        Ok(recording)
    }

    fn seconds(&self, tick: i64) -> f32 {
        ((tick - self.start) as f64 / self.freq.max(1) as f64) as f32
    }

    fn elapsed(&self) -> f64 {
        clock().map_or(self.capture.duration_s, |(now, _)| f64::from(self.seconds(now)))
    }

    /// Until the game ends, the time is up or the user stops it. `None`: this
    /// is not the game after all.
    fn run(&mut self, station: &mut Station, known: &[Known]) -> Option<Ended> {
        let mut next = Instant::now();
        let mut n = 0u32;
        let ended = loop {
            n += 1;
            next += TICK;
            let now = Instant::now();
            if now.saturating_duration_since(next) > ASLEEP {
                next = now;
            }
            let wait = next.saturating_duration_since(now);
            let gone = match &self.process {
                Some(p) => p.wait(wait.as_millis() as u32),
                None => {
                    std::thread::sleep(wait);
                    self.game.as_ref().is_some_and(|g| station.programs.gone(g.pid))
                }
            };
            if gone {
                break Ended::Exit;
            }
            self.sample(station, n);
            if stopped() || n >= self.limit_s {
                break Ended::Stopped;
            }
            if self.is_not_the_game(n, known) {
                return None;
            }
        };
        self.capture.duration_s = self.elapsed();
        self.capture.exit_code = self.process.as_ref().filter(|_| ended == Ended::Exit).and_then(Process::exit_code);
        Some(ended)
    }

    /// It shows no frames, and either another known game is in front (this was
    /// its launcher) or nothing but its full-screen window suggested a game.
    fn is_not_the_game(&self, n: u32, known: &[Known]) -> bool {
        let Some(g) = &self.game else { return false };
        if n > HANDOFF_S || !n.is_multiple_of(HANDOFF_EVERY) || has_frames() {
            return false;
        }
        (!g.known && n >= PROVE_IT_S) || known_in_front(known).is_some_and(|other| other.pid != g.pid)
    }

    fn sample(&mut self, station: &mut Station, n: u32) {
        let (machine, gpu) = station.sensors.read();
        let gpu = gpu.unwrap_or_default();
        if n % PROGRAMS_EVERY == 1 {
            station.programs.refresh(self.game.as_ref().map(|g| g.pid));
        }
        let purges = crate::memory::load_counters().purge_count;
        let mut s = Sample {
            t: self.elapsed() as f32,
            focused: self.game.as_ref().is_none_or(|g| process::foreground_pid() == Some(g.pid)),
            cpu: machine.cpu,
            cpu_core: machine.cpu_core,
            cpu_speed: machine.cpu_speed,
            cpu_temp: machine.cpu_temp,
            other: station.programs.busiest.clone(),
            ram_free_mb: machine.ram_free_mb,
            commit: machine.commit,
            paging: machine.paging,
            disk_ms: machine.disk_ms,
            gpu: gpu.usage,
            gpu_temp: gpu.temp,
            gpu_hotspot: gpu.hotspot,
            gpu_mhz: gpu.mhz,
            gpu_watts: gpu.watts,
            gpu_hot: gpu.hot,
            vram: gpu.vram_used_mb.zip(gpu.vram_total_mb).filter(|v| v.1 > 0.0).map(|(used, total)| (used * 100.0 / total).min(100.0)),
            purged: purges != self.purges,
            ..Default::default()
        };
        self.purges = purges;
        self.capture.gpu_power_polled |= machine.gpu_power_polled;

        let mut stutters = 0;
        if let Some(f) = lock(&FRAMES).as_mut() {
            let second = f.take_second();
            s.fps = second.fps();
            s.worst_ms = s.fps.map(|_| second.worst_ms);
            stutters = f.stutter_count() as u32;
            s.stutters = second.stutters;
        }
        let mut worst = None;
        let mut unknown = 0;
        if self.trace.is_some()
            && let Some(l) = lock(&LATENCY).as_mut()
        {
            s.driver_ms = Some(l.take_second().worst_ms);
            worst = l.worst().map(|(name, ms)| (name.to_string(), ms));
            if n.is_multiple_of(MODULES_EVERY) {
                unknown = l.take_unknown();
            }
        }
        // A driver loaded after the start, usually the game's anti-cheat.
        if unknown > 0 {
            let modules = kernel::modules();
            if let Some(l) = lock(&LATENCY).as_mut() {
                l.set_modules(modules);
            }
        }
        for (tick, name, connected) in self.usb.as_ref().map(Watcher::take).unwrap_or_default() {
            self.capture.usb.push(UsbEvent { t: self.seconds(tick), name, connected });
        }

        with_state(|st| {
            st.now = Some(s.clone());
            st.stutters = stutters;
            st.worst_driver = worst.map(|(name, ms)| WorstDriver { label: label(&name, None), name, ms });
        });
        if let Some(f) = self.file.as_mut() {
            let _ = f.append(&s);
            if n.is_multiple_of(SYNC_EVERY) {
                f.sync();
            }
        }
        self.capture.samples.push(s);
        self.capture.duration_s = self.elapsed();
        if n.is_multiple_of(SAVE_EVERY) {
            // Copies, so the threads that feed them wait as little as possible.
            let latency = lock(&LATENCY).clone();
            self.collect(latency, false);
            self.save_progress();
        }
    }

    fn save_progress(&mut self) {
        if let Some(f) = &self.file {
            let _ = f.update(&mut self.capture);
        }
    }

    /// Bring the capture up to date with the frames and the drivers. `ended`:
    /// the game no longer needs the disk, so drivers can be looked up on it.
    fn collect(&mut self, latency: Option<LatencyLog>, ended: bool) {
        let play = analysis::playing(&self.capture.samples);
        for (s, p) in self.capture.samples.iter_mut().zip(&play) {
            s.stutters = if *p { s.stutters } else { 0 };
        }
        // The sample that covers a moment is the first one taken after it.
        let samples = &self.capture.samples;
        let while_playing = |t: f32| play.get(samples.partition_point(|s| s.t < t)).copied().unwrap_or(true);
        let mut stutters = Vec::new();
        if let Some(f) = lock(&FRAMES).as_ref() {
            stutters = f.stutters().iter().filter(|s| while_playing(self.seconds(s.end))).copied().collect();
            let mut freezes: Vec<(f32, f32)> = f.freezes().iter().map(|(end, s)| (self.seconds(*end), *s)).filter(|f| while_playing(f.0)).collect();
            freezes.sort_by(|a, b| b.1.total_cmp(&a.1));
            freezes.truncate(MAX_FREEZES);
            self.capture.freezes = freezes;
            self.capture.frames = f.summary().map(|mut sum| {
                // Counted against the frames right before, not the whole recording.
                sum.stutters = stutters.len() as u64;
                sum
            });
        }
        self.capture.stutters = stutters.iter().map(|s| (self.seconds(s.end), s.ms)).collect();
        if let Some(t) = &self.trace {
            self.capture.lost_events = t.lost();
        }
        if let Some(l) = latency {
            self.capture.drivers = drivers(&l, &stutters, self.capture.duration_s, ended);
        }
    }

    /// Fill in Windows' records about this recording, once. Returns whether the
    /// game's own error window showed up in the meantime.
    fn read_events(&mut self, ended: Ended) -> bool {
        if let Some(seen) = self.error_window {
            return seen;
        }
        with_state(|s| s.phase = Phase::Analysing);
        let since = self.capture.started - BEFORE_S;
        // A crash takes a few seconds to be written down; a normal exit leaves nothing to wait for.
        let patience = match (ended, self.capture.exit_code) {
            (Ended::Exit, Some(0)) => 3,
            (Ended::Exit, _) => 12,
            _ => 0,
        };
        let mut error_window = false;
        for i in 0..=patience {
            let found = events::incidents(&events::read(since, unix_now()));
            error_window |= process::foreground().is_some_and(|f| crate::games::file_name_lower(&f.path).contains("crash"));
            let explained = found.iter().any(|i| {
                matches!(i.kind, IncidentKind::AppCrash | IncidentKind::AppHang) && i.app.is_some() && i.app == self.capture.exe
            });
            self.capture.incidents = found;
            if explained || i == patience {
                break;
            }
            std::thread::sleep(TICK);
        }
        self.error_window = Some(error_window);
        error_window
    }

    /// Stop everything that feeds the recording.
    fn stop_sources(&mut self) -> Option<LatencyLog> {
        if let Some(g) = &self.game {
            crate::fps::release(g.pid);
        }
        self.usb = None;
        if let Some(t) = &self.trace {
            self.capture.lost_events = t.lost();
        }
        self.trace = None;
        lock(&LATENCY).take()
    }

    fn discard(mut self) {
        self.stop_sources();
        lock(&FRAMES).take();
        super::report::clear_active();
    }
}

fn finish(mut r: Recording, ended: Ended) -> Result<String> {
    if r.capture.mode == Mode::Benchmark && ended == Ended::Stopped && !stopped() {
        beep();
    }
    with_state(|s| s.phase = Phase::Analysing);
    let latency = r.stop_sources();
    r.collect(latency, true);
    lock(&FRAMES).take();
    r.save_progress();
    let error_window = r.read_events(ended);
    conclude(r.capture, ended, error_window)
}

fn label(name: &str, path: Option<&str>) -> String {
    if name == super::latency::UNKNOWN {
        return "driver desconhecido".into();
    }
    knowledge::driver(name)
        .1
        .map(str::to_string)
        .or_else(|| path.and_then(|p| process::file_description(&real_path(p))))
        .unwrap_or_else(|| name.to_string())
}

/// `\SystemRoot\System32\drivers\x.sys` or `\??\C:\x.sys` as a normal path.
fn real_path(kernel: &str) -> String {
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    match kernel.get(..12).filter(|p| p.eq_ignore_ascii_case(r"\SystemRoot\")) {
        Some(_) => format!(r"{windows}\{}", &kernel[12..]),
        None => kernel.strip_prefix(r"\??\").unwrap_or(kernel).to_string(),
    }
}

/// The drivers worth showing: slowest first, plus any that explains a stutter.
/// `look_up`: read the names of unfamiliar ones from their files.
fn drivers(log: &LatencyLog, stutters: &[super::frames::Stutter], seconds: f64, look_up: bool) -> Vec<Driver> {
    let explained = log.explain(stutters);
    let mut all: Vec<Driver> = log
        .drivers()
        .into_iter()
        .map(|d| Driver {
            name: d.name.clone(),
            label: String::new(),
            isr: d.isr,
            dpc: d.dpc,
            max_ms: log.max_ms(d),
            load: log.total_ms(d) / (seconds.max(1.0) * 1000.0) * 100.0,
            over_1ms: d.over_1ms,
            stutters: explained.iter().find(|e| e.0 == d.name).map_or(0, |e| e.1),
        })
        .collect();
    all.sort_by_key(|d| std::cmp::Reverse(d.stutters > 0));
    // The one with the most interrupts matters for the USB rule even when it is quick.
    let busiest = all.iter().max_by_key(|d| d.isr).cloned();
    all.truncate(MAX_DRIVERS);
    if let Some(b) = busiest.filter(|b| !all.iter().any(|d| d.name == b.name)) {
        all.push(b);
    }
    let paths = log.drivers();
    for d in &mut all {
        d.label = label(&d.name, paths.iter().find(|p| look_up && p.name == d.name).map(|p| p.path.as_str()));
    }
    all.sort_by(|a, b| b.max_ms.total_cmp(&a.max_ms));
    all
}

/// Processor use of every program, to spot the one working behind the game.
struct Programs {
    sys: System,
    threads: f32,
    busiest: Option<(String, f32)>,
}

impl Programs {
    fn new() -> Programs {
        let threads = std::thread::available_parallelism().map_or(1.0, |n| n.get() as f32);
        let mut p = Programs { sys: System::new(), threads, busiest: None };
        // Use is measured between two readings.
        p.refresh(None);
        p
    }

    fn refresh(&mut self, game: Option<u32>) {
        self.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_cpu());
        // Browsers and the like spread their work over many processes.
        let mut by_name: std::collections::HashMap<String, f32> = std::collections::HashMap::new();
        for (pid, p) in self.sys.processes() {
            let pid = pid.as_u32();
            if pid != 0 && Some(pid) != game {
                *by_name.entry(p.name().to_string_lossy().to_lowercase()).or_default() += p.cpu_usage() / self.threads;
            }
        }
        self.busiest = by_name.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).filter(|b| b.1 >= 1.0);
    }

    fn gone(&self, pid: u32) -> bool {
        self.sys.process(sysinfo::Pid::from_u32(pid)).is_none()
    }
}
