//! Language and country from the system's language settings.
//!
//! The Tauri layer reads the system languages (`sys-locale`: macOS and Windows via
//! the system APIs, Linux via `LC_ALL`/`LANG`) and passes them in here.
//! On macOS, apps started from Finder have no `LANG`; the client used to fall back
//! to German then. Without any value, English now applies.

/// Languages (BCP 47, with fallback without region) and country from system values like
/// `de_DE.UTF-8`, `en-US` or `de-Latn-AT`. Empty or unusable values are
/// skipped; without a usable value: `["en"]` and `fallback_country`.
pub fn from_tags(tags: &[String], fallback_country: &str) -> (Vec<String>, String) {
    let mut langs: Vec<String> = Vec::new();
    let mut country: Option<String> = None;
    for raw in tags {
        let tag = raw
            .split(['.', '@'])
            .next()
            .unwrap_or_default()
            .replace('_', "-");
        if tag.is_empty() || tag == "C" || tag == "POSIX" {
            continue;
        }
        let parts: Vec<&str> = tag.split('-').collect();
        let lang = parts
            .first()
            .map(|l| l.to_ascii_lowercase())
            .unwrap_or_default();
        if !(2..=3).contains(&lang.len()) || !lang.chars().all(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        if country.is_none() {
            country = parts
                .iter()
                .skip(1)
                .find(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic()))
                .map(|c| c.to_ascii_uppercase());
        }
        for t in [tag.clone(), lang] {
            if !langs.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                langs.push(t);
            }
        }
    }
    if langs.is_empty() {
        langs.push("en".into());
    }
    (
        langs,
        country.unwrap_or_else(|| fallback_country.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: &[&str]) -> Vec<String> {
        x.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn tags() {
        assert_eq!(
            from_tags(&v(&["de_DE.UTF-8"]), "DE"),
            (v(&["de-DE", "de"]), "DE".into())
        );
        assert_eq!(
            from_tags(&v(&["en-US", "de-DE"]), "DE"),
            (v(&["en-US", "en", "de-DE", "de"]), "US".into())
        );
        // No LANG (macOS from Finder): English, not German.
        assert_eq!(from_tags(&[], "DE"), (v(&["en"]), "DE".into()));
        assert_eq!(from_tags(&v(&["C", ""]), "DE"), (v(&["en"]), "DE".into()));
        assert_eq!(from_tags(&v(&["de-Latn-AT"]), "DE").1, "AT");
    }
}
