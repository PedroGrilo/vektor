mod appsettings;
mod cleanup;
mod commands;
mod cs2;
mod diag;
mod diagnostics;
mod display;
mod dns;
mod error;
mod fps;
mod matches;
mod games;
mod journal;
mod memory;
mod nvidia;
mod session;
mod startup;
mod system;
mod tray;
mod tweaks;
mod undo;
mod updates;
mod win;
mod winutil;

use tauri::Manager;

/// Vektor Lite is a portable exe run on demand: no tray, no background watcher, closing quits.
const LITE: bool = cfg!(feature = "lite");

/// Run by the installer once the new files are in place (it is already elevated).
const AFTER_INSTALL_ARG: &str = "--after-install";

/// Leave the PC as the user had it, whichever way Vektor is closed.
fn on_exit() {
    let _ = session::stop();
    diag::on_exit();
    matches::on_exit();
    fps::on_exit();
    display::vibrance::end_preview();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // `vektor.exe --memory-service` is started by the Service Control Manager.
    if std::env::args().any(|a| a == memory::SERVICE_ARG) {
        memory::service::run_as_service();
        return;
    }
    // `"Vektor Lite.exe" --install-memory-service` is run by the Lite installer (already elevated).
    if std::env::args().any(|a| a == memory::INSTALL_ARG) {
        std::process::exit(if memory::install_service().is_ok() { 0 } else { 1 });
    }
    if std::env::args().any(|a| a == memory::UNINSTALL_ARG) {
        std::process::exit(if memory::uninstall_service().is_ok() { 0 } else { 1 });
    }
    if std::env::args().any(|a| a == AFTER_INSTALL_ARG) {
        memory::refresh_service();
        appsettings::refresh_autostart();
        return;
    }
    let settings = appsettings::load();
    let start_hidden = !LITE && settings.start_minimized && std::env::args().any(|a| a == "--minimized");
    tauri::Builder::default()
        // First, so a second copy ends before it touches anything: it would undo the
        // Game Mode session and the diagnosis of the one already running in the tray.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| tray::show_main(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            // Undo a game session left behind by a crash, then watch for the configured games.
            session::recover();
            std::thread::spawn(memory::refresh_service_copy);
            if !LITE {
                session::spawn_watcher();
                fps::spawn_watcher();
                // Analyse a recording cut short by a crash of the whole PC.
                diag::recover();
                matches::spawn();
                tray::build(app.handle())?;
            }
            if start_hidden && let Some(w) = app.get_webview_window("main") {
                let _ = w.hide();
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Keep running in the tray so the game session watcher stays active.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && !LITE
                && appsettings::load().close_to_tray
            {
                api.prevent_close();
                tray::hide_main(window);
            }
        })
        .invoke_handler(tauri::generate_handler![
            // system
            commands::system_info,
            commands::live_stats,
            // tweaks
            commands::list_tweaks,
            commands::apply_tweak,
            commands::revert_tweak,
            commands::revert_all,
            commands::clean_scan,
            commands::clean_run,
            commands::list_background_apps,
            commands::kill_background_apps,
            // cs2
            commands::cs2_detect,
            commands::cs2_presets,
            commands::cs2_read_config,
            commands::cs2_apply_config,
            commands::cs2_launch,
            commands::cs2_recommended_launch_options,
            commands::cs2_benchmark_start,
            commands::cs2_benchmark_poll,
            // memory
            commands::memory_status,
            commands::memory_set_config,
            commands::memory_install_service,
            commands::memory_uninstall_service,
            commands::memory_purge_now,
            // nvidia
            commands::nvidia_status,
            commands::nvidia_apply_global,
            commands::nvidia_revert_global,
            commands::nvidia_apply_cs2,
            commands::nvidia_revert_cs2,
            // game session
            commands::session_status,
            commands::session_set_config,
            commands::session_topology,
            commands::session_stop,
            commands::display_list,
            commands::vibrance_info,
            commands::vibrance_preview,
            commands::vibrance_reset,
            // benchmarks
            commands::bench_history,
            commands::bench_delete,
            commands::bench_set_note,
            // fps monitor
            commands::change_log,
            commands::fps_status,
            commands::fps_start,
            commands::fps_stop,
            commands::fps_set_auto,
            commands::fps_history,
            commands::fps_delete,
            // diagnosis (stutter and crashes)
            commands::diag_status,
            commands::diag_start,
            commands::diag_stop,
            commands::diag_history,
            commands::diag_report,
            commands::diag_delete,
            commands::diag_recent,
            // match history (game state integration)
            commands::matches_status,
            commands::matches_install,
            commands::matches_uninstall,
            commands::matches_history,
            commands::matches_delete,
            // app
            commands::app_settings,
            commands::app_set_settings,
            commands::export_diagnostics,
            commands::update_check,
            commands::update_install,
            // game library
            commands::games_list,
            commands::games_set_exe,
            commands::games_add,
            commands::games_remove,
            commands::games_unhide_all,
            commands::games_set_tweak,
            commands::games_optimize,
            commands::games_set_session,
            commands::games_running_processes,
            // restore points & changes
            commands::restore_point_last,
            commands::restore_point_create,
            commands::list_changes,
            commands::revert_change,
            // startup apps
            commands::startup_list,
            commands::startup_set_enabled,
            // network
            commands::dns_test,
            commands::dns_status,
            commands::dns_apply,
            commands::dns_revert,
            // external tools
            commands::open_winutil,
        ])
        .build(tauri::generate_context!())
        .expect("error while running Vektor")
        .run(|_, event| {
            if let tauri::RunEvent::Exit = event {
                on_exit();
            }
        });
}
