//! Project configuration `fsip.toml`.

use std::path::Path;

use fsip_protocol::LocalizedText;
use fsip_protocol::server_manifest::{DEFAULT_CHUNKS, DEFAULT_PUB};
use serde::{Deserialize, Serialize};

use crate::error::{CliError, IoContext, Result};
use crate::keystore::KdfParams;

/// Content of `fsip.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectConfig {
    /// Details about the server.
    pub server: ServerSection,
    /// Base URLs.
    #[serde(default)]
    pub endpoints: EndpointsSection,
    /// Root settings.
    #[serde(default)]
    pub root: RootSection,
    /// Validity periods.
    #[serde(default)]
    pub expiry: ExpirySection,
    /// Snapshot tree.
    #[serde(default)]
    pub snapshot: SnapshotSection,
    /// Chunks.
    #[serde(default)]
    pub chunks: ChunkSection,
    /// Key files.
    #[serde(default)]
    pub keys: KeysSection,
    /// Dynamic profiles of a server next to the static files (`fsip-serverd`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic: Option<DynamicSection>,
    /// Delivery hints in the server manifest (`delivery`, spec §4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<DeliverySection>,
    /// Polling intervals in the timestamp (`poll`, spec §4/§9).
    #[serde(default)]
    pub poll: PollSection,
    /// Who signs the online roles (spec §14, change 2027-01-F).
    #[serde(default, skip_serializing_if = "OnlineSection::is_default")]
    pub online: OnlineSection,
    /// Appearance of the default layout (without its own `layout.json`).
    #[serde(default, skip_serializing_if = "LookSection::is_default")]
    pub look: LookSection,
}

/// Sections of the default layout (default: all four).
pub const LOOK_SECTIONS: [&str; 4] = ["new", "kinds", "categories", "all"];

/// All selectable sections in order: `search` (search field at the top) is additionally
/// selectable but not part of the default (older stores stay unchanged).
pub const LOOK_SECTIONS_ALL: [&str; 5] = ["search", "new", "kinds", "categories", "all"];

/// Filters the default layout can offer as tiles (facets in the catalog).
pub const LOOK_FILTERS: [&str; 3] = ["kind", "platform", "tag"];

/// `[look]`: color and sections of the default layout.
///
/// ```toml
/// [look]
/// accent = "#1f5fd1"
/// sections = ["new", "categories", "all"]
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookSection {
    /// Accent color `#rrggbb` (clients enforce the contrast).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// Sections in order: `search`, `new`, `kinds`, `categories`, `all`.
    #[serde(default = "default_sections")]
    pub sections: Vec<String>,
    /// Filters as tiles (facets): `kind`, `platform`, `tag`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<String>,
    /// Design template (`look@1`, 6.4) if the project has no own
    /// `look.json`: `klar`, `arcade`, `papier`, `natur`, `pixel`, `winter`, `kino`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// Second color of the template (`#rrggbb`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<String>,
    /// Start view: product page of this item (layout `start`, single-title store).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_item: Option<String>,
}

fn default_sections() -> Vec<String> {
    LOOK_SECTIONS.iter().map(|s| (*s).to_owned()).collect()
}

impl Default for LookSection {
    fn default() -> Self {
        Self {
            accent: None,
            sections: default_sections(),
            filters: Vec::new(),
            template: None,
            second: None,
            start_item: None,
        }
    }
}

impl LookSection {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Is the section on?
    pub fn has(&self, s: &str) -> bool {
        self.sections.iter().any(|x| x == s)
    }

    /// Is the filter on?
    pub fn filter(&self, f: &str) -> bool {
        self.filters.iter().any(|x| x == f)
    }
}

/// Who signs an online role.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnlineSigner {
    /// This project (`fsip publish`, `fsip renew`).
    #[default]
    Local,
    /// The server with its own online key (`admin@1`).
    Server,
}

/// `[online]`: online roles at the server (spec §14).
///
/// ```toml
/// [online]
/// timestamp = "server"   # the server signs and renews the timestamp
/// snapshot = "server"    # the server renews expiring snapshots (new states are still signed by the project)
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlineSection {
    /// Timestamp.
    #[serde(default)]
    pub timestamp: OnlineSigner,
    /// Snapshot renewal.
    #[serde(default)]
    pub snapshot: OnlineSigner,
}

impl OnlineSection {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// `[delivery]`: load the server can take, and range requests.
///
/// ```toml
/// [delivery]
/// max_parallel = 8
/// range = true
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliverySection {
    /// Concurrent fetches per host (1–32).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_parallel: Option<u8>,
    /// `{chunks}` answers `Range: bytes`.
    #[serde(default)]
    pub range: bool,
}

/// `[poll]`: intervals for polling `timestamp.json` in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollSection {
    /// Minimum interval in the foreground.
    #[serde(default = "default_poll_min")]
    pub min_seconds: u64,
    /// Maximum interval in the foreground.
    #[serde(default = "default_poll_max")]
    pub max_seconds: u64,
    /// Minimum interval for clients in the background (3,600–604,800).
    #[serde(default = "default_poll_background")]
    pub background_seconds: u64,
}

fn default_poll_min() -> u64 {
    300
}

fn default_poll_max() -> u64 {
    900
}

fn default_poll_background() -> u64 {
    fsip_protocol::timestamp::REFERENCE_BACKGROUND_SECONDS
}

impl Default for PollSection {
    fn default() -> Self {
        Self {
            min_seconds: default_poll_min(),
            max_seconds: default_poll_max(),
            background_seconds: default_poll_background(),
        }
    }
}

/// `[dynamic]`: details for the server manifest when `fsip-serverd` serves the output
/// and additionally offers `{me}` endpoints (spec §2, §5).
///
/// ```toml
/// [dynamic]
/// me = "/fsip/me"
/// account_url = "https://login.store.example/account"
/// [dynamic.profiles]
/// auth = 1
/// entitlements = 1
/// [dynamic.auth]
/// issuer = "https://login.store.example/realms/fsip"
/// methods = ["oidc"]
/// required_for = "some"
/// registration = true
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicSection {
    /// `{me}`.
    #[serde(default = "default_me")]
    pub me: String,
    /// Additional profiles (name → version), e.g. `auth`, `entitlements`, `live`.
    #[serde(default)]
    pub profiles: std::collections::BTreeMap<String, u32>,
    /// Sign-in (required as soon as a profile needs `{me}`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<fsip_protocol::server_manifest::AuthConfig>,
    /// The operator's account management (https only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_url: Option<String>,
}

fn default_me() -> String {
    fsip_protocol::server_manifest::DEFAULT_ME.into()
}

/// `[server]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerSection {
    /// Display name (text or language table).
    pub name: LocalizedText,
    /// Publisher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    /// Website.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// Host names (optionally with port) the server may appear under.
    pub origins: Vec<String>,
    /// `access` in the server manifest.
    #[serde(default = "default_access")]
    pub access: String,
    /// Languages for which `strings/<language>` is generated.
    #[serde(default = "default_languages")]
    pub languages: Vec<String>,
}

fn default_access() -> String {
    "public".into()
}

fn default_languages() -> Vec<String> {
    vec!["en".into()]
}

/// `[endpoints]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointsSection {
    /// `{pub}`.
    #[serde(rename = "pub", default = "default_pub")]
    pub public: String,
    /// `{chunks}` (the first URL is the local storage, further ones are mirrors/CDN).
    #[serde(default = "default_chunks")]
    pub chunks: Vec<String>,
}

fn default_pub() -> String {
    DEFAULT_PUB.into()
}

fn default_chunks() -> Vec<String> {
    vec![DEFAULT_CHUNKS.into()]
}

impl Default for EndpointsSection {
    fn default() -> Self {
        Self {
            public: default_pub(),
            chunks: default_chunks(),
        }
    }
}

impl EndpointsSection {
    /// Relative folder of the `{pub}` files in the output folder.
    pub fn pub_dir(&self) -> Result<String> {
        local_dir(&self.public)
    }

    /// Relative folder of the chunks in the output folder (first local URL).
    pub fn chunk_dir(&self) -> Result<String> {
        let first = self
            .chunks
            .iter()
            .find(|c| c.starts_with('/'))
            .ok_or_else(|| CliError::Usage("endpoints.chunks needs a local path (/…)".into()))?;
        local_dir(first)
    }
}

fn local_dir(base: &str) -> Result<String> {
    let rel = base.trim_matches('/');
    if !base.starts_with('/') || rel.is_empty() || rel.split('/').any(|s| s == ".." || s == ".") {
        return Err(CliError::Usage(format!(
            "base URL {base} must be a local path like /fsip/pub"
        )));
    }
    Ok(rel.to_owned())
}

/// `[root]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootSection {
    /// Validity of a root version in days.
    #[serde(default = "default_root_days")]
    pub expires_days: u32,
}

fn default_root_days() -> u32 {
    365
}

impl Default for RootSection {
    fn default() -> Self {
        Self {
            expires_days: default_root_days(),
        }
    }
}

/// `[expiry]`: validity of the online roles in days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpirySection {
    /// Timestamp (static servers: 7–30 days, spec §4).
    #[serde(default = "default_ts_days")]
    pub timestamp_days: u32,
    /// Snapshot.
    #[serde(default = "default_snap_days")]
    pub snapshot_days: u32,
    /// Roots of the areas (`members`, access areas). Their pointers are valid only for
    /// `snapshot_days` and are renewed by the server; it cannot re-sign the root (role `snapshot`,
    /// sealed for access areas) (change 2027-01-J).
    #[serde(default = "default_area_days")]
    pub area_days: u32,
}

fn default_area_days() -> u32 {
    365
}

fn default_ts_days() -> u32 {
    7
}

fn default_snap_days() -> u32 {
    30
}

impl Default for ExpirySection {
    fn default() -> Self {
        Self {
            timestamp_days: default_ts_days(),
            snapshot_days: default_snap_days(),
            area_days: default_area_days(),
        }
    }
}

/// `[snapshot]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotSection {
    /// Buckets per level; `[]` = flat list.
    #[serde(default = "default_fanout")]
    pub fanout: Vec<u32>,
    /// Length of the delta list in the root (at most 32, spec §13).
    #[serde(default = "default_max_deltas")]
    pub max_deltas: usize,
}

fn default_fanout() -> Vec<u32> {
    vec![16]
}

fn default_max_deltas() -> usize {
    fsip_protocol::limits::MAX_DELTA_CHAIN
}

impl Default for SnapshotSection {
    fn default() -> Self {
        Self {
            fanout: default_fanout(),
            max_deltas: default_max_deltas(),
        }
    }
}

/// `[chunks]`: content-defined chunking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkSection {
    /// Minimum size in bytes.
    #[serde(default = "default_min")]
    pub min_size: u32,
    /// Target size in bytes (power of two).
    #[serde(default = "default_avg")]
    pub avg_size: u32,
    /// Maximum size in bytes (≤ 16 MiB).
    #[serde(default = "default_max")]
    pub max_size: u32,
    /// zstd level.
    #[serde(default = "default_level")]
    pub zstd_level: i32,
}

fn default_min() -> u32 {
    256 * 1024
}
fn default_avg() -> u32 {
    1024 * 1024
}
fn default_max() -> u32 {
    4 * 1024 * 1024
}
fn default_level() -> i32 {
    9
}

impl Default for ChunkSection {
    fn default() -> Self {
        Self {
            min_size: default_min(),
            avg_size: default_avg(),
            max_size: default_max(),
            zstd_level: default_level(),
        }
    }
}

/// `[keys]`: Argon2id parameters for newly created key files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct KeysSection {
    /// Argon2id.
    #[serde(default)]
    pub kdf: KdfParams,
}

impl ProjectConfig {
    /// Reads `fsip.toml`.
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).at(path)?;
        let cfg: Self = toml::from_str(&text).map_err(|e| CliError::Toml {
            what: path.display().to_string(),
            detail: e.to_string(),
        })?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Writes `fsip.toml`.
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self).map_err(|e| CliError::Toml {
            what: path.display().to_string(),
            detail: e.to_string(),
        })?;
        let header = "# FSIP project (fsip-cli). Server ID, keys and state live next to it.\n";
        crate::fsutil::write_atomic(path, format!("{header}{text}").as_bytes())
    }

    /// Does the server offer the `entitlements` profile (via `fsip-serverd`)?
    pub fn has_entitlements(&self) -> bool {
        self.dynamic
            .as_ref()
            .is_some_and(|d| d.profiles.contains_key("entitlements"))
    }

    /// Sanity check.
    pub fn validate(&self) -> Result<()> {
        if let Some(a) = &self.look.accent {
            let ok =
                a.len() == 7 && a.starts_with('#') && a[1..].bytes().all(|b| b.is_ascii_hexdigit());
            if !ok {
                return Err(CliError::Usage(format!("[look] accent {a:?}: #rrggbb")));
            }
        }
        if let Some(bad) = self
            .look
            .sections
            .iter()
            .find(|s| !LOOK_SECTIONS_ALL.contains(&s.as_str()))
        {
            return Err(CliError::Usage(format!(
                "[look] sections: {bad:?} unknown ({})",
                LOOK_SECTIONS_ALL.join(", ")
            )));
        }
        if let Some(bad) = self
            .look
            .filters
            .iter()
            .find(|s| !LOOK_FILTERS.contains(&s.as_str()))
        {
            return Err(CliError::Usage(format!(
                "[look] filters: {bad:?} unknown ({})",
                LOOK_FILTERS.join(", ")
            )));
        }
        if self.server.origins.is_empty() {
            return Err(CliError::Usage(
                "server.origins needs at least one entry".into(),
            ));
        }
        if self.snapshot.max_deltas > fsip_protocol::limits::MAX_DELTA_CHAIN {
            return Err(CliError::Usage("snapshot.max_deltas at most 32".into()));
        }
        if self.snapshot.fanout.iter().any(|f| *f < 2) {
            return Err(CliError::Usage("snapshot.fanout: every level ≥ 2".into()));
        }
        let c = self.chunks;
        if !(c.min_size <= c.avg_size && c.avg_size <= c.max_size)
            || u64::from(c.max_size) > fsip_protocol::limits::MAX_CHUNK_PLAIN_BYTES
            || !c.avg_size.is_power_of_two()
        {
            return Err(CliError::Usage(
                "chunks: min ≤ avg ≤ max ≤ 16 MiB, avg a power of two".into(),
            ));
        }
        self.endpoints.pub_dir()?;
        self.endpoints.chunk_dir()?;
        if let Some(n) = self.delivery.and_then(|d| d.max_parallel) {
            if !(1..=fsip_protocol::server_manifest::MAX_PARALLEL_LIMIT).contains(&n) {
                return Err(CliError::Usage("delivery.max_parallel: 1 to 32".into()));
            }
        }
        let bg = self.poll.background_seconds;
        if self.poll.min_seconds < 60
            || self.poll.max_seconds < self.poll.min_seconds
            || !(fsip_protocol::timestamp::BACKGROUND_SECONDS_MIN
                ..=fsip_protocol::timestamp::BACKGROUND_SECONDS_MAX)
                .contains(&bg)
        {
            return Err(CliError::Usage(
                "poll: min_seconds ≥ 60, max_seconds ≥ min_seconds, background_seconds 3600–604800"
                    .into(),
            ));
        }
        if let Some(d) = &self.dynamic {
            local_dir(&d.me)?;
            if d.profiles.keys().any(|p| p != "core") && d.auth.is_none() {
                return Err(CliError::Usage(
                    "dynamic: profiles with {me} need [dynamic.auth]".into(),
                ));
            }
        }
        Ok(())
    }
}
