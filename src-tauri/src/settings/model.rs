#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_settings_are_sanitized_to_v1_defaults() {
        let raw = serde_json::json!({
            "schemaVersion": 99,
            "appearance": { "accent": "secret", "scale": 99 },
            "desktop": { "autostart": true }
        });
        let value = AppSettings::from_value(raw);
        assert_eq!(value.schema_version, 1);
        assert_eq!(value.appearance.accent, "#818CF8");
        assert_eq!(value.appearance.scale, 1.5);
        assert!(value.desktop.autostart);
        assert!(!value.migrations.local_storage_appearance);
    }

    #[test]
    fn missing_fields_deserialize_to_defaults_and_serialize_as_camel_case() {
        let value = AppSettings::from_value(serde_json::json!({
            "schemaVersion": 1,
            "appearance": { "accent": "#abcdef" }
        }));

        assert_eq!(value.revision, 0);
        assert_eq!(value.appearance.scale, 1.0);
        assert_eq!(value.desktop, DesktopSettings::default());
        assert_eq!(value.migrations, MigrationState::default());
        let serialized = serde_json::to_value(value).unwrap();
        assert_eq!(serialized["schemaVersion"], 1);
        assert!(serialized.get("schema_version").is_none());
        assert!(serialized["desktop"].get("windowPosition").is_some());
        assert!(serialized["migrations"]
            .get("localStorageAppearance")
            .is_some());
    }

    #[test]
    fn nonfinite_window_position_is_dropped() {
        let mut value = AppSettings::default();
        value.desktop.window_position = Some(SavedWindowPosition {
            monitor_name: "DISPLAY1".to_owned(),
            x: f64::INFINITY,
            y: 20.0,
        });

        value.sanitize();

        assert!(value.desktop.window_position.is_none());
    }
}

use serde::{Deserialize, Serialize};

pub const SETTINGS_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_ACCENT: &str = "#818CF8";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub schema_version: u32,
    pub revision: u64,
    pub appearance: AppearanceSettings,
    pub desktop: DesktopSettings,
    pub migrations: MigrationState,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            revision: 0,
            appearance: AppearanceSettings::default(),
            desktop: DesktopSettings::default(),
            migrations: MigrationState::default(),
        }
    }
}

impl AppSettings {
    pub fn from_value(raw: serde_json::Value) -> Self {
        let mut settings: Self = serde_json::from_value(raw).unwrap_or_default();
        settings.sanitize();
        settings
    }

    pub(crate) fn sanitize(&mut self) {
        self.schema_version = SETTINGS_SCHEMA_VERSION;
        self.appearance.sanitize();
        if self
            .desktop
            .window_position
            .as_ref()
            .is_some_and(|position| !position.x.is_finite() || !position.y.is_finite())
        {
            self.desktop.window_position = None;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppearanceSettings {
    pub accent: String,
    pub scale: f64,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            accent: DEFAULT_ACCENT.to_owned(),
            scale: 1.0,
        }
    }
}

impl AppearanceSettings {
    pub(crate) fn sanitize(&mut self) {
        self.accent = sanitize_accent(&self.accent).unwrap_or_else(|| DEFAULT_ACCENT.to_owned());
        self.scale = sanitize_scale(self.scale);
    }
}

pub(crate) fn sanitize_accent(accent: &str) -> Option<String> {
    let bytes = accent.as_bytes();
    (bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit))
        .then(|| accent.to_ascii_uppercase())
}

pub(crate) fn sanitize_scale(scale: f64) -> f64 {
    if scale.is_finite() {
        scale.clamp(0.75, 1.5)
    } else {
        AppearanceSettings::default().scale
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopSettings {
    pub autostart: bool,
    pub window_position: Option<SavedWindowPosition>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedWindowPosition {
    pub monitor_name: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MigrationState {
    pub local_storage_appearance: bool,
}
