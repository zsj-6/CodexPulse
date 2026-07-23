pub mod commands;
pub mod desktop;
pub mod history;
pub mod history_source;
pub mod history_state;
pub mod security;
pub mod settings;
pub mod usage;

use commands::{get_token_history, get_usage_snapshot};
use desktop::autostart::{reconcile_autostart_startup, StartupAutostartOutcome};
#[cfg(desktop)]
use desktop::tray::setup_tray;
use desktop::window::{show_main_window, start_position_persistence, DesktopState};
use settings::{
    commands::{get_settings, migrate_legacy_appearance, set_autostart, update_appearance},
    SettingsState, TauriSettingsStore,
};
use std::sync::Arc;
use tauri::Manager;
use tauri_plugin_store::StoreExt;
use usage::{
    discovery::session_root,
    watcher::{start_watcher, UsageState, UsageWatcherError},
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let usage_state = UsageState::default();
    let history_state = history_state::TokenHistoryState::default();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(usage_state.clone())
        .manage(history_state.clone())
        .invoke_handler(tauri::generate_handler![
            get_usage_snapshot,
            get_token_history,
            get_settings,
            migrate_legacy_appearance,
            update_appearance,
            set_autostart
        ])
        .setup(move |app| {
            let store = app
                .store_builder("settings.json")
                .disable_auto_save()
                .build()
                .map_err(|_| "settings store unavailable")?;
            let backend = Arc::new(TauriSettingsStore::new(store));
            let settings_state =
                tauri::async_runtime::block_on(SettingsState::new(backend.clone()))
                    .map_err(|_| "settings state unavailable")?;
            app.manage(settings_state.clone());

            if let StartupAutostartOutcome::Unavailable { diagnostic } =
                tauri::async_runtime::block_on(reconcile_autostart_startup(
                    app.handle(),
                    &settings_state,
                ))
            {
                eprintln!("{diagnostic}");
            }

            #[cfg(desktop)]
            {
                match setup_tray(app.handle()) {
                    Ok(tray) => app.manage(tray),
                    Err(_) => {
                        eprintln!("system tray unavailable");
                        false
                    }
                };
            }

            if show_main_window(app.handle()).is_err() {
                eprintln!("main window startup restore failed");
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                }
            }
            if let Some(window) = app.get_webview_window("main") {
                app.manage(start_position_persistence(window, settings_state));
            } else {
                eprintln!("window position persistence unavailable");
            }

            let sessions = app
                .path()
                .home_dir()
                .map(|home| session_root(&home))
                .map_err(|_| UsageWatcherError::Access)?;
            let watcher = start_watcher(
                app.handle().clone(),
                sessions.clone(),
                usage_state.clone(),
                history_state.clone(),
            )?;

            if let Some(watcher) = watcher {
                app.manage(watcher);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running tauri application");

    app.run(|app, event| {
        if matches!(event, tauri::RunEvent::ExitRequested { .. }) {
            if let Some(desktop) = app.try_state::<DesktopState<tauri::Wry>>() {
                tauri::async_runtime::block_on(desktop.flush_latest());
            }
        }
    });
}
