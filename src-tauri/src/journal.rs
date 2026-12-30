//! Rollback journal: every change Vektor makes is recorded here *before* it is
//! applied, so it can be undone even after a crash or reboot.
//! Stored at `%ProgramData%\Vektor\journal.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::win::files;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum Hive {
    Hkcu,
    Hklm,
}

/// Registry value snapshot (only the types Vektor writes).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "data", rename_all = "lowercase")]
pub enum RegValue {
    Dword(u32),
    Qword(u64),
    Sz(String),
    /// REG_MULTI_SZ (e.g. gateway lists).
    MultiSz(Vec<String>),
    /// REG_BINARY (e.g. StartupApproved flags).
    Binary(Vec<u8>),
}

/// One reversible step. Undo runs in reverse order of recording.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Undo {
    /// Restore `previous` or delete the value when it did not exist.
    RegistryValue { hive: Hive, key: String, name: String, previous: Option<RegValue> },
    /// Re-activate `previous_guid`, delete `created_guid` if Vektor created it.
    PowerPlan { previous_guid: String, created_guid: Option<String> },
    /// Restore service start type and running state.
    Service { name: String, previous_start: u32, was_running: bool },
    /// Restore file from `backup`, or delete `path` when `backup` is None (file was created).
    File { path: PathBuf, backup: Option<PathBuf> },
    /// Restore the read-only attribute.
    FileReadonly { path: PathBuf, was_readonly: bool },
    /// Re-import the saved NVIDIA "Base Profile" snapshot (.nip) in replace mode.
    NvidiaBaseProfile { snapshot: PathBuf },
    /// Stop and delete the VektorMemory service.
    MemoryService,
    /// Restore a display mode changed for the game session.
    DisplayMode { device: String, width: u32, height: u32, refresh: u32 },
    /// Restore digital vibrance (0..100 scale) on a display.
    Vibrance { device: String, previous: i32 },
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct JournalFile {
    /// tweak id -> undo steps in application order
    entries: BTreeMap<String, Vec<Undo>>,
}

static LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- dated change log ----------

/// When an optimization was applied or reverted, for the before/after view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeEvent {
    pub date: String,
    pub id: String,
    pub applied: bool,
}

const MAX_EVENTS: usize = 500;
/// Game Mode's per-session changes come and go with every game: not optimizations.
const NOT_LOGGED: &[&str] = &["game-session"];

fn log_path() -> PathBuf {
    data_dir().join("changes.json")
}

fn parse_log(bytes: &[u8]) -> Vec<ChangeEvent> {
    let mut v: Vec<ChangeEvent> = serde_json::from_slice(bytes).unwrap_or_default();
    v.retain(|e| !e.id.is_empty() && e.id.len() <= 200 && e.date.len() <= 40);
    v
}

/// Oldest first.
pub fn change_log() -> Vec<ChangeEvent> {
    let _g = lock();
    std::fs::read(log_path()).map(|b| parse_log(&b)).unwrap_or_default()
}

/// Caller holds LOCK. Failing to log never fails the change itself.
fn log_event(id: &str, applied: bool) {
    if NOT_LOGGED.contains(&id) {
        return;
    }
    let mut v = std::fs::read(log_path()).map(|b| parse_log(&b)).unwrap_or_default();
    v.push(ChangeEvent { date: crate::memory::now_iso8601(), id: id.to_string(), applied });
    if v.len() > MAX_EVENTS {
        v.drain(..v.len() - MAX_EVENTS);
    }
    let _ = files::write_atomic(&log_path(), &serde_json::to_vec(&v).unwrap_or_default());
}

pub fn data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        let base = std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
        base.join("Vektor")
    }
    #[cfg(not(windows))]
    {
        std::env::temp_dir().join("vektor")
    }
}

/// Directory for file backups made before overwriting user files.
pub fn backup_dir() -> PathBuf {
    data_dir().join("backups")
}

fn path() -> PathBuf {
    data_dir().join("journal.json")
}

fn copy_of(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

/// A PC that crashes at the wrong moment can leave the journal unreadable. Without
/// it nothing could be undone or applied any more, so fall back to the second copy
/// and, failing that, start a new one (the damaged file is kept for support).
fn load_from(path: &Path) -> Result<JournalFile> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(JournalFile::default()),
        Err(e) => return Err(e.into()),
    };
    let e = match serde_json::from_slice(&bytes) {
        Ok(j) => return Ok(j),
        Err(e) => e,
    };
    // Intact, but written by a newer Vektor: leave it for that version to undo.
    if serde_json::from_slice::<serde_json::Value>(&bytes).is_ok() {
        return Err(e.into());
    }
    if let Some(j) = std::fs::read(copy_of(path)).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        return Ok(j);
    }
    std::fs::rename(path, path.with_extension("json.damaged"))?;
    Ok(JournalFile::default())
}

fn save_to(path: &Path, j: &JournalFile) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(j)?;
    files::write_atomic(path, &bytes)?;
    // Best effort: the journal itself is already safe.
    let _ = files::write_atomic(&copy_of(path), &bytes);
    Ok(())
}

fn load() -> Result<JournalFile> {
    load_from(&path())
}

fn save(j: &JournalFile) -> Result<()> {
    save_to(&path(), j)
}

/// Record an undo step for `tweak_id`. Call this BEFORE making the change.
pub fn record(tweak_id: &str, undo: Undo) -> Result<()> {
    let _g = lock();
    let mut j = load()?;
    let new = !j.entries.contains_key(tweak_id);
    j.entries.entry(tweak_id.to_string()).or_default().push(undo);
    save(&j)?;
    if new {
        log_event(tweak_id, true);
    }
    Ok(())
}

/// Drop the entries for `tweak_id` without running them (the change was undone by hand).
pub fn forget(tweak_id: &str) -> Result<()> {
    let _g = lock();
    let mut j = load()?;
    if j.entries.remove(tweak_id).is_some() {
        save(&j)?;
        log_event(tweak_id, false);
    }
    Ok(())
}

/// Undo steps recorded for `tweak_id`, oldest first.
pub fn steps(tweak_id: &str) -> Vec<Undo> {
    let _g = lock();
    load().ok().and_then(|mut j| j.entries.remove(tweak_id)).unwrap_or_default()
}

pub fn is_applied(tweak_id: &str) -> bool {
    let _g = lock();
    load().map(|j| j.entries.contains_key(tweak_id)).unwrap_or(false)
}

pub fn applied_ids() -> Vec<String> {
    let _g = lock();
    load().map(|j| j.entries.keys().cloned().collect()).unwrap_or_default()
}

/// Undo every step recorded for `tweak_id` (reverse order). Steps that fail are
/// kept in the journal so a later retry can finish the job.
pub fn revert(tweak_id: &str) -> Result<()> {
    let steps = {
        let _g = lock();
        let j = load()?;
        j.entries.get(tweak_id).cloned().unwrap_or_default()
    };
    let mut failed = Vec::new();
    let mut first_err = None;
    for step in steps.into_iter().rev() {
        if let Err(e) = crate::undo::run(&step) {
            failed.insert(0, step);
            first_err.get_or_insert(e);
        }
    }
    let _g = lock();
    let mut j = load()?;
    if failed.is_empty() {
        if j.entries.remove(tweak_id).is_some() {
            log_event(tweak_id, false);
        }
    } else {
        j.entries.insert(tweak_id.to_string(), failed);
    }
    save(&j)?;
    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

pub fn revert_all() -> Result<()> {
    let mut first_err = None;
    for id in applied_ids().into_iter().rev() {
        if let Err(e) = revert(&id) {
            first_err.get_or_insert(e);
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod storage_tests {
    use super::*;

    fn entry(j: &mut JournalFile, id: &str) {
        j.entries.insert(id.into(), vec![Undo::MemoryService]);
    }

    #[test]
    fn a_damaged_journal_falls_back_to_the_copy_then_to_empty() {
        let dir = std::env::temp_dir().join(format!("vektor-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("journal.json");
        assert!(load_from(&path).unwrap().entries.is_empty(), "no journal yet");

        let mut j = JournalFile::default();
        entry(&mut j, "power-plan");
        save_to(&path, &j).unwrap();
        entry(&mut j, "hags");
        save_to(&path, &j).unwrap();

        // What a power cut leaves behind: the right size, full of zeros.
        std::fs::write(&path, [0u8; 64]).unwrap();
        assert_eq!(load_from(&path).unwrap().entries.len(), 2, "nothing may be lost");

        std::fs::write(copy_of(&path), b"").unwrap();
        assert!(load_from(&path).unwrap().entries.is_empty());
        assert!(!path.exists() && dir.join("journal.json.damaged").exists());
        // ...and it works again from here.
        save_to(&path, &j).unwrap();
        assert_eq!(load_from(&path).unwrap().entries.len(), 2);

        // Going back to an older Vektor must not throw away what the newer one recorded.
        let newer = br#"{"entries":{"x":[{"kind":"not-invented-yet"}]}}"#;
        std::fs::write(&path, newer).unwrap();
        assert!(load_from(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), newer);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod change_log_tests {
    use super::*;

    #[test]
    fn untrusted_log() {
        assert!(parse_log(b"nope").is_empty());
        let v = parse_log(br#"[{"date":"2026-12-01T10:00:00Z","id":"power-plan","applied":true},{"date":"x","id":"","applied":true}]"#);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].id, "power-plan");
    }
}
