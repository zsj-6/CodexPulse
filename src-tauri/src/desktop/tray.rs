use std::{future::Future, sync::Mutex};

use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, EventId, Listener, Manager, Runtime, WindowEvent,
};
use thiserror::Error;
use tokio::sync::mpsc;

use crate::{
    desktop::{
        autostart::{set_autostart_and_publish, AutostartError, AutostartPort},
        window::show_main_window,
    },
    settings::{commands::SETTINGS_CHANGED_EVENT, AppSettings, SettingsState},
};

pub const SHOW_ID: &str = "show";
pub const AUTOSTART_ID: &str = "autostart";
pub const SETTINGS_ID: &str = "settings";
pub const QUIT_ID: &str = "quit";

pub const SHOW_LABEL: &str = "显示悬浮窗";
pub const AUTOSTART_LABEL: &str = "开机启动";
pub const SETTINGS_LABEL: &str = "设置";
pub const QUIT_LABEL: &str = "退出";

pub const OPEN_SETTINGS_EVENT: &str = "window://open-settings";
pub const AUTOSTART_FAILED_EVENT: &str = "autostart://failed";
pub const TRAY_MENU: [(&str, &str, bool); 4] = [
    (SHOW_ID, SHOW_LABEL, false),
    (AUTOSTART_ID, AUTOSTART_LABEL, true),
    (SETTINGS_ID, SETTINGS_LABEL, false),
    (QUIT_ID, QUIT_LABEL, false),
];

fn autostart_from_settings_event(payload: &str) -> Result<bool, ()> {
    serde_json::from_str::<AppSettings>(payload)
        .map(|settings| settings.desktop.autostart)
        .map_err(|_| ())
}

#[cfg(test)]
fn has_desktop_setup_guard(source: &str) -> bool {
    source.lines().collect::<Vec<_>>().windows(2).any(|lines| {
        lines[0].trim() == "#[cfg(desktop)]" && lines[1].trim() == "use desktop::tray::setup_tray;"
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayInput<'a> {
    LeftClick,
    Menu(&'a str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    Hide,
    SetAutostart(bool),
    OpenSettings,
    Quit,
    Ignore,
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("tray operation failed")]
pub struct TrayError;

pub trait TrayPort {
    fn show(&self) -> Result<(), TrayError>;
    fn hide(&self) -> Result<(), TrayError>;
    fn open_settings(&self) -> Result<(), TrayError>;
    fn quit(&self);
}

trait TrayAutostartCheck {
    fn set_checked(&self, checked: bool) -> Result<(), ()>;
}

impl<R: Runtime> TrayAutostartCheck for CheckMenuItem<R> {
    fn set_checked(&self, checked: bool) -> Result<(), ()> {
        CheckMenuItem::set_checked(self, checked).map_err(|_| ())
    }
}

async fn apply_tray_autostart<A, C, F, Fut, N>(
    port: &A,
    state: &SettingsState,
    check: &C,
    enabled: bool,
    publish: F,
    notify_failure: N,
) -> Result<AppSettings, AutostartError>
where
    A: AutostartPort,
    C: TrayAutostartCheck,
    F: FnOnce(AppSettings) -> Fut,
    Fut: Future<Output = Result<(), ()>>,
    N: FnOnce() -> Result<(), ()>,
{
    let result = set_autostart_and_publish(port, state, enabled, publish).await;
    if result.is_err() {
        let current = state.get().await;
        if check.set_checked(current.desktop.autostart).is_err() {
            eprintln!("tray autostart state could not be restored");
        }
        if notify_failure().is_err() {
            eprintln!("tray autostart failure event could not be published");
        }
        eprintln!("tray autostart operation failed");
    }
    result
}

pub fn execute_action(port: &impl TrayPort, action: TrayAction) {
    let result = match action {
        TrayAction::Show => port.show(),
        TrayAction::Hide => port.hide(),
        TrayAction::OpenSettings => port.open_settings(),
        TrayAction::Quit => {
            port.quit();
            Ok(())
        }
        TrayAction::SetAutostart(_) | TrayAction::Ignore => Ok(()),
    };
    if result.is_err() {
        eprintln!("tray action failed");
    }
}

impl<R: Runtime> TrayPort for AppHandle<R> {
    fn show(&self) -> Result<(), TrayError> {
        show_main_window(self).map_err(|_| TrayError)
    }

    fn hide(&self) -> Result<(), TrayError> {
        self.get_webview_window("main")
            .ok_or(TrayError)?
            .hide()
            .map_err(|_| TrayError)
    }

    fn open_settings(&self) -> Result<(), TrayError> {
        let show_result = show_main_window(self);
        let emit_result = self.emit(OPEN_SETTINGS_EVENT, ());
        if show_result.is_err() || emit_result.is_err() {
            Err(TrayError)
        } else {
            Ok(())
        }
    }

    fn quit(&self) {
        let app = self.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(desktop) = app.try_state::<crate::desktop::window::DesktopState<R>>() {
                desktop.flush_latest().await;
            }
            app.exit(0);
        });
    }
}

pub struct TrayState<R: Runtime> {
    app: AppHandle<R>,
    _tray: TrayIcon<R>,
    _autostart_item: CheckMenuItem<R>,
    settings_listener: EventId,
    autostart_task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
}

impl<R: Runtime> Drop for TrayState<R> {
    fn drop(&mut self) {
        self.app.unlisten(self.settings_listener);
        if let Ok(mut task) = self.autostart_task.lock() {
            if let Some(task) = task.take() {
                task.abort();
            }
        }
    }
}

pub fn setup_tray<R: Runtime>(app: &AppHandle<R>) -> Result<TrayState<R>, TrayError> {
    let settings = tauri::async_runtime::block_on(app.state::<SettingsState>().get());
    let show_item =
        MenuItem::with_id(app, SHOW_ID, SHOW_LABEL, true, None::<&str>).map_err(|_| TrayError)?;
    let autostart_item = CheckMenuItem::with_id(
        app,
        AUTOSTART_ID,
        AUTOSTART_LABEL,
        true,
        settings.desktop.autostart,
        None::<&str>,
    )
    .map_err(|_| TrayError)?;
    let settings_item = MenuItem::with_id(app, SETTINGS_ID, SETTINGS_LABEL, true, None::<&str>)
        .map_err(|_| TrayError)?;
    let quit_item =
        MenuItem::with_id(app, QUIT_ID, QUIT_LABEL, true, None::<&str>).map_err(|_| TrayError)?;
    let menu = Menu::with_items(
        app,
        &[&show_item, &autostart_item, &settings_item, &quit_item],
    )
    .map_err(|_| TrayError)?;
    let icon = app.default_window_icon().cloned().ok_or(TrayError)?;

    let (autostart_sender, mut autostart_receiver) = mpsc::unbounded_channel::<bool>();
    let worker_app = app.clone();
    let worker_item = autostart_item.clone();
    let autostart_task = tauri::async_runtime::spawn(async move {
        while let Some(enabled) = autostart_receiver.recv().await {
            let state = worker_app.state::<SettingsState>();
            let publish_app = worker_app.clone();
            let failure_app = worker_app.clone();
            let _ = apply_tray_autostart(
                &worker_app,
                &state,
                &worker_item,
                enabled,
                move |settings| {
                    let app = publish_app.clone();
                    async move { app.emit(SETTINGS_CHANGED_EVENT, settings).map_err(|_| ()) }
                },
                move || failure_app.emit(AUTOSTART_FAILED_EVENT, ()).map_err(|_| ()),
            )
            .await;
        }
    });

    let menu_sender = autostart_sender.clone();
    let menu_autostart_item = autostart_item.clone();
    let tray = TrayIconBuilder::new()
        .icon(icon)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| {
            let id = event.id().as_ref();
            if id == AUTOSTART_ID {
                match menu_autostart_item.is_checked() {
                    Ok(enabled) => {
                        if menu_sender.send(enabled).is_err() {
                            eprintln!("tray autostart request could not be queued");
                        }
                    }
                    Err(_) => eprintln!("tray autostart state unavailable"),
                }
                return;
            }
            execute_action(app, tray_action(TrayInput::Menu(id), false));
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                let app = tray.app_handle();
                let visible = app
                    .get_webview_window("main")
                    .and_then(|window| window.is_visible().ok())
                    .unwrap_or(false);
                execute_action(app, tray_action(TrayInput::LeftClick, visible));
            }
        })
        .build(app)
        .map_err(|_| TrayError)?;

    let listener_item = autostart_item.clone();
    let settings_listener = app.listen(SETTINGS_CHANGED_EVENT, move |event| {
        let Ok(autostart) = autostart_from_settings_event(event.payload()) else {
            eprintln!("tray settings event could not be applied");
            return;
        };
        if listener_item.set_checked(autostart).is_err() {
            eprintln!("tray autostart state could not be synchronized");
        }
    });

    if let Some(window) = app.get_webview_window("main") {
        let window_to_hide = window.clone();
        window.on_window_event(move |event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if window_to_hide.hide().is_err() {
                    eprintln!("main window could not be hidden");
                }
            }
        });
    }

    Ok(TrayState {
        app: app.clone(),
        _tray: tray,
        _autostart_item: autostart_item,
        settings_listener,
        autostart_task: Mutex::new(Some(autostart_task)),
    })
}

pub fn tray_action(input: TrayInput<'_>, current_state: bool) -> TrayAction {
    match input {
        TrayInput::LeftClick if current_state => TrayAction::Hide,
        TrayInput::LeftClick => TrayAction::Show,
        TrayInput::Menu(SHOW_ID) => TrayAction::Show,
        TrayInput::Menu(AUTOSTART_ID) => TrayAction::SetAutostart(!current_state),
        TrayInput::Menu(SETTINGS_ID) => TrayAction::OpenSettings,
        TrayInput::Menu(QUIT_ID) => TrayAction::Quit,
        TrayInput::Menu(_) => TrayAction::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    };

    use super::*;
    use crate::{desktop::autostart::AutostartPort, settings::store::MemorySettingsStore};

    #[derive(Default)]
    struct FakeTrayPort {
        calls: Mutex<Vec<&'static str>>,
    }

    struct FailingEnable;

    impl AutostartPort for FailingEnable {
        fn is_enabled(&self) -> Result<bool, AutostartError> {
            Ok(false)
        }

        fn enable(&self) -> Result<(), AutostartError> {
            Err(AutostartError)
        }

        fn disable(&self) -> Result<(), AutostartError> {
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeAutostartCheck {
        values: Mutex<Vec<bool>>,
    }

    impl TrayAutostartCheck for FakeAutostartCheck {
        fn set_checked(&self, checked: bool) -> Result<(), ()> {
            self.values.lock().unwrap().push(checked);
            Ok(())
        }
    }

    impl TrayPort for FakeTrayPort {
        fn show(&self) -> Result<(), TrayError> {
            self.calls.lock().unwrap().push("show");
            Ok(())
        }

        fn hide(&self) -> Result<(), TrayError> {
            self.calls.lock().unwrap().push("hide");
            Ok(())
        }

        fn open_settings(&self) -> Result<(), TrayError> {
            self.calls.lock().unwrap().push("open_settings");
            Ok(())
        }

        fn quit(&self) {
            self.calls.lock().unwrap().push("quit");
        }
    }

    #[test]
    fn left_click_toggles_visibility_and_never_exits() {
        assert_eq!(tray_action(TrayInput::LeftClick, false), TrayAction::Show);
        assert_eq!(tray_action(TrayInput::LeftClick, true), TrayAction::Hide);
    }

    #[test]
    fn menu_ids_map_to_exact_actions() {
        assert_eq!(
            tray_action(TrayInput::Menu("show"), false),
            TrayAction::Show
        );
        assert_eq!(
            tray_action(TrayInput::Menu("autostart"), false),
            TrayAction::SetAutostart(true)
        );
        assert_eq!(
            tray_action(TrayInput::Menu("autostart"), true),
            TrayAction::SetAutostart(false)
        );
        assert_eq!(
            tray_action(TrayInput::Menu("settings"), false),
            TrayAction::OpenSettings
        );
        assert_eq!(tray_action(TrayInput::Menu("quit"), true), TrayAction::Quit);
        assert_eq!(
            tray_action(TrayInput::Menu("unexpected"), true),
            TrayAction::Ignore
        );
    }

    #[test]
    fn tray_contract_has_stable_ids_labels_and_event_name() {
        assert_eq!(SHOW_ID, "show");
        assert_eq!(AUTOSTART_ID, "autostart");
        assert_eq!(SETTINGS_ID, "settings");
        assert_eq!(QUIT_ID, "quit");
        assert_eq!(SHOW_LABEL, "显示悬浮窗");
        assert_eq!(AUTOSTART_LABEL, "开机启动");
        assert_eq!(SETTINGS_LABEL, "设置");
        assert_eq!(QUIT_LABEL, "退出");
        assert_eq!(OPEN_SETTINGS_EVENT, "window://open-settings");
        assert_eq!(AUTOSTART_FAILED_EVENT, "autostart://failed");
        assert_eq!(
            TRAY_MENU,
            [
                (SHOW_ID, SHOW_LABEL, false),
                (AUTOSTART_ID, AUTOSTART_LABEL, true),
                (SETTINGS_ID, SETTINGS_LABEL, false),
                (QUIT_ID, QUIT_LABEL, false),
            ]
        );
    }

    #[test]
    fn native_actions_use_the_port_without_crossing_lifecycle_boundaries() {
        let port = FakeTrayPort::default();
        execute_action(&port, TrayAction::Show);
        execute_action(&port, TrayAction::Hide);
        execute_action(&port, TrayAction::OpenSettings);
        execute_action(&port, TrayAction::SetAutostart(true));
        execute_action(&port, TrayAction::Quit);
        execute_action(&port, TrayAction::Ignore);

        assert_eq!(
            *port.calls.lock().unwrap(),
            vec!["show", "hide", "open_settings", "quit"]
        );
    }

    #[test]
    fn native_tray_feature_and_single_setup_are_configured() {
        let cargo = include_str!("../../Cargo.toml");
        let lib = include_str!("../lib.rs");

        assert!(cargo.contains("tauri = { version = \"2\", features = [\"tray-icon\"] }"));
        assert!(has_desktop_setup_guard(lib));
        assert!(has_desktop_setup_guard(
            "#[cfg(desktop)]\r\nuse desktop::tray::setup_tray;"
        ));
        assert_eq!(lib.matches("setup_tray(app.handle()").count(), 1);
    }

    #[tokio::test]
    async fn failed_tray_autostart_restores_truth_and_notifies_the_ui_once() {
        let state = SettingsState::new(Arc::new(MemorySettingsStore::default()))
            .await
            .unwrap();
        let check = FakeAutostartCheck::default();
        let notifications = AtomicUsize::new(0);

        let result = apply_tray_autostart(
            &FailingEnable,
            &state,
            &check,
            true,
            |_| async { Ok(()) },
            || {
                notifications.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await;

        assert!(result.is_err());
        assert!(!state.get().await.desktop.autostart);
        assert_eq!(*check.values.lock().unwrap(), vec![false]);
        assert_eq!(notifications.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn settings_events_expose_only_the_validated_autostart_check() {
        let settings = AppSettings::default();
        let payload = serde_json::to_string(&settings).unwrap();

        assert_eq!(autostart_from_settings_event(&payload), Ok(false));
        assert_eq!(autostart_from_settings_event("not settings"), Err(()));
    }
}
