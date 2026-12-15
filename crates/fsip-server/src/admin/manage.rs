//! Administration: pairing, admin keys, audit log, statistics, entitlements,
//! redeem codes, reports and offers (spec §14 "Endpoints"). Plus functions for
//! commands on the server itself (`fsip-serverd admin …`).

use std::collections::BTreeMap;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use fsip_admin::pairing;
use fsip_admin::proto::*;
use fsip_admin::sig;
use fsip_delivery::{Fetcher, ServerLocations};
use fsip_protocol::{Entitlement, ItemId, LocalizedText, ReleaseList};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::auth::{
    Caller, Need, PAIR_LIMIT, audit, audit_fail, audit_ok, authenticate, check_signature, gate,
};
use super::publish::{StoreFetcher, key_in_role, load_live};
use super::{Admin, AdminState, err};
use crate::error::ApiError;
use crate::store::admin::{PendingPairing, RemoveKey};
use crate::store::{OfferRecord, StoreResult, Stores};

type R<T> = Result<T, ApiError>;

fn parse<T: DeserializeOwned>(body: &[u8]) -> R<T> {
    serde_json::from_slice(body).map_err(|e| ApiError::InvalidRequest(e.to_string()))
}

fn valid_name(s: &str) -> bool {
    let n = s.chars().count();
    (1..=80).contains(&n) && !s.chars().any(char::is_control)
}

fn check_items(role: Role, items: &[String]) -> R<()> {
    for i in items {
        crate::ids::valid_item(i)
            .then_some(())
            .ok_or_else(|| ApiError::InvalidRequest(format!("Item-ID {i:?}")))?;
    }
    match (role, items.is_empty()) {
        (Role::Publisher, true) => Err(ApiError::InvalidRequest(
            "role publisher needs at least one item (items)".into(),
        )),
        (Role::Publisher, false) | (_, true) => Ok(()),
        (_, false) => Err(ApiError::InvalidRequest(
            "items only for the publisher role".into(),
        )),
    }
}

/// Response with an audit log entry: success and errors are recorded.
fn done<T: serde::Serialize>(
    st: &AdminState,
    c: &Caller,
    action: &str,
    target: &str,
    r: R<(T, String)>,
) -> Response {
    match r {
        Ok((v, detail)) => {
            audit_ok(st, c, action, target, &detail);
            Json(v).into_response()
        }
        Err(e) => {
            audit_fail(st, c, action, target, &e);
            e.into_response()
        }
    }
}

macro_rules! auth {
    ($st:expr, $parts:expr, $body:expr, $need:expr, $action:expr) => {
        match authenticate(&$st, &$parts, &$body[..], $need, $action) {
            Ok(c) => c,
            Err(e) => return e.into_response(),
        }
    };
}

/// `GET {admin}/hello` (without authentication).
pub async fn hello(State(st): State<Admin>) -> R<Json<Hello>> {
    let live = load_live(&st).await?;
    Ok(Json(Hello {
        module: fsip_admin::MODULE.into(),
        instance: st.ctx.stores.admin.instance()?,
        server_id: live.server_id().map(|i| i.to_string()),
        server_time: super::rfc3339(st.ctx.now()),
    }))
}

/// `POST {admin}/pair`: redeem a pairing code, signed with the new key.
pub async fn pair(State(st): State<Admin>, parts: Parts, body: Bytes) -> Response {
    let ip = match gate(&st, &parts, "pair", PAIR_LIMIT) {
        Ok(ip) => ip,
        Err(e) => return e.into_response(),
    };
    let deny = |key: &str, why: &str| {
        audit(&st, key, "", "pair", "", AuditResult::Denied, why, &ip);
        err("admin_auth", 401, why.to_owned()).into_response()
    };
    let req: PairRequest = match parse(&body) {
        Ok(r) => r,
        Err(e) => return e.into_response(),
    };
    if !valid_name(&req.name) {
        return ApiError::InvalidRequest("name: 1–80 characters".into()).into_response();
    }
    let Ok((_, id)) = sig::parse_public(&req.public) else {
        return ApiError::InvalidRequest("public: 32 Bytes Base64".into()).into_response();
    };
    let instance = match st.ctx.stores.admin.instance() {
        Ok(i) => i,
        Err(e) => return ApiError::internal(e).into_response(),
    };
    let public = req.public.clone();
    if let Err(why) = check_signature(&st, &parts, &body, &instance, Some(&id.to_string()), |_| {
        Ok(public)
    }) {
        return deny(&id.to_string(), &why);
    }
    let pending = match st
        .ctx
        .stores
        .admin
        .take_pairing(&pairing::code_hash(&req.code), st.ctx.now())
    {
        Ok(Some(p)) => p,
        Ok(None) => {
            return deny(&id.to_string(), "pairing code invalid, expired or used up");
        }
        Err(e) => return ApiError::internal(e).into_response(),
    };
    let key = AdminKeyInfo {
        key_id: id.to_string(),
        public: req.public.trim().to_owned(),
        name: req.name.clone(),
        role: pending.role,
        items: pending.items.clone(),
        added: super::rfc3339(st.ctx.now()),
        added_by: format!("pairing:{}", pending.created_by),
    };
    if let Err(e) = st.ctx.stores.admin.put_key(&key) {
        return ApiError::internal(e).into_response();
    }
    audit(
        &st,
        &key.key_id,
        key.role.as_str(),
        "pair",
        &key.name,
        AuditResult::Ok,
        "key registered via pairing code",
        &ip,
    );
    let server_id = load_live(&st).await.ok().and_then(|l| l.server_id());
    Json(PairResponse {
        key_id: key.key_id,
        role: key.role,
        items: key.items,
        server_id: server_id.map(|i| i.to_string()),
        instance,
    })
    .into_response()
}

/// Online keys of the server with their state in the root.
pub fn online_keys(st: &AdminState, root: Option<&fsip_protocol::Root>) -> Vec<OnlineKey> {
    let mut out = Vec::new();
    for (role, name, key) in [
        (
            "timestamp",
            fsip_protocol::RoleName::Timestamp,
            &st.cfg.timestamp_key,
        ),
        (
            "snapshot",
            fsip_protocol::RoleName::Snapshot,
            &st.cfg.snapshot_key,
        ),
    ] {
        if let Some(k) = key {
            out.push(OnlineKey {
                role: role.into(),
                key_id: k.key_id().to_string(),
                public: sig::public_b64(k),
                in_root: root.is_some_and(|r| key_in_role(r, name, k)),
            });
        }
    }
    out
}

/// `GET {admin}/info`.
pub async fn info(State(st): State<Admin>, parts: Parts) -> Response {
    let c = auth!(st, parts, b"", Need::Any, "info");
    let r = async {
        let live = load_live(&st).await?;
        Ok::<_, ApiError>(Info {
            module: fsip_admin::MODULE.into(),
            instance: st.ctx.stores.admin.instance()?,
            server_id: live.server_id().map(|i| i.to_string()),
            public_url: st.ctx.settings.public_url.clone(),
            pub_dir: st.cfg.pub_dir.clone(),
            chunks_dir: st.cfg.chunks_dir.clone(),
            realms_dir: st.cfg.realms_dir.clone(),
            key_id: c.key.key_id.clone(),
            role: c.key.role,
            items: c.key.items.clone(),
            versions: live.versions(),
            online: online_keys(&st, live.latest_root().as_ref()),
            renews_areas: st.cfg.renew
                && st.cfg.timestamp_key.as_ref().is_some_and(|k| {
                    live.latest_root()
                        .as_ref()
                        .is_some_and(|r| key_in_role(r, fsip_protocol::RoleName::Timestamp, k))
                }),
            limits: Limits {
                max_blob: st.cfg.max_blob,
                max_meta: st.cfg.max_meta,
                max_batch: super::MAX_BATCH,
            },
            audit_head: st.ctx.stores.admin.audit_head()?,
        })
    }
    .await;
    match r {
        Ok(i) => Json(i).into_response(),
        Err(e) => e.into_response(),
    }
}

/// `GET {admin}/keys`.
pub async fn list_keys(State(st): State<Admin>, parts: Parts) -> Response {
    let _c = auth!(st, parts, b"", Need::Owner, "keys.list");
    match st.ctx.stores.admin.keys() {
        Ok(k) => Json(k).into_response(),
        Err(e) => ApiError::internal(e).into_response(),
    }
}

/// Creates a key (command line on the server or `POST {admin}/keys`).
pub fn register_key(
    stores: &Stores,
    now: i64,
    req: &AddKeyRequest,
    added_by: &str,
) -> R<AdminKeyInfo> {
    if !valid_name(&req.name) {
        return Err(ApiError::InvalidRequest("name: 1–80 characters".into()));
    }
    check_items(req.role, &req.items)?;
    let (_, id) = sig::parse_public(&req.public)
        .map_err(|e| ApiError::InvalidRequest(format!("public: {e}")))?;
    let k = AdminKeyInfo {
        key_id: id.to_string(),
        public: req.public.trim().to_owned(),
        name: req.name.clone(),
        role: req.role,
        items: req.items.clone(),
        added: super::rfc3339(now),
        added_by: added_by.to_owned(),
    };
    stores.admin.put_key(&k)?;
    Ok(k)
}

/// `POST {admin}/keys`.
pub async fn add_key(State(st): State<Admin>, parts: Parts, body: Bytes) -> Response {
    let c = auth!(st, parts, body, Need::Owner, "keys.add");
    let r = parse::<AddKeyRequest>(&body).and_then(|req| {
        let k = register_key(&st.ctx.stores, st.ctx.now(), &req, &c.key.key_id)?;
        let d = format!("{} as {}", k.name, k.role.as_str());
        Ok((k, d))
    });
    done(&st, &c, "keys.add", "", r)
}

/// `DELETE {admin}/keys/{id}`.
pub async fn remove_key(State(st): State<Admin>, Path(id): Path<String>, parts: Parts) -> Response {
    let c = auth!(st, parts, b"", Need::Owner, "keys.remove");
    let r = match st.ctx.stores.admin.remove_key(&id) {
        Ok(RemoveKey::Removed) => Ok((serde_json::json!({"removed": id}), String::new())),
        Ok(RemoveKey::NotFound) => Err(ApiError::NotFound),
        Ok(RemoveKey::LastOwner) => Err(err(
            "last_owner",
            409,
            "the last owner key stays (pair another one first)",
        )),
        Err(e) => Err(ApiError::internal(e)),
    };
    done(&st, &c, "keys.remove", &id, r)
}

/// Issues a pairing code (command line on the server or `POST {admin}/pairing-codes`).
pub fn issue_pairing_code(
    stores: &Stores,
    now: i64,
    role: Role,
    items: &[String],
    minutes: u32,
    created_by: &str,
) -> R<PairingCodeResponse> {
    check_items(role, items)?;
    if !(1..=pairing::MAX_MINUTES).contains(&minutes) {
        return Err(ApiError::InvalidRequest(format!(
            "minutes: 1–{}",
            pairing::MAX_MINUTES
        )));
    }
    let code = pairing::new_code();
    let expires = now + i64::from(minutes) * 60;
    stores.admin.put_pairing(
        &pairing::code_hash(&code),
        &PendingPairing {
            role,
            items: items.to_vec(),
            expires,
            created_by: created_by.to_owned(),
        },
    )?;
    Ok(PairingCodeResponse {
        code,
        expires: super::rfc3339(expires),
    })
}

/// `POST {admin}/pairing-codes`.
pub async fn pairing_code(State(st): State<Admin>, parts: Parts, body: Bytes) -> Response {
    let c = auth!(st, parts, body, Need::Owner, "pairing.create");
    let r = parse::<PairingCodeRequest>(&body).and_then(|req| {
        let p = issue_pairing_code(
            &st.ctx.stores,
            st.ctx.now(),
            req.role,
            &req.items,
            req.minutes,
            &c.key.key_id,
        )?;
        let d = format!("role {}, valid until {}", req.role.as_str(), p.expires);
        Ok((p, d))
    });
    done(&st, &c, "pairing.create", "", r)
}

/// Writes an entry for a command on the server itself.
pub fn audit_local(
    stores: &Stores,
    now: i64,
    action: &str,
    target: &str,
    detail: &str,
) -> StoreResult<()> {
    stores
        .admin
        .audit_append(AuditEntry {
            seq: 0,
            time: super::rfc3339(now),
            key_id: "local".into(),
            role: "owner".into(),
            action: action.into(),
            target: target.into(),
            result: AuditResult::Ok,
            detail: detail.into(),
            ip: "local".into(),
            prev: String::new(),
            hash: String::new(),
        })
        .map(|_| ())
}

/// Emergency: allows **one** publication with a rollback for `minutes` (at most
/// 60). Only on the server itself; logged.
pub fn allow_rollback(stores: &Stores, now: i64, minutes: u32, reason: &str) -> R<()> {
    if !(1..=60).contains(&minutes) || reason.trim().is_empty() {
        return Err(ApiError::InvalidRequest(
            "minutes 1–60 and a reason are required".into(),
        ));
    }
    stores.admin.set_flag(
        super::publish::ROLLBACK_FLAG,
        reason.trim(),
        now + i64::from(minutes) * 60,
    )?;
    audit_local(
        stores,
        now,
        "allow_rollback",
        "",
        &format!("{minutes} min: {}", reason.trim()),
    )?;
    Ok(())
}

/// Query of `GET {admin}/audit`.
#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    /// Entries after this number.
    #[serde(default)]
    pub after: u64,
    /// Maximum number (1–1000).
    #[serde(default = "default_limit")]
    pub limit: usize,
}

fn default_limit() -> usize {
    200
}

/// `GET {admin}/audit`.
pub async fn audit_page(st: &AdminState, after: u64, limit: usize) -> R<AuditPage> {
    Ok(AuditPage {
        entries: st
            .ctx
            .stores
            .admin
            .audit_list(after, limit.clamp(1, 1000))?,
        head: st.ctx.stores.admin.audit_head()?,
    })
}

/// `GET {admin}/audit`.
pub async fn audit_log(
    State(st): State<Admin>,
    Query(q): Query<AuditQuery>,
    parts: Parts,
) -> Response {
    let _c = auth!(st, parts, b"", Need::Owner, "audit");
    match audit_page(&st, q.after, q.limit).await {
        Ok(p) => Json(p).into_response(),
        Err(e) => e.into_response(),
    }
}

/// Counts a fetch of a release manifest (no personal data).
pub fn count_manifest(stores: &Stores, now: i64, hex: &str) {
    let day = super::rfc3339(now).chars().take(10).collect::<String>();
    if let Err(e) = stores.admin.count(&format!("dl:{hex}:{day}"), 1) {
        tracing::debug!(error = %e, "counter");
    }
}

/// `GET {admin}/status`: runtime details (any role).
pub async fn status(State(st): State<Admin>, parts: Parts) -> Response {
    let _c = auth!(st, parts, b"", Need::Any, "status");
    let mut s = match &st.cfg.runtime {
        Some(p) => p.status(),
        None => fsip_admin::proto::RuntimeStatus {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            ..Default::default()
        },
    };
    s.storage = Some(storage_status(&st).await);
    Json(s).into_response()
}

/// Can this process write to `dir`? (Create and delete a probe file.)
fn writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(format!(
        ".fsip-write-probe-{}",
        crate::store::admin::random_instance()
    ));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Storage details for `GET {admin}/status`.
pub async fn storage_status(st: &AdminState) -> fsip_admin::proto::StorageStatus {
    let store = st.cfg.store_dir.clone();
    let data = st.cfg.data_dir.clone();
    let (store_w, data_w) = tokio::task::spawn_blocking({
        let (store, data) = (store.clone(), data.clone());
        move || {
            (
                store.as_deref().map(writable),
                data.as_deref().map(writable),
            )
        }
    })
    .await
    .unwrap_or((None, None));
    let manifest = match crate::blob::BlobPath::parse(".well-known/fsip.json") {
        Some(p) => Some(st.read.get(&p).await.is_ok_and(|b| b.is_some())),
        None => None,
    };
    fsip_admin::proto::StorageStatus {
        kind: if store.is_some() { "dir" } else { "object" }.into(),
        store_dir: store.map(|p| p.display().to_string()),
        data_dir: data.map(|p| p.display().to_string()),
        store_writable: store_w,
        data_writable: data_w,
        manifest_served: manifest,
        last_publish: st.ctx.storage.last_publish(),
        errors: st.ctx.storage.errors(),
    }
}

/// `GET {admin}/stats`.
pub async fn stats(State(st): State<Admin>, parts: Parts) -> Response {
    let _c = auth!(st, parts, b"", Need::Any, "stats");
    match collect_stats(&st).await {
        Ok(s) => Json(s).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn collect_stats(st: &AdminState) -> R<Stats> {
    // Manifest hash → item from the current release lists.
    let live = load_live(st).await?;
    let mut owner: BTreeMap<String, String> = BTreeMap::new();
    if let (Some((_, m)), Some((_, snap))) = (&live.manifest, &live.snapshot) {
        let f = StoreFetcher::live(st.read.as_ref());
        let loc = ServerLocations::new(&st.ctx.settings.public_url, &m.endpoints_or_default());
        if let Ok(files) = fsip_delivery::tree::collect_all(&f, &loc, snap).await {
            for (name, r) in files.iter().filter(|(n, _)| n.starts_with("releases/")) {
                let Ok(b) = f
                    .fetch(
                        &loc.content("releases", &r.hash),
                        fsip_protocol::limits::DEFAULT_METADATA_LIMIT,
                    )
                    .await
                else {
                    continue;
                };
                let Ok(env) = fsip_protocol::Envelope::from_slice(&b) else {
                    continue;
                };
                let Ok(p) = env.payload_bytes() else { continue };
                let Ok(list) = serde_json::from_slice::<ReleaseList>(&p) else {
                    continue;
                };
                let _ = name;
                for t in list.releases.iter().flat_map(|r| r.targets.iter()) {
                    owner.insert(t.manifest.to_hex(), list.item.to_string());
                }
            }
        }
    }
    let mut out = Stats::default();
    for (k, n) in st.ctx.stores.admin.counters("dl:")? {
        let mut parts = k.splitn(3, ':').skip(1);
        let (Some(hex), Some(day)) = (parts.next(), parts.next()) else {
            continue;
        };
        let item = owner
            .get(hex)
            .cloned()
            .unwrap_or_else(|| "(older releases)".into());
        let e = out.items.entry(item).or_default();
        e.total += n;
        *e.days.entry(day.to_owned()).or_default() += n;
    }
    Ok(out)
}

fn view(sub: &str, set: &crate::store::EntitlementSet) -> R<EntitlementsView> {
    Ok(EntitlementsView {
        sub: sub.to_owned(),
        revision: set.revision,
        items: set
            .items
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<_, _>>()
            .map_err(ApiError::internal)?,
    })
}

fn check_sub(sub: &str) -> R<()> {
    (!sub.is_empty() && sub.len() <= 256 && !sub.chars().any(char::is_control))
        .then_some(())
        .ok_or_else(|| ApiError::InvalidRequest("sub".into()))
}

/// `GET {admin}/entitlements/{sub}`.
pub async fn entitlements(
    State(st): State<Admin>,
    Path(sub): Path<String>,
    parts: Parts,
) -> Response {
    let c = auth!(st, parts, b"", Need::Support, "entitlements.get");
    let r = check_sub(&sub)
        .and_then(|()| Ok(st.ctx.stores.entitlements.get(&sub)?))
        .and_then(|set| view(&sub, &set));
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            audit_fail(&st, &c, "entitlements.get", &sub, &e);
            e.into_response()
        }
    }
}

/// `PUT {admin}/entitlements/{sub}/{item}`.
pub async fn grant(
    State(st): State<Admin>,
    Path((sub, item)): Path<(String, String)>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let c = auth!(st, parts, body, Need::Support, "entitlements.grant");
    let target = format!("{sub} {item}");
    let r = (|| {
        check_sub(&sub)?;
        if !crate::ids::valid_item(&item) {
            return Err(ApiError::InvalidRequest("item".into()));
        }
        let req: GrantRequest = parse(&body)?;
        let e: Entitlement = serde_json::from_value(serde_json::json!({
            "item": item,
            "state": "active",
            "grant": req.grant,
            "source": req.source,
            "channels": (!req.channels.is_empty()).then_some(&req.channels),
            "valid_until": req.valid_until,
        }))
        .map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
        if e.grant.is_empty() || e.grant.iter().any(|g| !g.is_known() || g.as_str() == "run") {
            return Err(ApiError::InvalidRequest(
                "grant: view, download, stream".into(),
            ));
        }
        let rev = crate::entitlements::grant(&st.ctx, &sub, e)?;
        let set = st.ctx.stores.entitlements.get(&sub)?;
        Ok((view(&sub, &set)?, format!("Revision {rev}")))
    })();
    done(&st, &c, "entitlements.grant", &target, r)
}

/// `DELETE {admin}/entitlements/{sub}/{item}`.
pub async fn revoke(
    State(st): State<Admin>,
    Path((sub, item)): Path<(String, String)>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let c = auth!(st, parts, body, Need::Support, "entitlements.revoke");
    let target = format!("{sub} {item}");
    let r = (|| {
        check_sub(&sub)?;
        let req: RevokeRequest = if body.is_empty() {
            RevokeRequest {
                reason: "revoked".into(),
            }
        } else {
            parse(&body)?
        };
        let reason: fsip_protocol::EndedReason =
            serde_json::from_value(serde_json::Value::String(req.reason.clone()))
                .map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
        let rev = crate::entitlements::end(&st.ctx, &sub, &ItemId::new(&item), reason)?;
        let set = st.ctx.stores.entitlements.get(&sub)?;
        Ok((view(&sub, &set)?, format!("{}; Revision {rev}", req.reason)))
    })();
    done(&st, &c, "entitlements.revoke", &target, r)
}

fn opt_time(v: &Option<String>, what: &str) -> R<Option<fsip_protocol::UtcTime>> {
    v.as_deref()
        .map(|t| {
            t.parse()
                .map_err(|_| ApiError::InvalidRequest(format!("{what}: expected RFC 3339")))
        })
        .transpose()
}

/// `POST {admin}/redeem-codes` (spec §14, change 2027-01-J): batch with properties.
/// The codes appear only in this response; the server stores them as hashes.
pub async fn redeem_codes(State(st): State<Admin>, parts: Parts, body: Bytes) -> Response {
    let c = auth!(st, parts, body, Need::Support, "redeem.create");
    let r = (|| {
        let req: RedeemCodesRequest = parse(&body)?;
        let items = req.items();
        let spaces: Vec<String> = req
            .grants
            .as_ref()
            .map(|g| g.spaces.clone())
            .unwrap_or_default();
        if !(1..=1000).contains(&req.count)
            || (items.is_empty() && spaces.is_empty())
            || items.len() > 50
            || spaces.len() > 16
            || items.iter().any(|g| !crate::ids::valid_item(&g.item))
            || spaces
                .iter()
                .any(|s| !fsip_protocol::spaces::is_space_id(s))
        {
            return Err(ApiError::InvalidRequest(
                "count 1–1000, 1–50 valid items, at most 16 spaces".into(),
            ));
        }
        if !(1..=1_000_000).contains(&req.max_redemptions) {
            return Err(ApiError::InvalidRequest("max_redemptions 1–1000000".into()));
        }
        if req.holders.is_empty()
            || req
                .holders
                .iter()
                .any(|h| !matches!(h.as_str(), "account" | "device"))
        {
            return Err(ApiError::InvalidRequest("holders: account, device".into()));
        }
        if req.label.chars().count() > 80 || req.label.chars().any(char::is_control) {
            return Err(ApiError::InvalidRequest("label".into()));
        }
        if req.valid_for_days.is_some_and(|d| d == 0 || d > 36_500) {
            return Err(ApiError::InvalidRequest("valid_for_days 1–36500".into()));
        }
        let passphrase_hash = match req.passphrase.as_deref() {
            None | Some("") => None,
            Some(p) if p.chars().count() < 8 || p.len() > 512 => {
                return Err(ApiError::InvalidRequest(
                    "passphrase: 8–512 characters".into(),
                ));
            }
            Some(p) => Some(crate::entitlements::passphrase_hash(p)?),
        };
        let grants = items
            .iter()
            .map(|g| {
                serde_json::from_value(serde_json::json!({"item": g.item, "grant": g.grant}))
                    .map_err(|e| ApiError::InvalidRequest(e.to_string()))
            })
            .collect::<R<Vec<crate::store::CodeGrant>>>()?;
        let on_revoke = req
            .on_revoke
            .as_ref()
            .map(|o| {
                serde_json::from_value(serde_json::Value::String(o.clone()))
                    .map_err(|e| ApiError::InvalidRequest(e.to_string()))
            })
            .transpose()?;
        let batch = crate::store::CodeBatch {
            id: crate::ids::random_id("rb_"),
            label: req.label.clone(),
            created_at: st.ctx.now_utc(),
            items: grants,
            spaces,
            count: req.count,
            max_redemptions: req.max_redemptions,
            holders: req.holders.clone(),
            redeem_from: opt_time(&req.redeem_from, "redeem_from")?,
            redeem_until: opt_time(&req.redeem_until, "redeem_until")?,
            valid_until: opt_time(&req.valid_until, "valid_until")?,
            valid_for_days: req.valid_for_days,
            passphrase_hash,
            transferable: req.transferable,
            on_revoke,
            revoked_at: None,
        };
        let codes: Vec<String> = (0..req.count).map(|_| pairing::new_code()).collect();
        let hashes: Vec<String> = codes
            .iter()
            .map(|c| crate::store::code_hash(&pairing::normalize(c)))
            .collect();
        st.ctx.stores.redeem.add_batch(&batch, &hashes)?;
        let d = format!(
            "{} Codes ({}), je {}×, {}",
            req.count,
            batch.id,
            req.max_redemptions,
            items
                .iter()
                .map(|g| g.item.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        Ok((
            RedeemCodesResponse {
                codes,
                batch: batch.id,
            },
            d,
        ))
    })();
    done(&st, &c, "redeem.create", "", r)
}

fn batch_view(b: crate::store::BatchStats, now: fsip_protocol::UtcTime) -> RedeemBatchView {
    let x = b.batch;
    let state = if x.revoked_at.is_some() {
        "revoked"
    } else if x.redeem_from.is_some_and(|f| now < f) {
        "scheduled"
    } else if x.redeem_until.is_some_and(|u| now >= u) {
        "ended"
    } else {
        "active"
    };
    let t = |v: Option<fsip_protocol::UtcTime>| v.map(|v| v.to_string());
    RedeemBatchView {
        id: x.id,
        label: x.label,
        created_at: x.created_at.to_string(),
        items: x
            .items
            .into_iter()
            .map(|g| CodeItemGrant {
                item: g.item.to_string(),
                grant: g.grant.iter().map(ToString::to_string).collect(),
            })
            .collect(),
        spaces: x.spaces,
        count: x.count,
        max_redemptions: x.max_redemptions,
        holders: x.holders,
        redeem_from: t(x.redeem_from),
        redeem_until: t(x.redeem_until),
        valid_until: t(x.valid_until),
        valid_for_days: x.valid_for_days,
        passphrase: x.passphrase_hash.is_some(),
        transferable: x.transferable,
        state: state.into(),
        redemptions: b.redemptions,
        revoked_codes: b.revoked_codes,
        paused_codes: b.paused_codes,
    }
}

/// `GET {admin}/redeem-codes`: batches with counters, never the codes.
pub async fn redeem_batches(State(st): State<Admin>, parts: Parts) -> Response {
    let c = auth!(st, parts, b"", Need::Support, "redeem.list");
    let r = (|| {
        let now = st.ctx.now_utc();
        let batches = st
            .ctx
            .stores
            .redeem
            .batches()?
            .into_iter()
            .map(|b| batch_view(b, now))
            .collect();
        Ok(RedeemBatchList { batches })
    })();
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            audit_fail(&st, &c, "redeem.list", "", &e);
            e.into_response()
        }
    }
}

/// `POST {admin}/redeem-codes/{id}/revoke`: withdraw a batch or a single code;
/// with `end_rights` also end the entitlements granted with it.
pub async fn redeem_revoke(
    State(st): State<Admin>,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let c = auth!(st, parts, body, Need::Support, "redeem.revoke");
    let r = (|| {
        let req: RedeemRevokeRequest = if body.is_empty() {
            RedeemRevokeRequest::default()
        } else {
            parse(&body)?
        };
        let hash = req
            .code
            .as_deref()
            .map(|c| crate::store::code_hash(&pairing::normalize(c)));
        let stats = st
            .ctx
            .stores
            .redeem
            .batches()?
            .into_iter()
            .find(|b| b.batch.id == id)
            .ok_or(ApiError::NotFound)?;
        let holders = st
            .ctx
            .stores
            .redeem
            .revoke_codes(&id, hash.as_deref(), st.ctx.now_utc())?
            .ok_or(ApiError::NotFound)?;
        let mut ended = 0u32;
        if req.end_rights {
            for h in &holders {
                let set = st.ctx.stores.entitlements.get(h)?;
                for g in &stats.batch.items {
                    let from_code = set.items.iter().any(|e| {
                        e.item == g.item
                            && e.is_active()
                            && e.source == fsip_protocol::EntitlementSource::Redeem
                    });
                    if from_code {
                        crate::entitlements::end(
                            &st.ctx,
                            h,
                            &g.item,
                            fsip_protocol::EndedReason::Revoked,
                        )?;
                        ended += 1;
                    }
                }
            }
        }
        let d = format!(
            "{}{}; {} holders, {ended} entitlements ended",
            if hash.is_some() { "one code" } else { "batch" },
            if req.end_rights {
                " with entitlements"
            } else {
                ""
            },
            holders.len()
        );
        Ok((
            RedeemRevokeResponse {
                holders: u32::try_from(holders.len()).unwrap_or(u32::MAX),
                ended,
            },
            d,
        ))
    })();
    done(&st, &c, "redeem.revoke", &id, r)
}

/// `GET {admin}/reports`.
pub async fn reports(State(st): State<Admin>, parts: Parts) -> Response {
    let c = auth!(st, parts, b"", Need::Support, "reports.list");
    let r = (|| {
        let list = st.ctx.stores.reports.list(500)?;
        let reports = list
            .into_iter()
            .map(|(a, b)| {
                Ok(ReportView {
                    request: serde_json::to_value(a).map_err(ApiError::internal)?,
                    response: serde_json::to_value(b).map_err(ApiError::internal)?,
                })
            })
            .collect::<R<Vec<_>>>()?;
        Ok(ReportList { reports })
    })();
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            audit_fail(&st, &c, "reports.list", "", &e);
            e.into_response()
        }
    }
}

/// `POST {admin}/reports/{id}`.
pub async fn update_report(
    State(st): State<Admin>,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let c = auth!(st, parts, body, Need::Support, "reports.update");
    let r = (|| {
        let req: ReportUpdate = parse(&body)?;
        let status: fsip_protocol::ReportStatus =
            serde_json::from_value(serde_json::Value::String(req.status.clone()))
                .map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
        if !status.is_known() {
            return Err(ApiError::InvalidRequest("status".into()));
        }
        let resp = st
            .ctx
            .stores
            .reports
            .update(
                &id,
                status,
                req.decision
                    .as_deref()
                    .map(|d| LocalizedText::Plain(d.to_owned())),
                st.ctx.now_utc(),
            )?
            .ok_or(ApiError::NotFound)?;
        if let Some(action) = &req.action {
            let o = fsip_protocol::misc::ReportOutcome {
                action: action.clone(),
                ground: req.ground.clone(),
                reference: req.reference.clone(),
                automated_decision: Some(false),
            };
            if !matches!(action.as_str(), "no_action")
                && (req.ground.is_none()
                    || req.reference.as_deref().is_none_or(|r| r.trim().is_empty()))
            {
                return Err(ApiError::InvalidRequest(
                    "ground and reference are required".into(),
                ));
            }
            crate::store::docs::put_json(
                st.ctx.stores.docs.as_ref(),
                crate::reports::NS_OUTCOME,
                &id,
                &o,
            )?;
        }
        let v = ReportView {
            request: serde_json::Value::Null,
            response: serde_json::to_value(resp).map_err(ApiError::internal)?,
        };
        Ok((v, req.status))
    })();
    done(&st, &c, "reports.update", &id, r)
}

/// `PUT {admin}/offers/{id}`: offer with a gross price (spec §8), for `commerce`.
pub async fn put_offer(
    State(st): State<Admin>,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let c = auth!(st, parts, body, Need::Owner, "offers.put");
    let r = (|| {
        let req: OfferPut = parse(&body)?;
        let offer: fsip_protocol::Offer = serde_json::from_value(req.offer)
            .map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
        if offer.id != id {
            return Err(ApiError::InvalidRequest(
                "offer.id does not match the URL".into(),
            ));
        }
        offer
            .validate_structure()
            .map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
        if let Some(m) = &offer.markets {
            if m.iter().any(|x| !fsip_protocol::markets::is_valid_entry(x)) {
                return Err(ApiError::InvalidRequest("markets".into()));
            }
        }
        let grants = req
            .grants
            .iter()
            .map(|g| {
                serde_json::from_value(serde_json::Value::String(g.clone()))
                    .map_err(|e| ApiError::InvalidRequest(e.to_string()))
            })
            .collect::<R<Vec<fsip_protocol::Grant>>>()?;
        let d = format!("{} {}", offer.price.amount, offer.price.currency);
        if req.bundle.len() > 100 {
            return Err(ApiError::InvalidRequest("bundle: at most 100 items".into()));
        }
        let mut bundle = Vec::new();
        for i in &req.bundle {
            let ok = !i.is_empty()
                && i.len() <= 128
                && i.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
            if !ok {
                return Err(ApiError::InvalidRequest(format!("bundle: {i}")));
            }
            let id = fsip_protocol::ItemId::new(i);
            if !bundle.contains(&id) {
                bundle.push(id);
            }
        }
        st.ctx.stores.offers.put(OfferRecord {
            offer,
            tax_rate: req.tax_rate,
            grants,
            item_kind: req.item_kind,
            edition: req.edition,
            bundle,
        })?;
        Ok((serde_json::json!({"id": id}), d))
    })();
    done(&st, &c, "offers.put", &id, r)
}

/// `POST {admin}/markets/acknowledge`: confirmation for a high-risk country
/// (change 2027-01-I). Only `owner`; name, country and profile version go into the
/// audit log. No assessment of whether a delivery is allowed.
pub async fn acknowledge_market(State(st): State<Admin>, parts: Parts, body: Bytes) -> Response {
    let c = auth!(st, parts, body, Need::Owner, "markets.acknowledge");
    let r = (|| {
        let req: MarketAcknowledge = parse(&body)?;
        let code = req.code.trim().to_ascii_uppercase();
        if !fsip_protocol::markets::is_country(&code) {
            return Err(ApiError::InvalidRequest("code".into()));
        }
        if !valid_name(req.name.trim()) {
            return Err(ApiError::InvalidRequest("name".into()));
        }
        if req.action != "unlock" && req.action != "lock" {
            return Err(ApiError::InvalidRequest("action".into()));
        }
        let at = super::rfc3339(st.ctx.now());
        let detail = format!(
            "{} {code}, confirmed by {} (profile {}), sanctions notice shown",
            req.action,
            req.name.trim(),
            req.profile_version.as_deref().unwrap_or("–")
        );
        Ok((MarketAcknowledged { code, at }, detail))
    })();
    let target = parse::<MarketAcknowledge>(&body)
        .map(|r| r.code.to_ascii_uppercase())
        .unwrap_or_default();
    done(&st, &c, "markets.acknowledge", &target, r)
}
