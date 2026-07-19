use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

use super::{model::UsageSnapshot, parser::parse_usage_line};

pub const DEFAULT_DISCOVERY_LIMIT: usize = 40;

#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    #[error("failed to access Codex session data")]
    Io(#[from] std::io::Error),
}

pub fn session_root(home: &Path) -> PathBuf {
    home.join(".codex").join("sessions")
}

pub fn recent_jsonl_files(root: &Path, limit: usize) -> Result<Vec<PathBuf>, DiscoveryError> {
    if limit == 0 {
        return Ok(Vec::new());
    }

    if fs::symlink_metadata(root)?.file_type().is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Codex sessions root must not be a symlink",
        )
        .into());
    }

    let mut candidates = Vec::new();
    collect_jsonl_files(root, &mut candidates)?;
    candidates.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.path.cmp(&b.path))
    });

    Ok(candidates
        .into_iter()
        .take(limit)
        .map(|candidate| candidate.path)
        .collect())
}

pub fn newest_snapshot(files: &[PathBuf]) -> Result<Option<UsageSnapshot>, DiscoveryError> {
    let mut newest: Option<UsageSnapshot> = None;
    for path in files {
        if let Some(snapshot) = newest_snapshot_in_file(path)? {
            if newest
                .as_ref()
                .is_none_or(|current| snapshot.observed_at > current.observed_at)
            {
                newest = Some(snapshot);
            }
        }
    }
    Ok(newest)
}

struct Candidate {
    path: PathBuf,
    modified: SystemTime,
}

fn collect_jsonl_files(root: &Path, candidates: &mut Vec<Candidate>) -> Result<(), DiscoveryError> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            collect_jsonl_files(&entry.path(), candidates)?;
        } else if file_type.is_file() && entry.path().extension() == Some(OsStr::new("jsonl")) {
            candidates.push(Candidate {
                path: entry.path(),
                modified: entry.metadata()?.modified()?,
            });
        }
    }

    Ok(())
}

fn newest_snapshot_in_file(path: &Path) -> Result<Option<UsageSnapshot>, DiscoveryError> {
    newest_snapshot_from_open_file(File::open(path)?)
}

pub(crate) fn newest_snapshot_from_open_file(
    mut file: File,
) -> Result<Option<UsageSnapshot>, DiscoveryError> {
    const CHUNK_SIZE: usize = 8 * 1024;

    let mut position = file.metadata()?.len();
    let mut chunk = [0_u8; CHUNK_SIZE];
    let mut reversed_line = Vec::new();

    while position > 0 {
        let chunk_len = usize::try_from(position.min(CHUNK_SIZE as u64))
            .expect("chunk length is bounded by CHUNK_SIZE");
        position -= chunk_len as u64;
        file.seek(SeekFrom::Start(position))?;
        file.read_exact(&mut chunk[..chunk_len])?;

        for byte in chunk[..chunk_len].iter().rev() {
            if *byte == b'\n' {
                if let Some(snapshot) = parse_reversed_line(&mut reversed_line) {
                    return Ok(Some(snapshot));
                }
            } else {
                reversed_line.push(*byte);
            }
        }
    }

    Ok(parse_reversed_line(&mut reversed_line))
}

fn parse_reversed_line(reversed_line: &mut Vec<u8>) -> Option<UsageSnapshot> {
    reversed_line.reverse();
    let snapshot = std::str::from_utf8(reversed_line)
        .ok()
        .and_then(|line| parse_usage_line(line.trim()).ok().flatten());
    reversed_line.clear();
    snapshot
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{self, File},
        path::Path,
        time::{Duration, SystemTime},
    };

    use super::{newest_snapshot, recent_jsonl_files, session_root, DEFAULT_DISCOVERY_LIMIT};

    const OLD_TIMESTAMP: i64 = 1_784_419_200;
    const NEW_TIMESTAMP: i64 = 1_784_422_800;
    const OLD_FIXTURE: &str = r#"{"timestamp":"2026-07-19T00:00:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":10}}}}"#;
    const NEW_FIXTURE: &str = r#"{"timestamp":"2026-07-19T01:00:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":20}}}}"#;

    fn write_fixture(path: impl AsRef<Path>, contents: &str) {
        let path = path.as_ref();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn set_modified(path: &Path, modified: SystemTime) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(modified)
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

    #[test]
    fn session_root_is_bounded_beneath_supplied_home() {
        assert_eq!(
            session_root(Path::new("sandbox-home")),
            Path::new("sandbox-home").join(".codex").join("sessions")
        );
        assert_eq!(DEFAULT_DISCOVERY_LIMIT, 40);
    }

    #[test]
    fn returns_newest_valid_snapshot_and_ignores_non_jsonl_siblings() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let old = sessions.join("2026/07/old.jsonl");
        let new = sessions.join("2026/07/new.jsonl");
        write_fixture(&old, OLD_FIXTURE);
        write_fixture(&new, NEW_FIXTURE);
        write_fixture(
            temp.path().join("auth.json"),
            r#"{"access_token":"secret"}"#,
        );
        write_fixture(sessions.join("notes.txt"), "not a session");
        let now = SystemTime::now();
        set_modified(&old, now - Duration::from_secs(10));
        set_modified(&new, now);

        let files = recent_jsonl_files(&sessions, 20).unwrap();

        assert_eq!(files, vec![new, old]);
        assert_eq!(
            newest_snapshot(&files).unwrap().unwrap().observed_at,
            NEW_TIMESTAMP
        );
    }

    #[test]
    fn sorts_newest_first_and_truncates_to_limit() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let oldest = sessions.join("oldest.jsonl");
        let middle = sessions.join("nested/middle.jsonl");
        let newest = sessions.join("newest.jsonl");
        for path in [&oldest, &middle, &newest] {
            write_fixture(path, OLD_FIXTURE);
        }
        let now = SystemTime::now();
        set_modified(&oldest, now - Duration::from_secs(20));
        set_modified(&middle, now - Duration::from_secs(10));
        set_modified(&newest, now);

        assert_eq!(
            recent_jsonl_files(&sessions, 2).unwrap(),
            vec![newest, middle]
        );
        assert!(recent_jsonl_files(&sessions, 0).unwrap().is_empty());
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn rejects_a_sessions_root_that_is_a_directory_symlink() {
        let temp = tempfile::tempdir().unwrap();
        let real_sessions = temp.path().join("real-sessions");
        let linked_sessions = temp.path().join("linked-sessions");
        write_fixture(real_sessions.join("session.jsonl"), OLD_FIXTURE);

        if let Err(error) = symlink_dir(&real_sessions, &linked_sessions) {
            #[cfg(windows)]
            if error.kind() == std::io::ErrorKind::PermissionDenied {
                return;
            }
            panic!("failed to create directory symlink: {error}");
        }

        assert!(recent_jsonl_files(&linked_sessions, 20).is_err());
    }

    #[test]
    fn reverse_scans_past_malformed_and_unrelated_tail_records() {
        let temp = tempfile::tempdir().unwrap();
        let session = temp.path().join("sessions/recover.jsonl");
        let mut contents = String::from(OLD_FIXTURE);
        contents.push_str("\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"other\"}}\n");
        contents.push_str("{\"timestamp\":\"truncated");
        write_fixture(&session, &contents);

        let snapshot = newest_snapshot(&[session]).unwrap().unwrap();

        assert_eq!(snapshot.observed_at, OLD_TIMESTAMP);
    }

    #[test]
    fn skips_invalid_newer_file_and_uses_older_file() {
        let temp = tempfile::tempdir().unwrap();
        let invalid = temp.path().join("sessions/new.jsonl");
        let valid = temp.path().join("sessions/old.jsonl");
        write_fixture(&invalid, "{not-json}\n");
        write_fixture(&valid, OLD_FIXTURE);

        let snapshot = newest_snapshot(&[invalid, valid]).unwrap().unwrap();

        assert_eq!(snapshot.observed_at, OLD_TIMESTAMP);
    }

    #[test]
    fn compares_record_timestamps_even_when_newer_record_is_in_older_touched_file() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let touched_newer = sessions.join("touched-newer.jsonl");
        let newer_record = sessions.join("newer-record.jsonl");
        write_fixture(&touched_newer, OLD_FIXTURE);
        write_fixture(&newer_record, NEW_FIXTURE);
        let now = SystemTime::now();
        set_modified(&touched_newer, now);
        set_modified(&newer_record, now - Duration::from_secs(10));
        let files = recent_jsonl_files(&sessions, 20).unwrap();
        assert_eq!(
            newest_snapshot(&files).unwrap().unwrap().observed_at,
            NEW_TIMESTAMP
        );
    }

    #[test]
    fn returns_none_when_no_valid_token_count_exists() {
        let temp = tempfile::tempdir().unwrap();
        let session = temp.path().join("sessions/empty.jsonl");
        write_fixture(&session, r#"{"type":"session_meta"}"#);

        assert!(newest_snapshot(&[session]).unwrap().is_none());
    }
}
