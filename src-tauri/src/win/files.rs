//! File helpers: safe writes, and the backup/restore used by the journal.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::Result;
use crate::journal::{self, Undo};

/// Replace `path` with `bytes` in one step, creating its folder if needed. Whoever
/// reads it finds the old contents or the new ones, even if the PC goes down halfway.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = write_beside(path, bytes)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

/// Write `bytes` to a temporary file next to `path` and return where it is.
pub fn write_beside(path: &Path, bytes: &[u8]) -> Result<PathBuf> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    // Without this a power cut can leave the renamed file in place but empty:
    // the new name reaches the disk before the contents do.
    f.sync_all()?;
    Ok(tmp)
}

/// Known folder (Program Files, Desktop...) as Windows has it now. Environment
/// variables are not used: any program can change them for the user.
#[cfg(windows)]
pub fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: SHGetKnownFolderPath returns a CoTaskMemAlloc'd PWSTR we free below.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// The folder `path` was in is gone but its drive is there: the game was removed, so
/// there is nothing to put back. A drive that is just unplugged does not count.
fn folder_removed(path: &Path) -> bool {
    path.parent().is_some_and(|dir| !dir.exists()) && path.ancestors().last().is_some_and(Path::exists)
}

/// Restore `path` from `backup`, or delete `path` when `backup` is None
/// (meaning Vektor created the file).
pub fn restore(path: &Path, backup: Option<&Path>) -> Result<()> {
    if folder_removed(path) {
        if let Some(b) = backup {
            let _ = std::fs::remove_file(b);
        }
        return Ok(());
    }
    match backup {
        Some(b) => {
            if path.exists() {
                set_readonly(path, false)?;
            }
            std::fs::copy(b, path)?;
            // Backup is no longer needed once restored. A copy of a read-only file is
            // read-only too, and Windows would not delete it like that.
            let _ = set_readonly(b, false);
            let _ = std::fs::remove_file(b);
            Ok(())
        }
        None => match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                set_readonly(path, false)?;
                std::fs::remove_file(path)?;
                Ok(())
            }
            Err(e) => Err(e.into()),
        },
    }
}

pub fn set_readonly(path: &Path, readonly: bool) -> Result<()> {
    let mut perms = std::fs::metadata(path)?.permissions();
    if perms.readonly() != readonly {
        perms.set_readonly(readonly);
        std::fs::set_permissions(path, perms)?;
    }
    Ok(())
}

/// Back up `path` (if it exists) into the journal backup dir and record an
/// `Undo::File` step under `tweak_id`. Call before overwriting or creating `path`.
#[allow(dead_code)] // shared helper for modules that rewrite user files
pub fn backup_journaled(tweak_id: &str, path: &Path) -> Result<()> {
    let backup = if path.exists() {
        let dir = journal::backup_dir();
        std::fs::create_dir_all(&dir)?;
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let b: PathBuf = dir.join(format!("{stamp}-{file}.bak"));
        std::fs::copy(path, &b)?;
        Some(b)
    } else {
        None
    };
    journal::record(tweak_id, Undo::File { path: path.to_path_buf(), backup })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vektor-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn atomic_write_replaces_and_leaves_nothing_behind() {
        let d = scratch("atomic");
        let p = d.join("new folder").join("a.json");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn restore_puts_the_backup_back() {
        let d = scratch("restore");
        let (file, bak) = (d.join("autoexec.cfg"), d.join("1.bak"));
        std::fs::write(&file, b"changed").unwrap();
        std::fs::write(&bak, b"original").unwrap();
        restore(&file, Some(&bak)).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"original");
        // Created by Vektor: undoing removes it, twice is fine.
        restore(&file, None).unwrap();
        restore(&file, None).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    /// The game was uninstalled: undoing its config must succeed, or the change
    /// would sit in Restaurar for ever.
    #[test]
    fn a_removed_folder_has_nothing_to_restore() {
        let d = scratch("removed");
        let bak = d.join("1.bak");
        std::fs::write(&bak, b"original").unwrap();
        let gone = d.join("game").join("cfg").join("autoexec.cfg");
        restore(&gone, Some(&bak)).unwrap();
        restore(&gone, None).unwrap();
        assert!(!gone.exists() && !bak.exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    /// ...but with the folder there, a lost backup is still an error.
    #[test]
    fn a_lost_backup_is_reported() {
        let d = scratch("lost");
        let file = d.join("a.cfg");
        std::fs::write(&file, b"changed").unwrap();
        assert!(restore(&file, Some(&d.join("missing.bak"))).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"changed");
        std::fs::remove_dir_all(d).unwrap();
    }
}
