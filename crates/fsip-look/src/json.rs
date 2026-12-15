//! Strict parsing of a `look` document (2.1): UTF-8 without BOM, at most
//! 256 KiB, depth at most 12, duplicate keys are an error.

use std::fmt;

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use crate::limits;

/// Error during strict parsing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JsonError {
    /// More bytes than allowed.
    #[error("the document has {0} bytes, the limit is {max}", max = limits::DOC_BYTES)]
    TooLarge(usize),
    /// Byte order mark at the start.
    #[error("the document starts with a byte order mark")]
    Bom,
    /// Nested too deeply.
    #[error("the document is nested {0} levels deep, the limit is {max}", max = limits::DOC_DEPTH)]
    TooDeep(usize),
    /// Not valid JSON (including duplicate keys).
    #[error("{0}")]
    Syntax(String),
}

/// JSON value whose parsing rejects duplicate keys. For the client, which
/// reads `targets` files via `serde` (signature check in `fsip-trust`).
#[derive(Debug, Clone, PartialEq)]
pub struct StrictJson(pub Value);

impl serde::Serialize for StrictJson {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

impl<'de> Deserialize<'de> for StrictJson {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(StrictVisitor).map(StrictJson)
    }
}

struct StrictVisitor;

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(Value::from(v))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(Value::from(v))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number))
    }
    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<Value, E> {
        Ok(Value::String(v))
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_none<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_any(StrictVisitor)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut out = Vec::new();
        while let Some(v) = seq.next_element::<StrictJson>()? {
            out.push(v.0);
        }
        Ok(Value::Array(out))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut out = Map::new();
        while let Some(k) = map.next_key::<String>()? {
            if out.contains_key(&k) {
                return Err(de::Error::custom(format!("duplicate key \"{k}\"")));
            }
            let v = map.next_value::<StrictJson>()?;
            out.insert(k, v.0);
        }
        Ok(Value::Object(out))
    }
}

/// Depth of a value (scalar = 1).
pub fn depth(v: &Value) -> usize {
    // Iterative so that even very deep values do not exhaust the stack.
    let mut max = 0;
    let mut stack: Vec<(&Value, usize)> = vec![(v, 1)];
    while let Some((v, d)) = stack.pop() {
        max = max.max(d);
        match v {
            Value::Array(a) => stack.extend(a.iter().map(|x| (x, d + 1))),
            Value::Object(o) => stack.extend(o.values().map(|x| (x, d + 1))),
            _ => {}
        }
    }
    max
}

/// Parses a document strictly.
pub fn parse(bytes: &[u8]) -> Result<Value, JsonError> {
    if bytes.len() > limits::DOC_BYTES {
        return Err(JsonError::TooLarge(bytes.len()));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(JsonError::Bom);
    }
    // serde_json limits recursion itself (128); deeper documents fail
    // there as syntax errors without exhausting the stack.
    let v: StrictJson = serde_json::from_slice(bytes).map_err(|e| {
        if e.to_string().contains("recursion limit") {
            JsonError::TooDeep(129)
        } else {
            JsonError::Syntax(e.to_string())
        }
    })?;
    let d = depth(&v.0);
    if d > limits::DOC_DEPTH {
        return Err(JsonError::TooDeep(d));
    }
    Ok(v.0)
}

/// Checks an already parsed value for size and depth (client: value from the
/// signature check, already read there without duplicate keys).
pub fn check_value(v: &Value) -> Result<(), JsonError> {
    let n = serde_json::to_vec(v).map(|b| b.len()).unwrap_or(usize::MAX);
    if n > limits::DOC_BYTES {
        return Err(JsonError::TooLarge(n));
    }
    let d = depth(v);
    if d > limits::DOC_DEPTH {
        return Err(JsonError::TooDeep(d));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn duplicate_keys_rejected() {
        assert!(matches!(
            parse(br#"{"look":1,"look":1}"#),
            Err(JsonError::Syntax(_))
        ));
        assert!(parse(br#"{"look":1,"x":{"a":1,"b":2}}"#).is_ok());
        let s: Result<StrictJson, _> = serde_json::from_str(r#"{"a":{"b":1,"b":2}}"#);
        assert!(s.is_err());
    }

    #[test]
    fn bom_size_depth() {
        assert_eq!(parse(b"\xEF\xBB\xBF{}"), Err(JsonError::Bom));
        let big = vec![b' '; limits::DOC_BYTES + 1];
        assert!(matches!(parse(&big), Err(JsonError::TooLarge(_))));
        let deep = format!("{}1{}", "[".repeat(13), "]".repeat(13));
        assert!(matches!(parse(deep.as_bytes()), Err(JsonError::TooDeep(_))));
        // A-22: depth 10,000: no crash, rejection.
        let bomb = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
        assert!(parse(bomb.as_bytes()).is_err());
        let ok = format!("{}1{}", "[".repeat(11), "]".repeat(11));
        assert!(parse(ok.as_bytes()).is_ok());
    }
}
