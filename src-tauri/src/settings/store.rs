#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[tokio::test]
    async fn legacy_appearance_is_applied_only_once() {
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        let first = state
            .migrate_legacy(Some("#12abef"), Some(1.25))
            .await
            .unwrap();
        let second = state
            .migrate_legacy(Some("#FFFFFF"), Some(0.75))
            .await
            .unwrap();
        assert_eq!(first.appearance.accent, "#12ABEF");
        assert_eq!(second.appearance, first.appearance);
        assert!(second.migrations.local_storage_appearance);
        assert_eq!(backend.save_count(), 1);
    }

    #[tokio::test]
    async fn failed_save_leaves_settings_and_revision_unchanged() {
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        backend.fail_saves();

        let result = state.update_appearance("#123456".to_owned(), 1.25).await;

        assert!(result.is_err());
        let current = state.get().await;
        assert_eq!(current.revision, 0);
        assert_eq!(current.appearance.accent, "#818CF8");
        assert_eq!(backend.save_count(), 0);
    }
}

use std::sync::Arc;

use tauri::Runtime;
use tauri_plugin_store::Store;
use thiserror::Error;
use tokio::sync::RwLock;

use super::model::{sanitize_accent, sanitize_scale, AppSettings};

const SETTINGS_KEY: &str = "settings";

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum SettingsError {
    #[error("settings could not be loaded")]
    Load,
    #[error("settings could not be saved")]
    Save,
    #[error("settings revision is exhausted")]
    Revision,
}

pub trait SettingsStore: Send + Sync {
    fn load(&self) -> Result<Option<serde_json::Value>, SettingsError>;
    fn save(&self, settings: &AppSettings) -> Result<(), SettingsError>;
}

pub struct TauriSettingsStore<R: Runtime> {
    store: Arc<Store<R>>,
}

impl<R: Runtime> TauriSettingsStore<R> {
    pub fn new(store: Arc<Store<R>>) -> Self {
        Self { store }
    }
}

impl<R: Runtime> SettingsStore for TauriSettingsStore<R> {
    fn load(&self) -> Result<Option<serde_json::Value>, SettingsError> {
        Ok(self.store.get(SETTINGS_KEY))
    }

    fn save(&self, settings: &AppSettings) -> Result<(), SettingsError> {
        let previous = self.store.get(SETTINGS_KEY);
        let value = serde_json::to_value(settings).map_err(|_| SettingsError::Save)?;
        self.store.set(SETTINGS_KEY, value);
        if self.store.save().is_err() {
            if let Some(previous) = previous {
                self.store.set(SETTINGS_KEY, previous);
            } else {
                self.store.delete(SETTINGS_KEY);
            }
            return Err(SettingsError::Save);
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct SettingsState {
    current: Arc<RwLock<AppSettings>>,
    backend: Arc<dyn SettingsStore>,
}

impl SettingsState {
    pub async fn new(backend: Arc<dyn SettingsStore>) -> Result<Self, SettingsError> {
        let current = backend
            .load()?
            .map(AppSettings::from_value)
            .unwrap_or_default();
        Ok(Self {
            current: Arc::new(RwLock::new(current)),
            backend,
        })
    }

    pub async fn get(&self) -> AppSettings {
        self.current.read().await.clone()
    }

    pub async fn update_appearance(
        &self,
        accent: String,
        scale: f64,
    ) -> Result<AppSettings, SettingsError> {
        self.mutate(|next| {
            next.appearance.accent = accent;
            next.appearance.scale = scale;
            next.appearance.sanitize();
        })
        .await
    }

    pub async fn migrate_legacy(
        &self,
        accent: Option<&str>,
        scale: Option<f64>,
    ) -> Result<AppSettings, SettingsError> {
        let mut current = self.current.write().await;
        if current.migrations.local_storage_appearance {
            return Ok(current.clone());
        }
        let mut next = current.clone();
        if let Some(accent) = accent.and_then(sanitize_accent) {
            next.appearance.accent = accent;
        }
        if let Some(scale) = scale.filter(|scale| scale.is_finite()) {
            next.appearance.scale = sanitize_scale(scale);
        }
        next.migrations.local_storage_appearance = true;
        persist_replacement(&self.backend, &mut current, next)
    }

    async fn mutate(
        &self,
        change: impl FnOnce(&mut AppSettings),
    ) -> Result<AppSettings, SettingsError> {
        let mut current = self.current.write().await;
        let mut next = current.clone();
        change(&mut next);
        persist_replacement(&self.backend, &mut current, next)
    }
}

fn persist_replacement(
    backend: &Arc<dyn SettingsStore>,
    current: &mut AppSettings,
    mut next: AppSettings,
) -> Result<AppSettings, SettingsError> {
    next.revision = current
        .revision
        .checked_add(1)
        .ok_or(SettingsError::Revision)?;
    backend.save(&next)?;
    *current = next.clone();
    Ok(next)
}

#[cfg(test)]
#[derive(Default)]
pub struct MemorySettingsStore {
    value: std::sync::Mutex<Option<serde_json::Value>>,
    saves: std::sync::atomic::AtomicUsize,
    fail_saves: std::sync::atomic::AtomicBool,
}

#[cfg(test)]
impl MemorySettingsStore {
    pub fn save_count(&self) -> usize {
        self.saves.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn fail_saves(&self) {
        self.fail_saves
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
impl SettingsStore for MemorySettingsStore {
    fn load(&self) -> Result<Option<serde_json::Value>, SettingsError> {
        self.value
            .lock()
            .map(|value| value.clone())
            .map_err(|_| SettingsError::Load)
    }

    fn save(&self, settings: &AppSettings) -> Result<(), SettingsError> {
        if self.fail_saves.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(SettingsError::Save);
        }
        let value = serde_json::to_value(settings).map_err(|_| SettingsError::Save)?;
        *self.value.lock().map_err(|_| SettingsError::Save)? = Some(value);
        self.saves.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}
