//! Open objects distinguished by `type` (blocks, install steps …).
//!
//! [`OpenTagged<K>`] reads known types into the enumeration `K` and keeps
//! unknown types as raw JSON so that the client can skip them
//! (spec §1, §6: "The client skips unknown ones").

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Set of the known `type` values of an enumeration.
pub trait KnownTags {
    /// Name of the discriminator field (default `type`).
    const TAG_FIELD: &'static str = "type";
    /// `true` if `tag` is known as a variant.
    fn is_known_tag(tag: &str) -> bool;
}

/// Known object or unknown one as raw JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTagged<K> {
    /// Known type.
    Known(K),
    /// Unknown type, unchanged.
    Unknown(serde_json::Value),
}

impl<K> OpenTagged<K> {
    /// The known value, if any.
    pub fn known(&self) -> Option<&K> {
        match self {
            Self::Known(k) => Some(k),
            Self::Unknown(_) => None,
        }
    }

    /// Value of the `type` field for unknown objects.
    pub fn unknown_tag(&self) -> Option<&str> {
        match self {
            Self::Known(_) => None,
            Self::Unknown(v) => v.get("type").and_then(serde_json::Value::as_str),
        }
    }
}

impl<K> From<K> for OpenTagged<K> {
    fn from(k: K) -> Self {
        Self::Known(k)
    }
}

impl<K: Serialize> Serialize for OpenTagged<K> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Known(k) => k.serialize(s),
            Self::Unknown(v) => v.serialize(s),
        }
    }
}

impl<'de, K: DeserializeOwned + KnownTags> Deserialize<'de> for OpenTagged<K> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        let tag = v.get(K::TAG_FIELD).and_then(serde_json::Value::as_str);
        match tag {
            Some(t) if K::is_known_tag(t) => serde_json::from_value(v)
                .map(Self::Known)
                .map_err(serde::de::Error::custom),
            Some(_) => Ok(Self::Unknown(v)),
            None => Err(serde::de::Error::custom(format!(
                "field '{}' missing",
                K::TAG_FIELD
            ))),
        }
    }
}
