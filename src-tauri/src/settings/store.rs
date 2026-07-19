#[cfg(test)]
mod tests {
    use std::cell::RefCell;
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

    #[tokio::test]
    async fn concurrent_mutations_commit_monotonic_revisions() {
        let backend = Arc::new(MemorySettingsStore::default());
        let state = Arc::new(SettingsState::new(backend).await.unwrap());
        let barrier = Arc::new(tokio::sync::Barrier::new(3));

        let first = {
            let state = state.clone();
            let barrier = barrier.clone();
            tokio::spawn(async move {
                barrier.wait().await;
                state.update_appearance("#111111".to_owned(), 1.0).await
            })
        };
        let second = {
            let state = state.clone();
            let barrier = barrier.clone();
            tokio::spawn(async move {
                barrier.wait().await;
                state.update_appearance("#222222".to_owned(), 1.0).await
            })
        };
        barrier.wait().await;

        let mut revisions = vec![
            first.await.unwrap().unwrap().revision,
            second.await.unwrap().unwrap().revision,
        ];
        revisions.sort_unstable();

        assert_eq!(revisions, vec![1, 2]);
        assert_eq!(state.get().await.revision, 2);
    }

    #[tokio::test]
    async fn migration_retries_after_a_save_failure() {
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        backend.fail_next_saves(1);

        let failed = state.migrate_legacy(Some("#123456"), Some(1.25)).await;
        let retried = state
            .migrate_legacy(Some("#123456"), Some(1.25))
            .await
            .unwrap();

        assert_eq!(failed, Err(SettingsError::Save));
        assert_eq!(retried.revision, 1);
        assert!(retried.migrations.local_storage_appearance);
        assert_eq!(backend.save_count(), 1);
    }

    #[tokio::test]
    async fn window_position_uses_the_same_transactional_write_path() {
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        let position = crate::settings::SavedWindowPosition {
            monitor_name: "DISPLAY2".to_owned(),
            x: 120.0,
            y: 48.0,
        };

        let updated = state
            .update_window_position(position.clone())
            .await
            .unwrap();

        assert_eq!(updated.revision, 1);
        assert_eq!(updated.desktop.window_position, Some(position));
        assert_eq!(backend.save_count(), 1);
    }

    #[test]
    fn adapter_repairs_cached_and_disk_value_after_initial_save_failure() {
        let previous = Some(serde_json::json!({ "revision": 7 }));
        let next = serde_json::json!({ "revision": 8 });
        let cached = RefCell::new(previous.clone());
        let attempts = RefCell::new(Vec::new());

        let result = persist_with_repair(
            previous.clone(),
            next.clone(),
            |value| *cached.borrow_mut() = value,
            || {
                attempts.borrow_mut().push(cached.borrow().clone());
                if attempts.borrow().len() == 1 {
                    Err(())
                } else {
                    Ok(())
                }
            },
        );

        assert_eq!(result, Err(SettingsError::Save));
        assert_eq!(*cached.borrow(), previous);
        assert_eq!(*attempts.borrow(), vec![Some(next), previous]);
    }

    #[test]
    fn adapter_keeps_fixed_error_when_initial_and_repair_saves_fail() {
        let previous = Some(serde_json::json!({ "revision": 3 }));
        let next = serde_json::json!({ "revision": 4 });
        let cached = RefCell::new(previous.clone());
        let attempts = RefCell::new(Vec::new());

        let result = persist_with_repair(
            previous.clone(),
            next.clone(),
            |value| *cached.borrow_mut() = value,
            || {
                attempts.borrow_mut().push(cached.borrow().clone());
                Err(())
            },
        );

        assert_eq!(result, Err(SettingsError::Save));
        assert_eq!(*cached.borrow(), previous);
        assert_eq!(*attempts.borrow(), vec![Some(next), previous]);
        assert_eq!(
            result.unwrap_err().to_string(),
            "settings could not be saved"
        );
    }
}

use std::sync::Arc;

use tauri::Runtime;
use tauri_plugin_store::Store;
use thiserror::Error;
use tokio::sync::{Mutex, MutexGuard, RwLock};

use super::model::{sanitize_accent, sanitize_scale, AppSettings, SavedWindowPosition};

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

pub(crate) struct AuthoritativeSettings {
    pub settings: AppSettings,
    pub persisted: bool,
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
        persist_with_repair(
            previous,
            value,
            |cached| {
                if let Some(cached) = cached {
                    self.store.set(SETTINGS_KEY, cached);
                } else {
                    self.store.delete(SETTINGS_KEY);
                }
            },
            || self.store.save().map_err(|_| ()),
        )
    }
}

/// Persists a candidate and, if that write fails, restores the prior cache and
/// makes one best-effort disk repair attempt. A permanent filesystem failure
/// cannot provide strict rollback; startup sanitization and the next successful
/// mutation repair any remaining on-disk damage without exposing path/content.
fn persist_with_repair(
    previous: Option<serde_json::Value>,
    next: serde_json::Value,
    mut replace_cached: impl FnMut(Option<serde_json::Value>),
    mut save_attempt: impl FnMut() -> Result<(), ()>,
) -> Result<(), SettingsError> {
    replace_cached(Some(next));
    if save_attempt().is_ok() {
        return Ok(());
    }

    replace_cached(previous);
    if save_attempt().is_err() {
        eprintln!("settings store repair failed");
    }
    Err(SettingsError::Save)
}

#[derive(Clone)]
pub struct SettingsState {
    current: Arc<RwLock<AppSettings>>,
    backend: Arc<dyn SettingsStore>,
    publication: Arc<Mutex<()>>,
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
            publication: Arc::new(Mutex::new(())),
        })
    }

    /// Commands acquire this before the settings write lock and retain it until
    /// publication completes, preserving commit/event order across callers.
    pub(crate) async fn lock_publication(&self) -> MutexGuard<'_, ()> {
        self.publication.lock().await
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

    pub async fn update_window_position(
        &self,
        position: SavedWindowPosition,
    ) -> Result<AppSettings, SettingsError> {
        self.mutate(|next| next.desktop.window_position = Some(position))
            .await
    }

    pub async fn update_autostart(&self, enabled: bool) -> Result<AppSettings, SettingsError> {
        self.mutate(|next| next.desktop.autostart = enabled).await
    }

    pub(crate) async fn apply_authoritative_autostart(
        &self,
        enabled: bool,
    ) -> Result<AuthoritativeSettings, SettingsError> {
        let mut current = self.current.write().await;
        if current.desktop.autostart == enabled {
            return Ok(AuthoritativeSettings {
                settings: current.clone(),
                persisted: true,
            });
        }

        let mut next = current.clone();
        next.desktop.autostart = enabled;
        next.revision = current
            .revision
            .checked_add(1)
            .ok_or(SettingsError::Revision)?;

        if self.backend.save(&next).is_ok() {
            *current = next.clone();
            return Ok(AuthoritativeSettings {
                settings: next,
                persisted: true,
            });
        }

        eprintln!("autostart settings persistence retry required");
        let persisted = self.backend.save(&next).is_ok();
        if !persisted {
            eprintln!("autostart settings repair pending");
        }
        *current = next.clone();
        Ok(AuthoritativeSettings {
            settings: next,
            persisted,
        })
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
    failures_remaining: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
impl MemorySettingsStore {
    pub fn save_count(&self) -> usize {
        self.saves.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn fail_saves(&self) {
        self.failures_remaining
            .store(usize::MAX, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn fail_next_saves(&self, count: usize) {
        self.failures_remaining
            .store(count, std::sync::atomic::Ordering::SeqCst);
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
        let should_fail = self
            .failures_remaining
            .fetch_update(
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
                |remaining| match remaining {
                    0 => None,
                    usize::MAX => Some(usize::MAX),
                    remaining => Some(remaining - 1),
                },
            )
            .is_ok();
        if should_fail {
            return Err(SettingsError::Save);
        }
        let value = serde_json::to_value(settings).map_err(|_| SettingsError::Save)?;
        *self.value.lock().map_err(|_| SettingsError::Save)? = Some(value);
        self.saves.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}
