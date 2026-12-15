//! Time values (spec §1): RFC 3339 in UTC.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

/// Error while reading a time value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid RFC 3339 time: {0}")]
pub struct TimeParseError(pub String);

/// Point in time in UTC (second precision is enough for all checks of the spec).
///
/// Inputs with a different offset are tolerated and converted to UTC;
/// output is always `…Z`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UtcTime(OffsetDateTime);

impl UtcTime {
    /// From Unix seconds.
    pub fn from_unix(secs: i64) -> Option<Self> {
        OffsetDateTime::from_unix_timestamp(secs).ok().map(Self)
    }

    /// Unix seconds.
    pub fn unix(&self) -> i64 {
        self.0.unix_timestamp()
    }

    /// Current system time. Never use directly for expiry checks; use the
    /// secured time from `fsip-trust` instead (spec §4).
    pub fn now_system() -> Self {
        Self(OffsetDateTime::now_utc())
    }

    /// Access to the `time` value.
    pub fn as_offset_date_time(&self) -> OffsetDateTime {
        self.0
    }

    /// Adds seconds (saturating on overflow: returns `self`).
    pub fn plus_seconds(&self, secs: i64) -> Self {
        Self::from_unix(self.unix().saturating_add(secs)).unwrap_or(*self)
    }
}

impl From<OffsetDateTime> for UtcTime {
    fn from(t: OffsetDateTime) -> Self {
        Self(t.to_offset(UtcOffset::UTC))
    }
}

impl FromStr for UtcTime {
    type Err = TimeParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        OffsetDateTime::parse(s, &Rfc3339)
            .map(Self::from)
            .map_err(|_| TimeParseError(s.to_owned()))
    }
}

impl fmt::Display for UtcTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.format(&Rfc3339) {
            Ok(s) => f.write_str(&s),
            Err(_) => write!(f, "@{}", self.unix()),
        }
    }
}

impl fmt::Debug for UtcTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Serialize for UtcTime {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let txt = self.0.format(&Rfc3339).map_err(serde::ser::Error::custom)?;
        s.serialize_str(&txt)
    }
}

impl<'de> Deserialize<'de> for UtcTime {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format() {
        let t: UtcTime = "2026-12-11T10:00:00Z".parse().unwrap();
        assert_eq!(t.to_string(), "2026-12-11T10:00:00Z");
        let t2: UtcTime = "2026-12-11T11:00:00+01:00".parse().unwrap();
        assert_eq!(t, t2);
        assert!("gestern".parse::<UtcTime>().is_err());
        assert_eq!(t.plus_seconds(60).unix(), t.unix() + 60);
    }
}
