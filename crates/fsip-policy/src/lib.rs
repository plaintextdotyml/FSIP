//! # fsip-policy
//!
//! Policy model ([`Policy`]) and enforcement: allowed servers and zones,
//! transport (HTTPS, HTTP only on private networks), zone rule (internet servers must not
//! point to LAN/intranet, client guide §2), sign-in methods, install steps,
//! `bundle_max_age_days`, automatic removal on `on_revoke` (managed servers only).
//!
//! ```
//! use fsip_policy::{Policy, Zone};
//! let p = Policy::from_json(br#"{"network": {"allow_http_private": true}}"#).unwrap();
//! assert_eq!(p.check_transport("http://192.168.1.5/fsip").unwrap(), Zone::Lan);
//! assert!(p.check_transport("http://company.example").is_err());
//! assert!(p.check_reference(Zone::Internet, "https://10.0.0.1/chunks").is_err());
//! assert_eq!(p.offline.bundle_max_age_days, 90);
//! ```
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod enforce;
pub mod model;
pub mod zone;

pub use enforce::{PolicyViolation, ServerDecision};
pub use model::{
    BackgroundServers, LookLevel, ManagedServer, MeteredMode, Policy, SandboxMode, StoreLookRules,
    TimeWindow, UiRules,
};
pub use zone::{Zone, classify_host, classify_ip};

#[cfg(test)]
mod tests {
    use super::*;
    use fsip_protocol::{AuthMethod, InstallStep, KnownStep, ServerId, Sha256Hash, UtcTime};

    fn policy() -> Policy {
        Policy::from_json(
            br#"{
            "servers": {
                "managed": [{"origin": "https://apps.company.de",
                             "server_id": "sha256:0101010101010101010101010101010101010101010101010101010101010101"},
                            {"origin": "https://nas", "zone": "lan"}],
                "allow_user_servers": false,
                "deny_hosts": [".evil.example"],
                "intranet_suffixes": ["company.intern"]
            },
            "auth": {"denied_methods": ["api_key"]},
            "install": {"denied_steps": ["kernel_driver"]},
            "offline": {"bundle_max_age_days": 30},
            "entitlements": {"allowed_on_revoke": ["keep", "lock"], "auto_remove": true},
            "updates": {"allow_outdated_start": true, "hide_outdated_start": true,
                        "window": {"from": "22:00", "to": "06:00"}, "max_kbps": 2048,
                        "metered": "defer", "max_active_jobs": 2,
                        "background_check_hours": 12, "background_servers": "managed_only"},
            "ui": {"server_rating_badges": false},
            "unknown": true
        }"#,
        )
        .unwrap()
    }

    #[test]
    fn servers() {
        let p = policy();
        let id = ServerId(Sha256Hash::from_bytes([1; 32]));
        let d = p
            .check_server("https://apps.company.de", Some(&id))
            .unwrap();
        assert!(d.managed);
        assert_eq!(d.expected_server_id, Some(id));
        let other = ServerId(Sha256Hash::from_bytes([2; 32]));
        assert!(matches!(
            p.check_server("https://apps.company.de", Some(&other)),
            Err(PolicyViolation::ServerIdMismatch { .. })
        ));
        assert!(matches!(
            p.check_server("https://fremd.de", None),
            Err(PolicyViolation::ServerNotAllowed(_))
        ));
        assert_eq!(p.check_server("https://nas", None).unwrap().zone, Zone::Lan);

        let mut open = Policy::default();
        open.servers.deny_hosts = vec![".evil.example".into()];
        assert!(open.check_server("https://x.evil.example", None).is_err());
        open.servers.allowed_zones = vec![Zone::Internet];
        assert!(matches!(
            open.check_server("https://drucker.local", None),
            Err(PolicyViolation::ZoneNotAllowed { .. })
        ));
    }

    #[test]
    fn zone_rule() {
        let p = policy();
        for target in [
            "https://192.168.0.1/x",
            "https://localhost/x",
            "https://wiki.corp/x",
            "https://srv.company.intern/a",
            "https://[fd00::1]/c",
        ] {
            assert!(
                matches!(
                    p.check_reference(Zone::Internet, target),
                    Err(PolicyViolation::ZoneRule { .. })
                ),
                "{target}"
            );
        }
        assert!(
            p.check_reference(Zone::Internet, "https://cdn.example/c")
                .is_ok()
        );
        assert!(
            p.check_reference(Zone::Intranet, "https://192.168.0.1/x")
                .is_ok()
        );
        assert!(
            p.check_resolved_ip(Zone::Internet, "cdn.example", "10.0.0.1".parse().unwrap())
                .is_err()
        );
        // No HTTP without policy permission, not even private.
        assert!(p.check_transport("http://localhost:8080").is_err());
        assert!(p.check_transport("ftp://company.de").is_err());
    }

    #[test]
    fn methods_steps_bundle_revoke() {
        let p = policy();
        assert!(p.check_auth_method(&AuthMethod::Oidc).is_ok());
        assert!(p.check_auth_method(&AuthMethod::ApiKey).is_err());
        assert_eq!(
            p.usable_auth_methods(&[AuthMethod::ApiKey, AuthMethod::Mtls]),
            vec![AuthMethod::Mtls]
        );

        let ok: InstallStep = KnownStep::Shortcut {
            launch: "default".into(),
            label: None,
            desktop: None,
            component: None,
        }
        .into();
        let driver: InstallStep = KnownStep::KernelDriver {
            driver: "d.sys".into(),
            component: None,
        }
        .into();
        let unknown: InstallStep = serde_json::from_str(r#"{"type":"x-firma-script"}"#).unwrap();
        assert!(p.check_install_steps(std::slice::from_ref(&ok)).is_ok());
        assert!(p.check_install_steps(&[ok.clone(), driver]).is_err());
        assert!(p.check_install_steps(&[ok, unknown]).is_err());

        let created: UtcTime = "2026-11-01T00:00:00Z".parse().unwrap();
        assert!(
            p.check_bundle_age(created, "2026-11-30T00:00:00Z".parse().unwrap())
                .is_ok()
        );
        assert!(
            p.check_bundle_age(created, "2026-12-11T00:00:00Z".parse().unwrap())
                .is_err()
        );
        assert!(
            Policy::default()
                .check_bundle_age(created, "2027-01-15T00:00:00Z".parse().unwrap())
                .is_ok()
        );

        // Automatic removal only for managed servers.
        assert!(p.auto_remove_allowed("https://apps.company.de"));
        assert!(!p.auto_remove_allowed("https://store.example"));
        assert!(!Policy::default().auto_remove_allowed("https://apps.company.de"));
        assert!(p.updates.hide_outdated_start);
        assert_eq!(p.updates.max_active_jobs, Some(2));
        let w = p.updates.window.as_ref().unwrap();
        assert!(w.contains(23 * 60) && w.contains(60) && !w.contains(12 * 60));
        assert_eq!(
            p.updates.background_servers,
            crate::model::BackgroundServers::ManagedOnly
        );
        assert!(!p.ui.server_rating_badges);
        assert!(Policy::default().ui.server_rating_badges);
    }

    #[test]
    fn store_look_rules() {
        let p: Policy = serde_json::from_str("{}").unwrap();
        assert_eq!(p.ui.store_look.level, LookLevel::Full);
        assert_eq!(p.ui.store_look.unverified, LookLevel::Static);
        assert!(p.ui.store_look.video && p.ui.store_look.user_can_change);
        let p: Policy = serde_json::from_str(
            r#"{"ui": {"store_look": {"level": "colors", "video": false, "user_can_change": false}}}"#,
        )
        .unwrap();
        assert_eq!(p.ui.store_look.level, LookLevel::Colors);
        assert!(!p.ui.store_look.video && !p.ui.store_look.user_can_change);
        assert!(LookLevel::Off < LookLevel::Colors && LookLevel::Static < LookLevel::Full);
        assert!(
            serde_json::from_str::<Policy>(r#"{"ui": {"store_look": {"level": "loud"}}}"#).is_err()
        );
    }
}
