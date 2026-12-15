//! JSON canonicalization per RFC 8785 (JCS) for `summary_digest` (spec §8).
//!
//! Complete for strings, integers, booleans, `null`, arrays and
//! objects. Floating-point numbers with a fractional part are rejected: FSIP uses
//! decimal strings for amounts, and JCS's ES number formatting cannot be reproduced
//! exactly without a custom implementation.

use serde_json::Value;

use crate::error::ProtocolError;

/// Canonical bytes of a JSON value.
pub fn canonicalize(v: &Value) -> Result<Vec<u8>, ProtocolError> {
    let mut out = String::new();
    write_value(v, &mut out)?;
    Ok(out.into_bytes())
}

fn write_value(v: &Value, out: &mut String) -> Result<(), ProtocolError> {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else {
                match n.as_f64() {
                    Some(f) if f.fract() == 0.0 && f.abs() < 9.007_199_254_740_992e15 => {
                        out.push_str(&format!("{f:.0}"));
                    }
                    _ => {
                        return Err(ProtocolError::Invalid(
                            "JCS: floating-point numbers are not supported".into(),
                        ));
                    }
                }
            }
        }
        Value::String(s) => write_string(s, out),
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(x, out)?;
            }
            out.push(']');
        }
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            // RFC 8785: sort by UTF-16 code units.
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(k, out);
                out.push(':');
                if let Some(x) = o.get(*k) {
                    write_value(x, out)?;
                }
            }
            out.push('}');
        }
    }
    Ok(())
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_and_compacts() {
        let v: Value =
            serde_json::from_str(r#"{"b": [1, true, null], "a": "ä\n", "€": 1, "\u0080": 2}"#)
                .unwrap();
        let s = String::from_utf8(canonicalize(&v).unwrap()).unwrap();
        assert_eq!(
            s,
            "{\"a\":\"ä\\n\",\"b\":[1,true,null],\"\u{80}\":2,\"€\":1}"
        );
        assert!(canonicalize(&serde_json::json!(1.5)).is_err());
    }
}
