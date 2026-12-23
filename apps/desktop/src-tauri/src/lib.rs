mod commands;
mod state;

use state::{db_dir, AppState};
use tauri::Manager;
use typr_db::queries;

const RAW_EVENT_PURGE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60 * 60);
#[cfg(desktop)]
const TRAY_ID: &str = "main";

/// Tray menu items whose text tracks capture state.
#[cfg(desktop)]
struct TrayMenu {
    pause: tauri::menu::MenuItem<tauri::Wry>,
}

/// Sync the tray tooltip and Pause/Resume item with capture state. Call after
/// any start/stop/pause change (menu, hotkey or UI), without holding the
/// capture lock.
#[cfg(desktop)]
pub(crate) fn refresh_tray(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let status = state.capture.lock().as_ref().map(|h| h.is_paused());
    let tooltip = match status {
        Some(false) => "Typr — recording",
        Some(true) => "Typr — paused",
        None => "Typr — stopped",
    };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(tooltip));
    }
    if let Some(menu) = app.try_state::<TrayMenu>() {
        let text = if status == Some(true) {
            "Resume capture"
        } else {
            "Pause capture"
        };
        let _ = menu.pause.set_text(text);
        let _ = menu.pause.set_enabled(status.is_some());
    }
}

#[cfg(not(desktop))]
pub(crate) fn refresh_tray(_app: &tauri::AppHandle) {}

/// Pause or resume capture if it's running.
pub(crate) fn toggle_pause(app: &tauri::AppHandle) {
    {
        let state = app.state::<AppState>();
        let guard = state.capture.lock();
        if let Some(handle) = guard.as_ref() {
            handle.set_paused(!handle.is_paused());
        }
    }
    refresh_tray(app);
}

#[cfg(desktop)]
fn on_pause_hotkey(
    app: &tauri::AppHandle,
    _shortcut: &tauri_plugin_global_shortcut::Shortcut,
    event: tauri_plugin_global_shortcut::ShortcutEvent,
) {
    use tauri_plugin_global_shortcut::ShortcutState;
    if event.state != ShortcutState::Pressed {
        return;
    }
    toggle_pause(app);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let db_path = db_dir().join("typr.db");

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build());

    // In-app auto-update (desktop only).
    #[cfg(desktop)]
    {
        builder = builder
            .plugin(tauri_plugin_updater::Builder::new().build())
            .plugin(tauri_plugin_process::init());
    }

    builder
        .setup(|app| {
            let state = AppState::new(db_path.clone())?;
            // Enforce raw event retention now and hourly (separate connection,
            // like the capture flush thread, so the UI's lock isn't contended).
            if let Err(e) = queries::purge_raw_events(state.db.lock().conn()) {
                eprintln!("typr: raw event purge failed: {e}");
            }
            std::thread::spawn(move || loop {
                std::thread::sleep(RAW_EVENT_PURGE_INTERVAL);
                match typr_db::Database::open(&db_path) {
                    Ok(db) => {
                        if let Err(e) = queries::purge_raw_events(db.conn()) {
                            eprintln!("typr: raw event purge failed: {e}");
                        }
                    }
                    Err(e) => eprintln!("typr: raw event purge could not open db: {e}"),
                }
            });
            app.manage(state);

            // Passive capture runs automatically (consent is collected during
            // onboarding); the user can pause or fully disable it later.
            {
                let app_state = app.state::<AppState>();
                let enabled = {
                    let db = app_state.db.lock();
                    queries::get_setting(db.conn(), "capture_enabled")
                        .ok()
                        .flatten()
                };
                if enabled.as_deref() != Some("false") {
                    if let Err(e) = commands::ensure_capture_started(&app_state) {
                        eprintln!("typr: could not auto-start capture: {e}");
                    }
                }
            }

            #[cfg(desktop)]
            {
                use tauri::menu::{Menu, MenuItem};
                use tauri::tray::TrayIconBuilder;
                use tauri_plugin_global_shortcut::GlobalShortcutExt;

                // Register the global pause/resume hotkey. Failure (e.g. an
                // unparseable binding or a headless environment) is non-fatal.
                let hotkey = {
                    let app_state = app.state::<AppState>();
                    let db = app_state.db.lock();
                    queries::get_setting(db.conn(), "pause_hotkey")
                        .ok()
                        .flatten()
                        .unwrap_or_default()
                };
                let registered = if hotkey.is_empty() {
                    Err(())
                } else {
                    app.global_shortcut()
                        .on_shortcut(hotkey.as_str(), on_pause_hotkey)
                        .map_err(|_| ())
                };
                if registered.is_err() {
                    let _ = app
                        .global_shortcut()
                        .on_shortcut("CmdOrCtrl+Shift+P", on_pause_hotkey);
                }

                let show = MenuItem::with_id(app, "show", "Open Typr", true, None::<&str>)?;
                let pause = MenuItem::with_id(app, "pause", "Pause capture", true, None::<&str>)?;
                let quit = MenuItem::with_id(app, "quit", "Quit Typr", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&show, &pause, &quit])?;
                app.manage(TrayMenu {
                    pause: pause.clone(),
                });

                // Square Forest Ink icon for tray (rounded icon stays on the window).
                let tray_icon =
                    match tauri::image::Image::from_bytes(include_bytes!("../icons/tray-32.png")) {
                        Ok(icon) => icon,
                        Err(e) => {
                            eprintln!("typr: tray icon load failed ({e}), using window icon");
                            app.default_window_icon().unwrap().clone()
                        }
                    };

                let _tray = TrayIconBuilder::with_id(TRAY_ID)
                    .icon(tray_icon)
                    .menu(&menu)
                    .on_menu_event(|app, event| {
                        match event.id.as_ref() {
                            "show" => {
                                if let Some(window) = app.get_webview_window("main") {
                                    let _ = window.show();
                                    let _ = window.unminimize();
                                    let _ = window.set_focus();
                                }
                            }
                            "pause" => toggle_pause(app),
                            "quit" => {
                                // Flush and end the session before exiting;
                                // capture_enabled is kept, so it resumes on
                                // next launch.
                                let handle = app.state::<AppState>().capture.lock().take();
                                if let Some(mut handle) = handle {
                                    handle.stop();
                                }
                                app.exit(0);
                            }
                            _ => {}
                        }
                    })
                    .build(app)?;
                refresh_tray(app.handle());
            }

            Ok(())
        })
        // While capture is on, closing the window hides it to the tray so
        // capture keeps running; "Quit Typr" in the tray exits.
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let capturing = window
                    .try_state::<AppState>()
                    .is_some_and(|s| s.capture.lock().is_some());
                if capturing && cfg!(desktop) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_onboarding_complete,
            commands::set_onboarding_complete,
            commands::start_capture,
            commands::stop_capture,
            commands::toggle_pause_capture,
            commands::get_capture_status,
            commands::get_error_profile,
            commands::get_sessions,
            commands::get_run_history,
            commands::get_daily_summary,
            commands::get_key_stats,
            commands::get_blocklist,
            commands::add_blocklist_pattern,
            commands::remove_blocklist_pattern,
            commands::export_data,
            commands::delete_all_data,
            commands::record_typing,
            commands::get_due_drills,
            commands::get_all_drill_cards,
            commands::save_drill_cards,
            commands::get_event_count,
            commands::get_store_raw_events,
            commands::set_store_raw_events,
            commands::get_setting,
            commands::set_setting,
            commands::get_daily_progress,
            commands::export_csv,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
