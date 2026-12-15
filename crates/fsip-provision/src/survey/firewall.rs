//! Firewall: ufw, firewalld or custom nftables rules.

use serde::Serialize;

/// Which firewall is active.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Firewall {
    /// None detected.
    #[default]
    None,
    /// ufw.
    Ufw {
        /// Enabled.
        active: bool,
        /// Allowed ports/services (`22/tcp`, `80,443/tcp`, `OpenSSH` …).
        allowed: Vec<String>,
    },
    /// firewalld.
    Firewalld {
        /// Running.
        active: bool,
        /// Allowed services (`ssh`, `http` …).
        services: Vec<String>,
        /// Allowed ports (`8080/tcp` …).
        ports: Vec<String>,
    },
    /// Custom nftables rules with an input filter.
    Nftables {
        /// Ports from `dport` rules.
        ports: Vec<String>,
    },
}

impl Firewall {
    /// Filters incoming connections?
    pub fn active(&self) -> bool {
        match self {
            Self::None => false,
            Self::Ufw { active, .. } | Self::Firewalld { active, .. } => *active,
            Self::Nftables { .. } => true,
        }
    }

    /// Is `port` probably allowed?
    pub fn allows(&self, port: u16) -> bool {
        let p = port.to_string();
        let svc = match port {
            22 => "ssh",
            80 => "http",
            443 => "https",
            _ => "",
        };
        let hit = |s: &String| {
            let s = s.to_lowercase();
            let head = s.split('/').next().unwrap_or_default();
            head.split(',').any(|x| x == p)
                || (!svc.is_empty() && (s == svc || s.contains(svc)))
                || (port == 22 && s.contains("openssh"))
                || (matches!(port, 80 | 443)
                    && (s.contains("nginx full")
                        || s.contains("apache full")
                        || s.contains("www full")))
        };
        match self {
            Self::None => true,
            Self::Ufw { active, allowed } => !active || allowed.iter().any(hit),
            Self::Firewalld {
                active,
                services,
                ports,
            } => !active || services.iter().any(hit) || ports.iter().any(hit),
            Self::Nftables { ports } => ports.iter().any(|x| x == &p),
        }
    }
}

/// Reads the `ufw`, `firewalld` and `nft` sections of the survey.
pub fn parse(ufw: &str, firewalld: &str, nft: &str) -> Firewall {
    if ufw.lines().any(|l| l.starts_with("Status:")) {
        let active = ufw.lines().any(|l| l.trim() == "Status: active");
        let mut allowed = Vec::new();
        for l in ufw.lines() {
            if let Some((what, rest)) = l.split_once(" ALLOW") {
                let _ = rest;
                let w = what.trim().trim_end_matches("(v6)").trim().to_owned();
                if !w.is_empty() && !allowed.contains(&w) {
                    allowed.push(w);
                }
            }
        }
        if active || !nft_has_filter(nft) {
            return Firewall::Ufw { active, allowed };
        }
    }
    let mut lines = firewalld.lines().map(str::trim).filter(|l| !l.is_empty());
    if let Some(state) = lines.next() {
        if state == "running" || state == "not running" {
            let services = lines
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            let ports = lines
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            if state == "running" {
                return Firewall::Firewalld {
                    active: true,
                    services,
                    ports,
                };
            }
        }
    }
    if nft_has_filter(nft) {
        let mut ports = Vec::new();
        for l in nft.lines() {
            if let Some(rest) = l.split("dport").nth(1) {
                let rest = rest.trim().trim_start_matches('{');
                for p in rest
                    .split([',', ' ', '}'])
                    .filter(|x| x.chars().all(|c| c.is_ascii_digit()) && !x.is_empty())
                {
                    if !ports.contains(&p.to_owned()) {
                        ports.push(p.to_owned());
                    }
                }
            }
        }
        return Firewall::Nftables { ports };
    }
    Firewall::None
}

fn nft_has_filter(nft: &str) -> bool {
    nft.contains("hook input") && nft.contains("policy drop")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ufw_active() {
        let u = "Status: active\n\nTo                         Action      From\n--                         ------      ----\nOpenSSH                    ALLOW       Anywhere\n80,443/tcp                 ALLOW       Anywhere\nOpenSSH (v6)               ALLOW       Anywhere (v6)\n";
        let f = parse(u, "", "");
        assert!(f.active());
        assert!(f.allows(22));
        assert!(f.allows(443));
        assert!(!f.allows(8444));
        assert_eq!(
            f,
            Firewall::Ufw {
                active: true,
                allowed: vec!["OpenSSH".into(), "80,443/tcp".into()]
            }
        );
    }

    #[test]
    fn firewalld_and_nft() {
        let f = parse("", "running\nssh dhcpv6-client\n8080/tcp\n", "");
        assert!(f.allows(22));
        assert!(!f.allows(443));
        assert!(f.allows(8080));
        let n = parse(
            "",
            "",
            "\t\tchain input {\n\t\ttype filter hook input priority 0; policy drop;\n\t\ttcp dport { 22, 443 } accept\n",
        );
        assert_eq!(
            n,
            Firewall::Nftables {
                ports: vec!["22".into(), "443".into()]
            }
        );
        assert!(!n.allows(80));
        assert_eq!(
            parse("Status: inactive\n", "", ""),
            Firewall::Ufw {
                active: false,
                allowed: vec![]
            }
        );
        assert!(!parse("", "not running\n", "").active());
    }
}
