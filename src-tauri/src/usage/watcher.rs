use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{ambient_authority, fs::OpenOptions};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, RwLock};

use super::{
    discovery::{newest_snapshot_from_open_file, recent_jsonl_files, DEFAULT_DISCOVERY_LIMIT},
    model::UsageSnapshot,
};

pub const SNAPSHOT_EVENT: &str = "usage://snapshot";
pub const DEBOUNCE_DELAY: Duration = Duration::from_millis(150);
pub const MAX_REFRESH_LATENCY: Duration = Duration::from_secs(1);
const EVENT_SIGNAL_CAPACITY: usize = 1;

pub struct TrustedSessionsRoot {
    requested_path: PathBuf,
    watch_path: PathBuf,
    directory: cap_std::fs::Dir,
}

impl TrustedSessionsRoot {
    pub fn open(root: &Path) -> Result<Option<Self>, UsageWatcherError> {
        if !sessions_root_exists(root)? {
            return Ok(None);
        }
        let watch_path = root.canonicalize().map_err(|_| UsageWatcherError::Access)?;
        let directory = cap_std::fs::Dir::open_ambient_dir(&watch_path, ambient_authority())
            .map_err(|_| UsageWatcherError::Access)?;
        Ok(Some(Self {
            requested_path: root.to_owned(),
            watch_path,
            directory,
        }))
    }

    fn open_jsonl(&self, event_path: &Path) -> Option<std::fs::File> {
        if event_path
            .extension()
            .and_then(|extension| extension.to_str())
            != Some("jsonl")
        {
            return None;
        }
        let relative = event_path
            .strip_prefix(&self.watch_path)
            .or_else(|_| event_path.strip_prefix(&self.requested_path))
            .ok()?;
        let mut components = relative.components().peekable();
        let mut directory = self.directory.try_clone().ok()?;

        while let Some(component) = components.next() {
            let Component::Normal(name) = component else {
                return None;
            };
            if components.peek().is_some() {
                directory = directory.open_dir_nofollow(name).ok()?;
                continue;
            }

            let mut options = OpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            let file = directory.open_with(name, &options).ok()?;
            if !file.metadata().ok()?.is_file() {
                return None;
            }
            return Some(file.into_std());
        }
        None
    }
}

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
    _watchers: Arc<Mutex<Vec<RecommendedWatcher>>>,
    recovery_task: Option<tauri::async_runtime::JoinHandle<()>>,
}

impl Drop for UsageWatcher {
    fn drop(&mut self) {
        if let Some(task) = self.recovery_task.take() {
            task.abort();
        }
    }
}

pub fn initial_snapshot(root: &Path) -> Result<Option<UsageSnapshot>, UsageWatcherError> {
    let Some(trusted_root) = TrustedSessionsRoot::open(root)? else {
        return Ok(None);
    };

    initial_snapshot_from_trusted(&trusted_root)
}

fn initial_snapshot_from_trusted(
    root: &TrustedSessionsRoot,
) -> Result<Option<UsageSnapshot>, UsageWatcherError> {
    let files = recent_jsonl_files(&root.watch_path, DEFAULT_DISCOVERY_LIMIT)
        .map_err(|_| UsageWatcherError::Access)?;
    Ok(files
        .iter()
        .filter_map(|path| snapshot_from_changed_file(root, path))
        .max_by_key(|snapshot| snapshot.observed_at))
}

async fn seed_initial_state(
    root: &TrustedSessionsRoot,
    state: &UsageState,
) -> Result<Option<UsageSnapshot>, UsageWatcherError> {
    let Some(snapshot) = initial_snapshot_from_trusted(root)? else {
        return Ok(None);
    };
    if state.replace_if_newer(snapshot.clone()).await {
        Ok(Some(snapshot))
    } else {
        Ok(None)
    }
}

pub fn start_watcher(
    app: AppHandle,
    root: PathBuf,
    state: UsageState,
) -> Result<Option<UsageWatcher>, UsageWatcherError> {
    let watchers = Arc::new(Mutex::new(Vec::new()));
    let recovery_watchers = Arc::clone(&watchers);
    let recovery_task = Some(tauri::async_runtime::spawn(async move {
        let watcher = recover_watcher(root, Duration::from_secs(5), move |trusted_root| {
            install_active_watcher(app.clone(), trusted_root, state.clone())
        })
        .await;
        recovery_watchers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(watcher);
    }));

    Ok(Some(UsageWatcher {
        _watchers: watchers,
        recovery_task,
    }))
}

async fn recover_watcher<T, Install, InstallFuture>(
    root: PathBuf,
    retry_delay: Duration,
    mut install: Install,
) -> T
where
    Install: FnMut(TrustedSessionsRoot) -> InstallFuture,
    InstallFuture: std::future::Future<Output = Result<T, UsageWatcherError>>,
{
    loop {
        if let Ok(Some(trusted_root)) = TrustedSessionsRoot::open(&root) {
            if let Ok(watcher) = install(trusted_root).await {
                return watcher;
            }
        }
        tokio::time::sleep(retry_delay).await;
    }
}

async fn install_active_watcher(
    app: AppHandle,
    trusted_root: TrustedSessionsRoot,
    state: UsageState,
) -> Result<RecommendedWatcher, UsageWatcherError> {
    let pending_paths = Arc::new(Mutex::new(HashSet::new()));
    let callback_paths = Arc::clone(&pending_paths);
    let (sender, receiver) = mpsc::channel(EVENT_SIGNAL_CAPACITY);
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
        if let Ok(event) = result {
            callback_paths
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .extend(event.paths);
            let _ = sender.try_send(());
        }
    })
    .map_err(|_| UsageWatcherError::Watch)?;
    watcher
        .watch(&trusted_root.watch_path, RecursiveMode::Recursive)
        .map_err(|_| UsageWatcherError::Watch)?;

    if let Some(snapshot) = seed_initial_state(&trusted_root, &state).await? {
        let _ = app.emit(SNAPSHOT_EVENT, snapshot);
    }

    tauri::async_runtime::spawn(watch_events(
        app,
        trusted_root,
        state,
        pending_paths,
        receiver,
    ));
    Ok(watcher)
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
    root: &TrustedSessionsRoot,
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

fn snapshot_from_changed_file(root: &TrustedSessionsRoot, path: &Path) -> Option<UsageSnapshot> {
    let file = root.open_jsonl(path)?;
    newest_snapshot_from_open_file(file).ok().flatten()
}

async fn watch_events(
    app: AppHandle,
    root: TrustedSessionsRoot,
    state: UsageState,
    pending_paths: Arc<Mutex<HashSet<PathBuf>>>,
    mut receiver: mpsc::Receiver<()>,
) {
    while receiver.recv().await.is_some() {
        let first_event = tokio::time::Instant::now();
        let mut deadline = debounce_deadline(first_event, first_event);
        let mut channel_closed = false;

        loop {
            let delay = tokio::time::sleep_until(deadline);
            tokio::pin!(delay);
            tokio::select! {
                biased;
                _ = &mut delay => break,
                next = receiver.recv() => {
                    if next.is_none() {
                        channel_closed = true;
                        break;
                    }
                    deadline = debounce_deadline(first_event, tokio::time::Instant::now());
                }
            }
        }

        let paths = {
            let mut pending = pending_paths
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *pending)
                .into_iter()
                .collect::<Vec<_>>()
        };
        if let Ok(Some(snapshot)) = refresh_paths(&state, &root, &paths).await {
            let _ = app.emit(SNAPSHOT_EVENT, snapshot);
        }
        if channel_closed {
            break;
        }
    }
}

pub fn debounce_deadline(
    first_event: tokio::time::Instant,
    last_event: tokio::time::Instant,
) -> tokio::time::Instant {
    (last_event + DEBOUNCE_DELAY).min(first_event + MAX_REFRESH_LATENCY)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::Path,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        },
        time::Duration,
    };

    use tokio::time::Instant;

    use super::{
        debounce_deadline, initial_snapshot, refresh_paths, TrustedSessionsRoot, UsageState,
        DEBOUNCE_DELAY, MAX_REFRESH_LATENCY,
    };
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
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();
        let state = UsageState::default();
        state.replace(snapshot_at(10)).await;

        let refreshed = refresh_paths(&state, &trusted, &[session.clone()])
            .await
            .unwrap();
        assert_eq!(refreshed.unwrap().observed_at, 1_784_419_220);

        write_snapshot(&session, "2026-07-19T00:00:05Z", 5);
        assert!(refresh_paths(&state, &trusted, &[session])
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
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();
        let state = UsageState::default();

        assert!(refresh_paths(&state, &trusted, &[auth, note])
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
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();
        let escaping = sessions
            .join("nested")
            .join("..")
            .join("..")
            .join("outside.jsonl");
        let state = UsageState::default();

        assert!(refresh_paths(&state, &trusted, &[escaping])
            .await
            .unwrap()
            .is_none());
        assert!(state.current().await.is_none());
    }

    #[tokio::test]
    async fn refresh_does_not_follow_a_sessions_root_replaced_after_startup() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let original = temp.path().join("original-sessions");
        fs::create_dir_all(&sessions).unwrap();
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();

        if let Err(error) = fs::rename(&sessions, &original) {
            #[cfg(windows)]
            if error.raw_os_error() == Some(32) {
                return;
            }
            panic!("failed to replace sessions root: {error}");
        }
        let replacement = sessions.join("session.jsonl");
        write_snapshot(&replacement, "2026-07-19T00:04:00Z", 240);
        let state = UsageState::default();

        assert!(refresh_paths(&state, &trusted, &[replacement])
            .await
            .unwrap()
            .is_none());
        assert!(state.current().await.is_none());
    }

    #[test]
    fn continuous_events_cannot_extend_refresh_past_max_latency() {
        let first_event = Instant::now();
        let last_event = first_event + Duration::from_millis(900);

        assert_eq!(
            debounce_deadline(first_event, last_event),
            first_event + MAX_REFRESH_LATENCY
        );
        assert_eq!(DEBOUNCE_DELAY, Duration::from_millis(150));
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

        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();
        let state = UsageState::default();
        assert!(
            refresh_paths(&state, &trusted, &[linked.join("session.jsonl")])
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

    #[tokio::test]
    async fn recovered_root_seeds_state_from_existing_session() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join(".codex/sessions");
        let session = sessions.join("existing.jsonl");
        write_snapshot(&session, "2026-07-19T00:05:00Z", 300);
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();
        let state = UsageState::default();
        let seeded = super::seed_initial_state(&trusted, &state).await.unwrap();
        assert_eq!(seeded.unwrap().observed_at, 1_784_419_500);
        assert_eq!(state.current().await.unwrap().observed_at, 1_784_419_500);
    }

    #[tokio::test]
    async fn async_recovery_retries_install_and_retains_seeded_watcher() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join(".codex/sessions");
        let state = UsageState::default();
        let recovery_state = state.clone();
        let attempts = Arc::new(AtomicUsize::new(0));
        let recovery_attempts = Arc::clone(&attempts);
        let recovery = tokio::spawn(super::recover_watcher(
            sessions.clone(),
            Duration::from_millis(10),
            move |trusted| {
                let state = recovery_state.clone();
                let attempts = Arc::clone(&recovery_attempts);
                async move {
                    if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                        return Err(super::UsageWatcherError::Watch);
                    }
                    super::seed_initial_state(&trusted, &state).await?;
                    Ok("retained-watcher")
                }
            },
        ));

        tokio::time::sleep(Duration::from_millis(15)).await;
        write_snapshot(
            &sessions.join("existing.jsonl"),
            "2026-07-19T00:06:00Z",
            360,
        );

        assert_eq!(recovery.await.unwrap(), "retained-watcher");
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert_eq!(state.current().await.unwrap().observed_at, 1_784_419_560);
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
