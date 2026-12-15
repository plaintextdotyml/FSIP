//! Version negotiation (spec §1, spec §2, spec §4).

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

/// Version of the specification this implementation implements.
pub const SPEC_VERSION: &str = "2027-01";

/// All supported versions, newest first.
pub const SUPPORTED_SPEC_VERSIONS: &[&str] = &[SPEC_VERSION];

/// HTTP header for the negotiated version (spec §4).
pub const HEADER_FSIP_VERSION: &str = "FSIP-Version";

/// HTTP header for the client's name and version (spec §12).
pub const HEADER_FSIP_CLIENT: &str = "FSIP-Client";

/// Query parameter for chunk access grants (spec §7).
pub const QUERY_FSIP_GRANT: &str = "fsip_grant";

/// Fixed URL of the server manifest (spec §3).
pub const WELL_KNOWN_PATH: &str = "/.well-known/fsip.json";

/// Picks the highest common version (spec §4).
///
/// Versions are `YYYY-MM` and therefore sortable lexicographically.
///
/// ```
/// use fsip_protocol::version::negotiate;
/// let server = vec!["2026-07".to_string(), "2027-01".to_string()];
/// assert_eq!(negotiate(&server, &["2027-01"]), Some("2027-01"));
/// assert_eq!(negotiate(&server, &["2028-01"]), None);
/// ```
pub fn negotiate<'a>(server: &[String], client: &[&'a str]) -> Option<&'a str> {
    client
        .iter()
        .copied()
        .filter(|c| server.iter().any(|s| s == c))
        .max()
}

/// Error while reading a profile requirement.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid profile requirement: {0}")]
pub struct RequirementParseError(pub String);

/// Profile requirement from `requires`, e.g. `core@1`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProfileRequirement {
    /// Profile or module name.
    pub name: String,
    /// Version.
    pub version: u32,
}

impl FromStr for ProfileRequirement {
    type Err = RequirementParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (name, ver) = s
            .split_once('@')
            .ok_or_else(|| RequirementParseError(s.into()))?;
        let version = ver.parse().map_err(|_| RequirementParseError(s.into()))?;
        if name.is_empty() {
            return Err(RequirementParseError(s.into()));
        }
        Ok(Self {
            name: name.to_owned(),
            version,
        })
    }
}

impl fmt::Display for ProfileRequirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.name, self.version)
    }
}

/// Capabilities of a client: profile → highest supported version.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientCapabilities {
    /// Supported versions of the spec.
    pub spec_versions: Vec<&'static str>,
    /// Supported profiles and modules.
    pub profiles: BTreeMap<String, u32>,
}

impl ClientCapabilities {
    /// Only `core@1` and the spec versions of this implementation.
    pub fn core_only() -> Self {
        let mut profiles = BTreeMap::new();
        profiles.insert("core".to_owned(), 1);
        Self {
            spec_versions: SUPPORTED_SPEC_VERSIONS.to_vec(),
            profiles,
        }
    }

    /// Adds a profile.
    pub fn with_profile(mut self, name: &str, version: u32) -> Self {
        self.profiles.insert(name.to_owned(), version);
        self
    }

    /// Does the client satisfy the requirement?
    pub fn satisfies(&self, req: &ProfileRequirement) -> bool {
        self.profiles
            .get(&req.name)
            .is_some_and(|v| *v >= req.version)
    }
}

/// Result of the negotiation with a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compatibility {
    /// Usable with this version.
    Compatible {
        /// Chosen version (header `FSIP-Version`).
        spec_version: &'static str,
    },
    /// No common version (spec §4: "This server needs a different client version").
    NoCommonVersion,
    /// The server requires profiles the client does not know (spec §2: "not supported").
    MissingProfiles(Vec<String>),
}

/// Checks the version and `requires` of a server manifest.
pub fn check_compatibility(
    server_versions: &[String],
    requires: &[String],
    client: &ClientCapabilities,
) -> Compatibility {
    let Some(spec_version) = negotiate(server_versions, &client.spec_versions) else {
        return Compatibility::NoCommonVersion;
    };
    let missing: Vec<String> = requires
        .iter()
        .filter(|r| match r.parse::<ProfileRequirement>() {
            Ok(req) => !client.satisfies(&req),
            Err(_) => true,
        })
        .cloned()
        .collect();
    if missing.is_empty() {
        Compatibility::Compatible { spec_version }
    } else {
        Compatibility::MissingProfiles(missing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requirements() {
        let caps = ClientCapabilities::core_only().with_profile("auth", 1);
        let v = vec!["2027-01".to_string()];
        assert_eq!(
            check_compatibility(&v, &["core@1".into(), "auth@1".into()], &caps),
            Compatibility::Compatible {
                spec_version: "2027-01"
            }
        );
        assert_eq!(
            check_compatibility(&v, &["commerce@1".into()], &caps),
            Compatibility::MissingProfiles(vec!["commerce@1".into()])
        );
        assert_eq!(
            check_compatibility(&["2030-01".into()], &[], &caps),
            Compatibility::NoCommonVersion
        );
        assert!("core".parse::<ProfileRequirement>().is_err());
    }
}
