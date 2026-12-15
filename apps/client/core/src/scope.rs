//! Scope of a cache entry: public ("anonym") or an account.
//!
//! Public data (signed tree under `{pub}`) applies to everyone; personal
//! data (entitlements, content keys from `{me}`) lives only under the account
//! that loaded it (security review H1, server guide §7.11). The account scope only exists for
//! a known `sub`: without an account nothing personal is stored.

use sha2::{Digest, Sha256};

/// Name of the public scope (stored value, do not change).
pub const PUBLIC: &str = "anonym";

/// Prefix of all account scopes (can never coincide with [`PUBLIC`]; stored value).
const ACCOUNT_PREFIX: &str = "konto:";

/// Scope (part of the cache key).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheScope(String);

impl CacheScope {
    /// Public data.
    pub fn public() -> Self {
        Self(PUBLIC.to_owned())
    }

    /// Scope of an account. Only a hash of the `sub` is stored (server guide §7.16),
    /// so key names in the key store reveal no ID.
    /// `None` for an empty `sub`.
    pub fn account(sub: &str) -> Option<Self> {
        if sub.trim().is_empty() {
            return None;
        }
        let digest = Sha256::digest(sub.as_bytes());
        let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
        Some(Self(format!("{ACCOUNT_PREFIX}{hex}")))
    }

    /// Scope from a stored name (`konto:<hash>`); anything else → `None`.
    pub fn from_stored(s: &str) -> Option<Self> {
        (s.starts_with(ACCOUNT_PREFIX) && s.len() > ACCOUNT_PREFIX.len())
            .then(|| Self(s.to_owned()))
    }

    /// Scope of the account, if one is known.
    pub fn for_sub(sub: Option<&str>) -> Option<Self> {
        sub.and_then(Self::account)
    }

    /// Personal scope?
    pub fn is_account(&self) -> bool {
        self.0.starts_with(ACCOUNT_PREFIX)
    }

    /// Text for the database and key names.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Pattern for all account scopes (SQL `LIKE`).
pub(crate) fn account_like() -> String {
    format!("{ACCOUNT_PREFIX}%")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_and_public_are_separate() {
        let a = CacheScope::account("customer-1").unwrap();
        let b = CacheScope::account("customer-2").unwrap();
        assert!(a.is_account() && b.is_account());
        assert_ne!(a, b);
        assert!(!CacheScope::public().is_account());
        // An account calling itself "anonym" still lands in the account scope.
        let tricky = CacheScope::account(PUBLIC).unwrap();
        assert_ne!(tricky, CacheScope::public());
        assert!(!tricky.as_str().contains("customer"));
        assert!(CacheScope::account("  ").is_none());
        assert!(CacheScope::for_sub(None).is_none());
    }
}
