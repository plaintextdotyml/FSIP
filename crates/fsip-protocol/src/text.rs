//! Localized texts (spec §6): language object `{"de": "…"}`, direct text or key `t:…`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Prefix for translation keys (spec §6).
pub const STRING_KEY_PREFIX: &str = "t:";

/// Localized text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LocalizedText {
    /// Direct text or translation key `t:…`.
    Plain(String),
    /// Language object: BCP 47 tag → text.
    Map(BTreeMap<String, String>),
}

impl LocalizedText {
    /// No text in any language?
    pub fn is_blank(&self) -> bool {
        match self {
            Self::Plain(s) => s.trim().is_empty(),
            Self::Map(m) => m.values().all(|v| v.trim().is_empty()),
        }
    }

    /// Translation key without `t:`, if the text is one.
    pub fn string_key(&self) -> Option<&str> {
        match self {
            Self::Plain(s) => s.strip_prefix(STRING_KEY_PREFIX),
            Self::Map(_) => None,
        }
    }

    /// Picks the text along the fallback chain (spec §6, `de-AT → de → default`).
    ///
    /// `preferred` are the user's languages in order. Each tag is
    /// shortened step by step (`de-AT` → `de`). Then the key
    /// `default`, then `en` and finally the first entry apply (assumption; the spec names
    /// only "default"). Translation keys (`t:…`) are **not** resolved,
    /// see [`crate::content::Strings`].
    pub fn resolve<'a>(&'a self, preferred: &[&str]) -> Option<&'a str> {
        match self {
            Self::Plain(s) => Some(s.as_str()),
            Self::Map(map) => {
                for tag in fallback_chain(preferred) {
                    if let Some(v) = map
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(&tag))
                        .map(|(_, v)| v)
                    {
                        return Some(v.as_str());
                    }
                }
                map.get("default")
                    .or_else(|| map.get("en"))
                    .or_else(|| map.values().next())
                    .map(String::as_str)
            }
        }
    }
}

impl From<&str> for LocalizedText {
    fn from(s: &str) -> Self {
        Self::Plain(s.to_owned())
    }
}

/// Fallback chain for BCP 47 tags: `["de-AT", "en"]` → `de-AT, de, en`.
pub fn fallback_chain(preferred: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in preferred {
        let mut cur = (*tag).to_owned();
        loop {
            if !out.iter().any(|t| t.eq_ignore_ascii_case(&cur)) {
                out.push(cur.clone());
            }
            match cur.rfind('-') {
                Some(pos) => cur.truncate(pos),
                None => break,
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback() {
        let t: LocalizedText = serde_json::from_str(r#"{"de":"Hallo","en":"Hello"}"#).unwrap();
        assert_eq!(t.resolve(&["de-AT"]), Some("Hallo"));
        assert_eq!(t.resolve(&["fr"]), Some("Hello"));
        let k: LocalizedText = serde_json::from_str(r#""t:cat.lehre""#).unwrap();
        assert_eq!(k.string_key(), Some("cat.lehre"));
        assert_eq!(
            fallback_chain(&["de-Latn-AT"]),
            vec!["de-Latn-AT", "de-Latn", "de"]
        );
    }
}
