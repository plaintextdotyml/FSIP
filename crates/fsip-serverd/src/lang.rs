//! Output language: German or English, from `--lang`, `FSIP_LANG`,
//! `LC_ALL`, `LC_MESSAGES` or `LANG`.

/// Language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Lang {
    /// German.
    De,
    /// English.
    En,
}

impl Lang {
    /// From the environment; English if unset.
    pub fn detect() -> Self {
        Self::from_vars(
            ["FSIP_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
                .iter()
                .filter_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())),
        )
    }

    /// The first variable that is set decides.
    pub fn from_vars(mut vars: impl Iterator<Item = String>) -> Self {
        match vars.next() {
            Some(v) if v.to_ascii_lowercase().starts_with("de") => Self::De,
            _ => Self::En,
        }
    }

    /// Text in this language.
    pub fn t<'a>(self, de: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::De => de,
            Self::En => en,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection() {
        assert_eq!(
            Lang::from_vars(["de_DE.UTF-8".to_owned()].into_iter()),
            Lang::De
        );
        assert_eq!(Lang::from_vars(["en_US".to_owned()].into_iter()), Lang::En);
        assert_eq!(Lang::from_vars(std::iter::empty()), Lang::En);
        assert_eq!(Lang::De.t("ja", "yes"), "ja");
    }
}
