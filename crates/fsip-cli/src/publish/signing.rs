//! Signing with stable versions: same content → same version and (thanks to
//! deterministic Ed25519) same bytes; changed content → version + 1.

use fsip_protocol::PayloadKind;
use fsip_trust::KeyPair;
use fsip_trust::sign::{SignedFile, sign_bytes};
use serde_json::Value;

use crate::error::Result;
use crate::fsutil;
use crate::publish::state::SignedState;

fn with_version(value: &Value, version: u64) -> Value {
    let mut v = value.clone();
    if let Some(obj) = v.as_object_mut() {
        obj.insert("version".into(), Value::from(version));
    }
    v
}

/// Signs `value` as `kind`; `version` is chosen per the rules above.
pub fn sign_versioned(
    kind: PayloadKind,
    value: &Value,
    prev: Option<&SignedState>,
    key: &KeyPair,
) -> Result<(SignedFile, SignedState)> {
    let sign = |version: u64| -> Result<SignedFile> {
        let bytes = fsutil::to_json(kind.media_type(), &with_version(value, version))?;
        Ok(sign_bytes(kind, bytes, &[key])?)
    };
    let (file, version) = match prev {
        Some(s) => {
            let same = sign(s.version)?;
            if same.file_hash() == s.file_hash {
                (same, s.version)
            } else {
                (sign(s.version + 1)?, s.version + 1)
            }
        }
        None => (sign(1)?, 1),
    };
    let state = SignedState {
        version,
        file_hash: file.file_hash(),
    };
    Ok((file, state))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_versions() {
        let k = KeyPair::generate();
        let v = serde_json::json!({"language": "de", "strings": {}});
        let (f1, s1) = sign_versioned(PayloadKind::Strings, &v, None, &k).unwrap();
        assert_eq!(s1.version, 1);
        let (f2, s2) = sign_versioned(PayloadKind::Strings, &v, Some(&s1), &k).unwrap();
        assert_eq!((s2.version, f2.file), (1, f1.file));
        let v2 = serde_json::json!({"language": "de", "strings": {"a": "b"}});
        let (_, s3) = sign_versioned(PayloadKind::Strings, &v2, Some(&s2), &k).unwrap();
        assert_eq!(s3.version, 2);
    }
}
