use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, RwLock,
};

use serde::Serialize;
use tokio::sync::{Mutex, Notify};

use crate::{
    history::{aggregate_token_history, TokenHistorySnapshot},
    history_source::{load_history, HistoryLimits, HistoryLoad, HistorySourceError},
    security::TrustedSessionsRoot,
};

const DAY_SECONDS: i64 = 24 * 60 * 60;
const HISTORY_DAYS: i64 = 12 * 7;
pub const INVALID_TIME_RANGE_ERROR: &str = "invalid token history time range";
const LOAD_ERROR: &str = "failed to load local token history";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TokenHistoryUnavailableReason {
    SessionsUnavailable,
    WeeklyAllowanceUnavailable,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum TokenHistoryResult {
    Ready {
        snapshot: TokenHistorySnapshot,
        refreshing: bool,
    },
    Unavailable {
        reason: TokenHistoryUnavailableReason,
    },
}

pub(crate) trait HistoryScanner: Send + Sync {
    fn scan(
        &self,
        root: &TrustedSessionsRoot,
        cutoff: i64,
        limits: HistoryLimits,
    ) -> Result<HistoryLoad, HistorySourceError>;
}

struct LocalHistoryScanner;

impl HistoryScanner for LocalHistoryScanner {
    fn scan(
        &self,
        root: &TrustedSessionsRoot,
        cutoff: i64,
        limits: HistoryLimits,
    ) -> Result<HistoryLoad, HistorySourceError> {
        load_history(root, cutoff, limits)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RefreshKey {
    generation: u64,
    today_start_at: i64,
    tomorrow_start_at: i64,
    weekly_resets_at: i64,
}

struct CachedSnapshot {
    key: RefreshKey,
    snapshot: TokenHistorySnapshot,
}

struct RefreshFlight {
    key: RefreshKey,
    result: Mutex<Option<Result<TokenHistorySnapshot, String>>>,
    notify: Notify,
}

impl RefreshFlight {
    fn new(key: RefreshKey) -> Self {
        Self {
            key,
            result: Mutex::new(None),
            notify: Notify::new(),
        }
    }

    async fn wait(&self) -> Result<TokenHistorySnapshot, String> {
        loop {
            let notified = self.notify.notified();
            if let Some(result) = self.result.lock().await.clone() {
                return result;
            }
            notified.await;
        }
    }

    async fn complete(&self, result: Result<TokenHistorySnapshot, String>) {
        *self.result.lock().await = Some(result);
        self.notify.notify_waiters();
    }
}

#[derive(Default)]
struct HistoryInner {
    cached: Option<CachedSnapshot>,
    in_flight: Option<Arc<RefreshFlight>>,
}

#[derive(Clone)]
pub struct TokenHistoryState {
    generation: Arc<AtomicU64>,
    root: Arc<RwLock<Option<Arc<TrustedSessionsRoot>>>>,
    inner: Arc<Mutex<HistoryInner>>,
    limits: HistoryLimits,
    scanner: Arc<dyn HistoryScanner>,
}

impl Default for TokenHistoryState {
    fn default() -> Self {
        Self::new(
            None,
            HistoryLimits::default(),
            Arc::new(LocalHistoryScanner),
        )
    }
}

impl TokenHistoryState {
    pub(crate) fn new(
        root: Option<Arc<TrustedSessionsRoot>>,
        limits: HistoryLimits,
        scanner: Arc<dyn HistoryScanner>,
    ) -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            root: Arc::new(RwLock::new(root)),
            inner: Arc::new(Mutex::new(HistoryInner::default())),
            limits,
            scanner,
        }
    }

    pub(crate) fn install_root(&self, root: Arc<TrustedSessionsRoot>) {
        *self
            .root
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(root);
    }

    pub fn invalidate(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub async fn get(
        &self,
        today_start_at: i64,
        tomorrow_start_at: i64,
        weekly_resets_at: i64,
    ) -> Result<TokenHistoryResult, String> {
        if tomorrow_start_at <= today_start_at {
            return Err(INVALID_TIME_RANGE_ERROR.to_owned());
        }

        loop {
            let generation = self.generation.load(Ordering::Acquire);
            let key = RefreshKey {
                generation,
                today_start_at,
                tomorrow_start_at,
                weekly_resets_at,
            };
            let root = self
                .root
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();

            let Some(root) = root else {
                return Ok(TokenHistoryResult::Unavailable {
                    reason: TokenHistoryUnavailableReason::SessionsUnavailable,
                });
            };

            let mut inner = self.inner.lock().await;
            if let Some(cached) = inner.cached.as_ref().filter(|cached| cached.key == key) {
                return Ok(TokenHistoryResult::Ready {
                    snapshot: cached.snapshot.clone(),
                    refreshing: false,
                });
            }

            if let Some(previous) = inner.cached.as_ref().map(|cached| cached.snapshot.clone()) {
                if inner.in_flight.is_none() {
                    let flight = Arc::new(RefreshFlight::new(key));
                    inner.in_flight = Some(flight.clone());
                    drop(inner);
                    self.spawn_refresh(root, flight);
                }
                return Ok(TokenHistoryResult::Ready {
                    snapshot: previous,
                    refreshing: true,
                });
            }

            let (flight, should_spawn) = match inner.in_flight.as_ref() {
                Some(flight) => (flight.clone(), false),
                None => {
                    let flight = Arc::new(RefreshFlight::new(key));
                    inner.in_flight = Some(flight.clone());
                    (flight, true)
                }
            };
            drop(inner);
            if should_spawn {
                self.spawn_refresh(root, flight.clone());
            }

            let snapshot = flight.wait().await?;
            if self.generation.load(Ordering::Acquire) != flight.key.generation {
                continue;
            }
            if flight.key != key {
                continue;
            }
            return Ok(TokenHistoryResult::Ready {
                snapshot,
                refreshing: false,
            });
        }
    }

    fn spawn_refresh(&self, root: Arc<TrustedSessionsRoot>, flight: Arc<RefreshFlight>) {
        let state = self.clone();
        tokio::spawn(async move {
            let scanner = state.scanner.clone();
            let limits = state.limits;
            let key = flight.key;
            let result = tokio::task::spawn_blocking(move || {
                let cutoff = key
                    .weekly_resets_at
                    .checked_sub(HISTORY_DAYS * DAY_SECONDS)
                    .ok_or_else(|| "token history arithmetic overflow".to_owned())?;
                let load = scanner
                    .scan(&root, cutoff, limits)
                    .map_err(|_| LOAD_ERROR.to_owned())?;
                let mut snapshot = aggregate_token_history(
                    &load.sessions,
                    key.today_start_at,
                    key.tomorrow_start_at,
                    key.weekly_resets_at,
                )
                .map_err(|error| error.to_string())?;
                snapshot.partial = load.partial;
                Ok(snapshot)
            })
            .await
            .unwrap_or_else(|_| Err(LOAD_ERROR.to_owned()));

            let mut inner = state.inner.lock().await;
            if result.is_ok() && state.generation.load(Ordering::Acquire) == key.generation {
                inner.cached = result
                    .as_ref()
                    .ok()
                    .cloned()
                    .map(|snapshot| CachedSnapshot { key, snapshot });
            }
            if inner
                .in_flight
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &flight))
            {
                inner.in_flight = None;
            }
            drop(inner);
            flight.complete(result).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::VecDeque,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Mutex,
        },
        time::Duration,
    };

    use crate::{
        history::TokenObservation,
        history_source::{HistoryLimits, HistoryLoad, HistorySourceError},
        security::TrustedSessionsRoot,
    };

    use super::{HistoryScanner, TokenHistoryResult, TokenHistoryState};

    const DAY: i64 = 86_400;
    const TODAY: i64 = 100 * DAY;
    const TOMORROW: i64 = 101 * DAY;
    const RESET: i64 = 105 * DAY;

    struct ScriptedScanner {
        calls: AtomicUsize,
        delay: Duration,
        results: Mutex<VecDeque<Result<HistoryLoad, HistorySourceError>>>,
    }

    impl ScriptedScanner {
        fn new(
            delay: Duration,
            results: impl IntoIterator<Item = Result<HistoryLoad, HistorySourceError>>,
        ) -> Self {
            Self {
                calls: AtomicUsize::new(0),
                delay,
                results: Mutex::new(results.into_iter().collect()),
            }
        }
    }

    impl HistoryScanner for ScriptedScanner {
        fn scan(
            &self,
            _root: &TrustedSessionsRoot,
            _cutoff: i64,
            _limits: HistoryLimits,
        ) -> Result<HistoryLoad, HistorySourceError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(self.delay);
            self.results.lock().unwrap().pop_front().unwrap()
        }
    }

    fn load(total_tokens: u64) -> HistoryLoad {
        HistoryLoad {
            sessions: vec![vec![TokenObservation {
                observed_at: TODAY,
                total_tokens,
            }]],
            partial: false,
        }
    }

    fn state(scanner: Arc<ScriptedScanner>) -> TokenHistoryState {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let root = Arc::new(TrustedSessionsRoot::open(&sessions).unwrap().unwrap());
        TokenHistoryState::new(Some(root), HistoryLimits::default(), scanner)
    }

    fn ready(result: TokenHistoryResult) -> (u64, bool) {
        match result {
            TokenHistoryResult::Ready {
                snapshot,
                refreshing,
            } => (snapshot.today_tokens, refreshing),
            TokenHistoryResult::Unavailable { reason } => {
                panic!("history unexpectedly unavailable: {reason:?}")
            }
        }
    }

    #[tokio::test]
    async fn initial_request_waits_for_background_scan() {
        let scanner = Arc::new(ScriptedScanner::new(Duration::ZERO, [Ok(load(12))]));
        let state = state(scanner.clone());

        assert_eq!(
            ready(state.get(TODAY, TOMORROW, RESET).await.unwrap()),
            (12, false)
        );
        assert_eq!(scanner.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn unchanged_generation_reuses_cached_snapshot() {
        let scanner = Arc::new(ScriptedScanner::new(Duration::ZERO, [Ok(load(12))]));
        let state = state(scanner.clone());

        state.get(TODAY, TOMORROW, RESET).await.unwrap();
        assert_eq!(
            ready(state.get(TODAY, TOMORROW, RESET).await.unwrap()),
            (12, false)
        );
        assert_eq!(scanner.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn concurrent_initial_requests_share_one_scan() {
        let scanner = Arc::new(ScriptedScanner::new(
            Duration::from_millis(50),
            [Ok(load(12))],
        ));
        let state = state(scanner.clone());

        let (left, right) = tokio::join!(
            state.get(TODAY, TOMORROW, RESET),
            state.get(TODAY, TOMORROW, RESET)
        );

        assert_eq!(ready(left.unwrap()), (12, false));
        assert_eq!(ready(right.unwrap()), (12, false));
        assert_eq!(scanner.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn invalidation_keeps_previous_snapshot_visible_during_refresh() {
        let scanner = Arc::new(ScriptedScanner::new(
            Duration::from_millis(50),
            [Ok(load(12)), Ok(load(20))],
        ));
        let state = state(scanner.clone());
        state.get(TODAY, TOMORROW, RESET).await.unwrap();
        state.invalidate();

        assert_eq!(
            ready(state.get(TODAY, TOMORROW, RESET).await.unwrap()),
            (12, true)
        );
        tokio::time::sleep(Duration::from_millis(75)).await;
        assert_eq!(
            ready(state.get(TODAY, TOMORROW, RESET).await.unwrap()),
            (20, false)
        );
        assert_eq!(scanner.calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn failed_refresh_preserves_previous_snapshot() {
        let scanner = Arc::new(ScriptedScanner::new(
            Duration::from_millis(25),
            [
                Ok(load(12)),
                Err(HistorySourceError::Access),
                Err(HistorySourceError::Access),
            ],
        ));
        let state = state(scanner.clone());
        state.get(TODAY, TOMORROW, RESET).await.unwrap();
        state.invalidate();

        assert_eq!(
            ready(state.get(TODAY, TOMORROW, RESET).await.unwrap()),
            (12, true)
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            ready(state.get(TODAY, TOMORROW, RESET).await.unwrap()),
            (12, true)
        );
    }
}
