//! Check against the root's `origins` (spec §4).

/// Default HTTPS port.
pub const HTTPS_DEFAULT_PORT: u16 = 443;

/// Is `host[:port]` listed in `origins`?
///
/// Case-insensitive comparison; a trailing dot is ignored.
/// An entry without a port matches only the default port 443 (or `port == None`),
/// an entry with a port only exactly that port.
///
/// ```
/// use fsip_trust::origins::origin_allowed;
/// let o = vec!["company.de".to_string(), "apps.company.de:8443".to_string()];
/// assert!(origin_allowed(&o, "Company.DE", None));
/// assert!(origin_allowed(&o, "company.de", Some(443)));
/// assert!(origin_allowed(&o, "apps.company.de", Some(8443)));
/// assert!(!origin_allowed(&o, "apps.company.de", None));
/// assert!(!origin_allowed(&o, "evil.de", None));
/// ```
pub fn origin_allowed(origins: &[String], host: &str, port: Option<u16>) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let port = port.unwrap_or(HTTPS_DEFAULT_PORT);
    origins.iter().any(|o| {
        let (oh, op) = match o.rsplit_once(':') {
            Some((h, p)) => match p.parse::<u16>() {
                Ok(p) => (h, p),
                Err(_) => return false,
            },
            None => (o.as_str(), HTTPS_DEFAULT_PORT),
        };
        oh.eq_ignore_ascii_case(&host) && op == port
    })
}
