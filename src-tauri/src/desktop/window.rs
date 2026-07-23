use std::{future::Future, sync::Mutex, time::Duration};

use tauri::{AppHandle, Manager, Monitor, Runtime, WebviewWindow, WindowEvent};
use tokio::{
    sync::watch,
    time::{sleep_until, Instant},
};

use crate::settings::{SavedWindowPosition, SettingsState};

use super::position::{
    logical_offset_from_physical, monitor, point, rect, restore_physical_position, size,
    MonitorGeometry, PhysicalPoint,
};

const MOVE_DEBOUNCE: Duration = Duration::from_millis(300);

async fn run_move_debounce<F, Fut>(mut receiver: watch::Receiver<Option<Instant>>, mut persist: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
{
    while receiver.changed().await.is_ok() {
        let Some(mut latest_signal) = *receiver.borrow_and_update() else {
            continue;
        };
        loop {
            sleep_until(latest_signal + MOVE_DEBOUNCE).await;
            let observed = *receiver.borrow_and_update();
            if let Some(newer_signal) = observed.filter(|value| *value > latest_signal) {
                latest_signal = newer_signal;
                continue;
            }
            persist().await;
            break;
        }
    }
}

pub struct DesktopState<R: Runtime> {
    window: WebviewWindow<R>,
    settings: SettingsState,
    move_signal: watch::Sender<Option<Instant>>,
    task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
}

impl<R: Runtime> DesktopState<R> {
    pub async fn flush_latest(&self) {
        persist_current_position(&self.window, &self.settings).await;
    }

    pub fn signal_revalidation(&self) {
        self.move_signal.send_replace(Some(Instant::now()));
    }
}

impl<R: Runtime> Drop for DesktopState<R> {
    fn drop(&mut self) {
        if let Ok(mut task) = self.task.lock() {
            if let Some(task) = task.take() {
                task.abort();
            }
        }
    }
}

pub fn start_position_persistence<R: Runtime>(
    window: WebviewWindow<R>,
    settings: SettingsState,
) -> DesktopState<R> {
    let (move_signal, receiver) = watch::channel(None);
    let listener_signal = move_signal.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
            listener_signal.send_replace(Some(Instant::now()));
        }
    });

    let task_window = window.clone();
    let task_settings = settings.clone();
    let task = tauri::async_runtime::spawn(run_move_debounce(receiver, move || {
        let window = task_window.clone();
        let settings = task_settings.clone();
        async move { persist_current_position(&window, &settings).await }
    }));

    DesktopState {
        window,
        settings,
        move_signal,
        task: Mutex::new(Some(task)),
    }
}

pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) -> Result<(), &'static str> {
    let window = app
        .get_webview_window("main")
        .ok_or("main window unavailable")?;
    let settings = app.state::<SettingsState>();
    let saved = tauri::async_runtime::block_on(settings.get())
        .desktop
        .window_position;

    if let (Ok(monitors), Ok(window_size)) = (monitor_geometries(&window), window.outer_size()) {
        if !monitors.is_empty() {
            let fallback = SavedWindowPosition {
                monitor_name: "__missing__".to_owned(),
                x: 0.0,
                y: 0.0,
            };
            let restored = restore_physical_position(
                saved.as_ref().unwrap_or(&fallback),
                &monitors,
                size(window_size.width, window_size.height),
            );
            if let Some(restored) = restored {
                let _ = window.set_position(tauri::PhysicalPosition::new(restored.x, restored.y));
            }
        }
    }

    window
        .show()
        .map_err(|_| "main window could not be shown")?;
    window
        .set_focus()
        .map_err(|_| "main window could not be focused")
}

async fn persist_current_position<R: Runtime>(window: &WebviewWindow<R>, settings: &SettingsState) {
    if persist_current_position_inner(window, settings)
        .await
        .is_err()
    {
        eprintln!("window position could not be persisted");
    }
}

async fn persist_current_position_inner<R: Runtime>(
    window: &WebviewWindow<R>,
    settings: &SettingsState,
) -> Result<(), ()> {
    // These native queries deliberately happen here, after the debounce has elapsed.
    let current = window.current_monitor().map_err(|_| ())?;
    let geometry = match current {
        Some(monitor) => geometry_from_monitor(&monitor, false),
        None => {
            let primary = window.primary_monitor().map_err(|_| ())?.ok_or(())?;
            geometry_from_monitor(&primary, true)
        }
    };
    let position = window.outer_position().map_err(|_| ())?;
    let window_size = window.outer_size().map_err(|_| ())?;
    let saved = logical_offset_from_physical(point(position.x, position.y), &geometry);
    let clamped = restore_physical_position(
        &saved,
        std::slice::from_ref(&geometry),
        size(window_size.width, window_size.height),
    )
    .ok_or(())?;
    if clamped
        != (PhysicalPoint {
            x: position.x,
            y: position.y,
        })
    {
        window
            .set_position(tauri::PhysicalPosition::new(clamped.x, clamped.y))
            .map_err(|_| ())?;
    }
    let saved = logical_offset_from_physical(clamped, &geometry);
    settings
        .update_window_position(saved)
        .await
        .map_err(|_| ())?;
    Ok(())
}

fn monitor_geometries<R: Runtime>(window: &WebviewWindow<R>) -> Result<Vec<MonitorGeometry>, ()> {
    let primary = window.primary_monitor().map_err(|_| ())?;
    let primary_key = primary.as_ref().map(monitor_key);
    window.available_monitors().map_err(|_| ()).map(|monitors| {
        monitors
            .iter()
            .map(|current| {
                let is_primary = primary_key
                    .as_ref()
                    .is_some_and(|key| *key == monitor_key(current));
                geometry_from_monitor(current, is_primary)
            })
            .collect()
    })
}

fn monitor_key(value: &Monitor) -> (Option<&str>, i32, i32) {
    (
        value.name().map(String::as_str),
        value.work_area().position.x,
        value.work_area().position.y,
    )
}

fn geometry_from_monitor(value: &Monitor, primary: bool) -> MonitorGeometry {
    let work_area = value.work_area();
    monitor(
        value.name().map(String::as_str).unwrap_or_default(),
        value.scale_factor(),
        rect(
            work_area.position.x,
            work_area.position.y,
            work_area.size.width,
            work_area.size.height,
        ),
        primary,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    use tokio::{sync::watch, time::Instant};

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn signal_ready_at_old_deadline_waits_three_hundred_ms_from_latest_signal() {
        let (sender, receiver) = watch::channel(None::<Instant>);
        let queries = Arc::new(AtomicUsize::new(0));
        let task_queries = queries.clone();
        let task = tokio::spawn(run_move_debounce(receiver, move || {
            task_queries.fetch_add(1, Ordering::SeqCst);
            async {}
        }));

        sender.send_replace(Some(Instant::now()));
        tokio::task::yield_now().await;
        tokio::time::advance(std::time::Duration::from_millis(299)).await;
        sender.send_replace(Some(Instant::now()));
        tokio::time::advance(std::time::Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(queries.load(Ordering::SeqCst), 0);

        tokio::time::advance(std::time::Duration::from_millis(299)).await;
        tokio::task::yield_now().await;
        assert_eq!(queries.load(Ordering::SeqCst), 1);

        drop(sender);
        task.await.unwrap();
    }
}
