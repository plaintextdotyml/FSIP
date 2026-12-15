//! Reading 32-byte seeds: hex, Base64 or a sealed `fsip-key-v1` file.

use zeroize::Zeroizing;

use base64::Engine as _;

use crate::error::{KeyfileError, Result};
use crate::role_key::KeyFile;

/// 32 bytes from hex (64 characters) or Base64.
pub fn parse_seed32(text: &str) -> Result<Zeroizing<[u8; 32]>> {
    let t = text.trim();
    let bytes = Zeroizing::new(
        if t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
            (0..32)
                .map(|i| {
                    t.get(2 * i..2 * i + 2)
                        .and_then(|s| u8::from_str_radix(s, 16).ok())
                        .ok_or_else(|| KeyfileError::Format("Hex".into()))
                })
                .collect::<Result<Vec<u8>>>()?
        } else {
            base64::engine::general_purpose::STANDARD
                .decode(t)
                .map_err(|_| KeyfileError::Format("key is neither hex nor Base64".into()))?
        },
    );
    let arr: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| KeyfileError::Format("key must be 32 bytes".into()))?;
    Ok(Zeroizing::new(arr))
}

/// Reads a seed from file contents: `fsip-key-v1` (JSON, needs a passphrase and
/// matching role) or plaintext (hex/Base64).
pub fn read_seed(
    bytes: &[u8],
    role: &str,
    passphrase: Option<&str>,
) -> Result<Zeroizing<[u8; 32]>> {
    let text = Zeroizing::new(String::from_utf8_lossy(bytes).into_owned());
    if text.trim_start().starts_with('{') {
        let f = KeyFile::from_slice(bytes)?;
        f.expect_role(role)?;
        let pw =
            passphrase.ok_or_else(|| KeyfileError::NoPassphrase(format!("key file {role}")))?;
        return f.open_seed(pw);
    }
    parse_seed32(&text)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::KdfParams;
    use fsip_trust::KeyPair;

    #[test]
    fn all_forms() {
        assert_eq!(*parse_seed32(&"ab".repeat(32)).unwrap(), [0xab; 32]);
        assert!(parse_seed32("short").is_err());
        let kp = KeyPair::generate();
        let f = KeyFile::seal("entitlements", &kp, "pw", KdfParams::TESTING).unwrap();
        let json = f.to_json().unwrap();
        let seed = read_seed(&json, "entitlements", Some("pw")).unwrap();
        assert_eq!(KeyPair::from_secret_bytes(&seed).key_id(), kp.key_id());
        assert!(read_seed(&json, "timestamp", Some("pw")).is_err());
        assert!(read_seed(&json, "entitlements", None).is_err());
        assert!(read_seed(&json, "entitlements", Some("x")).is_err());
    }
}
