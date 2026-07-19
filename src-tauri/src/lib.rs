pub mod commands;
pub mod settings;
pub mod usage;

use commands::get_usage_snapshot;
use settings::{
    commands::{get_settings, migrate_legacy_appearance, update_appearance},
    store::SettingsStore,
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
    tauri::Builder::default()
        .plugin(tauri_plugin_store::Builder::default().build())
        .manage(usage_state.clone())
        .invoke_handler(tauri::generate_handler![
            get_usage_snapshot,
            get_settings,
            migrate_legacy_appearance,
            update_appearance
        ])
        .setup(move |app| {
            let store = app
                .store_builder("settings.json")
                .disable_auto_save()
                .build()
                .map_err(|_| "settings store unavailable")?;
            let backend = Arc::new(TauriSettingsStore::new(store));
            let needs_initial_save = backend.load().ok().flatten().is_none();
            let settings_state =
                tauri::async_runtime::block_on(SettingsState::new(backend.clone()))
                    .map_err(|_| "settings state unavailable")?;
            if needs_initial_save {
                let defaults = tauri::async_runtime::block_on(settings_state.get());
                let _ = backend.save(&defaults);
            }
            app.manage(settings_state);

            let sessions = app
                .path()
                .home_dir()
                .map(|home| session_root(&home))
                .map_err(|_| UsageWatcherError::Access)?;
            let watcher =
                start_watcher(app.handle().clone(), sessions.clone(), usage_state.clone())?;

            if let Some(watcher) = watcher {
                app.manage(watcher);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
