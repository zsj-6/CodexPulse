use tauri::{AppHandle, Emitter, State};

use super::{AppSettings, SettingsState};

pub const SETTINGS_CHANGED_EVENT: &str = "settings://changed";
const SETTINGS_UPDATE_ERROR: &str = "Settings could not be saved.";
const SETTINGS_EVENT_ERROR: &str = "Settings change could not be published.";

#[tauri::command]
pub async fn get_settings(state: State<'_, SettingsState>) -> Result<AppSettings, String> {
    Ok(state.get().await)
}

#[tauri::command]
pub async fn migrate_legacy_appearance(
    app: AppHandle,
    state: State<'_, SettingsState>,
    accent: Option<String>,
    scale: Option<f64>,
) -> Result<AppSettings, String> {
    let settings = state
        .migrate_legacy(accent.as_deref(), scale)
        .await
        .map_err(|_| SETTINGS_UPDATE_ERROR.to_owned())?;
    app.emit(SETTINGS_CHANGED_EVENT, &settings)
        .map_err(|_| SETTINGS_EVENT_ERROR.to_owned())?;
    Ok(settings)
}

#[tauri::command]
pub async fn update_appearance(
    app: AppHandle,
    state: State<'_, SettingsState>,
    accent: String,
    scale: f64,
) -> Result<AppSettings, String> {
    let settings = state
        .update_appearance(accent, scale)
        .await
        .map_err(|_| SETTINGS_UPDATE_ERROR.to_owned())?;
    app.emit(SETTINGS_CHANGED_EVENT, &settings)
        .map_err(|_| SETTINGS_EVENT_ERROR.to_owned())?;
    Ok(settings)
}
