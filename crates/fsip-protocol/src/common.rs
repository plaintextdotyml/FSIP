//! Common building blocks (`common.schema.json`).

use std::collections::BTreeMap;
use std::fmt;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::enums::{Arch, Os, PriceType, SellerRole};
use crate::error::ProtocolError;
use crate::hash::Sha256Hash;

/// Stable ID of an item (spec §1, reverse DNS recommended).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemId(pub String);

impl ItemId {
    /// Neue ID.
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    /// Als String.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Prefix for environment variables (spec §7): uppercase, `.`/`-` → `_`, plus `_`.
    ///
    /// ```
    /// use fsip_protocol::ItemId;
    /// assert_eq!(ItemId::new("de.my-studio.app").env_prefix(), "DE_MY_STUDIO_APP_");
    /// ```
    pub fn env_prefix(&self) -> String {
        let mut s: String = self
            .0
            .chars()
            .map(|c| match c {
                '.' | '-' => '_',
                c => c.to_ascii_uppercase(),
            })
            .collect();
        s.push('_');
        s
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ItemId({})", self.0)
    }
}

impl From<&str> for ItemId {
    fn from(s: &str) -> Self {
        Self(s.to_owned())
    }
}

/// A value or a list of them (e.g. `endpoints.chunks`, filters).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OneOrMany<T> {
    /// Single value.
    One(T),
    /// List.
    Many(Vec<T>),
}

impl<T> OneOrMany<T> {
    /// As a slice-like list.
    pub fn as_slice(&self) -> &[T] {
        match self {
            Self::One(v) => std::slice::from_ref(v),
            Self::Many(v) => v.as_slice(),
        }
    }

    /// Converts into a `Vec`.
    pub fn into_vec(self) -> Vec<T> {
        match self {
            Self::One(v) => vec![v],
            Self::Many(v) => v,
        }
    }
}

/// Reference to a file in the snapshot: hash and version (spec §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    /// SHA-256 of the served bytes.
    pub hash: Sha256Hash,
    /// Version of the file; MUST NOT decrease (spec §4).
    pub version: u64,
}

/// Target platform (`os`/`arch`, spec §7).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformTarget {
    /// Operating system.
    pub os: Os,
    /// Architecture.
    pub arch: Arch,
    /// Minimum operating system version.
    pub min_os: Option<String>,
}

/// Price (spec §8). Amounts are decimal strings with a dot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Price {
    /// Amount, e.g. `"19.99"`.
    pub amount: String,
    /// ISO 4217 currency.
    pub currency: String,
    /// Price type.
    pub price_type: PriceType,
    /// Lowest price of the last 30 days for discounts (change 2027-01-I).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_lowest: Option<String>,
    /// Personalized price (notice required).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personalised: Option<bool>,
}

/// Seller (spec §8, §10).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Seller {
    /// Name.
    pub name: String,
    /// Address.
    pub address: Option<String>,
    /// E-Mail.
    pub email: Option<String>,
    /// Phone.
    pub phone: Option<String>,
    /// Other contact.
    pub contact: Option<String>,
    /// Role.
    pub role: Option<SellerRole>,
    /// VAT ID.
    pub vat_id: Option<String>,
}

/// Device binding (`cnf`, spec §8).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Cnf {
    /// JWK thumbprint (DPoP, RFC 7638).
    pub jkt: Option<String>,
    /// Certificate thumbprint (mTLS).
    #[serde(rename = "x5t#S256")]
    pub x5t_s256: Option<String>,
}

/// A filter building block (spec §6). Several keys are combined with AND.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FilterTerm {
    /// Tag.
    pub tag: Option<String>,
    /// Item kind.
    pub kind: Option<String>,
    /// Category.
    pub category: Option<String>,
    /// Filter values: name → value.
    pub facet: Option<BTreeMap<String, String>>,
}

/// Filter (spec §6): one building block or a list (AND).
pub type Filter = OneOrMany<FilterTerm>;

/// Encodes a filter for the `filter` query parameter (compact JSON, base64url without padding).
pub fn encode_filter(filter: &Filter) -> Result<String, ProtocolError> {
    let json = serde_json::to_vec(filter)?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json))
}

/// Decodes the `filter` query parameter.
pub fn decode_filter(param: &str) -> Result<Filter, ProtocolError> {
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(param)
        .map_err(|_| ProtocolError::Base64)?;
    Ok(serde_json::from_slice(&bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_example_from_spec() {
        let f: Filter = serde_json::from_str(r#"{"kind":"app","tag":"statistik"}"#).unwrap();
        // The spec encodes the keys in the order kind, tag.
        let mut t = FilterTerm {
            kind: Some("app".into()),
            ..Default::default()
        };
        t.tag = Some("statistik".into());
        assert_eq!(f, OneOrMany::One(t));
        let decoded = decode_filter("eyJraW5kIjoiYXBwIiwidGFnIjoic3RhdGlzdGlrIn0").unwrap();
        assert_eq!(decoded, f);
        assert_eq!(decode_filter(&encode_filter(&f).unwrap()).unwrap(), f);
    }
}
