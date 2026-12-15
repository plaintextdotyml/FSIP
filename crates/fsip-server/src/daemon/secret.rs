//! Secrets from files (Docker/Kubernetes secrets) or given directly.

use std::path::Path;

use zeroize::Zeroizing;

use super::{ConfigError, invalid, read};

/// Value from `file` (takes precedence, surrounding whitespace removed) or `inline`.
/// `Ok(None)` if both are missing; an empty file is an error.
pub fn secret(
    inline: Option<&str>,
    file: Option<&Path>,
) -> Result<Option<Zeroizing<String>>, ConfigError> {
    if let Some(f) = file {
        let raw = Zeroizing::new(read(f)?);
        let text = std::str::from_utf8(&raw)
            .map_err(|_| invalid(format!("{}: not UTF-8", f.display())))?
            .trim();
        if text.is_empty() {
            return Err(invalid(format!("{}: file is empty", f.display())));
        }
        return Ok(Some(Zeroizing::new(text.to_owned())));
    }
    Ok(inline
        .filter(|s| !s.is_empty())
        .map(|s| Zeroizing::new(s.to_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_takes_precedence_and_is_trimmed() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("s");
        std::fs::write(&f, "  secret\n").unwrap();
        assert_eq!(
            secret(Some("x"), Some(&f)).unwrap().unwrap().as_str(),
            "secret"
        );
        assert_eq!(secret(Some("x"), None).unwrap().unwrap().as_str(), "x");
        assert!(secret(None, None).unwrap().is_none());
        std::fs::write(&f, "\n").unwrap();
        assert!(secret(None, Some(&f)).is_err());
        assert!(secret(None, Some(&d.path().join("missing"))).is_err());
    }
}
