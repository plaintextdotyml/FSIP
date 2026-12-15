//! Sections of the configuration file that the SDK evaluates itself.

use std::path::PathBuf;

use serde::Deserialize;

use crate::app::{Paths, Profiles};

/// `[paths]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PathsConfig {
    /// `{pub}`.
    pub public: String,
    /// `{me}`.
    pub me: String,
    /// `{chunks}` (path in the directory).
    pub chunks: String,
    /// Webhook.
    pub webhook: String,
}

impl Default for PathsConfig {
    fn default() -> Self {
        let p = Paths::default();
        Self {
            public: p.public,
            me: p.me,
            chunks: "/fsip/chunks".into(),
            webhook: p.webhook,
        }
    }
}

/// `[profiles]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
#[allow(missing_docs)]
pub struct ProfilesConfig {
    pub entitlements: bool,
    pub commerce: bool,
    pub redeem: bool,
    pub live: bool,
    pub health: bool,
    pub reports: bool,
    pub feedback: bool,
    pub device: bool,
    pub spaces: bool,
    pub realms: bool,
    pub notices: bool,
}

impl Default for ProfilesConfig {
    fn default() -> Self {
        let p = Profiles::default();
        Self {
            entitlements: p.entitlements,
            commerce: p.commerce,
            redeem: p.redeem,
            live: p.live,
            health: p.health,
            reports: p.reports,
            feedback: p.feedback,
            device: p.device,
            spaces: p.spaces,
            realms: p.realms,
            notices: p.notices,
        }
    }
}

/// `[auth]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthConfig {
    /// `iss`.
    pub issuer: String,
    /// Allowed `aud` values; default: `public_url`.
    #[serde(default)]
    pub audiences: Vec<String>,
    /// Load the JWKS via the issuer's discovery.
    #[serde(default = "yes")]
    pub discovery: bool,
    /// Load the JWKS directly from this URL instead of via discovery (internal address).
    pub jwks_url: Option<String>,
    /// Additional fixed JWKS (e.g. the conformance check's test issuer).
    /// Only for test instances: whoever knows the private key can issue tokens.
    pub jwks_file: Option<PathBuf>,
}

fn yes() -> bool {
    true
}

/// `[payments]`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentsConfig {
    /// `none` or `fake`.
    #[serde(default)]
    pub kind: PaymentKind,
    /// Secret for webhook signatures.
    pub webhook_secret_file: Option<PathBuf>,
}

/// Kind of payment provider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaymentKind {
    /// Free orders only.
    #[default]
    None,
    /// Local fake payment page.
    Fake,
}

/// `[chunks]`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunksConfig {
    /// Chunks only with `fsip_grant`.
    #[serde(default)]
    pub require_grant: bool,
}

/// `[secrets]`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretsConfig {
    /// Seed for chunk access grants (stable across restarts).
    pub chunk_grant_seed_file: Option<PathBuf>,
    /// Secret for `rollout_seed` (stable across restarts).
    pub rollout_secret_file: Option<PathBuf>,
}
