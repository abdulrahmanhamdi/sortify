//! Operation journaling and undo support.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{Result, SortifyError};
use crate::executor::resolve_unique_path;

/// Returns the current timestamp in seconds since the Unix epoch.
#[allow(dead_code)]
pub fn current_unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// A single recorded file move operation stored in the JSONL journal.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    /// Timestamp of the operation in seconds since the Unix epoch.
    pub timestamp_unix_secs: u64,

    /// Original file path before moving.
    pub source: PathBuf,

    /// New file path after moving.
    pub destination: PathBuf,

    /// BLAKE3 digest of the moved file.
    pub hash: String,

    /// Name of the matching rule (or `"duplicate"` when moved to `duplicates_dir`).
    pub rule_name: String,
}

/// Result of undoing a single recorded move operation.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoRecord {
    /// The original journal entry that was undone.
    pub entry: JournalEntry,

    /// Actual path where the file was restored.
    pub restored_to: PathBuf,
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

#[allow(dead_code)]
fn restore_entry(entry: &JournalEntry) -> Result<PathBuf> {
    let meta = fs::metadata(&entry.destination).map_err(|err| {
        SortifyError::Journal(format!(
            "cannot undo: destination '{}' is not accessible: {err}",
            entry.destination.display()
        ))
    })?;
    if !meta.is_file() {
        return Err(SortifyError::Journal(format!(
            "cannot undo: destination '{}' is not a regular file",
            entry.destination.display()
        )));
    }

    let parent_dir = match entry.source.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let file_name = entry.source.file_name().ok_or_else(|| {
        SortifyError::Journal(format!(
            "cannot undo: source '{}' has no file name",
            entry.source.display()
        ))
    })?;

    fs::create_dir_all(parent_dir)?;
    let target = resolve_unique_path(parent_dir, file_name);

    match fs::rename(&entry.destination, &target) {
        Ok(()) => Ok(target),
        Err(err) if is_cross_device_error(&err) => {
            if let Err(copy_err) = fs::copy(&entry.destination, &target) {
                let _ = fs::remove_file(&target);
                return Err(copy_err.into());
            }
            if let Err(remove_err) = fs::remove_file(&entry.destination) {
                let _ = fs::remove_file(&target);
                return Err(remove_err.into());
            }
            Ok(target)
        }
        Err(err) => Err(err.into()),
    }
}

/// Persistent append-only JSONL operation journal.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Journal {
    path: PathBuf,
}

#[allow(dead_code)]
impl Journal {
    /// Creates a [`Journal`] backed by the JSONL file at `path`.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Returns the path to the journal file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends a [`JournalEntry`] as a single JSON line and flushes it to disk.
    pub fn record(&self, entry: &JournalEntry) -> Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let json_line =
            serde_json::to_string(entry).map_err(|err| SortifyError::Journal(err.to_string()))?;

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;

        writeln!(file, "{json_line}")?;
        file.flush()?;
        Ok(())
    }

    /// Reads all [`JournalEntry`] records from the journal file in order.
    pub fn read_all(&self) -> Result<Vec<JournalEntry>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }

        let file = File::open(&self.path)?;
        let reader = BufReader::new(file);
        let mut entries = Vec::new();

        for (idx, line_result) in reader.lines().enumerate() {
            let line = line_result?;
            if line.trim().is_empty() {
                continue;
            }
            let entry: JournalEntry = serde_json::from_str(&line).map_err(|err| {
                SortifyError::Journal(format!("invalid journal entry at line {}: {err}", idx + 1))
            })?;
            entries.push(entry);
        }

        Ok(entries)
    }

    /// Rewrites the entire journal file atomically via a temporary file in the same directory.
    fn rewrite_entries(&self, entries: &[JournalEntry]) -> Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let tmp_name = match self.path.file_name() {
            Some(name) => {
                let mut tmp = name.to_os_string();
                tmp.push(".tmp");
                tmp
            }
            None => {
                return Err(SortifyError::Journal(
                    "invalid journal file path".to_string(),
                ));
            }
        };
        let tmp_path = self.path.with_file_name(tmp_name);

        {
            let mut tmp_file = File::create(&tmp_path)?;
            for entry in entries {
                let json_line = serde_json::to_string(entry)
                    .map_err(|err| SortifyError::Journal(err.to_string()))?;
                writeln!(tmp_file, "{json_line}")?;
            }
            tmp_file.flush()?;
        }

        fs::rename(&tmp_path, &self.path)?;
        Ok(())
    }

    /// Undoes up to `count` most recent operations in reverse chronological order.
    pub fn undo_last(&self, count: usize) -> Result<Vec<UndoRecord>> {
        if count == 0 {
            return Ok(Vec::new());
        }

        let mut remaining = self.read_all()?;
        if remaining.is_empty() {
            return Ok(Vec::new());
        }

        let to_undo = count.min(remaining.len());
        let mut undone = Vec::with_capacity(to_undo);

        for _ in 0..to_undo {
            let entry = remaining.last().expect("remaining is non-empty");
            match restore_entry(entry) {
                Ok(restored_to) => {
                    let entry = remaining.pop().expect("remaining is non-empty");
                    undone.push(UndoRecord { entry, restored_to });
                }
                Err(err) => {
                    if !undone.is_empty() {
                        self.rewrite_entries(&remaining)?;
                    }
                    return Err(err);
                }
            }
        }

        self.rewrite_entries(&remaining)?;
        Ok(undone)
    }

    /// Undoes the single most recent operation in the journal, if any.
    pub fn undo_latest(&self) -> Result<Option<UndoRecord>> {
        let results = self.undo_last(1)?;
        Ok(results.into_iter().next())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use tempfile::tempdir;

    use super::{Journal, JournalEntry, UndoRecord, current_unix_timestamp};
    use crate::error::SortifyError;
    use crate::executor::{ExecutionOptions, ExecutionOutcome, execute_move};

    #[test]
    fn read_all_returns_empty_when_journal_file_does_not_exist() {
        let dir = tempdir().expect("create tempdir");
        let journal = Journal::new(dir.path().join("missing.jsonl"));

        let entries = journal.read_all().expect("missing journal should be empty");
        assert!(entries.is_empty());
    }

    #[test]
    fn record_creates_parent_dirs_and_persists_entries_in_order() {
        let dir = tempdir().expect("create tempdir");
        let journal_path = dir.path().join("nested/logs/sortify.jsonl");
        let journal = Journal::new(&journal_path);
        assert_eq!(journal.path(), journal_path.as_path());

        let first = JournalEntry {
            timestamp_unix_secs: 1_700_000_001,
            source: PathBuf::from("C:/Inbox/a.pdf"),
            destination: PathBuf::from("C:/Docs/a.pdf"),
            hash: "abc123".to_string(),
            rule_name: "documents".to_string(),
        };
        let second = JournalEntry {
            timestamp_unix_secs: 1_700_000_002,
            source: PathBuf::from("C:/Inbox/b.png"),
            destination: PathBuf::from("C:/Duplicates/b.png"),
            hash: "def456".to_string(),
            rule_name: "duplicate".to_string(),
        };

        journal.record(&first).expect("record first");
        journal.record(&second).expect("record second");

        let loaded = journal.read_all().expect("read_all should succeed");
        assert_eq!(loaded, vec![first, second]);
    }

    #[test]
    fn read_all_ignores_blank_lines() {
        let dir = tempdir().expect("create tempdir");
        let journal_path = dir.path().join("sortify.jsonl");
        let journal = Journal::new(&journal_path);

        let entry = JournalEntry {
            timestamp_unix_secs: 1_700_000_100,
            source: PathBuf::from("D:/in/file.txt"),
            destination: PathBuf::from("D:/out/file.txt"),
            hash: "001122".to_string(),
            rule_name: "docs".to_string(),
        };
        let json_line = serde_json::to_string(&entry).expect("serialize");
        fs::write(&journal_path, format!("\n  \n{json_line}\n\n")).expect("write journal");

        let loaded = journal.read_all().expect("read_all should ignore blanks");
        assert_eq!(loaded, vec![entry]);
    }

    #[test]
    fn read_all_returns_journal_error_on_corrupted_line() {
        let dir = tempdir().expect("create tempdir");
        let journal_path = dir.path().join("corrupt.jsonl");
        let journal = Journal::new(&journal_path);

        fs::write(&journal_path, "{not valid json}\n").expect("write corrupt journal");

        let err = journal.read_all().expect_err("corrupt line must fail");
        assert!(
            matches!(err, SortifyError::Journal(_)),
            "expected SortifyError::Journal, got {err:?}"
        );
    }

    #[test]
    fn current_unix_timestamp_is_positive() {
        assert!(current_unix_timestamp() > 0);
    }

    #[test]
    fn undo_latest_on_missing_or_empty_journal_returns_none() {
        let dir = tempdir().expect("create tempdir");
        let missing_journal = Journal::new(dir.path().join("missing.jsonl"));
        assert_eq!(
            missing_journal
                .undo_latest()
                .expect("missing journal should return None"),
            None
        );

        let empty_journal_path = dir.path().join("empty.jsonl");
        fs::write(&empty_journal_path, "").expect("write empty journal");
        let empty_journal = Journal::new(&empty_journal_path);
        assert_eq!(
            empty_journal
                .undo_latest()
                .expect("empty journal should return None"),
            None
        );
    }

    #[test]
    fn undo_latest_restores_moved_file_and_empties_journal() {
        let dir = tempdir().expect("create tempdir");
        let inbox = dir.path().join("inbox");
        let dest = dir.path().join("sorted");
        fs::create_dir_all(&inbox).expect("create inbox");

        let src = inbox.join("report.pdf");
        fs::write(&src, b"important pdf").expect("write source");

        let outcome = execute_move(&src, &dest, &ExecutionOptions::default()).expect("move");
        let ExecutionOutcome::Moved {
            source,
            destination,
            hash,
        } = outcome
        else {
            panic!("expected Moved");
        };

        let journal = Journal::new(dir.path().join("sortify.jsonl"));
        let entry = JournalEntry {
            timestamp_unix_secs: current_unix_timestamp(),
            source: source.clone(),
            destination: destination.clone(),
            hash,
            rule_name: "documents".to_string(),
        };
        journal.record(&entry).expect("record move");

        let undone = journal
            .undo_latest()
            .expect("undo_latest")
            .expect("should undo one entry");
        assert_eq!(
            undone,
            UndoRecord {
                entry,
                restored_to: source.clone(),
            }
        );
        assert!(!destination.exists());
        assert_eq!(fs::read(&source).expect("read restored"), b"important pdf");
        assert!(journal.read_all().expect("read_all").is_empty());
    }

    #[test]
    fn undo_last_restores_multiple_in_reverse_order_and_keeps_earlier_entries() {
        let dir = tempdir().expect("create tempdir");
        let inbox = dir.path().join("inbox");
        let dest = dir.path().join("sorted");
        fs::create_dir_all(&inbox).expect("create inbox");
        let journal = Journal::new(dir.path().join("sortify.jsonl"));

        let mut recorded = Vec::new();
        for name in ["one.txt", "two.txt", "three.txt"] {
            let src = inbox.join(name);
            fs::write(&src, name.as_bytes()).expect("write src");
            let ExecutionOutcome::Moved {
                source,
                destination,
                hash,
            } = execute_move(&src, &dest, &ExecutionOptions::default()).expect("move")
            else {
                panic!("expected Moved");
            };
            let entry = JournalEntry {
                timestamp_unix_secs: current_unix_timestamp(),
                source,
                destination,
                hash,
                rule_name: "docs".to_string(),
            };
            journal.record(&entry).expect("record");
            recorded.push(entry);
        }

        let undone = journal.undo_last(2).expect("undo_last(2)");
        assert_eq!(undone.len(), 2);
        assert_eq!(undone[0].entry, recorded[2]);
        assert_eq!(undone[1].entry, recorded[1]);

        assert!(inbox.join("three.txt").exists());
        assert!(inbox.join("two.txt").exists());
        assert!(!inbox.join("one.txt").exists());
        assert!(dest.join("one.txt").exists());

        let remaining = journal.read_all().expect("read_all");
        assert_eq!(remaining, vec![recorded[0].clone()]);
    }

    #[test]
    fn undo_resolves_collision_when_original_source_is_occupied() {
        let dir = tempdir().expect("create tempdir");
        let inbox = dir.path().join("inbox");
        let dest = dir.path().join("sorted");
        fs::create_dir_all(&inbox).expect("create inbox");
        fs::create_dir_all(&dest).expect("create dest");

        let original_source = inbox.join("notes.txt");
        let moved_dest = dest.join("notes.txt");
        fs::write(&moved_dest, b"old content").expect("write moved_dest");
        fs::write(&original_source, b"new content").expect("write occupying file");

        let journal = Journal::new(dir.path().join("sortify.jsonl"));
        let entry = JournalEntry {
            timestamp_unix_secs: 1_700_000_000,
            source: original_source.clone(),
            destination: moved_dest.clone(),
            hash: "hash".to_string(),
            rule_name: "docs".to_string(),
        };
        journal.record(&entry).expect("record");

        let undone = journal.undo_latest().expect("undo").expect("some");
        assert_eq!(undone.restored_to, inbox.join("notes (1).txt"));
        assert_eq!(fs::read(&original_source).unwrap(), b"new content");
        assert_eq!(fs::read(&undone.restored_to).unwrap(), b"old content");
    }

    #[test]
    fn undo_returns_journal_error_when_destination_missing_and_preserves_entry() {
        let dir = tempdir().expect("create tempdir");
        let journal = Journal::new(dir.path().join("sortify.jsonl"));
        let entry = JournalEntry {
            timestamp_unix_secs: 1_700_000_000,
            source: dir.path().join("inbox/missing.txt"),
            destination: dir.path().join("sorted/missing.txt"),
            hash: "hash".to_string(),
            rule_name: "docs".to_string(),
        };
        journal.record(&entry).expect("record");

        let err = journal
            .undo_latest()
            .expect_err("missing destination must fail");
        assert!(matches!(err, SortifyError::Journal(_)));

        let remaining = journal.read_all().expect("read_all");
        assert_eq!(remaining, vec![entry]);
    }

    #[test]
    fn undo_last_zero_is_noop() {
        let dir = tempdir().expect("create tempdir");
        let journal = Journal::new(dir.path().join("sortify.jsonl"));
        let entry = JournalEntry {
            timestamp_unix_secs: 1_700_000_000,
            source: dir.path().join("inbox/a.txt"),
            destination: dir.path().join("sorted/a.txt"),
            hash: "hash".to_string(),
            rule_name: "docs".to_string(),
        };
        journal.record(&entry).expect("record");

        let undone = journal.undo_last(0).expect("undo_last(0)");
        assert!(undone.is_empty());
        assert_eq!(journal.read_all().expect("read_all"), vec![entry]);
    }
}
