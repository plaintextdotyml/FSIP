//! FSIP links (spec §4 "Links to servers and items", change 2027-01-J).
//!
//! A link is only a request to open something: `fsip://<host>[:<port>]/<action>[?sid=…][#…]`.
//! The parser is deliberately strict: fixed lengths, only ASCII after conversion to
//! Punycode, no user info, no whitespace, no control characters, no percent
//! encoding in the host. It never makes a network request.
//!
//! ```
//! use fsip_protocol::link::{FsipLink, LinkAction, LinkSecret};
//! let l = FsipLink::parse("fsip://store.example.de/unlock#c1.ABCD-EFGH-JKLM").unwrap();
//! assert_eq!(l.host, "store.example.de");
//! assert_eq!(l.action, LinkAction::Unlock);
//! assert!(matches!(l.secret, Some(LinkSecret::Code(_))));
//! assert!(FsipLink::parse("fsip://user@store.example.de/").is_err());
//! ```

use std::fmt;

use base64::Engine as _;

/// Maximum length of a link in characters (spec §4).
pub const MAX_LINK_LEN: usize = 1024;
/// Maximum length of a code in the link (after `c1.`).
pub const MAX_CODE_LEN: usize = 128;
/// Maximum length of an item ID in the link.
pub const MAX_ITEM_LEN: usize = 200;

/// What the link wants to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkAction {
    /// Show the store (also empty and unknown actions).
    Store,
    /// Product page.
    Item(String),
    /// Offer access (secret in the fragment).
    Unlock,
}

/// Secret from the fragment.
#[derive(Clone, PartialEq, Eq)]
pub enum LinkSecret {
    /// `s1.`: link secret for an access area (`spaces@1`, 32 bytes).
    Space([u8; 32]),
    /// `c1.`: redeem code (spec §8).
    Code(String),
}

impl fmt::Debug for LinkSecret {
    // Secrets never appear in logs (spec §4.7).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Space(_) => f.write_str("LinkSecret::Space(…)"),
            Self::Code(_) => f.write_str("LinkSecret::Code(…)"),
        }
    }
}

/// Reason a link was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// Longer than [`MAX_LINK_LEN`].
    #[error("link too long")]
    TooLong,
    /// No `fsip://`.
    #[error("not an fsip link")]
    Scheme,
    /// Whitespace or control characters.
    #[error("link contains spaces or control characters")]
    Characters,
    /// `user@host`.
    #[error("link contains user information")]
    UserInfo,
    /// Host missing or invalid.
    #[error("invalid host")]
    Host,
    /// Port invalid.
    #[error("invalid port")]
    Port,
    /// Structure of the path, query or fragment.
    #[error("invalid link structure")]
    Structure,
    /// `sid` is not 64 hex characters.
    #[error("invalid server id in link")]
    ServerId,
    /// Unknown version or broken secret.
    #[error("unknown or invalid secret")]
    Secret,
}

/// A checked link.
#[derive(Clone, PartialEq, Eq)]
pub struct FsipLink {
    /// Host in ASCII (Punycode), lowercase.
    pub host: String,
    /// Port, if given.
    pub port: Option<u16>,
    /// Action.
    pub action: LinkAction,
    /// Expected server ID (lowercase hex), only to detect a mismatch.
    pub sid: Option<String>,
    /// Secret.
    pub secret: Option<LinkSecret>,
}

impl fmt::Debug for FsipLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FsipLink")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("action", &self.action)
            .field("sid", &self.sid)
            .field("secret", &self.secret)
            .finish()
    }
}

impl FsipLink {
    /// Checks and splits a link. Takes the text exactly as it came (no
    /// cleanup, no trimming): a link with whitespace is not a link.
    pub fn parse(input: &str) -> Result<Self, LinkError> {
        if input.chars().count() > MAX_LINK_LEN {
            return Err(LinkError::TooLong);
        }
        if input
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || is_invisible(c))
        {
            return Err(LinkError::Characters);
        }
        let rest = strip_scheme(input).ok_or(LinkError::Scheme)?;
        // Split off the fragment first (must not contain `?` or `/`).
        let (rest, fragment) = match rest.split_once('#') {
            Some((a, b)) => (a, Some(b)),
            None => (rest, None),
        };
        let (rest, query) = match rest.split_once('?') {
            Some((a, b)) => (a, Some(b)),
            None => (rest, None),
        };
        let (authority, path) = match rest.split_once('/') {
            Some((a, p)) => (a, p),
            None => (rest, ""),
        };
        if authority.contains('@') {
            return Err(LinkError::UserInfo);
        }
        let (host, port) = split_port(authority)?;
        let host = ascii_host(host)?;
        let action = parse_action(path)?;
        let sid = match query {
            None => None,
            Some(q) => Some(parse_query(q)?),
        };
        let secret = match fragment {
            None => None,
            Some(f) => Some(parse_secret(f)?),
        };
        if secret.is_some() && action != LinkAction::Unlock {
            return Err(LinkError::Structure);
        }
        Ok(Self {
            host,
            port,
            action,
            sid,
            secret,
        })
    }

    /// Host with port as the client uses it for `https://…/.well-known/fsip.json`.
    pub fn authority(&self) -> String {
        match self.port {
            Some(p) => format!("{}:{p}", self.host),
            None => self.host.clone(),
        }
    }

    /// Base URL of the server (`https://host[:port]`).
    pub fn origin(&self) -> String {
        format!("https://{}", self.authority())
    }

    /// Link without the secret (for display and logs).
    pub fn redacted(&self) -> String {
        let action = match &self.action {
            LinkAction::Store => "store".to_owned(),
            LinkAction::Item(i) => format!("item/{i}"),
            LinkAction::Unlock => "unlock".to_owned(),
        };
        let mut s = format!("fsip://{}/{action}", self.authority());
        if let Some(sid) = &self.sid {
            s.push_str("?sid=");
            s.push_str(sid);
        }
        s
    }

    /// Link for a code (Studio, CLI): `fsip://host/unlock#c1.<CODE>`.
    pub fn for_code(authority: &str, code: &str, sid: Option<&str>) -> String {
        let mut s = format!("fsip://{authority}/unlock");
        if let Some(sid) = sid {
            s.push_str("?sid=");
            s.push_str(sid);
        }
        s.push_str("#c1.");
        s.push_str(code);
        s
    }
}

fn is_invisible(c: char) -> bool {
    matches!(c as u32,
        0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x2069 | 0xFEFF | 0xE0000..=0xE007F)
}

fn strip_scheme(s: &str) -> Option<&str> {
    let (scheme, rest) = s.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("fsip") {
        return None;
    }
    rest.strip_prefix("//")
}

fn split_port(a: &str) -> Result<(&str, Option<u16>), LinkError> {
    if a.starts_with('[') {
        // There are no IP literals (IPv6) in links.
        return Err(LinkError::Host);
    }
    match a.rsplit_once(':') {
        None => Ok((a, None)),
        Some((h, p)) => {
            if p.is_empty() || p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(LinkError::Port);
            }
            let n: u16 = p.parse().map_err(|_| LinkError::Port)?;
            if n == 0 {
                return Err(LinkError::Port);
            }
            Ok((h, Some(n)))
        }
    }
}

/// Host per IDNA (UTS 46) in ASCII; only letters, digits, `-`, `.`.
fn ascii_host(h: &str) -> Result<String, LinkError> {
    if h.is_empty() || h.len() > 253 || h.contains('%') {
        return Err(LinkError::Host);
    }
    let ascii = idna::domain_to_ascii_strict(h).map_err(|_| LinkError::Host)?;
    if ascii.is_empty()
        || ascii.len() > 253
        || ascii.starts_with('.')
        || ascii.ends_with('.')
        || ascii.contains("..")
        || !ascii
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
    {
        return Err(LinkError::Host);
    }
    if ascii
        .split('.')
        .any(|l| l.is_empty() || l.len() > 63 || l.starts_with('-') || l.ends_with('-'))
    {
        return Err(LinkError::Host);
    }
    Ok(ascii)
}

fn parse_action(path: &str) -> Result<LinkAction, LinkError> {
    if path.contains('%') || path.contains('\\') {
        return Err(LinkError::Structure);
    }
    let path = path.strip_suffix('/').unwrap_or(path);
    if path.is_empty() || path == "store" {
        return Ok(LinkAction::Store);
    }
    if path == "unlock" {
        return Ok(LinkAction::Unlock);
    }
    if let Some(id) = path.strip_prefix("item/") {
        if valid_item(id) {
            return Ok(LinkAction::Item(id.to_owned()));
        }
        return Err(LinkError::Structure);
    }
    // Unknown actions count as `store`, but only simple words.
    if path.len() <= 64
        && path
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'/')
    {
        return Ok(LinkAction::Store);
    }
    Err(LinkError::Structure)
}

fn valid_item(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_ITEM_LEN
        && s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
        && !s.contains("..")
}

fn parse_query(q: &str) -> Result<String, LinkError> {
    // Exactly one parameter: `sid`.
    let v = q.strip_prefix("sid=").ok_or(LinkError::Structure)?;
    if v.len() != 64 || !v.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(LinkError::ServerId);
    }
    Ok(v.to_ascii_lowercase())
}

fn parse_secret(f: &str) -> Result<LinkSecret, LinkError> {
    if let Some(s) = f.strip_prefix("s1.") {
        if s.len() != 43 {
            return Err(LinkError::Secret);
        }
        let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(s)
            .map_err(|_| LinkError::Secret)?;
        let arr: [u8; 32] = raw.try_into().map_err(|_| LinkError::Secret)?;
        return Ok(LinkSecret::Space(arr));
    }
    if let Some(c) = f.strip_prefix("c1.") {
        if c.is_empty()
            || c.len() > MAX_CODE_LEN
            || !c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(LinkError::Secret);
        }
        return Ok(LinkSecret::Code(c.to_owned()));
    }
    Err(LinkError::Secret)
}

/// Normalizes a redeem code like license keys (spec §8): remove spaces and
/// hyphens, uppercase. `None` for other characters or a wrong length.
pub fn normalize_code(code: &str) -> Option<String> {
    let n: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    (!n.is_empty() && n.len() <= MAX_CODE_LEN && n.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> FsipLink {
        FsipLink::parse(s).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    #[test]
    fn actions() {
        assert_eq!(ok("fsip://store.example.de").action, LinkAction::Store);
        assert_eq!(ok("fsip://store.example.de/").action, LinkAction::Store);
        assert_eq!(ok("FSIP://Store.Example.DE/store").host, "store.example.de");
        assert_eq!(
            ok("fsip://s.example/item/example.lantern.snake").action,
            LinkAction::Item("example.lantern.snake".into())
        );
        // Unknown action → store.
        assert_eq!(ok("fsip://s.example/news/latest").action, LinkAction::Store);
        let l = ok(
            "fsip://s.example:8443/unlock?sid=ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789#c1.ab12-CD34",
        );
        assert_eq!(l.port, Some(8443));
        assert_eq!(l.sid.as_deref().map(str::len), Some(64));
        assert!(l.sid.as_deref().is_some_and(|s| s.starts_with("abcdef")));
        assert_eq!(l.secret, Some(LinkSecret::Code("ab12-CD34".into())));
        assert_eq!(
            l.redacted(),
            format!(
                "fsip://s.example:8443/unlock?sid={}",
                l.sid.clone().unwrap_or_default()
            )
        );
        assert!(!format!("{l:?}").contains("ab12"));
        let s1 = format!("fsip://s.example/unlock#s1.{}", "A".repeat(43));
        assert!(matches!(ok(&s1).secret, Some(LinkSecret::Space(_))));
    }

    #[test]
    fn attacks() {
        let bad = [
            "https://store.example.de/",
            "fsip:store.example.de",
            "fsip://user@store.example.de/",
            "fsip://user:pw@store.example.de/",
            "fsip://store.example.de /",
            "fsip://store.example.de/ unlock",
            "fsip://store.example.de/\u{202E}kcolnu",
            "fsip://store.exa\u{200B}mple.de/",
            "fsip://store.example.de/unlock\n#c1.AB",
            "fsip://store.example.de/unlock#c9.AB",
            "fsip://store.example.de/unlock#s1.short",
            "fsip://store.example.de/unlock#c1.AB;rm -rf",
            "fsip://store.example.de/unlock#c1.$(id)",
            "fsip://store.example.de/unlock#c1.A%20B",
            "fsip://store.example.de/store#c1.AB",
            "fsip://store.example.de/unlock?sid=xyz",
            "fsip://store.example.de/unlock?sid=00&x=1",
            "fsip://store.example.de/unlock?redirect=https://evil",
            "fsip://store.example.de:0/",
            "fsip://store.example.de:99999/",
            "fsip://store.example.de:-1/",
            "fsip://[::1]/",
            "fsip://store%2eexample.de/",
            "fsip:///unlock",
            "fsip://store.example.de/item/../../etc",
            "fsip://store.example.de/item/A B",
            "fsip://store.example.de/item/%2e%2e",
            "fsip://store.example.de/..%2f..%2f",
            "fsip://-bad.example/",
            "fsip://a..b/",
            "fsip://store.example.de/a\\b",
            "fsip://\u{0000}store/",
        ];
        for b in bad {
            assert!(FsipLink::parse(b).is_err(), "accepted: {b:?}");
        }
        let long = format!("fsip://s.example/item/{}", "a".repeat(2000));
        assert_eq!(FsipLink::parse(&long), Err(LinkError::TooLong));
    }

    #[test]
    fn idn_as_punycode() {
        let l = ok("fsip://bücher.example/");
        assert_eq!(l.host, "xn--bcher-kva.example");
        // Mixed scripts are not prettified, only converted.
        let l = ok("fsip://аpple.example/");
        assert!(l.host.starts_with("xn--"));
    }

    #[test]
    fn normalize_codes() {
        assert_eq!(
            normalize_code("ab12-cd34 ef").as_deref(),
            Some("AB12CD34EF")
        );
        assert_eq!(normalize_code("--"), None);
        assert_eq!(normalize_code("AB;CD"), None);
        assert_eq!(
            FsipLink::for_code("s.example", "AB12", None),
            "fsip://s.example/unlock#c1.AB12"
        );
    }
}
