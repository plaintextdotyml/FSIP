//! Storage for already seen DPoP `jti` values (replay protection, RFC 9449 section 11.1).

use std::collections::HashMap;
use std::sync::Mutex;

/// Remembers keys until they expire.
pub trait ReplayCache: Send + Sync {
    /// Records `key` until `expires_unix`. `false` if it was already known
    /// or could not be stored (then the request is rejected).
    fn insert_new(&self, key: &str, expires_unix: i64, now_unix: i64) -> bool;
}

/// In-memory replay cache with a fixed upper limit.
///
/// If it is full after cleanup, it rejects (fail closed). Several
/// server instances need shared storage (a custom implementation).
#[derive(Debug)]
pub struct MemoryReplayCache {
    seen: Mutex<HashMap<String, i64>>,
    capacity: usize,
}

impl MemoryReplayCache {
    /// New cache with an upper limit.
    pub fn new(capacity: usize) -> Self {
        Self {
            seen: Mutex::new(HashMap::new()),
            capacity,
        }
    }
}

impl Default for MemoryReplayCache {
    fn default() -> Self {
        Self::new(1_000_000)
    }
}

impl ReplayCache for MemoryReplayCache {
    fn insert_new(&self, key: &str, expires_unix: i64, now_unix: i64) -> bool {
        let Ok(mut seen) = self.seen.lock() else {
            return false;
        };
        if let Some(exp) = seen.get(key) {
            if *exp >= now_unix {
                return false;
            }
        }
        if seen.len() >= self.capacity {
            seen.retain(|_, exp| *exp >= now_unix);
            if seen.len() >= self.capacity {
                return false;
            }
        }
        seen.insert(key.to_owned(), expires_unix);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_time_rejected_and_full_means_no() {
        let c = MemoryReplayCache::new(1);
        assert!(c.insert_new("a", 100, 0));
        assert!(!c.insert_new("a", 100, 50));
        assert!(!c.insert_new("b", 100, 50));
        assert!(c.insert_new("b", 300, 200));
    }
}
