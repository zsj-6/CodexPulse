use serde::Serialize;

const DAY_SECONDS: i64 = 24 * 60 * 60;
const CYCLE_SECONDS: i64 = 7 * DAY_SECONDS;
const HISTORY_CYCLE_COUNT: usize = 12;
const DAYS_PER_CYCLE: usize = 7;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
/// Token usage attributed to a calendar day or an unknown future day.
pub struct DailyTokenTotal {
    pub start_at: i64,
    pub tokens: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
/// A seven-day allowance window with daily token totals.
pub struct TokenCycle {
    pub start_at: i64,
    pub end_at: i64,
    pub days: Vec<DailyTokenTotal>,
    pub total_tokens: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
/// Aggregated local token history.
///
/// `cycles` is newest-first: index `0` is the active allowance cycle.
pub struct TokenHistorySnapshot {
    pub today_tokens: u64,
    pub cycles: Vec<TokenCycle>,
    pub observed_at: i64,
    pub partial: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
/// A cumulative token counter observed in one session stream.
pub struct TokenObservation {
    pub observed_at: i64,
    pub total_tokens: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TokenHistoryError {
    #[error("token history arithmetic overflow")]
    ArithmeticOverflow,
    #[error("invalid token history time range")]
    InvalidTimeRange,
}

/// Aggregates cumulative token counters without crossing session stream boundaries.
///
/// `today_start_at` and `tomorrow_start_at` are frontend-computed local calendar
/// midnights. `now_at` is the trusted native wall-clock time used only to mask
/// future allowance days. Cycles are returned newest-first, with index `0` as
/// the active cycle.
pub fn aggregate_token_history(
    sessions: &[Vec<TokenObservation>],
    today_start_at: i64,
    tomorrow_start_at: i64,
    weekly_resets_at: i64,
    now_at: i64,
) -> Result<TokenHistorySnapshot, TokenHistoryError> {
    if tomorrow_start_at <= today_start_at {
        return Err(TokenHistoryError::InvalidTimeRange);
    }

    let mut cycles = build_cycles(weekly_resets_at, now_at)?;
    let mut today_tokens = 0;
    let mut observed_at: Option<i64> = None;

    for session in sessions {
        let mut observations = session.clone();
        observations.sort_by_key(|observation| observation.observed_at);
        let mut previous_total = None;

        for observation in observations {
            observed_at = Some(observed_at.map_or(observation.observed_at, |latest| {
                latest.max(observation.observed_at)
            }));
            let delta = observation_delta(previous_total, observation.total_tokens)?;
            previous_total = Some(observation.total_tokens);

            if delta == 0 {
                continue;
            }

            if observation.observed_at >= today_start_at
                && observation.observed_at < tomorrow_start_at
            {
                today_tokens = checked_token_add(today_tokens, delta)?;
            }

            add_to_cycle(&mut cycles, observation.observed_at, delta)?;
        }
    }

    Ok(TokenHistorySnapshot {
        today_tokens,
        cycles,
        observed_at: observed_at.unwrap_or(0),
        partial: false,
    })
}

fn build_cycles(weekly_resets_at: i64, now_at: i64) -> Result<Vec<TokenCycle>, TokenHistoryError> {
    let mut cycles = Vec::with_capacity(HISTORY_CYCLE_COUNT);

    for cycle_index in 0..HISTORY_CYCLE_COUNT {
        let cycle_offset = checked_time_mul(cycle_index as i64, CYCLE_SECONDS)?;
        let end_at = checked_time_sub(weekly_resets_at, cycle_offset)?;
        let start_at = checked_time_sub(end_at, CYCLE_SECONDS)?;
        let mut days = Vec::with_capacity(DAYS_PER_CYCLE);

        for day_index in 0..DAYS_PER_CYCLE {
            let day_offset = checked_time_mul(day_index as i64, DAY_SECONDS)?;
            let day_start_at = checked_time_add(start_at, day_offset)?;
            let is_future_active_day = cycle_index == 0 && day_start_at > now_at;

            days.push(DailyTokenTotal {
                start_at: day_start_at,
                tokens: (!is_future_active_day).then_some(0),
            });
        }

        cycles.push(TokenCycle {
            start_at,
            end_at,
            days,
            total_tokens: 0,
        });
    }

    Ok(cycles)
}

fn add_to_cycle(
    cycles: &mut [TokenCycle],
    observed_at: i64,
    delta: u64,
) -> Result<(), TokenHistoryError> {
    let Some(cycle) = cycles
        .iter_mut()
        .find(|cycle| observed_at >= cycle.start_at && observed_at < cycle.end_at)
    else {
        return Ok(());
    };

    for day in &mut cycle.days {
        let day_end_at = checked_time_add(day.start_at, DAY_SECONDS)?;
        if observed_at < day.start_at || observed_at >= day_end_at {
            continue;
        }

        let Some(day_tokens) = day.tokens else {
            return Ok(());
        };

        day.tokens = Some(checked_token_add(day_tokens, delta)?);
        cycle.total_tokens = checked_token_add(cycle.total_tokens, delta)?;
        return Ok(());
    }

    Ok(())
}

fn observation_delta(
    previous_total: Option<u64>,
    total_tokens: u64,
) -> Result<u64, TokenHistoryError> {
    match previous_total {
        Some(previous_total) if total_tokens >= previous_total => total_tokens
            .checked_sub(previous_total)
            .ok_or(TokenHistoryError::ArithmeticOverflow),
        _ => Ok(total_tokens),
    }
}

fn checked_token_add(left: u64, right: u64) -> Result<u64, TokenHistoryError> {
    left.checked_add(right)
        .ok_or(TokenHistoryError::ArithmeticOverflow)
}

fn checked_time_add(left: i64, right: i64) -> Result<i64, TokenHistoryError> {
    left.checked_add(right)
        .ok_or(TokenHistoryError::ArithmeticOverflow)
}

fn checked_time_sub(left: i64, right: i64) -> Result<i64, TokenHistoryError> {
    left.checked_sub(right)
        .ok_or(TokenHistoryError::ArithmeticOverflow)
}

fn checked_time_mul(left: i64, right: i64) -> Result<i64, TokenHistoryError> {
    left.checked_mul(right)
        .ok_or(TokenHistoryError::ArithmeticOverflow)
}

#[cfg(test)]
mod tests {
    use super::{aggregate_token_history, TokenObservation};

    const DAY: i64 = 86_400;
    const WEEK: i64 = 7 * DAY;

    fn sessions(rows: &[&[(i64, u64)]]) -> Vec<Vec<TokenObservation>> {
        rows.iter()
            .map(|session| {
                session
                    .iter()
                    .map(|&(observed_at, total_tokens)| TokenObservation {
                        observed_at,
                        total_tokens,
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn differences_cumulative_observations_without_double_counting() {
        let history = aggregate_token_history(
            &sessions(&[&[(10 * DAY, 10), (10 * DAY + 1, 25), (10 * DAY + 2, 40)]]),
            10 * DAY,
            11 * DAY,
            14 * DAY,
            11 * DAY - 1,
        )
        .unwrap();

        assert_eq!(history.today_tokens, 40);
        assert_eq!(history.cycles[0].total_tokens, 40);
    }

    #[test]
    fn decrease_starts_a_new_cumulative_counter_segment() {
        let history = aggregate_token_history(
            &sessions(&[&[(10 * DAY, 100), (10 * DAY + 1, 30), (10 * DAY + 2, 50)]]),
            10 * DAY,
            11 * DAY,
            14 * DAY,
            11 * DAY - 1,
        )
        .unwrap();

        assert_eq!(history.today_tokens, 150);
        assert_eq!(history.cycles[0].total_tokens, 150);
    }

    #[test]
    fn session_streams_keep_independent_counter_baselines() {
        let history = aggregate_token_history(
            &sessions(&[&[(10 * DAY, 30)], &[(10 * DAY + 1, 20)]]),
            10 * DAY,
            11 * DAY,
            14 * DAY,
            11 * DAY - 1,
        )
        .unwrap();

        assert_eq!(history.today_tokens, 50);
        assert_eq!(history.cycles[0].total_tokens, 50);
    }

    #[test]
    fn buckets_today_at_the_supplied_local_midnight() {
        let history = aggregate_token_history(
            &sessions(&[&[(10 * DAY - 1, 5), (10 * DAY, 12)]]),
            10 * DAY,
            11 * DAY,
            14 * DAY,
            11 * DAY - 1,
        )
        .unwrap();

        assert_eq!(history.today_tokens, 7);
        assert_eq!(history.cycles[0].days[2].tokens, Some(5));
        assert_eq!(history.cycles[0].days[3].tokens, Some(7));
    }

    #[test]
    fn returns_current_cycle_and_eleven_preceding_exact_weekly_cycles() {
        let history =
            aggregate_token_history(&[], 10 * DAY, 11 * DAY, 14 * DAY, 11 * DAY - 1).unwrap();

        assert_eq!(history.cycles.len(), 12);
        assert_eq!(history.cycles[0].start_at, 7 * DAY);
        assert_eq!(history.cycles[0].end_at, 14 * DAY);
        assert!(history.cycles.windows(2).all(|cycles| {
            cycles[0].start_at - cycles[1].start_at == WEEK
                && cycles[0].end_at - cycles[1].end_at == WEEK
        }));
        assert!(history.cycles.iter().all(|cycle| cycle.days.len() == 7));
    }

    #[test]
    fn represents_future_days_in_the_active_cycle_as_unknown() {
        let history =
            aggregate_token_history(&[], 10 * DAY, 11 * DAY, 14 * DAY, 11 * DAY - 1).unwrap();

        assert_eq!(history.cycles[0].days[3].tokens, Some(0));
        assert_eq!(history.cycles[0].days[4].tokens, None);
        assert_eq!(history.cycles[0].days[6].tokens, None);
    }

    #[test]
    fn masks_allowance_days_after_native_now_at_instead_of_local_midnight() {
        let reset_at = 14 * DAY + 18 * 60 * 60;
        let noon = 10 * DAY + 12 * 60 * 60;
        let boundary = 10 * DAY + 18 * 60 * 60;

        let before = aggregate_token_history(&[], 10 * DAY, 11 * DAY, reset_at, noon).unwrap();
        let at_boundary =
            aggregate_token_history(&[], 10 * DAY, 11 * DAY, reset_at, boundary).unwrap();

        assert_eq!(before.cycles[0].days[3].start_at, boundary);
        assert_eq!(before.cycles[0].days[3].tokens, None);
        assert_eq!(at_boundary.cycles[0].days[3].tokens, Some(0));
    }

    #[test]
    fn reports_a_fixed_error_for_checked_arithmetic_failures() {
        for (today_start_at, tomorrow_start_at, weekly_resets_at, rows) in [
            (10 * DAY, 11 * DAY, i64::MIN, sessions(&[])),
            (
                10 * DAY,
                11 * DAY,
                14 * DAY,
                sessions(&[&[(10 * DAY, u64::MAX)], &[(10 * DAY + 1, u64::MAX)]]),
            ),
        ] {
            let error = aggregate_token_history(
                &rows,
                today_start_at,
                tomorrow_start_at,
                weekly_resets_at,
                tomorrow_start_at - 1,
            )
            .unwrap_err()
            .to_string();
            assert_eq!(error, "token history arithmetic overflow");
        }
    }

    #[test]
    fn uses_frontend_supplied_23_hour_local_day_boundary() {
        let today_start_at = 100 * DAY;
        let history = aggregate_token_history(
            &sessions(&[&[(today_start_at, 5), (today_start_at + 23 * 60 * 60, 12)]]),
            today_start_at,
            today_start_at + 23 * 60 * 60,
            104 * DAY,
            today_start_at + 23 * 60 * 60 - 1,
        )
        .unwrap();

        assert_eq!(history.today_tokens, 5);
    }

    #[test]
    fn uses_frontend_supplied_25_hour_local_day_boundary() {
        let today_start_at = 100 * DAY;
        let history = aggregate_token_history(
            &sessions(&[&[
                (today_start_at, 5),
                (today_start_at + 24 * 60 * 60, 12),
                (today_start_at + 25 * 60 * 60, 20),
            ]]),
            today_start_at,
            today_start_at + 25 * 60 * 60,
            104 * DAY,
            today_start_at + 25 * 60 * 60 - 1,
        )
        .unwrap();

        assert_eq!(history.today_tokens, 12);
    }

    #[test]
    fn rejects_non_increasing_local_day_boundaries() {
        let error = aggregate_token_history(&[], 10 * DAY, 10 * DAY, 14 * DAY, 10 * DAY)
            .unwrap_err()
            .to_string();

        assert_eq!(error, "invalid token history time range");
    }

    #[test]
    fn reports_the_latest_observation_even_when_all_timestamps_are_negative() {
        let history =
            aggregate_token_history(&sessions(&[&[(-100, 10), (-50, 20)]]), -DAY, 0, 0, -1)
                .unwrap();

        assert_eq!(history.observed_at, -50);
    }

    #[test]
    fn keeps_cycle_start_and_end_boundaries_half_open() {
        let history = aggregate_token_history(
            &sessions(&[&[(7 * DAY, 10), (14 * DAY, 20)]]),
            15 * DAY,
            16 * DAY,
            14 * DAY,
            16 * DAY - 1,
        )
        .unwrap();

        assert_eq!(history.cycles[0].total_tokens, 10);
    }

    #[test]
    fn discards_zero_counter_deltas() {
        let history = aggregate_token_history(
            &sessions(&[&[(10 * DAY, 10), (10 * DAY + 1, 10)]]),
            10 * DAY,
            11 * DAY,
            14 * DAY,
            11 * DAY - 1,
        )
        .unwrap();

        assert_eq!(history.today_tokens, 10);
        assert_eq!(history.cycles[0].total_tokens, 10);
    }

    #[test]
    fn serializes_history_payload_fields_in_camel_case() {
        let history = aggregate_token_history(
            &sessions(&[&[(10 * DAY, 10)]]),
            10 * DAY,
            11 * DAY,
            14 * DAY,
            11 * DAY - 1,
        )
        .unwrap();
        let json = serde_json::to_value(history).unwrap();

        assert_eq!(json["todayTokens"], 10);
        assert!(json.get("today_tokens").is_none());
        assert_eq!(json["cycles"][0]["totalTokens"], 10);
        assert_eq!(json["observedAt"], 10 * DAY);
    }
}
