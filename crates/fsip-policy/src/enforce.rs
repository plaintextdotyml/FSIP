//! Policy enforcement.

use fsip_protocol::{AuthMethod, InstallStep, OpenTagged, ServerId, UtcTime};
use url::Url;

use crate::model::{ManagedServer, Policy};
use crate::zone::{Zone, classify_host, classify_ip};

/// Violation of the policy or the zone rule.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PolicyViolation {
    /// Invalid policy file.
    #[error("invalid policy: {0}")]
    Parse(#[from] serde_json::Error),
    /// Invalid URL.
    #[error("invalid address: {0}")]
    InvalidUrl(String),
    /// Server blocked or not allowed.
    #[error("server not allowed: {0}")]
    ServerNotAllowed(String),
    /// Server ID differs from the policy.
    #[error("server ID of {host} differs from the policy")]
    ServerIdMismatch {
        /// Host.
        host: String,
    },
    /// Zone not allowed.
    #[error("zone {zone:?} not allowed: {host}")]
    ZoneNotAllowed {
        /// Zone.
        zone: Zone,
        /// Host.
        host: String,
    },
    /// Zone rule violated (internet → LAN/intranet).
    #[error("Zone rule: server in {from:?} refers to {to:?} ({url})")]
    ZoneRule {
        /// Zone of the server.
        from: Zone,
        /// Zone of the target.
        to: Zone,
        /// Target.
        url: String,
    },
    /// Transport not allowed (HTTPS only; HTTP only for private networks and with policy).
    #[error("transport not allowed: {0}")]
    Transport(String),
    /// Sign-in method forbidden.
    #[error("sign-in method not allowed: {0}")]
    AuthMethod(String),
    /// Install step forbidden or unknown (reject the installation, spec §7).
    #[error("install step not allowed: {0}")]
    InstallStep(String),
    /// Offline bundle too old.
    #[error("offline bundle is {age_days} days old, limit {max_days}")]
    BundleTooOld {
        /// Age.
        age_days: i64,
        /// Limit.
        max_days: u32,
    },
}

/// Short form.
pub type Result<T, E = PolicyViolation> = std::result::Result<T, E>;

/// Decision about a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerDecision {
    /// Zone of the server.
    pub zone: Zone,
    /// Managed by policy ("Managed" badge, appendix B1).
    pub managed: bool,
    /// Server ID from the policy (independent source for TOFU, spec §4).
    pub expected_server_id: Option<ServerId>,
}

fn host_of(url: &Url) -> Result<String> {
    url.host_str()
        .map(str::to_owned)
        .ok_or_else(|| PolicyViolation::InvalidUrl(url.to_string()))
}

impl Policy {
    /// Reads a policy from JSON.
    pub fn from_json(bytes: &[u8]) -> Result<Self> {
        Ok(serde_json::from_slice(bytes)?)
    }

    fn managed_for(&self, host: &str) -> Option<&ManagedServer> {
        self.servers.managed.iter().find(|m| {
            Url::parse(&m.origin)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.eq_ignore_ascii_case(host)))
                .unwrap_or_else(|| m.origin.eq_ignore_ascii_case(host))
        })
    }

    /// Zone of a host (policy entry before automatic classification).
    pub fn zone_of_host(&self, host: &str) -> Zone {
        self.managed_for(host)
            .and_then(|m| m.zone)
            .unwrap_or_else(|| classify_host(host, &self.servers.intranet_suffixes))
    }

    fn is_denied(&self, host: &str) -> bool {
        let h = host.to_ascii_lowercase();
        self.servers.deny_hosts.iter().any(|d| {
            let d = d.to_ascii_lowercase();
            match d.strip_prefix('.') {
                Some(suffix) => h == suffix || h.ends_with(&d),
                None => h == d,
            }
        })
    }

    /// May the server with this origin be used? Checks the block list,
    /// zone, user servers and, if known, the server ID.
    pub fn check_server(
        &self,
        origin: &str,
        presented_id: Option<&ServerId>,
    ) -> Result<ServerDecision> {
        let url = Url::parse(origin).map_err(|_| PolicyViolation::InvalidUrl(origin.into()))?;
        let host = host_of(&url)?;
        if self.is_denied(&host) {
            return Err(PolicyViolation::ServerNotAllowed(host));
        }
        let managed = self.managed_for(&host);
        if managed.is_none() && !self.servers.allow_user_servers {
            return Err(PolicyViolation::ServerNotAllowed(host));
        }
        let zone = self.zone_of_host(&host);
        if !self.servers.allowed_zones.contains(&zone) {
            return Err(PolicyViolation::ZoneNotAllowed { zone, host });
        }
        let expected = managed.and_then(|m| m.server_id);
        if let (Some(e), Some(p)) = (expected, presented_id) {
            if e != *p {
                return Err(PolicyViolation::ServerIdMismatch { host });
            }
        }
        Ok(ServerDecision {
            zone,
            managed: managed.is_some(),
            expected_server_id: expected,
        })
    }

    /// Transport rule (spec §1.1): always HTTPS; HTTP only for loopback/private
    /// networks and only with `network.allow_http_private`. Returns the zone.
    pub fn check_transport(&self, url: &str) -> Result<Zone> {
        let u = Url::parse(url).map_err(|_| PolicyViolation::InvalidUrl(url.into()))?;
        let zone = self.zone_of_host(&host_of(&u)?);
        match u.scheme() {
            "https" => Ok(zone),
            "http" if self.network.allow_http_private && zone.is_private() => Ok(zone),
            s => Err(PolicyViolation::Transport(format!("{s}:// for {url}"))),
        }
    }

    /// Zone rule (client guide §2.6) for a reference from a server in zone `from`
    /// (chunk mirror, `moved_to`, `runtime.origin`, `hosted_url` …).
    pub fn check_reference(&self, from: Zone, target_url: &str) -> Result<Zone> {
        let u =
            Url::parse(target_url).map_err(|_| PolicyViolation::InvalidUrl(target_url.into()))?;
        let to = self.zone_of_host(&host_of(&u)?);
        if !from.may_reference(to) {
            return Err(PolicyViolation::ZoneRule {
                from,
                to,
                url: target_url.into(),
            });
        }
        Ok(to)
    }

    /// Zone rule after DNS resolution (against DNS rebinding): the resolved
    /// address of a reference must not be private for internet servers.
    pub fn check_resolved_ip(&self, from: Zone, host: &str, ip: std::net::IpAddr) -> Result<Zone> {
        let to = classify_ip(ip);
        if !from.may_reference(to) {
            return Err(PolicyViolation::ZoneRule {
                from,
                to,
                url: format!("{host} → {ip}"),
            });
        }
        Ok(to)
    }

    /// Is the sign-in method allowed?
    pub fn check_auth_method(&self, m: &AuthMethod) -> Result<()> {
        let allowed = self
            .auth
            .allowed_methods
            .as_ref()
            .is_none_or(|a| a.contains(m));
        if !allowed || self.auth.denied_methods.contains(m) {
            return Err(PolicyViolation::AuthMethod(m.to_string()));
        }
        Ok(())
    }

    /// Offered methods that the policy allows (in the server's order).
    pub fn usable_auth_methods(&self, offered: &[AuthMethod]) -> Vec<AuthMethod> {
        offered
            .iter()
            .filter(|m| self.check_auth_method(m).is_ok())
            .cloned()
            .collect()
    }

    /// Checks **all** install steps before the first one (spec §7: reject rather than
    /// half-execute). Unknown steps are always rejected.
    pub fn check_install_steps(&self, steps: &[InstallStep]) -> Result<()> {
        for s in steps {
            let name = match s {
                OpenTagged::Known(k) => k.type_name().to_owned(),
                OpenTagged::Unknown(_) => {
                    return Err(PolicyViolation::InstallStep(format!(
                        "unknown step {}",
                        s.unknown_tag().unwrap_or("?")
                    )));
                }
            };
            let allowed = self
                .install
                .allowed_steps
                .as_ref()
                .is_none_or(|a| a.contains(&name));
            if !allowed || self.install.denied_steps.contains(&name) {
                return Err(PolicyViolation::InstallStep(name));
            }
        }
        Ok(())
    }

    /// Is the offline bundle recent enough (spec §7 `bundle_max_age_days`)? `now` is the
    /// secured time from `fsip-trust`.
    pub fn check_bundle_age(&self, created: UtcTime, now: UtcTime) -> Result<()> {
        let age_days = (now.unix() - created.unix()).div_euclid(86_400);
        if age_days > i64::from(self.offline.bundle_max_age_days) {
            return Err(PolicyViolation::BundleTooOld {
                age_days,
                max_days: self.offline.bundle_max_age_days,
            });
        }
        Ok(())
    }

    /// May the client uninstall without user action on `on_revoke: "remove"`
    /// (spec §8 "End of an entitlement" item 5)? Only with `entitlements.auto_remove`
    /// AND if the server is listed under `servers.managed`; otherwise any
    /// public server could trigger uninstalls.
    pub fn auto_remove_allowed(&self, origin: &str) -> bool {
        if !self.entitlements.auto_remove {
            return false;
        }
        Url::parse(origin)
            .ok()
            .and_then(|u| host_of(&u).ok())
            .is_some_and(|h| self.managed_for(&h).is_some())
    }

    /// Is the server managed by policy?
    pub fn is_managed(&self, origin: &str) -> bool {
        Url::parse(origin)
            .ok()
            .and_then(|u| host_of(&u).ok())
            .is_some_and(|h| self.managed_for(&h).is_some())
    }
}
