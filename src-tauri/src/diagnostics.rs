//! Support bundle: a zip on the Desktop with system info, applied tweaks, the
//! rollback journal, the last diagnoses and Vektor's own state files. Steam
//! identities are redacted.

use std::io::Write;
use std::path::PathBuf;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::error::{Error, Result};
use crate::journal;

/// State files copied verbatim when present.
const STATE_FILES: &[&str] = &[
    "journal.json",
    "memory.json",
    "memory-status.json",
    "session.json",
    "settings.json",
    "benchmarks.json",
];

/// Newest diagnosis reports included.
const DIAGNOSES: usize = 3;

#[cfg(windows)]
fn desktop_dir() -> Option<PathBuf> {
    crate::win::files::known_folder(&windows::Win32::UI::Shell::FOLDERID_Desktop)
}

#[cfg(not(windows))]
fn desktop_dir() -> Option<PathBuf> {
    None
}

/// CS2 detection without Steam account identities.
fn redacted_cs2() -> serde_json::Value {
    match crate::cs2::detect() {
        Ok(c) => serde_json::json!({
            "steamPath": c.steam_path,
            "gamePath": c.game_path,
            "installed": c.installed,
            "running": c.running,
            "userCount": c.users.len(),
            "launchOptions": c.launch_options,
            "updateRequired": c.update_required,
            "buildId": c.build_id,
        }),
        Err(e) => serde_json::json!({ "error": e.to_string() }),
    }
}

fn to_json<T: serde::Serialize>(r: Result<T>) -> Vec<u8> {
    let v = match r {
        Ok(v) => serde_json::to_value(v).unwrap_or(serde_json::Value::Null),
        Err(e) => serde_json::json!({ "error": e.to_string() }),
    };
    serde_json::to_vec_pretty(&v).unwrap_or_default()
}

/// Backups of CS2 configs are recorded with their path, which has the number of the
/// Steam account in it (`userdata\39734272\730`): leave it out.
fn redact_steam_ids(text: &str) -> String {
    let mut parts = text.split("userdata");
    let mut out = parts.next().unwrap_or_default().to_string();
    for p in parts {
        let id = p.trim_start_matches(['\\', '/']);
        out.push_str("userdata");
        out.push_str(&p[..p.len() - id.len()]);
        let rest = id.trim_start_matches(|c: char| c.is_ascii_digit());
        out.push_str(if rest.len() < id.len() { "(conta)" } else { "" });
        out.push_str(rest);
    }
    out
}

fn file_name(timestamp: &str) -> String {
    let safe: String = timestamp.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    format!("Vektor-diagnostico-{safe}.zip")
}

/// Writes a zip to the Desktop and returns its path.
pub fn export() -> Result<String> {
    let dir = desktop_dir().unwrap_or_else(journal::data_dir);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(file_name(&crate::memory::now_iso8601()));

    let zip_err = |e: zip::result::ZipError| Error::msg(format!("Erro ao criar o zip: {e}"));
    let mut zip = ZipWriter::new(std::fs::File::create(&path)?);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut add = |name: &str, data: &[u8]| -> Result<()> {
        zip.start_file(name, opts).map_err(zip_err)?;
        zip.write_all(data)?;
        Ok(())
    };

    add("version.txt", env!("CARGO_PKG_VERSION").as_bytes())?;
    add("system.json", &to_json(crate::system::info()))?;
    add("tweaks.json", &to_json(Ok(crate::tweaks::list())))?;
    add("cs2.json", &serde_json::to_vec_pretty(&redacted_cs2())?)?;
    for f in STATE_FILES {
        if let Ok(bytes) = std::fs::read(journal::data_dir().join(f)) {
            add(f, redact_steam_ids(&String::from_utf8_lossy(&bytes)).as_bytes())?;
        }
    }
    for (name, bytes) in crate::diag::newest(DIAGNOSES) {
        add(&format!("diag/{name}"), &bytes)?;
    }
    zip.finish().map_err(zip_err)?;
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_accounts_are_left_out() {
        let journal = r#"{"path":"D:\\Steam\\userdata\\39734272\\730\\local\\cfg\\cs2_video.txt"},{"path":"C:/Steam/userdata/7/config"}"#;
        assert_eq!(
            redact_steam_ids(journal),
            r#"{"path":"D:\\Steam\\userdata\\(conta)\\730\\local\\cfg\\cs2_video.txt"},{"path":"C:/Steam/userdata/(conta)/config"}"#
        );
        assert_eq!(redact_steam_ids("nada de userdata aqui"), "nada de userdata aqui");
    }

    #[test]
    fn file_name_is_safe() {
        assert_eq!(file_name("2026-10-16T09:30:00Z"), "Vektor-diagnostico-2026-10-16T09-30-00Z.zip");
    }
}
