//! Reading and parsing the `rules.toml` configuration file.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::{Result, SortifyError};

/// Default file extensions ignored while watching directories (typically incomplete downloads).
#[allow(dead_code)]
fn default_ignore_extensions() -> Vec<String> {
    vec![
        "tmp".to_string(),
        "part".to_string(),
        "crdownload".to_string(),
        "download".to_string(),
    ]
}

/// Top-level `sortify` configuration loaded from `rules.toml`.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Config {
    /// Directories to watch for incoming files.
    pub watch_dirs: Vec<PathBuf>,

    /// File extensions (without leading dot) to ignore during watching.
    #[serde(default = "default_ignore_extensions")]
    pub ignore_extensions: Vec<String>,

    /// Optional directory where detected duplicate files are moved.
    #[serde(default)]
    pub duplicates_dir: Option<PathBuf>,

    /// Ordered list of classification rules (first match wins).
    #[serde(default)]
    pub rules: Vec<Rule>,
}

/// A single file classification rule.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Rule {
    /// Human-readable name for the rule.
    pub name: String,

    /// Destination directory when the rule matches.
    pub destination: PathBuf,

    /// Matching file extensions (e.g. `["pdf", "docx"]`).
    #[serde(default)]
    pub extensions: Vec<String>,

    /// Case-insensitive keywords to match against the file name.
    #[serde(default)]
    pub keywords: Vec<String>,

    /// Optional minimum file size in bytes (inclusive).
    #[serde(default)]
    pub min_size_bytes: Option<u64>,

    /// Optional maximum file size in bytes (inclusive).
    #[serde(default)]
    pub max_size_bytes: Option<u64>,
}

#[allow(dead_code)]
impl Config {
    /// Parses a [`Config`] from a TOML string.
    pub fn from_str_toml(content: &str) -> Result<Self> {
        toml::from_str(content).map_err(|err| SortifyError::Config(err.to_string()))
    }

    /// Reads and parses a [`Config`] from a TOML file on disk.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let content = fs::read_to_string(path.as_ref())?;
        Self::from_str_toml(&content)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Config, Rule, default_ignore_extensions};
    use crate::error::SortifyError;

    #[test]
    fn parses_full_toml_config() {
        let toml_str = r#"
            watch_dirs = ["C:/Users/demo/Downloads", "C:/Users/demo/Desktop"]
            ignore_extensions = ["tmp", "bak"]
            duplicates_dir = "C:/Users/demo/Duplicates"

            [[rules]]
            name = "invoices"
            destination = "C:/Users/demo/Documents/Invoices"
            extensions = ["pdf"]
            keywords = ["invoice", "receipt"]
            min_size_bytes = 1024
            max_size_bytes = 10485760
        "#;

        let config = Config::from_str_toml(toml_str).expect("valid full TOML should parse");

        assert_eq!(
            config.watch_dirs,
            vec![
                PathBuf::from("C:/Users/demo/Downloads"),
                PathBuf::from("C:/Users/demo/Desktop"),
            ]
        );
        assert_eq!(config.ignore_extensions, vec!["tmp", "bak"]);
        assert_eq!(
            config.duplicates_dir,
            Some(PathBuf::from("C:/Users/demo/Duplicates"))
        );
        assert_eq!(
            config.rules,
            vec![Rule {
                name: "invoices".to_string(),
                destination: PathBuf::from("C:/Users/demo/Documents/Invoices"),
                extensions: vec!["pdf".to_string()],
                keywords: vec!["invoice".to_string(), "receipt".to_string()],
                min_size_bytes: Some(1024),
                max_size_bytes: Some(10_485_760),
            }]
        );
    }

    #[test]
    fn applies_defaults_for_minimal_toml_config() {
        let toml_str = r#"
            watch_dirs = ["D:/Inbox"]

            [[rules]]
            name = "catch-all-docs"
            destination = "D:/Docs"
        "#;

        let config = Config::from_str_toml(toml_str).expect("minimal TOML should parse");

        assert_eq!(config.watch_dirs, vec![PathBuf::from("D:/Inbox")]);
        assert_eq!(config.ignore_extensions, default_ignore_extensions());
        assert_eq!(config.duplicates_dir, None);
        assert_eq!(config.rules.len(), 1);
        assert!(config.rules[0].extensions.is_empty());
        assert!(config.rules[0].keywords.is_empty());
        assert_eq!(config.rules[0].min_size_bytes, None);
        assert_eq!(config.rules[0].max_size_bytes, None);
    }

    #[test]
    fn returns_config_error_on_invalid_toml() {
        let invalid_toml = "watch_dirs = [unclosed";
        let err = Config::from_str_toml(invalid_toml).expect_err("invalid TOML should fail");

        assert!(
            matches!(err, SortifyError::Config(_)),
            "expected SortifyError::Config, got {err:?}"
        );
    }

    #[test]
    fn parses_rules_example_toml() {
        let example = include_str!("../rules.example.toml");
        let config = Config::from_str_toml(example).expect("rules.example.toml must be valid");

        assert!(!config.watch_dirs.is_empty());
        assert!(config.rules.len() >= 3);
    }
}
