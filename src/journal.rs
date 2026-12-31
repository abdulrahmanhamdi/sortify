//! Operation journaling and undo support.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{Result, SortifyError};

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
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use tempfile::tempdir;

    use super::{Journal, JournalEntry, current_unix_timestamp};
    use crate::error::SortifyError;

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
}
