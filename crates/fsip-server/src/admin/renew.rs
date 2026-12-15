//! Renewal with online keys (spec §14 "Online roles on the server"): the server
//! re-signs the timestamp before it expires and, if it holds `snapshot`, a
//! snapshot root with an unchanged file list. No cron job at the operator.
//!
//! *(Change 2027-01-J)* Likewise the area pointers (`realm-pointer` for `members`,
//! `space-pointer` per access area, role `timestamp`): the server re-signs a validly
//! signed pointer with unchanged content (`realm`/`space`, `snapshot`, `epoch`);
//! only `expires` and `server_time` change. It never signs content and never an
//! area root; a pointer does not outlive the root of `members`.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use fsip_protocol::{
    DeltaRef, FileRef, PayloadKind, RoleName, Sha256Hash, Snapshot, SnapshotDelta,
};

use fsip_protocol::UtcTime;
use fsip_protocol::spaces::{MEMBERS, RealmPointer, SpacePointer};
use fsip_trust::{KeyPair, TrustedRoot};

use super::publish::{LOCK, key_in_role, load_live, server_timestamp, trusted_chain};
use super::{Admin, AdminState};
use crate::blob::BlobPath;
use crate::error::ApiError;

/// What a round did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Renewed {
    /// Neue Timestamp-Version.
    pub timestamp: Option<u64>,
    /// Neue Snapshot-Version.
    pub snapshot: Option<u64>,
    /// Re-signed area pointers (paths, change 2027-01-J).
    pub pointers: Vec<String>,
}

/// Prefix of the counters that record published pointers (also the list of pointers
/// the server renews).
pub const POINTER_PREFIX: &str = "pointer:";

/// Longest validity of a renewed pointer (as when publishing).
const MAX_POINTER_SECS: i64 = 400 * 86_400;

async fn get(st: &AdminState, rel: &str) -> Result<Option<Vec<u8>>, ApiError> {
    let p = BlobPath::parse(rel).ok_or_else(|| ApiError::internal(format!("path {rel}")))?;
    Ok(st.read.get(&p).await?)
}

/// Paths of all published pointers: `members`, recorded pointers and, if the store
/// is in a folder, the pointers under `{pub}/spaces/`.
fn pointer_paths(st: &AdminState) -> BTreeSet<String> {
    use fsip_admin::paths::scoped_file;
    let mut out = BTreeSet::new();
    if let Some(r) = &st.cfg.realms_dir {
        out.insert(format!("{}/{MEMBERS}/pointer.json", r.trim_matches('/')));
    }
    if let Ok(c) = st.ctx.stores.admin.counters(POINTER_PREFIX) {
        out.extend(
            c.into_iter()
                .filter_map(|(k, _)| k.strip_prefix(POINTER_PREFIX).map(str::to_owned)),
        );
    }
    if let Some(dir) = &st.cfg.store_dir {
        let spaces = dir.join(&st.cfg.pub_dir).join("spaces");
        if let Ok(rd) = std::fs::read_dir(spaces) {
            for e in rd.flatten() {
                if let Some(id) = e.file_name().to_str() {
                    if fsip_protocol::spaces::is_space_id(id) {
                        out.insert(format!("{}/spaces/{id}/pointer.json", st.cfg.pub_dir));
                    }
                }
            }
        }
    }
    out.retain(|p| scoped_file(p, &st.cfg.pub_dir, st.cfg.realms_dir.as_deref()).is_some());
    out
}

/// New validity if less than half of the previous one is left.
fn due(st: &AdminState, now: i64, server_time: Option<UtcTime>, expires: UtcTime) -> Option<i64> {
    let validity = server_time
        .map_or(st.cfg.snapshot_secs, |t| expires.unix() - t.unix())
        .clamp(st.cfg.timestamp_secs, MAX_POINTER_SECS);
    (expires.unix() - now < validity / 2).then_some(validity)
}

/// New expiry time: `now + validity`, at most `cap`, and only if later than before.
fn next_expiry(now: UtcTime, validity: i64, cap: Option<UtcTime>, old: UtcTime) -> Option<UtcTime> {
    let mut e = now.plus_seconds(validity);
    if let Some(c) = cap {
        e = e.min(c);
    }
    (e > old).then_some(e)
}

/// Renews due pointers (without a lock; the caller holds it). Only pointers signed with
/// the verified root's `timestamp` role; the content stays the same.
async fn renew_pointers_locked(
    st: &AdminState,
    trusted: &TrustedRoot,
    key: &KeyPair,
    now: UtcTime,
    write: bool,
) -> Result<Vec<String>, ApiError> {
    use fsip_admin::paths::{ScopedFile, scoped_file};
    let mut done = Vec::new();
    for path in pointer_paths(st) {
        let Some(data) = get(st, &path).await? else {
            continue;
        };
        let kind = scoped_file(&path, &st.cfg.pub_dir, st.cfg.realms_dir.as_deref());
        let file = match kind {
            Some(ScopedFile::SpacePointer(id)) => {
                let p: SpacePointer = match fsip_trust::verify::verify_signed(
                    trusted,
                    &data,
                    PayloadKind::SpacePointer,
                ) {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(path = %path, error = %e, "pointer not renewed");
                        continue;
                    }
                };
                if p.validate().is_err() || p.space != id {
                    continue;
                }
                let Some(validity) = due(st, now.unix(), p.server_time, p.expires) else {
                    continue;
                };
                let Some(expires) = next_expiry(now, validity, None, p.expires) else {
                    continue;
                };
                let next = SpacePointer {
                    expires,
                    server_time: Some(now),
                    ..p
                };
                fsip_trust::sign::sign_json(PayloadKind::SpacePointer, &next, &[key])
                    .map_err(ApiError::internal)?
                    .file
            }
            Some(ScopedFile::RealmPointer) => {
                let p: RealmPointer = match fsip_trust::verify::verify_signed(
                    trusted,
                    &data,
                    PayloadKind::RealmPointer,
                ) {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(path = %path, error = %e, "pointer not renewed");
                        continue;
                    }
                };
                if p.realm != MEMBERS {
                    continue;
                }
                let Some(validity) = due(st, now.unix(), p.server_time, p.expires) else {
                    continue;
                };
                // Never beyond the root of the area (it signs `snapshot`).
                let dir = path.trim_end_matches("/pointer.json");
                let cap = match get(
                    st,
                    &format!("{dir}/snapshot/{}.json", p.snapshot.hash.to_hex()),
                )
                .await?
                .and_then(|b| {
                    fsip_trust::verify::verify_signed::<Snapshot>(
                        trusted,
                        &b,
                        PayloadKind::Snapshot,
                    )
                    .ok()
                }) {
                    Some(root) => root.expires,
                    None => continue,
                };
                let Some(expires) = next_expiry(now, validity, Some(cap), p.expires) else {
                    continue;
                };
                let next = RealmPointer {
                    expires,
                    server_time: Some(now),
                    ..p
                };
                fsip_trust::sign::sign_json(PayloadKind::RealmPointer, &next, &[key])
                    .map_err(ApiError::internal)?
                    .file
            }
            _ => continue,
        };
        if write {
            put(st, &path, file).await?;
        }
        done.push(path);
    }
    Ok(done)
}

/// Renews only the area pointers at time `now` (tests, `fsip-serverd`).
/// Without an online key in the `timestamp` role nothing happens.
pub async fn renew_pointers_at(st: &AdminState, now: UtcTime) -> Result<Vec<String>, ApiError> {
    let Some(key) = &st.cfg.timestamp_key else {
        return Ok(Vec::new());
    };
    let live = load_live(st).await?;
    let Some(trusted) = trusted_chain(&live.roots)? else {
        return Ok(Vec::new());
    };
    if !key_in_role(trusted.root(), RoleName::Timestamp, key) {
        return Ok(Vec::new());
    }
    if renew_pointers_locked(st, &trusted, key, now, false)
        .await?
        .is_empty()
    {
        return Ok(Vec::new());
    }
    let admin = &st.ctx.stores.admin;
    if !admin
        .try_lock(LOCK, &st.holder, st.ctx.now(), 120)
        .map_err(ApiError::internal)?
    {
        return Ok(Vec::new());
    }
    let res = renew_pointers_locked(st, &trusted, key, now, true).await;
    let _ = admin.unlock(LOCK, &st.holder);
    let done = res?;
    audit_pointers(st, &done);
    Ok(done)
}

fn audit_pointers(st: &AdminState, done: &[String]) {
    if done.is_empty() {
        return;
    }
    let _ = super::manage::audit_local(
        &st.ctx.stores,
        st.ctx.now(),
        "renew",
        "",
        &format!("pointers: {}", done.join(", ")),
    );
}

async fn put(st: &AdminState, rel: &str, bytes: Vec<u8>) -> Result<(), ApiError> {
    let p = BlobPath::parse(rel).ok_or_else(|| ApiError::internal(format!("path {rel}")))?;
    Ok(st.write.put(&p, bytes).await?)
}

/// One round: renews what expires soon (`force`: the timestamp in any case).
pub async fn renew_once(st: &AdminState, force: bool) -> Result<Renewed, ApiError> {
    let Some(ts_key) = &st.cfg.timestamp_key else {
        return Ok(Renewed::default());
    };
    let live = load_live(st).await?;
    let (Some((_, ts)), Some((snap_hash, snap)), Some(trusted)) =
        (&live.timestamp, &live.snapshot, trusted_chain(&live.roots)?)
    else {
        return Ok(Renewed::default());
    };
    let root = trusted.root();
    if !key_in_role(root, RoleName::Timestamp, ts_key) {
        return Ok(Renewed::default());
    }
    let now_utc = st.ctx.now_utc();
    let ptr_due = !renew_pointers_locked(st, &trusted, ts_key, now_utc, false)
        .await?
        .is_empty();
    let now = st.ctx.now();
    let ts_due = force || ts.expires.unix() - now < st.cfg.timestamp_secs / 2;
    // The snapshot must outlive the next timestamp.
    let snap_due = snap.expires.unix() - now < st.cfg.timestamp_secs + 86_400;
    let snap_key = st
        .cfg
        .snapshot_key
        .as_ref()
        .filter(|k| key_in_role(root, RoleName::Snapshot, k));
    let ts_work = ts_due || (snap_due && snap_key.is_some());
    if !ts_work && !ptr_due {
        return Ok(Renewed::default());
    }
    let admin = &st.ctx.stores.admin;
    if !admin
        .try_lock(LOCK, &st.holder, now, 120)
        .map_err(ApiError::internal)?
    {
        return Ok(Renewed::default());
    }
    let res = async {
        let mut out = Renewed {
            pointers: renew_pointers_locked(st, &trusted, ts_key, now_utc, true).await?,
            ..Renewed::default()
        };
        if !ts_work {
            return Ok::<_, ApiError>(out);
        }
        let mut snap_ref = FileRef {
            hash: *snap_hash,
            version: snap.version,
        };
        if let (true, Some(k)) = (snap_due, snap_key) {
            let pub_dir = &st.cfg.pub_dir;
            let delta = SnapshotDelta {
                from: snap.version,
                to: snap.version + 1,
                files: Default::default(),
            };
            let delta_bytes = serde_json::to_vec(&delta).map_err(ApiError::internal)?;
            let delta_hash = Sha256Hash::of(&delta_bytes);
            put(
                st,
                &format!("{pub_dir}/snapshot-delta/{}.json", delta_hash.to_hex()),
                delta_bytes,
            )
            .await?;
            let mut deltas = vec![DeltaRef {
                from: snap.version,
                to: snap.version + 1,
                hash: delta_hash,
            }];
            deltas.extend(snap.deltas.iter().copied());
            deltas.truncate(32);
            let next = Snapshot {
                version: snap.version + 1,
                expires: st.ctx.now_utc().plus_seconds(st.cfg.snapshot_secs),
                fanout: snap.fanout.clone(),
                nodes: snap.nodes.clone(),
                files: snap.files.clone(),
                deltas,
                realm: None,
                space: None,
                sealed: None,
            };
            let signed = fsip_trust::sign::sign_json(PayloadKind::Snapshot, &next, &[k])
                .map_err(ApiError::internal)?;
            let h = Sha256Hash::of(&signed.file);
            put(
                st,
                &format!("{pub_dir}/snapshot/{}.json", h.to_hex()),
                signed.file,
            )
            .await?;
            snap_ref = FileRef {
                hash: h,
                version: next.version,
            };
            out.snapshot = Some(next.version);
        }
        let file = server_timestamp(
            st,
            ts_key,
            Some(ts),
            snap_ref,
            live.roots.len() as u64,
            live.manifest.as_ref().map(|m| m.1.version),
            ts.realms.clone(),
        )?;
        put(st, &format!("{}/timestamp.json", st.cfg.pub_dir), file).await?;
        out.timestamp = Some(ts.version + 1);
        Ok::<_, ApiError>(out)
    }
    .await;
    let _ = admin.unlock(LOCK, &st.holder);
    let out = res?;
    audit_pointers(st, &out.pointers);
    if out.timestamp.is_none() {
        return Ok(out);
    }
    let _ = super::manage::audit_local(
        &st.ctx.stores,
        now,
        "renew",
        "",
        &format!(
            "Timestamp v{}{}",
            out.timestamp.unwrap_or_default(),
            out.snapshot
                .map(|v| format!(", Snapshot v{v}"))
                .unwrap_or_default()
        ),
    );
    if let Some(v) = out.snapshot {
        st.ctx.events.publish(
            None,
            fsip_protocol::EventName::SnapshotChanged,
            fsip_protocol::EventData {
                version: Some(v),
                ..Default::default()
            },
        );
    }
    Ok(out)
}

/// Starts the renewal in the background (check every `every`).
pub fn spawn(st: Admin, every: Duration) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let st: Arc<AdminState> = st;
        loop {
            match renew_once(&st, false).await {
                Ok(r) if r.timestamp.is_some() || !r.pointers.is_empty() => {
                    tracing::info!(timestamp = ?r.timestamp, snapshot = ?r.snapshot, pointers = r.pointers.len(), "online roles renewed");
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "timestamp renewal failed"),
            }
            tokio::time::sleep(every).await;
        }
    })
}
