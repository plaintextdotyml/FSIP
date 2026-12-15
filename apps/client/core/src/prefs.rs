//! UI settings (persistent in the database) and custom colors per server.

use fsip_protocol::ServerId;
use serde::{Deserialize, Serialize};

use crate::core::ClientCore;
use crate::error::Result;
use crate::net::Transport;

const UI_KEY: &str = "ui";

fn color_key(id: &ServerId) -> String {
    format!("server.color.{id}")
}

/// UI color scheme.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Like the system (`prefers-color-scheme`).
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// UI settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    /// Sidebar collapsed (only icons and server color dots).
    pub sidebar_collapsed: bool,
    /// Color scheme (system, light, dark).
    pub theme: Theme,
    /// Main switch "Background activity" (Settings → Privacy, server guide §3).
    pub background_activity: bool,
    /// Show providers' label images (server guide §4; the policy can turn this off).
    pub rating_badges: bool,
    /// Own country (ISO 3166-1 alpha-2) for markets, age ratings and country profile;
    /// `None` = from the system language (change 2027-01-F, no IP geolocation).
    pub country: Option<String>,
    /// Subdivision per ISO 3166-2 (`US-CA`, `CA-QC`) for countries whose profile
    /// requires it (tax, California license notice; change 2027-01-I).
    pub region: Option<String>,
    /// "Always apply country rules": apply the own country's profile even if
    /// the store does not declare it (spec §4.1.3 c).
    pub apply_country_rules: bool,
    /// Language for store texts (`strings`, language objects), e.g. `en`; `None` =
    /// system languages. Fallback chain afterwards as in spec §13.10 (`default` → `en` → first).
    pub content_language: Option<String>,
    /// "Use store designs" (`look@1`): on, colors only, off.
    pub store_designs: StoreDesigns,
    /// "Store fonts": fonts from the stores' looks.
    pub store_fonts: bool,
    /// "Motion in stores": full (follows the system), reduced, off.
    pub store_motion: StoreMotion,
    /// "Play videos in stores".
    pub store_videos: bool,
    /// Settings → Privacy → "Hide account names": "Signed in" instead of the name
    /// (account chip, popover; e.g. for screen sharing).
    pub hide_account_names: bool,
    /// Settings → Privacy → "Show ratings": `on` (default), `read_only`, `off`
    /// (`feedback@1`; the stricter of policy and setting applies).
    pub feedback: FeedbackPref,
    /// "Hide this user" per store: pseudonymous author IDs (`feedback@1`), local only.
    pub muted_authors: std::collections::BTreeMap<String, Vec<String>>,
}

/// Setting "Show ratings" (`ui.feedback`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackPref {
    /// Load nothing, show nothing.
    Off,
    /// Read only.
    ReadOnly,
    /// Read and rate.
    #[default]
    On,
}

/// Setting "Use store designs".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreDesigns {
    /// Show store designs.
    #[default]
    On,
    /// Only accent color, scheme and logo.
    Colors,
    /// Neutral graphite.
    Off,
}

/// Setting "Motion in stores".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreMotion {
    /// Full (follows the system's `prefers-reduced-motion`).
    #[default]
    Full,
    /// Short cross-fades only.
    Reduced,
    /// No motion.
    Off,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            sidebar_collapsed: false,
            theme: Theme::System,
            background_activity: true,
            rating_badges: true,
            country: None,
            region: None,
            apply_country_rules: false,
            content_language: None,
            store_designs: StoreDesigns::On,
            store_fonts: true,
            store_motion: StoreMotion::Full,
            store_videos: true,
            hide_account_names: false,
            feedback: FeedbackPref::On,
            muted_authors: std::collections::BTreeMap::new(),
        }
    }
}

/// Settings per server (decision 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerPrefs {
    /// Background updates (default on). Off: the server is "dormant", updates only on
    /// entering or on request.
    pub background_updates: bool,
    /// The one-time notice about background polling has been shown.
    pub background_notice_shown: bool,
    /// Last background poll (Unix seconds).
    pub last_background_check: Option<i64>,
    /// Last background renewal of the entitlement head.
    pub last_entitlement_refresh: Option<i64>,
    /// Last "Sign-in expired" notification (at most every 7 days).
    pub last_expired_notice: Option<i64>,
    /// "Use this store's design" (store menu).
    pub design: bool,
    /// Motion of this store paused (button in the frame bar, WCAG 2.2.2).
    pub motion_paused: bool,
}

impl Default for ServerPrefs {
    fn default() -> Self {
        Self {
            background_updates: true,
            background_notice_shown: false,
            last_background_check: None,
            last_entitlement_refresh: None,
            last_expired_notice: None,
            design: true,
            motion_paused: false,
        }
    }
}

fn server_prefs_key(id: &ServerId) -> String {
    format!("server.prefs.{id}")
}

impl<T: Transport> ClientCore<T> {
    /// UI settings (defaults if never saved).
    pub fn ui_prefs(&self) -> Result<UiPrefs> {
        Ok(self.db.setting(UI_KEY)?.unwrap_or_default())
    }

    /// Saves the UI settings. A country must be two uppercase letters.
    pub fn set_ui_prefs(&self, prefs: &UiPrefs) -> Result<()> {
        let mut p = prefs.clone();
        p.country = p
            .country
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| fsip_protocol::markets::is_country(c));
        p.region = p
            .region
            .map(|r| r.trim().to_ascii_uppercase())
            .filter(|r| {
                r.split_once('-').is_some_and(|(c, s)| {
                    fsip_protocol::markets::is_country(c)
                        && (1..=3).contains(&s.len())
                        && s.bytes().all(|b| b.is_ascii_alphanumeric())
                })
            })
            .filter(|r| p.country.as_deref().is_none_or(|c| r.starts_with(c)));
        p.content_language = p
            .content_language
            .map(|l| l.trim().to_ascii_lowercase())
            .filter(|l| valid_language(l));
        self.db.put_setting(UI_KEY, &p)
    }

    /// User's country: the policy's setting, otherwise the own choice in the settings,
    /// otherwise from the system language (no IP geolocation).
    pub fn country(&self) -> String {
        if let Some(c) = self
            .policy
            .legal
            .country
            .as_deref()
            .filter(|c| fsip_protocol::markets::is_country(c))
        {
            return c.to_owned();
        }
        self.ui_prefs()
            .ok()
            .and_then(|u| u.country)
            .unwrap_or_else(|| self.cfg.country.clone())
    }

    /// User's subdivision (`US-CA`), if set and matching the country.
    pub fn region(&self) -> Option<String> {
        let c = self.country();
        self.ui_prefs()
            .ok()
            .and_then(|u| u.region)
            .filter(|r| r.starts_with(&format!("{c}-")))
    }

    /// Languages for store texts: own choice first, then the system languages.
    pub fn languages(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(l) = self.ui_prefs().ok().and_then(|u| u.content_language) {
            out.push(l);
        }
        for l in &self.cfg.languages {
            if !out.iter().any(|x| x.eq_ignore_ascii_case(l)) {
                out.push(l.clone());
            }
        }
        out
    }

    /// Settings of a server.
    pub fn server_prefs(&self, id: &ServerId) -> ServerPrefs {
        self.db
            .setting(&server_prefs_key(id))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// Saves the settings of a server.
    pub fn put_server_prefs(&self, id: &ServerId, p: &ServerPrefs) -> Result<()> {
        self.db.put_setting(&server_prefs_key(id), p)
    }

    /// Turn background updates per server on or off.
    pub fn set_background_updates(&self, id: &ServerId, on: bool) -> Result<()> {
        self.record(id)?;
        let mut p = self.server_prefs(id);
        p.background_updates = on;
        self.put_server_prefs(id, &p)
    }

    /// May the server be asked in the background? Main switch, per-server
    /// switch and policy (`updates.background_servers`).
    pub fn background_updates_on(&self, id: &ServerId) -> bool {
        let global = self
            .ui_prefs()
            .map(|u| u.background_activity)
            .unwrap_or(true);
        if !global || !self.server_prefs(id).background_updates {
            return false;
        }
        match self.policy.updates.background_servers {
            fsip_policy::BackgroundServers::None => false,
            fsip_policy::BackgroundServers::ManagedOnly => self
                .load_server(id)
                .ok()
                .flatten()
                .is_some_and(|r| self.policy.is_managed(&r.origin)),
            fsip_policy::BackgroundServers::Installed => true,
        }
    }

    /// Custom color of a server (`None`: the server's suggestion or automatic).
    pub fn server_color(&self, id: &ServerId) -> Result<Option<String>> {
        self.db.setting(&color_key(id))
    }

    /// Sets or deletes the custom color of a server. Only `#rrggbb`.
    pub fn set_server_color(&self, id: &ServerId, color: Option<&str>) -> Result<()> {
        self.record(id)?;
        match color {
            Some(c) => self
                .db
                .put_setting(&color_key(id), &crate::color::normalize(c)?),
            None => self.db.delete_setting(&color_key(id)),
        }
    }
}

/// Language tag per BCP 47 in simple form (`en`, `de-AT`, `zh-Hant`).
fn valid_language(l: &str) -> bool {
    !l.is_empty()
        && l.len() <= 35
        && l.split('-')
            .all(|p| !p.is_empty() && p.len() <= 8 && p.chars().all(|c| c.is_ascii_alphanumeric()))
        && l.split('-')
            .next()
            .is_some_and(|p| (2..=3).contains(&p.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_scheme_old_and_unknown() {
        // Older settings without `theme` → system.
        let old: UiPrefs = serde_json::from_str(r#"{"sidebar_collapsed": true}"#).unwrap();
        assert_eq!(old.theme, Theme::System);
        assert!(old.sidebar_collapsed);
        let dark: UiPrefs = serde_json::from_str(r#"{"theme": "dark"}"#).unwrap();
        assert_eq!(dark.theme, Theme::Dark);
        // Only the three known values.
        assert!(serde_json::from_str::<UiPrefs>(r#"{"theme": "lila"}"#).is_err());
    }
}
