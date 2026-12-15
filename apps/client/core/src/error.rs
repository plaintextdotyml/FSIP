//! Typed errors of the core service.

use std::collections::BTreeMap;

use serde::Serialize;

/// Core service error.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ClientError {
    /// The policy forbids the action (client guide §2.7).
    #[error("Policy: {0}")]
    Policy(#[from] fsip_policy::PolicyViolation),
    /// Chain of trust (spec §4).
    #[error("Trust chain: {0}")]
    Trust(#[from] fsip_trust::TrustError),
    /// Delivery (chunks, paths, snapshot).
    #[error("Delivery: {0}")]
    Delivery(#[from] fsip_delivery::DeliveryError),
    /// Fetch.
    #[error("Fetch: {0}")]
    Fetch(#[from] fsip_delivery::FetchError),
    /// Install steps.
    #[error("Installation: {0}")]
    Install(#[from] fsip_install::InstallError),
    /// Sign-in.
    #[error("Sign-in: {0}")]
    Auth(#[from] fsip_auth::AuthError),
    /// Data format.
    #[error("Data: {0}")]
    Protocol(#[from] fsip_protocol::ProtocolError),
    /// Database.
    #[error("Database: {0}")]
    Db(String),
    /// File system.
    #[error("{0}")]
    Io(String),
    /// Unknown (server, content, release).
    #[error("Not found: {0}")]
    NotFound(String),
    /// Not supported (profile, platform, content kind).
    #[error("Not supported: {0}")]
    Unsupported(String),
    /// Action blocked (required update, permission, country profile, alarm).
    #[error("Blocked: {0}")]
    Blocked(String),
    /// State mismatch (e.g. app still running).
    #[error("{0}")]
    State(String),
    /// Not enough free space for the download (client guide §3).
    #[error("Not enough disk space: {needed} bytes needed, {available} free")]
    InsufficientSpace {
        /// Required (including reserve).
        needed: u64,
        /// Free.
        available: u64,
    },
    /// File is not opened with the default app (path, type, program).
    #[error("Not opened: {0}")]
    OpenRefused(#[from] crate::files::OpenRefusal),
    /// The root chain could not be fully verified (e.g. 401/403/5xx on
    /// `root/{n+1}`): a key rotation would otherwise go unnoticed (security review H4).
    #[error("Key check not possible: {0}")]
    KeyCheck(String),
    /// Server ID differs from the remembered one (TOFU alarm, spec §4).
    #[error("ALARM: the server ID of {origin} has changed")]
    IdentityAlarm {
        /// Origin.
        origin: String,
    },
    /// A server with a different server ID was registered at this address earlier
    /// (before removal). No alarm: after checking with the operator, the user decides
    /// whether to accept the new ID (`accept_new_identity`).
    #[error(
        "{origin} was added before with a different server ID (before {previous}, now {presented})"
    )]
    IdentityChangedSinceRemoval {
        /// Origin.
        origin: String,
        /// Previously remembered server ID.
        previous: fsip_protocol::ServerId,
        /// Server ID presented now.
        presented: fsip_protocol::ServerId,
    },
    /// No current connection: the fresh timestamp could not be loaded or
    /// verified. The store is then not shown (the client's decision).
    #[error("Not connected: {}{}", reason.text(), if detail.is_empty() { String::new() } else { format!(" ({detail})") })]
    NotConnected {
        /// Reason.
        reason: crate::connection::ConnectionFailure,
        /// Technical detail.
        detail: String,
    },
    /// Required or security update before launch (does not block: with
    /// `start_outdated` the old version launches unless the policy hides that option).
    #[error("Update to {version} recommended before launch")]
    NeedsUpdate {
        /// Version.
        version: String,
        /// Security update.
        security: bool,
        /// "Launch without update" offered.
        can_start_outdated: bool,
    },
    /// Job interrupted (paused, cancelled, preempted).
    #[error("Interrupted: {0:?}")]
    Interrupted(crate::downloads::transfer::StopKind),
    /// User confirmation required (first launch without publisher proof, driver).
    #[error("Confirmation needed: {0}")]
    Confirm(Confirmation),
    /// The right to an item has ended (spec §8): no more downloads.
    #[error("Access ended: no more updates")]
    AccessEnded,
    /// A web server answers at the address, but without `/.well-known/fsip.json`
    /// (nothing published yet, wrong web server entry, wrong address).
    #[error("No FSIP store at {origin} (/.well-known/fsip.json: 404)")]
    NoStore {
        /// Address.
        origin: String,
    },
    /// The server is under alarm (server ID or keys changed without a valid
    /// transition): store and downloads are locked.
    #[error("ALARM: {0}")]
    ServerAlarm(String),
    /// FSIP link rejected (spec §4 "Links"). `reason`: `invalid`, `flood`, `sid_mismatch`,
    /// `unsupported`, `gone`, `local`.
    #[error("Link refused: {reason}")]
    Link {
        /// Reason.
        reason: &'static str,
    },
    /// Redemption rejected (spec §8 "Redeeming"). `reason` is the server's `fsip_code`.
    #[error("Redeem refused: {reason}")]
    Redeem {
        /// `fsip_code`, z. B. `code_exhausted`.
        reason: String,
        /// Seconds until the next attempt (429).
        retry_after: Option<u64>,
    },
}

/// Prompts the UI shows as their own dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum Confirmation {
    /// First launch without verified publisher proof (client guide §2.8).
    #[error("first launch without a verified publisher")]
    FirstStart,
    /// Installing a driver (step `kernel_driver`, spec §7).
    #[error("the content installs a kernel driver")]
    KernelDriver,
}

/// Result type.
pub type Result<T, E = ClientError> = std::result::Result<T, E>;

impl From<rusqlite::Error> for ClientError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e.to_string())
    }
}

impl From<serde_json::Error> for ClientError {
    fn from(e: serde_json::Error) -> Self {
        Self::Db(format!("JSON: {e}"))
    }
}

impl ClientError {
    /// I/O with context.
    pub fn io(ctx: impl std::fmt::Display, e: std::io::Error) -> Self {
        Self::Io(format!("{ctx}: {e}"))
    }

    /// Refused locally by the client's transport rules: `http` (only HTTPS
    /// allowed) or `host` (address points into a disallowed network). Not an error
    /// of the server and says nothing about its keys.
    pub fn transport_refusal(&self) -> Option<&'static str> {
        match self {
            Self::Policy(v) => policy_refusal(v),
            Self::Fetch(f) | Self::Delivery(fsip_delivery::DeliveryError::Fetch(f)) => {
                fetch_refusal(f)
            }
            _ => None,
        }
    }

    /// Short code for the UI.
    pub fn code(&self) -> &'static str {
        if self.transport_refusal().is_some() {
            return "transport_not_allowed";
        }
        match self {
            Self::Policy(_) => "policy",
            Self::Trust(fsip_trust::TrustError::Expired { .. }) => "expired",
            Self::Trust(_) => "trust",
            Self::Delivery(_) | Self::Fetch(_) => "delivery",
            Self::Install(fsip_install::InstallError::AddonCollision(_)) => "addon_collision",
            Self::Install(fsip_install::InstallError::BaseMissing(_)) => "base_missing",
            Self::Install(fsip_install::InstallError::AddonNotListed) => "addon_not_listed",
            Self::Install(_) => "install",
            Self::Auth(fsip_auth::AuthError::Expired) => "auth_expired",
            Self::Auth(_) => "auth",
            Self::Protocol(_) => "data",
            Self::Db(_) | Self::Io(_) => "local",
            Self::NotFound(_) => "not_found",
            Self::Unsupported(_) => "unsupported",
            Self::Blocked(_) => "blocked",
            Self::State(_) => "state",
            Self::IdentityAlarm { .. } | Self::ServerAlarm(_) => "alarm",
            Self::IdentityChangedSinceRemoval { .. } => "identity_changed",
            Self::NotConnected { .. } => "not_connected",
            Self::KeyCheck(_) => "key_check",
            Self::InsufficientSpace { .. } => "disk_space",
            Self::OpenRefused(_) => "open_refused",
            Self::NeedsUpdate { .. } => "needs_update",
            Self::Interrupted(_) => "interrupted",
            Self::Confirm(Confirmation::FirstStart) => "confirm_first_start",
            Self::Confirm(Confirmation::KernelDriver) => "confirm_kernel_driver",
            Self::AccessEnded => "access_ended",
            Self::NoStore { .. } => "no_store",
            Self::Link { .. } => "link",
            Self::Redeem { .. } => "redeem",
        }
    }

    /// Values for the UI text (`t("err.<code>", params)`); text only, never
    /// secrets. If a value is missing, the UI uses the English message.
    pub fn params(&self) -> BTreeMap<&'static str, String> {
        let mut p = BTreeMap::new();
        let mut put = |k: &'static str, v: String| {
            p.insert(k, v);
        };
        if let Some(r) = self.transport_refusal() {
            put("reason", r.to_owned());
        }
        match self {
            Self::Policy(e) => put("detail", e.to_string()),
            Self::Trust(e) => put("detail", e.to_string()),
            Self::Delivery(e) => put("detail", e.to_string()),
            Self::Fetch(e) => put("detail", e.to_string()),
            Self::Install(e) => put("detail", e.to_string()),
            Self::Auth(e) => put("detail", e.to_string()),
            Self::Protocol(e) => put("detail", e.to_string()),
            Self::Db(m)
            | Self::Io(m)
            | Self::State(m)
            | Self::KeyCheck(m)
            | Self::ServerAlarm(m) => put("detail", m.clone()),
            Self::NotFound(m) | Self::Unsupported(m) => put("what", m.clone()),
            Self::Blocked(m) => put("reason", m.clone()),
            Self::InsufficientSpace { needed, available } => {
                put("needed", needed.to_string());
                put("available", available.to_string());
            }
            Self::OpenRefused(r) => {
                put("refusal", r.code().to_owned());
                put("detail", r.to_string());
            }
            Self::IdentityAlarm { origin } | Self::NoStore { origin } => {
                put("origin", origin.clone());
            }
            Self::IdentityChangedSinceRemoval { origin, .. } => put("origin", origin.clone()),
            Self::NotConnected { reason, detail } => {
                put("reason", reason.code().to_owned());
                put("detail", detail.clone());
            }
            Self::NeedsUpdate { version, .. } => put("version", version.clone()),
            Self::Interrupted(k) => put("detail", format!("{k:?}").to_lowercase()),
            Self::Confirm(_) | Self::AccessEnded => {}
            Self::Link { reason } => put("reason", (*reason).to_owned()),
            Self::Redeem {
                reason,
                retry_after,
            } => {
                put("reason", reason.clone());
                if let Some(s) = retry_after {
                    put("retry_after", s.to_string());
                }
            }
        }
        p
    }
}

/// Reason for a policy refusal, if it concerns the transport rules.
fn policy_refusal(v: &fsip_policy::PolicyViolation) -> Option<&'static str> {
    match v {
        fsip_policy::PolicyViolation::Transport(_) => Some("http"),
        fsip_policy::PolicyViolation::ZoneRule { .. } => Some("host"),
        _ => None,
    }
}

/// Reason for a local refusal of a fetch (`http`, `host`): from the
/// [`crate::net::PolicyFetcher`] before the request or from the zone check of the
/// DNS answer in the HTTPS transport.
pub fn fetch_refusal(f: &fsip_delivery::FetchError) -> Option<&'static str> {
    match f {
        fsip_delivery::FetchError::NotAllowed(m) if m.starts_with("transport not allowed") => {
            Some("http")
        }
        fsip_delivery::FetchError::NotAllowed(m) if m.starts_with("Zone rule") => Some("host"),
        fsip_delivery::FetchError::Network(m) if m.contains(crate::net::http::ZONE_RULE_DNS) => {
            Some("host")
        }
        _ => None,
    }
}

/// Error as the UI sees it (text only, no secrets).
#[derive(Debug, Clone, Serialize)]
pub struct UiError {
    /// Short code.
    pub code: &'static str,
    /// English message (fallback if the UI does not know the code).
    pub message: String,
    /// Values for the translated text (`err.<code>`).
    pub params: BTreeMap<&'static str, String>,
    /// Details for own dialogs (only for some codes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<Box<UiErrorDetail>>,
}

/// Structured details of an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UiErrorDetail {
    /// Server ID differs from the one remembered before removal.
    IdentityChanged {
        /// Origin.
        origin: String,
        /// Previously remembered server ID (`sha256:…`).
        previous: String,
        /// Server ID presented now.
        presented: String,
    },
    /// Required update before launch.
    NeedsUpdate {
        /// Version.
        version: String,
        /// Security update.
        security: bool,
        /// Offer "Launch without update".
        can_start_outdated: bool,
    },
    /// No current connection.
    NotConnected {
        /// Reason (`network`, `timeout`, `server`, `signature`, `expired`, `key_check`, `policy`,
        /// `transport_not_allowed`, `host_not_allowed`, `other`).
        reason: crate::connection::ConnectionFailure,
        /// English text for the reason (fallback; the UI translates `reason`).
        reason_text: String,
        /// Technical detail.
        detail: String,
    },
}

impl From<ClientError> for UiError {
    fn from(e: ClientError) -> Self {
        let detail = match &e {
            ClientError::IdentityChangedSinceRemoval {
                origin,
                previous,
                presented,
            } => Some(UiErrorDetail::IdentityChanged {
                origin: origin.clone(),
                previous: previous.to_string(),
                presented: presented.to_string(),
            }),
            ClientError::NeedsUpdate {
                version,
                security,
                can_start_outdated,
            } => Some(UiErrorDetail::NeedsUpdate {
                version: version.clone(),
                security: *security,
                can_start_outdated: *can_start_outdated,
            }),
            ClientError::NotConnected { reason, detail } => Some(UiErrorDetail::NotConnected {
                reason: *reason,
                reason_text: reason.text().to_owned(),
                detail: detail.clone(),
            }),
            _ => None,
        };
        Self {
            code: e.code(),
            message: e.to_string(),
            params: e.params(),
            detail: detail.map(Box::new),
        }
    }
}

impl From<fsip_delivery::PathError> for ClientError {
    fn from(e: fsip_delivery::PathError) -> Self {
        Self::Delivery(e.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text table of the UI: every code the core sends has a text.
    const EN: &str = include_str!("../../ui/i18n/en.js");

    fn has(key: &str) -> bool {
        EN.contains(&format!("\"{key}\":"))
    }

    #[test]
    fn every_code_has_a_text() {
        let samples = [
            ClientError::Db("x".into()),
            ClientError::NotFound("x".into()),
            ClientError::Unsupported("x".into()),
            ClientError::Blocked("x".into()),
            ClientError::State("x".into()),
            ClientError::InsufficientSpace {
                needed: 2,
                available: 1,
            },
            ClientError::KeyCheck("x".into()),
            ClientError::IdentityAlarm { origin: "o".into() },
            ClientError::ServerAlarm("x".into()),
            ClientError::NotConnected {
                reason: crate::connection::ConnectionFailure::Network,
                detail: String::new(),
            },
            ClientError::NeedsUpdate {
                version: "2".into(),
                security: false,
                can_start_outdated: true,
            },
            ClientError::Interrupted(crate::downloads::transfer::StopKind::Pause),
            ClientError::Confirm(Confirmation::FirstStart),
            ClientError::Confirm(Confirmation::KernelDriver),
            ClientError::AccessEnded,
            ClientError::NoStore { origin: "o".into() },
            ClientError::OpenRefused(crate::files::OpenRefusal::NotAFile),
            ClientError::Auth(fsip_auth::AuthError::Expired),
            ClientError::Link { reason: "invalid" },
            ClientError::Redeem {
                reason: "code_exhausted".into(),
                retry_after: None,
            },
        ];
        for e in samples {
            let ui = UiError::from(e);
            assert!(has(&format!("err.{}", ui.code)), "err.{}", ui.code);
            assert!(!ui.message.is_empty());
        }
        for c in [
            "policy",
            "expired",
            "trust",
            "delivery",
            "install",
            "auth",
            "data",
            "local",
            "addon_collision",
            "base_missing",
            "addon_not_listed",
        ] {
            assert!(has(&format!("err.{c}")), "err.{c}");
        }
        let space = UiError::from(ClientError::InsufficientSpace {
            needed: 2,
            available: 1,
        });
        assert_eq!(space.params.get("needed").map(String::as_str), Some("2"));
    }

    /// Transport rules (HTTPS only, zone rule) are a state of their own – neither
    /// "Key check failed" nor a refusal by the organization; network and DNS
    /// stay "Not connected" because of the network.
    #[test]
    fn transport_refusal_is_not_a_key_error() {
        use crate::connection::ConnectionFailure as C;
        use fsip_delivery::FetchError as F;
        use fsip_policy::PolicyViolation as P;
        let http = ClientError::Fetch(F::NotAllowed(
            P::Transport("http:// for http://store.example/x".into()).to_string(),
        ));
        assert_eq!(http.code(), "transport_not_allowed");
        assert_eq!(http.transport_refusal(), Some("http"));
        assert_eq!(C::classify(&http), C::TransportNotAllowed);
        assert_eq!(UiError::from(http).params["reason"], "http");
        let added = ClientError::Policy(P::Transport("http://x".into()));
        assert_eq!(added.code(), "transport_not_allowed");
        let zone = ClientError::Fetch(F::NotAllowed(
            P::ZoneRule {
                from: fsip_policy::Zone::Internet,
                to: fsip_policy::Zone::Lan,
                url: "https://lan/x".into(),
            }
            .to_string(),
        ));
        assert_eq!(zone.transport_refusal(), Some("host"));
        assert_eq!(C::classify(&zone), C::HostNotAllowed);
        let dns_zone = ClientError::Fetch(F::Network(format!(
            "error sending request: {} x points into a network that is not allowed",
            crate::net::http::ZONE_RULE_DNS
        )));
        assert_eq!(C::classify(&dns_zone), C::HostNotAllowed);
        // Network and DNS: "Not connected" (network), not a key error.
        let dns = ClientError::Fetch(F::Network(
            "error sending request: dns error: failed to lookup address".into(),
        ));
        assert_eq!(dns.code(), "delivery");
        assert_eq!(C::classify(&dns), C::Network);
        assert_eq!(
            C::classify(&ClientError::Fetch(F::Network(
                "operation timed out".into()
            ))),
            C::Timeout
        );
        // A managed block by the organization stays `policy`.
        let managed = ClientError::Policy(P::ServerNotAllowed("x".into()));
        assert_eq!(managed.code(), "policy");
        assert_eq!(C::classify(&managed), C::Policy);
        for c in [C::TransportNotAllowed, C::HostNotAllowed] {
            assert!(has(&format!("conn.{}", c.code())), "conn.{}", c.code());
        }
        assert!(has("err.transport_not_allowed"));
    }
}
