//! Low-level Windows helpers.
#[cfg(windows)]
pub mod adl;
#[cfg(windows)]
pub mod etw;
pub mod files;
pub mod launch;
pub mod power;
#[cfg(windows)]
pub mod privilege;
pub mod registry;
pub mod restore_point;
pub mod services;

/// `C:\Windows`. Not from %WINDIR%: any program can change that for the user, and
/// Vektor would run, or clean, what it finds there as administrator.
pub fn windows_dir() -> std::path::PathBuf {
    #[cfg(windows)]
    if let Some(d) = files::known_folder(&windows::Win32::UI::Shell::FOLDERID_Windows) {
        return d;
    }
    std::path::PathBuf::from(r"C:\Windows")
}

/// Windows PowerShell 5.1, relative to System32.
#[cfg(windows)]
pub const POWERSHELL: &str = r"WindowsPowerShell\v1.0\powershell.exe";

/// Full path of a program that comes with Windows. Started by its name alone, a file
/// with the same name in Vektor's own folder would run instead, as administrator:
/// for the portable exe that folder is usually Downloads.
#[cfg(windows)]
pub fn system_exe(name: &str) -> std::path::PathBuf {
    windows_dir().join("System32").join(name)
}
