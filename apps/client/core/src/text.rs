//! Resolving texts (spec §6, spec §13): language object, `t:` keys via `strings`, fallback chain.

use fsip_protocol::content::Strings;
use fsip_protocol::text::fallback_chain;
use fsip_protocol::{LocalizedText, ServerId};

use crate::core::ClientCore;
use crate::error::Result;
use crate::net::Transport;

/// Resolves texts for the configured languages.
#[derive(Debug, Clone, Default)]
pub struct Localizer {
    langs: Vec<String>,
    tables: Vec<Strings>,
}

impl Localizer {
    /// Without translation tables.
    pub fn new(langs: &[String]) -> Self {
        Self {
            langs: langs.to_vec(),
            tables: Vec::new(),
        }
    }

    /// With tables in fallback chain order.
    pub fn with_tables(mut self, tables: Vec<Strings>) -> Self {
        self.tables = tables;
        self
    }

    /// Resolve a text; if a key is missing, it appears without `t:` (never empty).
    pub fn text(&self, t: &LocalizedText) -> String {
        let langs: Vec<&str> = self.langs.iter().map(String::as_str).collect();
        let tables: Vec<&Strings> = self.tables.iter().collect();
        match fsip_protocol::content::resolve_text(t, &tables, &langs) {
            Some(s) => s.to_owned(),
            None => t.string_key().unwrap_or_default().to_owned(),
        }
    }

    /// Optional text.
    pub fn opt(&self, t: Option<&LocalizedText>) -> Option<String> {
        t.map(|t| self.text(t))
    }
}

/// Languages of the fallback chain (`de-AT → de → default → en`).
pub fn table_languages(langs: &[String]) -> Vec<String> {
    let refs: Vec<&str> = langs.iter().map(String::as_str).collect();
    let mut out = fallback_chain(&refs);
    for extra in ["default", "en"] {
        if !out.iter().any(|l| l.eq_ignore_ascii_case(extra)) {
            out.push(extra.to_owned());
        }
    }
    out
}

impl<T: Transport> ClientCore<T> {
    /// Localizer with the server's translation tables.
    pub(crate) async fn localizer(&self, id: &ServerId) -> Result<Localizer> {
        let mut ctx = self.ctx(id)?;
        let mut tables = Vec::new();
        for lang in table_languages(&self.languages()) {
            let name = fsip_protocol::snapshot::names::strings(&lang);
            if let Some(t) = ctx.target::<Strings, T>(self, &name).await? {
                tables.push(t);
            }
        }
        self.finish(&mut ctx)?;
        Ok(Localizer::new(&self.languages()).with_tables(tables))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_and_texts() {
        let l = Localizer::new(&["de-AT".into()]);
        let t: LocalizedText = serde_json::from_str(r#"{"de":"Hallo","en":"Hi"}"#).unwrap();
        assert_eq!(l.text(&t), "Hallo");
        assert_eq!(l.text(&"t:missing".into()), "missing");
        assert_eq!(
            table_languages(&["de-AT".into()]),
            vec!["de-AT", "de", "default", "en"]
        );
    }
}
