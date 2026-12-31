//! Reading and parsing the `rules.toml` configuration file.

use std::collections::HashSet;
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
fn is_blank_path(path: &Path) -> bool {
    path.to_string_lossy().trim().is_empty()
}

#[allow(dead_code)]
impl Config {
    /// Parses a [`Config`] from a TOML string and validates it.
    pub fn from_str_toml(content: &str) -> Result<Self> {
        let config: Self =
            toml::from_str(content).map_err(|err| SortifyError::Config(err.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    /// Reads, parses, and validates a [`Config`] from a TOML file on disk.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let content = fs::read_to_string(path.as_ref())?;
        Self::from_str_toml(&content)
    }

    /// Validates the logical consistency of the configuration and all rules.
    pub fn validate(&self) -> Result<()> {
        if self.watch_dirs.is_empty() {
            return Err(SortifyError::Config(
                "watch_dirs must not be empty".to_string(),
            ));
        }

        for (idx, dir) in self.watch_dirs.iter().enumerate() {
            if is_blank_path(dir) {
                return Err(SortifyError::Config(format!(
                    "watch_dirs[{idx}] must not be empty or whitespace"
                )));
            }
        }

        if let Some(dir) = &self.duplicates_dir
            && is_blank_path(dir)
        {
            return Err(SortifyError::Config(
                "duplicates_dir must not be empty or whitespace".to_string(),
            ));
        }

        if self.rules.is_empty() {
            return Err(SortifyError::Config("rules must not be empty".to_string()));
        }

        let mut seen_names = HashSet::new();
        for (idx, rule) in self.rules.iter().enumerate() {
            let trimmed_name = rule.name.trim();
            if trimmed_name.is_empty() {
                return Err(SortifyError::InvalidRule(format!(
                    "rule #{} must have a non-empty name",
                    idx + 1
                )));
            }

            let label = format!("'{trimmed_name}'");
            if !seen_names.insert(trimmed_name.to_lowercase()) {
                return Err(SortifyError::InvalidRule(format!(
                    "duplicate rule name {label}"
                )));
            }

            if is_blank_path(&rule.destination) {
                return Err(SortifyError::InvalidRule(format!(
                    "rule {label} must have a non-empty destination"
                )));
            }

            let has_condition = !rule.extensions.is_empty()
                || !rule.keywords.is_empty()
                || rule.min_size_bytes.is_some()
                || rule.max_size_bytes.is_some();
            if !has_condition {
                return Err(SortifyError::InvalidRule(format!(
                    "rule {label} must specify at least one matching condition"
                )));
            }

            if let (Some(min), Some(max)) = (rule.min_size_bytes, rule.max_size_bytes)
                && min > max
            {
                return Err(SortifyError::InvalidRule(format!(
                    "rule {label} has min_size_bytes ({min}) greater than max_size_bytes ({max})"
                )));
            }

            for ext in &rule.extensions {
                let trimmed_ext = ext.trim();
                if trimmed_ext.is_empty() {
                    return Err(SortifyError::InvalidRule(format!(
                        "rule {label} contains an empty extension"
                    )));
                }
                if trimmed_ext.starts_with('.') {
                    return Err(SortifyError::InvalidRule(format!(
                        "rule {label} extension '{ext}' must not start with '.'"
                    )));
                }
            }

            for keyword in &rule.keywords {
                if keyword.trim().is_empty() {
                    return Err(SortifyError::InvalidRule(format!(
                        "rule {label} contains an empty keyword"
                    )));
                }
            }
        }

        Ok(())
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
            extensions = ["pdf"]
        "#;

        let config = Config::from_str_toml(toml_str).expect("minimal TOML should parse");

        assert_eq!(config.watch_dirs, vec![PathBuf::from("D:/Inbox")]);
        assert_eq!(config.ignore_extensions, default_ignore_extensions());
        assert_eq!(config.duplicates_dir, None);
        assert_eq!(config.rules.len(), 1);
        assert_eq!(config.rules[0].extensions, vec!["pdf"]);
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
        config
            .validate()
            .expect("rules.example.toml should pass validate()");
    }

    fn base_valid_config() -> Config {
        Config {
            watch_dirs: vec![PathBuf::from("D:/Inbox")],
            ignore_extensions: default_ignore_extensions(),
            duplicates_dir: None,
            rules: vec![Rule {
                name: "docs".to_string(),
                destination: PathBuf::from("D:/Docs"),
                extensions: vec!["pdf".to_string()],
                keywords: vec![],
                min_size_bytes: None,
                max_size_bytes: None,
            }],
        }
    }

    #[test]
    fn validate_rejects_empty_watch_dirs() {
        let mut config = base_valid_config();
        config.watch_dirs.clear();
        let err = config.validate().expect_err("empty watch_dirs must fail");
        assert!(matches!(err, SortifyError::Config(_)));
    }

    #[test]
    fn validate_rejects_empty_rules() {
        let mut config = base_valid_config();
        config.rules.clear();
        let err = config.validate().expect_err("empty rules must fail");
        assert!(matches!(err, SortifyError::Config(_)));
    }

    #[test]
    fn validate_rejects_blank_rule_name_or_destination() {
        let mut no_name = base_valid_config();
        no_name.rules[0].name = "   ".to_string();
        assert!(matches!(
            no_name.validate().expect_err("blank rule name must fail"),
            SortifyError::InvalidRule(_)
        ));

        let mut no_dest = base_valid_config();
        no_dest.rules[0].destination = PathBuf::from("  ");
        assert!(matches!(
            no_dest
                .validate()
                .expect_err("blank rule destination must fail"),
            SortifyError::InvalidRule(_)
        ));
    }

    #[test]
    fn validate_rejects_rule_without_conditions() {
        let mut config = base_valid_config();
        config.rules[0].extensions.clear();
        let err = config
            .validate()
            .expect_err("rule without matching conditions must fail");
        assert!(matches!(err, SortifyError::InvalidRule(_)));
    }

    #[test]
    fn validate_rejects_inverted_size_range() {
        let mut config = base_valid_config();
        config.rules[0].min_size_bytes = Some(500);
        config.rules[0].max_size_bytes = Some(100);
        let err = config
            .validate()
            .expect_err("min_size_bytes > max_size_bytes must fail");
        assert!(matches!(err, SortifyError::InvalidRule(_)));
    }

    #[test]
    fn validate_rejects_empty_or_dotted_extension() {
        let mut empty_ext = base_valid_config();
        empty_ext.rules[0].extensions = vec!["  ".to_string()];
        assert!(matches!(
            empty_ext.validate().expect_err("empty extension must fail"),
            SortifyError::InvalidRule(_)
        ));

        let mut dotted_ext = base_valid_config();
        dotted_ext.rules[0].extensions = vec![".pdf".to_string()];
        assert!(matches!(
            dotted_ext
                .validate()
                .expect_err("dotted extension must fail"),
            SortifyError::InvalidRule(_)
        ));
    }

    #[test]
    fn validate_rejects_case_insensitive_duplicate_rule_names() {
        let mut config = base_valid_config();
        config.rules[0].name = "Documents".to_string();
        config.rules.push(Rule {
            name: "documents".to_string(),
            destination: PathBuf::from("D:/OtherDocs"),
            extensions: vec!["txt".to_string()],
            keywords: vec![],
            min_size_bytes: None,
            max_size_bytes: None,
        });

        let err = config
            .validate()
            .expect_err("case-insensitive duplicate rule names must fail");
        assert!(matches!(err, SortifyError::InvalidRule(_)));
    }
}
