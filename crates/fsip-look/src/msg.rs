//! Message catalog (7.6): code, kind, path (JSON Pointer), English text, values.
//! Tools show the text or translate via the code; the client uses the
//! codes for diagnostics.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Kind of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Info: correction, substitute, notice; does not block.
    Note,
    /// Warning (tools and server only, judgment checks).
    Warning,
    /// Error: the look (or the file) is rejected.
    Error,
}

/// A message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Stable code, e.g. `look.schema`.
    pub code: String,
    /// Kind.
    pub severity: Severity,
    /// Location in the document (JSON Pointer), empty for the whole document.
    pub path: String,
    /// English text per `ui-copy.md`: what is wrong, what to do.
    pub text: String,
    /// Values for translations.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

impl Message {
    /// New message.
    pub fn new(code: &str, severity: Severity, path: &str, text: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            severity,
            path: path.to_owned(),
            text: text.into(),
            params: BTreeMap::new(),
        }
    }

    /// Error.
    pub fn error(code: &str, path: &str, text: impl Into<String>) -> Self {
        Self::new(code, Severity::Error, path, text)
    }

    /// Info.
    pub fn note(code: &str, path: &str, text: impl Into<String>) -> Self {
        Self::new(code, Severity::Note, path, text)
    }

    /// Warning.
    pub fn warning(code: &str, path: &str, text: impl Into<String>) -> Self {
        Self::new(code, Severity::Warning, path, text)
    }

    /// Adds a value for translations.
    #[must_use]
    pub fn with(mut self, k: &str, v: impl ToString) -> Self {
        self.params.insert(k.to_owned(), v.to_string());
        self
    }

    /// Is it an error?
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// One line for CLI output.
    pub fn line(&self) -> String {
        let kind = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        };
        if self.path.is_empty() {
            format!("{kind} [{}] {}", self.code, self.text)
        } else {
            format!("{kind} [{}] {}: {}", self.code, self.path, self.text)
        }
    }
}

/// All codes of the catalog (for translation tables and tests).
pub const CODES: &[&str] = &[
    "look.json",
    "look.version",
    "look.schema",
    "look.css_like",
    "look.asset.ref",
    "look.asset.missing",
    "look.asset.mismatch",
    "look.asset.format",
    "look.asset.broken",
    "look.asset.limit",
    "look.budget.bytes",
    "look.budget.pixels",
    "look.budget.count",
    "look.budget.layers",
    "look.font.rejected",
    "look.font.disabled",
    "look.video.audio",
    "look.video.format",
    "look.flash",
    "look.flash_blocked",
    "look.contrast_fixed",
    "look.motion.clamped",
    "look.clamped",
    "look.unknown",
    "look.fx.unknown",
    "look.alt_missing",
    "look.variant.expired",
    "look.font.fallback",
    "look.slice",
];

/// Short form: are there errors?
pub fn has_errors(m: &[Message]) -> bool {
    m.iter().any(Message::is_error)
}

/// JSON Pointer: appends a segment (RFC 6901, `~` and `/` escaped).
pub fn join(path: &str, part: &str) -> String {
    format!("{path}/{}", part.replace('~', "~0").replace('/', "~1"))
}
