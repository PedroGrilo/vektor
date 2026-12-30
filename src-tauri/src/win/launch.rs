//! Starting programs for the user. Whatever Vektor starts directly is elevated like
//! Vektor itself. For Steam that means every game opened from it runs as administrator,
//! out of reach of Discord's push-to-talk and of overlays.

use std::path::Path;

use crate::error::Result;

/// Run `exe` with `args` as the signed-in user, with the rights and the priority a
/// program opened from the desktop has.
pub fn as_user(exe: &Path, args: &[&str]) -> Result<()> {
    imp::as_user(exe, args)
}

/// Command line in the form Windows programs parse back into the same arguments.
#[cfg_attr(not(windows), allow(dead_code))]
fn command_line(exe: &str, args: &[&str]) -> String {
    let mut line = format!("\"{exe}\"");
    for a in args {
        line.push(' ');
        if !a.is_empty() && !a.contains([' ', '\t', '"']) {
            line.push_str(a);
            continue;
        }
        // Backslashes are literal except before a quote, where they are doubled.
        line.push('"');
        let mut slashes = 0;
        for c in a.chars() {
            if c == '"' {
                line.push_str(&"\\".repeat(slashes + 1));
            }
            slashes = if c == '\\' { slashes + 1 } else { 0 };
            line.push(c);
        }
        line.push_str(&"\\".repeat(slashes));
        line.push('"');
    }
    line
}

#[cfg(windows)]
mod imp {
    use std::path::Path;

    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        DuplicateTokenEx, SecurityImpersonation, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY,
        TOKEN_DUPLICATE, TOKEN_QUERY, TokenPrimary,
    };
    use windows::Win32::System::Threading::{
        CREATE_PROCESS_LOGON_FLAGS, CreateProcessWithTokenW, NORMAL_PRIORITY_CLASS, OpenProcess, OpenProcessToken,
        PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    use windows::core::{HSTRING, PWSTR};

    use super::command_line;
    use crate::error::{Error, Result};

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// The desktop (Explorer) runs with the user's normal token: borrow it.
    fn user_token() -> windows::core::Result<Handle> {
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid));
            let shell = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?);
            let mut token = HANDLE::default();
            OpenProcessToken(shell.0, TOKEN_DUPLICATE, &mut token)?;
            let token = Handle(token);
            let mut primary = HANDLE::default();
            let access = TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_DUPLICATE | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID;
            DuplicateTokenEx(token.0, access, None, SecurityImpersonation, TokenPrimary, &mut primary)?;
            Ok(Handle(primary))
        }
    }

    pub fn as_user(exe: &Path, args: &[&str]) -> Result<()> {
        let err = |e: windows::core::Error| Error::msg(format!("{}: {}", exe.display(), e.message()));
        let token = user_token().map_err(err)?;
        let line = command_line(&exe.to_string_lossy(), args);
        let mut line: Vec<u16> = line.encode_utf16().chain(Some(0)).collect();
        let dir = HSTRING::from(exe.parent().unwrap_or(exe).as_os_str());
        let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut process = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessWithTokenW(
                token.0,
                CREATE_PROCESS_LOGON_FLAGS(0),
                &HSTRING::from(exe.as_os_str()),
                Some(PWSTR(line.as_mut_ptr())),
                // Said outright: a Vektor started by the Task Scheduler may be below normal.
                NORMAL_PRIORITY_CLASS,
                None,
                &dir,
                &startup,
                &mut process,
            )
            .map_err(err)?;
            let _ = CloseHandle(process.hThread);
            let _ = CloseHandle(process.hProcess);
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use crate::error::{Error, Result};

    pub fn as_user(_: &Path, _: &[&str]) -> Result<()> {
        Err(Error::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::command_line;

    #[test]
    fn quotes_only_what_needs_it() {
        assert_eq!(
            command_line(r"C:\Program Files (x86)\Steam\steam.exe", &["-applaunch", "730", "+fps_max", "0"]),
            r#""C:\Program Files (x86)\Steam\steam.exe" -applaunch 730 +fps_max 0"#
        );
        assert_eq!(command_line("a.exe", &["b c", "", r"d e\", r#"f"g"#]), r#""a.exe" "b c" "" "d e\\" "f\"g""#);
    }
}
