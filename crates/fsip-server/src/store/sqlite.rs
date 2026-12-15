//! All storage in one SQLite file (operation of the reference server).

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use fsip_protocol::misc::{ReportRequest, ReportResponse};
use fsip_protocol::{Entitlement, ItemId, OrderStatus, UtcTime};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{
    EntitlementSet, EntitlementStore, IdemBegin, IdempotencyStore, KeyStore, OfferRecord,
    OfferStore, OrderRecord, OrderStore, RedeemStore, ReportStore, Sealed, StoreError, StoreResult,
    StoredKey, StoredResponse, merge_entitlement,
};

const SCHEMA: &str = r"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS entitlements (
  sub TEXT PRIMARY KEY, revision INTEGER NOT NULL, items TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS content_keys (
  item TEXT NOT NULL, key_id TEXT NOT NULL, release_at INTEGER, key BLOB NOT NULL,
  PRIMARY KEY (item, key_id));
CREATE TABLE IF NOT EXISTS offers (id TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS orders (
  order_id TEXT PRIMARY KEY, sub TEXT NOT NULL, status TEXT NOT NULL,
  payment_ref TEXT, created INTEGER NOT NULL, data TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS orders_sub ON orders (sub, created);
CREATE INDEX IF NOT EXISTS orders_payment ON orders (payment_ref);
CREATE TABLE IF NOT EXISTS ratings (
  item TEXT NOT NULL, author TEXT NOT NULL, value INTEGER NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY (item, author));
CREATE INDEX IF NOT EXISTS ratings_author ON ratings (author);
CREATE TABLE IF NOT EXISTS redeem_batches (id TEXT PRIMARY KEY, created INTEGER NOT NULL, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS redeem_hashes (
  hash TEXT PRIMARY KEY, batch TEXT NOT NULL, revoked INTEGER NOT NULL DEFAULT 0,
  paused INTEGER NOT NULL DEFAULT 0, fail_day INTEGER NOT NULL DEFAULT 0, fails INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS redeem_hashes_batch ON redeem_hashes (batch);
CREATE TABLE IF NOT EXISTS redemptions (
  hash TEXT NOT NULL, holder TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (hash, holder));
CREATE TABLE IF NOT EXISTS idempotency (
  key TEXT PRIMARY KEY, request_hash TEXT NOT NULL, created INTEGER NOT NULL, response TEXT);
CREATE TABLE IF NOT EXISTS reports (id TEXT PRIMARY KEY, request TEXT NOT NULL, response TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS replay (key TEXT PRIMARY KEY, expires INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS replay_expires ON replay (expires);
CREATE TABLE IF NOT EXISTS rate_buckets (key TEXT PRIMARY KEY, tokens REAL NOT NULL, updated INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS admin_meta (name TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS admin_keys (key_id TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS admin_pairings (code_hash TEXT PRIMARY KEY, data TEXT NOT NULL, expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS admin_audit (seq INTEGER PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS admin_locks (name TEXT PRIMARY KEY, holder TEXT NOT NULL, until INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS admin_flags (name TEXT PRIMARY KEY, value TEXT NOT NULL, until INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS admin_counters (key TEXT PRIMARY KEY, n INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS docs (ns TEXT NOT NULL, key TEXT NOT NULL, val BLOB NOT NULL, PRIMARY KEY (ns, key));
";

/// SQLite storage. One connection behind a lock is enough for the reference server.
#[derive(Debug)]
pub struct SqliteStore(Mutex<Connection>);

fn be(e: rusqlite::Error) -> StoreError {
    StoreError::Backend(e.to_string())
}

fn to_json<T: Serialize>(v: &T) -> StoreResult<String> {
    serde_json::to_string(v).map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn from_json<T: DeserializeOwned>(s: &str) -> StoreResult<T> {
    serde_json::from_str(s).map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn rev(v: i64) -> StoreResult<u64> {
    u64::try_from(v).map_err(|_| StoreError::Corrupt("revision".into()))
}

fn rev_i(v: u64) -> StoreResult<i64> {
    i64::try_from(v).map_err(|_| StoreError::Corrupt("revision".into()))
}

impl SqliteStore {
    /// Opens or creates the database.
    pub fn open(path: &Path) -> StoreResult<Self> {
        let mut c = Connection::open(path).map_err(be)?;
        c.execute_batch(SCHEMA).map_err(be)?;
        migrate_legacy_codes(&mut c)?;
        Ok(Self(Mutex::new(c)))
    }

    /// In-memory database (tests).
    pub fn open_in_memory() -> StoreResult<Self> {
        let c = Connection::open_in_memory().map_err(be)?;
        c.execute_batch(SCHEMA).map_err(be)?;
        Ok(Self(Mutex::new(c)))
    }

    fn conn(&self) -> StoreResult<MutexGuard<'_, Connection>> {
        self.0
            .lock()
            .map_err(|_| StoreError::Backend("lock poisoned".into()))
    }

    fn modify_entitlements(
        &self,
        sub: &str,
        f: impl FnOnce(&mut Vec<Entitlement>) -> bool,
    ) -> StoreResult<u64> {
        let mut c = self.conn()?;
        let tx = c.transaction().map_err(be)?;
        let cur: Option<(i64, String)> = tx
            .query_row(
                "SELECT revision, items FROM entitlements WHERE sub = ?1",
                params![sub],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(be)?;
        let (mut revision, mut items) = match cur {
            Some((r, i)) => (rev(r)?, from_json::<Vec<Entitlement>>(&i)?),
            None => (0, Vec::new()),
        };
        if f(&mut items) {
            revision += 1;
            tx.execute(
                "INSERT INTO entitlements (sub, revision, items) VALUES (?1, ?2, ?3)
                 ON CONFLICT(sub) DO UPDATE SET revision = excluded.revision, items = excluded.items",
                params![sub, rev_i(revision)?, to_json(&items)?],
            )
            .map_err(be)?;
        }
        tx.commit().map_err(be)?;
        Ok(revision)
    }
}

impl super::Probe for SqliteStore {
    fn ping(&self) -> StoreResult<()> {
        self.conn()?
            .query_row("SELECT 1", [], |_| Ok(()))
            .map_err(be)
    }
}

impl EntitlementStore for SqliteStore {
    fn delete_holder(&self, sub: &str) -> StoreResult<bool> {
        Ok(self
            .conn()?
            .execute("DELETE FROM entitlements WHERE sub = ?1", params![sub])
            .map_err(be)?
            > 0)
    }

    fn get(&self, sub: &str) -> StoreResult<EntitlementSet> {
        let c = self.conn()?;
        let row: Option<(i64, String)> = c
            .query_row(
                "SELECT revision, items FROM entitlements WHERE sub = ?1",
                params![sub],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(be)?;
        match row {
            Some((r, i)) => Ok(EntitlementSet {
                revision: rev(r)?,
                items: from_json(&i)?,
            }),
            None => Ok(EntitlementSet::default()),
        }
    }

    fn upsert(&self, sub: &str, e: Entitlement) -> StoreResult<u64> {
        self.modify_entitlements(sub, |items| merge_entitlement(items, e))
    }

    fn revoke(
        &self,
        sub: &str,
        item: &ItemId,
        reason: fsip_protocol::EndedReason,
        at: fsip_protocol::UtcTime,
    ) -> StoreResult<u64> {
        self.modify_entitlements(sub, |items| super::end_entitlement(items, item, reason, at))
    }
}

impl KeyStore for SqliteStore {
    fn keys_for(&self, item: &ItemId) -> StoreResult<Vec<StoredKey>> {
        let c = self.conn()?;
        let mut st = c
            .prepare(
                "SELECT key_id, release_at, key FROM content_keys WHERE item = ?1 ORDER BY key_id",
            )
            .map_err(be)?;
        let rows = st
            .query_map(params![item.as_str()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            })
            .map_err(be)?;
        let mut out = Vec::new();
        for row in rows {
            let (key_id, release_at, mut raw) = row.map_err(be)?;
            let key: [u8; 32] = raw
                .as_slice()
                .try_into()
                .map_err(|_| StoreError::Corrupt("key length".into()))?;
            zeroize::Zeroize::zeroize(&mut raw);
            out.push(StoredKey {
                key_id,
                release_at: release_at.and_then(UtcTime::from_unix),
                key: Sealed::new(key),
            });
        }
        Ok(out)
    }

    fn put(&self, item: &ItemId, key: StoredKey) -> StoreResult<()> {
        let raw = key.key.expose_for_storage();
        self.conn()?
            .execute(
                "INSERT OR REPLACE INTO content_keys (item, key_id, release_at, key) VALUES (?1, ?2, ?3, ?4)",
                params![
                    item.as_str(),
                    key.key_id,
                    key.release_at.map(|t| t.unix()),
                    raw.as_slice()
                ],
            )
            .map_err(be)?;
        Ok(())
    }
}

impl OfferStore for SqliteStore {
    fn get(&self, id: &str) -> StoreResult<Option<OfferRecord>> {
        let s: Option<String> = self
            .conn()?
            .query_row("SELECT data FROM offers WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(be)?;
        s.as_deref().map(from_json).transpose()
    }

    fn put(&self, rec: OfferRecord) -> StoreResult<()> {
        self.conn()?
            .execute(
                "INSERT OR REPLACE INTO offers (id, data) VALUES (?1, ?2)",
                params![rec.offer.id, to_json(&rec)?],
            )
            .map_err(be)?;
        Ok(())
    }
}

fn order_rows(c: &Connection, sql: &str, p: &str) -> StoreResult<Vec<OrderRecord>> {
    let mut st = c.prepare(sql).map_err(be)?;
    let rows = st
        .query_map(params![p], |r| r.get::<_, String>(0))
        .map_err(be)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(from_json(&r.map_err(be)?)?);
    }
    Ok(out)
}

impl OrderStore for SqliteStore {
    fn insert(&self, o: &OrderRecord) -> StoreResult<()> {
        self.conn()?
            .execute(
                "INSERT INTO orders (order_id, sub, status, payment_ref, created, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    o.order_id,
                    o.sub,
                    o.status.as_str(),
                    o.payment_ref,
                    o.created_at.unix(),
                    to_json(o)?
                ],
            )
            .map_err(be)?;
        Ok(())
    }

    fn get(&self, order_id: &str) -> StoreResult<Option<OrderRecord>> {
        let c = self.conn()?;
        Ok(
            order_rows(&c, "SELECT data FROM orders WHERE order_id = ?1", order_id)?
                .into_iter()
                .next(),
        )
    }

    fn update(&self, o: &OrderRecord, expected: &OrderStatus) -> StoreResult<bool> {
        let n = self
            .conn()?
            .execute(
                "UPDATE orders SET status = ?2, payment_ref = ?3, data = ?4 WHERE order_id = ?1 AND status = ?5",
                params![
                    o.order_id,
                    o.status.as_str(),
                    o.payment_ref,
                    to_json(o)?,
                    expected.as_str()
                ],
            )
            .map_err(be)?;
        Ok(n == 1)
    }

    fn list(&self, sub: &str) -> StoreResult<Vec<OrderRecord>> {
        let c = self.conn()?;
        order_rows(
            &c,
            "SELECT data FROM orders WHERE sub = ?1 ORDER BY created DESC, rowid DESC",
            sub,
        )
    }

    fn by_payment_ref(&self, payment_ref: &str) -> StoreResult<Option<OrderRecord>> {
        let c = self.conn()?;
        Ok(order_rows(
            &c,
            "SELECT data FROM orders WHERE payment_ref = ?1",
            payment_ref,
        )?
        .into_iter()
        .next())
    }
}

impl RedeemStore for SqliteStore {
    fn add_batch(&self, batch: &super::CodeBatch, hashes: &[String]) -> StoreResult<()> {
        let mut c = self.conn()?;
        let tx = c.transaction().map_err(be)?;
        tx.execute(
            "INSERT OR REPLACE INTO redeem_batches (id, created, data) VALUES (?1, ?2, ?3)",
            params![batch.id, batch.created_at.unix(), to_json(batch)?],
        )
        .map_err(be)?;
        for h in hashes {
            tx.execute(
                "INSERT OR IGNORE INTO redeem_hashes (hash, batch) VALUES (?1, ?2)",
                params![h, batch.id],
            )
            .map_err(be)?;
        }
        tx.commit().map_err(be)
    }

    fn lookup(&self, hash: &str) -> StoreResult<Option<super::CodeRecord>> {
        let c = self.conn()?;
        let row: Option<(String, bool, bool)> = c
            .query_row(
                "SELECT b.data, h.revoked, h.paused FROM redeem_hashes h
                 JOIN redeem_batches b ON b.id = h.batch WHERE h.hash = ?1",
                params![hash],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(be)?;
        row.map(|(d, revoked, paused)| {
            Ok(super::CodeRecord {
                batch: from_json(&d)?,
                revoked,
                paused,
            })
        })
        .transpose()
    }

    fn claim(&self, hash: &str, holder: &str, at: i64) -> StoreResult<super::Claim> {
        let mut c = self.conn()?;
        // IMMEDIATE: count and record without another writer in between.
        let tx = c
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(be)?;
        let batch: Option<String> = tx
            .query_row(
                "SELECT b.data FROM redeem_hashes h JOIN redeem_batches b ON b.id = h.batch
                 WHERE h.hash = ?1",
                params![hash],
                |r| r.get(0),
            )
            .optional()
            .map_err(be)?;
        let Some(batch) = batch else {
            return Ok(super::Claim::Unknown);
        };
        let batch: super::CodeBatch = from_json(&batch)?;
        let again: Option<i64> = tx
            .query_row(
                "SELECT at FROM redemptions WHERE hash = ?1 AND holder = ?2",
                params![hash, holder],
                |r| r.get(0),
            )
            .optional()
            .map_err(be)?;
        if again.is_some() {
            return Ok(super::Claim::Again);
        }
        let n: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM redemptions WHERE hash = ?1",
                params![hash],
                |r| r.get(0),
            )
            .map_err(be)?;
        if n >= i64::from(batch.max_redemptions) {
            return Ok(super::Claim::Exhausted);
        }
        tx.execute(
            "INSERT INTO redemptions (hash, holder, at) VALUES (?1, ?2, ?3)",
            params![hash, holder, at],
        )
        .map_err(be)?;
        tx.commit().map_err(be)?;
        Ok(super::Claim::Claimed)
    }

    fn fail(&self, hash: &str, day: i64) -> StoreResult<bool> {
        let c = self.conn()?;
        c.execute(
            "UPDATE redeem_hashes SET fails = CASE WHEN fail_day = ?2 THEN fails + 1 ELSE 1 END,
               fail_day = ?2 WHERE hash = ?1",
            params![hash, day],
        )
        .map_err(be)?;
        c.execute(
            "UPDATE redeem_hashes SET paused = 1 WHERE hash = ?1 AND fails >= ?2",
            params![hash, super::PAUSE_AFTER_FAILURES],
        )
        .map_err(be)?;
        Ok(c.query_row(
            "SELECT paused FROM redeem_hashes WHERE hash = ?1",
            params![hash],
            |r| r.get::<_, bool>(0),
        )
        .optional()
        .map_err(be)?
        .unwrap_or(false))
    }

    fn batches(&self) -> StoreResult<Vec<super::BatchStats>> {
        let c = self.conn()?;
        let mut st = c
            .prepare(
                "SELECT b.data,
                   (SELECT COUNT(*) FROM redemptions r JOIN redeem_hashes h ON h.hash = r.hash WHERE h.batch = b.id),
                   (SELECT COUNT(*) FROM redeem_hashes h WHERE h.batch = b.id AND h.revoked = 1),
                   (SELECT COUNT(*) FROM redeem_hashes h WHERE h.batch = b.id AND h.paused = 1)
                 FROM redeem_batches b ORDER BY b.created DESC, b.rowid DESC",
            )
            .map_err(be)?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(be)?;
        let n = |v: i64| u32::try_from(v).unwrap_or(u32::MAX);
        rows.map(|r| {
            let (d, a, b, p) = r.map_err(be)?;
            Ok(super::BatchStats {
                batch: from_json(&d)?,
                redemptions: n(a),
                revoked_codes: n(b),
                paused_codes: n(p),
            })
        })
        .collect()
    }

    fn revoke_codes(
        &self,
        batch: &str,
        hash: Option<&str>,
        at: UtcTime,
    ) -> StoreResult<Option<Vec<String>>> {
        let mut c = self.conn()?;
        let tx = c.transaction().map_err(be)?;
        let data: Option<String> = tx
            .query_row(
                "SELECT data FROM redeem_batches WHERE id = ?1",
                params![batch],
                |r| r.get(0),
            )
            .optional()
            .map_err(be)?;
        let Some(data) = data else {
            return Ok(None);
        };
        let holders: Vec<String> = match hash {
            None => {
                let mut b: super::CodeBatch = from_json(&data)?;
                b.revoked_at = Some(at);
                tx.execute(
                    "UPDATE redeem_batches SET data = ?2 WHERE id = ?1",
                    params![batch, to_json(&b)?],
                )
                .map_err(be)?;
                let mut st = tx
                    .prepare(
                        "SELECT DISTINCT r.holder FROM redemptions r JOIN redeem_hashes h
                         ON h.hash = r.hash WHERE h.batch = ?1 ORDER BY r.holder",
                    )
                    .map_err(be)?;

                st.query_map(params![batch], |r| r.get(0))
                    .map_err(be)?
                    .collect::<Result<Vec<String>, _>>()
                    .map_err(be)?
            }
            Some(h) => {
                let n = tx
                    .execute(
                        "UPDATE redeem_hashes SET revoked = 1 WHERE hash = ?1 AND batch = ?2",
                        params![h, batch],
                    )
                    .map_err(be)?;
                if n == 0 {
                    return Ok(None);
                }
                let mut st = tx
                    .prepare("SELECT holder FROM redemptions WHERE hash = ?1 ORDER BY holder")
                    .map_err(be)?;

                st.query_map(params![h], |r| r.get(0))
                    .map_err(be)?
                    .collect::<Result<Vec<String>, _>>()
                    .map_err(be)?
            }
        };
        tx.commit().map_err(be)?;
        Ok(Some(holders))
    }
}

impl super::ratings::RatingStore for SqliteStore {
    fn put_rating(&self, item: &str, author: &str, value: i64, at: i64) -> StoreResult<()> {
        self.conn()?
            .execute(
                "INSERT OR REPLACE INTO ratings (item, author, value, at) VALUES (?1, ?2, ?3, ?4)",
                params![item, author, value, at],
            )
            .map_err(be)?;
        Ok(())
    }

    fn get_rating(&self, item: &str, author: &str) -> StoreResult<Option<(i64, i64)>> {
        self.conn()?
            .query_row(
                "SELECT value, at FROM ratings WHERE item = ?1 AND author = ?2",
                params![item, author],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(be)
    }

    fn delete_rating(&self, item: &str, author: &str) -> StoreResult<bool> {
        Ok(self
            .conn()?
            .execute(
                "DELETE FROM ratings WHERE item = ?1 AND author = ?2",
                params![item, author],
            )
            .map_err(be)?
            > 0)
    }

    fn histogram(&self, item: &str) -> StoreResult<Vec<(i64, u64)>> {
        let c = self.conn()?;
        let mut st = c
            .prepare("SELECT value, COUNT(*) FROM ratings WHERE item = ?1 GROUP BY value")
            .map_err(be)?;
        let rows = st
            .query_map(params![item], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(be)?;
        rows.map(|r| {
            r.map(|(v, n)| (v, u64::try_from(n).unwrap_or(0)))
                .map_err(be)
        })
        .collect()
    }

    fn erase_author(&self, author: &str) -> StoreResult<u64> {
        let n = self
            .conn()?
            .execute("DELETE FROM ratings WHERE author = ?1", params![author])
            .map_err(be)?;
        Ok(n as u64)
    }
}

/// Migration of the old table `redeem_codes` (plaintext codes, before 2027-01-J): one
/// batch per identical entitlement, codes as hashes, redemptions stay; the old table
/// is emptied and removed.
fn migrate_legacy_codes(c: &mut Connection) -> StoreResult<()> {
    let exists: bool = c
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'redeem_codes'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(be)?
        > 0;
    if !exists {
        return Ok(());
    }
    // Overwrite freed pages: no plaintext code stays in the file.
    c.execute_batch("PRAGMA secure_delete = ON;").map_err(be)?;
    let tx = c.transaction().map_err(be)?;
    let rows: Vec<(String, String, Option<String>)> = {
        let mut st = tx
            .prepare("SELECT code, entitlement, redeemed_by FROM redeem_codes")
            .map_err(be)?;

        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(be)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(be)?
    };
    let mut groups: std::collections::BTreeMap<String, Vec<(String, Option<String>)>> =
        std::collections::BTreeMap::new();
    for (code, ent, by) in rows {
        groups.entry(ent).or_default().push((code, by));
    }
    for (ent, codes) in groups {
        let e: Entitlement = from_json(&ent)?;
        let id = super::codes::legacy_id(&ent);
        let b = super::codes::legacy_batch(&id, &e, u32::try_from(codes.len()).unwrap_or(u32::MAX));
        tx.execute(
            "INSERT OR REPLACE INTO redeem_batches (id, created, data) VALUES (?1, 0, ?2)",
            params![id, to_json(&b)?],
        )
        .map_err(be)?;
        for (code, by) in codes {
            let h = super::code_hash(&fsip_admin::pairing::normalize(&code));
            tx.execute(
                "INSERT OR IGNORE INTO redeem_hashes (hash, batch) VALUES (?1, ?2)",
                params![h, id],
            )
            .map_err(be)?;
            if let Some(by) = by {
                tx.execute(
                    "INSERT OR IGNORE INTO redemptions (hash, holder, at) VALUES (?1, ?2, 0)",
                    params![h, by],
                )
                .map_err(be)?;
            }
        }
    }
    tx.execute("DELETE FROM redeem_codes", []).map_err(be)?;
    tx.execute("DROP TABLE redeem_codes", []).map_err(be)?;
    tx.commit().map_err(be)
}

impl IdempotencyStore for SqliteStore {
    fn begin(&self, key: &str, request_hash: &str, now: i64) -> StoreResult<IdemBegin> {
        let mut c = self.conn()?;
        let tx = c.transaction().map_err(be)?;
        let row: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT request_hash, response FROM idempotency WHERE key = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(be)?;
        let out = match row {
            None => {
                tx.execute(
                    "INSERT INTO idempotency (key, request_hash, created) VALUES (?1, ?2, ?3)",
                    params![key, request_hash, now],
                )
                .map_err(be)?;
                IdemBegin::Fresh
            }
            Some((h, _)) if h != request_hash => IdemBegin::Mismatch,
            Some((_, None)) => IdemBegin::InProgress,
            Some((_, Some(r))) => IdemBegin::Replay(from_json(&r)?),
        };
        tx.commit().map_err(be)?;
        Ok(out)
    }

    fn finish(&self, key: &str, resp: &StoredResponse) -> StoreResult<()> {
        self.conn()?
            .execute(
                "UPDATE idempotency SET response = ?2 WHERE key = ?1",
                params![key, to_json(resp)?],
            )
            .map_err(be)?;
        Ok(())
    }

    fn abort(&self, key: &str) -> StoreResult<()> {
        self.conn()?
            .execute("DELETE FROM idempotency WHERE key = ?1", params![key])
            .map_err(be)?;
        Ok(())
    }
}

impl ReportStore for SqliteStore {
    fn list(&self, limit: usize) -> StoreResult<Vec<(ReportRequest, ReportResponse)>> {
        let c = self.conn()?;
        let mut st = c
            .prepare("SELECT request, response FROM reports")
            .map_err(be)?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(be)?;
        let mut v: Vec<(ReportRequest, ReportResponse)> = rows
            .map(|r| {
                let (a, b) = r.map_err(be)?;
                Ok((from_json(&a)?, from_json(&b)?))
            })
            .collect::<StoreResult<_>>()?;
        v.sort_by_key(|x| std::cmp::Reverse(x.1.received_at.unix()));
        v.truncate(limit);
        Ok(v)
    }

    fn update(
        &self,
        id: &str,
        status: fsip_protocol::ReportStatus,
        decision: Option<fsip_protocol::LocalizedText>,
        at: UtcTime,
    ) -> StoreResult<Option<ReportResponse>> {
        let Some(mut r) = ReportStore::get(self, id)? else {
            return Ok(None);
        };
        r.status = Some(status);
        if decision.is_some() {
            r.decision = decision;
        }
        r.updated_at = Some(at);
        self.conn()?
            .execute(
                "UPDATE reports SET response = ?2 WHERE id = ?1",
                params![id, to_json(&r)?],
            )
            .map_err(be)?;
        Ok(Some(r))
    }

    fn insert(&self, id: &str, req: &ReportRequest, resp: &ReportResponse) -> StoreResult<()> {
        self.conn()?
            .execute(
                "INSERT INTO reports (id, request, response) VALUES (?1, ?2, ?3)",
                params![id, to_json(req)?, to_json(resp)?],
            )
            .map_err(be)?;
        Ok(())
    }

    fn get(&self, id: &str) -> StoreResult<Option<ReportResponse>> {
        let s: Option<String> = self
            .conn()?
            .query_row(
                "SELECT response FROM reports WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(be)?;
        s.as_deref().map(from_json).transpose()
    }
}

#[cfg(test)]
mod migration_tests {
    use crate::store::admin::AdminStore;
    use crate::store::docs::DocStore;
    use crate::store::{EntitlementStore, RedeemStore};

    /// A database of an older version (without the `docs` table, code batches without `spaces`,
    /// with admin data, audit log, codes, entitlements and replay entries) is taken over
    /// losslessly on opening.
    #[test]
    fn old_database_is_extended() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("fsip.db");
        {
            let s = super::SqliteStore::open(&path).unwrap();
            crate::store::admin::contract(&s);
            let e: fsip_protocol::Entitlement = serde_json::from_value(serde_json::json!(
                {"item": "de.x.a", "grant": ["download"], "source": "purchase"}))
            .unwrap();
            s.upsert("customer", e).unwrap();
            let b = crate::store::codes::legacy_batch(
                "rb_alt",
                &serde_json::from_value(serde_json::json!(
                {"item": "de.x.a", "grant": ["download"], "source": "redeem"}))
                .unwrap(),
                1,
            );
            s.add_batch(&b, &["h1".into()]).unwrap();
            assert!(crate::auth::ReplayCache::insert_new(
                &s,
                "jti-1",
                i64::MAX / 2,
                0
            ));
            // Roll back to the old state.
            let c = s.conn().unwrap();
            c.execute("DROP TABLE docs", []).unwrap();
            c.execute(
                "UPDATE redeem_batches SET data = replace(data, ',\"spaces\":[]', '')",
                [],
            )
            .unwrap();
        }
        let audit_before;
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            let n: i64 = c
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE name = 'docs'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 0, "old version without docs");
            audit_before = c
                .query_row("SELECT count(*) FROM admin_audit", [], |r| {
                    r.get::<_, i64>(0)
                })
                .unwrap();
        }
        let s = super::SqliteStore::open(&path).unwrap();
        // Everything still there.
        assert_eq!(s.audit_list(0, 1000).unwrap().len() as i64, audit_before);
        fsip_admin::audit::verify_chain(&s.audit_list(0, 1000).unwrap(), None).unwrap();
        assert!(!s.keys().unwrap().is_empty());
        assert_eq!(s.get("customer").unwrap().items.len(), 1);
        let rec = s.lookup("h1").unwrap().unwrap();
        assert!(rec.batch.spaces.is_empty());
        assert!(
            !crate::auth::ReplayCache::insert_new(&s, "jti-1", i64::MAX / 2, 0),
            "replay stays blocked"
        );
        // New tables are usable.
        s.doc_put("x", "k", b"v").unwrap();
        assert_eq!(s.doc_get("x", "k").unwrap().unwrap(), b"v");
        assert!(s.delete_holder("customer").unwrap());
    }
}

#[cfg(test)]
mod admin_tests {
    #[test]
    fn admin_contract() {
        let s = super::SqliteStore::open_in_memory().unwrap();
        crate::store::admin::contract(&s);
    }

    #[test]
    fn tampered_audit_log_is_detected() {
        use crate::store::admin::AdminStore;
        let s = super::SqliteStore::open_in_memory().unwrap();
        crate::store::admin::contract(&s);
        let before = s.audit_list(0, 100).unwrap();
        fsip_admin::audit::verify_chain(&before, None).unwrap();
        // Someone with access to the database changes an entry …
        s.conn()
            .unwrap()
            .execute(
                "UPDATE admin_audit SET data = replace(data, '\"x1\"', '\"harmless\"') WHERE seq = 2",
                [],
            )
            .unwrap();
        let after = s.audit_list(0, 100).unwrap();
        assert_ne!(before, after);
        assert!(fsip_admin::audit::verify_chain(&after, None).is_err());
        // … or deletes the last one: a stored head reveals it.
        let head = s.audit_head().unwrap();
        s.conn()
            .unwrap()
            .execute("DELETE FROM admin_audit WHERE seq = 3", [])
            .unwrap();
        let cut = s.audit_list(0, 100).unwrap();
        assert!(fsip_admin::audit::verify_chain(&cut, head.as_ref()).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsip_protocol::{EntitlementSource, Grant};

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

    #[test]
    fn revision_increases_and_persists_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.db");
        {
            let s = SqliteStore::open(&p).unwrap();
            assert_eq!(s.upsert("u", ent("a.b")).unwrap(), 1);
            assert_eq!(s.upsert("u", ent("a.b")).unwrap(), 1);
            assert_eq!(s.upsert("u", ent("a.c")).unwrap(), 2);
        }
        let s = SqliteStore::open(&p).unwrap();
        assert_eq!(EntitlementStore::get(&s, "u").unwrap().revision, 2);
        let at: fsip_protocol::UtcTime = "2026-12-10T14:03:00Z".parse().unwrap();
        assert_eq!(
            s.revoke(
                "u",
                &ItemId::new("a.b"),
                fsip_protocol::EndedReason::Refunded,
                at
            )
            .unwrap(),
            3
        );
        // Ended entitlements stay as entries with a reason (spec §8).
        let set = EntitlementStore::get(&s, "u").unwrap();
        let ended = set.items.iter().find(|e| e.item.as_str() == "a.b").unwrap();
        assert!(!ended.is_active());
        assert!(ended.grant.is_empty());
        assert_eq!(
            ended.ended_reason,
            Some(fsip_protocol::EndedReason::Refunded)
        );
        ended.validate().unwrap();
        // Ending a second time changes nothing.
        assert_eq!(
            s.revoke(
                "u",
                &ItemId::new("a.b"),
                fsip_protocol::EndedReason::Revoked,
                at
            )
            .unwrap(),
            3
        );
        // After more than 90 days the entry drops out on the next end.
        let later = at.plus_seconds(91 * 86_400);
        s.revoke(
            "u",
            &ItemId::new("a.c"),
            fsip_protocol::EndedReason::Revoked,
            later,
        )
        .unwrap();
        let set = EntitlementStore::get(&s, "u").unwrap();
        assert!(set.items.iter().all(|e| e.item.as_str() != "a.b"));
    }

    #[test]
    fn old_codes_are_migrated_as_hashes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("alt.db");
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(
                "CREATE TABLE redeem_codes (code TEXT PRIMARY KEY, entitlement TEXT NOT NULL, redeemed_by TEXT);",
            )
            .unwrap();
            let e = serde_json::to_string(&ent("a.d")).unwrap();
            c.execute(
                "INSERT INTO redeem_codes VALUES ('ABCD-EFGH', ?1, NULL), ('WXYZ-2345', ?1, 'customer-1')",
                params![e],
            )
            .unwrap();
        }
        let s = SqliteStore::open(&p).unwrap();
        let h = crate::store::code_hash("ABCDEFGH");
        let r = s.lookup(&h).unwrap().unwrap();
        assert_eq!(r.batch.max_redemptions, 1);
        assert_eq!(
            s.claim(&h, "customer-2", 1).unwrap(),
            crate::store::Claim::Claimed
        );
        let used = crate::store::code_hash("WXYZ2345");
        assert_eq!(
            s.claim(&used, "customer-1", 1).unwrap(),
            crate::store::Claim::Again
        );
        assert_eq!(
            s.claim(&used, "customer-3", 1).unwrap(),
            crate::store::Claim::Exhausted
        );
        drop(s);
        // No plaintext code left in the file (not even in the WAL after closing).
        let bytes = std::fs::read(&p).unwrap();
        assert!(!bytes.windows(9).any(|w| w == b"ABCD-EFGH"));
        crate::store::contract::redeem_codes(&SqliteStore::open_in_memory().unwrap());
    }

    #[test]
    fn idempotency_and_keys() {
        let s = SqliteStore::open_in_memory().unwrap();
        assert_eq!(s.begin("k", "h", 0).unwrap(), IdemBegin::Fresh);
        assert_eq!(s.begin("k", "h", 0).unwrap(), IdemBegin::InProgress);
        assert_eq!(s.begin("k", "x", 0).unwrap(), IdemBegin::Mismatch);
        let r = StoredResponse {
            status: 200,
            content_type: "application/json".into(),
            body: b"{}".to_vec(),
        };
        s.finish("k", &r).unwrap();
        assert_eq!(s.begin("k", "h", 0).unwrap(), IdemBegin::Replay(r));
        let item = ItemId::new("a.b");
        KeyStore::put(
            &s,
            &item,
            StoredKey {
                key_id: "k1".into(),
                release_at: None,
                key: Sealed::new([9; 32]),
            },
        )
        .unwrap();
        let ks = s.keys_for(&item).unwrap();
        assert_eq!(ks[0].key.open(), &[9; 32]);
    }
}

/// Maximum number of stored replay entries (afterwards requests are rejected, fail closed).
const MAX_REPLAY_ROWS: i64 = 5_000_000;

impl crate::auth::ReplayCache for SqliteStore {
    fn insert_new(&self, key: &str, expires_unix: i64, now_unix: i64) -> bool {
        let res = (|| -> StoreResult<bool> {
            let mut c = self.conn()?;
            let tx = c.transaction().map_err(be)?;
            let seen: Option<i64> = tx
                .query_row(
                    "SELECT expires FROM replay WHERE key = ?1",
                    params![key],
                    |r| r.get(0),
                )
                .optional()
                .map_err(be)?;
            if seen.is_some_and(|e| e >= now_unix) {
                return Ok(false);
            }
            // Delete expired entries via the index.
            tx.execute("DELETE FROM replay WHERE expires < ?1", params![now_unix])
                .map_err(be)?;
            let n: i64 = tx
                .query_row("SELECT COUNT(*) FROM replay", [], |r| r.get(0))
                .map_err(be)?;
            if n >= MAX_REPLAY_ROWS {
                return Ok(false);
            }
            tx.execute(
                "INSERT INTO replay (key, expires) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET expires = excluded.expires",
                params![key, expires_unix],
            )
            .map_err(be)?;
            tx.commit().map_err(be)?;
            Ok(true)
        })();
        // Storage error: reject (fail closed).
        res.unwrap_or(false)
    }
}

impl crate::ratelimit::RateLimitStore for SqliteStore {
    fn take(
        &self,
        key: &str,
        limit: crate::ratelimit::Limit,
        now_ms: i64,
    ) -> StoreResult<Result<(), u64>> {
        let mut c = self.conn()?;
        let tx = c.transaction().map_err(be)?;
        let row: Option<(f64, i64)> = tx
            .query_row(
                "SELECT tokens, updated FROM rate_buckets WHERE key = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(be)?;
        let mut b = match row {
            Some((tokens, updated)) => crate::ratelimit::Bucket { tokens, updated },
            None => crate::ratelimit::Bucket::full(limit, now_ms),
        };
        let out = b.take(limit, now_ms);
        tx.execute(
            "INSERT INTO rate_buckets (key, tokens, updated) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET tokens = excluded.tokens, updated = excluded.updated",
            params![key, b.tokens, b.updated],
        )
        .map_err(be)?;
        tx.commit().map_err(be)?;
        Ok(out)
    }
}

#[cfg(test)]
mod state_tests {
    use super::*;
    use crate::auth::ReplayCache;
    use crate::ratelimit::{Limit, RateLimitStore};

    #[test]
    fn replay_and_limits_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.db");
        {
            let s = SqliteStore::open(&p).unwrap();
            assert!(s.insert_new("jkt:1", 100, 0));
            assert!(!s.insert_new("jkt:1", 100, 10));
            assert_eq!(s.take("k", Limit::new(1, 1), 0).unwrap(), Ok(()));
            assert!(s.take("k", Limit::new(1, 1), 0).unwrap().is_err());
        }
        let s = SqliteStore::open(&p).unwrap();
        assert!(
            !s.insert_new("jkt:1", 100, 20),
            "replay detected after restart"
        );
        assert!(s.insert_new("jkt:1", 300, 200), "expired: free again");
        assert!(s.take("k", Limit::new(1, 1), 1000).unwrap().is_err());
        assert_eq!(s.take("k", Limit::new(1, 1), 60_000).unwrap(), Ok(()));
    }
}

impl super::admin::AdminStore for SqliteStore {
    fn instance(&self) -> StoreResult<String> {
        let c = self.conn()?;
        c.execute(
            "INSERT OR IGNORE INTO admin_meta (name, value) VALUES ('instance', ?1)",
            params![super::admin::random_instance()],
        )
        .map_err(be)?;
        c.query_row(
            "SELECT value FROM admin_meta WHERE name = 'instance'",
            [],
            |r| r.get(0),
        )
        .map_err(be)
    }

    fn keys(&self) -> StoreResult<Vec<fsip_admin::proto::AdminKeyInfo>> {
        let c = self.conn()?;
        let mut st = c
            .prepare("SELECT data FROM admin_keys ORDER BY key_id")
            .map_err(be)?;
        let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(be)?;
        rows.map(|r| from_json(&r.map_err(be)?)).collect()
    }

    fn key(&self, key_id: &str) -> StoreResult<Option<fsip_admin::proto::AdminKeyInfo>> {
        let s: Option<String> = self
            .conn()?
            .query_row(
                "SELECT data FROM admin_keys WHERE key_id = ?1",
                params![key_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(be)?;
        s.map(|s| from_json(&s)).transpose()
    }

    fn put_key(&self, k: &fsip_admin::proto::AdminKeyInfo) -> StoreResult<()> {
        self.conn()?
            .execute(
                "INSERT INTO admin_keys (key_id, data) VALUES (?1, ?2)
                 ON CONFLICT (key_id) DO UPDATE SET data = excluded.data",
                params![k.key_id, to_json(k)?],
            )
            .map_err(be)?;
        Ok(())
    }

    fn remove_key(&self, key_id: &str) -> StoreResult<super::admin::RemoveKey> {
        let mut c = self.conn()?;
        let tx = c.transaction().map_err(be)?;
        let all: Vec<fsip_admin::proto::AdminKeyInfo> = {
            let mut st = tx.prepare("SELECT data FROM admin_keys").map_err(be)?;
            let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(be)?;
            rows.map(|r| from_json(&r.map_err(be)?))
                .collect::<StoreResult<_>>()?
        };
        let Some(k) = all.iter().find(|k| k.key_id == key_id) else {
            return Ok(super::admin::RemoveKey::NotFound);
        };
        if k.role == fsip_admin::Role::Owner && super::admin::other_owners(&all, key_id) == 0 {
            return Ok(super::admin::RemoveKey::LastOwner);
        }
        tx.execute("DELETE FROM admin_keys WHERE key_id = ?1", params![key_id])
            .map_err(be)?;
        tx.commit().map_err(be)?;
        Ok(super::admin::RemoveKey::Removed)
    }

    fn put_pairing(&self, code_hash: &str, p: &super::admin::PendingPairing) -> StoreResult<()> {
        self.conn()?
            .execute(
                "INSERT INTO admin_pairings (code_hash, data, expires) VALUES (?1, ?2, ?3)",
                params![code_hash, to_json(p)?, p.expires],
            )
            .map_err(be)?;
        Ok(())
    }

    fn take_pairing(
        &self,
        code_hash: &str,
        now: i64,
    ) -> StoreResult<Option<super::admin::PendingPairing>> {
        let mut c = self.conn()?;
        let tx = c.transaction().map_err(be)?;
        tx.execute(
            "DELETE FROM admin_pairings WHERE expires <= ?1",
            params![now],
        )
        .map_err(be)?;
        let s: Option<String> = tx
            .query_row(
                "DELETE FROM admin_pairings WHERE code_hash = ?1 RETURNING data",
                params![code_hash],
                |r| r.get(0),
            )
            .optional()
            .map_err(be)?;
        tx.commit().map_err(be)?;
        s.map(|s| from_json(&s)).transpose()
    }

    fn audit_append(
        &self,
        e: fsip_admin::proto::AuditEntry,
    ) -> StoreResult<fsip_admin::proto::AuditEntry> {
        let mut c = self.conn()?;
        let tx = c
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(be)?;
        let last: Option<String> = tx
            .query_row(
                "SELECT data FROM admin_audit ORDER BY seq DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(be)?;
        let head = last
            .map(|s| from_json::<fsip_admin::proto::AuditEntry>(&s))
            .transpose()?
            .map(|l| fsip_admin::proto::AuditHead {
                seq: l.seq,
                hash: l.hash,
            });
        let e = super::admin::seal_entry(e, head.as_ref())?;
        tx.execute(
            "INSERT INTO admin_audit (seq, data) VALUES (?1, ?2)",
            params![rev_i(e.seq)?, to_json(&e)?],
        )
        .map_err(be)?;
        tx.commit().map_err(be)?;
        Ok(e)
    }

    fn audit_list(
        &self,
        after: u64,
        limit: usize,
    ) -> StoreResult<Vec<fsip_admin::proto::AuditEntry>> {
        let c = self.conn()?;
        let mut st = c
            .prepare("SELECT data FROM admin_audit WHERE seq > ?1 ORDER BY seq LIMIT ?2")
            .map_err(be)?;
        let rows = st
            .query_map(params![rev_i(after)?, limit as i64], |r| {
                r.get::<_, String>(0)
            })
            .map_err(be)?;
        rows.map(|r| from_json(&r.map_err(be)?)).collect()
    }

    fn audit_head(&self) -> StoreResult<Option<fsip_admin::proto::AuditHead>> {
        let s: Option<String> = self
            .conn()?
            .query_row(
                "SELECT data FROM admin_audit ORDER BY seq DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(be)?;
        Ok(s.map(|s| from_json::<fsip_admin::proto::AuditEntry>(&s))
            .transpose()?
            .map(|l| fsip_admin::proto::AuditHead {
                seq: l.seq,
                hash: l.hash,
            }))
    }

    fn try_lock(&self, name: &str, holder: &str, now: i64, ttl: i64) -> StoreResult<bool> {
        let n = self
            .conn()?
            .execute(
                "INSERT INTO admin_locks (name, holder, until) VALUES (?1, ?2, ?3)
                 ON CONFLICT (name) DO UPDATE SET holder = excluded.holder, until = excluded.until
                 WHERE admin_locks.holder = excluded.holder OR admin_locks.until <= ?4",
                params![name, holder, now + ttl, now],
            )
            .map_err(be)?;
        Ok(n == 1)
    }

    fn unlock(&self, name: &str, holder: &str) -> StoreResult<()> {
        self.conn()?
            .execute(
                "DELETE FROM admin_locks WHERE name = ?1 AND holder = ?2",
                params![name, holder],
            )
            .map_err(be)?;
        Ok(())
    }

    fn set_flag(&self, name: &str, value: &str, until: i64) -> StoreResult<()> {
        self.conn()?
            .execute(
                "INSERT INTO admin_flags (name, value, until) VALUES (?1, ?2, ?3)
                 ON CONFLICT (name) DO UPDATE SET value = excluded.value, until = excluded.until",
                params![name, value, until],
            )
            .map_err(be)?;
        Ok(())
    }

    fn take_flag(&self, name: &str, now: i64) -> StoreResult<Option<String>> {
        let row: Option<(String, i64)> = self
            .conn()?
            .query_row(
                "DELETE FROM admin_flags WHERE name = ?1 RETURNING value, until",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(be)?;
        Ok(row.filter(|(_, until)| *until > now).map(|(v, _)| v))
    }

    fn count(&self, key: &str, n: u64) -> StoreResult<()> {
        self.conn()?
            .execute(
                "INSERT INTO admin_counters (key, n) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET n = n + excluded.n",
                params![key, rev_i(n)?],
            )
            .map_err(be)?;
        Ok(())
    }

    fn counters(&self, prefix: &str) -> StoreResult<Vec<(String, u64)>> {
        let c = self.conn()?;
        let mut st = c
            .prepare("SELECT key, n FROM admin_counters WHERE substr(key, 1, length(?1)) = ?1 ORDER BY key")
            .map_err(be)?;
        let rows = st
            .query_map(params![prefix], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(be)?;
        rows.map(|r| {
            let (k, n) = r.map_err(be)?;
            Ok((k, rev(n)?))
        })
        .collect()
    }
}

impl super::docs::DocStore for SqliteStore {
    fn doc_get(&self, ns: &str, key: &str) -> StoreResult<Option<Vec<u8>>> {
        self.conn()?
            .query_row(
                "SELECT val FROM docs WHERE ns = ?1 AND key = ?2",
                params![ns, key],
                |r| r.get(0),
            )
            .optional()
            .map_err(be)
    }

    fn doc_put(&self, ns: &str, key: &str, val: &[u8]) -> StoreResult<()> {
        self.conn()?
            .execute(
                "INSERT OR REPLACE INTO docs (ns, key, val) VALUES (?1, ?2, ?3)",
                params![ns, key, val],
            )
            .map_err(be)?;
        Ok(())
    }

    fn doc_put_new(&self, ns: &str, key: &str, val: &[u8]) -> StoreResult<bool> {
        Ok(self
            .conn()?
            .execute(
                "INSERT OR IGNORE INTO docs (ns, key, val) VALUES (?1, ?2, ?3)",
                params![ns, key, val],
            )
            .map_err(be)?
            > 0)
    }

    fn doc_delete(&self, ns: &str, key: &str) -> StoreResult<bool> {
        Ok(self
            .conn()?
            .execute(
                "DELETE FROM docs WHERE ns = ?1 AND key = ?2",
                params![ns, key],
            )
            .map_err(be)?
            > 0)
    }

    fn doc_list(&self, ns: &str, prefix: &str) -> StoreResult<Vec<(String, Vec<u8>)>> {
        let c = self.conn()?;
        // Range query instead of LIKE: prefixes may contain `%` and `_`.
        let mut st = c
            .prepare("SELECT key, val FROM docs WHERE ns = ?1 AND key >= ?2 ORDER BY key")
            .map_err(be)?;
        let rows = st
            .query_map(params![ns, prefix], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .map_err(be)?;
        let mut out = Vec::new();
        for r in rows {
            let (k, v) = r.map_err(be)?;
            if !k.starts_with(prefix) {
                break;
            }
            out.push((k, v));
        }
        Ok(out)
    }
}
