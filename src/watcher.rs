//! Watching target directories for file events and ignoring temporary files.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, Debouncer};

use crate::error::{Result, SortifyError};
use crate::matcher::{FileMetadata, is_ignored_extension};

/// Extracts [`FileMetadata`] from `path`, returning `Ok(None)` if `path` does not exist
/// or is not a regular file.
#[allow(dead_code)]
pub fn extract_file_metadata(path: &Path) -> Result<Option<FileMetadata>> {
    let metadata = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };

    if !metadata.is_file() {
        return Ok(None);
    }

    let Some(file_name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return Ok(None);
    };
    let extension = path.extension().map(|e| e.to_string_lossy().into_owned());

    Ok(Some(FileMetadata::new(
        file_name,
        extension.as_deref(),
        metadata.len(),
    )))
}

/// Filters candidate paths to existing regular files not matching `ignore_extensions`,
/// deduplicating while preserving order.
#[allow(dead_code)]
pub fn filter_candidate_paths(
    paths: impl IntoIterator<Item = PathBuf>,
    ignore_extensions: &[String],
) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();

    for path in paths {
        if !seen.insert(path.clone()) {
            continue;
        }
        if !path.is_file() {
            continue;
        }

        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let extension = path.extension().map(|e| e.to_string_lossy().into_owned());
        let meta = FileMetadata::new(file_name, extension.as_deref(), 0);

        if is_ignored_extension(&meta, ignore_extensions) {
            continue;
        }

        candidates.push(path);
    }

    candidates
}

/// Non-recursive debounced directory watcher for incoming files.
#[allow(dead_code)]
pub struct DirWatcher {
    _debouncer: Debouncer<RecommendedWatcher>,
    rx: Receiver<DebounceEventResult>,
}

#[allow(dead_code)]
impl DirWatcher {
    /// Starts watching all `watch_dirs` non-recursively with the given debounce duration.
    pub fn start(watch_dirs: &[PathBuf], debounce_duration: Duration) -> Result<Self> {
        if watch_dirs.is_empty() {
            return Err(SortifyError::Config(
                "watch_dirs must not be empty".to_string(),
            ));
        }

        for dir in watch_dirs {
            if !dir.exists() {
                return Err(SortifyError::Config(format!(
                    "watch directory '{}' does not exist",
                    dir.display()
                )));
            }
            if !dir.is_dir() {
                return Err(SortifyError::Config(format!(
                    "watch path '{}' is not a directory",
                    dir.display()
                )));
            }
        }

        let (tx, rx) = mpsc::channel();
        let mut debouncer = notify_debouncer_mini::new_debouncer(debounce_duration, tx)
            .map_err(|err| SortifyError::Other(format!("failed to start watcher: {err}")))?;

        for dir in watch_dirs {
            debouncer
                .watcher()
                .watch(dir, RecursiveMode::NonRecursive)
                .map_err(|err| {
                    SortifyError::Other(format!("failed to watch '{}': {err}", dir.display()))
                })?;
        }

        Ok(Self {
            _debouncer: debouncer,
            rx,
        })
    }

    /// Waits up to `timeout` for the next debounced batch of candidate file paths.
    pub fn next_candidates(
        &self,
        timeout: Duration,
        ignore_extensions: &[String],
    ) -> Result<Vec<PathBuf>> {
        match self.rx.recv_timeout(timeout) {
            Ok(Ok(DebouncedEventBatch::Events(events))) => Ok(filter_candidate_paths(
                events.into_iter().map(|ev| ev.path),
                ignore_extensions,
            )),
            Ok(Ok(_)) => Ok(Vec::new()),
            Ok(Err(err)) => Err(SortifyError::Other(format!("watcher error: {err}"))),
            Err(RecvTimeoutError::Timeout) => Ok(Vec::new()),
            Err(RecvTimeoutError::Disconnected) => Err(SortifyError::Other(
                "watcher channel disconnected".to_string(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, Instant};

    use tempfile::tempdir;

    use super::{DirWatcher, extract_file_metadata, filter_candidate_paths};
    use crate::error::SortifyError;

    #[test]
    fn filter_candidate_paths_keeps_valid_files_and_excludes_ignored_dirs_missing_and_dups() {
        let dir = tempdir().expect("create tempdir");
        let pdf = dir.path().join("doc.pdf");
        let png = dir.path().join("pic.png");
        let part = dir.path().join("dl.part");
        let crdownload = dir.path().join("dl.crdownload");
        let tmp_upper = dir.path().join("cache.TMP");
        let subdir = dir.path().join("subdir");
        let missing = dir.path().join("missing.txt");

        fs::write(&pdf, b"pdf").expect("write pdf");
        fs::write(&png, b"png").expect("write png");
        fs::write(&part, b"part").expect("write part");
        fs::write(&crdownload, b"crdownload").expect("write crdownload");
        fs::write(&tmp_upper, b"tmp").expect("write tmp");
        fs::create_dir_all(&subdir).expect("create subdir");

        let ignore = vec![
            "tmp".to_string(),
            "part".to_string(),
            "crdownload".to_string(),
        ];
        let input = vec![
            pdf.clone(),
            part,
            subdir,
            png.clone(),
            pdf.clone(),
            crdownload,
            missing,
            tmp_upper,
        ];

        let filtered = filter_candidate_paths(input, &ignore);
        assert_eq!(filtered, vec![pdf, png]);
    }

    #[test]
    fn extract_file_metadata_handles_file_dir_and_missing() {
        let dir = tempdir().expect("create tempdir");
        let file = dir.path().join("invoice_2026.PDF");
        fs::write(&file, b"12345").expect("write file");

        let meta = extract_file_metadata(&file)
            .expect("extract file")
            .expect("should be Some");
        assert_eq!(meta.file_name, "invoice_2026.PDF");
        assert_eq!(meta.extension.as_deref(), Some("PDF"));
        assert_eq!(meta.size_bytes, 5);

        assert_eq!(
            extract_file_metadata(dir.path()).expect("extract dir"),
            None
        );
        assert_eq!(
            extract_file_metadata(&dir.path().join("missing.bin")).expect("extract missing"),
            None
        );
    }

    #[test]
    fn dir_watcher_start_returns_config_error_for_missing_directory() {
        let dir = tempdir().expect("create tempdir");
        let missing = dir.path().join("does_not_exist");

        let err = match DirWatcher::start(&[missing], Duration::from_millis(100)) {
            Ok(_) => panic!("missing watch dir must fail"),
            Err(err) => err,
        };
        assert!(matches!(err, SortifyError::Config(_)));
    }

    #[test]
    fn dir_watcher_detects_new_file_and_ignores_temp_extension() {
        let dir = tempdir().expect("create tempdir");
        let watch_dir = dir.path().to_path_buf();
        let watcher =
            DirWatcher::start(std::slice::from_ref(&watch_dir), Duration::from_millis(150))
                .expect("start watcher");

        let ignored = watch_dir.join("downloading.part");
        let valid = watch_dir.join("report.pdf");
        fs::write(&ignored, b"partial").expect("write ignored");
        fs::write(&valid, b"final pdf").expect("write valid");

        let ignore_exts = vec!["part".to_string()];
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut seen_valid = false;
        let mut seen_ignored = false;

        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let candidates = watcher
                .next_candidates(remaining.min(Duration::from_millis(500)), &ignore_exts)
                .expect("next_candidates");
            if candidates.contains(&ignored) {
                seen_ignored = true;
            }
            if candidates.contains(&valid) {
                seen_valid = true;
                break;
            }
        }

        assert!(!seen_ignored, "ignored .part file must not be returned");
        assert!(seen_valid, "valid report.pdf must be detected by watcher");
    }
}
