use serde::Deserialize;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

use super::model::{AllowanceWindow, TokenUsage, UsageSnapshot};

#[derive(Debug, thiserror::Error)]
pub enum ParseUsageError {
    #[error("invalid Codex JSONL record")]
    InvalidJson,
    #[error("invalid Codex JSONL record")]
    InvalidTimestamp,
}

#[derive(Deserialize)]
struct RawEnvelope {
    timestamp: Option<String>,
    #[serde(rename = "type")]
    _kind: Option<String>,
    payload: Option<RawPayload>,
}

#[derive(Deserialize)]
struct RawPayload {
    #[serde(rename = "type")]
    kind: Option<String>,
    info: Option<RawInfo>,
    rate_limits: Option<RawRateLimits>,
}

#[derive(Deserialize)]
struct RawInfo {
    total_token_usage: Option<RawTokenUsage>,
}

#[derive(Default, Deserialize)]
struct RawTokenUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    reasoning_output_tokens: u64,
    #[serde(default)]
    total_tokens: u64,
}

#[derive(Deserialize)]
struct RawRateLimits {
    primary: Option<RawWindow>,
    secondary: Option<RawWindow>,
}

#[derive(Deserialize)]
struct RawWindow {
    used_percent: Option<f64>,
    window_minutes: Option<u64>,
    resets_at: Option<i64>,
}

pub fn parse_usage_line(line: &str) -> Result<Option<UsageSnapshot>, ParseUsageError> {
    let raw: RawEnvelope = serde_json::from_str(line).map_err(|_| ParseUsageError::InvalidJson)?;
    if raw
        .payload
        .as_ref()
        .and_then(|payload| payload.kind.as_deref())
        != Some("token_count")
    {
        return Ok(None);
    }

    raw.try_into_snapshot().map(Some)
}

impl RawEnvelope {
    fn try_into_snapshot(self) -> Result<UsageSnapshot, ParseUsageError> {
        let observed_at = self
            .timestamp
            .as_deref()
            .ok_or(ParseUsageError::InvalidTimestamp)
            .and_then(parse_timestamp)?;
        let payload = self.payload.expect("token_count payload was checked");
        let tokens = payload
            .info
            .and_then(|info| info.total_token_usage)
            .unwrap_or_default();
        let mut windows = Vec::with_capacity(2);

        if let Some(rate_limits) = payload.rate_limits {
            push_complete_window(&mut windows, "primary", rate_limits.primary);
            push_complete_window(&mut windows, "secondary", rate_limits.secondary);
        }

        Ok(UsageSnapshot {
            windows,
            tokens: tokens.into(),
            observed_at,
            stale: false,
        })
    }
}

fn parse_timestamp(timestamp: &str) -> Result<i64, ParseUsageError> {
    OffsetDateTime::parse(timestamp, &Rfc3339)
        .map(OffsetDateTime::unix_timestamp)
        .map_err(|_| ParseUsageError::InvalidTimestamp)
}

fn push_complete_window(windows: &mut Vec<AllowanceWindow>, id: &str, raw: Option<RawWindow>) {
    let Some(RawWindow {
        used_percent: Some(used_percent),
        window_minutes: Some(window_minutes),
        resets_at: Some(resets_at),
    }) = raw
    else {
        return;
    };

    windows.push(AllowanceWindow {
        id: id.to_owned(),
        used_percent,
        remaining_percent: AllowanceWindow::remaining_from_used(used_percent),
        window_minutes,
        resets_at,
    });
}

impl From<RawTokenUsage> for TokenUsage {
    fn from(raw: RawTokenUsage) -> Self {
        Self {
            input_tokens: raw.input_tokens,
            cached_input_tokens: raw.cached_input_tokens,
            output_tokens: raw.output_tokens,
            reasoning_output_tokens: raw.reasoning_output_tokens,
            total_tokens: raw.total_tokens,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_usage_line;
    use std::error::Error;

    #[test]
    fn parses_primary_allowance_and_tokens() {
        let line = include_str!("fixtures/primary_only.jsonl").trim();
        let snapshot = parse_usage_line(line).unwrap().unwrap();

        assert_eq!(snapshot.windows.len(), 1);
        assert_eq!(snapshot.windows[0].id, "primary");
        assert_eq!(snapshot.windows[0].window_minutes, 10_080);
        assert_eq!(snapshot.windows[0].remaining_percent, 94.0);
        assert_eq!(snapshot.tokens.cached_input_tokens, 200);
        assert_eq!(snapshot.observed_at, 1_784_419_200);
    }

    #[test]
    fn parses_dual_windows_and_defaults_missing_token_fields() {
        let line = include_str!("fixtures/dual_window.jsonl").trim();
        let snapshot = parse_usage_line(line).unwrap().unwrap();

        assert_eq!(snapshot.windows.len(), 2);
        assert_eq!(snapshot.windows[1].id, "secondary");
        assert_eq!(snapshot.tokens.input_tokens, 42);
        assert_eq!(snapshot.tokens.cached_input_tokens, 0);
        assert_eq!(snapshot.tokens.output_tokens, 0);
    }

    #[test]
    fn omits_incomplete_windows() {
        let line = r#"{"timestamp":"2026-07-19T00:00:00Z","payload":{"type":"token_count","info":{},"rate_limits":{"primary":{"used_percent":6.0,"window_minutes":10080}}}}"#;
        let snapshot = parse_usage_line(line).unwrap().unwrap();

        assert!(snapshot.windows.is_empty());
    }

    #[test]
    fn ignores_unrelated_records_and_rejects_malformed_tail() {
        assert!(parse_usage_line(r#"{"type":"session_meta"}"#)
            .unwrap()
            .is_none());

        let malformed = include_str!("fixtures/malformed_tail.jsonl").trim();
        let error = parse_usage_line(malformed).unwrap_err();
        assert_eq!(error.to_string(), "invalid Codex JSONL record");
    }

    #[test]
    fn invalid_json_error_does_not_retain_sensitive_values() {
        let sensitive_value = "sk-private-regression-sentinel";
        let line = format!(
            r#"{{"payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":"{sensitive_value}"}}}}}}}}"#
        );

        let error = parse_usage_line(&line).unwrap_err();
        let debug = format!("{error:?}");
        let leaked_in_debug = debug.contains(sensitive_value);
        let retains_source = error.source().is_some();

        assert!(
            !leaked_in_debug && !retains_source,
            "parse error leaked sensitive data: leaked_in_debug={leaked_in_debug}, retains_source={retains_source}"
        );
    }
}
