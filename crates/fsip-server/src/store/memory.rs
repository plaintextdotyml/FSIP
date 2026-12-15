//! All storage in memory (for tests and demos).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use fsip_protocol::misc::{ReportRequest, ReportResponse};
use fsip_protocol::{Entitlement, ItemId, OrderStatus};

use super::{
    EntitlementSet, EntitlementStore, IdemBegin, IdempotencyStore, KeyStore, OfferRecord,
    OfferStore, OrderRecord, OrderStore, RedeemStore, ReportStore, Sealed, StoreError, StoreResult,
    StoredKey, StoredResponse, merge_entitlement,
};

#[derive(Debug)]
struct KeyEntry {
    key_id: String,
    release_at: Option<fsip_protocol::UtcTime>,
    key: [u8; 32],
}

impl Drop for KeyEntry {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.key);
    }
}

#[derive(Debug, Default)]
struct MemCode {
    batch: String,
    revoked: bool,
    paused: bool,
    fail_day: i64,
    fails: u32,
    holders: Vec<String>,
}

#[derive(Debug, Default)]
struct Inner {
    ents: HashMap<String, EntitlementSet>,
    keys: HashMap<String, Vec<KeyEntry>>,
    offers: HashMap<String, OfferRecord>,
    orders: Vec<OrderRecord>,
    batches: Vec<super::CodeBatch>,
    codes: HashMap<String, MemCode>,
    idem: HashMap<String, (String, Option<StoredResponse>)>,
    reports: HashMap<String, (ReportRequest, ReportResponse)>,
    ratings: HashMap<(String, String), (i64, i64)>,
}

/// In-memory storage; implements all storage traits.
#[derive(Debug, Default)]
pub struct MemoryStore(
    Mutex<Inner>,
    Mutex<std::collections::BTreeMap<(String, String), Vec<u8>>>,
);

impl MemoryStore {
    fn lock(&self) -> StoreResult<MutexGuard<'_, Inner>> {
        self.0
            .lock()
            .map_err(|_| StoreError::Backend("lock poisoned".into()))
    }
}

impl EntitlementStore for MemoryStore {
    fn delete_holder(&self, sub: &str) -> StoreResult<bool> {
        Ok(self.lock()?.ents.remove(sub).is_some())
    }

    fn get(&self, sub: &str) -> StoreResult<EntitlementSet> {
        Ok(self.lock()?.ents.get(sub).cloned().unwrap_or_default())
    }

    fn upsert(&self, sub: &str, e: Entitlement) -> StoreResult<u64> {
        let mut g = self.lock()?;
        let set = g.ents.entry(sub.to_owned()).or_default();
        if merge_entitlement(&mut set.items, e) {
            set.revision += 1;
        }
        Ok(set.revision)
    }

    fn revoke(
        &self,
        sub: &str,
        item: &ItemId,
        reason: fsip_protocol::EndedReason,
        at: fsip_protocol::UtcTime,
    ) -> StoreResult<u64> {
        let mut g = self.lock()?;
        let set = g.ents.entry(sub.to_owned()).or_default();
        if super::end_entitlement(&mut set.items, item, reason, at) {
            set.revision += 1;
        }
        Ok(set.revision)
    }
}

impl KeyStore for MemoryStore {
    fn keys_for(&self, item: &ItemId) -> StoreResult<Vec<StoredKey>> {
        Ok(self
            .lock()?
            .keys
            .get(item.as_str())
            .map(|v| {
                v.iter()
                    .map(|k| StoredKey {
                        key_id: k.key_id.clone(),
                        release_at: k.release_at,
                        key: Sealed::new(k.key),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn put(&self, item: &ItemId, key: StoredKey) -> StoreResult<()> {
        let mut g = self.lock()?;
        let v = g.keys.entry(item.as_str().to_owned()).or_default();
        v.retain(|k| k.key_id != key.key_id);
        v.push(KeyEntry {
            key_id: key.key_id,
            release_at: key.release_at,
            key: *key.key.open(),
        });
        Ok(())
    }
}

impl OfferStore for MemoryStore {
    fn get(&self, id: &str) -> StoreResult<Option<OfferRecord>> {
        Ok(self.lock()?.offers.get(id).cloned())
    }

    fn put(&self, rec: OfferRecord) -> StoreResult<()> {
        self.lock()?.offers.insert(rec.offer.id.clone(), rec);
        Ok(())
    }
}

impl OrderStore for MemoryStore {
    fn insert(&self, o: &OrderRecord) -> StoreResult<()> {
        self.lock()?.orders.push(o.clone());
        Ok(())
    }

    fn get(&self, order_id: &str) -> StoreResult<Option<OrderRecord>> {
        Ok(self
            .lock()?
            .orders
            .iter()
            .find(|o| o.order_id == order_id)
            .cloned())
    }

    fn update(&self, o: &OrderRecord, expected: &OrderStatus) -> StoreResult<bool> {
        let mut g = self.lock()?;
        match g.orders.iter_mut().find(|x| x.order_id == o.order_id) {
            Some(x) if &x.status == expected => {
                *x = o.clone();
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn list(&self, sub: &str) -> StoreResult<Vec<OrderRecord>> {
        let g = self.lock()?;
        Ok(g.orders
            .iter()
            .rev()
            .filter(|o| o.sub == sub)
            .cloned()
            .collect())
    }

    fn by_payment_ref(&self, payment_ref: &str) -> StoreResult<Option<OrderRecord>> {
        Ok(self
            .lock()?
            .orders
            .iter()
            .find(|o| o.payment_ref.as_deref() == Some(payment_ref))
            .cloned())
    }
}

impl RedeemStore for MemoryStore {
    fn add_batch(&self, batch: &super::CodeBatch, hashes: &[String]) -> StoreResult<()> {
        let mut g = self.lock()?;
        g.batches.retain(|b| b.id != batch.id);
        g.batches.push(batch.clone());
        for h in hashes {
            g.codes.insert(
                h.clone(),
                MemCode {
                    batch: batch.id.clone(),
                    ..MemCode::default()
                },
            );
        }
        Ok(())
    }

    fn lookup(&self, hash: &str) -> StoreResult<Option<super::CodeRecord>> {
        let g = self.lock()?;
        let Some(c) = g.codes.get(hash) else {
            return Ok(None);
        };
        Ok(g.batches
            .iter()
            .find(|b| b.id == c.batch)
            .map(|b| super::CodeRecord {
                batch: b.clone(),
                revoked: c.revoked,
                paused: c.paused,
            }))
    }

    fn claim(&self, hash: &str, holder: &str, _at: i64) -> StoreResult<super::Claim> {
        let mut g = self.lock()?;
        let Some(batch) = g.codes.get(hash).map(|c| c.batch.clone()) else {
            return Ok(super::Claim::Unknown);
        };
        let max = g
            .batches
            .iter()
            .find(|b| b.id == batch)
            .map_or(0, |b| b.max_redemptions);
        let Some(c) = g.codes.get_mut(hash) else {
            return Ok(super::Claim::Unknown);
        };
        if c.holders.iter().any(|h| h == holder) {
            return Ok(super::Claim::Again);
        }
        if c.holders.len() >= max as usize {
            return Ok(super::Claim::Exhausted);
        }
        c.holders.push(holder.to_owned());
        Ok(super::Claim::Claimed)
    }

    fn fail(&self, hash: &str, day: i64) -> StoreResult<bool> {
        let mut g = self.lock()?;
        let Some(c) = g.codes.get_mut(hash) else {
            return Ok(false);
        };
        if c.fail_day != day {
            c.fail_day = day;
            c.fails = 0;
        }
        c.fails += 1;
        if c.fails >= super::PAUSE_AFTER_FAILURES {
            c.paused = true;
        }
        Ok(c.paused)
    }

    fn batches(&self) -> StoreResult<Vec<super::BatchStats>> {
        let g = self.lock()?;
        let mut out: Vec<super::BatchStats> = g
            .batches
            .iter()
            .map(|b| {
                let codes = g.codes.values().filter(|c| c.batch == b.id);
                let (mut r, mut rv, mut p) = (0u32, 0u32, 0u32);
                for c in codes {
                    r += u32::try_from(c.holders.len()).unwrap_or(u32::MAX);
                    rv += u32::from(c.revoked);
                    p += u32::from(c.paused);
                }
                super::BatchStats {
                    batch: b.clone(),
                    redemptions: r,
                    revoked_codes: rv,
                    paused_codes: p,
                }
            })
            .collect();
        out.sort_by_key(|x| std::cmp::Reverse(x.batch.created_at));
        Ok(out)
    }

    fn revoke_codes(
        &self,
        batch: &str,
        hash: Option<&str>,
        at: fsip_protocol::UtcTime,
    ) -> StoreResult<Option<Vec<String>>> {
        let mut guard = self.lock()?;
        let g = &mut *guard;
        let Some(b) = g.batches.iter_mut().find(|b| b.id == batch) else {
            return Ok(None);
        };
        let mut holders = Vec::new();
        match hash {
            None => {
                b.revoked_at = Some(at);
                for c in g.codes.values_mut().filter(|c| c.batch == batch) {
                    holders.extend(c.holders.iter().cloned());
                }
            }
            Some(h) => match g.codes.get_mut(h) {
                Some(c) if c.batch == batch => {
                    c.revoked = true;
                    holders.extend(c.holders.iter().cloned());
                }
                _ => return Ok(None),
            },
        }
        holders.sort();
        holders.dedup();
        Ok(Some(holders))
    }
}

impl IdempotencyStore for MemoryStore {
    fn begin(&self, key: &str, request_hash: &str, _now: i64) -> StoreResult<IdemBegin> {
        let mut g = self.lock()?;
        Ok(match g.idem.get(key) {
            None => {
                g.idem
                    .insert(key.to_owned(), (request_hash.to_owned(), None));
                IdemBegin::Fresh
            }
            Some((h, _)) if h != request_hash => IdemBegin::Mismatch,
            Some((_, None)) => IdemBegin::InProgress,
            Some((_, Some(r))) => IdemBegin::Replay(r.clone()),
        })
    }

    fn finish(&self, key: &str, resp: &StoredResponse) -> StoreResult<()> {
        if let Some(e) = self.lock()?.idem.get_mut(key) {
            e.1 = Some(resp.clone());
        }
        Ok(())
    }

    fn abort(&self, key: &str) -> StoreResult<()> {
        self.lock()?.idem.remove(key);
        Ok(())
    }
}

impl ReportStore for MemoryStore {
    fn insert(&self, id: &str, req: &ReportRequest, resp: &ReportResponse) -> StoreResult<()> {
        self.lock()?
            .reports
            .insert(id.to_owned(), (req.clone(), resp.clone()));
        Ok(())
    }

    fn get(&self, id: &str) -> StoreResult<Option<ReportResponse>> {
        Ok(self.lock()?.reports.get(id).map(|(_, r)| r.clone()))
    }

    fn list(&self, limit: usize) -> StoreResult<Vec<(ReportRequest, ReportResponse)>> {
        let mut v: Vec<_> = self.lock()?.reports.values().cloned().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1.received_at.unix()));
        v.truncate(limit);
        Ok(v)
    }

    fn update(
        &self,
        id: &str,
        status: fsip_protocol::ReportStatus,
        decision: Option<fsip_protocol::LocalizedText>,
        at: fsip_protocol::UtcTime,
    ) -> StoreResult<Option<ReportResponse>> {
        let mut g = self.lock()?;
        Ok(g.reports.get_mut(id).map(|(_, r)| {
            r.status = Some(status);
            if decision.is_some() {
                r.decision = decision;
            }
            r.updated_at = Some(at);
            r.clone()
        }))
    }
}

impl super::ratings::RatingStore for MemoryStore {
    fn put_rating(&self, item: &str, author: &str, value: i64, at: i64) -> StoreResult<()> {
        self.lock()?
            .ratings
            .insert((item.to_owned(), author.to_owned()), (value, at));
        Ok(())
    }

    fn get_rating(&self, item: &str, author: &str) -> StoreResult<Option<(i64, i64)>> {
        Ok(self
            .lock()?
            .ratings
            .get(&(item.to_owned(), author.to_owned()))
            .copied())
    }

    fn delete_rating(&self, item: &str, author: &str) -> StoreResult<bool> {
        Ok(self
            .lock()?
            .ratings
            .remove(&(item.to_owned(), author.to_owned()))
            .is_some())
    }

    fn histogram(&self, item: &str) -> StoreResult<Vec<(i64, u64)>> {
        let g = self.lock()?;
        let mut m: std::collections::BTreeMap<i64, u64> = std::collections::BTreeMap::new();
        for ((i, _), (v, _)) in &g.ratings {
            if i == item {
                *m.entry(*v).or_default() += 1;
            }
        }
        Ok(m.into_iter().collect())
    }

    fn erase_author(&self, author: &str) -> StoreResult<u64> {
        let mut g = self.lock()?;
        let before = g.ratings.len();
        g.ratings.retain(|(_, a), _| a != author);
        Ok((before - g.ratings.len()) as u64)
    }
}

impl super::docs::DocStore for MemoryStore {
    fn doc_get(&self, ns: &str, key: &str) -> StoreResult<Option<Vec<u8>>> {
        let g = self
            .1
            .lock()
            .map_err(|_| StoreError::Backend("lock poisoned".into()))?;
        Ok(g.get(&(ns.to_owned(), key.to_owned())).cloned())
    }

    fn doc_put(&self, ns: &str, key: &str, val: &[u8]) -> StoreResult<()> {
        let mut g = self
            .1
            .lock()
            .map_err(|_| StoreError::Backend("lock poisoned".into()))?;
        g.insert((ns.to_owned(), key.to_owned()), val.to_vec());
        Ok(())
    }

    fn doc_put_new(&self, ns: &str, key: &str, val: &[u8]) -> StoreResult<bool> {
        let mut g = self
            .1
            .lock()
            .map_err(|_| StoreError::Backend("lock poisoned".into()))?;
        let k = (ns.to_owned(), key.to_owned());
        if g.contains_key(&k) {
            return Ok(false);
        }
        g.insert(k, val.to_vec());
        Ok(true)
    }

    fn doc_delete(&self, ns: &str, key: &str) -> StoreResult<bool> {
        let mut g = self
            .1
            .lock()
            .map_err(|_| StoreError::Backend("lock poisoned".into()))?;
        Ok(g.remove(&(ns.to_owned(), key.to_owned())).is_some())
    }

    fn doc_list(&self, ns: &str, prefix: &str) -> StoreResult<Vec<(String, Vec<u8>)>> {
        let g = self
            .1
            .lock()
            .map_err(|_| StoreError::Backend("lock poisoned".into()))?;
        Ok(g.range((ns.to_owned(), prefix.to_owned())..)
            .take_while(|((n, k), _)| n == ns && k.starts_with(prefix))
            .map(|((_, k), v)| (k.clone(), v.clone()))
            .collect())
    }
}
