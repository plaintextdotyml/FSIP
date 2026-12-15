//! Sync: root → timestamp → snapshot (tree, delta) → `targets` files (spec §4, spec §6).

use fsip_delivery::tree::{self, SyncOutcome};
use fsip_delivery::{Fetcher, ServerLocations, diff_files};
use fsip_protocol::limits::MAX_MANIFEST_BYTES;
use fsip_protocol::snapshot::names;
use fsip_protocol::{CatalogMode, CatalogPart, FileMap, PayloadKind, ServerId};
use fsip_trust::ServerVerifier;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::clock::CoreClock;
use crate::core::ClientCore;
use crate::error::{ClientError, Result};
use crate::net::{PolicyFetcher, Transport};
use crate::scope::CacheScope;
use crate::servers::{ServerRecord, normalize_origin};

/// Result of a sync.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SyncReport {
    /// Snapshot version after the sync.
    pub snapshot_version: u64,
    /// New or changed logical names.
    pub changed: Vec<String>,
    /// Removed logical names ("No longer available").
    pub removed: Vec<String>,
    /// Path of the sync: `unchanged`, `flat`, `delta`, `tree_diff`, `full`.
    pub method: String,
}

/// Working context for a server: record, verifier, fetcher.
pub(crate) struct ServerCtx<F> {
    pub rec: ServerRecord,
    pub v: ServerVerifier<CoreClock>,
    pub fetcher: F,
    pub loc: ServerLocations,
}

/// Directory and file kind for a logical name.
pub fn dir_and_kind(name: &str) -> Option<(&'static str, PayloadKind)> {
    use fsip_delivery::fetch::dirs;
    let (prefix, _) = name.split_once('/').unwrap_or((name, ""));
    Some(match prefix {
        "catalog" => (dirs::CATALOG, PayloadKind::Catalog),
        "items" => (dirs::ITEMS, PayloadKind::Item),
        "releases" => (dirs::RELEASES, PayloadKind::Releases),
        "layout" => (dirs::LAYOUT, PayloadKind::Layout),
        "look" => (dirs::LOOK, PayloadKind::Look),
        "strings" => (dirs::STRINGS, PayloadKind::Strings),
        "search-index" => (dirs::SEARCH_INDEX, PayloadKind::SearchIndex),
        "news" => (dirs::NEWS, PayloadKind::News),
        "posts" => (dirs::POSTS, PayloadKind::Post),
        _ => return None,
    })
}

/// Catalog parts loaded immediately with `mode: lazy` (head excluded).
pub const LAZY_PREFETCH_PARTS: u32 = 1;

/// 404 on a content-addressed file? (Spec §6: reload timestamp/snapshot, retry once.)
pub(crate) fn is_not_found(e: &ClientError) -> bool {
    matches!(
        e,
        ClientError::Fetch(fsip_delivery::FetchError::NotFound(_))
            | ClientError::Delivery(fsip_delivery::DeliveryError::Fetch(
                fsip_delivery::FetchError::NotFound(_)
            ))
    )
}

impl<F: Fetcher> ServerCtx<F> {
    /// Only from the cache (without network); `None` if not loaded.
    pub fn target_cached<V, T>(&self, core: &ClientCore<T>, name: &str) -> Result<Option<V>>
    where
        V: DeserializeOwned + Serialize,
        T: Transport,
    {
        let Some(fref) = self.rec.files.get(name) else {
            return Ok(None);
        };
        core.db.cached(
            &self.rec.server_id,
            &CacheScope::public(),
            name,
            &fref.hash.to_string(),
        )
    }

    /// Loads a `targets` file: from the cache (stored verified) or from the server
    /// with verification of hash, signature and version (spec §4 step 4). On 404,
    /// timestamp and snapshot are reloaded and the fetch is retried once (spec §6).
    pub async fn target<V, T>(&mut self, core: &ClientCore<T>, name: &str) -> Result<Option<V>>
    where
        V: DeserializeOwned + Serialize,
        T: Transport,
    {
        match self.target_once(core, name).await {
            Err(e) if is_not_found(&e) => {
                core.sync_inner(self).await?;
                self.target_once(core, name).await
            }
            other => other,
        }
    }

    /// Like [`Self::target`], without a retry after 404.
    pub async fn target_once<V, T>(&mut self, core: &ClientCore<T>, name: &str) -> Result<Option<V>>
    where
        V: DeserializeOwned + Serialize,
        T: Transport,
    {
        let Some(fref) = self.rec.files.get(name).copied() else {
            // Not in the public tree: `members` or an access area.
            // Own future on the heap: keeps the state machine small.
            return Box::pin(core.hidden_target(self, name)).await;
        };
        let hash = fref.hash.to_string();
        if let Some(v) = core
            .db
            .cached(&self.rec.server_id, &CacheScope::public(), name, &hash)?
        {
            return Ok(Some(v));
        }
        let (dir, kind) = dir_and_kind(name)
            .ok_or_else(|| ClientError::Unsupported(format!("logical name {name}")))?;
        let bytes = self
            .fetcher
            .fetch(&self.loc.content(dir, &fref.hash), MAX_MANIFEST_BYTES)
            .await?;
        let value: V = self.v.verify_target(name, &bytes, kind, &fref)?;
        core.db.put_cache(
            &self.rec.server_id,
            &CacheScope::public(),
            name,
            &hash,
            &value,
        )?;
        Ok(Some(value))
    }
}

impl<T: Transport> ClientCore<T> {
    /// Context for a stored server.
    pub(crate) fn ctx(&self, id: &ServerId) -> Result<ServerCtx<PolicyFetcher<T::F>>> {
        let rec = self.record(id)?;
        let v = self.verifier(&rec)?;
        let fetcher = self.fetcher(&rec)?;
        let loc = ServerLocations::new(&rec.origin, &rec.manifest.endpoints_or_default());
        Ok(ServerCtx {
            rec,
            v,
            fetcher,
            loc,
        })
    }

    /// Stores record and verification state.
    pub(crate) fn finish<F>(&self, ctx: &mut ServerCtx<F>) -> Result<()> {
        Self::absorb(&mut ctx.rec, &ctx.v);
        self.save_record(&ctx.rec)
    }

    /// Syncs a server. If a step fails, the last verified
    /// state is kept (spec §4) and the error is reported.
    pub async fn sync(&self, id: &ServerId) -> Result<SyncReport> {
        let _guard = self.op_lock.lock().await;
        self.sync_locked(id).await
    }

    /// Like [`Self::sync`]; the caller holds `op_lock`.
    pub(crate) async fn sync_locked(&self, id: &ServerId) -> Result<SyncReport> {
        let mut ctx = self.ctx(id)?;
        if let Some(a) = &ctx.rec.alarm {
            return Err(ClientError::Blocked(a.clone()));
        }
        match self.sync_inner(&mut ctx).await {
            Ok(r) => {
                ctx.rec.status.last_ok = Some(self.now());
                ctx.rec.status.last_error = None;
                ctx.rec.key_check = None;
                self.finish(&mut ctx)?;
                self.note_connection(id, Ok(()));
                // Non-public trees afterwards; their failure leaves the public tree
                // untouched (spec §4 "If a step from 5 on fails …").
                let _ = Box::pin(self.sync_members(id)).await;
                Box::pin(self.sync_spaces(id)).await;
                Ok(r)
            }
            Err(e) => {
                // Only remember the error, not the partially verified state.
                let mut rec = self.record(id)?;
                rec.status.last_error = Some(e.to_string());
                rec.note_key_check_error(&e);
                self.save_record(&rec)?;
                self.note_connection(id, Err(e.to_string()));
                Err(e)
            }
        }
    }

    pub(crate) async fn sync_inner<F: Fetcher>(
        &self,
        ctx: &mut ServerCtx<F>,
    ) -> Result<SyncReport> {
        let mut files_b64 = ctx.rec.root_files.clone();
        self.update_root_chain(&ctx.fetcher, &ctx.loc, &mut ctx.v, &mut files_b64)
            .await?;
        ctx.rec.root_files = files_b64;
        let (_, host, port) = normalize_origin(&ctx.rec.origin)?;
        let (mf, mf_cache) = crate::servers::fetch_conditional(
            &ctx.fetcher,
            &ctx.loc.server_manifest(),
            ctx.rec.http_cache.manifest.as_ref(),
        )
        .await?;
        ctx.rec.manifest = ctx.v.verify_server_manifest(&mf, &host, port)?;
        ctx.rec.http_cache.manifest = mf_cache;
        let (ts_bytes, ts_cache) = crate::servers::fetch_conditional(
            &ctx.fetcher,
            &ctx.loc.timestamp(),
            ctx.rec.http_cache.timestamp.as_ref(),
        )
        .await?;
        let ts = ctx.v.verify_timestamp(&ts_bytes)?.timestamp;
        ctx.rec.http_cache.timestamp = ts_cache;
        let same = ctx.rec.snapshot.as_ref().is_some_and(|s| {
            ctx.rec
                .timestamp
                .as_ref()
                .is_some_and(|t| t.snapshot == ts.snapshot)
                && s.version == ts.snapshot.version
        });
        if same {
            ctx.rec.timestamp = Some(ts);
            return Ok(SyncReport {
                snapshot_version: ctx.rec.snapshot.as_ref().map(|s| s.version).unwrap_or(0),
                method: "unchanged".into(),
                ..SyncReport::default()
            });
        }
        let snap_bytes = ctx
            .fetcher
            .fetch(
                &ctx.loc
                    .content(fsip_delivery::fetch::dirs::SNAPSHOT, &ts.snapshot.hash),
                fsip_protocol::limits::MAX_SNAPSHOT_NODE_BYTES,
            )
            .await?;
        let snap = ctx.v.verify_snapshot(&snap_bytes, &ts)?;
        let old_files = ctx.rec.files.clone();
        let (new_files, method) = self.new_file_map(ctx, &snap).await?;
        let diff = diff_files(&old_files, &new_files);
        for name in &diff.removed {
            self.db
                .drop_cache(&ctx.rec.server_id, &CacheScope::public(), name)?;
        }
        ctx.rec.files = new_files;
        ctx.rec.snapshot = Some(snap.clone());
        ctx.rec.timestamp = Some(ts);
        // Catalog head immediately; parts all with `full`, only the first ones with `lazy`
        // (spec §6). Everything else on demand.
        let head: Option<CatalogPart> = ctx.target_once(self, &names::catalog(0)).await?;
        if let Some(h) = head {
            h.validate_structure()?;
            for p in 1..=catalog_prefetch(&h) {
                let part: Option<CatalogPart> = ctx.target_once(self, &names::catalog(p)).await?;
                if let Some(part) = part {
                    part.validate_structure()?;
                }
            }
        }
        let mut changed: Vec<String> = diff
            .added
            .keys()
            .chain(diff.changed.keys())
            .cloned()
            .collect();
        changed.sort();
        Ok(SyncReport {
            snapshot_version: snap.version,
            changed,
            removed: diff.removed.into_iter().collect(),
            method,
        })
    }

    async fn new_file_map<F: Fetcher>(
        &self,
        ctx: &ServerCtx<F>,
        snap: &fsip_protocol::Snapshot,
    ) -> Result<(FileMap, String)> {
        if snap.is_flat() {
            return Ok((snap.files.clone().unwrap_or_default(), "flat".into()));
        }
        if let Some(old) = &ctx.rec.snapshot {
            if !old.is_flat() {
                let mut files = ctx.rec.files.clone();
                if let SyncOutcome::Applied(_) =
                    tree::sync_via_prev(&ctx.fetcher, &ctx.loc, &mut files, old.version, snap)
                        .await?
                {
                    return Ok((files, "delta".into()));
                }
                if old.fanout == snap.fanout {
                    let diff = tree::diff_trees(&ctx.fetcher, &ctx.loc, old, snap).await?;
                    let mut files = ctx.rec.files.clone();
                    for n in &diff.removed {
                        files.remove(n);
                    }
                    files.extend(diff.added.into_iter().chain(diff.changed));
                    return Ok((files, "tree_diff".into()));
                }
            }
        }
        Ok((
            tree::collect_all(&ctx.fetcher, &ctx.loc, snap).await?,
            "full".into(),
        ))
    }

    /// Catalog entries of a server. With `mode: full` all parts, with `lazy` the
    /// head, the preloaded parts and all parts already in the cache (spec §6).
    pub(crate) async fn catalog(
        &self,
        id: &ServerId,
    ) -> Result<(Option<CatalogPart>, Vec<fsip_protocol::EntrySummary>)> {
        let mut ctx = self.ctx(id)?;
        let head: Option<CatalogPart> = ctx.target(self, &names::catalog(0)).await?;
        let mut entries = Vec::new();
        if let Some(h) = &head {
            entries.extend(h.entries.clone().unwrap_or_default());
            let eager = catalog_prefetch(h);
            for p in 1..=h.parts.unwrap_or(0) {
                let part: Option<CatalogPart> = if p <= eager {
                    ctx.target(self, &names::catalog(p)).await?
                } else {
                    ctx.target_cached(self, &names::catalog(p))?
                };
                entries.extend(part.and_then(|p| p.entries).unwrap_or_default());
            }
        }
        self.finish(&mut ctx)?;
        Ok((head, entries))
    }

    /// Loads another catalog part (`lazy`, e.g. "Show more").
    pub async fn load_catalog_part(
        &self,
        id: &ServerId,
        part: u32,
    ) -> Result<Vec<fsip_protocol::EntrySummary>> {
        let _guard = self.op_lock.lock().await;
        let mut ctx = self.ctx(id)?;
        let p: Option<CatalogPart> = ctx.target(self, &names::catalog(part)).await?;
        if let Some(p) = &p {
            p.validate_structure()?;
        }
        self.finish(&mut ctx)?;
        Ok(p.and_then(|p| p.entries).unwrap_or_default())
    }
}

/// How many catalog parts are loaded without being asked.
fn catalog_prefetch(head: &CatalogPart) -> u32 {
    let parts = head.parts.unwrap_or(0);
    match head.effective_mode() {
        CatalogMode::Lazy => parts.min(LAZY_PREFETCH_PARTS),
        _ => parts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lazy_loads_only_the_first_parts() {
        let mut head: CatalogPart =
            serde_json::from_value(serde_json::json!({"part": 0, "parts": 12})).unwrap();
        assert_eq!(catalog_prefetch(&head), 12);
        head.mode = Some(CatalogMode::Lazy);
        assert_eq!(catalog_prefetch(&head), LAZY_PREFETCH_PARTS);
        head.parts = Some(0);
        assert_eq!(catalog_prefetch(&head), 0);
    }
}
