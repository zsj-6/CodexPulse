use std::future::Future;

use tauri::{AppHandle, Emitter, State};

use super::{AppSettings, SettingsState};
use crate::desktop::autostart::set_autostart_and_publish;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::sync::{oneshot, Mutex};

    use super::*;
    use crate::settings::store::MemorySettingsStore;

    #[tokio::test]
    async fn persistence_failure_returns_fixed_error_without_emitting() {
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        backend.fail_next_saves(1);

        let result = update_appearance_and_publish(&state, "#123456".to_owned(), 1.0, |_| async {
            panic!("failed persistence must not emit")
        })
        .await;

        assert_eq!(result, Err("Settings could not be saved.".to_owned()));
        assert_eq!(state.get().await.revision, 0);
    }

    #[tokio::test]
    async fn emit_failure_does_not_fail_a_committed_command() {
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend).await.unwrap();

        let result =
            update_appearance_and_publish(&state, "#123456".to_owned(), 1.0, |_| async { Err(()) })
                .await
                .unwrap();

        assert_eq!(result.revision, 1);
        assert_eq!(state.get().await, result);
    }

    #[tokio::test]
    async fn event_is_emitted_only_after_persistence() {
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();

        let result = update_appearance_and_publish(
            &state,
            "#123456".to_owned(),
            1.0,
            |settings| async move {
                assert_eq!(backend.save_count(), 1);
                assert_eq!(settings.revision, 1);
                Ok(())
            },
        )
        .await
        .unwrap();

        assert_eq!(result.revision, 1);
    }

    #[tokio::test]
    async fn deferred_first_event_preserves_revision_order() {
        let backend = Arc::new(MemorySettingsStore::default());
        let state = Arc::new(SettingsState::new(backend).await.unwrap());
        let events = Arc::new(Mutex::new(Vec::new()));
        let (first_started_tx, first_started_rx) = oneshot::channel();
        let (release_first_tx, release_first_rx) = oneshot::channel();
        let (second_started_tx, second_started_rx) = oneshot::channel();

        let first = {
            let state = state.clone();
            let events = events.clone();
            tokio::spawn(async move {
                update_appearance_and_publish(
                    &state,
                    "#111111".to_owned(),
                    1.0,
                    move |settings| async move {
                        let _ = first_started_tx.send(());
                        let _ = release_first_rx.await;
                        events.lock().await.push(settings.revision);
                        Ok(())
                    },
                )
                .await
            })
        };
        first_started_rx.await.unwrap();

        let second = {
            let state = state.clone();
            let events = events.clone();
            tokio::spawn(async move {
                let _ = second_started_tx.send(());
                update_appearance_and_publish(
                    &state,
                    "#222222".to_owned(),
                    1.0,
                    move |settings| async move {
                        events.lock().await.push(settings.revision);
                        Ok(())
                    },
                )
                .await
            })
        };
        second_started_rx.await.unwrap();

        release_first_tx.send(()).unwrap();
        assert_eq!(first.await.unwrap().unwrap().revision, 1);
        assert_eq!(second.await.unwrap().unwrap().revision, 2);
        assert_eq!(*events.lock().await, vec![1, 2]);
    }

    #[tokio::test]
    async fn migration_uses_the_same_persist_then_publish_transaction() {
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();

        let result = migrate_legacy_and_publish(
            &state,
            Some("#123456".to_owned()),
            Some(1.25),
            |settings| async move {
                assert_eq!(backend.save_count(), 1);
                assert!(settings.migrations.local_storage_appearance);
                Ok(())
            },
        )
        .await
        .unwrap();

        assert_eq!(result.revision, 1);
    }
}

pub const SETTINGS_CHANGED_EVENT: &str = "settings://changed";
const SETTINGS_UPDATE_ERROR: &str = "Settings could not be saved.";
const AUTOSTART_UPDATE_ERROR: &str = "Autostart could not be updated.";

async fn migrate_legacy_and_publish<F, Fut>(
    state: &SettingsState,
    accent: Option<String>,
    scale: Option<f64>,
    publish: F,
) -> Result<AppSettings, String>
where
    F: FnOnce(AppSettings) -> Fut,
    Fut: Future<Output = Result<(), ()>>,
{
    let _publication = state.lock_publication().await;
    let settings = state
        .migrate_legacy(accent.as_deref(), scale)
        .await
        .map_err(|_| SETTINGS_UPDATE_ERROR.to_owned())?;
    if publish(settings.clone()).await.is_err() {
        eprintln!("settings change event could not be published");
    }
    Ok(settings)
}

async fn update_appearance_and_publish<F, Fut>(
    state: &SettingsState,
    accent: String,
    scale: f64,
    publish: F,
) -> Result<AppSettings, String>
where
    F: FnOnce(AppSettings) -> Fut,
    Fut: Future<Output = Result<(), ()>>,
{
    let _publication = state.lock_publication().await;
    let settings = state
        .update_appearance(accent, scale)
        .await
        .map_err(|_| SETTINGS_UPDATE_ERROR.to_owned())?;
    if publish(settings.clone()).await.is_err() {
        eprintln!("settings change event could not be published");
    }
    Ok(settings)
}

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
    migrate_legacy_and_publish(&state, accent, scale, move |settings| async move {
        app.emit(SETTINGS_CHANGED_EVENT, &settings).map_err(|_| ())
    })
    .await
}

#[tauri::command]
pub async fn update_appearance(
    app: AppHandle,
    state: State<'_, SettingsState>,
    accent: String,
    scale: f64,
) -> Result<AppSettings, String> {
    update_appearance_and_publish(&state, accent, scale, move |settings| async move {
        app.emit(SETTINGS_CHANGED_EVENT, &settings).map_err(|_| ())
    })
    .await
}

#[tauri::command]
pub async fn set_autostart(
    app: AppHandle,
    state: State<'_, SettingsState>,
    enabled: bool,
) -> Result<AppSettings, String> {
    let publisher = app.clone();
    set_autostart_and_publish(&app, &state, enabled, move |settings| async move {
        publisher
            .emit(SETTINGS_CHANGED_EVENT, &settings)
            .map_err(|_| ())
    })
    .await
    .map_err(|_| AUTOSTART_UPDATE_ERROR.to_owned())
}
