//! Secrets (passwords, passphrases) in memory only.
//!
//! [`Secret`] overwrites its content on drop ([`zeroize`]), never shows it in
//! `Debug` and cannot be serialized, so it ends up neither in
//! logs nor in files or responses to the UI.

use serde::{Deserialize, Deserializer};
use zeroize::Zeroizing;

/// A secret in memory.
#[derive(Clone, Default)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// Takes the text.
    pub fn new(s: impl Into<String>) -> Self {
        Self(Zeroizing::new(s.into()))
    }

    /// The text (only for passing to SSH or sudo).
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Empty?
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Overwrites the content immediately (not only on drop).
    pub fn wipe(&mut self) {
        self.0 = Zeroizing::new(String::new());
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = Zeroizing::new(String::deserialize(d)?);
        Ok(Self(s))
    }
}

/// Replaces every occurrence of the secrets in `text` with `***`.
pub fn redact(text: &str, secrets: &[&Secret]) -> String {
    let mut out = text.to_owned();
    for s in secrets {
        if s.expose().len() >= 3 {
            out = out.replace(s.expose(), "***");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_shows_nothing() {
        let s = Secret::new("hunter2-secret");
        assert_eq!(format!("{s:?}"), "Secret(***)");
        assert!(!format!("{:?}", Some(s.clone())).contains("hunter2"));
    }

    #[test]
    fn wipe_empties() {
        let mut s = Secret::new("abc");
        s.wipe();
        assert!(s.is_empty());
    }

    #[test]
    fn from_json_and_redact() {
        #[derive(serde::Deserialize, Debug)]
        struct Req {
            password: Secret,
        }
        let r: Req = serde_json::from_str(r#"{"password":"p4ssw0rd"}"#).unwrap();
        assert_eq!(r.password.expose(), "p4ssw0rd");
        assert!(!format!("{r:?}").contains("p4ssw0rd"));
        assert_eq!(
            redact("sudo: p4ssw0rd wrong", &[&r.password]),
            "sudo: *** wrong"
        );
    }
}
