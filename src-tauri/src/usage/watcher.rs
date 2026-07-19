use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, RwLock};

use super::{
    discovery::{newest_snapshot, recent_jsonl_files, DEFAULT_DISCOVERY_LIMIT},
    model::UsageSnapshot,
};

pub const SNAPSHOT_EVENT: &str = "usage://snapshot";
pub const DEBOUNCE_DELAY: Duration = Duration::from_millis(150);

#[derive(Clone, Default)]
pub struct UsageState(pub Arc<RwLock<Option<UsageSnapshot>>>);

impl UsageState {
    pub async fn current(&self) -> Option<UsageSnapshot> {
        self.0.read().await.clone()
    }

    pub async fn replace(&self, snapshot: UsageSnapshot) {
        *self.0.write().await = Some(snapshot);
    }

    pub(crate) async fn replace_if_newer(&self, snapshot: UsageSnapshot) -> bool {
        let mut current = self.0.write().await;
        if current
            .as_ref()
            .is_some_and(|existing| existing.observed_at >= snapshot.observed_at)
        {
            return false;
        }
        *current = Some(snapshot);
        true
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UsageWatcherError {
    #[error("failed to access Codex session data")]
    Access,
    #[error("failed to watch Codex session data")]
    Watch,
}

pub struct UsageWatcher {
    _watcher: Mutex<RecommendedWatcher>,
}

pub fn initial_snapshot(root: &Path) -> Result<Option<UsageSnapshot>, UsageWatcherError> {
    if !sessions_root_exists(root)? {
        return Ok(None);
    }

    let files =
        recent_jsonl_files(root, DEFAULT_DISCOVERY_LIMIT).map_err(|_| UsageWatcherError::Access)?;
    newest_snapshot(&files).map_err(|_| UsageWatcherError::Access)
}

pub fn start_watcher(
    app: AppHandle,
    root: PathBuf,
    state: UsageState,
) -> Result<Option<UsageWatcher>, UsageWatcherError> {
    if !sessions_root_exists(&root)? {
        return Ok(None);
    }

    let (sender, receiver) = mpsc::unbounded_channel();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
        if let Ok(event) = result {
            let _ = sender.send(event.paths);
        }
    })
    .map_err(|_| UsageWatcherError::Watch)?;
    watcher
        .watch(&root, RecursiveMode::Recursive)
        .map_err(|_| UsageWatcherError::Watch)?;

    tauri::async_runtime::spawn(watch_events(app, root, state, receiver));
    Ok(Some(UsageWatcher {
        _watcher: Mutex::new(watcher),
    }))
}

fn sessions_root_exists(root: &Path) -> Result<bool, UsageWatcherError> {
    match fs::symlink_metadata(root) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            Err(UsageWatcherError::Access)
        }
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(UsageWatcherError::Access),
    }
}

pub async fn refresh_paths(
    state: &UsageState,
    root: &Path,
    paths: &[PathBuf],
) -> Result<Option<UsageSnapshot>, UsageWatcherError> {
    let mut newest = None;
    for path in paths {
        let Some(snapshot) = snapshot_from_changed_file(root, path) else {
            continue;
        };
        if newest
            .as_ref()
            .is_none_or(|current: &UsageSnapshot| snapshot.observed_at > current.observed_at)
        {
            newest = Some(snapshot);
        }
    }

    let Some(snapshot) = newest else {
        return Ok(None);
    };
    if state.replace_if_newer(snapshot.clone()).await {
        Ok(Some(snapshot))
    } else {
        Ok(None)
    }
}

fn snapshot_from_changed_file(root: &Path, path: &Path) -> Option<UsageSnapshot> {
    if path.extension().and_then(|extension| extension.to_str()) != Some("jsonl") {
        return None;
    }
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.file_type().is_file() {
        return None;
    }
    let canonical_root = root.canonicalize().ok()?;
    let canonical_path = path.canonicalize().ok()?;
    if !canonical_path.starts_with(canonical_root) {
        return None;
    }
    newest_snapshot(&[canonical_path]).ok().flatten()
}

async fn watch_events(
    app: AppHandle,
    root: PathBuf,
    state: UsageState,
    mut receiver: mpsc::UnboundedReceiver<Vec<PathBuf>>,
) {
    while let Some(paths) = receiver.recv().await {
        let mut pending = paths.into_iter().collect::<HashSet<_>>();
        let delay = tokio::time::sleep(DEBOUNCE_DELAY);
        tokio::pin!(delay);

        loop {
            tokio::select! {
                next = receiver.recv() => {
                    let Some(paths) = next else { break };
                    pending.extend(paths);
                    delay.as_mut().reset(tokio::time::Instant::now() + DEBOUNCE_DELAY);
                }
                _ = &mut delay => break,
            }
        }

        let paths = pending.into_iter().collect::<Vec<_>>();
        if let Ok(Some(snapshot)) = refresh_paths(&state, &root, &paths).await {
            let _ = app.emit(SNAPSHOT_EVENT, snapshot);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::{initial_snapshot, refresh_paths, UsageState, DEBOUNCE_DELAY};
    use crate::usage::model::{TokenUsage, UsageSnapshot};

    fn snapshot_at(observed_at: i64) -> UsageSnapshot {
        UsageSnapshot {
            windows: Vec::new(),
            tokens: TokenUsage::default(),
            observed_at,
            stale: false,
        }
    }

    #[tokio::test]
    async fn replacing_state_keeps_only_latest_snapshot() {
        let state = UsageState::default();
        state.replace(snapshot_at(10)).await;
        state.replace(snapshot_at(20)).await;
        assert_eq!(state.current().await.unwrap().observed_at, 20);
    }

    #[tokio::test]
    async fn refresh_keeps_valid_newer_snapshots_only() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let session = sessions.join("session.jsonl");
        write_snapshot(&session, "2026-07-19T00:00:20Z", 20);
        let state = UsageState::default();
        state.replace(snapshot_at(10)).await;

        let refreshed = refresh_paths(&state, &sessions, &[session.clone()])
            .await
            .unwrap();
        assert_eq!(refreshed.unwrap().observed_at, 1_784_419_220);

        write_snapshot(&session, "2026-07-19T00:00:05Z", 5);
        assert!(refresh_paths(&state, &sessions, &[session])
            .await
            .unwrap()
            .is_none());
        assert_eq!(state.current().await.unwrap().observed_at, 1_784_419_220);
    }

    #[tokio::test]
    async fn refresh_ignores_non_jsonl_and_out_of_root_paths() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let auth = temp.path().join("auth.json");
        let note = sessions.join("note.txt");
        write_snapshot(&auth, "2026-07-19T00:01:00Z", 60);
        write_snapshot(&note, "2026-07-19T00:02:00Z", 120);
        let state = UsageState::default();

        assert!(refresh_paths(&state, &sessions, &[auth, note])
            .await
            .unwrap()
            .is_none());
        assert!(state.current().await.is_none());
    }

    #[tokio::test]
    async fn refresh_rejects_parent_components_that_escape_the_sessions_root() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        fs::create_dir_all(sessions.join("nested")).unwrap();
        let outside = temp.path().join("outside.jsonl");
        write_snapshot(&outside, "2026-07-19T00:03:00Z", 180);
        let escaping = sessions
            .join("nested")
            .join("..")
            .join("..")
            .join("outside.jsonl");
        let state = UsageState::default();

        assert!(refresh_paths(&state, &sessions, &[escaping])
            .await
            .unwrap()
            .is_none());
        assert!(state.current().await.is_none());
    }

    #[cfg(any(unix, windows))]
    #[tokio::test]
    async fn refresh_rejects_a_file_reached_through_a_symlinked_directory() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let outside = temp.path().join("outside");
        let linked = sessions.join("linked");
        let session = outside.join("session.jsonl");
        write_snapshot(&session, "2026-07-19T00:03:00Z", 180);
        fs::create_dir_all(&sessions).unwrap();

        if let Err(error) = symlink_dir(&outside, &linked) {
            #[cfg(windows)]
            if error.kind() == std::io::ErrorKind::PermissionDenied {
                return;
            }
            panic!("failed to create directory symlink: {error}");
        }

        let state = UsageState::default();
        assert!(
            refresh_paths(&state, &sessions, &[linked.join("session.jsonl")])
                .await
                .unwrap()
                .is_none()
        );
        assert!(state.current().await.is_none());
    }

    #[test]
    fn missing_sessions_directory_starts_empty() {
        let temp = tempfile::tempdir().unwrap();
        assert!(initial_snapshot(&temp.path().join("missing"))
            .unwrap()
            .is_none());
        assert_eq!(DEBOUNCE_DELAY.as_millis(), 150);
    }

    fn write_snapshot(path: &Path, timestamp: &str, total_tokens: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            serde_json::json!({
                "timestamp": timestamp,
                "payload": {
                    "type": "token_count",
                    "info": { "total_token_usage": { "total_tokens": total_tokens } }
                }
            })
            .to_string(),
        )
        .unwrap();
    }

    #[cfg(unix)]
    fn symlink_dir(original: &Path, link: &Path) -> std::io::Result<()> {
        std::os::unix::fs::symlink(original, link)
    }

    #[cfg(windows)]
    fn symlink_dir(original: &Path, link: &Path) -> std::io::Result<()> {
        std::os::windows::fs::symlink_dir(original, link).map_err(|error| {
            if error.raw_os_error() == Some(1314) {
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, error)
            } else {
                error
            }
        })
    }
}
