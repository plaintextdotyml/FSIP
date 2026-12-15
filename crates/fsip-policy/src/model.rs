//! Policy model. The spec mentions the policy in many places but defines no
//! format; this model is the reference implementation's proposal
//! (JSON, all fields optional with safe defaults).

use fsip_protocol::limits::DEFAULT_BUNDLE_MAX_AGE_DAYS;
use fsip_protocol::{AuthMethod, ServerId};
use serde::{Deserialize, Serialize};

use crate::zone::Zone;

/// Policy of the operating system or organization (client guide §2.7: takes precedence
/// over anything a server says).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    /// Allowed and managed servers.
    pub servers: ServerRules,
    /// Network.
    pub network: NetworkRules,
    /// Sign-in.
    pub auth: AuthRules,
    /// Installation.
    pub install: InstallRules,
    /// Updates and background operation.
    pub updates: UpdateRules,
    /// Entitlements.
    pub entitlements: EntitlementRules,
    /// Offline bundles.
    pub offline: OfflineRules,
    /// Attestations and auditors.
    pub attestations: AttestationRules,
    /// Sandbox for launched apps (client guide §2).
    pub sandbox: SandboxMode,
    /// User interface.
    pub ui: UiRules,
    /// Country profiles (change 2027-01-I).
    pub legal: LegalRules,
}

/// Country profiles via policy (parents, school, company; change 2027-01-I, 4.1 item 3 b).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LegalRules {
    /// Profiles that always apply, even if the store does not declare them:
    /// country codes (`DE`), `EU` or `*` for the user's country.
    pub apply_profiles: Vec<String>,
    /// Fix the user's country (ISO 3166-1); the user cannot change it.
    pub country: Option<String>,
}

impl LegalRules {
    /// Does the policy require profile `code` for country `country`?
    pub fn requires(&self, code: &str, country: &str) -> bool {
        self.apply_profiles
            .iter()
            .any(|p| p == "*" || p.eq_ignore_ascii_case(code) || p.eq_ignore_ascii_case(country))
    }
}

/// A server registered via policy ("Managed", appendix B1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedServer {
    /// Origin, e.g. `https://apps.company.de`.
    pub origin: String,
    /// Expected server ID (independent source, spec §4).
    pub server_id: Option<ServerId>,
    /// Zone, if different from the automatic classification.
    pub zone: Option<Zone>,
}

/// Rules for servers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerRules {
    /// Managed servers.
    pub managed: Vec<ManagedServer>,
    /// May users add more servers?
    pub allow_user_servers: bool,
    /// Blocked hosts (exact or suffix with a leading dot, e.g. `.example`).
    pub deny_hosts: Vec<String>,
    /// Zones from which servers may be used.
    pub allowed_zones: Vec<Zone>,
    /// Additional internal name suffixes (intranet).
    pub intranet_suffixes: Vec<String>,
    /// Per-device entitlements without an account (`device@1`): `allow` (default) or `deny`.
    pub device_rights: Option<String>,
}

impl ServerRules {
    /// Does the policy forbid per-device entitlements?
    pub fn device_rights_denied(&self) -> bool {
        self.device_rights.as_deref() == Some("deny")
    }
}

impl Default for ServerRules {
    fn default() -> Self {
        Self {
            managed: Vec::new(),
            allow_user_servers: true,
            deny_hosts: Vec::new(),
            allowed_zones: Zone::ALL.to_vec(),
            intranet_suffixes: Vec::new(),
            device_rights: None,
        }
    }
}

/// Network rules.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkRules {
    /// Allow HTTP without TLS for `localhost` and private networks (spec §1.1).
    pub allow_http_private: bool,
}

/// Sign-in rules.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AuthRules {
    /// Only these methods (missing = all).
    pub allowed_methods: Option<Vec<AuthMethod>>,
    /// Forbidden methods.
    pub denied_methods: Vec<AuthMethod>,
}

/// Install rules (spec §7: the policy MAY forbid steps).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallRules {
    /// Only these step types (missing = all known).
    pub allowed_steps: Option<Vec<String>>,
    /// Forbidden step types.
    pub denied_steps: Vec<String>,
    /// Allow runtimes from servers outside the server list (spec §7 `runtime`).
    pub allow_foreign_runtime_servers: bool,
    /// Suggested install location (client guide §3).
    pub default_install_root: Option<String>,
}

impl Default for InstallRules {
    fn default() -> Self {
        Self {
            allowed_steps: None,
            denied_steps: Vec::new(),
            allow_foreign_runtime_servers: true,
            default_install_root: None,
        }
    }
}

/// Update rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateRules {
    /// Hide the "Start without update" menu item for mandatory updates (spec §7). Starting
    /// itself is never blocked.
    pub hide_outdated_start: bool,
    /// Deprecated (formerly: allow starting despite a mandatory update). Read and
    /// ignored since there is no start block anymore.
    #[serde(skip_serializing)]
    pub allow_outdated_start: Option<bool>,
    /// The core may run in the background without a window (client guide §1).
    pub background_core: bool,
    /// Force (`Some(true)`) or forbid (`Some(false)`) automatic updates.
    pub force_auto_updates: Option<bool>,
    /// Time window for automatic jobs (local time).
    pub window: Option<TimeWindow>,
    /// Bandwidth limit in KiB/s for all downloads.
    pub max_kbps: Option<u32>,
    /// Behavior on metered connections.
    pub metered: Option<MeteredMode>,
    /// Concurrently active jobs (1–3).
    pub max_active_jobs: Option<u8>,
    /// Interval of background polls in hours (1–168).
    pub background_check_hours: Option<u32>,
    /// Which servers are polled in the background.
    pub background_servers: BackgroundServers,
}

impl Default for UpdateRules {
    fn default() -> Self {
        Self {
            hide_outdated_start: false,
            allow_outdated_start: None,
            background_core: true,
            force_auto_updates: None,
            window: None,
            max_kbps: None,
            metered: None,
            max_active_jobs: None,
            background_check_hours: None,
            background_servers: BackgroundServers::Installed,
        }
    }
}

/// Time window `HH:MM`–`HH:MM` (local time); `to` before `from` spans midnight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeWindow {
    /// Start.
    pub from: String,
    /// End.
    pub to: String,
}

impl TimeWindow {
    /// Minutes since midnight for `HH:MM`.
    pub fn minutes(s: &str) -> Option<u32> {
        let (h, m) = s.split_once(':')?;
        let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
        (h < 24 && m < 60).then_some(h * 60 + m)
    }

    /// Is the local time (minutes since midnight) inside the window? Invalid values
    /// count as "always".
    pub fn contains(&self, minute_of_day: u32) -> bool {
        let (Some(a), Some(b)) = (Self::minutes(&self.from), Self::minutes(&self.to)) else {
            return true;
        };
        if a == b {
            return true;
        }
        if a < b {
            (a..b).contains(&minute_of_day)
        } else {
            minute_of_day >= a || minute_of_day < b
        }
    }
}

/// Metered connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeteredMode {
    /// Automatic jobs wait (default).
    Defer,
    /// Always download.
    Allow,
}

/// Servers for background polls (B.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundServers {
    /// Servers with installed items (default).
    #[default]
    Installed,
    /// Managed servers only.
    ManagedOnly,
    /// None.
    None,
}

/// Entitlement rules.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EntitlementRules {
    /// Allow uninstalling without user action on `on_revoke: "remove"`;
    /// only applies to servers under `servers.managed` (spec §8 "End of an entitlement" item 5).
    /// The former field `allowed_on_revoke` is read and ignored.
    pub auto_remove: bool,
}

/// User interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiRules {
    /// Show the servers' label images (`label.badge`).
    pub server_rating_badges: bool,
    /// Store design (`look@1`, client guide "Disabling and fallback").
    pub store_look: StoreLookRules,
    /// Notifications (client guide §6, change 2027-01-J); the user sets missing values.
    pub notifications: NotificationRules,
    /// Ratings (`feedback@1`): `on` (default), `read_only`, `off`.
    pub feedback: Option<String>,
}

/// `ui.notifications`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationRules {
    /// Allow system notifications (`false` blocks them).
    pub os: Option<bool>,
    /// Allow system notifications for store news.
    pub store_news: Option<bool>,
    /// Poll the account in the background (`notices@1`, later round).
    pub account_background: Option<bool>,
}

impl Default for UiRules {
    fn default() -> Self {
        Self {
            server_rating_badges: true,
            store_look: StoreLookRules::default(),
            notifications: NotificationRules::default(),
            feedback: None,
        }
    }
}

/// Level of store design.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookLevel {
    /// No design: neutral graphite.
    Off,
    /// Accent color, scheme and logo only (behavior before `look@1`).
    Colors,
    /// Design without motion and without video.
    Static,
    /// Full design within the budgets.
    #[default]
    Full,
}

/// `ui.store_look`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoreLookRules {
    /// Highest level for all stores.
    pub level: LookLevel,
    /// Videos in Stores.
    pub video: bool,
    /// Custom store fonts.
    pub custom_fonts: bool,
    /// Highest level for stores whose server ID is not confirmed.
    pub unverified: LookLevel,
    /// Maximum size of files per store (bytes).
    pub max_bytes: u64,
    /// Users may change the settings.
    pub user_can_change: bool,
}

impl Default for StoreLookRules {
    fn default() -> Self {
        Self {
            level: LookLevel::Full,
            video: true,
            custom_fonts: true,
            unverified: LookLevel::Static,
            max_bytes: 24 * 1024 * 1024,
            user_can_change: true,
        }
    }
}

/// Offline rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OfflineRules {
    /// Maximum age of an offline bundle in days (spec §7, default 90).
    pub bundle_max_age_days: u32,
}

impl Default for OfflineRules {
    fn default() -> Self {
        Self {
            bundle_max_age_days: DEFAULT_BUNDLE_MAX_AGE_DAYS,
        }
    }
}

/// Auditors (appendix B1): add your own or remove all others.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AttestationRules {
    /// Additional auditors: name → public keys (Base64).
    pub extra_issuers: Vec<IssuerEntry>,
    /// Only your own auditors apply.
    pub exclusive: bool,
}

/// An auditor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuerEntry {
    /// Name, z. B. `pruefstelle.example`.
    pub name: String,
    /// Public Ed25519 keys (Base64).
    pub keys: Vec<String>,
}

/// Sandbox mode (client guide §2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    /// Keine Sandbox.
    Off,
    /// The user decides.
    #[default]
    Optional,
    /// Enforced.
    Required,
}
