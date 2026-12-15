//! All storage in PostgreSQL: shared state for multiple instances
//! (modes "multiple instances" and "cloud"). Feature `postgres`.
//!
//! * Tables with the prefix `fsip_`, created at startup (under an advisory lock
//!   so that instances starting at the same time do not interfere).
//! * Every promise is atomic in the database, not in the process: replay protection via
//!   `INSERT … ON CONFLICT … WHERE expired`, redeeming via a conditional
//!   `UPDATE`, rate limiting and revisions via `SELECT … FOR UPDATE`.
//! * Connections via [`super::pool::BlockingPool`]; TLS via rustls (roots from
//!   `webpki-roots`), except with `sslmode=disable`.

use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use fsip_protocol::misc::{ReportRequest, ReportResponse};
use fsip_protocol::{Entitlement, ItemId, OrderStatus, UtcTime};
use postgres::{Client, NoTls, Transaction};
use serde::Serialize;
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

use super::pool::{BlockingPool, Connector, PoolConfig};
use super::{
    EntitlementSet, EntitlementStore, IDEMPOTENCY_PENDING_SECS, IDEMPOTENCY_TTL_SECS, IdemBegin,
    IdempotencyStore, KeyStore, OfferRecord, OfferStore, OrderRecord, OrderStore, RedeemStore,
    ReportStore, Sealed, StoreError, StoreResult, StoredKey, StoredResponse, merge_entitlement,
};

const SCHEMA: &str = r"
CREATE TABLE IF NOT EXISTS fsip_entitlements (
  sub TEXT PRIMARY KEY, revision BIGINT NOT NULL, items TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS fsip_content_keys (
  item TEXT NOT NULL, key_id TEXT NOT NULL, release_at BIGINT, key BYTEA NOT NULL,
  PRIMARY KEY (item, key_id));
CREATE TABLE IF NOT EXISTS fsip_offers (id TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS fsip_orders (
  seq BIGSERIAL, order_id TEXT PRIMARY KEY, sub TEXT NOT NULL, status TEXT NOT NULL,
  payment_ref TEXT, created BIGINT NOT NULL, data TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS fsip_orders_sub ON fsip_orders (sub, created);
CREATE INDEX IF NOT EXISTS fsip_orders_payment ON fsip_orders (payment_ref);
CREATE TABLE IF NOT EXISTS fsip_docs (
  ns TEXT NOT NULL, key TEXT NOT NULL, val BYTEA NOT NULL, PRIMARY KEY (ns, key));
CREATE TABLE IF NOT EXISTS fsip_ratings (
  item TEXT NOT NULL, author TEXT NOT NULL, value BIGINT NOT NULL, at BIGINT NOT NULL,
  PRIMARY KEY (item, author));
CREATE INDEX IF NOT EXISTS fsip_ratings_author ON fsip_ratings (author);
CREATE TABLE IF NOT EXISTS fsip_redeem_batches (
  id TEXT PRIMARY KEY, created BIGINT NOT NULL, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS fsip_redeem_hashes (
  hash TEXT PRIMARY KEY, batch TEXT NOT NULL, revoked BOOLEAN NOT NULL DEFAULT FALSE,
  paused BOOLEAN NOT NULL DEFAULT FALSE, fail_day BIGINT NOT NULL DEFAULT 0,
  fails BIGINT NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS fsip_redeem_hashes_batch ON fsip_redeem_hashes (batch);
CREATE TABLE IF NOT EXISTS fsip_redemptions (
  hash TEXT NOT NULL, holder TEXT NOT NULL, at BIGINT NOT NULL, PRIMARY KEY (hash, holder));
CREATE TABLE IF NOT EXISTS fsip_idempotency (
  key TEXT PRIMARY KEY, request_hash TEXT NOT NULL, created BIGINT NOT NULL, response TEXT);
CREATE TABLE IF NOT EXISTS fsip_reports (
  id TEXT PRIMARY KEY, request TEXT NOT NULL, response TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS fsip_replay (key TEXT PRIMARY KEY, expires BIGINT NOT NULL);
CREATE INDEX IF NOT EXISTS fsip_replay_expires ON fsip_replay (expires);
CREATE TABLE IF NOT EXISTS fsip_rate_buckets (
  key TEXT PRIMARY KEY, tokens DOUBLE PRECISION NOT NULL, updated BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS fsip_admin_meta (name TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS fsip_admin_keys (key_id TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS fsip_admin_pairings (
  code_hash TEXT PRIMARY KEY, data TEXT NOT NULL, expires BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS fsip_admin_audit (seq BIGINT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS fsip_admin_locks (
  name TEXT PRIMARY KEY, holder TEXT NOT NULL, until BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS fsip_admin_flags (
  name TEXT PRIMARY KEY, value TEXT NOT NULL, until BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS fsip_admin_counters (key TEXT PRIMARY KEY, n BIGINT NOT NULL);
";

/// ID of the advisory lock for appending to the audit log.
const AUDIT_LOCK: i64 = 0x4653_4950_0002;

/// ID of the advisory lock for creating the tables.
const MIGRATION_LOCK: i64 = 0x4653_4950_0001;
/// Every nth call cleans up expired entries.
const CLEANUP_EVERY: u64 = 1024;

fn be(e: postgres::Error) -> StoreError {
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

/// Connection details (the URL may contain a password).
pub struct PgConnector {
    url: Zeroizing<String>,
}

impl std::fmt::Debug for PgConnector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PgConnector(…)")
    }
}

fn tls_disabled(cfg: &postgres::Config) -> bool {
    cfg.get_ssl_mode() == postgres::config::SslMode::Disable
}

fn rustls_connector() -> StoreResult<tokio_postgres_rustls::MakeRustlsConnect> {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    // The workspace uses `ring` throughout (like reqwest/rustls in the client).
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| StoreError::Backend(format!("TLS: {e}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(tokio_postgres_rustls::MakeRustlsConnect::new(config))
}

impl Connector for PgConnector {
    type Conn = Client;

    fn connect(&self) -> StoreResult<Client> {
        let cfg = postgres::Config::from_str(&self.url)
            .map_err(|e| StoreError::Backend(format!("Postgres URL: {e}")))?;
        if tls_disabled(&cfg) {
            cfg.connect(NoTls).map_err(be)
        } else {
            cfg.connect(rustls_connector()?).map_err(be)
        }
    }
}

/// Postgres storage.
#[derive(Debug)]
pub struct PostgresStore {
    pool: BlockingPool<PgConnector>,
    calls: AtomicU64,
}

impl PostgresStore {
    /// Connects (`postgres://user:pass@host/db?sslmode=require`) and creates the
    /// tables. The URL appears in no error message.
    pub fn connect(url: &str, pool: PoolConfig) -> StoreResult<Self> {
        postgres::Config::from_str(url)
            .map_err(|_| StoreError::Backend("Postgres URL invalid".into()))?;
        let store = Self {
            pool: BlockingPool::new(
                PgConnector {
                    url: Zeroizing::new(url.to_owned()),
                },
                pool,
            )?,
            calls: AtomicU64::new(0),
        };
        store.pool.run(|c| {
            let mut tx = c.transaction().map_err(be)?;
            tx.execute("SELECT pg_advisory_xact_lock($1)", &[&MIGRATION_LOCK])
                .map_err(be)?;
            tx.batch_execute(SCHEMA).map_err(be)?;
            migrate_legacy_codes(&mut tx)?;
            tx.commit().map_err(be)
        })?;
        Ok(store)
    }

    /// Checks the connection (readiness).
    pub fn ping(&self) -> StoreResult<()> {
        self.pool
            .run(|c| c.simple_query("SELECT 1").map(|_| ()).map_err(be))
    }

    fn tx<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Transaction<'_>) -> StoreResult<R> + Send + 'static,
    ) -> StoreResult<R> {
        self.pool.run(move |c| {
            let mut tx = c.transaction().map_err(be)?;
            let out = f(&mut tx)?;
            tx.commit().map_err(be)?;
            Ok(out)
        })
    }

    fn due_cleanup(&self) -> bool {
        self.calls.fetch_add(1, Ordering::Relaxed) % CLEANUP_EVERY == 0
    }

    fn modify_entitlements(
        &self,
        sub: &str,
        f: impl FnOnce(&mut Vec<Entitlement>) -> bool + Send + 'static,
    ) -> StoreResult<u64> {
        let sub = sub.to_owned();
        self.tx(move |tx| {
            tx.execute(
                "INSERT INTO fsip_entitlements (sub, revision, items) VALUES ($1, 0, '[]')
                 ON CONFLICT (sub) DO NOTHING",
                &[&sub],
            )
            .map_err(be)?;
            let row = tx
                .query_one(
                    "SELECT revision, items FROM fsip_entitlements WHERE sub = $1 FOR UPDATE",
                    &[&sub],
                )
                .map_err(be)?;
            let mut revision = rev(row.get(0))?;
            let mut items: Vec<Entitlement> = from_json(row.get(1))?;
            if f(&mut items) {
                revision += 1;
                tx.execute(
                    "UPDATE fsip_entitlements SET revision = $2, items = $3 WHERE sub = $1",
                    &[&sub, &rev_i(revision)?, &to_json(&items)?],
                )
                .map_err(be)?;
            }
            Ok(revision)
        })
    }
}

impl super::Probe for PostgresStore {
    fn ping(&self) -> StoreResult<()> {
        PostgresStore::ping(self)
    }
}

impl EntitlementStore for PostgresStore {
    fn delete_holder(&self, sub: &str) -> StoreResult<bool> {
        let sub = sub.to_owned();
        self.pool.run(move |c| {
            Ok(
                c.execute("DELETE FROM fsip_entitlements WHERE sub = $1", &[&sub])
                    .map_err(be)?
                    > 0,
            )
        })
    }

    fn get(&self, sub: &str) -> StoreResult<EntitlementSet> {
        let sub = sub.to_owned();
        self.pool.run(move |c| {
            let row = c
                .query_opt(
                    "SELECT revision, items FROM fsip_entitlements WHERE sub = $1",
                    &[&sub],
                )
                .map_err(be)?;
            match row {
                Some(r) => Ok(EntitlementSet {
                    revision: rev(r.get(0))?,
                    items: from_json(r.get(1))?,
                }),
                None => Ok(EntitlementSet::default()),
            }
        })
    }

    fn upsert(&self, sub: &str, e: Entitlement) -> StoreResult<u64> {
        self.modify_entitlements(sub, move |items| merge_entitlement(items, e))
    }

    fn revoke(
        &self,
        sub: &str,
        item: &ItemId,
        reason: fsip_protocol::EndedReason,
        at: UtcTime,
    ) -> StoreResult<u64> {
        let item = item.clone();
        self.modify_entitlements(sub, move |items| {
            super::end_entitlement(items, &item, reason, at)
        })
    }
}

impl KeyStore for PostgresStore {
    fn keys_for(&self, item: &ItemId) -> StoreResult<Vec<StoredKey>> {
        let item = item.as_str().to_owned();
        self.pool.run(move |c| {
            let rows = c
                .query(
                    "SELECT key_id, release_at, key FROM fsip_content_keys
                     WHERE item = $1 ORDER BY key_id",
                    &[&item],
                )
                .map_err(be)?;
            let mut out = Vec::new();
            for r in rows {
                let mut raw: Vec<u8> = r.get(2);
                let key: [u8; 32] = raw
                    .as_slice()
                    .try_into()
                    .map_err(|_| StoreError::Corrupt("key length".into()))?;
                zeroize::Zeroize::zeroize(&mut raw);
                let release_at: Option<i64> = r.get(1);
                out.push(StoredKey {
                    key_id: r.get(0),
                    release_at: release_at.and_then(UtcTime::from_unix),
                    key: Sealed::new(key),
                });
            }
            Ok(out)
        })
    }

    fn put(&self, item: &ItemId, key: StoredKey) -> StoreResult<()> {
        let item = item.as_str().to_owned();
        let raw = key.key.expose_for_storage();
        let key_id = key.key_id;
        let release_at = key.release_at.map(|t| t.unix());
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_content_keys (item, key_id, release_at, key) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (item, key_id) DO UPDATE SET release_at = EXCLUDED.release_at, key = EXCLUDED.key",
                &[&item, &key_id, &release_at, &raw.as_slice()],
            )
            .map(|_| ())
            .map_err(be)
        })
    }
}

impl OfferStore for PostgresStore {
    fn get(&self, id: &str) -> StoreResult<Option<OfferRecord>> {
        let id = id.to_owned();
        self.pool.run(move |c| {
            c.query_opt("SELECT data FROM fsip_offers WHERE id = $1", &[&id])
                .map_err(be)?
                .map(|r| from_json(r.get(0)))
                .transpose()
        })
    }

    fn put(&self, rec: OfferRecord) -> StoreResult<()> {
        let data = to_json(&rec)?;
        let id = rec.offer.id;
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_offers (id, data) VALUES ($1, $2)
                 ON CONFLICT (id) DO UPDATE SET data = EXCLUDED.data",
                &[&id, &data],
            )
            .map(|_| ())
            .map_err(be)
        })
    }
}

fn orders(c: &mut Client, sql: &str, p: &str) -> StoreResult<Vec<OrderRecord>> {
    c.query(sql, &[&p])
        .map_err(be)?
        .iter()
        .map(|r| from_json(r.get(0)))
        .collect()
}

impl OrderStore for PostgresStore {
    fn insert(&self, o: &OrderRecord) -> StoreResult<()> {
        let (id, sub, status) = (
            o.order_id.clone(),
            o.sub.clone(),
            o.status.as_str().to_owned(),
        );
        let (pref, created, data) = (o.payment_ref.clone(), o.created_at.unix(), to_json(o)?);
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_orders (order_id, sub, status, payment_ref, created, data)
                 VALUES ($1, $2, $3, $4, $5, $6)",
                &[&id, &sub, &status, &pref, &created, &data],
            )
            .map(|_| ())
            .map_err(be)
        })
    }

    fn get(&self, order_id: &str) -> StoreResult<Option<OrderRecord>> {
        let id = order_id.to_owned();
        self.pool.run(move |c| {
            Ok(
                orders(c, "SELECT data FROM fsip_orders WHERE order_id = $1", &id)?
                    .into_iter()
                    .next(),
            )
        })
    }

    fn update(&self, o: &OrderRecord, expected: &OrderStatus) -> StoreResult<bool> {
        let (id, status, pref) = (
            o.order_id.clone(),
            o.status.as_str().to_owned(),
            o.payment_ref.clone(),
        );
        let (data, exp) = (to_json(o)?, expected.as_str().to_owned());
        self.pool.run(move |c| {
            let n = c
                .execute(
                    "UPDATE fsip_orders SET status = $2, payment_ref = $3, data = $4
                     WHERE order_id = $1 AND status = $5",
                    &[&id, &status, &pref, &data, &exp],
                )
                .map_err(be)?;
            Ok(n == 1)
        })
    }

    fn list(&self, sub: &str) -> StoreResult<Vec<OrderRecord>> {
        let sub = sub.to_owned();
        self.pool.run(move |c| {
            orders(
                c,
                "SELECT data FROM fsip_orders WHERE sub = $1 ORDER BY created DESC, seq DESC",
                &sub,
            )
        })
    }

    fn by_payment_ref(&self, payment_ref: &str) -> StoreResult<Option<OrderRecord>> {
        let p = payment_ref.to_owned();
        self.pool.run(move |c| {
            Ok(
                orders(c, "SELECT data FROM fsip_orders WHERE payment_ref = $1", &p)?
                    .into_iter()
                    .next(),
            )
        })
    }
}

impl RedeemStore for PostgresStore {
    fn add_batch(&self, batch: &super::CodeBatch, hashes: &[String]) -> StoreResult<()> {
        let (id, created, data) = (batch.id.clone(), batch.created_at.unix(), to_json(batch)?);
        let hashes = hashes.to_vec();
        self.tx(move |tx| {
            tx.execute(
                "INSERT INTO fsip_redeem_batches (id, created, data) VALUES ($1, $2, $3)
                 ON CONFLICT (id) DO UPDATE SET data = EXCLUDED.data",
                &[&id, &created, &data],
            )
            .map_err(be)?;
            for h in &hashes {
                tx.execute(
                    "INSERT INTO fsip_redeem_hashes (hash, batch) VALUES ($1, $2)
                     ON CONFLICT (hash) DO NOTHING",
                    &[h, &id],
                )
                .map_err(be)?;
            }
            Ok(())
        })
    }

    fn lookup(&self, hash: &str) -> StoreResult<Option<super::CodeRecord>> {
        let hash = hash.to_owned();
        self.pool.run(move |c| {
            let row = c
                .query_opt(
                    "SELECT b.data, h.revoked, h.paused FROM fsip_redeem_hashes h
                     JOIN fsip_redeem_batches b ON b.id = h.batch WHERE h.hash = $1",
                    &[&hash],
                )
                .map_err(be)?;
            row.map(|r| {
                Ok(super::CodeRecord {
                    batch: from_json(r.get(0))?,
                    revoked: r.get(1),
                    paused: r.get(2),
                })
            })
            .transpose()
        })
    }

    fn claim(&self, hash: &str, holder: &str, at: i64) -> StoreResult<super::Claim> {
        let (hash, holder) = (hash.to_owned(), holder.to_owned());
        self.tx(move |tx| {
            // Row lock per code: concurrent redemptions of the same code run
            // one after another; counting and recording are one step.
            let row = tx
                .query_opt(
                    "SELECT b.data FROM fsip_redeem_hashes h JOIN fsip_redeem_batches b
                     ON b.id = h.batch WHERE h.hash = $1 FOR UPDATE OF h",
                    &[&hash],
                )
                .map_err(be)?;
            let Some(row) = row else {
                return Ok(super::Claim::Unknown);
            };
            let batch: super::CodeBatch = from_json(row.get(0))?;
            if tx
                .query_opt(
                    "SELECT 1 FROM fsip_redemptions WHERE hash = $1 AND holder = $2",
                    &[&hash, &holder],
                )
                .map_err(be)?
                .is_some()
            {
                return Ok(super::Claim::Again);
            }
            let n: i64 = tx
                .query_one(
                    "SELECT COUNT(*) FROM fsip_redemptions WHERE hash = $1",
                    &[&hash],
                )
                .map_err(be)?
                .get(0);
            if n >= i64::from(batch.max_redemptions) {
                return Ok(super::Claim::Exhausted);
            }
            tx.execute(
                "INSERT INTO fsip_redemptions (hash, holder, at) VALUES ($1, $2, $3)",
                &[&hash, &holder, &at],
            )
            .map_err(be)?;
            Ok(super::Claim::Claimed)
        })
    }

    fn fail(&self, hash: &str, day: i64) -> StoreResult<bool> {
        let hash = hash.to_owned();
        let limit = i64::from(super::PAUSE_AFTER_FAILURES);
        self.pool.run(move |c| {
            let row = c
                .query_opt(
                    "UPDATE fsip_redeem_hashes SET
                       fails = CASE WHEN fail_day = $2 THEN fails + 1 ELSE 1 END,
                       fail_day = $2,
                       paused = paused OR (CASE WHEN fail_day = $2 THEN fails + 1 ELSE 1 END) >= $3
                     WHERE hash = $1 RETURNING paused",
                    &[&hash, &day, &limit],
                )
                .map_err(be)?;
            Ok(row.is_some_and(|r| r.get::<_, bool>(0)))
        })
    }

    fn batches(&self) -> StoreResult<Vec<super::BatchStats>> {
        self.pool.run(|c| {
            let rows = c
                .query(
                    "SELECT b.data,
                       (SELECT COUNT(*) FROM fsip_redemptions r JOIN fsip_redeem_hashes h
                          ON h.hash = r.hash WHERE h.batch = b.id),
                       (SELECT COUNT(*) FROM fsip_redeem_hashes h WHERE h.batch = b.id AND h.revoked),
                       (SELECT COUNT(*) FROM fsip_redeem_hashes h WHERE h.batch = b.id AND h.paused)
                     FROM fsip_redeem_batches b ORDER BY b.created DESC, b.id",
                    &[],
                )
                .map_err(be)?;
            let n = |v: i64| u32::try_from(v).unwrap_or(u32::MAX);
            rows.iter()
                .map(|r| {
                    Ok(super::BatchStats {
                        batch: from_json(r.get(0))?,
                        redemptions: n(r.get(1)),
                        revoked_codes: n(r.get(2)),
                        paused_codes: n(r.get(3)),
                    })
                })
                .collect()
        })
    }

    fn revoke_codes(
        &self,
        batch: &str,
        hash: Option<&str>,
        at: UtcTime,
    ) -> StoreResult<Option<Vec<String>>> {
        let (batch, hash) = (batch.to_owned(), hash.map(str::to_owned));
        self.tx(move |tx| {
            let Some(row) = tx
                .query_opt(
                    "SELECT data FROM fsip_redeem_batches WHERE id = $1 FOR UPDATE",
                    &[&batch],
                )
                .map_err(be)?
            else {
                return Ok(None);
            };
            let rows = match &hash {
                None => {
                    let mut b: super::CodeBatch = from_json(row.get(0))?;
                    b.revoked_at = Some(at);
                    tx.execute(
                        "UPDATE fsip_redeem_batches SET data = $2 WHERE id = $1",
                        &[&batch, &to_json(&b)?],
                    )
                    .map_err(be)?;
                    tx.query(
                        "SELECT DISTINCT r.holder FROM fsip_redemptions r JOIN fsip_redeem_hashes h
                         ON h.hash = r.hash WHERE h.batch = $1 ORDER BY r.holder",
                        &[&batch],
                    )
                    .map_err(be)?
                }
                Some(h) => {
                    let n = tx
                        .execute(
                            "UPDATE fsip_redeem_hashes SET revoked = TRUE WHERE hash = $1 AND batch = $2",
                            &[h, &batch],
                        )
                        .map_err(be)?;
                    if n == 0 {
                        return Ok(None);
                    }
                    tx.query(
                        "SELECT holder FROM fsip_redemptions WHERE hash = $1 ORDER BY holder",
                        &[h],
                    )
                    .map_err(be)?
                }
            };
            Ok(Some(rows.iter().map(|r| r.get::<_, String>(0)).collect()))
        })
    }
}

impl super::ratings::RatingStore for PostgresStore {
    fn put_rating(&self, item: &str, author: &str, value: i64, at: i64) -> StoreResult<()> {
        let (item, author) = (item.to_owned(), author.to_owned());
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_ratings (item, author, value, at) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (item, author) DO UPDATE SET value = EXCLUDED.value, at = EXCLUDED.at",
                &[&item, &author, &value, &at],
            )
            .map(|_| ())
            .map_err(be)
        })
    }

    fn get_rating(&self, item: &str, author: &str) -> StoreResult<Option<(i64, i64)>> {
        let (item, author) = (item.to_owned(), author.to_owned());
        self.pool.run(move |c| {
            Ok(c.query_opt(
                "SELECT value, at FROM fsip_ratings WHERE item = $1 AND author = $2",
                &[&item, &author],
            )
            .map_err(be)?
            .map(|r| (r.get(0), r.get(1))))
        })
    }

    fn delete_rating(&self, item: &str, author: &str) -> StoreResult<bool> {
        let (item, author) = (item.to_owned(), author.to_owned());
        self.pool.run(move |c| {
            Ok(c.execute(
                "DELETE FROM fsip_ratings WHERE item = $1 AND author = $2",
                &[&item, &author],
            )
            .map_err(be)?
                > 0)
        })
    }

    fn histogram(&self, item: &str) -> StoreResult<Vec<(i64, u64)>> {
        let item = item.to_owned();
        self.pool.run(move |c| {
            Ok(c.query(
                "SELECT value, COUNT(*) FROM fsip_ratings WHERE item = $1 GROUP BY value",
                &[&item],
            )
            .map_err(be)?
            .iter()
            .map(|r| {
                (
                    r.get::<_, i64>(0),
                    u64::try_from(r.get::<_, i64>(1)).unwrap_or(0),
                )
            })
            .collect())
        })
    }

    fn erase_author(&self, author: &str) -> StoreResult<u64> {
        let author = author.to_owned();
        self.pool.run(move |c| {
            c.execute("DELETE FROM fsip_ratings WHERE author = $1", &[&author])
                .map_err(be)
        })
    }
}

/// Migration of the old table `fsip_redeem_codes` (plaintext, before 2027-01-J).
fn migrate_legacy_codes(tx: &mut Transaction<'_>) -> StoreResult<()> {
    let exists = tx
        .query_one("SELECT to_regclass('fsip_redeem_codes') IS NOT NULL", &[])
        .map_err(be)?
        .get::<_, bool>(0);
    if !exists {
        return Ok(());
    }
    let rows = tx
        .query(
            "SELECT code, entitlement, redeemed_by FROM fsip_redeem_codes",
            &[],
        )
        .map_err(be)?;
    let mut groups: std::collections::BTreeMap<String, Vec<(String, Option<String>)>> =
        std::collections::BTreeMap::new();
    for r in &rows {
        groups
            .entry(r.get::<_, String>(1))
            .or_default()
            .push((r.get(0), r.get(2)));
    }
    for (ent, codes) in groups {
        let e: Entitlement = from_json(&ent)?;
        let id = super::codes::legacy_id(&ent);
        let b = super::codes::legacy_batch(&id, &e, u32::try_from(codes.len()).unwrap_or(u32::MAX));
        tx.execute(
            "INSERT INTO fsip_redeem_batches (id, created, data) VALUES ($1, 0, $2)
             ON CONFLICT (id) DO NOTHING",
            &[&id, &to_json(&b)?],
        )
        .map_err(be)?;
        for (code, by) in codes {
            let h = super::code_hash(&fsip_admin::pairing::normalize(&code));
            tx.execute(
                "INSERT INTO fsip_redeem_hashes (hash, batch) VALUES ($1, $2) ON CONFLICT (hash) DO NOTHING",
                &[&h, &id],
            )
            .map_err(be)?;
            if let Some(by) = by {
                tx.execute(
                    "INSERT INTO fsip_redemptions (hash, holder, at) VALUES ($1, $2, 0)
                     ON CONFLICT DO NOTHING",
                    &[&h, &by],
                )
                .map_err(be)?;
            }
        }
    }
    tx.batch_execute("DROP TABLE fsip_redeem_codes").map_err(be)
}

impl IdempotencyStore for PostgresStore {
    fn begin(&self, key: &str, request_hash: &str, now: i64) -> StoreResult<IdemBegin> {
        let (key, hash) = (key.to_owned(), request_hash.to_owned());
        let cleanup = self.due_cleanup();
        self.tx(move |tx| {
            if cleanup {
                tx.execute(
                    "DELETE FROM fsip_idempotency WHERE created < $1",
                    &[&(now - IDEMPOTENCY_TTL_SECS)],
                )
                .map_err(be)?;
            }
            let fresh = tx
                .execute(
                    "INSERT INTO fsip_idempotency (key, request_hash, created) VALUES ($1, $2, $3)
                     ON CONFLICT (key) DO NOTHING",
                    &[&key, &hash, &now],
                )
                .map_err(be)?;
            if fresh == 1 {
                return Ok(IdemBegin::Fresh);
            }
            let row = tx
                .query_one(
                    "SELECT request_hash, response, created FROM fsip_idempotency
                     WHERE key = $1 FOR UPDATE",
                    &[&key],
                )
                .map_err(be)?;
            let (h, resp, created): (String, Option<String>, i64) =
                (row.get(0), row.get(1), row.get(2));
            let expired = now - created > IDEMPOTENCY_TTL_SECS;
            let abandoned = resp.is_none() && now - created > IDEMPOTENCY_PENDING_SECS;
            if expired || abandoned {
                tx.execute(
                    "UPDATE fsip_idempotency SET request_hash = $2, created = $3, response = NULL
                     WHERE key = $1",
                    &[&key, &hash, &now],
                )
                .map_err(be)?;
                return Ok(IdemBegin::Fresh);
            }
            Ok(match resp {
                _ if h != hash => IdemBegin::Mismatch,
                None => IdemBegin::InProgress,
                Some(r) => IdemBegin::Replay(from_json(&r)?),
            })
        })
    }

    fn finish(&self, key: &str, resp: &StoredResponse) -> StoreResult<()> {
        let (key, data) = (key.to_owned(), to_json(resp)?);
        self.pool.run(move |c| {
            c.execute(
                "UPDATE fsip_idempotency SET response = $2 WHERE key = $1",
                &[&key, &data],
            )
            .map(|_| ())
            .map_err(be)
        })
    }

    fn abort(&self, key: &str) -> StoreResult<()> {
        let key = key.to_owned();
        self.pool.run(move |c| {
            c.execute("DELETE FROM fsip_idempotency WHERE key = $1", &[&key])
                .map(|_| ())
                .map_err(be)
        })
    }
}

impl ReportStore for PostgresStore {
    fn list(&self, limit: usize) -> StoreResult<Vec<(ReportRequest, ReportResponse)>> {
        let rows = self.pool.run(|c| {
            c.query("SELECT request, response FROM fsip_reports", &[])
                .map_err(be)
                .map(|rows| {
                    rows.iter()
                        .map(|r| (r.get::<_, String>(0), r.get::<_, String>(1)))
                        .collect::<Vec<_>>()
                })
        })?;
        let mut v: Vec<(ReportRequest, ReportResponse)> = rows
            .iter()
            .map(|(a, b)| Ok((from_json(a)?, from_json(b)?)))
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
        let id = id.to_owned();
        self.tx(move |tx| {
            let Some(row) = tx
                .query_opt(
                    "SELECT response FROM fsip_reports WHERE id = $1 FOR UPDATE",
                    &[&id],
                )
                .map_err(be)?
            else {
                return Ok(None);
            };
            let mut r: ReportResponse = from_json(row.get(0))?;
            r.status = Some(status);
            if decision.is_some() {
                r.decision = decision;
            }
            r.updated_at = Some(at);
            tx.execute(
                "UPDATE fsip_reports SET response = $2 WHERE id = $1",
                &[&id, &to_json(&r)?],
            )
            .map_err(be)?;
            Ok(Some(r))
        })
    }

    fn insert(&self, id: &str, req: &ReportRequest, resp: &ReportResponse) -> StoreResult<()> {
        let (id, rq, rs) = (id.to_owned(), to_json(req)?, to_json(resp)?);
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_reports (id, request, response) VALUES ($1, $2, $3)",
                &[&id, &rq, &rs],
            )
            .map(|_| ())
            .map_err(be)
        })
    }

    fn get(&self, id: &str) -> StoreResult<Option<ReportResponse>> {
        let id = id.to_owned();
        self.pool.run(move |c| {
            c.query_opt("SELECT response FROM fsip_reports WHERE id = $1", &[&id])
                .map_err(be)?
                .map(|r| from_json(r.get(0)))
                .transpose()
        })
    }
}

impl crate::auth::ReplayCache for PostgresStore {
    fn insert_new(&self, key: &str, expires_unix: i64, now_unix: i64) -> bool {
        let key = key.to_owned();
        let cleanup = self.due_cleanup();
        let res = self.pool.run(move |c| {
            if cleanup {
                c.execute("DELETE FROM fsip_replay WHERE expires < $1", &[&now_unix])
                    .map_err(be)?;
            }
            // New or expired → recorded (one row returned); otherwise seen.
            let row = c
                .query_opt(
                    "INSERT INTO fsip_replay (key, expires) VALUES ($1, $2)
                     ON CONFLICT (key) DO UPDATE SET expires = EXCLUDED.expires
                     WHERE fsip_replay.expires < $3
                     RETURNING 1",
                    &[&key, &expires_unix, &now_unix],
                )
                .map_err(be)?;
            Ok(row.is_some())
        });
        // Storage error: reject (fail closed).
        res.unwrap_or(false)
    }
}

impl crate::ratelimit::RateLimitStore for PostgresStore {
    fn take(
        &self,
        key: &str,
        limit: crate::ratelimit::Limit,
        now_ms: i64,
    ) -> StoreResult<Result<(), u64>> {
        let key = key.to_owned();
        let cleanup = self.due_cleanup();
        self.tx(move |tx| {
            if cleanup {
                tx.execute(
                    "DELETE FROM fsip_rate_buckets WHERE updated < $1",
                    &[&(now_ms - 3_600_000)],
                )
                .map_err(be)?;
            }
            let full = crate::ratelimit::Bucket::full(limit, now_ms);
            tx.execute(
                "INSERT INTO fsip_rate_buckets (key, tokens, updated) VALUES ($1, $2, $3)
                 ON CONFLICT (key) DO NOTHING",
                &[&key, &full.tokens, &full.updated],
            )
            .map_err(be)?;
            let row = tx
                .query_one(
                    "SELECT tokens, updated FROM fsip_rate_buckets WHERE key = $1 FOR UPDATE",
                    &[&key],
                )
                .map_err(be)?;
            let mut b = crate::ratelimit::Bucket {
                tokens: row.get(0),
                updated: row.get(1),
            };
            let out = b.take(limit, now_ms);
            tx.execute(
                "UPDATE fsip_rate_buckets SET tokens = $2, updated = $3 WHERE key = $1",
                &[&key, &b.tokens, &b.updated],
            )
            .map_err(be)?;
            Ok(out)
        })
    }
}

impl super::admin::AdminStore for PostgresStore {
    fn instance(&self) -> StoreResult<String> {
        let fresh = super::admin::random_instance();
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_admin_meta (name, value) VALUES ('instance', $1)
                 ON CONFLICT (name) DO NOTHING",
                &[&fresh],
            )
            .map_err(be)?;
            c.query_one(
                "SELECT value FROM fsip_admin_meta WHERE name = 'instance'",
                &[],
            )
            .map(|r| r.get(0))
            .map_err(be)
        })
    }

    fn keys(&self) -> StoreResult<Vec<fsip_admin::proto::AdminKeyInfo>> {
        let rows: Vec<String> = self.pool.run(|c| {
            c.query("SELECT data FROM fsip_admin_keys ORDER BY key_id", &[])
                .map(|rows| rows.iter().map(|r| r.get(0)).collect())
                .map_err(be)
        })?;
        rows.iter().map(|s| from_json(s)).collect()
    }

    fn key(&self, key_id: &str) -> StoreResult<Option<fsip_admin::proto::AdminKeyInfo>> {
        let id = key_id.to_owned();
        let s: Option<String> = self.pool.run(move |c| {
            c.query_opt("SELECT data FROM fsip_admin_keys WHERE key_id = $1", &[&id])
                .map(|r| r.map(|r| r.get(0)))
                .map_err(be)
        })?;
        s.map(|s| from_json(&s)).transpose()
    }

    fn put_key(&self, k: &fsip_admin::proto::AdminKeyInfo) -> StoreResult<()> {
        let (id, data) = (k.key_id.clone(), to_json(k)?);
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_admin_keys (key_id, data) VALUES ($1, $2)
                 ON CONFLICT (key_id) DO UPDATE SET data = EXCLUDED.data",
                &[&id, &data],
            )
            .map(|_| ())
            .map_err(be)
        })
    }

    fn remove_key(&self, key_id: &str) -> StoreResult<super::admin::RemoveKey> {
        let id = key_id.to_owned();
        self.tx(move |tx| {
            let rows = tx
                .query("SELECT data FROM fsip_admin_keys FOR UPDATE", &[])
                .map_err(be)?;
            let all: Vec<fsip_admin::proto::AdminKeyInfo> = rows
                .iter()
                .map(|r| from_json(r.get(0)))
                .collect::<StoreResult<_>>()?;
            let Some(k) = all.iter().find(|k| k.key_id == id) else {
                return Ok(super::admin::RemoveKey::NotFound);
            };
            if k.role == fsip_admin::Role::Owner && super::admin::other_owners(&all, &id) == 0 {
                return Ok(super::admin::RemoveKey::LastOwner);
            }
            tx.execute("DELETE FROM fsip_admin_keys WHERE key_id = $1", &[&id])
                .map_err(be)?;
            Ok(super::admin::RemoveKey::Removed)
        })
    }

    fn put_pairing(&self, code_hash: &str, p: &super::admin::PendingPairing) -> StoreResult<()> {
        let (h, data, exp) = (code_hash.to_owned(), to_json(p)?, p.expires);
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_admin_pairings (code_hash, data, expires) VALUES ($1, $2, $3)",
                &[&h, &data, &exp],
            )
            .map(|_| ())
            .map_err(be)
        })
    }

    fn take_pairing(
        &self,
        code_hash: &str,
        now: i64,
    ) -> StoreResult<Option<super::admin::PendingPairing>> {
        let h = code_hash.to_owned();
        let s: Option<String> = self.tx(move |tx| {
            tx.execute(
                "DELETE FROM fsip_admin_pairings WHERE expires <= $1",
                &[&now],
            )
            .map_err(be)?;
            tx.query_opt(
                "DELETE FROM fsip_admin_pairings WHERE code_hash = $1 RETURNING data",
                &[&h],
            )
            .map(|r| r.map(|r| r.get(0)))
            .map_err(be)
        })?;
        s.map(|s| from_json(&s)).transpose()
    }

    fn audit_append(
        &self,
        e: fsip_admin::proto::AuditEntry,
    ) -> StoreResult<fsip_admin::proto::AuditEntry> {
        self.tx(move |tx| {
            tx.execute("SELECT pg_advisory_xact_lock($1)", &[&AUDIT_LOCK])
                .map_err(be)?;
            let last: Option<String> = tx
                .query_opt(
                    "SELECT data FROM fsip_admin_audit ORDER BY seq DESC LIMIT 1",
                    &[],
                )
                .map_err(be)?
                .map(|r| r.get(0));
            let head = last
                .map(|s| from_json::<fsip_admin::proto::AuditEntry>(&s))
                .transpose()?
                .map(|l| fsip_admin::proto::AuditHead {
                    seq: l.seq,
                    hash: l.hash,
                });
            let e = super::admin::seal_entry(e, head.as_ref())?;
            tx.execute(
                "INSERT INTO fsip_admin_audit (seq, data) VALUES ($1, $2)",
                &[&rev_i(e.seq)?, &to_json(&e)?],
            )
            .map_err(be)?;
            Ok(e)
        })
    }

    fn audit_list(
        &self,
        after: u64,
        limit: usize,
    ) -> StoreResult<Vec<fsip_admin::proto::AuditEntry>> {
        let (after, limit) = (rev_i(after)?, limit as i64);
        let rows: Vec<String> = self.pool.run(move |c| {
            c.query(
                "SELECT data FROM fsip_admin_audit WHERE seq > $1 ORDER BY seq LIMIT $2",
                &[&after, &limit],
            )
            .map(|rows| rows.iter().map(|r| r.get(0)).collect())
            .map_err(be)
        })?;
        rows.iter().map(|s| from_json(s)).collect()
    }

    fn audit_head(&self) -> StoreResult<Option<fsip_admin::proto::AuditHead>> {
        let s: Option<String> = self.pool.run(|c| {
            c.query_opt(
                "SELECT data FROM fsip_admin_audit ORDER BY seq DESC LIMIT 1",
                &[],
            )
            .map(|r| r.map(|r| r.get(0)))
            .map_err(be)
        })?;
        Ok(s.map(|s| from_json::<fsip_admin::proto::AuditEntry>(&s))
            .transpose()?
            .map(|l| fsip_admin::proto::AuditHead {
                seq: l.seq,
                hash: l.hash,
            }))
    }

    fn try_lock(&self, name: &str, holder: &str, now: i64, ttl: i64) -> StoreResult<bool> {
        let (n, h, until) = (name.to_owned(), holder.to_owned(), now + ttl);
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_admin_locks (name, holder, until) VALUES ($1, $2, $3)
                 ON CONFLICT (name) DO UPDATE SET holder = EXCLUDED.holder, until = EXCLUDED.until
                 WHERE fsip_admin_locks.holder = EXCLUDED.holder OR fsip_admin_locks.until <= $4",
                &[&n, &h, &until, &now],
            )
            .map(|rows| rows == 1)
            .map_err(be)
        })
    }

    fn unlock(&self, name: &str, holder: &str) -> StoreResult<()> {
        let (n, h) = (name.to_owned(), holder.to_owned());
        self.pool.run(move |c| {
            c.execute(
                "DELETE FROM fsip_admin_locks WHERE name = $1 AND holder = $2",
                &[&n, &h],
            )
            .map(|_| ())
            .map_err(be)
        })
    }

    fn set_flag(&self, name: &str, value: &str, until: i64) -> StoreResult<()> {
        let (n, v) = (name.to_owned(), value.to_owned());
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_admin_flags (name, value, until) VALUES ($1, $2, $3)
                 ON CONFLICT (name) DO UPDATE SET value = EXCLUDED.value, until = EXCLUDED.until",
                &[&n, &v, &until],
            )
            .map(|_| ())
            .map_err(be)
        })
    }

    fn take_flag(&self, name: &str, now: i64) -> StoreResult<Option<String>> {
        let n = name.to_owned();
        let row: Option<(String, i64)> = self.pool.run(move |c| {
            c.query_opt(
                "DELETE FROM fsip_admin_flags WHERE name = $1 RETURNING value, until",
                &[&n],
            )
            .map(|r| r.map(|r| (r.get(0), r.get(1))))
            .map_err(be)
        })?;
        Ok(row.filter(|(_, until)| *until > now).map(|(v, _)| v))
    }

    fn count(&self, key: &str, n: u64) -> StoreResult<()> {
        let (k, n) = (key.to_owned(), rev_i(n)?);
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_admin_counters (key, n) VALUES ($1, $2)
                 ON CONFLICT (key) DO UPDATE SET n = fsip_admin_counters.n + EXCLUDED.n",
                &[&k, &n],
            )
            .map(|_| ())
            .map_err(be)
        })
    }

    fn counters(&self, prefix: &str) -> StoreResult<Vec<(String, u64)>> {
        let p = prefix.to_owned();
        let rows: Vec<(String, i64)> = self.pool.run(move |c| {
            c.query(
                "SELECT key, n FROM fsip_admin_counters WHERE left(key, length($1)) = $1 ORDER BY key",
                &[&p],
            )
            .map(|rows| rows.iter().map(|r| (r.get(0), r.get(1))).collect())
            .map_err(be)
        })?;
        rows.into_iter().map(|(k, n)| Ok((k, rev(n)?))).collect()
    }
}

/// Tests against a real Postgres server; run only if
/// `FSIP_TEST_POSTGRES_URL` is set (e.g. `postgres://fsip@127.0.0.1:5433/fsip?sslmode=disable`).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::contract;

    fn url() -> Option<String> {
        let u = std::env::var("FSIP_TEST_POSTGRES_URL").ok();
        if u.is_none() {
            eprintln!("FSIP_TEST_POSTGRES_URL not set; Postgres tests skipped");
        }
        u
    }

    #[test]
    fn postgres_keeps_the_guarantees() {
        let Some(url) = url() else { return };
        let s = crate::store::Stores::postgres(&url, PoolConfig::default()).unwrap();
        contract::entitlements(s.entitlements.as_ref());
        contract::keys_and_codes(s.keys.as_ref(), s.redeem.as_ref());
        contract::idempotency(s.idempotency.as_ref());
        contract::replay(s.replay.as_ref(), 1_000);
        contract::rate_limits(s.rate_limits.as_ref(), 1_000_000);
        let t = crate::store::Stores::postgres(&url, PoolConfig::default()).unwrap();
        contract::shared_between_instances(
            (s.replay.as_ref(), s.rate_limits.as_ref()),
            (t.replay.as_ref(), t.rate_limits.as_ref()),
            5_000,
        );
    }

    #[test]
    fn concurrent_redeem_wins_exactly_once() {
        let Some(url) = url() else { return };
        let s = Arc::new(PostgresStore::connect(&url, PoolConfig::default()).unwrap());
        let p = contract::prefix();
        let batch: crate::store::CodeBatch = serde_json::from_value(serde_json::json!({
            "id": format!("rb_{p}"), "label": "race", "created_at": "2026-12-14T00:00:00Z",
            "items": [{"item": "a.b"}], "count": 1, "max_redemptions": 1,
            "holders": ["account"], "transferable": true
        }))
        .unwrap();
        let code = format!("{p}-race");
        s.add_batch(&batch, std::slice::from_ref(&code)).unwrap();
        let wins: usize = std::thread::scope(|sc| {
            let hs: Vec<_> = (0..8)
                .map(|i| {
                    let s = s.clone();
                    let code = code.clone();
                    sc.spawn(move || {
                        s.claim(&code, &format!("u{i}"), 1).unwrap() == crate::store::Claim::Claimed
                    })
                })
                .collect();
            hs.into_iter().map(|h| usize::from(h.join().unwrap())).sum()
        });
        assert_eq!(wins, 1);
        assert!(s.ping().is_ok());
        assert!(
            PostgresStore::connect("no url", PoolConfig::default())
                .unwrap_err()
                .to_string()
                .contains("invalid")
        );
    }
}

impl super::docs::DocStore for PostgresStore {
    fn doc_get(&self, ns: &str, key: &str) -> StoreResult<Option<Vec<u8>>> {
        let (ns, key) = (ns.to_owned(), key.to_owned());
        self.pool.run(move |c| {
            Ok(c.query_opt(
                "SELECT val FROM fsip_docs WHERE ns = $1 AND key = $2",
                &[&ns, &key],
            )
            .map_err(be)?
            .map(|r| r.get(0)))
        })
    }

    fn doc_put(&self, ns: &str, key: &str, val: &[u8]) -> StoreResult<()> {
        let (ns, key, val) = (ns.to_owned(), key.to_owned(), val.to_vec());
        self.pool.run(move |c| {
            c.execute(
                "INSERT INTO fsip_docs (ns, key, val) VALUES ($1, $2, $3)
                 ON CONFLICT (ns, key) DO UPDATE SET val = EXCLUDED.val",
                &[&ns, &key, &val],
            )
            .map(|_| ())
            .map_err(be)
        })
    }

    fn doc_put_new(&self, ns: &str, key: &str, val: &[u8]) -> StoreResult<bool> {
        let (ns, key, val) = (ns.to_owned(), key.to_owned(), val.to_vec());
        self.pool.run(move |c| {
            Ok(c.execute(
                "INSERT INTO fsip_docs (ns, key, val) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
                &[&ns, &key, &val],
            )
            .map_err(be)?
                > 0)
        })
    }

    fn doc_delete(&self, ns: &str, key: &str) -> StoreResult<bool> {
        let (ns, key) = (ns.to_owned(), key.to_owned());
        self.pool.run(move |c| {
            Ok(c.execute(
                "DELETE FROM fsip_docs WHERE ns = $1 AND key = $2",
                &[&ns, &key],
            )
            .map_err(be)?
                > 0)
        })
    }

    fn doc_list(&self, ns: &str, prefix: &str) -> StoreResult<Vec<(String, Vec<u8>)>> {
        let (ns, prefix) = (ns.to_owned(), prefix.to_owned());
        self.pool.run(move |c| {
            let rows = c
                .query(
                    "SELECT key, val FROM fsip_docs WHERE ns = $1 AND starts_with(key, $2) ORDER BY key COLLATE \"C\"",
                    &[&ns, &prefix],
                )
                .map_err(be)?;
            Ok(rows
                .into_iter()
                .map(|r| (r.get::<_, String>(0), r.get::<_, Vec<u8>>(1)))
                .collect())
        })
    }
}
