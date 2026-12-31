//! Command-line interface (CLI) commands and argument parsing.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// Top-level CLI arguments for `sortify`.
#[allow(dead_code)]
#[derive(Parser, Debug, Clone, PartialEq, Eq)]
#[command(name = "sortify", version, about = "Smart background file organizer")]
pub struct Cli {
    /// Path to the TOML rules configuration file.
    #[arg(short, long, global = true, default_value = "rules.toml")]
    pub config: PathBuf,

    /// Path to the JSONL operation journal file.
    #[arg(short, long, global = true, default_value = "sortify-journal.jsonl")]
    pub journal: PathBuf,

    /// Subcommand to execute.
    #[command(subcommand)]
    pub command: Commands,
}

/// Supported `sortify` subcommands.
#[allow(dead_code)]
#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
pub enum Commands {
    /// Watch target directories continuously and organize new files in real time.
    Run {
        /// Simulate operations without moving files or writing to the journal.
        #[arg(long)]
        dry_run: bool,

        /// Debounce duration in milliseconds while waiting for files to settle.
        #[arg(long, default_value_t = 500)]
        debounce_ms: u64,
    },

    /// Organize existing files in watched directories once and exit.
    Scan {
        /// Simulate operations without moving files or writing to the journal.
        #[arg(long)]
        dry_run: bool,
    },

    /// Undo the most recent move operation(s) recorded in the journal.
    Undo {
        /// Number of recent operations to undo.
        #[arg(short = 'n', long, default_value_t = 1)]
        count: usize,
    },

    /// Validate the `rules.toml` configuration file and exit.
    Check,

    /// Run in the system tray with background directory watching.
    Tray {
        /// Simulate operations without moving files or writing to the journal.
        #[arg(long)]
        dry_run: bool,

        /// Debounce duration in milliseconds while waiting for files to settle.
        #[arg(long, default_value_t = 500)]
        debounce_ms: u64,
    },
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clap::Parser;

    use super::{Cli, Commands};

    #[test]
    fn parses_run_with_defaults() {
        let cli = Cli::try_parse_from(["sortify", "run"]).expect("parse run");
        assert_eq!(cli.config, PathBuf::from("rules.toml"));
        assert_eq!(cli.journal, PathBuf::from("sortify-journal.jsonl"));
        assert_eq!(
            cli.command,
            Commands::Run {
                dry_run: false,
                debounce_ms: 500,
            }
        );
    }

    #[test]
    fn parses_run_with_custom_flags() {
        let cli = Cli::try_parse_from([
            "sortify",
            "run",
            "--dry-run",
            "--debounce-ms",
            "1000",
            "--config",
            "custom.toml",
        ])
        .expect("parse run with flags");

        assert_eq!(cli.config, PathBuf::from("custom.toml"));
        assert_eq!(
            cli.command,
            Commands::Run {
                dry_run: true,
                debounce_ms: 1000,
            }
        );
    }

    #[test]
    fn parses_scan_with_dry_run() {
        let cli = Cli::try_parse_from(["sortify", "scan", "--dry-run"]).expect("parse scan");
        assert_eq!(cli.command, Commands::Scan { dry_run: true });
    }

    #[test]
    fn parses_undo_default_and_custom_counts() {
        let default_undo = Cli::try_parse_from(["sortify", "undo"]).expect("parse undo default");
        assert_eq!(default_undo.command, Commands::Undo { count: 1 });

        let long_count =
            Cli::try_parse_from(["sortify", "undo", "--count", "3"]).expect("parse --count");
        assert_eq!(long_count.command, Commands::Undo { count: 3 });

        let short_count = Cli::try_parse_from(["sortify", "undo", "-n", "5"]).expect("parse -n");
        assert_eq!(short_count.command, Commands::Undo { count: 5 });
    }

    #[test]
    fn parses_check_with_custom_config() {
        let cli = Cli::try_parse_from(["sortify", "check", "--config", "my_rules.toml"])
            .expect("parse check");
        assert_eq!(cli.config, PathBuf::from("my_rules.toml"));
        assert_eq!(cli.command, Commands::Check);
    }

    #[test]
    fn rejects_unknown_or_missing_subcommand() {
        assert!(Cli::try_parse_from(["sortify"]).is_err());
        assert!(Cli::try_parse_from(["sortify", "unknown"]).is_err());
    }

    #[test]
    fn parses_tray_with_defaults() {
        let cli = Cli::try_parse_from(["sortify", "tray"]).expect("parse tray defaults");
        assert_eq!(cli.config, PathBuf::from("rules.toml"));
        assert_eq!(cli.journal, PathBuf::from("sortify-journal.jsonl"));
        assert_eq!(
            cli.command,
            Commands::Tray {
                dry_run: false,
                debounce_ms: 500,
            }
        );
    }

    #[test]
    fn parses_tray_with_custom_flags() {
        let cli = Cli::try_parse_from([
            "sortify",
            "tray",
            "--dry-run",
            "--debounce-ms",
            "1200",
            "--config",
            "custom.toml",
            "--journal",
            "custom.jsonl",
        ])
        .expect("parse tray custom flags");

        assert_eq!(cli.config, PathBuf::from("custom.toml"));
        assert_eq!(cli.journal, PathBuf::from("custom.jsonl"));
        assert_eq!(
            cli.command,
            Commands::Tray {
                dry_run: true,
                debounce_ms: 1200,
            }
        );
    }
}
