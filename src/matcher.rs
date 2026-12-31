//! Matching files against configured classification rules.

use crate::config::{Config, Rule};

/// Metadata about a file used for pure rule matching.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMetadata {
    /// File name including extension (e.g. `"invoice_2026.PDF"`).
    pub file_name: String,

    /// File extension without leading dot (e.g. `Some("PDF".to_string())`).
    pub extension: Option<String>,

    /// File size in bytes.
    pub size_bytes: u64,
}

#[allow(dead_code)]
impl FileMetadata {
    /// Creates a new [`FileMetadata`] instance.
    pub fn new(file_name: impl Into<String>, extension: Option<&str>, size_bytes: u64) -> Self {
        Self {
            file_name: file_name.into(),
            extension: extension.map(ToString::to_string),
            size_bytes,
        }
    }
}

#[allow(dead_code)]
fn normalize_ext(ext: &str) -> &str {
    ext.trim().trim_start_matches('.')
}

/// Returns `true` if `meta.extension` matches any extension in `ignore_extensions`
/// (case-insensitive, ignoring any leading `.`).
#[allow(dead_code)]
pub fn is_ignored_extension(meta: &FileMetadata, ignore_extensions: &[String]) -> bool {
    let Some(file_ext) = meta.extension.as_deref() else {
        return false;
    };
    let normalized_file_ext = normalize_ext(file_ext);
    if normalized_file_ext.is_empty() {
        return false;
    }

    ignore_extensions
        .iter()
        .any(|ignored| normalized_file_ext.eq_ignore_ascii_case(normalize_ext(ignored)))
}

/// Returns `true` if `meta` satisfies all specified conditions in `rule` (AND logic).
#[allow(dead_code)]
pub fn rule_matches(rule: &Rule, meta: &FileMetadata) -> bool {
    if !rule.extensions.is_empty() {
        let Some(file_ext) = meta.extension.as_deref() else {
            return false;
        };
        let normalized_file_ext = normalize_ext(file_ext);
        let ext_matches = rule
            .extensions
            .iter()
            .any(|ext| normalized_file_ext.eq_ignore_ascii_case(normalize_ext(ext)));
        if !ext_matches {
            return false;
        }
    }

    if !rule.keywords.is_empty() {
        let lower_name = meta.file_name.to_lowercase();
        let kw_matches = rule
            .keywords
            .iter()
            .any(|kw| lower_name.contains(&kw.to_lowercase()));
        if !kw_matches {
            return false;
        }
    }

    if let Some(min) = rule.min_size_bytes
        && meta.size_bytes < min
    {
        return false;
    }

    if let Some(max) = rule.max_size_bytes
        && meta.size_bytes > max
    {
        return false;
    }

    true
}

/// Finds the first matching rule in `config.rules` for `meta`, or `None` if ignored or unmatched.
#[allow(dead_code)]
pub fn match_file<'a>(meta: &FileMetadata, config: &'a Config) -> Option<&'a Rule> {
    if is_ignored_extension(meta, &config.ignore_extensions) {
        return None;
    }

    config.rules.iter().find(|rule| rule_matches(rule, meta))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{FileMetadata, is_ignored_extension, match_file, rule_matches};
    use crate::config::{Config, Rule};

    fn make_rule(
        name: &str,
        extensions: &[&str],
        keywords: &[&str],
        min_size_bytes: Option<u64>,
        max_size_bytes: Option<u64>,
    ) -> Rule {
        Rule {
            name: name.to_string(),
            destination: PathBuf::from(format!("D:/Sorted/{name}")),
            extensions: extensions.iter().map(|s| (*s).to_string()).collect(),
            keywords: keywords.iter().map(|s| (*s).to_string()).collect(),
            min_size_bytes,
            max_size_bytes,
        }
    }

    fn make_config(ignore_extensions: &[&str], rules: Vec<Rule>) -> Config {
        Config {
            watch_dirs: vec![PathBuf::from("D:/Inbox")],
            ignore_extensions: ignore_extensions.iter().map(|s| (*s).to_string()).collect(),
            duplicates_dir: None,
            rules,
        }
    }

    #[test]
    fn ignores_configured_extensions_even_when_rule_matches() {
        let rule = make_rule("temp-like", &["crdownload", "part"], &[], None, None);
        let config = make_config(&["tmp", ".part", "crdownload"], vec![rule]);

        let crdownload = FileMetadata::new("setup.crdownload", Some("crdownload"), 1024);
        let part_upper = FileMetadata::new("archive.PART", Some("PART"), 2048);

        assert!(is_ignored_extension(&crdownload, &config.ignore_extensions));
        assert!(is_ignored_extension(&part_upper, &config.ignore_extensions));
        assert_eq!(match_file(&crdownload, &config), None);
        assert_eq!(match_file(&part_upper, &config), None);
    }

    #[test]
    fn matches_extensions_case_insensitively() {
        let rule = make_rule("docs", &["pdf", "docx"], &[], None, None);
        let config = make_config(&["tmp"], vec![rule]);

        let meta = FileMetadata::new("invoice_2026.PDF", Some("PDF"), 4096);
        let matched = match_file(&meta, &config).expect("PDF should match pdf");
        assert_eq!(matched.name, "docs");
    }

    #[test]
    fn matches_keywords_case_insensitively() {
        let rule = make_rule("invoices", &[], &["invoice", "receipt"], None, None);
        let config = make_config(&["tmp"], vec![rule]);

        let meta = FileMetadata::new("ACME_Invoice_2026.pdf", Some("pdf"), 1500);
        let matched = match_file(&meta, &config).expect("Invoice should match invoice");
        assert_eq!(matched.name, "invoices");
    }

    #[test]
    fn matches_size_boundaries_inclusively() {
        let rule = make_rule("medium-files", &[], &[], Some(100), Some(200));

        assert!(!rule_matches(
            &rule,
            &FileMetadata::new("too_small.bin", Some("bin"), 99)
        ));
        assert!(rule_matches(
            &rule,
            &FileMetadata::new("exact_min.bin", Some("bin"), 100)
        ));
        assert!(rule_matches(
            &rule,
            &FileMetadata::new("exact_max.bin", Some("bin"), 200)
        ));
        assert!(!rule_matches(
            &rule,
            &FileMetadata::new("too_large.bin", Some("bin"), 201)
        ));
    }

    #[test]
    fn applies_and_logic_across_all_specified_conditions() {
        let rule = make_rule("strict", &["pdf"], &["contract"], Some(100), Some(1000));

        let all_match = FileMetadata::new("Client_Contract.PDF", Some("PDF"), 500);
        assert!(rule_matches(&rule, &all_match));

        let wrong_ext = FileMetadata::new("Client_Contract.txt", Some("txt"), 500);
        assert!(!rule_matches(&rule, &wrong_ext));

        let wrong_kw = FileMetadata::new("Client_Report.pdf", Some("pdf"), 500);
        assert!(!rule_matches(&rule, &wrong_kw));

        let wrong_size = FileMetadata::new("Client_Contract.pdf", Some("pdf"), 50);
        assert!(!rule_matches(&rule, &wrong_size));
    }

    #[test]
    fn returns_first_matching_rule_by_priority_order() {
        let first = make_rule("first-priority", &["pdf"], &["invoice"], None, None);
        let second = make_rule("second-fallback", &["pdf"], &[], None, None);
        let config = make_config(&["tmp"], vec![first, second]);

        let meta = FileMetadata::new("invoice_01.pdf", Some("pdf"), 1200);
        let matched = match_file(&meta, &config).expect("should match first rule");
        assert_eq!(matched.name, "first-priority");
    }

    #[test]
    fn returns_none_when_no_rule_matches_or_extension_missing() {
        let rule = make_rule("images", &["png", "jpg"], &[], None, None);
        let config = make_config(&["tmp"], vec![rule]);

        let no_ext = FileMetadata::new("README", None, 512);
        let other_ext = FileMetadata::new("notes.txt", Some("txt"), 512);

        assert_eq!(match_file(&no_ext, &config), None);
        assert_eq!(match_file(&other_ext, &config), None);
    }
}
