//! Privileges an elevated token holds but has to switch on before use.

use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_PRIVILEGES, TOKEN_PRIVILEGES_ATTRIBUTES, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::PCWSTR;

use crate::error::{Error, Result};

/// Enable `name` for this process. `Ok(false)` when the token does not hold it.
pub fn enable(name: PCWSTR) -> Result<bool> {
    set(name, SE_PRIVILEGE_ENABLED)
}

/// Switch it off again.
pub fn disable(name: PCWSTR) -> Result<bool> {
    set(name, TOKEN_PRIVILEGES_ATTRIBUTES(0))
}

fn set(name: PCWSTR, attributes: TOKEN_PRIVILEGES_ATTRIBUTES) -> Result<bool> {
    // SAFETY: `name` is a NUL-terminated constant, every pointer is a live local
    // and the token handle is closed on all paths.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)
            .map_err(|e| Error::msg(format!("OpenProcessToken: {e}")))?;
        let result = (|| {
            let mut luid = LUID::default();
            LookupPrivilegeValueW(None, name, &mut luid).map_err(|e| Error::msg(format!("LookupPrivilegeValue: {e}")))?;
            let tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: attributes }],
            };
            AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None)
                .map_err(|e| Error::msg(format!("AdjustTokenPrivileges: {e}")))?;
            // The call succeeds even when the token does not hold the privilege;
            // only the last error (read right away) tells the two cases apart.
            Ok(GetLastError() != ERROR_NOT_ALL_ASSIGNED)
        })();
        let _ = CloseHandle(token);
        result
    }
}
