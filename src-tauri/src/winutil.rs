//! Chris Titus Tech's WinUtil (https://christitus.com/win), opened on request in
//! its own PowerShell window. Vektor is elevated, so the window is too, which is
//! what WinUtil needs. The script is downloaded fresh from christitus.com each
//! time; Vektor does not ship or check it.

use crate::error::Result;

pub const SCRIPT_URL: &str = "https://christitus.com/win";

#[cfg(windows)]
pub fn open() -> Result<()> {
    use std::os::windows::process::CommandExt;

    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    std::process::Command::new(crate::win::system_exe(crate::win::POWERSHELL))
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &format!("irm {SCRIPT_URL} | iex")])
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()?;
    Ok(())
}

#[cfg(not(windows))]
pub fn open() -> Result<()> {
    Err(crate::error::Error::Unsupported)
}
