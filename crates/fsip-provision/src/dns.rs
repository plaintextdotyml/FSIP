//! Does the domain point to the server? Checked **before** the setup so that the
//! certificate (Let's Encrypt) works. If the record is missing or points elsewhere,
//! the result says exactly what to enter at the domain provider.

use std::net::IpAddr;

use serde::Serialize;

/// Result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DnsState {
    /// All addresses of the domain belong to the server.
    Ok,
    /// No A/AAAA record.
    Missing,
    /// Points to a different machine.
    Elsewhere,
    /// Partly right, partly not (e.g. an old AAAA record).
    Partial,
}

/// A DNS record to enter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Record {
    /// `A` or `AAAA`.
    pub rtype: String,
    /// Full name (`store.example.de`).
    pub name: String,
    /// Short form many providers want (`store`), if derivable.
    pub short: String,
    /// Address.
    pub value: String,
    /// The record is already correct.
    pub done: bool,
}

/// Check result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DnsCheck {
    /// Domain.
    pub domain: String,
    /// Addresses found.
    pub found: Vec<IpAddr>,
    /// Addresses of the server.
    pub expected: Vec<IpAddr>,
    /// Result.
    pub state: DnsState,
    /// Records to enter.
    pub records: Vec<Record>,
}

fn public(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            !(v.is_private() || v.is_loopback() || v.is_link_local() || v.is_unspecified())
        }
        IpAddr::V6(v) => {
            let s = v.segments()[0];
            !(v.is_loopback()
                || v.is_unspecified()
                || (s & 0xfe00) == 0xfc00
                || (s & 0xffc0) == 0xfe80)
        }
    }
}

/// Assesses found against expected addresses.
pub fn evaluate(domain: &str, found: &[IpAddr], expected: &[IpAddr]) -> DnsCheck {
    let mut f: Vec<IpAddr> = Vec::new();
    for ip in found {
        if !f.contains(ip) {
            f.push(*ip);
        }
    }
    let hits = f.iter().filter(|ip| expected.contains(ip)).count();
    let state = if f.is_empty() {
        DnsState::Missing
    } else if hits == f.len() {
        DnsState::Ok
    } else if hits == 0 {
        DnsState::Elsewhere
    } else {
        DnsState::Partial
    };
    let labels: Vec<&str> = domain.split('.').collect();
    let short = if labels.len() > 2 {
        labels[..labels.len() - 2].join(".")
    } else {
        "@".to_owned()
    };
    // Suggestion: the public IPv4 (otherwise the first) and a public IPv6.
    let mut records = Vec::new();
    let v4 = expected
        .iter()
        .find(|ip| ip.is_ipv4() && public(ip))
        .or_else(|| expected.iter().find(|ip| ip.is_ipv4()));
    let v6 = expected.iter().find(|ip| ip.is_ipv6() && public(ip));
    for (rtype, ip) in [("A", v4), ("AAAA", v6)] {
        if let Some(ip) = ip {
            records.push(Record {
                rtype: rtype.to_owned(),
                name: domain.to_owned(),
                short: short.clone(),
                value: ip.to_string(),
                done: f.contains(ip),
            });
        }
    }
    DnsCheck {
        domain: domain.to_owned(),
        found: f,
        expected: expected.to_vec(),
        state,
        records,
    }
}

/// Resolves the domain with this machine's resolver.
pub async fn resolve(domain: &str) -> Vec<IpAddr> {
    match tokio::net::lookup_host((domain, 443)).await {
        Ok(it) => it.map(|a| a.ip()).collect(),
        Err(_) => Vec::new(),
    }
}

/// Expected addresses: the one SSH reached the server at, and the
/// public addresses of its network interfaces.
pub fn expected(peer: IpAddr, nics: &[IpAddr]) -> Vec<IpAddr> {
    let mut v = vec![peer];
    for ip in nics.iter().filter(|ip| public(ip)) {
        if !v.contains(ip) {
            v.push(*ip);
        }
    }
    v
}

/// Checks the domain.
pub async fn check(domain: &str, expected: &[IpAddr]) -> DnsCheck {
    let found = resolve(domain).await;
    evaluate(domain, &found, expected)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn cases() {
        let exp = expected(
            ip("203.0.113.7"),
            &[ip("203.0.113.7"), ip("10.0.0.2"), ip("2001:db8::7")],
        );
        assert_eq!(exp, vec![ip("203.0.113.7"), ip("2001:db8::7")]);
        let ok = evaluate("store.example.de", &[ip("203.0.113.7")], &exp);
        assert_eq!(ok.state, DnsState::Ok);
        assert!(ok.records[0].done);
        assert_eq!(ok.records[0].short, "store");
        let none = evaluate("store.example.de", &[], &exp);
        assert_eq!(none.state, DnsState::Missing);
        assert_eq!(none.records.len(), 2);
        assert_eq!(none.records[0].rtype, "A");
        assert_eq!(none.records[0].value, "203.0.113.7");
        assert_eq!(none.records[1].rtype, "AAAA");
        let other = evaluate("example.de", &[ip("198.51.100.1")], &exp);
        assert_eq!(other.state, DnsState::Elsewhere);
        assert_eq!(other.records[0].short, "@");
        let part = evaluate(
            "a.example.de",
            &[ip("203.0.113.7"), ip("2001:db8::99")],
            &exp,
        );
        assert_eq!(part.state, DnsState::Partial);
    }
}
