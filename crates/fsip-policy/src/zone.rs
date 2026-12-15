//! Network zones and the zone rule (client guide §2.6): a server on the internet MUST NOT
//! send the client to addresses on the local network or intranet.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};

/// Network zone of an address, from inside to outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    /// This machine (`localhost`, `127.0.0.0/8`, `::1`).
    Loopback,
    /// Local network (private, link-local, CGNAT addresses, ULA).
    Lan,
    /// Intranet (names without a dot, internal suffixes like `.local`, `.internal`, `.corp`).
    Intranet,
    /// Internet.
    Internet,
}

impl Zone {
    /// All zones.
    pub const ALL: [Zone; 4] = [Zone::Loopback, Zone::Lan, Zone::Intranet, Zone::Internet];

    /// May a server in this zone point to an address in zone `target`?
    ///
    /// Only internet → (loopback | LAN | intranet) is forbidden.
    pub fn may_reference(self, target: Zone) -> bool {
        !(self == Zone::Internet && target != Zone::Internet)
    }

    /// Non-public zone?
    pub fn is_private(self) -> bool {
        self != Zone::Internet
    }
}

/// Default suffixes for internal names (assumption; extendable via policy).
pub const DEFAULT_INTRANET_SUFFIXES: &[&str] = &[
    "local",
    "lan",
    "internal",
    "intranet",
    "corp",
    "home",
    "home.arpa",
    "localdomain",
];

/// Zone of an IPv4 address.
pub fn classify_ipv4(ip: Ipv4Addr) -> Zone {
    let o = ip.octets();
    if ip.is_loopback() {
        Zone::Loopback
    } else if ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || o[0] == 0
        || (o[0] == 100 && (64..128).contains(&o[1]))
    {
        Zone::Lan
    } else {
        Zone::Internet
    }
}

/// Zone of an IPv6 address.
pub fn classify_ipv6(ip: Ipv6Addr) -> Zone {
    if ip.is_loopback() {
        return Zone::Loopback;
    }
    if let Some(v4) = ip.to_ipv4_mapped() {
        return classify_ipv4(v4);
    }
    let first = ip.segments()[0];
    if ip.is_unspecified() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 {
        Zone::Lan
    } else {
        Zone::Internet
    }
}

/// Zone of an IP address (also for the check after DNS resolution).
pub fn classify_ip(ip: IpAddr) -> Zone {
    match ip {
        IpAddr::V4(v4) => classify_ipv4(v4),
        IpAddr::V6(v6) => classify_ipv6(v6),
    }
}

/// Zone of a host name or IP value (without DNS resolution).
pub fn classify_host(host: &str, extra_intranet_suffixes: &[String]) -> Zone {
    let h = host
        .trim_end_matches('.')
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if let Ok(ip) = h.parse::<IpAddr>() {
        return classify_ip(ip);
    }
    if h == "localhost" || h.ends_with(".localhost") {
        return Zone::Loopback;
    }
    if !h.contains('.') {
        return Zone::Intranet;
    }
    let suffix_match = |s: &str| {
        let s = s.trim_start_matches('.').to_ascii_lowercase();
        h == s || h.ends_with(&format!(".{s}"))
    };
    if DEFAULT_INTRANET_SUFFIXES.iter().any(|s| suffix_match(s))
        || extra_intranet_suffixes.iter().any(|s| suffix_match(s))
    {
        return Zone::Intranet;
    }
    Zone::Internet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classification() {
        let c = |h| classify_host(h, &[]);
        assert_eq!(c("localhost"), Zone::Loopback);
        assert_eq!(c("127.0.0.5"), Zone::Loopback);
        assert_eq!(c("[::1]"), Zone::Loopback);
        assert_eq!(c("10.1.2.3"), Zone::Lan);
        assert_eq!(c("172.20.0.1"), Zone::Lan);
        assert_eq!(c("192.168.0.10"), Zone::Lan);
        assert_eq!(c("169.254.1.1"), Zone::Lan);
        assert_eq!(c("100.100.1.1"), Zone::Lan);
        assert_eq!(c("fd00::1"), Zone::Lan);
        assert_eq!(c("fe80::1"), Zone::Lan);
        assert_eq!(c("::ffff:192.168.1.1"), Zone::Lan);
        assert_eq!(c("nas"), Zone::Intranet);
        assert_eq!(c("drucker.local"), Zone::Intranet);
        assert_eq!(c("wiki.corp"), Zone::Intranet);
        assert_eq!(c("8.8.8.8"), Zone::Internet);
        assert_eq!(c("company.de"), Zone::Internet);
        assert_eq!(
            classify_host("apps.company.intern", &["company.intern".into()]),
            Zone::Intranet
        );
        assert!(!Zone::Internet.may_reference(Zone::Lan));
        assert!(Zone::Intranet.may_reference(Zone::Internet));
        assert!(Zone::Lan.may_reference(Zone::Intranet));
    }
}
