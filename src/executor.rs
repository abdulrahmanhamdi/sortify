//! Safe file transfers, name collision handling, and dry-run execution.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::dedup;
use crate::error::{Result, SortifyError};

/// Options controlling how file moves and duplicates are handled.
#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct ExecutionOptions {
    /// When `true`, simulates operations without creating directories or moving files.
    pub dry_run: bool,

    /// Optional directory where detected duplicate files are moved.
    pub duplicates_dir: Option<PathBuf>,
}

/// Outcome of executing (or simulating) a file move operation.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionOutcome {
    /// File was moved to `destination`.
    Moved {
        source: PathBuf,
        destination: PathBuf,
        hash: String,
    },
    /// File was detected as a duplicate and moved to `duplicates_dir`.
    MovedDuplicate {
        source: PathBuf,
        destination: PathBuf,
        hash: String,
    },
    /// File was detected as a duplicate and skipped because no `duplicates_dir` was configured.
    SkippedDuplicate {
        source: PathBuf,
        existing: PathBuf,
        hash: String,
    },
    /// Dry-run outcome indicating the file would be moved to `destination`.
    WouldMove {
        source: PathBuf,
        destination: PathBuf,
        hash: String,
    },
    /// Dry-run outcome indicating a duplicate would be moved to `duplicates_dir`.
    WouldMoveDuplicate {
        source: PathBuf,
        destination: PathBuf,
        hash: String,
    },
}

/// Resolves a collision-free destination path inside `dest_dir` for `file_name`.
///
/// If `dest_dir.join(file_name)` already exists, appends ` (1)`, ` (2)`, etc.
/// before the file extension (preserving extensionless files, dotfiles, and multi-dot names).
#[allow(dead_code)]
pub fn resolve_unique_path(dest_dir: &Path, file_name: &OsStr) -> PathBuf {
    let initial = dest_dir.join(file_name);
    if !initial.exists() {
        return initial;
    }

    let name_path = Path::new(file_name);
    let stem = name_path.file_stem().unwrap_or(file_name);
    let extension = name_path.extension();

    for counter in 1u64.. {
        let mut candidate_name = OsString::from(stem);
        candidate_name.push(format!(" ({counter})"));
        if let Some(ext) = extension {
            candidate_name.push(".");
            candidate_name.push(ext);
        }

        let candidate = dest_dir.join(&candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }

    unreachable!("u64 counter exhausted while resolving unique path")
}

#[allow(dead_code)]
fn is_cross_device_error(err: &std::io::Error) -> bool {
    if err.kind() == ErrorKind::CrossesDevices {
        return true;
    }

    #[cfg(windows)]
    if err.raw_os_error() == Some(17) {
        return true;
    }

    #[cfg(unix)]
    if err.raw_os_error() == Some(18) {
        return true;
    }

    false
}

/// Safely moves `source` into `dest_dir`, creating `dest_dir` if needed and resolving
/// any filename collisions. Falls back to copy-then-delete on cross-device moves.
#[allow(dead_code)]
pub fn move_file_safe(source: &Path, dest_dir: &Path) -> Result<PathBuf> {
    let metadata = fs::metadata(source)?;
    if !metadata.is_file() {
        return Err(SortifyError::Other(format!(
            "source '{}' is not a regular file",
            source.display()
        )));
    }

    let file_name = source.file_name().ok_or_else(|| {
        SortifyError::Other(format!("source '{}' has no file name", source.display()))
    })?;

    fs::create_dir_all(dest_dir)?;
    let target = resolve_unique_path(dest_dir, file_name);

    match fs::rename(source, &target) {
        Ok(()) => Ok(target),
        Err(err) if is_cross_device_error(&err) => {
            if let Err(copy_err) = fs::copy(source, &target) {
                let _ = fs::remove_file(&target);
                return Err(copy_err.into());
            }
            if let Err(remove_err) = fs::remove_file(source) {
                let _ = fs::remove_file(&target);
                return Err(remove_err.into());
            }
            Ok(target)
        }
        Err(err) => Err(err.into()),
    }
}

/// Searches direct children of `dest_dir` for a file matching `source_size` and `source_hash`.
#[allow(dead_code)]
fn find_duplicate_in_dir(
    dest_dir: &Path,
    source_size: u64,
    source_hash: &str,
) -> Result<Option<PathBuf>> {
    if !dest_dir.exists() {
        return Ok(None);
    }

    for entry in fs::read_dir(dest_dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::metadata(&path)?;
        if !meta.is_file() || meta.len() != source_size {
            continue;
        }
        if dedup::hash_file(&path)? == source_hash {
            return Ok(Some(path));
        }
    }

    Ok(None)
}

/// Executes (or simulates in `dry_run` mode) moving `source` into `dest_dir`,
/// checking for duplicates in `dest_dir` via `crate::dedup`.
#[allow(dead_code)]
pub fn execute_move(
    source: &Path,
    dest_dir: &Path,
    options: &ExecutionOptions,
) -> Result<ExecutionOutcome> {
    let metadata = fs::metadata(source)?;
    if !metadata.is_file() {
        return Err(SortifyError::Other(format!(
            "source '{}' is not a regular file",
            source.display()
        )));
    }

    let file_name = source.file_name().ok_or_else(|| {
        SortifyError::Other(format!("source '{}' has no file name", source.display()))
    })?;

    let source_size = metadata.len();
    let hash = dedup::hash_file(source)?;

    if let Some(existing) = find_duplicate_in_dir(dest_dir, source_size, &hash)? {
        if let Some(dup_dir) = &options.duplicates_dir {
            if options.dry_run {
                let destination = resolve_unique_path(dup_dir, file_name);
                return Ok(ExecutionOutcome::WouldMoveDuplicate {
                    source: source.to_path_buf(),
                    destination,
                    hash,
                });
            }
            let destination = move_file_safe(source, dup_dir)?;
            return Ok(ExecutionOutcome::MovedDuplicate {
                source: source.to_path_buf(),
                destination,
                hash,
            });
        }

        return Ok(ExecutionOutcome::SkippedDuplicate {
            source: source.to_path_buf(),
            existing,
            hash,
        });
    }

    if options.dry_run {
        let destination = resolve_unique_path(dest_dir, file_name);
        return Ok(ExecutionOutcome::WouldMove {
            source: source.to_path_buf(),
            destination,
            hash,
        });
    }

    let destination = move_file_safe(source, dest_dir)?;
    Ok(ExecutionOutcome::Moved {
        source: source.to_path_buf(),
        destination,
        hash,
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;

    use tempfile::tempdir;

    use super::{
        ExecutionOptions, ExecutionOutcome, execute_move, move_file_safe, resolve_unique_path,
    };
    use crate::dedup;
    use crate::error::SortifyError;

    #[test]
    fn move_creates_missing_destination_directory() {
        let dir = tempdir().expect("create tempdir");
        let source = dir.path().join("doc.txt");
        let dest_dir = dir.path().join("nested/sorted/docs");

        fs::write(&source, b"hello sortify").expect("write source");

        let moved_to = move_file_safe(&source, &dest_dir).expect("move should succeed");

        assert_eq!(moved_to, dest_dir.join("doc.txt"));
        assert!(!source.exists());
        assert_eq!(
            fs::read(&moved_to).expect("read moved file"),
            b"hello sortify"
        );
    }

    #[test]
    fn move_without_collision_keeps_original_name() {
        let dir = tempdir().expect("create tempdir");
        let source = dir.path().join("photo.png");
        let dest_dir = dir.path().join("images");
        fs::create_dir_all(&dest_dir).expect("create dest_dir");
        fs::write(&source, b"png-bytes").expect("write source");

        let moved_to = move_file_safe(&source, &dest_dir).expect("move should succeed");

        assert_eq!(moved_to, dest_dir.join("photo.png"));
        assert!(!source.exists());
        assert_eq!(fs::read(&moved_to).expect("read moved file"), b"png-bytes");
    }

    #[test]
    fn move_resolves_sequential_collisions_without_overwriting() {
        let dir = tempdir().expect("create tempdir");
        let dest_dir = dir.path().join("docs");
        fs::create_dir_all(&dest_dir).expect("create dest_dir");

        let existing = dest_dir.join("report.pdf");
        fs::write(&existing, b"original").expect("write existing");

        let src1 = dir.path().join("sub1/report.pdf");
        fs::create_dir_all(src1.parent().unwrap()).expect("create sub1");
        fs::write(&src1, b"second").expect("write src1");
        let moved1 = move_file_safe(&src1, &dest_dir).expect("first collision move");
        assert_eq!(moved1, dest_dir.join("report (1).pdf"));

        let src2 = dir.path().join("sub2/report.pdf");
        fs::create_dir_all(src2.parent().unwrap()).expect("create sub2");
        fs::write(&src2, b"third").expect("write src2");
        let moved2 = move_file_safe(&src2, &dest_dir).expect("second collision move");
        assert_eq!(moved2, dest_dir.join("report (2).pdf"));

        assert_eq!(fs::read(&existing).unwrap(), b"original");
        assert_eq!(fs::read(&moved1).unwrap(), b"second");
        assert_eq!(fs::read(&moved2).unwrap(), b"third");
    }

    #[test]
    fn resolve_unique_path_handles_extensionless_dotfiles_and_multi_ext() {
        let dir = tempdir().expect("create tempdir");

        fs::write(dir.path().join("notes"), b"").expect("write notes");
        assert_eq!(
            resolve_unique_path(dir.path(), OsStr::new("notes")),
            dir.path().join("notes (1)")
        );

        fs::write(dir.path().join(".env"), b"").expect("write .env");
        assert_eq!(
            resolve_unique_path(dir.path(), OsStr::new(".env")),
            dir.path().join(".env (1)")
        );

        fs::write(dir.path().join("archive.tar.gz"), b"").expect("write archive.tar.gz");
        assert_eq!(
            resolve_unique_path(dir.path(), OsStr::new("archive.tar.gz")),
            dir.path().join("archive.tar (1).gz")
        );
    }

    #[test]
    fn move_returns_error_when_source_does_not_exist() {
        let dir = tempdir().expect("create tempdir");
        let missing = dir.path().join("missing.txt");
        let dest_dir = dir.path().join("out");

        let err = move_file_safe(&missing, &dest_dir).expect_err("missing source must fail");
        assert!(
            matches!(err, SortifyError::Io(_)),
            "expected SortifyError::Io, got {err:?}"
        );
    }

    #[test]
    fn execute_move_dry_run_for_new_file_does_not_touch_filesystem() {
        let dir = tempdir().expect("create tempdir");
        let source = dir.path().join("invoice.pdf");
        let dest_dir = dir.path().join("docs");
        fs::write(&source, b"pdf-content").expect("write source");

        let expected_hash = dedup::hash_file(&source).expect("hash source");
        let options = ExecutionOptions {
            dry_run: true,
            duplicates_dir: None,
        };

        let outcome = execute_move(&source, &dest_dir, &options).expect("dry-run should succeed");
        assert_eq!(
            outcome,
            ExecutionOutcome::WouldMove {
                source: source.clone(),
                destination: dest_dir.join("invoice.pdf"),
                hash: expected_hash,
            }
        );
        assert!(source.exists());
        assert!(!dest_dir.exists());
    }

    #[test]
    fn execute_move_moves_new_file_and_returns_hash() {
        let dir = tempdir().expect("create tempdir");
        let source = dir.path().join("notes.txt");
        let dest_dir = dir.path().join("sorted");
        fs::write(&source, b"hello world").expect("write source");

        let expected_hash = dedup::hash_file(&source).expect("hash source");
        let options = ExecutionOptions::default();

        let outcome = execute_move(&source, &dest_dir, &options).expect("move should succeed");
        assert_eq!(
            outcome,
            ExecutionOutcome::Moved {
                source: source.clone(),
                destination: dest_dir.join("notes.txt"),
                hash: expected_hash,
            }
        );
        assert!(!source.exists());
        assert_eq!(
            fs::read(dest_dir.join("notes.txt")).expect("read moved file"),
            b"hello world"
        );
    }

    #[test]
    fn execute_move_skips_duplicate_when_no_duplicates_dir_configured() {
        let dir = tempdir().expect("create tempdir");
        let dest_dir = dir.path().join("sorted");
        fs::create_dir_all(&dest_dir).expect("create dest_dir");

        let existing = dest_dir.join("original.bin");
        let source = dir.path().join("copy.bin");
        fs::write(&existing, b"identical-bytes").expect("write existing");
        fs::write(&source, b"identical-bytes").expect("write source");

        let expected_hash = dedup::hash_file(&source).expect("hash source");
        let options = ExecutionOptions {
            dry_run: false,
            duplicates_dir: None,
        };

        let outcome = execute_move(&source, &dest_dir, &options).expect("skip should succeed");
        assert_eq!(
            outcome,
            ExecutionOutcome::SkippedDuplicate {
                source: source.clone(),
                existing: existing.clone(),
                hash: expected_hash,
            }
        );
        assert!(source.exists());
        assert!(existing.exists());
    }

    #[test]
    fn execute_move_handles_duplicate_with_duplicates_dir_in_dry_run_and_live() {
        let dir = tempdir().expect("create tempdir");
        let dest_dir = dir.path().join("sorted");
        let dup_dir = dir.path().join("duplicates");
        fs::create_dir_all(&dest_dir).expect("create dest_dir");

        let existing = dest_dir.join("photo.jpg");
        let source = dir.path().join("photo_dup.jpg");
        fs::write(&existing, b"same-image-data").expect("write existing");
        fs::write(&source, b"same-image-data").expect("write source");
        let expected_hash = dedup::hash_file(&source).expect("hash source");

        let dry_options = ExecutionOptions {
            dry_run: true,
            duplicates_dir: Some(dup_dir.clone()),
        };
        let dry_outcome =
            execute_move(&source, &dest_dir, &dry_options).expect("dry-run dup should succeed");
        assert_eq!(
            dry_outcome,
            ExecutionOutcome::WouldMoveDuplicate {
                source: source.clone(),
                destination: dup_dir.join("photo_dup.jpg"),
                hash: expected_hash.clone(),
            }
        );
        assert!(source.exists());
        assert!(!dup_dir.exists());

        let live_options = ExecutionOptions {
            dry_run: false,
            duplicates_dir: Some(dup_dir.clone()),
        };
        let live_outcome =
            execute_move(&source, &dest_dir, &live_options).expect("live dup should succeed");
        assert_eq!(
            live_outcome,
            ExecutionOutcome::MovedDuplicate {
                source: source.clone(),
                destination: dup_dir.join("photo_dup.jpg"),
                hash: expected_hash,
            }
        );
        assert!(!source.exists());
        assert_eq!(
            fs::read(dup_dir.join("photo_dup.jpg")).expect("read dup"),
            b"same-image-data"
        );
    }

    #[test]
    fn execute_move_renames_same_name_with_different_content() {
        let dir = tempdir().expect("create tempdir");
        let dest_dir = dir.path().join("sorted");
        fs::create_dir_all(&dest_dir).expect("create dest_dir");

        let existing = dest_dir.join("report.pdf");
        let source = dir.path().join("report.pdf");
        fs::write(&existing, b"first version").expect("write existing");
        fs::write(&source, b"updated version").expect("write source");

        let expected_hash = dedup::hash_file(&source).expect("hash source");
        let options = ExecutionOptions::default();

        let outcome = execute_move(&source, &dest_dir, &options).expect("move should succeed");
        assert_eq!(
            outcome,
            ExecutionOutcome::Moved {
                source: source.clone(),
                destination: dest_dir.join("report (1).pdf"),
                hash: expected_hash,
            }
        );
        assert!(!source.exists());
        assert_eq!(fs::read(&existing).unwrap(), b"first version");
        assert_eq!(
            fs::read(dest_dir.join("report (1).pdf")).unwrap(),
            b"updated version"
        );
    }
}
