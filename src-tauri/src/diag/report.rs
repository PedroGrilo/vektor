//! A diagnosis: what is recorded, what is concluded and how both are kept.
//!
//! Reports live in `%ProgramData%\Vektor\diag`, one JSON file each. While a
//! recording runs, a copy of it is kept on disk too (`diag-active.*`): if the
//! whole PC goes down, that copy is what the next start of Vektor analyses.
//!
//! Nothing personal goes in: file names without folders, device names without
//! serial numbers.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::events::Incident;
use super::usb::UsbEvent;
use crate::error::{Error, Result};
use crate::fps::stats::Summary;
use crate::journal::data_dir;

const MAX_REPORTS: usize = 20;
/// Larger files were not written by Vektor.
const MAX_FILE: u64 = 8 << 20;
/// Points of the chart in a finished report.
const TIMELINE_POINTS: usize = 240;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Follow a game until it closes, crashes or the user stops.
    Game,
    /// Three minutes of a game, to compare before and after a change.
    Benchmark,
    /// One minute of driver latency, without a game.
    Latency,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// The game was closed normally.
    Closed,
    /// Stopped by the user, or the test reached its time.
    Stopped,
    Crash,
    Hang,
    BlueScreen,
    PowerLoss,
    /// Somebody, or an update, restarted the PC during the game.
    Restarted,
    /// Vektor was closed during the recording. Also what a recording says until it ends.
    #[default]
    Interrupted,
}

/// One second of the recording. `None`: not measured.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Sample {
    /// Seconds since the start.
    pub t: f32,
    /// The game was the window in front.
    pub focused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<f32>,
    /// Slowest frame, ms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worst_ms: Option<f32>,
    pub stutters: u32,
    /// % of the whole processor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f32>,
    /// % of the busiest core.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_core: Option<f32>,
    /// % of the processor's base speed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_speed: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_temp: Option<f32>,
    /// Busiest program besides the game, and its % of the processor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other: Option<(String, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ram_free_mb: Option<f32>,
    /// % of RAM plus page file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<f32>,
    /// Pages read back from disk per second.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paging: Option<f32>,
    /// Average time of a disk read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_ms: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_temp: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_hotspot: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_mhz: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_watts: Option<f32>,
    /// The graphics card was slowing down because of heat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_hot: Option<bool>,
    /// % of the video memory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vram: Option<f32>,
    /// Longest single driver call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub driver_ms: Option<f32>,
    /// Vektor's own memory cleaner ran in this second.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub purged: bool,
}

/// What a driver did during the recording.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Driver {
    /// File name, lowercase.
    pub name: String,
    /// What it is, for people.
    pub label: String,
    pub isr: u64,
    pub dpc: u64,
    /// Longest single call.
    pub max_ms: f64,
    /// % of one core.
    pub load: f64,
    /// Calls of 1 ms or more.
    pub over_1ms: u32,
    /// Stutters that happened while this driver held a core.
    pub stutters: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Pc {
    pub os: String,
    pub cpu: String,
    pub gpu: String,
    pub gpu_driver: Option<String>,
    pub ram_gb: f64,
}

/// An optimization applied or reverted in Vektor shortly before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentChange {
    pub date: String,
    pub title: String,
    pub applied: bool,
}

/// Everything recorded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capture {
    pub id: String,
    pub mode: Mode,
    pub date: String,
    /// Unix seconds.
    pub started: f64,
    pub duration_s: f64,
    pub game: Option<String>,
    /// File name, lowercase.
    pub exe: Option<String>,
    #[serde(default)]
    pub outcome: Outcome,
    pub exit_code: Option<u32>,
    #[serde(default)]
    pub pc: Pc,
    pub frames: Option<Summary>,
    /// (when it ended in seconds since the start, ms). Dropped from finished reports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stutters: Vec<(f32, f32)>,
    /// Gaps of over a second without a frame: (end, seconds).
    #[serde(default)]
    pub freezes: Vec<(f32, f32)>,
    #[serde(default)]
    pub drivers: Vec<Driver>,
    #[serde(default)]
    pub usb: Vec<UsbEvent>,
    #[serde(default)]
    pub incidents: Vec<Incident>,
    #[serde(default)]
    pub changes: Vec<RecentChange>,
    /// Kernel events Windows had to throw away.
    #[serde(default)]
    pub lost_events: u64,
    /// MSI Afterburner was polling the graphics card's power draw.
    #[serde(default)]
    pub gpu_power_polled: bool,
    #[serde(default)]
    pub samples: Vec<Sample>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Critical,
    Warning,
    Good,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

/// Page of Vektor that helps with a finding, by its id in the UI (`PageId`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Page {
    Optimize,
    Startup,
    Memory,
    Nvidia,
    /// Game Mode.
    Game,
    /// Undo what Vektor changed.
    Restore,
}

/// One conclusion, most important first in the report. Texts in PT-PT.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: String,
    pub severity: Severity,
    pub confidence: Confidence,
    pub title: String,
    /// The evidence.
    pub detail: String,
    pub actions: Vec<String>,
    pub page: Option<Page>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// Its `samples` are averaged down to the points of the chart.
    #[serde(flatten)]
    pub capture: Capture,
    pub findings: Vec<Finding>,
    /// What this test could not see.
    pub notes: Vec<String>,
}

/// A line of the history.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Head {
    pub id: String,
    pub mode: Mode,
    pub date: String,
    pub duration_s: f64,
    pub game: Option<String>,
    pub outcome: Outcome,
    pub severity: Severity,
    pub verdict: String,
    pub frames: Option<Summary>,
    /// Slowest driver call, ms.
    pub worst_driver_ms: Option<f64>,
    pub gpu_temp: Option<f32>,
    pub cpu_temp: Option<f32>,
}

/// Highest value of a field over the recording.
pub fn peak(samples: &[Sample], field: impl Fn(&Sample) -> Option<f32>) -> Option<f32> {
    samples.iter().filter_map(field).max_by(f32::total_cmp)
}

impl Report {
    pub fn head(&self) -> Head {
        let c = &self.capture;
        let top = self.findings.first();
        Head {
            id: c.id.clone(),
            mode: c.mode,
            date: c.date.clone(),
            duration_s: c.duration_s,
            game: c.game.clone(),
            outcome: c.outcome,
            severity: top.map_or(Severity::Info, |f| f.severity),
            verdict: top.map(|f| f.title.clone()).unwrap_or_default(),
            frames: c.frames.clone(),
            worst_driver_ms: c.drivers.iter().map(|d| d.max_ms).max_by(f64::total_cmp),
            gpu_temp: peak(&c.samples, |s| s.gpu_temp),
            cpu_temp: peak(&c.samples, |s| s.cpu_temp),
        }
    }
}

/// Merge the seconds into at most `points` for the chart: averages for load and
/// FPS, the worst value for anything where a peak matters.
pub fn timeline(samples: &[Sample], points: usize) -> Vec<Sample> {
    let size = samples.len().div_ceil(points.max(1)).max(1);
    if size == 1 {
        return samples.to_vec();
    }
    samples
        .chunks(size)
        .map(|c| {
            let max = |f: fn(&Sample) -> Option<f32>| peak(c, f);
            let mean = |f: fn(&Sample) -> Option<f32>| {
                let v: Vec<f32> = c.iter().filter_map(f).collect();
                (!v.is_empty()).then(|| v.iter().sum::<f32>() / v.len() as f32)
            };
            Sample {
                t: c[0].t,
                focused: c.iter().filter(|s| s.focused).count() * 2 >= c.len(),
                fps: mean(|s| s.fps),
                worst_ms: max(|s| s.worst_ms),
                stutters: c.iter().map(|s| s.stutters).sum(),
                cpu: mean(|s| s.cpu),
                cpu_core: mean(|s| s.cpu_core),
                cpu_speed: mean(|s| s.cpu_speed),
                cpu_temp: max(|s| s.cpu_temp),
                other: c.iter().filter_map(|s| s.other.clone()).max_by(|a, b| a.1.total_cmp(&b.1)),
                ram_free_mb: c.iter().filter_map(|s| s.ram_free_mb).min_by(f32::total_cmp),
                commit: max(|s| s.commit),
                paging: max(|s| s.paging),
                disk_ms: max(|s| s.disk_ms),
                gpu: mean(|s| s.gpu),
                gpu_temp: max(|s| s.gpu_temp),
                gpu_hotspot: max(|s| s.gpu_hotspot),
                gpu_mhz: mean(|s| s.gpu_mhz),
                gpu_watts: max(|s| s.gpu_watts),
                gpu_hot: c.iter().filter_map(|s| s.gpu_hot).reduce(|a, b| a || b),
                vram: max(|s| s.vram),
                driver_ms: max(|s| s.driver_ms),
                purged: c.iter().any(|s| s.purged),
            }
        })
        .collect()
}

/// Turn a finished recording and its conclusions into what is stored.
pub fn finish(mut capture: Capture, findings: Vec<Finding>, notes: Vec<String>) -> Report {
    capture.samples = timeline(&capture.samples, TIMELINE_POINTS);
    capture.stutters = Vec::new();
    Report { capture, findings, notes }
}

// ---------- finished reports ----------

fn dir() -> PathBuf {
    data_dir().join("diag")
}

/// Ids are made by Vektor ("d" and digits); anything else could point outside the folder.
fn valid_id(id: &str) -> bool {
    id.len() <= 32 && id.strip_prefix('d').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn path_of(id: &str) -> Result<PathBuf> {
    if !valid_id(id) {
        return Err(Error::InvalidInput("diagnóstico desconhecido".into()));
    }
    Ok(dir().join(format!("{id}.json")))
}

fn write_json<T: Serialize>(path: &Path, v: &T) -> Result<()> {
    crate::win::files::write_atomic(path, &serde_json::to_vec(v)?)
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX_FILE);
    small.then(|| std::fs::read(path).ok()).flatten().and_then(|b| serde_json::from_slice(&b).ok())
}

/// Ids of the stored reports, newest first.
fn ids_in(dir: &Path) -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").filter(|id| valid_id(id)).map(str::to_string))
        .collect();
    // They are timestamps: longer or higher is newer.
    ids.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| b.cmp(a)));
    ids
}

pub fn save(r: &Report) -> Result<()> {
    write_json(&path_of(&r.capture.id)?, r)?;
    for old in ids_in(&dir()).into_iter().skip(MAX_REPORTS) {
        let _ = std::fs::remove_file(dir().join(format!("{old}.json")));
    }
    Ok(())
}

pub fn load(id: &str) -> Result<Report> {
    read_json(&path_of(id)?).ok_or_else(|| Error::Unavailable("este diagnóstico já não existe".into()))
}

/// File name and content of the newest reports, for the support bundle.
pub fn newest(n: usize) -> Vec<(String, Vec<u8>)> {
    let file = |id: String| {
        let name = format!("{id}.json");
        std::fs::read(dir().join(&name)).ok().map(|b| (name, b))
    };
    ids_in(&dir()).into_iter().take(n).filter_map(file).collect()
}

pub fn history() -> Vec<Head> {
    ids_in(&dir()).iter().filter_map(|id| load(id).ok()).map(|r| r.head()).collect()
}

pub fn delete(id: &str) -> Result<()> {
    match std::fs::remove_file(path_of(id)?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

// ---------- the recording in progress ----------

fn active_path() -> PathBuf {
    data_dir().join("diag-active.json")
}

fn samples_path() -> PathBuf {
    data_dir().join("diag-active.jsonl")
}

/// The copy on disk of the recording in progress.
pub struct ActiveFile {
    samples: File,
}

impl ActiveFile {
    /// Replaces any older one. `c` has no samples yet.
    pub fn create(c: &Capture) -> Result<ActiveFile> {
        std::fs::create_dir_all(data_dir())?;
        let samples = File::create(samples_path())?;
        write_json(&active_path(), c)?;
        Ok(ActiveFile { samples })
    }

    /// Everything but the samples, which are appended as they come.
    pub fn update(&self, c: &mut Capture) -> Result<()> {
        let samples = std::mem::take(&mut c.samples);
        let written = write_json(&active_path(), c);
        c.samples = samples;
        written
    }

    pub fn append(&mut self, s: &Sample) -> Result<()> {
        let mut line = serde_json::to_vec(s)?;
        line.push(b'\n');
        self.samples.write_all(&line)?;
        Ok(())
    }

    /// Make Windows write it to the disk now, so it survives a power cut.
    pub fn sync(&self) {
        let _ = self.samples.sync_data();
    }
}

pub fn clear_active() {
    let _ = std::fs::remove_file(active_path());
    let _ = std::fs::remove_file(samples_path());
}

/// Lines cut short, or filled with zeros by a power cut, are skipped.
fn parse_samples(bytes: &[u8]) -> Vec<Sample> {
    bytes.split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice(l).ok()).collect()
}

/// A recording that never got to its end.
pub fn leftover() -> Option<Capture> {
    let mut c: Capture = read_json(&active_path())?;
    if !valid_id(&c.id) {
        return None;
    }
    c.samples = std::fs::read(samples_path()).map(|b| parse_samples(&b)).unwrap_or_default();
    if let Some(last) = c.samples.last() {
        c.duration_s = c.duration_s.max(f64::from(last.t));
    }
    Some(c)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn capture(mode: Mode) -> Capture {
        Capture {
            id: "d1".into(),
            mode,
            date: "2026-12-30T20:00:00Z".into(),
            started: 1_798_660_800.0,
            duration_s: 600.0,
            game: Some("Assetto Corsa".into()),
            exe: Some("acs.exe".into()),
            outcome: Outcome::Closed,
            exit_code: Some(0),
            pc: Pc { cpu: "AMD Ryzen 7 5800X".into(), gpu: "NVIDIA GeForce RTX 3070".into(), ram_gb: 32.0, ..Default::default() },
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
        }
    }

    #[test]
    fn ids_cannot_leave_the_folder() {
        assert!(valid_id("d1798660800123"));
        for bad in ["", "d", "1", "d1/../x", "..", "d1.json", r"d1\x", "dabc", &format!("d{}", "1".repeat(40))] {
            assert!(!valid_id(bad), "{bad}");
        }
        assert!(load("../journal").is_err());
        assert!(delete("..\\x").is_err());
    }

    #[test]
    fn newest_reports_first() {
        let dir = std::env::temp_dir().join(format!("vektor-diag-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["d99.json", "d100.json", "d101.json", "x.json", "d5.json.tmp"] {
            std::fs::write(dir.join(n), "{}").unwrap();
        }
        assert_eq!(ids_in(&dir), ["d101", "d100", "d99"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_timeline_keeps_the_peaks() {
        let samples: Vec<Sample> = (0..1000)
            .map(|i| Sample {
                t: i as f32,
                focused: true,
                fps: Some(100.0),
                stutters: u32::from(i == 500),
                gpu_temp: Some(if i == 777 { 91.0 } else { 70.0 }),
                gpu_hot: Some(i == 777),
                ram_free_mb: Some(if i == 3 { 200.0 } else { 8000.0 }),
                ..Default::default()
            })
            .collect();
        let v = timeline(&samples, 240);
        assert!(v.len() <= 240, "{}", v.len());
        assert_eq!(v.iter().map(|s| s.stutters).sum::<u32>(), 1);
        assert_eq!(peak(&v, |s| s.gpu_temp), Some(91.0));
        assert!(v.iter().any(|s| s.gpu_hot == Some(true)));
        assert!(v.iter().any(|s| s.ram_free_mb == Some(200.0)));
        assert_eq!(v[0].cpu_temp, None);
        assert_eq!(timeline(&samples[..100], 240).len(), 100);
        assert!(timeline(&[], 240).is_empty());
    }

    #[test]
    fn reports_survive_a_round_trip() {
        let mut c = capture(Mode::Game);
        c.samples = vec![Sample { t: 1.0, fps: Some(143.5), other: Some(("chrome.exe".into(), 12.0)), ..Default::default() }];
        c.stutters = vec![(1.0, 40.0)];
        c.frames = Some(Summary { frames: 100, duration_s: 1.0, avg_fps: 100.0, p1_fps: 80.0, p01_fps: 60.0, stutters: 1 });
        let r = finish(c, Vec::new(), vec!["nota".into()]);
        assert!(r.capture.stutters.is_empty());
        let back: Report = serde_json::from_slice(&serde_json::to_vec(&r).unwrap()).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn a_power_cut_can_damage_the_last_line() {
        let good = serde_json::to_string(&Sample { t: 3.0, ..Default::default() }).unwrap();
        let mut b = format!("{good}\n{good}\n{{\"t\":4.0,\"fo").into_bytes();
        b.extend([0u8; 64]);
        assert_eq!(parse_samples(&b).len(), 2);
        assert!(parse_samples(b"").is_empty());
    }
}
