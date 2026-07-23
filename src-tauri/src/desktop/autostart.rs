use std::future::Future;

use tauri::{AppHandle, Runtime};
use tauri_plugin_autostart::ManagerExt;
use thiserror::Error;

use crate::settings::{AppSettings, SettingsState};

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("autostart operation failed")]
pub struct AutostartError;

pub trait AutostartPort: Send + Sync {
    fn is_enabled(&self) -> Result<bool, AutostartError>;
    fn enable(&self) -> Result<(), AutostartError>;
    fn disable(&self) -> Result<(), AutostartError>;
}

impl<R: Runtime> AutostartPort for AppHandle<R> {
    fn is_enabled(&self) -> Result<bool, AutostartError> {
        self.autolaunch().is_enabled().map_err(|_| AutostartError)
    }

    fn enable(&self) -> Result<(), AutostartError> {
        self.autolaunch().enable().map_err(|_| AutostartError)
    }

    fn disable(&self) -> Result<(), AutostartError> {
        self.autolaunch().disable().map_err(|_| AutostartError)
    }
}

pub const AUTOSTART_STARTUP_UNAVAILABLE: &str = "autostart startup state unavailable";

#[derive(Clone, Debug, PartialEq)]
pub enum StartupAutostartOutcome {
    Reconciled(AppSettings),
    Unavailable { diagnostic: &'static str },
}

pub async fn set_autostart_with(
    port: &impl AutostartPort,
    state: &SettingsState,
    enabled: bool,
) -> Result<AppSettings, AutostartError> {
    set_autostart_and_publish(port, state, enabled, |_| async { Ok(()) }).await
}

pub async fn set_autostart_and_publish<F, Fut>(
    port: &impl AutostartPort,
    state: &SettingsState,
    enabled: bool,
    publish: F,
) -> Result<AppSettings, AutostartError>
where
    F: FnOnce(AppSettings) -> Fut,
    Fut: Future<Output = Result<(), ()>>,
{
    let _publication = state.lock_publication().await;
    let actual = port.is_enabled()?;
    let changed_system = actual != enabled;
    if changed_system {
        if enabled {
            port.enable()?;
        } else {
            port.disable()?;
        }
    }
    let current = state.get().await;
    if current.desktop.autostart == enabled {
        return Ok(current);
    }
    match state.update_autostart(enabled).await {
        Ok(settings) => {
            if publish(settings.clone()).await.is_err() {
                eprintln!("settings change event could not be published");
            }
            Ok(settings)
        }
        Err(_) => {
            if changed_system {
                let rollback = if actual {
                    port.enable()
                } else {
                    port.disable()
                };
                if rollback.is_err() {
                    eprintln!("autostart rollback failed");
                    let system_truth = port.is_enabled()?;
                    let authoritative = state
                        .apply_authoritative_autostart(system_truth)
                        .await
                        .map_err(|_| AutostartError)?;
                    if !authoritative.persisted {
                        eprintln!("autostart truth is pending disk repair");
                    }
                    if publish(authoritative.settings).await.is_err() {
                        eprintln!("settings change event could not be published");
                    }
                }
            } else {
                let authoritative = state
                    .apply_authoritative_autostart(actual)
                    .await
                    .map_err(|_| AutostartError)?;
                if !authoritative.persisted {
                    eprintln!("autostart truth is pending disk repair");
                }
                if publish(authoritative.settings).await.is_err() {
                    eprintln!("settings change event could not be published");
                }
            }
            Err(AutostartError)
        }
    }
}

pub async fn reconcile_autostart(
    port: &impl AutostartPort,
    state: &SettingsState,
) -> Result<AppSettings, AutostartError> {
    let _publication = state.lock_publication().await;
    let actual = port.is_enabled()?;
    let current = state.get().await;
    if current.desktop.autostart == actual {
        return Ok(current);
    }
    let authoritative = state
        .apply_authoritative_autostart(actual)
        .await
        .map_err(|_| AutostartError)?;
    if !authoritative.persisted {
        eprintln!("autostart startup repair pending");
    }
    Ok(authoritative.settings)
}

pub async fn reconcile_autostart_startup(
    port: &impl AutostartPort,
    state: &SettingsState,
) -> StartupAutostartOutcome {
    match reconcile_autostart(port, state).await {
        Ok(settings) => StartupAutostartOutcome::Reconciled(settings),
        Err(_) => StartupAutostartOutcome::Unavailable {
            diagnostic: AUTOSTART_STARTUP_UNAVAILABLE,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::settings::{store::MemorySettingsStore, SettingsState};

    #[derive(Default)]
    struct FakeAutostart {
        enabled: Mutex<bool>,
        fail_query: bool,
        fail_enable: bool,
        fail_disable: bool,
        calls: Mutex<Vec<&'static str>>,
    }

    impl FakeAutostart {
        fn enabled() -> Self {
            Self {
                enabled: Mutex::new(true),
                ..Self::default()
            }
        }

        fn failing_enable() -> Self {
            Self {
                fail_enable: true,
                ..Self::default()
            }
        }

        fn failing_disable() -> Self {
            Self {
                enabled: Mutex::new(true),
                fail_disable: true,
                ..Self::default()
            }
        }

        fn failing_query() -> Self {
            Self {
                fail_query: true,
                ..Self::default()
            }
        }
    }

    impl AutostartPort for FakeAutostart {
        fn is_enabled(&self) -> Result<bool, AutostartError> {
            self.calls.lock().unwrap().push("is_enabled");
            if self.fail_query {
                return Err(AutostartError);
            }
            Ok(*self.enabled.lock().unwrap())
        }

        fn enable(&self) -> Result<(), AutostartError> {
            self.calls.lock().unwrap().push("enable");
            if self.fail_enable {
                return Err(AutostartError);
            }
            *self.enabled.lock().unwrap() = true;
            Ok(())
        }

        fn disable(&self) -> Result<(), AutostartError> {
            self.calls.lock().unwrap().push("disable");
            if self.fail_disable {
                return Err(AutostartError);
            }
            *self.enabled.lock().unwrap() = false;
            Ok(())
        }
    }

    async fn settings_state() -> SettingsState {
        SettingsState::new(Arc::new(MemorySettingsStore::default()))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn failed_enable_keeps_persisted_autostart_false() {
        let port = FakeAutostart::failing_enable();
        let state = settings_state().await;

        let error = set_autostart_with(&port, &state, true).await.unwrap_err();

        assert_eq!(error.to_string(), "autostart operation failed");
        assert!(!state.get().await.desktop.autostart);
    }

    #[tokio::test]
    async fn startup_reconciles_store_to_real_system_state() {
        let port = FakeAutostart::enabled();
        let state = settings_state().await;

        reconcile_autostart(&port, &state).await.unwrap();

        assert!(state.get().await.desktop.autostart);
    }

    #[tokio::test]
    async fn startup_query_failure_is_nonfatal_and_reports_fixed_unavailable_diagnostic() {
        let port = FakeAutostart::failing_query();
        let state = settings_state().await;

        let outcome = reconcile_autostart_startup(&port, &state).await;

        assert_eq!(
            outcome,
            StartupAutostartOutcome::Unavailable {
                diagnostic: "autostart startup state unavailable",
            }
        );
        assert_eq!(state.get().await.revision, 0);
    }

    #[tokio::test]
    async fn matching_enabled_system_truth_wins_in_memory_when_store_save_fails() {
        let port = FakeAutostart::enabled();
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        backend.fail_saves();
        let published = Arc::new(Mutex::new(Vec::new()));

        let result = set_autostart_and_publish(&port, &state, true, {
            let published = published.clone();
            move |settings| async move {
                published.lock().unwrap().push(settings.clone());
                Ok(())
            }
        })
        .await;

        assert_eq!(result, Err(AutostartError));
        let current = state.get().await;
        assert!(current.desktop.autostart);
        assert_eq!(current.revision, 1);
        assert_eq!(*published.lock().unwrap(), vec![current]);
        assert_eq!(*port.calls.lock().unwrap(), vec!["is_enabled"]);
    }

    #[tokio::test]
    async fn matching_disabled_system_truth_wins_in_memory_when_store_save_fails() {
        let port = FakeAutostart::default();
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        state.update_autostart(true).await.unwrap();
        backend.fail_saves();
        let published = Arc::new(Mutex::new(Vec::new()));

        let result = set_autostart_and_publish(&port, &state, false, {
            let published = published.clone();
            move |settings| async move {
                published.lock().unwrap().push(settings.clone());
                Ok(())
            }
        })
        .await;

        assert_eq!(result, Err(AutostartError));
        let current = state.get().await;
        assert!(!current.desktop.autostart);
        assert_eq!(current.revision, 2);
        assert_eq!(*published.lock().unwrap(), vec![current]);
        assert_eq!(*port.calls.lock().unwrap(), vec!["is_enabled"]);
    }

    #[tokio::test]
    async fn failed_disable_keeps_persisted_autostart_true() {
        let port = FakeAutostart::failing_disable();
        let state = settings_state().await;
        state.update_autostart(true).await.unwrap();

        let error = set_autostart_with(&port, &state, false).await.unwrap_err();

        assert_eq!(error.to_string(), "autostart operation failed");
        assert!(state.get().await.desktop.autostart);
    }

    #[tokio::test]
    async fn startup_never_enables_autostart_from_a_true_store_value() {
        let port = FakeAutostart::default();
        let state = settings_state().await;
        state.update_autostart(true).await.unwrap();

        let settings = reconcile_autostart(&port, &state).await.unwrap();

        assert!(!settings.desktop.autostart);
        assert_eq!(*port.calls.lock().unwrap(), vec!["is_enabled"]);
    }

    #[tokio::test]
    async fn startup_retry_persists_real_system_state_after_one_save_failure() {
        let port = FakeAutostart::enabled();
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        backend.fail_next_saves(1);

        let settings = reconcile_autostart(&port, &state).await.unwrap();

        assert!(settings.desktop.autostart);
        assert_eq!(settings.revision, 1);
        assert_eq!(state.get().await, settings);
        assert_eq!(backend.save_count(), 1);
    }

    #[tokio::test]
    async fn startup_exposes_system_truth_in_memory_when_repair_still_fails() {
        let port = FakeAutostart::enabled();
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        backend.fail_saves();

        let settings = reconcile_autostart(&port, &state).await.unwrap();

        assert!(settings.desktop.autostart);
        assert_eq!(settings.revision, 1);
        assert_eq!(state.get().await, settings);
        assert_eq!(backend.save_count(), 0);
    }

    #[tokio::test]
    async fn failed_store_save_reverses_successful_system_enable() {
        let port = FakeAutostart::default();
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        backend.fail_next_saves(1);

        let error = set_autostart_with(&port, &state, true).await.unwrap_err();

        assert_eq!(error.to_string(), "autostart operation failed");
        assert!(!state.get().await.desktop.autostart);
        assert!(!port.is_enabled().unwrap());
        assert_eq!(
            *port.calls.lock().unwrap(),
            vec!["is_enabled", "enable", "disable", "is_enabled"]
        );
    }

    #[tokio::test]
    async fn failed_store_save_reverses_successful_system_disable() {
        let port = FakeAutostart::enabled();
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        state.update_autostart(true).await.unwrap();
        backend.fail_next_saves(1);

        let error = set_autostart_with(&port, &state, false).await.unwrap_err();

        assert_eq!(error.to_string(), "autostart operation failed");
        assert!(state.get().await.desktop.autostart);
        assert!(port.is_enabled().unwrap());
        assert_eq!(
            *port.calls.lock().unwrap(),
            vec!["is_enabled", "disable", "enable", "is_enabled"]
        );
    }

    #[tokio::test]
    async fn failed_disable_compensation_publishes_enabled_system_truth() {
        let port = FakeAutostart {
            fail_disable: true,
            ..FakeAutostart::default()
        };
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        backend.fail_saves();
        let published = Arc::new(Mutex::new(Vec::new()));

        let result = set_autostart_and_publish(&port, &state, true, {
            let published = published.clone();
            move |settings| async move {
                published.lock().unwrap().push(settings.desktop.autostart);
                Ok(())
            }
        })
        .await;

        assert_eq!(
            result.unwrap_err().to_string(),
            "autostart operation failed"
        );
        assert!(port.is_enabled().unwrap());
        assert!(state.get().await.desktop.autostart);
        assert_eq!(*published.lock().unwrap(), vec![true]);
        assert_eq!(
            *port.calls.lock().unwrap(),
            vec![
                "is_enabled",
                "enable",
                "disable",
                "is_enabled",
                "is_enabled"
            ]
        );
    }

    #[tokio::test]
    async fn failed_enable_compensation_publishes_disabled_system_truth() {
        let port = FakeAutostart {
            enabled: Mutex::new(true),
            fail_enable: true,
            ..FakeAutostart::default()
        };
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();
        state.update_autostart(true).await.unwrap();
        backend.fail_saves();
        let published = Arc::new(Mutex::new(Vec::new()));

        let result = set_autostart_and_publish(&port, &state, false, {
            let published = published.clone();
            move |settings| async move {
                published.lock().unwrap().push(settings.desktop.autostart);
                Ok(())
            }
        })
        .await;

        assert_eq!(
            result.unwrap_err().to_string(),
            "autostart operation failed"
        );
        assert!(!port.is_enabled().unwrap());
        assert!(!state.get().await.desktop.autostart);
        assert_eq!(*published.lock().unwrap(), vec![false]);
        assert_eq!(
            *port.calls.lock().unwrap(),
            vec![
                "is_enabled",
                "disable",
                "enable",
                "is_enabled",
                "is_enabled"
            ]
        );
    }

    #[tokio::test]
    async fn startup_does_not_rewrite_matching_system_state() {
        let port = FakeAutostart::default();
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();

        let settings = reconcile_autostart(&port, &state).await.unwrap();

        assert_eq!(settings.revision, 0);
        assert_eq!(backend.save_count(), 0);
        assert_eq!(*port.calls.lock().unwrap(), vec!["is_enabled"]);
    }

    #[tokio::test]
    async fn successful_change_publishes_only_after_store_commit() {
        let port = FakeAutostart::default();
        let backend = Arc::new(MemorySettingsStore::default());
        let state = SettingsState::new(backend.clone()).await.unwrap();

        let settings = set_autostart_and_publish(&port, &state, true, |published| async move {
            assert_eq!(backend.save_count(), 1);
            assert!(published.desktop.autostart);
            Ok(())
        })
        .await
        .unwrap();

        assert!(settings.desktop.autostart);
        assert_eq!(settings.revision, 1);
    }

    #[tokio::test]
    async fn publication_failure_does_not_fail_a_committed_change() {
        let port = FakeAutostart::default();
        let state = settings_state().await;

        let settings = set_autostart_and_publish(&port, &state, true, |_| async { Err(()) })
            .await
            .unwrap();

        assert!(settings.desktop.autostart);
        assert_eq!(state.get().await, settings);
    }

    #[test]
    fn official_plugin_configuration_is_present_and_minimally_scoped() {
        let cargo = include_str!("../../Cargo.toml");
        let package: serde_json::Value =
            serde_json::from_str(include_str!("../../../package.json")).unwrap();
        let capabilities: serde_json::Value =
            serde_json::from_str(include_str!("../../capabilities/default.json")).unwrap();
        let lib = include_str!("../lib.rs");

        assert!(cargo.contains("tauri-plugin-autostart = \"2\""));
        assert!(package["dependencies"]["@tauri-apps/plugin-autostart"].is_string());
        assert!(lib.contains("tauri_plugin_autostart::MacosLauncher::LaunchAgent"));
        assert!(lib.contains("tauri_plugin_autostart::init("));
        let permissions = capabilities["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(serde_json::Value::as_str)
            .filter(|permission| permission.starts_with("autostart:"))
            .collect::<BTreeSet<_>>();
        assert_eq!(
            permissions,
            BTreeSet::from([
                "autostart:allow-disable",
                "autostart:allow-enable",
                "autostart:allow-is-enabled",
            ])
        );
    }
}
