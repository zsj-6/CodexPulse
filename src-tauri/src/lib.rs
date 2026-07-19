pub mod commands;
pub mod usage;

use commands::get_usage_snapshot;
use tauri::Manager;
use usage::{
    discovery::session_root,
    watcher::{initial_snapshot, start_watcher, UsageState, UsageWatcherError},
};

// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let usage_state = UsageState::default();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(usage_state.clone())
        .invoke_handler(tauri::generate_handler![greet, get_usage_snapshot])
        .setup(move |app| {
            let sessions = app
                .path()
                .home_dir()
                .map(|home| session_root(&home))
                .map_err(|_| UsageWatcherError::Access)?;
            let watcher =
                start_watcher(app.handle().clone(), sessions.clone(), usage_state.clone())?;

            if let Some(snapshot) = initial_snapshot(&sessions)? {
                tauri::async_runtime::block_on(usage_state.replace_if_newer(snapshot));
            }
            if let Some(watcher) = watcher {
                app.manage(watcher);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
