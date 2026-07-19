//! Shared capability boundary for Codex session data.

use std::{
    ffi::OsStr,
    fs,
    path::{Component, Path, PathBuf},
};

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{ambient_authority, fs::OpenOptions};

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SessionsSecurityError {
    #[error("failed to access Codex session data")]
    Access,
}

pub struct TrustedSessionsRoot {
    requested_path: PathBuf,
    pub(crate) watch_path: PathBuf,
    directory: cap_std::fs::Dir,
}

pub(crate) struct JsonlDescendants {
    pub(crate) relative_paths: Vec<PathBuf>,
    pub(crate) limit_reached: bool,
}

impl TrustedSessionsRoot {
    pub fn open(root: &Path) -> Result<Option<Self>, SessionsSecurityError> {
        if !sessions_root_exists(root)? {
            return Ok(None);
        }
        let watch_path = root
            .canonicalize()
            .map_err(|_| SessionsSecurityError::Access)?;
        let directory = cap_std::fs::Dir::open_ambient_dir(&watch_path, ambient_authority())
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

#[cfg(windows)]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_type().is_symlink()
        || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::TrustedSessionsRoot;

    fn write_fixture(path: impl AsRef<Path>, contents: &str) {
        let path = path.as_ref();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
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

    #[cfg(any(unix, windows))]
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
            if let Err(error) = symlink_dir(original, link) {
                #[cfg(windows)]
                if error.kind() == std::io::ErrorKind::PermissionDenied {
                    return;
                }
                panic!("failed to create directory symlink: {error}");
            }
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
}
