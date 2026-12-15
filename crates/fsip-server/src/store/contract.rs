//! Shared behavior tests for all storage implementations (memory,
//! SQLite, Postgres, Redis). Every implementation must keep the same promises.
//!
//! Keys get a random prefix so that runs against a
//! shared service (Postgres, Redis) do not interfere.

use fsip_protocol::{Entitlement, EntitlementSource, Grant, ItemId};

use super::{
    Claim, CodeBatch, CodeGrant, EntitlementStore, IdemBegin, IdempotencyStore, KeyStore,
    RedeemStore, Sealed, StoredKey, StoredResponse,
};
use crate::auth::ReplayCache;
use crate::ratelimit::{Limit, RateLimitStore};

/// Random prefix per test run.
pub fn prefix() -> String {
    let mut b = [0u8; 6];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    format!("t{}", hex::encode(b))
}

fn ent(item: &str) -> Entitlement {
    Entitlement {
        item: ItemId::new(item),
        grant: vec![Grant::Download],
        source: EntitlementSource::Free,
        channels: None,
        valid_until: None,
        on_revoke: None,
        seat: None,
        state: None,
        ended_reason: None,
        ended_at: None,
    }
}

/// Entitlements: the revision increases only on a real change; the end stays.
pub fn entitlements(s: &dyn EntitlementStore) {
    let sub = format!("{}-u", prefix());
    assert_eq!(s.get(&sub).unwrap().revision, 0);
    assert_eq!(s.upsert(&sub, ent("a.b")).unwrap(), 1);
    assert_eq!(s.upsert(&sub, ent("a.b")).unwrap(), 1);
    assert_eq!(s.upsert(&sub, ent("a.c")).unwrap(), 2);
    let at: fsip_protocol::UtcTime = "2026-12-10T14:03:00Z".parse().unwrap();
    let item = ItemId::new("a.b");
    assert_eq!(
        s.revoke(&sub, &item, fsip_protocol::EndedReason::Refunded, at)
            .unwrap(),
        3
    );
    let set = s.get(&sub).unwrap();
    assert_eq!(set.revision, 3);
    assert_eq!(set.items.len(), 2);
    assert!(!set.items.iter().any(|e| e.item == item && e.is_active()));
}

/// Keys and codes (redeemable exactly once).
pub fn keys_and_codes(k: &dyn KeyStore, r: &dyn RedeemStore) {
    let p = prefix();
    let item = ItemId::new(format!("de.{p}.game"));
    k.put(
        &item,
        StoredKey {
            key_id: "k1".into(),
            release_at: None,
            key: Sealed::new([7; 32]),
        },
    )
    .unwrap();
    let keys = k.keys_for(&item).unwrap();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].key.open(), &[7; 32]);
    redeem_codes(r);
}

/// Codes: batches with limits, repetition, exhaustion, failed attempts, revocation.
pub fn redeem_codes(r: &dyn RedeemStore) {
    let p = prefix();
    let batch = CodeBatch {
        id: format!("rb_{p}"),
        label: "Test".into(),
        created_at: "2026-12-14T10:00:00Z".parse().unwrap(),
        items: vec![CodeGrant {
            item: ItemId::new("a.d"),
            grant: vec![Grant::Download],
        }],
        count: 2,
        max_redemptions: 2,
        holders: vec!["account".into()],
        redeem_from: None,
        redeem_until: None,
        valid_until: None,
        valid_for_days: Some(30),
        passphrase_hash: None,
        transferable: true,
        on_revoke: None,
        revoked_at: None,
        spaces: Vec::new(),
    };
    let (h1, h2) = (format!("{p}-h1"), format!("{p}-h2"));
    r.add_batch(&batch, &[h1.clone(), h2.clone()]).unwrap();
    assert_eq!(r.lookup(&h1).unwrap().unwrap().batch, batch);
    assert!(r.lookup(&format!("{p}-nix")).unwrap().is_none());
    assert_eq!(r.claim(&h1, "u", 1).unwrap(), Claim::Claimed);
    assert_eq!(r.claim(&h1, "u", 2).unwrap(), Claim::Again);
    assert_eq!(r.claim(&h1, "v", 3).unwrap(), Claim::Claimed);
    assert_eq!(r.claim(&h1, "w", 4).unwrap(), Claim::Exhausted);
    assert_eq!(
        r.claim(&format!("{p}-nix"), "w", 4).unwrap(),
        Claim::Unknown
    );
    assert!(!r.fail(&h2, 100).unwrap());
    let stats = r
        .batches()
        .unwrap()
        .into_iter()
        .find(|b| b.batch.id == batch.id)
        .unwrap();
    assert_eq!(stats.redemptions, 2);
    let at = "2026-12-15T10:00:00Z".parse().unwrap();
    assert_eq!(
        r.revoke_codes(&batch.id, Some(&h1), at).unwrap(),
        Some(vec!["u".to_owned(), "v".to_owned()])
    );
    assert!(r.lookup(&h1).unwrap().unwrap().revoked);
    assert!(!r.lookup(&h2).unwrap().unwrap().revoked);
    assert_eq!(r.revoke_codes("rb_unknown", None, at).unwrap(), None);
    assert!(r.revoke_codes(&batch.id, None, at).unwrap().is_some());
    assert!(r.lookup(&h2).unwrap().unwrap().batch.revoked_at.is_some());
}

/// Idempotency: new, running, different body, repetition, abort.
pub fn idempotency(s: &dyn IdempotencyStore) {
    let key = format!("{}-k", prefix());
    assert_eq!(s.begin(&key, "h", 1000).unwrap(), IdemBegin::Fresh);
    assert_eq!(s.begin(&key, "h", 1001).unwrap(), IdemBegin::InProgress);
    assert_eq!(s.begin(&key, "x", 1001).unwrap(), IdemBegin::Mismatch);
    let r = StoredResponse {
        status: 201,
        content_type: "application/json".into(),
        body: b"{\"ok\":true}".to_vec(),
    };
    s.finish(&key, &r).unwrap();
    assert_eq!(s.begin(&key, "h", 1002).unwrap(), IdemBegin::Replay(r));
    let other = format!("{}-k2", prefix());
    assert_eq!(s.begin(&other, "h", 1000).unwrap(), IdemBegin::Fresh);
    s.abort(&other).unwrap();
    assert_eq!(s.begin(&other, "h", 1000).unwrap(), IdemBegin::Fresh);
}

/// Replay protection: rejected the second time, free again after expiry.
pub fn replay(c: &dyn ReplayCache, now: i64) {
    let key = format!("{}-jti", prefix());
    assert!(c.insert_new(&key, now + 2, now));
    assert!(!c.insert_new(&key, now + 2, now + 1));
    assert!(c.insert_new(&key, now + 10, now + 3), "expired: free");
}

/// Rate limiting: burst, then blocked, refill after time.
pub fn rate_limits(s: &dyn RateLimitStore, now_ms: i64) {
    let key = format!("{}-rl", prefix());
    let l = Limit::new(2, 60);
    assert_eq!(s.take(&key, l, now_ms).unwrap(), Ok(()));
    assert_eq!(s.take(&key, l, now_ms).unwrap(), Ok(()));
    let wait = s.take(&key, l, now_ms).unwrap().unwrap_err();
    assert!((1..=2).contains(&wait), "{wait}");
    assert_eq!(s.take(&key, l, now_ms + 1000).unwrap(), Ok(()));
}

/// Two instances via the same service: what one has seen, the other rejects.
pub fn shared_between_instances(
    a: (&dyn ReplayCache, &dyn RateLimitStore),
    b: (&dyn ReplayCache, &dyn RateLimitStore),
    now: i64,
) {
    let jti = format!("{}-shared", prefix());
    assert!(a.0.insert_new(&jti, now + 300, now));
    assert!(
        !b.0.insert_new(&jti, now + 300, now),
        "replay via instance B"
    );
    let key = format!("{}-shared-rl", prefix());
    let l = Limit::new(1, 1);
    assert_eq!(a.1.take(&key, l, now * 1000).unwrap(), Ok(()));
    assert!(b.1.take(&key, l, now * 1000).unwrap().is_err());
}

#[test]
fn memory_store_keeps_the_guarantees() {
    let s = super::Stores::in_memory();
    entitlements(s.entitlements.as_ref());
    keys_and_codes(s.keys.as_ref(), s.redeem.as_ref());
    idempotency(s.idempotency.as_ref());
    replay(s.replay.as_ref(), 1_000);
    rate_limits(s.rate_limits.as_ref(), 1_000_000);
}

#[cfg(feature = "sqlite")]
#[test]
fn sqlite_keeps_the_guarantees() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("s.db");
    let s = super::Stores::sqlite(&p).unwrap();
    entitlements(s.entitlements.as_ref());
    keys_and_codes(s.keys.as_ref(), s.redeem.as_ref());
    idempotency(s.idempotency.as_ref());
    replay(s.replay.as_ref(), 1_000);
    rate_limits(s.rate_limits.as_ref(), 1_000_000);
    let t = super::Stores::sqlite(&p).unwrap();
    shared_between_instances(
        (s.replay.as_ref(), s.rate_limits.as_ref()),
        (t.replay.as_ref(), t.rate_limits.as_ref()),
        5_000,
    );
}
