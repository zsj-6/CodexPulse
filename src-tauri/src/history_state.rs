use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex, RwLock,
};

use serde::Serialize;
use tokio::sync::watch;

use crate::{
    history::{aggregate_token_history, TokenHistorySnapshot},
    history_source::{load_history, HistoryLimits, HistoryLoad, HistorySourceError},
    security::TrustedSessionsRoot,
};

const DAY_SECONDS: i64 = 24 * 60 * 60;
const CYCLE_SECONDS: i64 = 7 * DAY_SECONDS;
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
struct RequestKey {
    today_start_at: i64,
    tomorrow_start_at: i64,
    weekly_resets_at: i64,
    allowance_day_boundary_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RefreshKey {
    generation: u64,
    request: RequestKey,
}

struct CachedSnapshot {
    key: RefreshKey,
    snapshot: TokenHistorySnapshot,
}

struct RefreshFlight {
    key: RefreshKey,
    completion: watch::Sender<Option<Result<TokenHistorySnapshot, String>>>,
}

impl RefreshFlight {
    fn new(key: RefreshKey) -> Self {
        let (completion, _receiver) = watch::channel(None);
        Self { key, completion }
    }

    async fn wait(&self) -> Result<TokenHistorySnapshot, String> {
        self.wait_with_before_receive(|| {}).await
    }

    async fn wait_with_before_receive<F>(
        &self,
        before_receive: F,
    ) -> Result<TokenHistorySnapshot, String>
    where
        F: FnOnce(),
    {
        let mut receiver = self.completion.subscribe();
        before_receive();
        loop {
            if let Some(result) = receiver.borrow().clone() {
                return result;
            }
            receiver
                .changed()
                .await
                .map_err(|_| LOAD_ERROR.to_owned())?;
        }
    }

    fn complete(&self, result: Result<TokenHistorySnapshot, String>) {
        self.completion.send_replace(Some(result));
    }
}

#[derive(Default)]
struct HistoryInner {
    cached: Option<CachedSnapshot>,
    in_flight: Option<Arc<RefreshFlight>>,
    pending: Option<RefreshKey>,
    latest_request: Option<RequestKey>,
}

enum HistoryAction {
    Retry,
    Return(TokenHistoryResult),
    Wait(Arc<RefreshFlight>),
    LaunchAndWait {
        root: Arc<TrustedSessionsRoot>,
        flight: Arc<RefreshFlight>,
    },
    LaunchAndReturn {
        root: Arc<TrustedSessionsRoot>,
        flight: Arc<RefreshFlight>,
        previous: TokenHistorySnapshot,
    },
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
        let replaced = self
            .root
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .replace(root);
        if replaced.is_some() {
            self.invalidate();
        }
    }

    pub fn invalidate(&self) {
        let generation = self
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        let launch = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(request) = inner.latest_request else {
                return;
            };
            let key = RefreshKey {
                generation,
                request,
            };
            if inner.in_flight.is_some() {
                inner.pending = Some(key);
                None
            } else {
                let flight = Arc::new(RefreshFlight::new(key));
                inner.in_flight = Some(flight.clone());
                Some(flight)
            }
        };
        if let Some(flight) = launch {
            self.spawn_with_current_root(flight);
        }
    }

    pub async fn get(
        &self,
        today_start_at: i64,
        tomorrow_start_at: i64,
        weekly_resets_at: i64,
        now_at: i64,
    ) -> Result<TokenHistoryResult, String> {
        self.get_with_cache_hook(
            today_start_at,
            tomorrow_start_at,
            weekly_resets_at,
            now_at,
            || {},
        )
        .await
    }

    async fn get_with_cache_hook<F>(
        &self,
        today_start_at: i64,
        tomorrow_start_at: i64,
        weekly_resets_at: i64,
        now_at: i64,
        cache_hit_hook: F,
    ) -> Result<TokenHistoryResult, String>
    where
        F: Fn(),
    {
        if tomorrow_start_at <= today_start_at {
            return Err(INVALID_TIME_RANGE_ERROR.to_owned());
        }

        let allowance_day_boundary_at = allowance_day_boundary(weekly_resets_at, now_at)?;
        let request = RequestKey {
            today_start_at,
            tomorrow_start_at,
            weekly_resets_at,
            allowance_day_boundary_at,
        };
        let return_previous = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .cached
            .is_some();

        loop {
            let generation = self.generation.load(Ordering::Acquire);
            let key = RefreshKey {
                generation,
                request,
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

            let action = {
                let mut inner = self
                    .inner
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if self.generation.load(Ordering::Acquire) != generation {
                    HistoryAction::Retry
                } else {
                    inner.latest_request = Some(request);
                    if let Some(cached) = inner.cached.as_ref().filter(|cached| cached.key == key) {
                        let snapshot = cached.snapshot.clone();
                        let refreshing = inner.in_flight.is_some();
                        cache_hit_hook();
                        if self.generation.load(Ordering::Acquire) != generation {
                            HistoryAction::Retry
                        } else {
                            HistoryAction::Return(TokenHistoryResult::Ready {
                                snapshot,
                                refreshing,
                            })
                        }
                    } else if let Some(flight) = inner.in_flight.as_ref().cloned() {
                        if flight.key != key {
                            inner.pending = Some(key);
                        }
                        if return_previous {
                            if let Some(previous) =
                                inner.cached.as_ref().map(|cached| cached.snapshot.clone())
                            {
                                if snapshot_is_valid_at_boundary(
                                    &previous,
                                    request.allowance_day_boundary_at,
                                ) {
                                    HistoryAction::Return(TokenHistoryResult::Ready {
                                        snapshot: previous,
                                        refreshing: true,
                                    })
                                } else {
                                    HistoryAction::Wait(flight)
                                }
                            } else {
                                HistoryAction::Wait(flight)
                            }
                        } else {
                            HistoryAction::Wait(flight)
                        }
                    } else {
                        let flight = Arc::new(RefreshFlight::new(key));
                        inner.in_flight = Some(flight.clone());
                        if return_previous {
                            if let Some(previous) =
                                inner.cached.as_ref().map(|cached| cached.snapshot.clone())
                            {
                                if snapshot_is_valid_at_boundary(
                                    &previous,
                                    request.allowance_day_boundary_at,
                                ) {
                                    HistoryAction::LaunchAndReturn {
                                        root,
                                        flight,
                                        previous,
                                    }
                                } else {
                                    HistoryAction::LaunchAndWait { root, flight }
                                }
                            } else {
                                HistoryAction::LaunchAndWait { root, flight }
                            }
                        } else {
                            HistoryAction::LaunchAndWait { root, flight }
                        }
                    }
                }
            };

            let (flight, completion) = match action {
                HistoryAction::Retry => continue,
                HistoryAction::Return(result) => return Ok(result),
                HistoryAction::Wait(flight) => {
                    let completion = flight.wait().await;
                    (flight, completion)
                }
                HistoryAction::LaunchAndWait { root, flight } => {
                    self.spawn_refresh(root, flight.clone());
                    let completion = flight.wait().await;
                    (flight, completion)
                }
                HistoryAction::LaunchAndReturn {
                    root,
                    flight,
                    previous,
                } => {
                    self.spawn_refresh(root, flight);
                    return Ok(TokenHistoryResult::Ready {
                        snapshot: previous,
                        refreshing: true,
                    });
                }
            };

            if self.generation.load(Ordering::Acquire) != flight.key.generation {
                continue;
            }
            if flight.key != key {
                continue;
            }
            let snapshot = completion?;
            return Ok(TokenHistoryResult::Ready {
                snapshot,
                refreshing: false,
            });
        }
    }

    fn spawn_with_current_root(&self, flight: Arc<RefreshFlight>) {
        let root = self
            .root
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(root) = root {
            self.spawn_refresh(root, flight);
        } else {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if inner
                .in_flight
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &flight))
            {
                inner.in_flight = None;
                inner.pending = Some(flight.key);
            }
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
                    .request
                    .weekly_resets_at
                    .checked_sub(HISTORY_DAYS * DAY_SECONDS)
                    .ok_or_else(|| "token history arithmetic overflow".to_owned())?;
                let load = scanner
                    .scan(&root, cutoff, limits)
                    .map_err(|_| LOAD_ERROR.to_owned())?;
                let mut snapshot = aggregate_token_history(
                    &load.sessions,
                    key.request.today_start_at,
                    key.request.tomorrow_start_at,
                    key.request.weekly_resets_at,
                    key.request.allowance_day_boundary_at,
                )
                .map_err(|error| error.to_string())?;
                snapshot.partial = load.partial;
                Ok(snapshot)
            })
            .await
            .unwrap_or_else(|_| Err(LOAD_ERROR.to_owned()));

            let next = {
                let mut inner = state
                    .inner
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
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
                let current_generation = state.generation.load(Ordering::Acquire);
                let desired = inner.pending.take().or_else(|| {
                    if current_generation != key.generation {
                        inner.latest_request.map(|request| RefreshKey {
                            generation: current_generation,
                            request,
                        })
                    } else {
                        None
                    }
                });
                desired.and_then(|next_key| {
                    if inner
                        .cached
                        .as_ref()
                        .is_some_and(|cached| cached.key == next_key)
                    {
                        None
                    } else {
                        let next = Arc::new(RefreshFlight::new(next_key));
                        inner.in_flight = Some(next.clone());
                        Some(next)
                    }
                })
            };
            flight.complete(result);
            if let Some(next) = next {
                state.spawn_with_current_root(next);
            }
        });
    }
}

fn allowance_day_boundary(weekly_resets_at: i64, now_at: i64) -> Result<i64, String> {
    let cycle_start = weekly_resets_at
        .checked_sub(CYCLE_SECONDS)
        .ok_or_else(|| "token history arithmetic overflow".to_owned())?;
    let elapsed = now_at
        .checked_sub(cycle_start)
        .ok_or_else(|| "token history arithmetic overflow".to_owned())?;
    let day_offset = elapsed
        .div_euclid(DAY_SECONDS)
        .checked_mul(DAY_SECONDS)
        .ok_or_else(|| "token history arithmetic overflow".to_owned())?;
    cycle_start
        .checked_add(day_offset)
        .ok_or_else(|| "token history arithmetic overflow".to_owned())
}

fn snapshot_is_valid_at_boundary(
    snapshot: &TokenHistorySnapshot,
    allowance_day_boundary_at: i64,
) -> bool {
    snapshot.cycles.first().is_some_and(|cycle| {
        cycle
            .days
            .iter()
            .all(|day| day.start_at > allowance_day_boundary_at || day.tokens.is_some())
    })
}

#[cfg(test)]
mod tests {
    use std::{
        collections::VecDeque,
        sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            mpsc as std_mpsc, Arc, Mutex,
        },
        time::Duration,
    };

    use crate::{
        history::TokenObservation,
        history_source::{HistoryLimits, HistoryLoad, HistorySourceError},
        security::TrustedSessionsRoot,
    };

    use super::{
        HistoryScanner, RefreshFlight, RefreshKey, RequestKey, TokenHistoryResult,
        TokenHistoryState, LOAD_ERROR,
    };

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

    fn state(scanner: Arc<dyn HistoryScanner>) -> TokenHistoryState {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let root = Arc::new(TrustedSessionsRoot::open(&sessions).unwrap().unwrap());
        TokenHistoryState::new(Some(root), HistoryLimits::default(), scanner)
    }

    struct ControlledScanner {
        calls: AtomicUsize,
        entered: tokio::sync::mpsc::UnboundedSender<usize>,
        permits: Mutex<std_mpsc::Receiver<()>>,
        results: Mutex<VecDeque<Result<HistoryLoad, HistorySourceError>>>,
    }

    impl HistoryScanner for ControlledScanner {
        fn scan(
            &self,
            _root: &TrustedSessionsRoot,
            _cutoff: i64,
            _limits: HistoryLimits,
        ) -> Result<HistoryLoad, HistorySourceError> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            self.entered.send(call).unwrap();
            self.permits.lock().unwrap().recv().unwrap();
            self.results.lock().unwrap().pop_front().unwrap()
        }
    }

    fn controlled_state(
        results: impl IntoIterator<Item = Result<HistoryLoad, HistorySourceError>>,
    ) -> (
        TokenHistoryState,
        tokio::sync::mpsc::UnboundedReceiver<usize>,
        std_mpsc::Sender<()>,
    ) {
        let (entered, entered_rx) = tokio::sync::mpsc::unbounded_channel();
        let (permit_tx, permits) = std_mpsc::channel();
        let scanner = Arc::new(ControlledScanner {
            calls: AtomicUsize::new(0),
            entered,
            permits: Mutex::new(permits),
            results: Mutex::new(results.into_iter().collect()),
        });
        (state(scanner), entered_rx, permit_tx)
    }

    fn snapshot(total_tokens: u64) -> crate::history::TokenHistorySnapshot {
        crate::history::aggregate_token_history(
            &load(total_tokens).sessions,
            TODAY,
            TOMORROW,
            RESET,
            TOMORROW - 1,
        )
        .unwrap()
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
            ready(
                state
                    .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
                    .await
                    .unwrap()
            ),
            (12, false)
        );
        assert_eq!(scanner.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn unchanged_generation_reuses_cached_snapshot() {
        let scanner = Arc::new(ScriptedScanner::new(Duration::ZERO, [Ok(load(12))]));
        let state = state(scanner.clone());

        state
            .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
            .await
            .unwrap();
        assert_eq!(
            ready(
                state
                    .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
                    .await
                    .unwrap()
            ),
            (12, false)
        );
        assert_eq!(scanner.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn native_times_in_the_same_allowance_day_reuse_the_cached_scan() {
        let reset_at = RESET + 18 * 60 * 60;
        let scanner = Arc::new(ScriptedScanner::new(Duration::ZERO, [Ok(load(12))]));
        let state = state(scanner.clone());

        state
            .get(TODAY, TOMORROW, reset_at, TODAY + 12 * 60 * 60)
            .await
            .unwrap();
        state
            .get(TODAY, TOMORROW, reset_at, TODAY + 17 * 60 * 60 + 59 * 60)
            .await
            .unwrap();

        assert_eq!(scanner.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn crossing_an_allowance_day_boundary_rescans_and_updates_the_mask() {
        let reset_at = RESET + 18 * 60 * 60;
        let boundary = TODAY + 18 * 60 * 60;
        let scanner = Arc::new(ScriptedScanner::new(
            Duration::ZERO,
            [Ok(load(12)), Ok(load(20))],
        ));
        let state = state(scanner.clone());

        let before = state
            .get(TODAY, TOMORROW, reset_at, boundary - 1)
            .await
            .unwrap();
        let at_boundary = state
            .get(TODAY, TOMORROW, reset_at, boundary)
            .await
            .unwrap();

        let TokenHistoryResult::Ready {
            snapshot: before, ..
        } = before
        else {
            panic!("history unexpectedly unavailable before boundary")
        };
        let TokenHistoryResult::Ready {
            snapshot: at_boundary,
            refreshing,
        } = at_boundary
        else {
            panic!("history unexpectedly unavailable at boundary")
        };
        assert!(!refreshing);
        assert_eq!(before.cycles[0].days[2].start_at, boundary);
        assert_eq!(before.cycles[0].days[2].tokens, None);
        assert_eq!(at_boundary.cycles[0].days[2].tokens, Some(0));
        assert_eq!(scanner.calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn allowance_boundary_waits_instead_of_returning_an_invalid_stale_mask() {
        let reset_at = RESET + 18 * 60 * 60;
        let boundary = TODAY + 18 * 60 * 60;
        let (state, mut entered, permits) = controlled_state([Ok(load(12)), Ok(load(20))]);

        let before_state = state.clone();
        let before = tokio::spawn(async move {
            before_state
                .get(TODAY, TOMORROW, reset_at, boundary - 1)
                .await
        });
        assert_eq!(entered.recv().await, Some(1));
        permits.send(()).unwrap();
        assert_eq!(ready(before.await.unwrap().unwrap()), (12, false));

        let boundary_state = state.clone();
        let mut boundary_request = tokio::spawn(async move {
            boundary_state
                .get(TODAY, TOMORROW, reset_at, boundary)
                .await
        });
        assert_eq!(entered.recv().await, Some(2));
        assert!(
            tokio::time::timeout(Duration::from_millis(10), &mut boundary_request)
                .await
                .is_err()
        );

        permits.send(()).unwrap();
        let TokenHistoryResult::Ready {
            snapshot,
            refreshing,
        } = boundary_request.await.unwrap().unwrap()
        else {
            panic!("history unexpectedly unavailable at boundary")
        };
        assert!(!refreshing);
        assert_eq!(snapshot.cycles[0].days[2].start_at, boundary);
        assert_eq!(snapshot.cycles[0].days[2].tokens, Some(0));
    }

    #[tokio::test]
    async fn concurrent_initial_requests_share_one_scan() {
        let scanner = Arc::new(ScriptedScanner::new(
            Duration::from_millis(50),
            [Ok(load(12))],
        ));
        let state = state(scanner.clone());

        let (left, right) = tokio::join!(
            state.get(TODAY, TOMORROW, RESET, TOMORROW - 1),
            state.get(TODAY, TOMORROW, RESET, TOMORROW - 1)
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
        state
            .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
            .await
            .unwrap();
        state.invalidate();

        assert_eq!(
            ready(
                state
                    .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
                    .await
                    .unwrap()
            ),
            (12, true)
        );
        tokio::time::sleep(Duration::from_millis(75)).await;
        assert_eq!(
            ready(
                state
                    .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
                    .await
                    .unwrap()
            ),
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
        state
            .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
            .await
            .unwrap();
        state.invalidate();

        assert_eq!(
            ready(
                state
                    .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
                    .await
                    .unwrap()
            ),
            (12, true)
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            ready(
                state
                    .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
                    .await
                    .unwrap()
            ),
            (12, true)
        );
    }

    #[tokio::test]
    async fn completion_before_the_first_receive_poll_is_retained() {
        let key = RefreshKey {
            generation: 0,
            request: RequestKey {
                today_start_at: TODAY,
                tomorrow_start_at: TOMORROW,
                weekly_resets_at: RESET,
                allowance_day_boundary_at: TODAY,
            },
        };
        let flight = Arc::new(RefreshFlight::new(key));
        let completion = flight.clone();

        let result = tokio::time::timeout(
            Duration::from_millis(100),
            flight.wait_with_before_receive(move || {
                completion.complete(Ok(snapshot(12)));
            }),
        )
        .await
        .expect("completion sent before receive polling was lost")
        .unwrap();

        assert_eq!(result.today_tokens, 12);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn invalidation_between_cache_check_and_return_never_reports_fresh() {
        let (state, mut entered, permits) = controlled_state([Ok(load(12)), Ok(load(20))]);
        let first_state = state.clone();
        let first =
            tokio::spawn(
                async move { first_state.get(TODAY, TOMORROW, RESET, TOMORROW - 1).await },
            );
        assert_eq!(entered.recv().await, Some(1));
        permits.send(()).unwrap();
        assert_eq!(ready(first.await.unwrap().unwrap()), (12, false));

        let hook_ran = Arc::new(AtomicBool::new(false));
        let hook_state = state.clone();
        let hook_flag = hook_ran.clone();
        let runtime = tokio::runtime::Handle::current();
        let result = state
            .get_with_cache_hook(TODAY, TOMORROW, RESET, TOMORROW - 1, move || {
                if hook_flag.swap(true, Ordering::SeqCst) {
                    return;
                }
                let before = hook_state.generation.load(Ordering::Acquire);
                let invalidating = hook_state.clone();
                runtime.spawn(async move { invalidating.invalidate() });
                while hook_state.generation.load(Ordering::Acquire) == before {
                    std::thread::yield_now();
                }
            })
            .await
            .unwrap();

        assert_eq!(ready(result), (12, true));
        assert_eq!(entered.recv().await, Some(2));
        permits.send(()).unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn invalidation_during_a_flight_automatically_runs_the_latest_generation() {
        let (state, mut entered, permits) = controlled_state([Ok(load(12)), Ok(load(20))]);
        let request_state = state.clone();
        let request = tokio::spawn(async move {
            request_state
                .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
                .await
        });
        assert_eq!(entered.recv().await, Some(1));

        state.invalidate();
        state.invalidate();
        permits.send(()).unwrap();
        assert_eq!(entered.recv().await, Some(2));
        permits.send(()).unwrap();

        assert_eq!(ready(request.await.unwrap().unwrap()), (20, false));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_different_keys_compute_and_cache_the_latest_key() {
        let (state, mut entered, permits) = controlled_state([Ok(load(12)), Ok(load(20))]);
        let first_state = state.clone();
        let first =
            tokio::spawn(
                async move { first_state.get(TODAY, TOMORROW, RESET, TOMORROW - 1).await },
            );
        assert_eq!(entered.recv().await, Some(1));

        let second_state = state.clone();
        let second = tokio::spawn(async move {
            second_state
                .get(TOMORROW, TOMORROW + DAY, RESET + DAY, TOMORROW + DAY - 1)
                .await
        });
        tokio::task::yield_now().await;
        permits.send(()).unwrap();
        assert_eq!(entered.recv().await, Some(2));
        permits.send(()).unwrap();

        assert_eq!(ready(first.await.unwrap().unwrap()), (12, false));
        let second_result = second.await.unwrap().unwrap();
        let TokenHistoryResult::Ready {
            snapshot,
            refreshing,
        } = second_result
        else {
            panic!("latest key was unavailable")
        };
        assert_eq!(snapshot.today_tokens, 0);
        assert_eq!(snapshot.cycles[0].end_at, RESET + DAY);
        assert!(!refreshing);
        assert_eq!(
            ready(
                state
                    .get(TOMORROW, TOMORROW + DAY, RESET + DAY, TOMORROW + DAY - 1)
                    .await
                    .unwrap()
            ),
            (0, false)
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn replacing_the_trusted_root_invalidates_and_refreshes_cached_history() {
        let (state, mut entered, permits) = controlled_state([Ok(load(12)), Ok(load(20))]);
        let first_state = state.clone();
        let first =
            tokio::spawn(
                async move { first_state.get(TODAY, TOMORROW, RESET, TOMORROW - 1).await },
            );
        assert_eq!(entered.recv().await, Some(1));
        permits.send(()).unwrap();
        assert_eq!(ready(first.await.unwrap().unwrap()), (12, false));

        let temp = tempfile::tempdir().unwrap();
        let replacement = temp.path().join("replacement-sessions");
        std::fs::create_dir_all(&replacement).unwrap();
        state.install_root(Arc::new(
            TrustedSessionsRoot::open(&replacement).unwrap().unwrap(),
        ));

        assert_eq!(
            tokio::time::timeout(Duration::from_millis(100), entered.recv())
                .await
                .expect("root replacement did not start a refresh"),
            Some(2)
        );
        assert_eq!(
            ready(
                state
                    .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
                    .await
                    .unwrap()
            ),
            (12, true)
        );
        permits.send(()).unwrap();
        let refreshed = tokio::time::timeout(Duration::from_millis(100), async {
            loop {
                let result = state
                    .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
                    .await
                    .unwrap();
                if ready(result) == (20, false) {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(refreshed.is_ok(), "replacement cache never became current");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn different_key_waiter_ignores_stale_flight_error_and_gets_successor() {
        let (state, mut entered, permits) =
            controlled_state([Err(HistorySourceError::Access), Ok(load(20))]);
        let first_state = state.clone();
        let first =
            tokio::spawn(
                async move { first_state.get(TODAY, TOMORROW, RESET, TOMORROW - 1).await },
            );
        assert_eq!(entered.recv().await, Some(1));

        let second_request = RequestKey {
            today_start_at: TOMORROW,
            tomorrow_start_at: TOMORROW + DAY,
            weekly_resets_at: RESET + DAY,
            allowance_day_boundary_at: TOMORROW,
        };
        let second_state = state.clone();
        let second = tokio::spawn(async move {
            second_state
                .get(
                    second_request.today_start_at,
                    second_request.tomorrow_start_at,
                    second_request.weekly_resets_at,
                    TOMORROW + DAY - 1,
                )
                .await
        });
        loop {
            let pending = state
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .pending;
            if pending.is_some_and(|key| key.request == second_request) {
                break;
            }
            tokio::task::yield_now().await;
        }

        permits.send(()).unwrap();
        assert_eq!(entered.recv().await, Some(2));
        permits.send(()).unwrap();

        assert_eq!(first.await.unwrap().unwrap_err(), LOAD_ERROR);
        let TokenHistoryResult::Ready {
            snapshot,
            refreshing,
        } = second.await.unwrap().unwrap()
        else {
            panic!("successor key was unavailable")
        };
        assert_eq!(snapshot.cycles[0].end_at, RESET + DAY);
        assert!(!refreshing);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn allowance_boundary_waiter_gets_the_latest_successor_flight() {
        let reset_at = RESET + 18 * 60 * 60;
        let boundary = TODAY + 18 * 60 * 60;
        let (state, mut entered, permits) = controlled_state([Ok(load(12)), Ok(load(20))]);
        let first_state = state.clone();
        let first = tokio::spawn(async move {
            first_state
                .get(TODAY, TOMORROW, reset_at, boundary - 1)
                .await
        });
        assert_eq!(entered.recv().await, Some(1));

        let second_state = state.clone();
        let second =
            tokio::spawn(
                async move { second_state.get(TODAY, TOMORROW, reset_at, boundary).await },
            );
        tokio::task::yield_now().await;
        permits.send(()).unwrap();
        assert_eq!(entered.recv().await, Some(2));
        permits.send(()).unwrap();

        let TokenHistoryResult::Ready {
            snapshot: before, ..
        } = first.await.unwrap().unwrap()
        else {
            panic!("history unexpectedly unavailable before boundary")
        };
        let TokenHistoryResult::Ready {
            snapshot: after, ..
        } = second.await.unwrap().unwrap()
        else {
            panic!("history unexpectedly unavailable after boundary")
        };
        assert_eq!(before.cycles[0].days[2].tokens, None);
        assert_eq!(after.cycles[0].days[2].tokens, Some(0));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn latest_generation_waiter_ignores_stale_flight_error_and_gets_successor() {
        let (state, mut entered, permits) =
            controlled_state([Err(HistorySourceError::Access), Ok(load(20))]);
        let request_state = state.clone();
        let request = tokio::spawn(async move {
            request_state
                .get(TODAY, TOMORROW, RESET, TOMORROW - 1)
                .await
        });
        assert_eq!(entered.recv().await, Some(1));

        state.invalidate();
        permits.send(()).unwrap();
        assert_eq!(entered.recv().await, Some(2));
        permits.send(()).unwrap();

        assert_eq!(ready(request.await.unwrap().unwrap()), (20, false));
    }
}
