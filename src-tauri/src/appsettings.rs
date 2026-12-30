//! App preferences at `%ProgramData%\Vektor\settings.json`. Autostart is a
//! Task Scheduler logon task with highest privileges, so the elevated app starts
//! without a UAC prompt (a Run key cannot elevate).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::journal;
use crate::win::files;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub autostart: bool,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    /// Look for new releases at startup and every few hours (never installs by itself).
    pub auto_update: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self { autostart: false, start_minimized: false, close_to_tray: true, auto_update: true }
    }
}

fn path() -> PathBuf {
    journal::data_dir().join("settings.json")
}

fn parse(bytes: &[u8]) -> AppSettings {
    serde_json::from_slice(bytes).unwrap_or_default()
}

/// Settings file only (no system queries) — cheap, used by lib.rs at startup.
pub fn load() -> AppSettings {
    std::fs::read(path()).map(|b| parse(&b)).unwrap_or_default()
}

/// Settings with `autostart` reflecting the real scheduled task.
pub fn load_checked() -> Result<AppSettings> {
    let mut s = load();
    s.autostart = task::exists();
    Ok(s)
}

pub fn save(s: AppSettings) -> Result<AppSettings> {
    if s.autostart != task::exists() {
        if s.autostart { task::create()? } else { task::delete()? }
    }
    files::write_atomic(&path(), &serde_json::to_vec_pretty(&s)?)?;
    load_checked()
}

/// Autostart task. Written out in full because `schtasks /Create` cannot change
/// Windows' defaults, and those are wrong for a program that stays open: it would be
/// stopped after three days or when the charger is unplugged, not start on battery,
/// and run with below-normal priority, which games opened from Vektor inherit.
#[cfg_attr(not(windows), allow(dead_code))]
fn task_definition(exe: &str, user_sid: &str) -> String {
    let exe = exe.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>grilo.net</Author>
    <Description>Abre o Vektor quando entras no Windows.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user_sid}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user_sid}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>--minimized</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// The user switched the task off in Windows' Task Scheduler (`xml` is its definition).
#[cfg_attr(not(windows), allow(dead_code))]
fn switched_off(xml: &str) -> bool {
    xml.split_once("<Settings>").is_some_and(|(_, s)| s.contains("<Enabled>false</Enabled>"))
}

#[cfg(windows)]
mod task {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::PWSTR;

    use super::*;
    use crate::error::Error;

    const NAME: &str = "Vektor";

    fn schtasks(args: &[&str]) -> Result<std::process::Output> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new(crate::win::system_exe("schtasks.exe"))
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| Error::msg(format!("Não foi possível executar o schtasks: {e}")))
    }

    /// Definition of the task in Windows now; None when there is no task.
    pub fn current() -> Option<String> {
        let out = schtasks(&["/Query", "/TN", NAME, "/XML"]).ok().filter(|o| o.status.success())?;
        // Announced as UTF-16 but usually sent as plain text. Only ASCII is looked for.
        Some(String::from_utf8_lossy(&out.stdout).replace('\0', ""))
    }

    pub fn exists() -> bool {
        schtasks(&["/Query", "/TN", NAME]).is_ok_and(|o| o.status.success())
    }

    fn user_sid() -> Result<String> {
        let err = |e: windows::core::Error| Error::msg(format!("utilizador do Windows: {e}"));
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).map_err(err)?;
            let mut len = 0u32;
            // Only asks for the size.
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
            let mut buf = vec![0u64; (len as usize).div_ceil(8)]; // aligned for TOKEN_USER
            let read = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr().cast()), len, &mut len);
            let _ = CloseHandle(token);
            read.map_err(err)?;
            // SAFETY: the call above filled `buf` with a TOKEN_USER and the SID it points to.
            let sid = (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid;
            let mut text = PWSTR::null();
            ConvertSidToStringSidW(sid, &mut text).map_err(err)?;
            let s = text.to_string();
            LocalFree(Some(HLOCAL(text.0.cast())));
            s.map_err(|e| Error::msg(format!("utilizador do Windows: {e}")))
        }
    }

    pub fn create() -> Result<()> {
        let exe = std::env::current_exe()?;
        let xml = task_definition(&exe.to_string_lossy(), &user_sid()?);
        let utf16: Vec<u8> = std::iter::once(0xFEFF).chain(xml.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        let file = journal::data_dir().join("autostart.xml");
        files::write_atomic(&file, &utf16)?;
        let out = schtasks(&["/Create", "/TN", NAME, "/XML", &file.to_string_lossy(), "/F"]);
        let _ = std::fs::remove_file(&file);
        if out?.status.success() { Ok(()) } else { Err(Error::msg("Não foi possível criar a tarefa de arranque automático")) }
    }

    pub fn delete() -> Result<()> {
        if schtasks(&["/Delete", "/TN", NAME, "/F"])?.status.success() {
            Ok(())
        } else {
            Err(Error::msg("Não foi possível remover a tarefa de arranque automático"))
        }
    }
}

#[cfg(not(windows))]
mod task {
    use super::Result;
    use crate::error::Error;

    pub fn current() -> Option<String> {
        None
    }
    pub fn exists() -> bool {
        false
    }
    pub fn create() -> Result<()> {
        Err(Error::Unsupported)
    }
    pub fn delete() -> Result<()> {
        Err(Error::Unsupported)
    }
}

/// After an install or update of Vektor: the task opens it from the folder it is in
/// now, with today's settings. One the user switched off in Windows is left alone.
pub fn refresh_autostart() {
    let wanted = match task::current() {
        Some(xml) => !switched_off(&xml),
        // By default a newer setup uninstalls the old version first, and its task.
        None => load().autostart,
    };
    if wanted {
        let _ = task::create();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_partial_file() {
        assert_eq!(parse(b"garbage"), AppSettings::default());
        let s = parse(br#"{"startMinimized":true}"#);
        assert!(s.start_minimized && s.close_to_tray && !s.autostart && s.auto_update);
    }

    #[test]
    fn task_stays_open_and_escapes_the_path() {
        let xml = task_definition(r"D:\Jogos & Apps\Vektor\vektor.exe", "S-1-5-21-1-2-3-1001");
        assert!(xml.contains(r"<Command>D:\Jogos &amp; Apps\Vektor\vektor.exe</Command>"));
        assert_eq!(xml.matches("<UserId>S-1-5-21-1-2-3-1001</UserId>").count(), 2);
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(!switched_off(&xml));
    }

    #[test]
    fn knows_a_task_switched_off_in_windows() {
        let xml = |trigger: bool, settings: bool| {
            format!("<Triggers><Enabled>{trigger}</Enabled></Triggers><Settings><Enabled>{settings}</Enabled></Settings>")
        };
        assert!(switched_off(&xml(true, false)));
        assert!(!switched_off(&xml(false, true)));
    }
}
