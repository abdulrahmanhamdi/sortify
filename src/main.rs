mod cli;
mod config;
mod dedup;
mod error;
mod executor;
mod journal;
mod matcher;
mod tray;
mod watcher;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use tracing_subscriber::EnvFilter;

use cli::{Cli, Commands};
use config::Config;
use executor::{ExecutionOptions, ExecutionOutcome};
use journal::{Journal, JournalEntry, current_unix_timestamp};
use watcher::DirWatcher;

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    match run_app(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!("{err}");
            ExitCode::FAILURE
        }
    }
}

fn run_app(cli: Cli) -> error::Result<()> {
    match cli.command {
        Commands::Check => {
            let config = Config::from_file(&cli.config)?;
            tracing::info!(
                config = %cli.config.display(),
                watch_dirs = config.watch_dirs.len(),
                rules = config.rules.len(),
                ignore_extensions = config.ignore_extensions.len(),
                "configuration is valid"
            );
            Ok(())
        }
        Commands::Scan { dry_run } => {
            let config = Config::from_file(&cli.config)?;
            let journal = Journal::new(&cli.journal);

            let mut raw_paths: Vec<PathBuf> = Vec::new();
            for dir in &config.watch_dirs {
                if !dir.exists() {
                    tracing::warn!(dir = %dir.display(), "watch directory does not exist, skipping");
                    continue;
                }
                match fs::read_dir(dir) {
                    Ok(entries) => {
                        for entry in entries.flatten() {
                            raw_paths.push(entry.path());
                        }
                    }
                    Err(err) => {
                        tracing::error!(dir = %dir.display(), error = %err, "failed to read directory");
                    }
                }
            }

            let candidates = watcher::filter_candidate_paths(raw_paths, &config.ignore_extensions);
            tracing::info!(
                count = candidates.len(),
                dry_run,
                "scanning candidate files"
            );

            for path in candidates {
                if let Err(err) = process_candidate(&path, &config, &journal, dry_run) {
                    tracing::error!(file = %path.display(), error = %err, "failed to process file");
                }
            }

            Ok(())
        }
        Commands::Run {
            dry_run,
            debounce_ms,
        } => {
            let config = Config::from_file(&cli.config)?;
            let journal = Journal::new(&cli.journal);
            let dir_watcher =
                DirWatcher::start(&config.watch_dirs, Duration::from_millis(debounce_ms))?;

            tracing::info!(
                watch_dirs = config.watch_dirs.len(),
                debounce_ms,
                dry_run,
                "watching directories"
            );

            loop {
                let candidates = dir_watcher
                    .next_candidates(Duration::from_millis(500), &config.ignore_extensions)?;
                for path in candidates {
                    if let Err(err) = process_candidate(&path, &config, &journal, dry_run) {
                        tracing::error!(file = %path.display(), error = %err, "failed to process file");
                    }
                }
            }
        }
        Commands::Undo { count } => {
            let journal = Journal::new(&cli.journal);
            let undone = journal.undo_last(count)?;

            if undone.is_empty() {
                tracing::info!("no operations to undo");
            } else {
                for record in undone {
                    tracing::info!(
                        from = %record.entry.destination.display(),
                        to = %record.restored_to.display(),
                        rule = %record.entry.rule_name,
                        "undid move operation"
                    );
                }
            }

            Ok(())
        }
        Commands::Tray {
            dry_run,
            debounce_ms,
        } => {
            let config = Config::from_file(&cli.config)?;
            let tray_config = tray::TrayRunConfig {
                config,
                journal_path: cli.journal,
                dry_run,
                debounce_ms,
            };
            tray::run_tray(tray_config, process_candidate)
        }
    }
}

fn process_candidate(
    path: &Path,
    config: &Config,
    journal: &Journal,
    dry_run: bool,
) -> error::Result<()> {
    let Some(meta) = watcher::extract_file_metadata(path)? else {
        return Ok(());
    };

    let Some(rule) = matcher::match_file(&meta, config) else {
        tracing::debug!(file = %path.display(), "no matching rule");
        return Ok(());
    };

    let options = ExecutionOptions {
        dry_run,
        duplicates_dir: config.duplicates_dir.clone(),
    };

    let outcome = executor::execute_move(path, &rule.destination, &options)?;
    match outcome {
        ExecutionOutcome::Moved {
            source,
            destination,
            hash,
        } => {
            tracing::info!(
                rule = %rule.name,
                from = %source.display(),
                to = %destination.display(),
                "moved file"
            );
            journal.record(&JournalEntry {
                timestamp_unix_secs: current_unix_timestamp(),
                source,
                destination,
                hash,
                rule_name: rule.name.clone(),
            })?;
        }
        ExecutionOutcome::MovedDuplicate {
            source,
            destination,
            hash,
        } => {
            tracing::info!(
                from = %source.display(),
                to = %destination.display(),
                "moved duplicate file"
            );
            journal.record(&JournalEntry {
                timestamp_unix_secs: current_unix_timestamp(),
                source,
                destination,
                hash,
                rule_name: "duplicate".to_string(),
            })?;
        }
        ExecutionOutcome::SkippedDuplicate {
            source,
            existing,
            hash: _,
        } => {
            tracing::info!(
                source = %source.display(),
                existing = %existing.display(),
                "skipped duplicate file"
            );
        }
        ExecutionOutcome::WouldMove {
            source,
            destination,
            hash: _,
        } => {
            tracing::info!(
                rule = %rule.name,
                from = %source.display(),
                to = %destination.display(),
                "[dry-run] would move file"
            );
        }
        ExecutionOutcome::WouldMoveDuplicate {
            source,
            destination,
            hash: _,
        } => {
            tracing::info!(
                from = %source.display(),
                to = %destination.display(),
                "[dry-run] would move duplicate file"
            );
        }
    }

    Ok(())
}
