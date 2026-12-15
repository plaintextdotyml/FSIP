//! Trusted proxies (load balancer, reverse proxy, CDN) and the real
//! address of the caller from `X-Forwarded-For`.
//!
//! `X-Forwarded-For` can be freely forged. The server therefore believes the header only
//! if the connection comes from a configured proxy, and reads the list from the
//! right: the first entry that is not a configured proxy is the caller.
//! This way a client that sends such a header itself cannot bypass the per-address
//! rate limit.

use std::net::IpAddr;
use std::str::FromStr;

/// Error while reading an address range.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid address range {0:?} (expected e.g. 10.0.0.0/8, 192.168.1.5 or fd00::/8)")]
pub struct CidrError(pub String);

/// An address range (`10.0.0.0/8`, `::1/128`; without `/` a single address).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    net: IpAddr,
    bits: u8,
}

impl FromStr for Cidr {
    type Err = CidrError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || CidrError(s.to_owned());
        let (addr, bits) = match s.trim().split_once('/') {
            Some((a, b)) => (a, Some(b.parse::<u8>().map_err(|_| err())?)),
            None => (s.trim(), None),
        };
        let net: IpAddr = addr.parse().map_err(|_| err())?;
        let max = if net.is_ipv4() { 32 } else { 128 };
        let bits = bits.unwrap_or(max);
        if bits > max {
            return Err(err());
        }
        Ok(Self { net, bits })
    }
}

impl Cidr {
    /// Is `ip` in the range? IPv4-in-IPv6 addresses (`::ffff:a.b.c.d`) count as IPv4.
    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = canonical(ip);
        match (self.net, ip) {
            (IpAddr::V4(n), IpAddr::V4(a)) => prefix_eq(&n.octets(), &a.octets(), self.bits),
            (IpAddr::V6(n), IpAddr::V6(a)) => prefix_eq(&n.octets(), &a.octets(), self.bits),
            _ => false,
        }
    }
}

fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

fn prefix_eq(a: &[u8], b: &[u8], bits: u8) -> bool {
    let full = usize::from(bits / 8);
    let rest = bits % 8;
    if a.get(..full) != b.get(..full) {
        return false;
    }
    if rest == 0 {
        return true;
    }
    let mask = 0xFFu8 << (8 - rest);
    match (a.get(full), b.get(full)) {
        (Some(x), Some(y)) => x & mask == y & mask,
        _ => false,
    }
}

/// List of trusted proxies. Empty = `X-Forwarded-For` is never read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustedProxies(Vec<Cidr>);

impl TrustedProxies {
    /// Trust no one (default: the server sits directly on the network).
    pub fn none() -> Self {
        Self(Vec::new())
    }

    /// Trust everyone: the old behavior of `trust_forwarded = true`. Only if
    /// the server is reachable exclusively via the proxy.
    pub fn any() -> Self {
        Self(vec![
            Cidr {
                net: IpAddr::from([0, 0, 0, 0]),
                bits: 0,
            },
            Cidr {
                net: IpAddr::from([0u16; 8]),
                bits: 0,
            },
        ])
    }

    /// From texts like `["10.0.0.0/8", "127.0.0.1"]`.
    pub fn parse<S: AsRef<str>>(list: &[S]) -> Result<Self, CidrError> {
        list.iter()
            .map(|s| s.as_ref().parse())
            .collect::<Result<Vec<_>, _>>()
            .map(Self)
    }

    /// Is the list empty?
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Is `ip` a configured proxy?
    pub fn contains(&self, ip: IpAddr) -> bool {
        self.0.iter().any(|c| c.contains(ip))
    }

    /// Address of the caller: `peer` is the peer of the TCP connection,
    /// `forwarded_for` the content of all `X-Forwarded-For` headers (comma-separated).
    pub fn client_ip(&self, peer: IpAddr, forwarded_for: Option<&str>) -> IpAddr {
        let peer = canonical(peer);
        if !self.contains(peer) {
            return peer;
        }
        let Some(list) = forwarded_for else {
            return peer;
        };
        let mut last = peer;
        for hop in list.rsplit(',') {
            let Ok(ip) = strip_port(hop.trim()).parse::<IpAddr>() else {
                // Unreadable entry: the last trusted hop is the best information.
                return last;
            };
            let ip = canonical(ip);
            if !self.contains(ip) {
                return ip;
            }
            last = ip;
        }
        last
    }
}

/// Removes a port (`1.2.3.4:5678`, `[::1]:80`) that some proxies append.
fn strip_port(s: &str) -> &str {
    if let Some(rest) = s.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    match s.split_once(':') {
        Some((host, port)) if !port.contains(':') => host,
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn areas() {
        let c: Cidr = "10.0.0.0/8".parse().unwrap();
        assert!(c.contains(ip("10.1.2.3")));
        assert!(c.contains(ip("::ffff:10.1.2.3")));
        assert!(!c.contains(ip("11.0.0.1")));
        let c: Cidr = "192.168.1.128/25".parse().unwrap();
        assert!(c.contains(ip("192.168.1.200")));
        assert!(!c.contains(ip("192.168.1.100")));
        let c: Cidr = "fd00::/8".parse().unwrap();
        assert!(c.contains(ip("fd12::1")));
        assert!(!c.contains(ip("10.0.0.1")));
        for bad in ["10.0.0.0/33", "x", "1.2.3.4/a", "::/129"] {
            assert!(bad.parse::<Cidr>().is_err(), "{bad}");
        }
    }

    #[test]
    fn read_from_the_right_and_unforgeable() {
        let t = TrustedProxies::parse(&["10.0.0.0/8"]).unwrap();
        // Connected directly: the header is ignored.
        assert_eq!(
            t.client_ip(ip("203.0.113.9"), Some("1.1.1.1")),
            ip("203.0.113.9")
        );
        // Via the proxy: the rightmost foreign entry; the left entry forged by the
        // client does not count.
        assert_eq!(
            t.client_ip(ip("10.0.0.2"), Some("6.6.6.6, 198.51.100.7, 10.0.0.3")),
            ip("198.51.100.7")
        );
        assert_eq!(t.client_ip(ip("10.0.0.2"), None), ip("10.0.0.2"));
        assert_eq!(
            t.client_ip(ip("10.0.0.2"), Some("198.51.100.7:4444")),
            ip("198.51.100.7")
        );
        assert_eq!(
            t.client_ip(ip("10.0.0.2"), Some("nonsense, 10.0.0.9")),
            ip("10.0.0.9")
        );
        let none = TrustedProxies::none();
        assert_eq!(
            none.client_ip(ip("10.0.0.2"), Some("1.1.1.1")),
            ip("10.0.0.2")
        );
        assert_eq!(
            TrustedProxies::any().client_ip(ip("10.0.0.2"), Some("1.1.1.1, 2.2.2.2")),
            ip("1.1.1.1")
        );
    }
}
