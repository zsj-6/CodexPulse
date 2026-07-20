use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, RwLock};

use crate::history_state::TokenHistoryState;

use super::{
    discovery::{newest_snapshot_from_open_file, DEFAULT_DISCOVERY_LIMIT},
    model::UsageSnapshot,
};
pub use crate::security::TrustedSessionsRoot;

pub const SNAPSHOT_EVENT: &str = "usage://snapshot";
pub const DEBOUNCE_DELAY: Duration = Duration::from_millis(150);
pub const MAX_REFRESH_LATENCY: Duration = Duration::from_secs(1);
const EVENT_SIGNAL_CAPACITY: usize = 1;

pub trait HistoryInvalidator: Clone + Send + Sync + 'static {
    fn install_root(&self, root: Arc<TrustedSessionsRoot>);
    fn invalidate(&self);
}

impl HistoryInvalidator for TokenHistoryState {
    fn install_root(&self, root: Arc<TrustedSessionsRoot>) {
        self.install_root(root);
    }

    fn invalidate(&self) {
        self.invalidate();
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
    let Some(trusted_root) =
        TrustedSessionsRoot::open(root).map_err(|_| UsageWatcherError::Access)?
    else {
        return Ok(None);
    };

    initial_snapshot_from_trusted(&trusted_root)
}

fn initial_snapshot_from_trusted(
    root: &TrustedSessionsRoot,
) -> Result<Option<UsageSnapshot>, UsageWatcherError> {
    let files = root
        .recent_jsonl_descendants(DEFAULT_DISCOVERY_LIMIT)
        .map_err(|_| UsageWatcherError::Access)?;
    Ok(files
        .iter()
        .filter_map(|path| {
            root.open_relative_jsonl(path)
                .and_then(|file| newest_snapshot_from_open_file(file).ok().flatten())
        })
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

pub fn start_watcher<I: HistoryInvalidator>(
    app: AppHandle,
    root: PathBuf,
    state: UsageState,
    history_invalidator: I,
) -> Result<Option<UsageWatcher>, UsageWatcherError> {
    let watchers = Arc::new(Mutex::new(Vec::new()));
    let recovery_watchers = Arc::clone(&watchers);
    let recovery_task = Some(tauri::async_runtime::spawn(async move {
        let watcher = recover_watcher(root, Duration::from_secs(5), move |trusted_root| {
            install_active_watcher(
                app.clone(),
                trusted_root,
                state.clone(),
                history_invalidator.clone(),
            )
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

async fn install_active_watcher<I: HistoryInvalidator>(
    app: AppHandle,
    trusted_root: TrustedSessionsRoot,
    state: UsageState,
    history_invalidator: I,
) -> Result<RecommendedWatcher, UsageWatcherError> {
    let pending_paths = Arc::new(Mutex::new(HashSet::new()));
    let callback_paths = Arc::clone(&pending_paths);
    let (sender, receiver) = mpsc::channel(EVENT_SIGNAL_CAPACITY);
    let seed_state = state.clone();
    let ((watcher, initial_snapshot), trusted_root) = prepare_and_publish_root(
        trusted_root,
        history_invalidator.clone(),
        move |root| async move {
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
                .watch(&root.watch_path, RecursiveMode::Recursive)
                .map_err(|_| UsageWatcherError::Watch)?;
            let initial_snapshot = seed_initial_state(&root, &seed_state).await?;
            Ok((watcher, initial_snapshot))
        },
    )
    .await?;

    if let Some(snapshot) = initial_snapshot {
        let _ = app.emit(SNAPSHOT_EVENT, snapshot);
    }

    tauri::async_runtime::spawn(watch_events(
        app,
        trusted_root,
        state,
        history_invalidator,
        pending_paths,
        receiver,
    ));
    Ok(watcher)
}

async fn prepare_and_publish_root<T, I, Prepare, PrepareFuture>(
    trusted_root: TrustedSessionsRoot,
    history_invalidator: I,
    prepare: Prepare,
) -> Result<(T, Arc<TrustedSessionsRoot>), UsageWatcherError>
where
    I: HistoryInvalidator,
    Prepare: FnOnce(Arc<TrustedSessionsRoot>) -> PrepareFuture,
    PrepareFuture: std::future::Future<Output = Result<T, UsageWatcherError>>,
{
    let trusted_root = Arc::new(trusted_root);
    let prepared = prepare(trusted_root.clone()).await?;
    history_invalidator.install_root(trusted_root.clone());
    Ok((prepared, trusted_root))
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
    root: Arc<TrustedSessionsRoot>,
    state: UsageState,
    history_invalidator: impl HistoryInvalidator,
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
        invalidate_history_for_paths(&root, &paths, &history_invalidator);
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

pub fn invalidate_history_for_paths(
    root: &TrustedSessionsRoot,
    paths: &[PathBuf],
    invalidator: &impl HistoryInvalidator,
) {
    if paths
        .iter()
        .any(|path| root.contains_jsonl_event_path(path))
    {
        invalidator.invalidate();
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{self, File},
        path::Path,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        },
        time::Duration,
    };

    use tokio::time::Instant;

    use super::{
        debounce_deadline, initial_snapshot, invalidate_history_for_paths,
        prepare_and_publish_root, refresh_paths, HistoryInvalidator, TrustedSessionsRoot,
        UsageState, DEBOUNCE_DELAY, MAX_REFRESH_LATENCY,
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

        let refreshed = refresh_paths(&state, &trusted, std::slice::from_ref(&session))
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

    #[cfg(unix)]
    #[tokio::test]
    async fn refresh_rejects_a_file_reached_through_a_symlinked_directory() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let outside = temp.path().join("outside");
        let linked = sessions.join("linked");
        let session = outside.join("session.jsonl");
        write_snapshot(&session, "2026-07-19T00:03:00Z", 180);
        fs::create_dir_all(&sessions).unwrap();

        symlink_dir(&outside, &linked).expect("watcher symlink fixture setup failed");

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

    #[cfg(windows)]
    #[tokio::test]
    async fn refresh_rejects_a_file_reached_through_a_junction() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let outside = temp.path().join("outside");
        let linked = sessions.join("linked");
        let session = outside.join("session.jsonl");
        write_snapshot(&session, "2026-07-19T00:03:00Z", 180);
        fs::create_dir_all(&sessions).unwrap();
        create_junction(&outside, &linked);

        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();
        let state = UsageState::default();
        assert!(
            refresh_paths(&state, &trusted, &[linked.join("session.jsonl")])
                .await
                .unwrap()
                .is_none()
        );
        assert!(state.current().await.is_none());

        fs::remove_dir(&linked).unwrap();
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

    #[test]
    fn initial_snapshot_preserves_newest_modified_file_limit_with_capability_discovery() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let now = std::time::SystemTime::now();
        for index in 0..super::DEFAULT_DISCOVERY_LIMIT {
            let path = sessions.join(format!("old-{index:02}.jsonl"));
            write_snapshot(&path, "2026-07-19T00:00:00Z", 10);
            File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(now - Duration::from_secs(60))
                .unwrap();
        }
        let newest = sessions.join("zz-newest.jsonl");
        write_snapshot(&newest, "2026-07-19T00:10:00Z", 999);
        File::options()
            .write(true)
            .open(newest)
            .unwrap()
            .set_modified(now)
            .unwrap();

        let snapshot = initial_snapshot(&sessions).unwrap().unwrap();

        assert_eq!(snapshot.tokens.total_tokens, 999);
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
    fn create_junction(target: &Path, link: &Path) {
        let output = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .expect("watcher junction fixture setup failed");
        assert!(
            output.status.success(),
            "watcher junction fixture setup failed"
        );
    }

    #[derive(Clone)]
    struct CountingInvalidator(Arc<AtomicUsize>);

    impl HistoryInvalidator for CountingInvalidator {
        fn install_root(&self, _root: Arc<TrustedSessionsRoot>) {}

        fn invalidate(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn history_invalidation_accepts_only_sessions_jsonl_paths_and_coalesces_a_batch() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        fs::create_dir_all(sessions.join("nested")).unwrap();
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let invalidator = CountingInvalidator(count.clone());

        invalidate_history_for_paths(
            &trusted,
            &[
                sessions.join("first.jsonl"),
                sessions.join("nested/second.jsonl"),
                sessions.join("note.txt"),
                temp.path().join("outside.jsonl"),
            ],
            &invalidator,
        );

        assert_eq!(count.load(Ordering::SeqCst), 1);
        invalidate_history_for_paths(
            &trusted,
            &[sessions.join("note.txt"), temp.path().join("outside.jsonl")],
            &invalidator,
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[derive(Clone, Default)]
    struct PublishingInvalidator(Arc<AtomicUsize>);

    impl HistoryInvalidator for PublishingInvalidator {
        fn install_root(&self, _root: Arc<TrustedSessionsRoot>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn invalidate(&self) {}
    }

    #[tokio::test]
    async fn recovery_publishes_a_root_only_after_watcher_registration_succeeds() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        fs::create_dir_all(&sessions).unwrap();
        let attempts = Arc::new(AtomicUsize::new(0));
        let publications = PublishingInvalidator::default();
        let recovery_attempts = attempts.clone();
        let recovery_publications = publications.clone();

        let installed = super::recover_watcher(sessions, Duration::from_millis(1), move |root| {
            let attempts = recovery_attempts.clone();
            let publications = recovery_publications.clone();
            async move {
                prepare_and_publish_root(root, publications, |_root| async move {
                    if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                        Err(super::UsageWatcherError::Watch)
                    } else {
                        Ok("registered-watcher")
                    }
                })
                .await
                .map(|(watcher, _root)| watcher)
            }
        })
        .await;

        assert_eq!(installed, "registered-watcher");
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert_eq!(publications.0.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn failed_setup_after_registration_never_publishes_the_root() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        fs::create_dir_all(&sessions).unwrap();
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();
        let publications = PublishingInvalidator::default();

        let result = prepare_and_publish_root(trusted, publications.clone(), |_root| async {
            Err::<(), _>(super::UsageWatcherError::Access)
        })
        .await;

        assert!(matches!(result, Err(super::UsageWatcherError::Access)));
        assert_eq!(publications.0.load(Ordering::SeqCst), 0);
    }
}
