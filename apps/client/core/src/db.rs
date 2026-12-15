//! Local database (SQLite). Not secret (appendix B2): secrets live in the
//! operating system's key store.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use fsip_protocol::ServerId;
use fsip_trust::{PinnedServer, TofuStore};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{ClientError, Result};
use crate::scope::{CacheScope, account_like};

/// Older databases: `cache` without a scope. All entries there come from the
/// public tree and move to the scope "anonym".
const MIGRATE_CACHE_V1: &str = "
ALTER TABLE cache RENAME TO cache_v1;
CREATE TABLE cache (
    server_id TEXT NOT NULL,
    scope     TEXT NOT NULL,
    name      TEXT NOT NULL,
    hash      TEXT NOT NULL,
    payload   TEXT NOT NULL,
    PRIMARY KEY (server_id, scope, name)
);
INSERT INTO cache (server_id, scope, name, hash, payload)
    SELECT server_id, 'anonym', name, hash, payload FROM cache_v1;
DROP TABLE cache_v1;
";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS servers (
    server_id TEXT PRIMARY KEY,
    origin    TEXT NOT NULL UNIQUE,
    record    TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS tofu (
    origin    TEXT PRIMARY KEY,
    server_id TEXT NOT NULL,
    confirmed INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS cache (
    server_id TEXT NOT NULL,
    scope     TEXT NOT NULL,
    name      TEXT NOT NULL,
    hash      TEXT NOT NULL,
    payload   TEXT NOT NULL,
    PRIMARY KEY (server_id, scope, name)
);
CREATE TABLE IF NOT EXISTS secret_names (
    server_id TEXT NOT NULL,
    scope     TEXT NOT NULL,
    name      TEXT NOT NULL,
    PRIMARY KEY (server_id, scope, name)
);
CREATE TABLE IF NOT EXISTS library (
    server_id TEXT NOT NULL,
    item_id   TEXT NOT NULL,
    record    TEXT NOT NULL,
    PRIMARY KEY (server_id, item_id)
);
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS jobs (
    id     INTEGER PRIMARY KEY,
    record TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS notifications (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    dedupe    TEXT NOT NULL UNIQUE,
    server_id TEXT,
    class     TEXT NOT NULL,
    created   INTEGER NOT NULL,
    read      INTEGER NOT NULL DEFAULT 0,
    os        INTEGER NOT NULL DEFAULT 0,
    single    INTEGER NOT NULL DEFAULT 1,
    record    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS notifications_created ON notifications (created);
";

/// Cache row: (server, scope, name, hash, content).
pub type CacheRow = (String, String, String, String, String);

/// Client database.
#[derive(Debug)]
pub struct Db {
    conn: Mutex<Connection>,
}

impl Db {
    /// Opens or creates.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| ClientError::io(p.display(), e))?;
        }
        Self::init(Connection::open(path)?)
    }

    /// Memory only (tests).
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        // `secure_delete`: deleted account rows are overwritten (decision 7).
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON;",
        )?;
        if Self::has_table(&conn, "cache")? && !Self::has_column(&conn, "cache", "scope")? {
            conn.execute_batch(&format!("BEGIN; {MIGRATE_CACHE_V1} COMMIT;"))?;
        }
        conn.execute_batch(SCHEMA)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn has_table(conn: &Connection, table: &str) -> Result<bool> {
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            params![table],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
        let mut st = conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let names = st.query_map([], |r| r.get::<_, String>(1))?;
        for n in names {
            if n? == column {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn c(&self) -> Result<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| ClientError::Db("database lock poisoned".into()))
    }

    // ------------------------------------------------------------- Server

    /// Stores a server record.
    pub fn put_server<T: Serialize>(&self, id: &ServerId, origin: &str, rec: &T) -> Result<()> {
        self.c()?.execute(
            "INSERT INTO servers (server_id, origin, record) VALUES (?1, ?2, ?3)
             ON CONFLICT(server_id) DO UPDATE SET origin = excluded.origin, record = excluded.record",
            params![id.to_string(), origin, serde_json::to_string(rec)?],
        )?;
        Ok(())
    }

    /// Reads a server.
    pub fn server<T: DeserializeOwned>(&self, id: &ServerId) -> Result<Option<T>> {
        let s: Option<String> = self
            .c()?
            .query_row(
                "SELECT record FROM servers WHERE server_id = ?1",
                params![id.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        s.map(|s| serde_json::from_str(&s).map_err(Into::into))
            .transpose()
    }

    /// All servers.
    pub fn servers<T: DeserializeOwned>(&self) -> Result<Vec<T>> {
        let c = self.c()?;
        let mut st = c.prepare("SELECT record FROM servers ORDER BY origin")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
    }

    /// Removes a server including its cache (the library stays).
    pub fn delete_server(&self, id: &ServerId) -> Result<()> {
        let c = self.c()?;
        c.execute(
            "DELETE FROM servers WHERE server_id = ?1",
            params![id.to_string()],
        )?;
        c.execute(
            "DELETE FROM cache WHERE server_id = ?1",
            params![id.to_string()],
        )?;
        c.execute(
            "DELETE FROM secret_names WHERE server_id = ?1",
            params![id.to_string()],
        )?;
        Ok(())
    }

    // -------------------------------------------------------------- Cache

    /// Verified content (by hash) in scope `scope`.
    pub fn cached<T: DeserializeOwned>(
        &self,
        id: &ServerId,
        scope: &CacheScope,
        name: &str,
        hash: &str,
    ) -> Result<Option<T>> {
        let s: Option<String> = self
            .c()?
            .query_row(
                "SELECT payload FROM cache
                 WHERE server_id = ?1 AND scope = ?2 AND name = ?3 AND hash = ?4",
                params![id.to_string(), scope.as_str(), name, hash],
                |r| r.get(0),
            )
            .optional()?;
        s.map(|s| serde_json::from_str(&s).map_err(Into::into))
            .transpose()
    }

    /// Stores verified content in scope `scope`.
    pub fn put_cache<T: Serialize>(
        &self,
        id: &ServerId,
        scope: &CacheScope,
        name: &str,
        hash: &str,
        v: &T,
    ) -> Result<()> {
        self.c()?.execute(
            "INSERT OR REPLACE INTO cache (server_id, scope, name, hash, payload)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                id.to_string(),
                scope.as_str(),
                name,
                hash,
                serde_json::to_string(v)?
            ],
        )?;
        Ok(())
    }

    /// Raw entry (text) in scope `scope`, without checking the hash (encrypted
    /// account rows: hash and content are in the encrypted record).
    pub fn cached_raw(
        &self,
        id: &ServerId,
        scope: &CacheScope,
        name: &str,
    ) -> Result<Option<String>> {
        Ok(self
            .c()?
            .query_row(
                "SELECT payload FROM cache WHERE server_id = ?1 AND scope = ?2 AND name = ?3",
                params![id.to_string(), scope.as_str(), name],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Stores a raw entry (column `hash` stays empty).
    pub fn put_cache_raw(
        &self,
        id: &ServerId,
        scope: &CacheScope,
        name: &str,
        payload: &str,
    ) -> Result<()> {
        self.c()?.execute(
            "INSERT OR REPLACE INTO cache (server_id, scope, name, hash, payload)
             VALUES (?1, ?2, ?3, '', ?4)",
            params![id.to_string(), scope.as_str(), name, payload],
        )?;
        Ok(())
    }

    /// All rows of the account scopes: (server, scope, name, hash, content).
    pub fn personal_rows(&self) -> Result<Vec<CacheRow>> {
        let c = self.c()?;
        let mut st = c.prepare(
            "SELECT server_id, scope, name, hash, payload FROM cache WHERE scope LIKE ?1",
        )?;
        let rows = st.query_map(params![account_like()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
        rows.map(|r| r.map_err(Into::into)).collect()
    }

    /// Deletes a row (any scope).
    pub fn delete_cache_row(&self, server: &str, scope: &str, name: &str) -> Result<()> {
        self.c()?.execute(
            "DELETE FROM cache WHERE server_id = ?1 AND scope = ?2 AND name = ?3",
            params![server, scope, name],
        )?;
        Ok(())
    }

    /// Checkpoints and truncates the WAL (after deleting account data).
    pub fn checkpoint(&self) -> Result<()> {
        self.c()?
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    /// Raw records of all servers (migration of old databases).
    pub fn server_rows(&self) -> Result<Vec<(String, String, String)>> {
        let c = self.c()?;
        let mut st = c.prepare("SELECT server_id, origin, record FROM servers")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.map(|r| r.map_err(Into::into)).collect()
    }

    /// Removes an entry (e.g. no longer in the snapshot).
    pub fn drop_cache(&self, id: &ServerId, scope: &CacheScope, name: &str) -> Result<()> {
        self.c()?.execute(
            "DELETE FROM cache WHERE server_id = ?1 AND scope = ?2 AND name = ?3",
            params![id.to_string(), scope.as_str(), name],
        )?;
        Ok(())
    }

    /// Number of entries in a scope (display, tests).
    pub fn cache_count(&self, id: &ServerId, scope: &CacheScope) -> Result<u64> {
        let n: i64 = self.c()?.query_row(
            "SELECT COUNT(*) FROM cache WHERE server_id = ?1 AND scope = ?2",
            params![id.to_string(), scope.as_str()],
            |r| r.get(0),
        )?;
        Ok(u64::try_from(n).unwrap_or(0))
    }

    /// Number of personal entries of a server across all accounts.
    pub fn personal_count(&self, id: &ServerId) -> Result<u64> {
        let c = self.c()?;
        let mut n: i64 = 0;
        for table in ["cache", "secret_names"] {
            let k: i64 = c.query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE server_id = ?1 AND scope LIKE ?2"),
                params![id.to_string(), account_like()],
                |r| r.get(0),
            )?;
            n += k;
        }
        Ok(u64::try_from(n).unwrap_or(0))
    }

    // -------------------------------------------- Names in the key store

    /// Remembers the name of an entry in the key store (the store itself
    /// cannot enumerate; without this list it could not be emptied completely).
    pub fn remember_secret(&self, id: &ServerId, scope: &CacheScope, name: &str) -> Result<()> {
        self.c()?.execute(
            "INSERT OR IGNORE INTO secret_names (server_id, scope, name) VALUES (?1, ?2, ?3)",
            params![id.to_string(), scope.as_str(), name],
        )?;
        Ok(())
    }

    /// All remembered names of a server's personal entries (all accounts).
    pub fn personal_secret_names(&self, id: &ServerId) -> Result<Vec<String>> {
        let c = self.c()?;
        let mut st = c.prepare(
            "SELECT name FROM secret_names WHERE server_id = ?1 AND scope LIKE ?2 ORDER BY name",
        )?;
        let rows = st.query_map(params![id.to_string(), account_like()], |r| {
            r.get::<_, String>(0)
        })?;
        rows.map(|r| r.map_err(Into::into)).collect()
    }

    /// Deletes all personal entries of a server (cache and name list).
    /// Public entries stay.
    pub fn drop_personal(&self, id: &ServerId) -> Result<()> {
        let c = self.c()?;
        for table in ["cache", "secret_names"] {
            c.execute(
                &format!("DELETE FROM {table} WHERE server_id = ?1 AND scope LIKE ?2"),
                params![id.to_string(), account_like()],
            )?;
        }
        Ok(())
    }

    // ---------------------------------------------------------- Library

    /// Stores a library entry (key: server ID + item ID).
    pub fn put_library<T: Serialize>(&self, id: &ServerId, item: &str, rec: &T) -> Result<()> {
        self.c()?.execute(
            "INSERT OR REPLACE INTO library (server_id, item_id, record) VALUES (?1, ?2, ?3)",
            params![id.to_string(), item, serde_json::to_string(rec)?],
        )?;
        Ok(())
    }

    /// Reads a library entry.
    pub fn library_entry<T: DeserializeOwned>(
        &self,
        id: &ServerId,
        item: &str,
    ) -> Result<Option<T>> {
        let s: Option<String> = self
            .c()?
            .query_row(
                "SELECT record FROM library WHERE server_id = ?1 AND item_id = ?2",
                params![id.to_string(), item],
                |r| r.get(0),
            )
            .optional()?;
        s.map(|s| serde_json::from_str(&s).map_err(Into::into))
            .transpose()
    }

    /// The whole library.
    pub fn library<T: DeserializeOwned>(&self) -> Result<Vec<T>> {
        let c = self.c()?;
        let mut st = c.prepare("SELECT record FROM library ORDER BY server_id, item_id")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
    }

    /// Removes a library entry.
    pub fn delete_library(&self, id: &ServerId, item: &str) -> Result<()> {
        self.c()?.execute(
            "DELETE FROM library WHERE server_id = ?1 AND item_id = ?2",
            params![id.to_string(), item],
        )?;
        Ok(())
    }

    // -------------------------------------------------------------- Jobs

    /// Stores a download manager job.
    pub fn put_job<T: Serialize>(&self, id: u64, rec: &T) -> Result<()> {
        let id = i64::try_from(id).map_err(|_| ClientError::Db("job number".into()))?;
        self.c()?.execute(
            "INSERT OR REPLACE INTO jobs (id, record) VALUES (?1, ?2)",
            params![id, serde_json::to_string(rec)?],
        )?;
        Ok(())
    }

    /// All jobs (by number).
    pub fn jobs<T: DeserializeOwned>(&self) -> Result<Vec<T>> {
        let c = self.c()?;
        let mut st = c.prepare("SELECT record FROM jobs ORDER BY id")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
    }

    /// One job.
    pub fn job<T: DeserializeOwned>(&self, id: u64) -> Result<Option<T>> {
        let id = i64::try_from(id).map_err(|_| ClientError::Db("job number".into()))?;
        let s: Option<String> = self
            .c()?
            .query_row("SELECT record FROM jobs WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .optional()?;
        s.map(|s| serde_json::from_str(&s).map_err(Into::into))
            .transpose()
    }

    /// Highest assigned job number.
    pub fn max_job_id(&self) -> Result<u64> {
        let n: Option<i64> = self
            .c()?
            .query_row("SELECT MAX(id) FROM jobs", [], |r| r.get(0))?;
        Ok(n.and_then(|n| u64::try_from(n).ok()).unwrap_or(0))
    }

    /// Removes a job.
    pub fn delete_job(&self, id: u64) -> Result<()> {
        let id = i64::try_from(id).map_err(|_| ClientError::Db("job number".into()))?;
        self.c()?
            .execute("DELETE FROM jobs WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Forgets a remembered name in the key store.
    pub fn forget_secret(&self, id: &ServerId, name: &str) -> Result<()> {
        self.c()?.execute(
            "DELETE FROM secret_names WHERE server_id = ?1 AND name = ?2",
            params![id.to_string(), name],
        )?;
        Ok(())
    }

    // --------------------------------------------------------- Settings

    /// Reads a setting.
    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let s: Option<String> = self
            .c()?
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        s.map(|s| serde_json::from_str(&s).map_err(Into::into))
            .transpose()
    }

    /// Writes a setting.
    pub fn put_setting<T: Serialize>(&self, key: &str, v: &T) -> Result<()> {
        self.c()?.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            params![key, serde_json::to_string(v)?],
        )?;
        Ok(())
    }

    /// Deletes a setting.
    pub fn delete_setting(&self, key: &str) -> Result<()> {
        self.c()?
            .execute("DELETE FROM settings WHERE key = ?1", params![key])?;
        Ok(())
    }

    // ------------------------------------------------------ Notifications

    /// New entry; `None` if `dedupe` already occurred (a post notifies
    /// at most once).
    pub fn notice_insert(&self, n: &crate::notify::Notice, dedupe: &str) -> Result<Option<i64>> {
        let c = self.c()?;
        let single = n.kind != "news.many";
        let changed = c.execute(
            "INSERT OR IGNORE INTO notifications (dedupe, server_id, class, created, read, os, single, record)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7)",
            params![
                dedupe,
                n.server_id,
                n.class,
                n.created,
                n.os,
                single,
                serde_json::to_string(n)?
            ],
        )?;
        Ok((changed == 1).then(|| c.last_insert_rowid()))
    }

    /// Increments `count` of an existing entry (grouped entry) and marks it
    /// unread again; returns the new count, 1 if it did not exist yet.
    pub fn notice_bump(&self, dedupe: &str) -> Result<u32> {
        let c = self.c()?;
        let row: Option<(i64, String)> = c
            .query_row(
                "SELECT id, record FROM notifications WHERE dedupe = ?1",
                params![dedupe],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((id, rec)) = row else {
            return Ok(1);
        };
        let mut n: crate::notify::Notice = serde_json::from_str(&rec)?;
        let count = n.count.unwrap_or(1) + 1;
        n.count = Some(count);
        n.read = false;
        c.execute(
            "UPDATE notifications SET record = ?2, read = 0 WHERE id = ?1",
            params![id, serde_json::to_string(&n)?],
        )?;
        Ok(count)
    }

    /// All entries, newest first.
    pub fn notices(&self) -> Result<Vec<crate::notify::Notice>> {
        let c = self.c()?;
        let mut st = c.prepare(
            "SELECT id, read, os, record FROM notifications ORDER BY created DESC, id DESC",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, bool>(1)?,
                r.get::<_, bool>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, read, os, rec) = row?;
            let mut n: crate::notify::Notice = serde_json::from_str(&rec)?;
            n.id = id;
            n.read = read;
            n.os = os;
            out.push(n);
        }
        Ok(out)
    }

    /// Previous news entries since `since`: (store, time, single entry, system).
    pub fn news_marks(&self, since: i64) -> Result<Vec<(String, i64, bool, bool)>> {
        let c = self.c()?;
        let mut st = c.prepare(
            "SELECT server_id, created, single, os FROM notifications
             WHERE class = 'news' AND created > ?1",
        )?;
        let rows = st.query_map(params![since], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
            ))
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    /// Mark as read (`None` = all).
    pub fn notices_mark_read(&self, id: Option<i64>) -> Result<()> {
        let c = self.c()?;
        match id {
            Some(id) => c.execute(
                "UPDATE notifications SET read = 1 WHERE id = ?1",
                params![id],
            )?,
            None => c.execute("UPDATE notifications SET read = 1", [])?,
        };
        Ok(())
    }

    /// Withdraw a system notification (before it is shown).
    pub fn notice_set_os(&self, id: i64, os: bool) -> Result<()> {
        self.c()?.execute(
            "UPDATE notifications SET os = ?2 WHERE id = ?1",
            params![id, os],
        )?;
        Ok(())
    }

    /// Retention: delete entries older than `before` or beyond `keep` entries.
    /// The posts' dedupe keys stay in the per-store record.
    pub fn notices_prune(&self, before: i64, keep: usize) -> Result<()> {
        let c = self.c()?;
        c.execute(
            "DELETE FROM notifications WHERE created < ?1",
            params![before],
        )?;
        c.execute(
            "DELETE FROM notifications WHERE id NOT IN
               (SELECT id FROM notifications ORDER BY created DESC, id DESC LIMIT ?1)",
            params![i64::try_from(keep).unwrap_or(i64::MAX)],
        )?;
        Ok(())
    }

    /// Delete a store's personal notices (sign-out, `notices@1`).
    pub fn notices_delete_personal(&self, server: &str) -> Result<()> {
        self.c()?.execute(
            "DELETE FROM notifications WHERE server_id = ?1 AND dedupe LIKE 'personal:%'",
            params![server],
        )?;
        Ok(())
    }

    /// Delete a store's entries.
    pub fn notices_delete_server(&self, server: &str) -> Result<()> {
        self.c()?.execute(
            "DELETE FROM notifications WHERE server_id = ?1",
            params![server],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------------- TOFU

    fn tofu_get(&self, origin: &str) -> Result<Option<PinnedServer>> {
        let row: Option<(String, i64)> = self
            .c()?
            .query_row(
                "SELECT server_id, confirmed FROM tofu WHERE origin = ?1",
                params![origin],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(id, c)| {
            Ok(PinnedServer {
                server_id: id
                    .parse()
                    .map_err(|_| ClientError::Db("Server-ID".into()))?,
                confirmed: c != 0,
            })
        })
        .transpose()
    }

    fn tofu_put(&self, origin: &str, pin: PinnedServer) -> Result<()> {
        self.c()?.execute(
            "INSERT OR REPLACE INTO tofu (origin, server_id, confirmed) VALUES (?1, ?2, ?3)",
            params![origin, pin.server_id.to_string(), i64::from(pin.confirmed)],
        )?;
        Ok(())
    }

    fn tofu_remove(&self, origin: &str) -> Result<()> {
        self.c()?
            .execute("DELETE FROM tofu WHERE origin = ?1", params![origin])?;
        Ok(())
    }
}

/// [`TofuStore`] backed by the database (spec §4: remembered server ID per origin).
#[derive(Debug)]
pub struct DbTofu<'a>(pub &'a Db);

impl TofuStore for DbTofu<'_> {
    type Error = ClientError;
    fn get(&self, origin: &str) -> Result<Option<PinnedServer>> {
        self.0.tofu_get(origin)
    }
    fn put(&mut self, origin: &str, pin: PinnedServer) -> Result<()> {
        self.0.tofu_put(origin, pin)
    }
    fn remove(&mut self, origin: &str) -> Result<()> {
        self.0.tofu_remove(origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsip_protocol::Sha256Hash;

    #[test]
    fn roundtrip() {
        let db = Db::in_memory().unwrap();
        let id = ServerId(Sha256Hash::from_bytes([3; 32]));
        db.put_server(&id, "https://a", &serde_json::json!({"x": 1}))
            .unwrap();
        assert_eq!(db.servers::<serde_json::Value>().unwrap().len(), 1);
        db.put_library(&id, "de.x", &5u32).unwrap();
        assert_eq!(db.library_entry::<u32>(&id, "de.x").unwrap(), Some(5));
        let mut t = DbTofu(&db);
        fsip_trust::tofu_check(&mut t, "https://a", id, None).unwrap();
        let other = ServerId(Sha256Hash::from_bytes([4; 32]));
        assert!(fsip_trust::tofu_check(&mut t, "https://a", other, None).is_err());
    }

    #[test]
    fn cache_is_separated_by_account() {
        let db = Db::in_memory().unwrap();
        let id = ServerId(Sha256Hash::from_bytes([3; 32]));
        let public = CacheScope::public();
        let a = CacheScope::account("customer-1").unwrap();
        let b = CacheScope::account("customer-2").unwrap();
        db.put_cache(&id, &public, "items/x", "h", &1u32).unwrap();
        db.put_cache(&id, &a, "entitlements", "h", &2u32).unwrap();
        db.remember_secret(&id, &a, "s/a/k").unwrap();
        // Same name and hash: each account sees only its own entry.
        assert_eq!(
            db.cached::<u32>(&id, &a, "entitlements", "h").unwrap(),
            Some(2)
        );
        assert_eq!(
            db.cached::<u32>(&id, &b, "entitlements", "h").unwrap(),
            None
        );
        assert_eq!(
            db.cached::<u32>(&id, &public, "entitlements", "h").unwrap(),
            None
        );
        assert_eq!(db.personal_count(&id).unwrap(), 2);
        assert_eq!(
            db.personal_secret_names(&id).unwrap(),
            vec!["s/a/k".to_owned()]
        );
        db.drop_personal(&id).unwrap();
        assert_eq!(db.personal_count(&id).unwrap(), 0);
        assert_eq!(
            db.cached::<u32>(&id, &public, "items/x", "h").unwrap(),
            Some(1)
        );
    }

    #[test]
    fn old_cache_moves_to_public_scope() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("c.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE cache (server_id TEXT NOT NULL, name TEXT NOT NULL,
                 hash TEXT NOT NULL, payload TEXT NOT NULL, PRIMARY KEY (server_id, name));",
            )
            .unwrap();
            let id = ServerId(Sha256Hash::from_bytes([3; 32]));
            c.execute(
                "INSERT INTO cache VALUES (?1, 'items/x', 'h', '7')",
                params![id.to_string()],
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let id = ServerId(Sha256Hash::from_bytes([3; 32]));
        let v: Option<u32> = db
            .cached(&id, &CacheScope::public(), "items/x", "h")
            .unwrap();
        assert_eq!(v, Some(7));
        assert_eq!(db.personal_count(&id).unwrap(), 0);
    }
}
