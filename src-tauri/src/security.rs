//! Shared capability boundary for Codex session data.

use std::{
    ffi::OsStr,
    fs,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsMaybeDirExt};
use cap_std::{ambient_authority, fs::OpenOptions};

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SessionsSecurityError {
    #[error("failed to access Codex session data")]
    Access,
}

pub struct TrustedSessionsRoot {
    // Paths are notification/event labels only. `directory` is the sole read authority.
    requested_path: PathBuf,
    pub(crate) watch_path: PathBuf,
    directory: cap_std::fs::Dir,
}

pub(crate) struct JsonlDescendants {
    pub(crate) relative_paths: Vec<PathBuf>,
    pub(crate) limit_reached: bool,
}

struct RecentJsonlCandidate {
    relative_path: PathBuf,
    modified: SystemTime,
}

impl TrustedSessionsRoot {
    pub fn open(root: &Path) -> Result<Option<Self>, SessionsSecurityError> {
        Self::open_with_hook(root, || Ok(()))
    }

    fn open_with_hook<F>(root: &Path, hook: F) -> Result<Option<Self>, SessionsSecurityError>
    where
        F: FnOnce() -> Result<(), SessionsSecurityError>,
    {
        if !sessions_root_exists(root)? {
            return Ok(None);
        }
        let mut options = OpenOptions::new();
        options
            .read(true)
            .follow(FollowSymlinks::No)
            .maybe_dir(true);
        let opened = cap_std::fs::File::open_ambient_with(root, &options, ambient_authority())
            .map_err(|_| SessionsSecurityError::Access)?;
        let directory = cap_std::fs::Dir::from_std_file(opened.into_std());
        validate_opened_directory(&directory)?;
        hook()?;
        // Notify requires a path, but discovery and opens never use it as authority.
        let watch_path = root
            .canonicalize()
            .map_err(|_| SessionsSecurityError::Access)?;
        Ok(Some(Self {
            requested_path: root.to_owned(),
            watch_path,
            directory,
        }))
    }

    pub(crate) fn open_jsonl(&self, event_path: &Path) -> Option<std::fs::File> {
        if event_path.extension() != Some(OsStr::new("jsonl")) {
            return None;
        }
        let relative = event_path
            .strip_prefix(&self.watch_path)
            .or_else(|_| event_path.strip_prefix(&self.requested_path))
            .ok()?;
        self.open_relative_jsonl(relative)
    }

    pub(crate) fn contains_jsonl_event_path(&self, event_path: &Path) -> bool {
        if event_path.extension() != Some(OsStr::new("jsonl")) {
            return false;
        }
        let Ok(relative) = event_path
            .strip_prefix(&self.watch_path)
            .or_else(|_| event_path.strip_prefix(&self.requested_path))
        else {
            return false;
        };
        let mut saw_component = false;
        for component in relative.components() {
            if !matches!(component, Component::Normal(_)) {
                return false;
            }
            saw_component = true;
        }
        saw_component
    }

    pub(crate) fn open_relative_jsonl(&self, relative: &Path) -> Option<std::fs::File> {
        if relative.extension() != Some(OsStr::new("jsonl")) {
            return None;
        }
        let mut components = relative.components().peekable();
        let mut directory = self.directory.try_clone().ok()?;

        while let Some(component) = components.next() {
            let Component::Normal(name) = component else {
                return None;
            };
            if components.peek().is_some() {
                let opened = directory.open_dir_nofollow(name).ok()?;
                validate_opened_directory(&opened).ok()?;
                directory = opened;
                continue;
            }

            let mut options = OpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            let file = directory.open_with(name, &options).ok()?;
            let file = file.into_std();
            let metadata = file.metadata().ok()?;
            if !metadata.is_file() || is_link_or_reparse(&metadata) {
                return None;
            }
            return Some(file);
        }
        None
    }

    pub(crate) fn jsonl_descendants(
        &self,
        max_files: usize,
    ) -> Result<JsonlDescendants, SessionsSecurityError> {
        let mut discovery = JsonlDescendants {
            relative_paths: Vec::new(),
            limit_reached: max_files == 0,
        };
        if max_files > 0 {
            collect_jsonl_descendants(&self.directory, Path::new(""), max_files, &mut discovery)?;
        }
        Ok(discovery)
    }

    pub(crate) fn recent_jsonl_descendants(
        &self,
        limit: usize,
    ) -> Result<Vec<PathBuf>, SessionsSecurityError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut candidates = Vec::with_capacity(limit);
        collect_recent_jsonl_descendants(&self.directory, Path::new(""), limit, &mut candidates)?;
        candidates.sort_by(recent_candidate_order);
        Ok(candidates
            .into_iter()
            .map(|candidate| candidate.relative_path)
            .collect())
    }
}

fn sessions_root_exists(root: &Path) -> Result<bool, SessionsSecurityError> {
    match fs::symlink_metadata(root) {
        Ok(metadata) if is_link_or_reparse(&metadata) || !metadata.is_dir() => {
            Err(SessionsSecurityError::Access)
        }
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(SessionsSecurityError::Access),
    }
}

fn validate_opened_directory(directory: &cap_std::fs::Dir) -> Result<(), SessionsSecurityError> {
    let metadata = directory
        .try_clone()
        .and_then(|clone| clone.into_std_file().metadata())
        .map_err(|_| SessionsSecurityError::Access)?;
    if !metadata.is_dir() || is_link_or_reparse(&metadata) {
        return Err(SessionsSecurityError::Access);
    }
    Ok(())
}

fn collect_jsonl_descendants(
    directory: &cap_std::fs::Dir,
    relative_directory: &Path,
    max_files: usize,
    discovery: &mut JsonlDescendants,
) -> Result<(), SessionsSecurityError> {
    let entries = directory
        .entries()
        .map_err(|_| SessionsSecurityError::Access)?;
    for entry in entries {
        let entry = entry.map_err(|_| SessionsSecurityError::Access)?;
        let file_type = entry
            .file_type()
            .map_err(|_| SessionsSecurityError::Access)?;
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let relative = relative_directory.join(&name);

        if file_type.is_dir() {
            let child = directory
                .open_dir_nofollow(&name)
                .map_err(|_| SessionsSecurityError::Access)?;
            validate_opened_directory(&child)?;
            collect_jsonl_descendants(&child, &relative, max_files, discovery)?;
            if discovery.limit_reached {
                return Ok(());
            }
        } else if file_type.is_file() && relative.extension() == Some(OsStr::new("jsonl")) {
            discovery
                .relative_paths
                .len()
                .checked_add(1)
                .ok_or(SessionsSecurityError::Access)?;
            discovery.relative_paths.push(relative);
            if discovery.relative_paths.len() == max_files {
                discovery.limit_reached = true;
                return Ok(());
            }
        }
    }
    Ok(())
}

fn collect_recent_jsonl_descendants(
    directory: &cap_std::fs::Dir,
    relative_directory: &Path,
    limit: usize,
    candidates: &mut Vec<RecentJsonlCandidate>,
) -> Result<(), SessionsSecurityError> {
    let entries = directory
        .entries()
        .map_err(|_| SessionsSecurityError::Access)?;
    for entry in entries {
        let entry = entry.map_err(|_| SessionsSecurityError::Access)?;
        let file_type = entry
            .file_type()
            .map_err(|_| SessionsSecurityError::Access)?;
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let relative = relative_directory.join(&name);

        if file_type.is_dir() {
            let child = directory
                .open_dir_nofollow(&name)
                .map_err(|_| SessionsSecurityError::Access)?;
            validate_opened_directory(&child)?;
            collect_recent_jsonl_descendants(&child, &relative, limit, candidates)?;
        } else if file_type.is_file() && relative.extension() == Some(OsStr::new("jsonl")) {
            let mut options = OpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            let file = directory
                .open_with(&name, &options)
                .map_err(|_| SessionsSecurityError::Access)?
                .into_std();
            let metadata = file.metadata().map_err(|_| SessionsSecurityError::Access)?;
            if !metadata.is_file() || is_link_or_reparse(&metadata) {
                return Err(SessionsSecurityError::Access);
            }
            candidates.push(RecentJsonlCandidate {
                relative_path: relative,
                modified: metadata
                    .modified()
                    .map_err(|_| SessionsSecurityError::Access)?,
            });
            candidates.sort_by(recent_candidate_order);
            candidates.truncate(limit);
        }
    }
    Ok(())
}

fn recent_candidate_order(
    left: &RecentJsonlCandidate,
    right: &RecentJsonlCandidate,
) -> std::cmp::Ordering {
    right
        .modified
        .cmp(&left.modified)
        .then_with(|| left.relative_path.cmp(&right.relative_path))
}

#[cfg(windows)]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    metadata.file_type().is_symlink() || has_windows_reparse_attribute(metadata.file_attributes())
}

#[cfg(windows)]
fn has_windows_reparse_attribute(file_attributes: u32) -> bool {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    file_attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::TrustedSessionsRoot;
    use crate::history_source::{load_history, HistoryLimits};

    fn write_fixture(path: impl AsRef<Path>, contents: &str) {
        let path = path.as_ref();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    #[cfg(unix)]
    fn symlink_dir(original: &Path, link: &Path) -> std::io::Result<()> {
        std::os::unix::fs::symlink(original, link)
    }

    #[test]
    fn rejects_parent_components_and_canonical_paths_outside_the_root() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        fs::create_dir_all(sessions.join("nested")).unwrap();
        write_fixture(temp.path().join("outside.jsonl"), "outside");
        let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();

        assert!(trusted
            .open_jsonl(&sessions.join("nested/../../outside.jsonl"))
            .is_none());
        assert!(trusted
            .open_relative_jsonl(Path::new("../outside.jsonl"))
            .is_none());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_roots_and_descendant_directories() {
        let temp = tempfile::tempdir().unwrap();
        let real_root = temp.path().join("real-root");
        let linked_root = temp.path().join("linked-root");
        let outside = temp.path().join("outside");
        let linked_descendant = real_root.join("linked-descendant");
        write_fixture(outside.join("session.jsonl"), "outside");
        fs::create_dir_all(&real_root).unwrap();

        for (original, link) in [(&real_root, &linked_root), (&outside, &linked_descendant)] {
            symlink_dir(original, link).expect("security symlink fixture setup failed");
        }

        let error = match TrustedSessionsRoot::open(&linked_root) {
            Err(error) => error,
            Ok(_) => panic!("symlinked root was trusted"),
        };
        assert_eq!(error.to_string(), "failed to access Codex session data");

        let trusted = TrustedSessionsRoot::open(&real_root).unwrap().unwrap();
        let discovery = trusted.jsonl_descendants(10).unwrap();
        assert!(discovery.relative_paths.is_empty());
        assert!(trusted
            .open_jsonl(&linked_descendant.join("session.jsonl"))
            .is_none());
    }

    #[test]
    fn replacement_between_root_validation_and_use_never_reads_replacement_data() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let original = temp.path().join("original-sessions");
        write_fixture(
            sessions.join("session.jsonl"),
            r#"{"timestamp":"2026-07-19T00:00:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":10}}}}"#,
        );

        let opened = TrustedSessionsRoot::open_with_hook(&sessions, || {
            fs::rename(&sessions, &original).map_err(|_| super::SessionsSecurityError::Access)?;
            write_fixture(
                sessions.join("session.jsonl"),
                r#"{"timestamp":"2026-07-19T00:00:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":999}}}}"#,
            );
            Ok(())
        });

        match opened {
            Ok(Some(trusted)) => {
                let load = load_history(&trusted, 0, HistoryLimits::default()).unwrap();
                assert!(load
                    .sessions
                    .iter()
                    .flatten()
                    .all(|row| row.total_tokens != 999));
            }
            Err(error) => assert_eq!(error.to_string(), "failed to access Codex session data"),
            Ok(None) => panic!("existing sessions root disappeared without a safe failure"),
        }
    }

    #[cfg(windows)]
    fn create_junction(target: &Path, link: &Path) {
        use std::process::Command;

        let output = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .expect("security junction fixture setup failed");
        assert!(
            output.status.success(),
            "security junction fixture setup failed"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_reparse_attribute_detection_is_explicit() {
        assert!(super::has_windows_reparse_attribute(0x400));
        assert!(super::has_windows_reparse_attribute(0x410));
        assert!(!super::has_windows_reparse_attribute(0x10));
    }

    #[cfg(windows)]
    #[test]
    fn rejects_windows_root_and_descendant_junctions_without_symlink_privilege() {
        let temp = tempfile::tempdir().unwrap();
        let real_root = temp.path().join("real-root");
        let root_junction = temp.path().join("root-junction");
        let outside = temp.path().join("outside");
        let descendant_junction = real_root.join("descendant-junction");
        write_fixture(outside.join("session.jsonl"), "outside");
        fs::create_dir_all(&real_root).unwrap();
        create_junction(&real_root, &root_junction);
        create_junction(&outside, &descendant_junction);

        assert!(TrustedSessionsRoot::open(&root_junction).is_err());
        let trusted = TrustedSessionsRoot::open(&real_root).unwrap().unwrap();
        match trusted.jsonl_descendants(10) {
            Ok(discovery) => assert!(discovery.relative_paths.is_empty()),
            Err(error) => assert_eq!(error.to_string(), "failed to access Codex session data"),
        }
        assert!(trusted
            .open_jsonl(&descendant_junction.join("session.jsonl"))
            .is_none());

        fs::remove_dir(&descendant_junction).unwrap();
        fs::remove_dir(&root_junction).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn rejects_windows_file_symlinks_when_the_fixture_is_available() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = temp.path().join("sessions");
        let outside = temp.path().join("outside.jsonl");
        let linked = sessions.join("linked.jsonl");
        write_fixture(&outside, "outside");
        fs::create_dir_all(&sessions).unwrap();

        match std::os::windows::fs::symlink_file(&outside, &linked) {
            Ok(()) => {
                let trusted = TrustedSessionsRoot::open(&sessions).unwrap().unwrap();
                assert!(trusted.open_jsonl(&linked).is_none());
            }
            Err(error) if error.raw_os_error() == Some(1314) => {
                assert!(super::has_windows_reparse_attribute(0x400));
                eprintln!("security file symlink fixture unavailable");
            }
            Err(_) => panic!("security file symlink fixture setup failed"),
        }
    }
}
