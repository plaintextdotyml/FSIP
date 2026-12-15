//! `POST {admin}/publish` (spec §14 "Publishing"): check an uploaded state like a
//! client, reject rollbacks and foreign signatures, enforce the scope of the
//! `publisher` role and make it visible atomically (root → `fsip.json` →
//! `timestamp.json`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use fsip_admin::proto::{PublishReport, PublishRequest, Role, Versions};
use fsip_delivery::{FetchError, Fetcher, ServerLocations};
use fsip_protocol::timestamp::Poll;
use fsip_protocol::{
    Envelope, FileMap, FileRef, PayloadKind, RoleName, ServerId, ServerManifest, ServerStatus,
    Sha256Hash, Snapshot, Timestamp,
};
use fsip_trust::{FixedClock, KeyPair, TrustedRoot};

use super::auth::{Caller, Need, audit_fail, audit_ok, authenticate};
use super::{Admin, AdminState, err};
use crate::blob::{BlobPath, BlobStore};
use crate::error::ApiError;

/// Name of the lock for publications.
pub const LOCK: &str = "publish";
/// Name of the emergency permission for a rollback (can only be set on the server).
pub const ROLLBACK_FLAG: &str = "allow_rollback";

type R<T> = Result<T, ApiError>;

fn b64(s: &str, what: &str) -> R<Vec<u8>> {
    STANDARD
        .decode(s.trim())
        .map_err(|_| ApiError::InvalidRequest(format!("{what}: not Base64")))
}

fn payload<T: serde::de::DeserializeOwned>(bytes: &[u8], what: &str) -> R<T> {
    let env = Envelope::from_slice(bytes).map_err(|e| {
        err(
            "invalid_signature",
            422,
            format!("{what}: not a DSSE envelope: {e}"),
        )
    })?;
    let p = env
        .payload_bytes()
        .map_err(|e| err("invalid_signature", 422, format!("{what}: {e}")))?;
    serde_json::from_slice(&p).map_err(|e| err("inconsistent", 422, format!("{what}: {e}")))
}

/// Reads the server's files via the [`BlobStore`], overlaid with new
/// mutable files (`fsip.json`, `timestamp.json`, new root versions).
pub struct StoreFetcher<'a> {
    read: &'a dyn BlobStore,
    overlay: HashMap<String, Vec<u8>>,
}

impl<'a> StoreFetcher<'a> {
    /// Only the published state.
    pub fn live(read: &'a dyn BlobStore) -> Self {
        Self {
            read,
            overlay: HashMap::new(),
        }
    }

    fn rel(url: &str) -> Option<String> {
        let rest = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))?;
        let path = rest.split_once('/').map_or("", |(_, p)| p);
        Some(path.split(['?', '#']).next().unwrap_or_default().to_owned())
    }
}

impl Fetcher for StoreFetcher<'_> {
    fn fetch(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> impl std::future::Future<Output = Result<Vec<u8>, FetchError>> + Send {
        let url = url.to_owned();
        async move {
            let rel = Self::rel(&url).ok_or_else(|| FetchError::Forbidden(url.clone()))?;
            let bytes = match self.overlay.get(&rel) {
                Some(b) => b.clone(),
                None => {
                    let p =
                        BlobPath::parse(&rel).ok_or_else(|| FetchError::Forbidden(url.clone()))?;
                    self.read
                        .get(&p)
                        .await
                        .map_err(|e| FetchError::Network(e.to_string()))?
                        .ok_or_else(|| FetchError::NotFound(url.clone()))?
                }
            };
            if bytes.len() > max_bytes {
                return Err(FetchError::TooLarge {
                    limit: max_bytes,
                    url,
                });
            }
            Ok(bytes)
        }
    }
}

/// The published state.
#[derive(Debug, Default)]
pub struct Live {
    /// Root versions from 1.
    pub roots: Vec<Vec<u8>>,
    /// Server-Manifest.
    pub manifest: Option<(Vec<u8>, ServerManifest)>,
    /// Timestamp.
    pub timestamp: Option<(Vec<u8>, Timestamp)>,
    /// Snapshot root.
    pub snapshot: Option<(Sha256Hash, Snapshot)>,
}

impl Live {
    /// Server ID from `root/1.json`.
    pub fn server_id(&self) -> Option<ServerId> {
        let env = Envelope::from_slice(self.roots.first()?).ok()?;
        Some(ServerId::from_root1_payload(&env.payload_bytes().ok()?))
    }

    /// Versions.
    pub fn versions(&self) -> Versions {
        Versions {
            root: self.roots.len() as u64,
            timestamp: self.timestamp.as_ref().map_or(0, |t| t.1.version),
            snapshot: self.snapshot.as_ref().map_or(0, |s| s.1.version),
            manifest: self.manifest.as_ref().map_or(0, |m| m.1.version),
            timestamp_expires: self.timestamp.as_ref().map(|t| t.1.expires.to_string()),
            snapshot_expires: self.snapshot.as_ref().map(|s| s.1.expires.to_string()),
            snapshot_hash: self.snapshot.as_ref().map(|s| s.0.to_string()),
        }
    }

    /// Newest root (read unverified; [`trusted_chain`] verifies the chain).
    pub fn latest_root(&self) -> Option<fsip_protocol::Root> {
        let env = Envelope::from_slice(self.roots.last()?).ok()?;
        serde_json::from_slice(&env.payload_bytes().ok()?).ok()
    }
}

async fn get(st: &AdminState, rel: &str) -> R<Option<Vec<u8>>> {
    let p = BlobPath::parse(rel).ok_or_else(|| ApiError::internal(format!("path {rel}")))?;
    Ok(st.read.get(&p).await?)
}

/// Reads the published state.
pub async fn load_live(st: &AdminState) -> R<Live> {
    let pub_dir = &st.cfg.pub_dir;
    let mut live = Live::default();
    for n in 1..=10_000u64 {
        match get(st, &format!("{pub_dir}/root/{n}.json")).await? {
            Some(b) => live.roots.push(b),
            None => break,
        }
    }
    // Damaged published files count as missing (with a warning in the log),
    // so that a new publication can repair the state.
    if let Some(b) = get(st, ".well-known/fsip.json").await? {
        match payload::<ServerManifest>(&b, "fsip.json") {
            Ok(m) => live.manifest = Some((b, m)),
            Err(e) => tracing::warn!(error = %e, "published fsip.json unreadable"),
        }
    }
    if let Some(b) = get(st, &format!("{pub_dir}/timestamp.json")).await? {
        match payload::<Timestamp>(&b, "timestamp.json") {
            Ok(ts) => {
                if let Some(sb) = get(
                    st,
                    &format!("{pub_dir}/snapshot/{}.json", ts.snapshot.hash.to_hex()),
                )
                .await?
                {
                    if let Ok(snap) = payload::<Snapshot>(&sb, "snapshot") {
                        live.snapshot = Some((ts.snapshot.hash, snap));
                    }
                }
                live.timestamp = Some((b, ts));
            }
            Err(e) => tracing::warn!(error = %e, "published timestamp.json unreadable"),
        }
    }
    Ok(live)
}

/// Verifies the root chain of the published state.
pub fn trusted_chain(roots: &[Vec<u8>]) -> R<Option<TrustedRoot>> {
    let Some(first) = roots.first() else {
        return Ok(None);
    };
    let env = Envelope::from_slice(first).map_err(ApiError::internal)?;
    let id = ServerId::from_root1_payload(&env.payload_bytes().map_err(ApiError::internal)?);
    let mut t = TrustedRoot::bootstrap(first, &id).map_err(ApiError::internal)?;
    for r in &roots[1..] {
        t = t.update(r).map_err(ApiError::internal)?;
    }
    Ok(Some(t))
}

/// Is the online key `key` in role `role` of the root?
pub fn key_in_role(root: &fsip_protocol::Root, role: RoleName, key: &KeyPair) -> bool {
    let r = &root.roles;
    let rk = match role {
        RoleName::Timestamp => &r.timestamp,
        RoleName::Snapshot => &r.snapshot,
        _ => return false,
    };
    rk.keyids.contains(&key.key_id())
}

/// Default intervals for timestamps signed by the server (as in `fsip.toml`).
pub fn default_poll() -> Poll {
    Poll {
        min_seconds: Some(300),
        max_seconds: Some(900),
        background_seconds: Some(fsip_protocol::timestamp::REFERENCE_BACKGROUND_SECONDS),
    }
}

/// Signs a timestamp with the server's online key.
#[allow(clippy::too_many_arguments)]
pub fn server_timestamp(
    st: &AdminState,
    key: &KeyPair,
    prev: Option<&Timestamp>,
    snapshot: FileRef,
    root_version: u64,
    manifest_version: Option<u64>,
    realms: Option<BTreeMap<String, FileRef>>,
) -> R<Vec<u8>> {
    let now = st.ctx.now_utc();
    let ts = Timestamp {
        version: prev.map_or(1, |p| p.version + 1),
        expires: now.plus_seconds(st.cfg.timestamp_secs),
        server_time: Some(now),
        snapshot,
        status: Some(
            prev.and_then(|p| p.status.clone())
                .unwrap_or(ServerStatus::Ok),
        ),
        motd: prev.and_then(|p| p.motd.clone()),
        maintenance: prev.and_then(|p| p.maintenance),
        poll: Some(prev.and_then(|p| p.poll).unwrap_or_else(default_poll)),
        root_version: Some(root_version),
        manifest_version,
        realms,
        advisory: None,
    };
    let signed = fsip_trust::sign::sign_json(PayloadKind::Timestamp, &ts, &[key])
        .map_err(ApiError::internal)?;
    Ok(signed.file)
}

/// Logical files of a state (snapshot tree).
async fn files_of(
    f: &StoreFetcher<'_>,
    origin: &str,
    m: &ServerManifest,
    snap: &Snapshot,
) -> R<FileMap> {
    let loc = ServerLocations::new(origin, &m.endpoints_or_default());
    fsip_delivery::tree::collect_all(f, &loc, snap)
        .await
        .map_err(|e| err("inconsistent", 422, format!("snapshot tree: {e}")))
}

fn strip_version(mut v: serde_json::Value) -> serde_json::Value {
    if let Some(o) = v.as_object_mut() {
        o.remove("version");
    }
    v
}

/// Entries (by `id`) from catalog parts or search data.
fn entries_by_id(v: &serde_json::Value) -> BTreeMap<String, serde_json::Value> {
    v.get("entries")
        .and_then(|e| e.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|e| Some((e.get("id")?.as_str()?.to_owned(), e.clone())))
                .collect()
        })
        .unwrap_or_default()
}

async fn target_value(
    f: &StoreFetcher<'_>,
    loc: &ServerLocations,
    name: &str,
    r: &FileRef,
) -> R<serde_json::Value> {
    let (dir, _) = fsip_inspect::dir_and_kind(name)
        .ok_or_else(|| err("inconsistent", 422, format!("unknown name {name}")))?;
    let b = f
        .fetch(
            &loc.content(dir, &r.hash),
            fsip_protocol::limits::DEFAULT_METADATA_LIMIT,
        )
        .await
        .map_err(|e| err("inconsistent", 422, format!("{name}: {e}")))?;
    payload(&b, name)
}

/// Scope of the `publisher` role (spec §14.3).
#[allow(clippy::too_many_arguments)]
async fn publisher_scope(
    items: &BTreeSet<String>,
    old_f: &StoreFetcher<'_>,
    new_f: &StoreFetcher<'_>,
    old_loc: &ServerLocations,
    new_loc: &ServerLocations,
    old: &FileMap,
    new: &FileMap,
    changed: &[String],
) -> Result<(), String> {
    for name in changed {
        let (prefix, rest) = name.split_once('/').unwrap_or((name, ""));
        match prefix {
            "items" | "releases" if items.contains(rest) => {}
            "catalog" | "search-index" => {
                let a = match old.get(name) {
                    Some(r) => Some(
                        target_value(old_f, old_loc, name, r)
                            .await
                            .map_err(|e| e.to_string())?,
                    ),
                    None => None,
                };
                let b = match new.get(name) {
                    Some(r) => Some(
                        target_value(new_f, new_loc, name, r)
                            .await
                            .map_err(|e| e.to_string())?,
                    ),
                    None => None,
                };
                let ea = a.as_ref().map(entries_by_id).unwrap_or_default();
                let eb = b.as_ref().map(entries_by_id).unwrap_or_default();
                let foreign = |m: &BTreeMap<String, serde_json::Value>| {
                    m.iter()
                        .filter(|(k, _)| !items.contains(*k))
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect::<BTreeMap<_, _>>()
                };
                if foreign(&ea) != foreign(&eb) {
                    return Err(format!("{name}: entries of other items changed"));
                }
                // The head (categories, filters) must not change.
                let head = |v: &Option<serde_json::Value>| {
                    v.clone().map(|mut v| {
                        if let Some(o) = v.as_object_mut() {
                            o.remove("entries");
                            o.remove("version");
                        }
                        v
                    })
                };
                if head(&a) != head(&b) {
                    return Err(format!("{name}: head changed"));
                }
            }
            _ => return Err(format!("{name}: outside the own items")),
        }
    }
    Ok(())
}

/// Checked mutable files of the access areas.
#[derive(Default)]
struct Scoped {
    writes: Vec<(String, Vec<u8>)>,
    realm: Option<FileRef>,
}

/// Longest validity of a pointer the server signs.
const MAX_POINTER_DAYS: i64 = 400;

/// Checks `files`: link files (or `{}` for a withdrawn link) and pointers.
/// If the server signs the timestamp, it also signs the pointers (payload from the
/// request, `owner` only); otherwise they must be signed with the root's timestamp
/// key. The `publisher` role changes nothing about the areas.
fn scoped_files(
    st: &AdminState,
    c: &Caller,
    req: &PublishRequest,
    trusted: &TrustedRoot,
    server_key: Option<&KeyPair>,
    warnings: &mut Vec<String>,
) -> R<Scoped> {
    use fsip_admin::paths::{ScopedFile, scoped_file};
    let mut out = Scoped::default();
    if req.files.is_empty() {
        return Ok(out);
    }
    if c.key.role != Role::Owner {
        warnings.push("access areas unchanged: only the owner role changes them".into());
        return Ok(out);
    }
    if req.files.len() > 10_000 {
        return Err(err("too_large", 413, "files: at most 10000"));
    }
    let now = st.ctx.now_utc();
    let latest = now.plus_seconds(MAX_POINTER_DAYS * 86_400);
    let bad = |m: String| err("inconsistent", 422, m);
    let mut seen = BTreeSet::new();
    for f in &req.files {
        let kind = scoped_file(&f.path, &st.cfg.pub_dir, st.cfg.realms_dir.as_deref()).ok_or_else(
            || {
                err(
                    "invalid_path",
                    400,
                    format!("files: path not allowed: {}", f.path),
                )
            },
        )?;
        if !seen.insert(f.path.clone()) {
            return Err(bad(format!("files: duplicate {}", f.path)));
        }
        let data = b64(&f.data, "files")?;
        if data.len() > 64 * 1024 {
            return Err(err("too_large", 413, format!("{}: at most 64 KiB", f.path)));
        }
        let bytes = match kind {
            ScopedFile::Link(_) => {
                // `{}` replaces a withdrawn link (the client reports it as invalid).
                if data != b"{}" {
                    serde_json::from_slice::<fsip_protocol::spaces::LinkFile>(&data)
                        .map_err(|e| bad(format!("{}: {e}", f.path)))?;
                }
                data
            }
            ScopedFile::SpacePointer(id) => match server_key {
                Some(k) => {
                    let p: fsip_protocol::spaces::SpacePointer = serde_json::from_slice(&data)
                        .map_err(|e| bad(format!("{}: {e}", f.path)))?;
                    if p.space != id || p.expires > latest || p.expires <= now {
                        return Err(bad(format!("{}: area or expiry does not match", f.path)));
                    }
                    fsip_trust::sign::sign_json(PayloadKind::SpacePointer, &p, &[k])
                        .map_err(ApiError::internal)?
                        .file
                }
                None => {
                    fsip_trust::verify::verify_space_pointer(trusted, &data, &id, None, now)
                        .map_err(|e| err("invalid_signature", 422, format!("{}: {e}", f.path)))?;
                    data
                }
            },
            ScopedFile::RealmPointer => {
                let (p, file) = match server_key {
                    Some(k) => {
                        let p: fsip_protocol::spaces::RealmPointer = serde_json::from_slice(&data)
                            .map_err(|e| bad(format!("{}: {e}", f.path)))?;
                        if p.realm != fsip_protocol::spaces::MEMBERS
                            || p.expires > latest
                            || p.expires <= now
                        {
                            return Err(bad(format!("{}: area or expiry does not match", f.path)));
                        }
                        let file = fsip_trust::sign::sign_json(PayloadKind::RealmPointer, &p, &[k])
                            .map_err(ApiError::internal)?
                            .file;
                        (p, file)
                    }
                    None => {
                        let p = fsip_trust::verify::verify_realm_pointer(trusted, &data, now)
                            .map_err(|e| {
                                err("invalid_signature", 422, format!("{}: {e}", f.path))
                            })?;
                        (p, data)
                    }
                };
                out.realm = Some(p.snapshot);
                file
            }
        };
        out.writes.push((f.path.clone(), bytes));
    }
    Ok(out)
}

/// Result of the check.
struct Checked {
    report: PublishReport,
    writes: Vec<(String, Vec<u8>)>,
    rollback: Vec<String>,
    live_ts: u64,
}

async fn check(st: &AdminState, c: &Caller, req: &PublishRequest) -> R<Checked> {
    let live = load_live(st).await?;
    let pub_dir = st.cfg.pub_dir.clone();
    let origin = st.ctx.settings.public_url.clone();
    let mut rollback = Vec::new();
    let mut warnings = Vec::new();

    // 1. Root chain.
    let new_roots: Vec<Vec<u8>> = req
        .roots
        .iter()
        .map(|r| b64(r, "roots"))
        .collect::<R<_>>()?;
    if c.key.role == Role::Publisher && !new_roots.is_empty() {
        return Err(ApiError::Forbidden(
            "the publisher role may not change the root".into(),
        ));
    }
    let mut trusted = trusted_chain(&live.roots)?;
    let mut n = live.roots.len() as u64;
    for r in &new_roots {
        let root: fsip_protocol::Root = payload(r, "root")?;
        if root.version <= n {
            return Err(err(
                "rollback",
                409,
                format!(
                    "root v{} already exists (published: v{n}); a root version never changes",
                    root.version
                ),
            ));
        }
        if root.version != n + 1 {
            return Err(err(
                "inconsistent",
                422,
                format!("root v{} does not follow v{n}", root.version),
            ));
        }
        trusted = Some(match trusted {
            None => {
                if c.key.role != Role::Owner {
                    return Err(ApiError::Forbidden("first root only by owner".into()));
                }
                let env = Envelope::from_slice(r)
                    .map_err(|e| err("invalid_signature", 422, e.to_string()))?;
                let id = ServerId::from_root1_payload(
                    &env.payload_bytes()
                        .map_err(|e| err("invalid_signature", 422, e.to_string()))?,
                );
                TrustedRoot::bootstrap(r, &id)
                    .map_err(|e| err("invalid_signature", 422, format!("root/1.json: {e}")))?
            }
            Some(t) => t.update(r).map_err(|e| {
                err(
                    "invalid_signature",
                    422,
                    format!("root/{}.json: {e}", n + 1),
                )
            })?,
        });
        n += 1;
    }
    let trusted = trusted.ok_or_else(|| {
        err(
            "inconsistent",
            422,
            "no root: the first publication needs root/1.json",
        )
    })?;
    let server_id = trusted.server_id();

    // 2. Server-Manifest.
    let manifest_bytes = b64(&req.manifest, "manifest")?;
    let manifest: ServerManifest =
        fsip_trust::verify::verify_signed(&trusted, &manifest_bytes, PayloadKind::Server)
            .map_err(|e| err("invalid_signature", 422, format!("fsip.json: {e}")))?;
    if manifest.id != server_id {
        return Err(err(
            "invalid_signature",
            422,
            "fsip.json names a different server ID",
        ));
    }
    let ep = manifest.endpoints_or_default();
    if ep.public_base().trim_matches('/') != pub_dir {
        return Err(err(
            "inconsistent",
            422,
            format!(
                "endpoints.pub is {}, the server serves /{pub_dir}",
                ep.public_base()
            ),
        ));
    }
    if let Some((lb, lm)) = &live.manifest {
        if manifest.version < lm.version
            || (manifest.version == lm.version && *lb != manifest_bytes)
        {
            rollback.push(format!(
                "fsip.json v{} is not newer than v{}",
                manifest.version, lm.version
            ));
        }
        if c.key.role == Role::Publisher
            && strip_version(payload::<serde_json::Value>(lb, "fsip.json")?)
                != strip_version(payload::<serde_json::Value>(&manifest_bytes, "fsip.json")?)
        {
            return Err(ApiError::Forbidden(
                "the publisher role may not change fsip.json".into(),
            ));
        }
    } else if c.key.role == Role::Publisher {
        return Err(ApiError::Forbidden(
            "first publication only by owner".into(),
        ));
    }

    // 3. Snapshot.
    let snap_hash: Sha256Hash = req
        .snapshot
        .parse()
        .map_err(|_| ApiError::InvalidRequest("snapshot: expected sha256:…".into()))?;
    let snap_bytes = get(
        st,
        &format!("{pub_dir}/snapshot/{}.json", snap_hash.to_hex()),
    )
    .await?
    .ok_or_else(|| {
        err(
            "inconsistent",
            422,
            "snapshot root missing (upload it first)",
        )
    })?;
    let snap: Snapshot =
        fsip_trust::verify::verify_signed(&trusted, &snap_bytes, PayloadKind::Snapshot)
            .map_err(|e| err("invalid_signature", 422, format!("Snapshot: {e}")))?;
    if let Some((lh, ls)) = &live.snapshot {
        if snap.version < ls.version || (snap.version == ls.version && *lh != snap_hash) {
            rollback.push(format!(
                "snapshot v{} is not newer than v{}",
                snap.version, ls.version
            ));
        }
    }

    // 4. Timestamp: from the server if its key is in the new root.
    let live_ts = live.timestamp.as_ref().map(|t| &t.1);
    let server_key = st
        .cfg
        .timestamp_key
        .as_ref()
        .filter(|k| key_in_role(trusted.root(), RoleName::Timestamp, k));
    // 4a. Access areas (change 2027-01-J2): link files and pointers.
    let scoped = scoped_files(st, c, req, &trusted, server_key, &mut warnings)?;
    let realms = match (&scoped.realm, req.scoped_complete, c.key.role) {
        (Some(r), _, _) => Some(BTreeMap::from([(
            fsip_protocol::spaces::MEMBERS.to_owned(),
            *r,
        )])),
        (None, true, Role::Owner) => None,
        _ => live_ts.and_then(|t| t.realms.clone()),
    };
    let (ts_bytes, by_server) = match server_key {
        Some(k) => {
            if req.timestamp.is_some() {
                warnings.push("the tool's timestamp is ignored: the server signs it itself".into());
            }
            (
                server_timestamp(
                    st,
                    k,
                    live_ts,
                    FileRef {
                        hash: snap_hash,
                        version: snap.version,
                    },
                    n,
                    Some(manifest.version),
                    realms,
                )?,
                true,
            )
        }
        None => {
            let b = b64(
                req.timestamp.as_deref().ok_or_else(|| {
                    ApiError::InvalidRequest(
                        "timestamp missing (the server has no online key in the root)".into(),
                    )
                })?,
                "timestamp",
            )?;
            let ts: Timestamp =
                fsip_trust::verify::verify_signed(&trusted, &b, PayloadKind::Timestamp)
                    .map_err(|e| err("invalid_signature", 422, format!("timestamp.json: {e}")))?;
            if ts.snapshot.hash != snap_hash {
                return Err(err(
                    "inconsistent",
                    422,
                    "timestamp.json points to a different snapshot root",
                ));
            }
            if let Some(l) = live_ts {
                if ts.version <= l.version {
                    rollback.push(format!(
                        "timestamp v{} is not newer than v{}",
                        ts.version, l.version
                    ));
                }
            }
            (b, false)
        }
    };
    let ts: Timestamp = payload(&ts_bytes, "timestamp.json")?;

    // 5. Check like a client: root chain, manifest with origin, timestamp, snapshot,
    //    all targets files, manifests, chunks (new ones with hash).
    let mut overlay = HashMap::new();
    overlay.insert(".well-known/fsip.json".to_owned(), manifest_bytes.clone());
    overlay.insert(format!("{pub_dir}/timestamp.json"), ts_bytes.clone());
    let first_new = live.roots.len() as u64 + 1;
    for (i, r) in new_roots.iter().enumerate() {
        overlay.insert(
            format!("{pub_dir}/root/{}.json", first_new + i as u64),
            r.clone(),
        );
    }
    let new_f = StoreFetcher {
        read: st.read.as_ref(),
        overlay,
    };
    let old_f = StoreFetcher::live(st.read.as_ref());
    let clock = FixedClock(st.ctx.now());
    let known = match (&live.manifest, &live.timestamp) {
        (Some(_), Some(_)) => {
            let old = fsip_inspect::run(
                &old_f,
                &origin,
                clock,
                &fsip_inspect::VerifyOptions {
                    expected_server_id: Some(server_id),
                    ..Default::default()
                },
            )
            .await
            .map_err(ApiError::internal)?;
            if old.errors.is_empty() {
                Some(Arc::new(old.chunk_hashes))
            } else {
                warnings.push(format!(
                    "the published state was already faulty: {}",
                    old.errors.join("; ")
                ));
                None
            }
        }
        _ => None,
    };
    let rep = fsip_inspect::run(
        &new_f,
        &origin,
        clock,
        &fsip_inspect::VerifyOptions {
            expected_server_id: Some(server_id),
            check_chunks: true,
            partial: false,
            known_chunks: known,
        },
    )
    .await
    .map_err(ApiError::internal)?;

    // 6. No file in the snapshot may have a lower version.
    let mut changed = Vec::new();
    if rep.errors.is_empty() {
        let new_files = files_of(&new_f, &origin, &manifest, &snap).await?;
        let old_files = match (&live.manifest, &live.snapshot) {
            (Some((_, m)), Some((_, s))) => files_of(&old_f, &origin, m, s).await?,
            _ => FileMap::new(),
        };
        for (name, r) in &new_files {
            match old_files.get(name) {
                Some(o)
                    if r.version < o.version || (r.version == o.version && r.hash != o.hash) =>
                {
                    rollback.push(format!(
                        "{name}: v{} is not newer than v{}",
                        r.version, o.version
                    ));
                }
                Some(o) if o.hash == r.hash => {}
                _ => changed.push(name.clone()),
            }
        }
        changed.extend(
            old_files
                .keys()
                .filter(|k| !new_files.contains_key(*k))
                .cloned(),
        );
        changed.sort();
        if c.key.role == Role::Publisher {
            let items: BTreeSet<String> = c.key.items.iter().cloned().collect();
            let old_m = live.manifest.as_ref().map_or(&manifest, |m| &m.1);
            let old_loc = ServerLocations::new(&origin, &old_m.endpoints_or_default());
            let new_loc = ServerLocations::new(&origin, &manifest.endpoints_or_default());
            publisher_scope(
                &items, &old_f, &new_f, &old_loc, &new_loc, &old_files, &new_files, &changed,
            )
            .await
            .map_err(|m| ApiError::Forbidden(format!("publisher role: {m}")))?;
        }
    }

    let mut writes: Vec<(String, Vec<u8>)> = new_roots
        .iter()
        .enumerate()
        .map(|(i, r)| {
            (
                format!("{pub_dir}/root/{}.json", first_new + i as u64),
                r.clone(),
            )
        })
        .collect();
    writes.extend(scoped.writes);
    writes.push((".well-known/fsip.json".into(), manifest_bytes));
    writes.push((format!("{pub_dir}/timestamp.json"), ts_bytes));
    warnings.extend(rep.warnings.iter().filter(|w| !w.contains("TOFU")).cloned());
    let report = PublishReport {
        ok: rep.errors.is_empty() && rollback.is_empty(),
        dry_run: req.dry_run,
        versions: Versions {
            root: n,
            timestamp: ts.version,
            snapshot: snap.version,
            manifest: manifest.version,
            timestamp_expires: Some(ts.expires.to_string()),
            snapshot_expires: Some(snap.expires.to_string()),
            snapshot_hash: Some(snap_hash.to_string()),
        },
        timestamp_by_server: by_server,
        items: rep.items,
        manifests: rep.manifests,
        chunks: rep.chunks,
        changed,
        warnings,
        errors: rep.errors,
    };
    Ok(Checked {
        report,
        writes,
        rollback,
        live_ts: live.timestamp.as_ref().map_or(0, |t| t.1.version),
    })
}

/// Checks and publishes.
pub async fn publish(st: &AdminState, c: &Caller, req: &PublishRequest) -> R<PublishReport> {
    let mut checked = check(st, c, req).await?;
    if !checked.report.errors.is_empty() {
        let mut r = checked.report;
        r.errors.extend(checked.rollback);
        return Err(err("inconsistent", 422, r.errors.join("; ")));
    }
    if !checked.rollback.is_empty() {
        let allowed = if req.dry_run {
            None
        } else {
            st.ctx
                .stores
                .admin
                .take_flag(ROLLBACK_FLAG, st.ctx.now())
                .map_err(ApiError::internal)?
        };
        match allowed {
            Some(reason) => {
                checked.report.ok = true;
                checked.report.warnings.push(format!(
                    "rollback after emergency permission on the server ({reason}): {}",
                    checked.rollback.join("; ")
                ));
            }
            None => {
                return Err(err("rollback", 409, checked.rollback.join("; ")));
            }
        }
    }
    if req.dry_run {
        return Ok(checked.report);
    }
    let st_admin = &st.ctx.stores.admin;
    if !st_admin
        .try_lock(LOCK, &st.holder, st.ctx.now(), 120)
        .map_err(ApiError::internal)?
    {
        return Err(err(
            "publish_in_progress",
            409,
            "another publication is running",
        ));
    }
    let res = match commit(st, &checked).await {
        Ok(()) => read_back(st, &checked).await,
        Err(e) => Err(e),
    };
    let _ = st_admin.unlock(LOCK, &st.holder);
    st.ctx.storage.published(
        st.ctx.now(),
        checked.report.versions.snapshot,
        res.as_ref().err().map(ToString::to_string),
    );
    res?;
    // Record pointers: the renewal (renew) finds them even without a folder.
    for (rel, _) in &checked.writes {
        if rel.ends_with("/pointer.json") {
            let _ = st_admin.count(&format!("{}{rel}", super::renew::POINTER_PREFIX), 1);
        }
    }
    refresh_markets(st).await;
    st.ctx.events.publish(
        None,
        fsip_protocol::EventName::SnapshotChanged,
        fsip_protocol::EventData {
            version: Some(checked.report.versions.snapshot),
            ..Default::default()
        },
    );
    Ok(checked.report)
}

async fn commit(st: &AdminState, checked: &Checked) -> R<()> {
    // Has the state changed since the check (e.g. timestamp renewal)?
    let now_ts = match get(st, &format!("{}/timestamp.json", st.cfg.pub_dir)).await? {
        Some(b) => payload::<Timestamp>(&b, "timestamp.json")?.version,
        None => 0,
    };
    if now_ts != checked.live_ts {
        return Err(err(
            "publish_in_progress",
            409,
            "the published state changed during the check; publish again",
        ));
    }
    for (rel, bytes) in &checked.writes {
        let p = BlobPath::parse(rel).ok_or_else(|| ApiError::internal(format!("path {rel}")))?;
        if rel.contains("/root/") {
            if let Some(existing) = st.read.get(&p).await? {
                if existing != *bytes {
                    return Err(err(
                        "rollback",
                        409,
                        format!("{rel} already exists with different content"),
                    ));
                }
                continue;
            }
        }
        st.write
            .put(&p, bytes.clone())
            .await
            .map_err(|e| err("storage", 500, format!("{rel} could not be stored: {e}")))?;
    }
    Ok(())
}

/// Reads back every file just written the way delivery reads it. If
/// one is missing or has different content (writing into the void, a different folder, missing
/// permissions), the publication reports an error instead of success.
async fn read_back(st: &AdminState, checked: &Checked) -> R<()> {
    for (rel, bytes) in &checked.writes {
        let p = BlobPath::parse(rel).ok_or_else(|| ApiError::internal(format!("path {rel}")))?;
        let got = st.read.get(&p).await.map_err(|e| {
            err(
                "storage",
                500,
                format!("{rel} not readable after writing: {e}"),
            )
        })?;
        if got.as_deref() != Some(bytes.as_slice()) {
            return Err(err(
                "storage",
                500,
                format!(
                    "{rel} is {} after writing; the storage does not keep the files",
                    if got.is_some() {
                        "different"
                    } else {
                        "missing"
                    }
                ),
            ));
        }
    }
    Ok(())
}

/// Reads the market rules from the published server manifest (after every
/// publication and at startup). Without a manifest the default rules stay
/// (high-risk countries blocked).
pub async fn refresh_markets(st: &AdminState) {
    if let Ok(live) = load_live(st).await {
        if let Some((_, m)) = &live.manifest {
            st.ctx
                .markets
                .set(crate::markets::MarketPolicy::of_manifest(m));
            st.ctx.feedback.set(m.feedback.clone());
            // Items of the public tree: only they have feedback under `{pub}`.
            if let Some((_, snap)) = &live.snapshot {
                let f = StoreFetcher::live(st.read.as_ref());
                if let Ok(files) = files_of(&f, "https://store.invalid", m, snap).await {
                    st.ctx.feedback.set_public_items(Some(public_items(&files)));
                }
            }
        }
    }
}

/// Item IDs from the logical names `items/<id>` of a public tree (plus feeds from
/// `news/<feed>/…`).
pub fn public_items(files: &FileMap) -> std::collections::HashSet<String> {
    files
        .keys()
        .filter_map(|n| {
            n.strip_prefix("items/")
                .or_else(|| n.strip_prefix("news/").and_then(|r| r.split('/').next()))
                .map(str::to_owned)
        })
        .collect()
}

/// `POST {admin}/publish`.
pub async fn post_publish(State(st): State<Admin>, parts: Parts, body: Bytes) -> Response {
    let c = match authenticate(&st, &parts, &body, Need::Publish, "publish") {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let req: PublishRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => {
            let e = ApiError::InvalidRequest(e.to_string());
            audit_fail(&st, &c, "publish", "", &e);
            return e.into_response();
        }
    };
    let action = if req.dry_run {
        "publish.check"
    } else {
        "publish"
    };
    match publish(&st, &c, &req).await {
        Ok(r) => {
            let v = &r.versions;
            audit_ok(
                &st,
                &c,
                action,
                &format!("snapshot v{}", v.snapshot),
                &format!(
                    "root v{}, manifest v{}, timestamp v{}{}; changed: {}{}",
                    v.root,
                    v.manifest,
                    v.timestamp,
                    if r.timestamp_by_server {
                        " (Server)"
                    } else {
                        ""
                    },
                    r.changed.len(),
                    r.warnings
                        .iter()
                        .find(|w| w.starts_with("rollback"))
                        .map(|w| format!("; {w}"))
                        .unwrap_or_default()
                ),
            );
            Json(r).into_response()
        }
        Err(e) => {
            audit_fail(&st, &c, action, "", &e);
            e.into_response()
        }
    }
}
