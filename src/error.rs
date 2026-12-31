//! Unified error types for `sortify`.

use thiserror::Error;

/// Unified error type for all `sortify` operations.
#[allow(dead_code)]
#[derive(Debug, Error)]
pub enum SortifyError {
    /// Underlying filesystem or I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Configuration loading or validation failure.
    #[error("configuration error: {0}")]
    Config(String),

    /// Invalid or malformed classification rule.
    #[error("invalid rule: {0}")]
    InvalidRule(String),

    /// Operation journal or undo failure.
    #[error("journal error: {0}")]
    Journal(String),

    /// General uncategorized error.
    #[error("{0}")]
    Other(String),
}

/// Convenient `Result` alias using [`SortifyError`].
#[allow(dead_code)]
pub type Result<T> = std::result::Result<T, SortifyError>;

#[cfg(test)]
mod tests {
    use super::SortifyError;

    #[test]
    fn display_formats_variants_clearly() {
        let cfg_err = SortifyError::Config("missing watch directory".to_string());
        assert_eq!(
            cfg_err.to_string(),
            "configuration error: missing watch directory"
        );

        let rule_err = SortifyError::InvalidRule("empty extension list".to_string());
        assert_eq!(rule_err.to_string(), "invalid rule: empty extension list");

        let journal_err = SortifyError::Journal("corrupted entry".to_string());
        assert_eq!(journal_err.to_string(), "journal error: corrupted entry");

        let io_err = SortifyError::from(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "file missing",
        ));
        assert_eq!(io_err.to_string(), "I/O error: file missing");
    }
}
