//! The game's process: recognising it by the window the user is looking at,
//! noticing the moment it ends and reading its exit code. Nothing in the
//! process is read or changed; the handle only allows waiting and querying.

use std::path::Path;

use crate::games::{detect, exe, file_name_lower};

/// The window in front.
#[derive(Debug, Clone, PartialEq)]
pub struct Foreground {
    pub pid: u32,
    /// Full path of its executable.
    pub path: String,
    /// Covers a whole monitor and has no title bar.
    pub fullscreen: bool,
}

/// A game Vektor knows, recognised by its executable or by its folder. The
/// folder matters: many games are started by a launcher next to the real one
/// (Assetto Corsa's `AssettoCorsa.exe` opens `acs.exe`).
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub name: String,
    /// File name, lowercase.
    pub exe: Option<String>,
    pub dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub pid: u32,
    /// File name, lowercase.
    pub exe: String,
    pub name: String,
    /// In the library or in the Game Mode list. Otherwise only its full-screen window gives it away.
    pub known: bool,
}

/// Programs that fill the screen without being games.
const NOT_GAMES: &[&str] = &[
    "vektor.exe", "chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "brave.exe", "vivaldi.exe", "arc.exe", "vlc.exe",
    "mpc-hc64.exe", "mpc-be64.exe", "potplayermini64.exe", "mpv.exe", "spotify.exe", "discord.exe", "teams.exe", "ms-teams.exe",
    "zoom.exe", "slack.exe", "whatsapp.exe", "telegram.exe", "obs64.exe", "powerpnt.exe", "winword.exe", "excel.exe", "code.exe",
    "devenv.exe", "photoshop.exe", "adobe premiere pro.exe", "resolve.exe", "steam.exe", "steamwebhelper.exe",
    "epicgameslauncher.exe", "battle.net.exe", "eadesktop.exe", "ubisoftconnect.exe", "galaxyclient.exe", "riotclientux.exe",
    "playnite.fullscreenapp.exe", "parsecd.exe", "moonlight.exe", "anydesk.exe", "teamviewer.exe", "wallpaper32.exe",
    "wallpaper64.exe", "kodi.exe", "plex.exe", "plex htpc.exe",
    // Overlays and screen capture draw over the whole screen.
    "nvidia overlay.exe", "nvidia share.exe", "nvidia app.exe", "rtss.exe", "msiafterburner.exe", "overwolf.exe",
    "overwolfoverlay.exe", "medal.exe", "gamebar.exe", "snippingtool.exe", "sharex.exe", "lightshot.exe", "greenshot.exe",
    "flameshot.exe", "signalrgb.exe",
];

/// The game in front, if that is what it is.
pub fn identify(fg: &Foreground, known: &[Known]) -> Option<Game> {
    let exe = file_name_lower(&fg.path);
    if NOT_GAMES.contains(&exe.as_str()) || !exe.ends_with(".exe") {
        return None;
    }
    let stem = exe.trim_end_matches(".exe");
    let by_exe = known.iter().find(|k| k.exe.as_deref() == Some(exe.as_str()));
    let by_dir = || {
        known.iter().find(|k| {
            k.dir.as_deref().is_some_and(|d| detect::is_inside(Path::new(&fg.path), Path::new(d))) && !exe::skipped_file(stem)
        })
    };
    if let Some(k) = by_exe.or_else(by_dir) {
        return Some(Game { pid: fg.pid, exe, name: k.name.clone(), known: true });
    }
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    if !fg.fullscreen || detect::is_inside(Path::new(&fg.path), Path::new(&windir)) || exe::skipped_file(stem) {
        return None;
    }
    let name = file_description(&fg.path).unwrap_or_else(|| {
        let file = fg.path.rsplit(['\\', '/']).next().unwrap_or(&fg.path);
        file.get(..file.len().saturating_sub(4)).unwrap_or(file).to_string()
    });
    Some(Game { pid: fg.pid, exe, name, known: false })
}

/// Every game Vektor knows: the Game Mode list first, then the library.
pub fn known_games() -> Vec<Known> {
    let mut out: Vec<Known> = crate::session::load_config()
        .games
        .into_iter()
        .map(|g| Known { name: g.name, exe: Some(g.exe), dir: None })
        .collect();
    for g in crate::games::list(false).unwrap_or_default() {
        // A game added by hand can sit in any folder, so only its executable counts.
        let dir = g.install_dir.filter(|_| g.source != crate::games::Source::Manual);
        out.push(Known { name: g.name, exe: g.exe.as_deref().map(file_name_lower), dir });
    }
    out
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT, STILL_ACTIVE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        QueryFullProcessImageNameW, WaitForSingleObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, WS_CAPTION,
    };
    use windows::core::{HSTRING, PWSTR};

    use super::Foreground;

    /// Open handle to the game, kept so its PID cannot be reused and its exit code stays readable.
    pub struct Process(HANDLE);

    // SAFETY: a process handle can be used from any thread.
    unsafe impl Send for Process {}

    impl Process {
        pub fn open(pid: u32) -> Option<Process> {
            // SAFETY: plain call; the handle is closed on drop.
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) }.ok().map(Process)
        }

        /// Wait up to `ms` for the process to end. True once it has.
        pub fn wait(&self, ms: u32) -> bool {
            // SAFETY: valid handle.
            match unsafe { WaitForSingleObject(self.0, ms) } {
                WAIT_OBJECT_0 => true,
                WAIT_TIMEOUT => false,
                // Anti-cheats can take the right to wait away from the handle.
                _ => {
                    std::thread::sleep(std::time::Duration::from_millis(u64::from(ms)));
                    self.exit_code().is_some_and(|c| c != STILL_ACTIVE.0 as u32)
                }
            }
        }

        /// Exit code; only meaningful after [`Process::wait`] returned true.
        pub fn exit_code(&self) -> Option<u32> {
            let mut code = 0u32;
            // SAFETY: valid handle and out-pointer.
            unsafe { GetExitCodeProcess(self.0, &mut code) }.ok().map(|()| code)
        }

        fn path(&self) -> Option<String> {
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            // SAFETY: `buf` holds `len` characters.
            unsafe { QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
            Some(String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]))
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: opened in `open`, closed once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    fn covers_monitor(hwnd: HWND) -> bool {
        let mut w = RECT::default();
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: valid window handle and out-pointers.
        unsafe {
            // A maximised program with a hidden taskbar also covers the monitor, but keeps its title bar.
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            if style & WS_CAPTION.0 == WS_CAPTION.0 || GetWindowRect(hwnd, &mut w).is_err() {
                return false;
            }
            if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
                return false;
            }
        }
        let m = info.rcMonitor;
        w.left <= m.left && w.top <= m.top && w.right >= m.right && w.bottom >= m.bottom
    }

    pub fn foreground_pid() -> Option<u32> {
        let mut pid = 0u32;
        // SAFETY: plain calls; a null window yields no process.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_invalid() {
                return None;
            }
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        (pid != 0).then_some(pid)
    }

    pub fn foreground() -> Option<Foreground> {
        let pid = foreground_pid()?;
        let path = Process::open(pid)?.path()?;
        // SAFETY: plain call.
        let hwnd = unsafe { GetForegroundWindow() };
        Some(Foreground { pid, path, fullscreen: !hwnd.is_invalid() && covers_monitor(hwnd) })
    }

    pub fn file_description(path: &str) -> Option<String> {
        let path = HSTRING::from(path);
        // SAFETY: the buffer has the size Windows asked for, and VerQueryValueW
        // returns pointers into it, read before it is freed.
        unsafe {
            let size = GetFileVersionInfoSizeW(&path, None);
            if size == 0 {
                return None;
            }
            let mut buf = vec![0u8; size as usize];
            GetFileVersionInfoW(&path, None, size, buf.as_mut_ptr().cast()).ok()?;
            let query = |key: &str| {
                let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
                let ok = VerQueryValueW(buf.as_ptr().cast(), &HSTRING::from(key), &mut p, &mut len).as_bool();
                (ok && !p.is_null() && len > 0).then_some((p, len as usize))
            };
            let (p, len) = query(r"\VarFileInfo\Translation")?;
            if len < 4 {
                return None;
            }
            let lang = p.cast::<[u16; 2]>().read_unaligned();
            let (p, len) = query(&format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", lang[0], lang[1]))?;
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(p.cast::<u16>(), len));
            let text = text.trim_end_matches('\0').trim().to_string();
            (!text.is_empty()).then_some(text)
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Foreground;

    pub struct Process(());

    impl Process {
        pub fn open(_: u32) -> Option<Process> {
            None
        }
        pub fn wait(&self, _: u32) -> bool {
            true
        }
        pub fn exit_code(&self) -> Option<u32> {
            None
        }
    }

    pub fn foreground_pid() -> Option<u32> {
        None
    }
    pub fn foreground() -> Option<Foreground> {
        None
    }
    pub fn file_description(_: &str) -> Option<String> {
        None
    }
}

pub use imp::{Process, file_description, foreground, foreground_pid};

#[cfg(test)]
mod tests {
    use super::*;

    fn fg(path: &str, fullscreen: bool) -> Foreground {
        Foreground { pid: 7, path: path.into(), fullscreen }
    }

    fn library() -> Vec<Known> {
        vec![
            Known { name: "Counter-Strike 2".into(), exe: Some("cs2.exe".into()), dir: None },
            Known {
                name: "Assetto Corsa".into(),
                exe: Some("assettocorsa.exe".into()),
                dir: Some(r"D:\Steam\steamapps\common\assettocorsa".into()),
            },
        ]
    }

    #[cfg(windows)]
    #[test]
    fn the_exit_code_outlives_the_process() {
        let mut child = std::process::Command::new("cmd").args(["/c", "exit -1073741819"]).spawn().unwrap();
        let p = Process::open(child.id()).unwrap();
        assert!(p.wait(20_000));
        child.wait().unwrap();
        assert_eq!(p.exit_code(), Some(0xC000_0005));
        assert!(p.wait(0));
        assert!(Process::open(0).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn descriptions_come_from_the_file() {
        assert!(file_description(r"C:\Windows\System32\kernel32.dll").is_some_and(|d| !d.is_empty() && !d.contains('\0')));
        assert_eq!(file_description(r"C:\nao-existe.dll"), None);
    }

    #[test]
    fn known_by_executable() {
        let g = identify(&fg(r"E:\x\CS2.exe", false), &library()).unwrap();
        assert_eq!((g.name.as_str(), g.exe.as_str(), g.known), ("Counter-Strike 2", "cs2.exe", true));
    }

    #[test]
    fn known_by_folder_even_with_another_executable() {
        let g = identify(&fg(r"D:\Steam\steamapps\common\assettocorsa\acs.exe", false), &library()).unwrap();
        assert_eq!((g.name.as_str(), g.exe.as_str()), ("Assetto Corsa", "acs.exe"));
        // ...but not its crash reporter or uninstaller.
        assert!(identify(&fg(r"D:\Steam\steamapps\common\assettocorsa\CrashReporter.exe", false), &library()).is_none());
    }

    #[test]
    fn unknown_games_need_the_whole_screen() {
        let path = r"C:\Program Files (x86)\iRacing\iRacingSim64DX11.exe";
        assert!(identify(&fg(path, false), &library()).is_none());
        let g = identify(&fg(path, true), &library()).unwrap();
        assert_eq!((g.name.as_str(), g.known), ("iRacingSim64DX11", false));
    }

    #[test]
    fn full_screen_programs_that_are_not_games() {
        for p in [r"C:\Program Files\Google\Chrome\Application\chrome.exe", r"C:\Windows\explorer.exe", r"C:\Windows\System32\LockApp.exe", r"C:\x\vektor.exe"] {
            assert!(identify(&fg(p, true), &library()).is_none(), "{p}");
        }
    }
}
