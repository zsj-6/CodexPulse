use std::io::{BufRead, BufReader, Read};

use serde::Deserialize;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

use crate::{history::TokenObservation, security::TrustedSessionsRoot};

pub const PARTIAL_HISTORY_DIAGNOSTIC: &str =
    "local token history is incomplete because a scan limit was reached";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryLimits {
    pub max_files: usize,
    pub max_bytes: u64,
}

impl Default for HistoryLimits {
    fn default() -> Self {
        Self {
            max_files: 2_048,
            max_bytes: 1_073_741_824,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryLoad {
    pub sessions: Vec<Vec<TokenObservation>>,
    pub partial: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HistorySourceError {
    #[error("failed to load local token history")]
    Access,
    #[error("local token history scan accounting overflow")]
    ArithmeticOverflow,
}

#[derive(Deserialize)]
struct RawEnvelope<'a> {
    #[serde(borrow)]
    timestamp: Option<&'a str>,
    #[serde(borrow)]
    payload: Option<RawPayload<'a>>,
}

#[derive(Deserialize)]
struct RawPayload<'a> {
    #[serde(rename = "type")]
    kind: Option<&'a str>,
    info: Option<RawInfo>,
}

#[derive(Deserialize)]
struct RawInfo {
    total_token_usage: Option<RawTokenUsage>,
}

#[derive(Deserialize)]
struct RawTokenUsage {
    total_tokens: Option<u64>,
}

struct SessionScan {
    observations: Vec<TokenObservation>,
    bytes_read: u64,
    limit_reached: bool,
}

fn scan_session<R: Read>(
    reader: R,
    cutoff: i64,
    max_bytes: u64,
) -> Result<SessionScan, HistorySourceError> {
    let mut reader = BufReader::new(reader.take(max_bytes));
    let mut bytes_read = 0_u64;
    let mut baseline: Option<TokenObservation> = None;
    let mut observations = Vec::new();
    let mut line = Vec::new();

    loop {
        line.clear();
        let line_bytes = reader
            .read_until(b'\n', &mut line)
            .map_err(|_| HistorySourceError::Access)?;
        if line_bytes == 0 {
            break;
        }
        bytes_read = bytes_read
            .checked_add(
                u64::try_from(line_bytes).map_err(|_| HistorySourceError::ArithmeticOverflow)?,
            )
            .ok_or(HistorySourceError::ArithmeticOverflow)?;

        if let Some(observation) = parse_observation(&line) {
            if observation.observed_at < cutoff {
                if baseline
                    .as_ref()
                    .is_none_or(|current| observation.observed_at >= current.observed_at)
                {
                    baseline = Some(observation);
                }
            } else {
                observations.push(observation);
            }
        }
        if bytes_read == max_bytes {
            break;
        }
    }
    if let Some(baseline) = baseline {
        observations.insert(0, baseline);
    }

    Ok(SessionScan {
        observations,
        bytes_read,
        limit_reached: bytes_read == max_bytes,
    })
}

pub fn load_history(
    root: &TrustedSessionsRoot,
    cutoff: i64,
    limits: HistoryLimits,
) -> Result<HistoryLoad, HistorySourceError> {
    let discovery = root
        .jsonl_descendants(limits.max_files)
        .map_err(|_| HistorySourceError::Access)?;
    let mut sessions = Vec::new();
    let mut bytes_read = 0_u64;
    let mut partial = discovery.limit_reached;

    for relative_path in discovery.relative_paths {
        let remaining = limits
            .max_bytes
            .checked_sub(bytes_read)
            .ok_or(HistorySourceError::ArithmeticOverflow)?;
        if remaining == 0 {
            partial = true;
            break;
        }
        let Some(file) = root.open_relative_jsonl(&relative_path) else {
            continue;
        };
        let scan = scan_session(file, cutoff, remaining)?;
        bytes_read = bytes_read
            .checked_add(scan.bytes_read)
            .ok_or(HistorySourceError::ArithmeticOverflow)?;
        if !scan.observations.is_empty() {
            sessions.push(scan.observations);
        }
        if scan.limit_reached {
            partial = true;
            break;
        }
    }

    Ok(HistoryLoad { sessions, partial })
}

fn parse_observation(line: &[u8]) -> Option<TokenObservation> {
    if !contains_marker(line, b"token_count") || !contains_marker(line, b"total_token_usage") {
        return None;
    }
    let raw: RawEnvelope<'_> = serde_json::from_slice(line).ok()?;
    let payload = raw.payload?;
    if payload.kind != Some("token_count") {
        return None;
    }
    let observed_at = OffsetDateTime::parse(raw.timestamp?, &Rfc3339)
        .ok()?
        .unix_timestamp();
    let total_tokens = payload.info?.total_token_usage?.total_tokens?;
    Some(TokenObservation {
        observed_at,
        total_tokens,
    })
}

fn contains_marker(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        error::Error,
        fs,
        io::{Cursor, Read},
        path::Path,
        rc::Rc,
    };

    use super::{
        load_history, scan_session, HistoryLimits, HistorySourceError, PARTIAL_HISTORY_DIAGNOSTIC,
    };
    use crate::security::TrustedSessionsRoot;

    fn write_fixture(path: impl AsRef<Path>, contents: &str) {
        let path = path.as_ref();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn token_record(timestamp: &str, total_tokens: u64) -> String {
        serde_json::json!({
            "timestamp": timestamp,
            "payload": {
                "type": "token_count",
                "info": { "total_token_usage": { "total_tokens": total_tokens } }
            }
        })
        .to_string()
    }

    fn records(rows: &[(&str, u64)]) -> String {
        rows.iter()
            .map(|(timestamp, total_tokens)| token_record(timestamp, *total_tokens))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn scans_only_jsonl_descendants_and_preserves_file_boundaries() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        write_fixture(
            sessions.join("first.jsonl"),
            &token_record("2026-07-19T00:00:00Z", 10),
        );
        write_fixture(
            sessions.join("nested/second.jsonl"),
            &token_record("2026-07-19T00:01:00Z", 20),
        );
        write_fixture(
            sessions.join("ignored.txt"),
            &token_record("2026-07-19T00:02:00Z", 30),
        );
        write_fixture(
            temp.path().join("outside.jsonl"),
            &token_record("2026-07-19T00:03:00Z", 40),
        );
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();

        let load = load_history(&trusted, 0, HistoryLimits::default()).unwrap();

        assert_eq!(load.sessions.len(), 2);
        let mut totals = load
            .sessions
            .iter()
            .map(|session| {
                assert_eq!(session.len(), 1);
                session[0].total_tokens
            })
            .collect::<Vec<_>>();
        totals.sort_unstable();
        assert_eq!(totals, vec![10, 20]);
        assert!(!load.partial);
    }

    #[test]
    fn skips_malformed_and_unrelated_lines_without_retaining_sensitive_fields() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let sentinel = "private-prompt-response-code-sentinel";
        let sensitive_valid = serde_json::json!({
            "timestamp": "2026-07-19T00:01:00Z",
            "prompt": sentinel,
            "response": sentinel,
            "code": sentinel,
            "payload": {
                "type": "token_count",
                "info": { "total_token_usage": { "total_tokens": 20 } }
            }
        });
        write_fixture(
            sessions.join("mixed.jsonl"),
            &format!(
                "{}\n{{not-json token_count total_token_usage}}\n{}\n{}",
                token_record("2026-07-19T00:00:00Z", 10),
                serde_json::json!({
                    "timestamp": "2026-07-19T00:00:30Z",
                    "payload": {
                        "type": "other",
                        "info": { "total_token_usage": { "total_tokens": 999 } }
                    }
                }),
                sensitive_valid
            ),
        );
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();

        let load = load_history(&trusted, 0, HistoryLimits::default()).unwrap();

        assert_eq!(load.sessions[0].len(), 2);
        assert_eq!(load.sessions[0][0].total_tokens, 10);
        assert_eq!(load.sessions[0][1].total_tokens, 20);
        assert!(!format!("{load:?}").contains(sentinel));
    }

    #[test]
    fn retains_only_the_latest_pre_cutoff_baseline_and_newer_observations() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        write_fixture(
            sessions.join("baseline.jsonl"),
            &records(&[
                ("2026-07-19T00:00:00Z", 100),
                ("2026-07-19T01:00:00Z", 150),
                ("2026-07-19T03:00:00Z", 180),
            ]),
        );
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();
        let cutoff = 1_784_426_400;

        let load = load_history(&trusted, cutoff, HistoryLimits::default()).unwrap();

        assert_eq!(load.sessions.len(), 1);
        assert_eq!(
            load.sessions[0]
                .iter()
                .map(|observation| (observation.observed_at, observation.total_tokens))
                .collect::<Vec<_>>(),
            vec![(1_784_422_800, 150), (1_784_430_000, 180)]
        );
    }

    #[test]
    fn file_limit_returns_bounded_sessions_and_a_fixed_partial_diagnostic() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        write_fixture(
            sessions.join("one.jsonl"),
            &token_record("2026-07-19T00:00:00Z", 10),
        );
        write_fixture(
            sessions.join("two.jsonl"),
            &token_record("2026-07-19T00:01:00Z", 20),
        );
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();

        let load = load_history(
            &trusted,
            0,
            HistoryLimits {
                max_files: 1,
                max_bytes: u64::MAX,
            },
        )
        .unwrap();

        assert!(load.partial);
        assert_eq!(load.sessions.len(), 1);
        assert_eq!(
            PARTIAL_HISTORY_DIAGNOSTIC,
            "local token history is incomplete because a scan limit was reached"
        );
    }

    #[test]
    fn byte_limit_stops_streaming_and_marks_the_result_partial() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let record = token_record("2026-07-19T00:00:00Z", 10);
        write_fixture(sessions.join("large.jsonl"), &record);
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();

        let load = load_history(
            &trusted,
            0,
            HistoryLimits {
                max_files: 2,
                max_bytes: u64::try_from(record.len() - 1).unwrap(),
            },
        )
        .unwrap();

        assert!(load.partial);
        assert!(load.sessions.is_empty());
    }

    #[test]
    fn errors_have_fixed_text_and_do_not_retain_paths_or_source_lines() {
        let temp = tempfile::tempdir().unwrap();
        let sentinel = "private-path-prompt-response-sentinel";
        let invalid_root = temp.path().join(format!("sessions-{sentinel}"));
        fs::write(
            &invalid_root,
            format!("prompt={sentinel}; response={sentinel}"),
        )
        .unwrap();

        let error = match TrustedSessionsRoot::open(&invalid_root) {
            Err(error) => error,
            Ok(_) => panic!("non-directory sessions root was trusted"),
        };
        let display = error.to_string();
        let debug = format!("{error:?}");

        assert_eq!(display, "failed to access Codex session data");
        assert!(!debug.contains(sentinel));
        assert!(error.source().is_none());

        for error in [
            HistorySourceError::Access,
            HistorySourceError::ArithmeticOverflow,
        ] {
            assert!(!error.to_string().contains(sentinel));
            assert!(!format!("{error:?}").contains(sentinel));
            assert!(error.source().is_none());
        }
    }

    #[test]
    fn conservative_default_limits_are_stable() {
        assert_eq!(
            HistoryLimits::default(),
            HistoryLimits {
                max_files: 2_048,
                max_bytes: 1_073_741_824,
            }
        );
    }

    struct CountingReader {
        inner: Cursor<Vec<u8>>,
        bytes_read: Rc<Cell<usize>>,
    }

    impl Read for CountingReader {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let read = self.inner.read(buffer)?;
            self.bytes_read.set(self.bytes_read.get() + read);
            Ok(read)
        }
    }

    #[test]
    fn byte_limit_caps_actual_underlying_reads_before_buffering() {
        let record = token_record("2026-07-19T00:00:00Z", 10);
        let bytes_read = Rc::new(Cell::new(0));
        let reader = CountingReader {
            inner: Cursor::new(record.repeat(100).into_bytes()),
            bytes_read: Rc::clone(&bytes_read),
        };
        let max_bytes = 17_u64;

        let scan = scan_session(reader, 0, max_bytes).unwrap();

        assert!(scan.limit_reached);
        assert_eq!(scan.bytes_read, max_bytes);
        assert!(bytes_read.get() <= usize::try_from(max_bytes).unwrap());
    }
}
