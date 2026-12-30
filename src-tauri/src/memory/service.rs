//! `VektorMemory` service: runtime (SCM-launched) and install/uninstall/query (app side).

use crate::error::Result;

#[cfg(windows)]
mod imp {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::{Duration, Instant};

    use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86};
    use windows_service::service::{
        Service, ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept, ServiceErrorControl,
        ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod, ServiceInfo, ServiceStartType,
        ServiceState, ServiceStatus, ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
    use windows_service::{define_windows_service, service_dispatcher};

    use super::super::{
        SERVICE_ARG, SERVICE_DESCRIPTION, SERVICE_DISPLAY, SERVICE_NAME, load_config, load_counters, now_iso8601,
        nt, save_counters, should_purge,
    };
    use crate::error::{Error, Result};
    use crate::games::detect::is_inside;
    use crate::win::files;

    const ERROR_SERVICE_DOES_NOT_EXIST: i32 = 1060;
    const MIN_PURGE_GAP: Duration = Duration::from_secs(10);
    /// The heartbeat is only for the UI, so it is written at most this often
    /// (purges and error changes are written immediately).
    const HEARTBEAT_EVERY: Duration = Duration::from_secs(30);

    fn win_err(e: windows_service::Error) -> Error {
        Error::msg(format!("Serviço {SERVICE_NAME}: {e}"))
    }

    // ---------- runtime ----------

    define_windows_service!(ffi_service_main, service_main);

    pub fn run_as_service() {
        // Fails when not started by the SCM; nothing useful to do then.
        let _ = service_dispatcher::start(SERVICE_NAME, ffi_service_main);
    }

    fn service_main(_args: Vec<OsString>) {
        let _ = run_service();
    }

    fn status(state: ServiceState, accept: ServiceControlAccept) -> ServiceStatus {
        ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: accept,
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::default(),
            process_id: None,
        }
    }

    fn run_service() -> windows_service::Result<()> {
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let handle = service_control_handler::register(SERVICE_NAME, move |ev| match ev {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                let _ = stop_tx.send(());
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        })?;
        handle.set_service_status(status(
            ServiceState::Running,
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        ))?;

        let mut last_purge: Option<Instant> = None;
        let mut last_saved: Option<Instant> = None;
        let mut counters = load_counters();
        loop {
            let cfg = load_config();
            let before = counters.clone();
            // Every failure is recorded: a service that silently skips its work is
            // indistinguishable from one with nothing to do.
            let outcome = nt::memory_lists().and_then(|lists| {
                let gap_ok = last_purge.is_none_or(|t| t.elapsed() >= MIN_PURGE_GAP);
                if gap_ok && should_purge(&cfg, lists.standby_bytes, lists.free_bytes) {
                    last_purge = Some(Instant::now());
                    nt::purge_standby_list()?;
                    counters.purge_count += 1;
                    counters.last_purge = Some(now_iso8601());
                }
                Ok(())
            });
            counters.last_error = outcome.err().map(|e| e.to_string());
            let changed = counters != before;
            if changed || last_saved.is_none_or(|t| t.elapsed() >= HEARTBEAT_EVERY) {
                counters.last_check = Some(now_iso8601());
                let _ = save_counters(&counters);
                last_saved = Some(Instant::now());
            }
            match stop_rx.recv_timeout(Duration::from_secs(cfg.interval_sec)) {
                Err(RecvTimeoutError::Timeout) => continue,
                Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
            }
        }

        handle.set_service_status(status(ServiceState::Stopped, ServiceControlAccept::empty()))?;
        Ok(())
    }

    // ---------- management (from the elevated app) ----------

    fn manager(access: ServiceManagerAccess) -> Result<ServiceManager> {
        ServiceManager::local_computer(None::<&str>, access).map_err(win_err)
    }

    fn is_missing(e: &windows_service::Error) -> bool {
        matches!(e, windows_service::Error::Winapi(io) if io.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST))
    }

    pub fn query() -> Result<(bool, bool)> {
        let m = manager(ServiceManagerAccess::CONNECT)?;
        match m.open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS) {
            Ok(s) => {
                let st = s.query_status().map_err(win_err)?;
                Ok((true, st.current_state == ServiceState::Running))
            }
            Err(e) if is_missing(&e) => Ok((false, false)),
            Err(e) => Err(win_err(e)),
        }
    }

    // ---------- where the service runs from ----------
    //
    // It runs as LocalSystem, so whoever can replace its program owns the PC. Program
    // Files is the one place only administrators can write to. When Vektor itself is
    // somewhere else (the installer lets you pick any folder, and Lite also comes as a
    // portable exe) the service runs from a copy made there.

    /// Program Files and Program Files (x86).
    fn protected_dirs() -> Vec<PathBuf> {
        [&FOLDERID_ProgramFiles, &FOLDERID_ProgramFilesX86].into_iter().filter_map(files::known_folder).collect()
    }

    fn copy_path() -> Result<PathBuf> {
        files::known_folder(&FOLDERID_ProgramFiles)
            .map(|d| d.join(SERVICE_NAME).join(format!("{SERVICE_NAME}.exe")))
            .ok_or_else(|| Error::msg("não foi possível encontrar a pasta Program Files"))
    }

    /// The exe of this Vektor, when the service has to use a copy of it.
    fn needs_copy() -> Result<Option<PathBuf>> {
        let exe = std::env::current_exe()?;
        // Development builds run the service from the build folder.
        let direct = cfg!(debug_assertions) || protected_dirs().iter().any(|d| is_inside(&exe, d));
        Ok((!direct).then_some(exe))
    }

    /// Run `f` until it works, for up to 5 s: a program that has just stopped keeps
    /// its file locked for a moment, and antivirus software holds on to new ones.
    fn patiently(mut f: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match f() {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                r => return r,
            }
        }
    }

    /// Copy `exe` to `copy`. Only its contents: neither the "downloaded from the
    /// internet" mark nor the permissions of the folder it was in come along.
    fn place_copy(exe: &Path, copy: &Path) -> Result<()> {
        let new = files::write_beside(copy, &std::fs::read(exe)?)?;
        if let Err(e) = patiently(|| std::fs::rename(&new, copy)) {
            let _ = std::fs::remove_file(&new);
            return Err(e.into());
        }
        Ok(())
    }

    /// Delete the copy, if there is one. Best effort: left behind, it does nothing.
    fn remove_copy() {
        let Ok(copy) = copy_path() else { return };
        let _ = patiently(|| std::fs::remove_file(&copy));
        if let Some(dir) = copy.parent() {
            let _ = std::fs::remove_dir(dir); // only when empty
        }
    }

    fn info(program: PathBuf) -> ServiceInfo {
        ServiceInfo {
            name: SERVICE_NAME.into(),
            display_name: SERVICE_DISPLAY.into(),
            service_type: ServiceType::OWN_PROCESS,
            start_type: ServiceStartType::AutoStart,
            error_control: ServiceErrorControl::Normal,
            executable_path: program,
            launch_arguments: vec![SERVICE_ARG.into()],
            dependencies: vec![],
            account_name: None, // LocalSystem
            account_password: None,
        }
    }

    /// Stop it and wait until it has. Returns whether it was running.
    fn stop(svc: &Service) -> Result<bool> {
        if svc.query_status().map_err(win_err)?.current_state == ServiceState::Stopped {
            return Ok(false);
        }
        let _ = svc.stop();
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            match svc.query_status() {
                Ok(st) if st.current_state == ServiceState::Stopped => break,
                _ => std::thread::sleep(Duration::from_millis(250)),
            }
        }
        Ok(true)
    }

    /// Install the service, or bring the one already there up to date with this
    /// Vektor (its version and the folder it is in now), and start it.
    pub fn install() -> Result<()> {
        const ACCESS: ServiceAccess = ServiceAccess::QUERY_STATUS
            .union(ServiceAccess::START)
            .union(ServiceAccess::STOP)
            .union(ServiceAccess::CHANGE_CONFIG);
        let m = manager(ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE)?;
        let existing = match m.open_service(SERVICE_NAME, ACCESS) {
            Ok(s) => Some(s),
            Err(e) if is_missing(&e) => None,
            Err(e) => return Err(win_err(e)),
        };
        // Running, it would keep its program locked and go on with the old one.
        let was_running = existing.as_ref().map(stop).transpose()?.unwrap_or(false);

        let source = needs_copy()?;
        let program = match &source {
            Some(exe) => copy_path().and_then(|copy| place_copy(exe, &copy).map(|()| copy)),
            None => std::env::current_exe().map_err(Error::from),
        };
        let program = match program {
            Ok(p) => p,
            Err(e) => {
                // Nothing changed so far: leave the old one as it was.
                if let Some(s) = existing.filter(|_| was_running) {
                    let _ = s.start::<&str>(&[]);
                }
                return Err(Error::msg(format!("Não foi possível preparar o serviço em Program Files: {e}")));
            }
        };
        let svc = match existing {
            Some(s) => s.change_config(&info(program)).map(|()| s),
            None => m.create_service(&info(program), ACCESS),
        }
        .map_err(win_err)?;
        if source.is_none() {
            remove_copy(); // left by a Vektor that was somewhere else
        }

        svc.set_description(SERVICE_DESCRIPTION).map_err(win_err)?;
        // Restart after a crash instead of staying down until the next boot.
        // Best effort: the service works without it.
        let restart = ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(5) };
        let _ = svc.update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(24 * 60 * 60)),
            reboot_msg: None,
            command: None,
            actions: Some(vec![restart.clone(), restart.clone(), restart]),
        });
        svc.start::<&str>(&[]).map_err(win_err)?;
        wait_running(&svc)
    }

    /// A service that dies as soon as it starts is reported to whoever installed it.
    fn wait_running(svc: &Service) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            match svc.query_status().map_err(win_err)?.current_state {
                ServiceState::Running => return Ok(()),
                ServiceState::Stopped => return Err(Error::msg(format!("O serviço {SERVICE_NAME} arrancou mas parou logo a seguir"))),
                _ => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        Ok(()) // slow, not dead: the page shows its state
    }

    /// True when the service runs from a copy that is not of this Vektor: the
    /// portable exe was replaced by another version, for example.
    pub fn copy_is_stale() -> Result<bool> {
        let Some(exe) = needs_copy()? else { return Ok(false) };
        let copy = copy_path()?;
        let m = manager(ServiceManagerAccess::CONNECT)?;
        let command = match m.open_service(SERVICE_NAME, ServiceAccess::QUERY_CONFIG) {
            Ok(s) => s.query_config().map_err(win_err)?.executable_path,
            Err(e) if is_missing(&e) => return Ok(false),
            Err(e) => return Err(win_err(e)),
        };
        let uses_copy = command.to_string_lossy().to_lowercase().contains(&copy.to_string_lossy().to_lowercase());
        Ok(uses_copy && !same_contents(&exe, &copy))
    }

    fn same_contents(a: &Path, b: &Path) -> bool {
        let len = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
        len(a) == len(b) && matches!((std::fs::read(a), std::fs::read(b)), (Ok(x), Ok(y)) if x == y)
    }

    pub fn uninstall() -> Result<()> {
        let m = manager(ServiceManagerAccess::CONNECT)?;
        match m.open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE) {
            Ok(svc) => {
                stop(&svc)?;
                svc.delete().map_err(win_err)?;
            }
            Err(e) if is_missing(&e) => {}
            Err(e) => return Err(win_err(e)),
        }
        remove_copy();
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_copy_lives_where_only_admins_can_write() {
            let copy = copy_path().unwrap();
            assert!(protected_dirs().iter().any(|d| is_inside(&copy, d)), "{copy:?}");
            assert!(copy.ends_with(format!("{SERVICE_NAME}\\{SERVICE_NAME}.exe")));
        }

        #[test]
        fn a_copy_replaces_the_previous_one() {
            let dir = std::env::temp_dir().join(format!("vektor-copy-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let (exe, copy) = (dir.join("vektor.exe"), dir.join("Service").join("Service.exe"));
            for contents in [b"1.7.0".as_slice(), b"1.7.1 is longer"] {
                std::fs::write(&exe, contents).unwrap();
                assert!(!same_contents(&exe, &copy));
                place_copy(&exe, &copy).unwrap();
                assert!(same_contents(&exe, &copy));
            }
            assert_eq!(std::fs::read_dir(copy.parent().unwrap()).unwrap().count(), 1, "no temporary file left");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use crate::error::{Error, Result};

    pub fn run_as_service() {}

    pub fn query() -> Result<(bool, bool)> {
        Err(Error::Unsupported)
    }

    pub fn install() -> Result<()> {
        Err(Error::Unsupported)
    }

    pub fn copy_is_stale() -> Result<bool> {
        Err(Error::Unsupported)
    }

    pub fn uninstall() -> Result<()> {
        Err(Error::Unsupported)
    }
}

/// Entry point when started by the SCM with `--memory-service`.
pub fn run_as_service() {
    imp::run_as_service()
}

/// (installed, running)
pub(crate) fn query() -> Result<(bool, bool)> {
    imp::query()
}

pub(crate) fn install() -> Result<()> {
    imp::install()
}

pub(crate) fn copy_is_stale() -> Result<bool> {
    imp::copy_is_stale()
}

pub(crate) fn uninstall() -> Result<()> {
    imp::uninstall()
}
