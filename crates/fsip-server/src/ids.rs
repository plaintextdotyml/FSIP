//! Random, unguessable IDs.

use rand_core::{OsRng, RngCore};

/// `prefix` + 128 random bits in hex.
pub fn random_id(prefix: &str) -> String {
    let mut b = [0u8; 16];
    OsRng.fill_bytes(&mut b);
    format!("{prefix}{}", hex::encode(b))
}

/// W3C trace ID (32 hex characters).
pub fn trace_id() -> String {
    random_id("")
}

/// Valid item ID (`[a-z0-9._-]`, alphanumeric at the start, no `..`, at most 200 characters).
pub fn valid_item(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
        && !s.contains("..")
}

#[cfg(test)]
mod tests {
    #[test]
    fn unique() {
        assert_ne!(super::random_id("o_"), super::random_id("o_"));
        assert_eq!(super::trace_id().len(), 32);
    }
}
