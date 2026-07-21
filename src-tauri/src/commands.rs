use std::time::{Duration, SystemTime};

use crate::{
    history_state::{
        TokenHistoryResult, TokenHistoryState, TokenHistoryUnavailableReason,
        INVALID_TIME_RANGE_ERROR,
    },
    usage::{model::UsageSnapshot, watcher::UsageState},
};

#[tauri::command]
pub async fn get_usage_snapshot(
    state: tauri::State<'_, UsageState>,
) -> Result<Option<UsageSnapshot>, String> {
    get_usage_snapshot_from(&state).await
}

async fn get_usage_snapshot_from(state: &UsageState) -> Result<Option<UsageSnapshot>, String> {
    Ok(state.current().await)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_token_history(
    history_state: tauri::State<'_, TokenHistoryState>,
    usage_state: tauri::State<'_, UsageState>,
    today_start_at: i64,
    tomorrow_start_at: i64,
) -> Result<TokenHistoryResult, String> {
    get_token_history_from(
        &history_state,
        &usage_state,
        today_start_at,
        tomorrow_start_at,
        SystemTime::now(),
    )
    .await
}

async fn get_token_history_from(
    history_state: &TokenHistoryState,
    usage_state: &UsageState,
    today_start_at: i64,
    tomorrow_start_at: i64,
    now: SystemTime,
) -> Result<TokenHistoryResult, String> {
    if tomorrow_start_at <= today_start_at {
        return Err(INVALID_TIME_RANGE_ERROR.to_owned());
    }
    let now_at = unix_seconds(now)?;
    let Some(weekly_resets_at) = usage_state.current().await.and_then(|snapshot| {
        snapshot
            .windows
            .into_iter()
            .filter(|window| window.window_minutes == 10_080)
            .map(|window| window.resets_at)
            .max()
    }) else {
        return Ok(TokenHistoryResult::Unavailable {
            reason: TokenHistoryUnavailableReason::WeeklyAllowanceUnavailable,
        });
    };

    history_state
        .get(today_start_at, tomorrow_start_at, weekly_resets_at, now_at)
        .await
}

fn unix_seconds(now: SystemTime) -> Result<i64, String> {
    let duration = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| "invalid system time".to_owned())?;
    unix_duration_seconds(duration)
}

fn unix_duration_seconds(duration: Duration) -> Result<i64, String> {
    i64::try_from(duration.as_secs()).map_err(|_| "invalid system time".to_owned())
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            atomic::{AtomicI64, Ordering},
            Arc,
        },
        time::{Duration, SystemTime},
    };

    use crate::{
        history_source::{HistoryLimits, HistorySourceError},
        history_state::{
            HistoryScanner, TokenHistoryResult, TokenHistoryState, TokenHistoryUnavailableReason,
        },
        security::TrustedSessionsRoot,
        usage::{
            model::{AllowanceWindow, TokenUsage, UsageSnapshot},
            watcher::UsageState,
        },
    };

    use super::{get_token_history_from, get_usage_snapshot_from, unix_duration_seconds};

    #[tokio::test]
    async fn returns_the_managed_usage_snapshot() {
        let state = UsageState::default();
        state
            .replace(UsageSnapshot {
                windows: Vec::new(),
                tokens: TokenUsage::default(),
                observed_at: 42,
                stale: false,
            })
            .await;

        assert_eq!(
            get_usage_snapshot_from(&state)
                .await
                .unwrap()
                .unwrap()
                .observed_at,
            42
        );
    }

    fn weekly_window(resets_at: i64) -> AllowanceWindow {
        AllowanceWindow {
            id: "weekly".to_owned(),
            used_percent: 10.0,
            remaining_percent: 90.0,
            window_minutes: 10_080,
            resets_at,
        }
    }

    struct FailingScanner;

    impl HistoryScanner for FailingScanner {
        fn scan(
            &self,
            _root: &TrustedSessionsRoot,
            _cutoff: i64,
            _limits: HistoryLimits,
        ) -> Result<crate::history_source::HistoryLoad, HistorySourceError> {
            Err(HistorySourceError::Access)
        }
    }

    struct RecordingScanner(AtomicI64);

    impl HistoryScanner for RecordingScanner {
        fn scan(
            &self,
            _root: &TrustedSessionsRoot,
            cutoff: i64,
            _limits: HistoryLimits,
        ) -> Result<crate::history_source::HistoryLoad, HistorySourceError> {
            self.0.store(cutoff, Ordering::SeqCst);
            Ok(crate::history_source::HistoryLoad {
                sessions: Vec::new(),
                partial: false,
            })
        }
    }

    #[tokio::test]
    async fn missing_weekly_window_returns_unavailable_without_calendar_fallback() {
        let usage = UsageState::default();
        usage
            .replace(UsageSnapshot {
                windows: Vec::new(),
                tokens: TokenUsage::default(),
                observed_at: 42,
                stale: false,
            })
            .await;

        let result = get_token_history_from(
            &TokenHistoryState::default(),
            &usage,
            10,
            20,
            SystemTime::UNIX_EPOCH,
        )
        .await
        .unwrap();

        assert_eq!(
            result,
            TokenHistoryResult::Unavailable {
                reason: TokenHistoryUnavailableReason::WeeklyAllowanceUnavailable
            }
        );
    }

    #[tokio::test]
    async fn command_selects_latest_native_weekly_reset() {
        let usage = UsageState::default();
        usage
            .replace(UsageSnapshot {
                windows: vec![weekly_window(100), weekly_window(200)],
                tokens: TokenUsage::default(),
                observed_at: 42,
                stale: false,
            })
            .await;
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let root = Arc::new(TrustedSessionsRoot::open(&sessions).unwrap().unwrap());
        let scanner = Arc::new(RecordingScanner(AtomicI64::new(i64::MIN)));
        let history = TokenHistoryState::new(Some(root), HistoryLimits::default(), scanner.clone());

        let result = get_token_history_from(&history, &usage, 10, 20, SystemTime::UNIX_EPOCH)
            .await
            .unwrap();

        assert!(matches!(result, TokenHistoryResult::Ready { .. }));
        assert_eq!(scanner.0.load(Ordering::SeqCst), 200 - 12 * 7 * 86_400);
    }

    #[tokio::test]
    async fn command_uses_injected_native_now_for_the_allowance_day_mask() {
        const DAY: i64 = 86_400;
        let usage = UsageState::default();
        usage
            .replace(UsageSnapshot {
                windows: vec![weekly_window(14 * DAY + 18 * 60 * 60)],
                tokens: TokenUsage::default(),
                observed_at: 42,
                stale: false,
            })
            .await;
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let root = Arc::new(TrustedSessionsRoot::open(&sessions).unwrap().unwrap());
        let history = TokenHistoryState::new(
            Some(root),
            HistoryLimits::default(),
            Arc::new(RecordingScanner(AtomicI64::new(i64::MIN))),
        );
        let native_noon = SystemTime::UNIX_EPOCH
            .checked_add(Duration::from_secs((10 * DAY + 12 * 60 * 60) as u64))
            .unwrap();

        let result = get_token_history_from(&history, &usage, 10 * DAY, 11 * DAY, native_noon)
            .await
            .unwrap();

        let TokenHistoryResult::Ready { snapshot, .. } = result else {
            panic!("history unexpectedly unavailable")
        };
        assert_eq!(snapshot.cycles[0].days[3].tokens, None);
    }

    #[tokio::test]
    async fn command_rejects_system_time_before_the_unix_epoch_with_a_fixed_error() {
        let before_epoch = SystemTime::UNIX_EPOCH
            .checked_sub(Duration::from_secs(1))
            .unwrap();
        let error = get_token_history_from(
            &TokenHistoryState::default(),
            &UsageState::default(),
            10,
            20,
            before_epoch,
        )
        .await
        .unwrap_err();

        assert_eq!(error, "invalid system time");
    }

    #[test]
    fn native_seconds_overflow_uses_the_same_fixed_error() {
        let error = unix_duration_seconds(Duration::from_secs(i64::MAX as u64 + 1)).unwrap_err();

        assert_eq!(error, "invalid system time");
    }

    #[tokio::test]
    async fn command_rejects_non_increasing_local_boundaries_with_fixed_error() {
        let error = get_token_history_from(
            &TokenHistoryState::default(),
            &UsageState::default(),
            20,
            20,
            SystemTime::UNIX_EPOCH,
        )
        .await
        .unwrap_err();

        assert_eq!(error, "invalid token history time range");
    }

    #[tokio::test]
    async fn history_failure_never_changes_allowance_state() {
        let usage = UsageState::default();
        let original = UsageSnapshot {
            windows: vec![weekly_window(200)],
            tokens: TokenUsage::default(),
            observed_at: 42,
            stale: false,
        };
        usage.replace(original.clone()).await;
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let root = Arc::new(TrustedSessionsRoot::open(&sessions).unwrap().unwrap());
        let history = TokenHistoryState::new(
            Some(root),
            HistoryLimits::default(),
            Arc::new(FailingScanner),
        );

        assert_eq!(
            get_token_history_from(&history, &usage, 10, 20, SystemTime::UNIX_EPOCH,)
                .await
                .unwrap_err(),
            "failed to load local token history"
        );
        assert_eq!(usage.current().await, Some(original));
    }

    #[test]
    fn token_history_command_has_one_explicit_app_capability() {
        let capabilities: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let app_permissions = capabilities["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(serde_json::Value::as_str)
            .filter(|permission| permission.starts_with("allow-get-token-history"))
            .collect::<Vec<_>>();

        assert_eq!(app_permissions, vec!["allow-get-token-history"]);
    }
}
