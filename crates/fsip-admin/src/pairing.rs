//! Pairing codes (spec §14): single-use, short-lived, at least 80 bits of randomness, stored
//! by the server only as a hash. Form `XXXX-XXXX-XXXX-XXXX` from an alphabet without
//! confusable characters (Crockford Base32 without `0/O`, `1/I/L`, `U`).

use sha2::{Digest, Sha256};

/// 28 characters without 0, O, 1, I, L, U (easy to read and to read aloud).
const ALPHABET: &[u8; 28] = b"23456789ABCDEFGHJKMNPQRSTVWX";
/// Characters without hyphens (17 × log2(28) ≈ 81.7 bits).
pub const CODE_CHARS: usize = 17;
/// Maximum validity in minutes.
pub const MAX_MINUTES: u32 = 15;

/// New code, e.g. `K7QX-M2NA-...`.
pub fn new_code() -> String {
    let mut out = String::with_capacity(CODE_CHARS + 4);
    let mut n = 0;
    while n < CODE_CHARS {
        let mut b = [0u8; 1];
        rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
        // Reject instead of modulo: uniformly distributed.
        if usize::from(b[0]) >= 252 {
            continue;
        }
        if n > 0 && n % 4 == 0 {
            out.push('-');
        }
        out.push(char::from(ALPHABET[usize::from(b[0]) % ALPHABET.len()]));
        n += 1;
    }
    out
}

/// Normal form for comparison: uppercase, without hyphens and spaces.
pub fn normalize(code: &str) -> String {
    code.chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Hash under which the server stores the code.
pub fn code_hash(code: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"fsip-admin-pairing-v1\n");
    h.update(normalize(code).as_bytes());
    hex::encode(h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        let a = new_code();
        let b = new_code();
        assert_ne!(a, b);
        assert_eq!(normalize(&a).len(), CODE_CHARS);
        assert!(normalize(&a).bytes().all(|c| ALPHABET.contains(&c)));
        assert_eq!(
            code_hash(&a),
            code_hash(&a.to_lowercase().replace('-', " "))
        );
        assert_ne!(code_hash(&a), code_hash(&b));
    }
}
