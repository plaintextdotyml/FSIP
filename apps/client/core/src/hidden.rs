//! Non-public trees in the client: area for signed-in users (`realms@1`, `members`),
//! access areas (`spaces@1`) and per-device rights (`device@1`).
//!
//! * **`members`** (spec §4 steps 5–7): pointer from the verified timestamp, otherwise from
//!   `{me}/realm-pointer` (role `timestamp`); root with `realm: members` (role
//!   `snapshot`), files as in the public tree (role `targets`). Fetched under
//!   `{realms}/members/` with token and DPoP (mode `token`) or with `fsip_grant`
//!   (mode `grant`). File list and high-water marks are stored encrypted in the account scope,
//!   verified files in the encrypted account cache; signing out deletes both.
//! * **Access areas:** open the link file (Argon2id with limits, only "Link or
//!   passphrase invalid"), pointer (role `timestamp`), unseal the sealed root and
//!   verify it like a snapshot (`space` matching), unseal files and verify them like `targets`.
//!   Keys and file list are stored encrypted in the device data
//!   (`hidden_sealed`, own data key in the key store). Areas obtained via an account
//!   disappear on sign-out and at the end of the right.
//! * **Device rights:** the device key is only created at the first "only on this
//!   device" redemption; proof without a token only to `{device}`; transfer to an account with a
//!   signed statement; "Delete device access" deletes keys and rights.

use std::collections::{BTreeMap, BTreeSet};

use fsip_auth::dpop::DpopKey;
use fsip_auth::http::{HttpRequest, HttpResponse};
use fsip_auth::store::keys as secret_keys;
use fsip_delivery::{Fetcher, ServerLocations};
use fsip_protocol::spaces::{EpochKey, MEMBERS, SpacePointer};
use fsip_protocol::{
    CatalogPart, Cnf, EntitlementsHead, EntitlementsItems, FileMap, FileRef, ItemId, PayloadKind,
    ServerId, Sha256Hash,
};
use fsip_trust::{EntitlementBinding, SnapshotScope};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::core::ClientCore;
use crate::error::{ClientError, Result};
use crate::net::Transport;
use crate::scope::CacheScope;
use crate::servers::ServerRecord;
use crate::sync::{ServerCtx, dir_and_kind};

/// File list of a non-public tree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeTree {
    /// Logical name → plaintext reference.
    pub files: FileMap,
    /// Logical name or object (`assets/<hex>`, `manifests/<hex>`) → sealed piece.
    #[serde(default)]
    pub sealed: BTreeMap<String, Sha256Hash>,
    /// Root version (never lower).
    pub version: u64,
    /// Highest version per name (never lower).
    #[serde(default)]
    pub file_versions: BTreeMap<String, u64>,
    /// Last verified (Unix seconds).
    pub synced_at: i64,
}

/// Access to an access area.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceAccess {
    /// Area ID.
    pub id: String,
    /// Title from `catalog/0` (sealed, verified).
    pub title: String,
    /// `link`, `account` or `device`.
    pub source: String,
    /// With `account`: account scope (hash) that owns the access.
    pub owner: Option<String>,
    /// Area keys per epoch.
    pub keys: Vec<EpochKey>,
    /// File list.
    pub tree: Option<ScopeTree>,
    /// Target after unlocking.
    pub open_item: Option<String>,
    /// Note from the link.
    pub not_after: Option<fsip_protocol::UtcTime>,
    /// Unlocked (Unix seconds).
    pub unlocked_at: i64,
}

/// Rights of this device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRights {
    /// Thumbprint of the device key.
    pub jkt: String,
    /// Verified head.
    pub head: Option<EntitlementsHead>,
    /// List.
    pub items: Option<EntitlementsItems>,
}

/// Device data of a server (encrypted in `hidden_sealed`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiddenVault {
    /// Access areas.
    #[serde(default)]
    pub spaces: Vec<SpaceAccess>,
    /// Device rights.
    pub device: Option<DeviceRights>,
}

/// Result of unlocking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnlockOutcome {
    /// Area.
    pub space: String,
    /// Title.
    pub title: String,
    /// Number of items.
    pub items: usize,
    /// Product page to open.
    pub open_item: Option<String>,
}

/// Section of the store view with non-public content.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HiddenSection {
    /// `members` or `space`.
    pub kind: String,
    /// Area ID (only for `space`).
    pub id: Option<String>,
    /// Title of the area (server text) or empty for `members`.
    pub title: String,
    /// Entries.
    pub entries: Vec<fsip_protocol::EntrySummary>,
}

/// Device rights for the UI.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DeviceView {
    /// The store knows `device@1`.
    pub supported: bool,
    /// Active rights on this device.
    pub items: Vec<String>,
    /// Whether they are transferable is unknown; the server decides.
    pub count: usize,
}

const HIDDEN_NAME: &str = "hidden";
const DEVICE_SCOPE: &str = "geraet";
const MAX_TARGET: usize = fsip_protocol::limits::MAX_MANIFEST_BYTES;

fn sealed_scope() -> CacheScope {
    // Own cache for unsealed files (deleted on sign-out as well; harmless).
    CacheScope::account("\u{0}bereiche").unwrap_or_else(CacheScope::public)
}

fn space_key_ring(keys: &[EpochKey]) -> impl Fn(u32) -> Option<fsip_trust::spaces::SpaceKey> + '_ {
    move |e| fsip_trust::spaces::key_of(keys, e)
}

impl<T: Transport> ClientCore<T> {
    // ------------------------------------------------------------------
    // Device data (encrypted, survives sign-out)
    // ------------------------------------------------------------------

    fn device_dek(&self, id: &ServerId, create: bool) -> Result<Option<crate::vault::Dek>> {
        if !self.os.secrets.persistent() {
            return Ok(None);
        }
        let name = secret_keys::device_dek(&id.to_string());
        if let Some(v) = self.os.secrets.get(&name)? {
            return crate::vault::dek_from_text(&v).map(Some);
        }
        if !create {
            return Ok(None);
        }
        let k = crate::vault::new_dek();
        self.os.secrets.set(&name, &crate::vault::dek_to_text(&k))?;
        Ok(Some(k))
    }

    /// Device data of a server.
    pub(crate) fn hidden(&self, rec: &ServerRecord) -> HiddenVault {
        let id = rec.server_id;
        if let Some(sealed) = &rec.hidden_sealed {
            if let Ok(Some(k)) = self.device_dek(&id, false) {
                let a = crate::vault::aad(&id.to_string(), DEVICE_SCOPE, HIDDEN_NAME);
                if let Ok(plain) = crate::vault::open(&k, &a, sealed) {
                    if let Ok(v) = serde_json::from_slice(&plain) {
                        return v;
                    }
                }
            }
        }
        self.volatile.hidden(&id).unwrap_or_default()
    }

    /// Store device data (encrypted; without a key store only in memory).
    pub(crate) fn save_hidden(&self, id: &ServerId, v: &HiddenVault) -> Result<()> {
        let rec = self.record(id)?;
        let empty = *v == HiddenVault::default();
        let sealed = match self.device_dek(id, !empty)? {
            Some(k) if !empty => {
                let json = Zeroizing::new(serde_json::to_vec(v)?);
                let a = crate::vault::aad(&id.to_string(), DEVICE_SCOPE, HIDDEN_NAME);
                self.volatile.set_hidden(id, None);
                Some(crate::vault::seal(&k, &a, &json)?)
            }
            _ => {
                self.volatile.set_hidden(id, (!empty).then(|| v.clone()));
                None
            }
        };
        self.save_record_hidden(&rec, sealed)
    }

    /// Deletes all device data of a server (remove store, "Delete device access").
    pub(crate) fn wipe_hidden(&self, id: &ServerId, keep_links: bool) -> Result<()> {
        let rec = self.record(id)?;
        let mut v = self.hidden(&rec);
        v.device = None;
        if keep_links {
            v.spaces.retain(|s| s.source == "link");
        } else {
            v.spaces.clear();
        }
        self.save_hidden(id, &v)?;
        if !keep_links {
            let sid = id.to_string();
            let _ = self.os.secrets.delete(&secret_keys::device_dek(&sid));
            let _ = self.os.secrets.delete(&secret_keys::device(&sid));
        }
        Ok(())
    }

    /// On sign-out: delete areas obtained via the account (client guide §2.13).
    pub(crate) fn drop_account_spaces(&self, id: &ServerId) -> Result<()> {
        let rec = self.record(id)?;
        let mut v = self.hidden(&rec);
        let before = v.spaces.len();
        v.spaces.retain(|s| s.source != "account");
        if v.spaces.len() != before {
            self.save_hidden(id, &v)?;
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Fetching and verifying non-public files
    // ------------------------------------------------------------------

    fn realm_url(rec: &ServerRecord, dir: &str, hash: &Sha256Hash, json: bool) -> String {
        let loc = ServerLocations::new(&rec.origin, &rec.manifest.endpoints_or_default());
        let base = rec.manifest.endpoints_or_default();
        let realms = base.realms_base().to_owned();
        let root = if realms.starts_with("https://") || realms.starts_with("http://") {
            realms
        } else {
            format!("{}{}", loc_origin(&loc), realms)
        };
        let ext = if json { ".json" } else { "" };
        format!(
            "{}/{MEMBERS}/{dir}/{}{ext}",
            root.trim_end_matches('/'),
            hash.to_hex()
        )
    }

    /// File from `{realms}/members/` (mode `token` or `grant`).
    pub(crate) async fn realm_fetch(&self, rec: &ServerRecord, url: String) -> Result<Vec<u8>> {
        if rec.manifest.realm_delivery() == "grant" {
            let query = self.realm_grant(rec).await?;
            let full = format!("{url}?{query}");
            self.policy.check_transport(&full)?;
            self.policy.check_reference(rec.zone, &full)?;
            let resp = self
                .transport
                .request(rec.zone, HttpRequest::get(full))
                .await?;
            if resp.status == 401 || resp.status == 403 {
                // Token expired: fetch a new one once (spec §7, server guide §8).
                self.volatile.set_grant(&rec.server_id, None);
                let query = self.realm_grant(rec).await?;
                let resp = self
                    .transport
                    .request(rec.zone, HttpRequest::get(format!("{url}?{query}")))
                    .await?;
                return status_body(resp, &url);
            }
            return status_body(resp, &url);
        }
        let resp = self.auth_send(rec, "GET", url.clone(), None, None).await?;
        status_body(resp, &url)
    }

    async fn realm_grant(&self, rec: &ServerRecord) -> Result<String> {
        if let Some(q) = self.volatile.grant(&rec.server_id, self.now()) {
            return Ok(q);
        }
        let resp = self.me_request(rec, "POST", "realm-grant").await?;
        let body = status_body(resp, "realm-grant")?;
        let g: fsip_protocol::spaces::RealmGrant =
            serde_json::from_slice(&body).map_err(|e| ClientError::Protocol(e.into()))?;
        g.validate()?;
        self.volatile
            .set_grant(&rec.server_id, Some((g.query.clone(), g.expires_at.unix())));
        Ok(g.query)
    }

    /// Syncs the `members` area (signed in only, only with profile `realms`).
    pub async fn sync_members(&self, id: &ServerId) -> Result<bool> {
        let rec = self.record(id)?;
        if !rec.manifest.has_profile("realms")
            || !matches!(rec.account.state, Some(fsip_auth::SessionState::SignedIn))
            || rec.account.sub.is_none()
        {
            return Ok(false);
        }
        let mut v = self.verifier(&rec)?;
        let now = v.now().now;
        // Pointer: verified timestamp, otherwise `{me}/realm-pointer`. Other area IDs in the
        // timestamp are ignored (reserved).
        let pointer: FileRef = match rec.timestamp.as_ref().and_then(|t| t.members_pointer()) {
            Some(p) => *p,
            None => {
                let resp = self.me_request(&rec, "GET", "realm-pointer").await?;
                if resp.status == 404 {
                    return Ok(false);
                }
                let body = status_body(resp, "realm-pointer")?;
                fsip_trust::verify_realm_pointer(v.root(), &body, now)?.snapshot
            }
        };
        let prev = rec.account.members.clone().unwrap_or_default();
        if prev.version == pointer.version && !prev.files.is_empty() {
            return Ok(true);
        }
        let url = Self::realm_url(&rec, "snapshot", &pointer.hash, true);
        let bytes = self.realm_fetch(&rec, url).await?;
        let snap = fsip_trust::verify_scoped_snapshot(
            v.root(),
            &bytes,
            &pointer,
            &SnapshotScope::Realm(MEMBERS.into()),
            (prev.version > 0).then_some(prev.version),
            now,
        )?;
        let files = snap
            .files
            .clone()
            .ok_or_else(|| ClientError::Unsupported("members: tree snapshots".into()))?;
        let mut rec = self.record(id)?;
        let mut tree = prev;
        // Forget removed files, keep high-water marks (server guide §7.16).
        tree.files = files;
        tree.version = snap.version;
        tree.synced_at = self.now();
        rec.account.members = Some(tree);
        self.save_record(&rec)?;
        Ok(true)
    }

    /// Verifies a file of a non-public tree like `targets` (hash, signature,
    /// version not lower).
    fn verify_hidden<V: DeserializeOwned>(
        root: &fsip_trust::TrustedRoot,
        tree: &mut ScopeTree,
        name: &str,
        bytes: &[u8],
        kind: PayloadKind,
    ) -> Result<V> {
        let fref = *tree
            .files
            .get(name)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let prev = tree.file_versions.get(name).copied();
        let v: V = fsip_trust::verify_target(root, bytes, kind, &fref, prev)?;
        tree.file_versions.insert(name.to_owned(), fref.version);
        Ok(v)
    }

    /// Fallback for [`ServerCtx::target_once`]: files from `members` and from
    /// access areas. `None` if no non-public tree knows the name.
    pub(crate) async fn hidden_target<V, F>(
        &self,
        ctx: &mut ServerCtx<F>,
        name: &str,
    ) -> Result<Option<V>>
    where
        V: DeserializeOwned + Serialize,
        F: Fetcher,
    {
        self.hidden_target_in(ctx, None, name).await
    }

    /// Like [`Self::hidden_target`], but only in one tree (`members` or area ID).
    /// Needed for names every tree has (`catalog/0`, `strings/…`, `search-index`).
    pub(crate) async fn hidden_target_in<V, F>(
        &self,
        ctx: &mut ServerCtx<F>,
        only: Option<&str>,
        name: &str,
    ) -> Result<Option<V>>
    where
        V: DeserializeOwned + Serialize,
        F: Fetcher,
    {
        let Some((dir, kind)) = dir_and_kind(name) else {
            return Ok(None);
        };
        let id = ctx.rec.server_id;
        // 1. members (account scope).
        let rec = self.record(&id)?;
        let members_ok = only.is_none_or(|o| o == MEMBERS);
        if let (true, Some(mut tree), Some(scope)) = (
            members_ok,
            rec.account.members.clone(),
            Self::account_scope(&rec),
        ) {
            if let Some(fref) = tree.files.get(name).copied() {
                let hash = fref.hash.to_string();
                if let Some(v) = self.account_cached(&id, &scope, &format!("m:{name}"), &hash)? {
                    return Ok(Some(v));
                }
                let url = Self::realm_url(&rec, dir, &fref.hash, true);
                let bytes = self.realm_fetch(&rec, url).await?;
                let v: V = Self::verify_hidden(ctx.v.root(), &mut tree, name, &bytes, kind)?;
                self.put_account_cache(&id, &scope, &format!("m:{name}"), &hash, &v)?;
                let mut rec = self.record(&id)?;
                rec.account.members = Some(tree);
                self.save_record(&rec)?;
                return Ok(Some(v));
            }
        }
        // 2. Access areas.
        let mut vault = self.hidden(&rec);
        for i in 0..vault.spaces.len() {
            let sp = &vault.spaces[i];
            if only.is_some_and(|o| o != sp.id) {
                continue;
            }
            let Some(tree) = &sp.tree else { continue };
            let (Some(fref), Some(sealed)) = (
                tree.files.get(name).copied(),
                tree.sealed.get(name).copied(),
            ) else {
                continue;
            };
            let hash = fref.hash.to_string();
            let scope = sealed_scope();
            if let Some(v) =
                self.account_cached(&id, &scope, &format!("{}:{name}", sp.id), &hash)?
            {
                return Ok(Some(v));
            }
            let plain = self.fetch_sealed(ctx, &sp.id, &sp.keys, &sealed).await?;
            let mut tree = tree.clone();
            let v: V = Self::verify_hidden(ctx.v.root(), &mut tree, name, &plain, kind)?;
            self.put_account_cache(&id, &scope, &format!("{}:{name}", sp.id), &hash, &v)?;
            vault.spaces[i].tree = Some(tree);
            self.save_hidden(&id, &vault)?;
            return Ok(Some(v));
        }
        Ok(None)
    }

    async fn fetch_sealed<F: Fetcher>(
        &self,
        ctx: &ServerCtx<F>,
        space: &str,
        keys: &[EpochKey],
        sealed: &Sha256Hash,
    ) -> Result<Vec<u8>> {
        let url = format!("{}/sealed/{}", ctx.loc.public, sealed.to_hex());
        let bytes = ctx.fetcher.fetch(&url, MAX_TARGET + 64).await?;
        if !sealed.matches(&bytes) {
            return Err(fsip_delivery::DeliveryError::HashMismatch {
                what: "sealed",
                expected: *sealed,
                actual: Sha256Hash::of(&bytes),
            }
            .into());
        }
        let ring = space_key_ring(keys);
        Ok(fsip_trust::spaces::open(
            &ring,
            &ctx.rec.server_id,
            space,
            &bytes,
        )?)
    }

    /// Objects (manifests, images) by hash: public, otherwise from an access area
    /// or from `members`.
    pub(crate) async fn fetch_object<F: Fetcher>(
        &self,
        ctx: &ServerCtx<F>,
        dir: &str,
        hash: &Sha256Hash,
        max: usize,
    ) -> Result<Vec<u8>> {
        let key = format!("{dir}/{}", hash.to_hex());
        let vault = self.hidden(&ctx.rec);
        for sp in &vault.spaces {
            if let Some(sealed) = sp.tree.as_ref().and_then(|t| t.sealed.get(&key)) {
                let plain = self.fetch_sealed(ctx, &sp.id, &sp.keys, sealed).await?;
                return check_hash(plain, hash);
            }
        }
        let json = dir == "manifests";
        let url = if json {
            ctx.loc.content(dir, hash)
        } else {
            format!("{}/{dir}/{}", ctx.loc.public, hash.to_hex())
        };
        match ctx.fetcher.fetch(&url, max).await {
            Ok(b) => check_hash(b, hash),
            Err(fsip_delivery::FetchError::NotFound(u)) => {
                let rec = self.record(&ctx.rec.server_id)?;
                if rec.account.members.is_some() {
                    let b = self
                        .realm_fetch(&rec, Self::realm_url(&rec, dir, hash, json))
                        .await?;
                    return check_hash(b, hash);
                }
                Err(fsip_delivery::FetchError::NotFound(u).into())
            }
            Err(e) => Err(e.into()),
        }
    }

    // ------------------------------------------------------------------
    // Access areas
    // ------------------------------------------------------------------

    /// Unlocks an area with a link secret (static tier). Argon2id runs
    /// outside the async runtime; errors only say "Link or passphrase invalid".
    pub async fn space_unlock_link(
        &self,
        id: &ServerId,
        secret: Zeroizing<[u8; 32]>,
        passphrase: Option<Zeroizing<String>>,
    ) -> Result<UnlockOutcome> {
        let rec = self.record(id)?;
        let ctx = self.ctx(id)?;
        let locator = fsip_trust::spaces::link_locator(&secret, &rec.server_id);
        let url = format!("{}/links/{locator}.json", ctx.loc.public);
        let bytes = match ctx
            .fetcher
            .fetch(&url, fsip_protocol::spaces::MAX_LINK_FILE_BYTES)
            .await
        {
            Ok(b) => b,
            Err(fsip_delivery::FetchError::NotFound(_)) => return Err(redeem_err("link_invalid")),
            Err(e) => return Err(e.into()),
        };
        let file: fsip_protocol::spaces::LinkFile =
            serde_json::from_slice(&bytes).map_err(|_| redeem_err("link_invalid"))?;
        if let Some(k) = &file.kdf {
            // Limits before every computation (spec §6.11).
            k.validate().map_err(|_| redeem_err("link_invalid"))?;
        }
        let sid = rec.server_id;
        let payload = tokio::task::spawn_blocking(move || {
            fsip_trust::spaces::open_link(
                &secret,
                &sid,
                &file,
                passphrase.as_ref().map(|p| p.as_str()),
            )
        })
        .await
        .map_err(|e| ClientError::State(e.to_string()))?
        .map_err(|e| match e {
            fsip_trust::TrustError::PassphraseRequired => redeem_err("passphrase_required"),
            _ => redeem_err("link_invalid"),
        })?;
        let mut v = self.verifier(&rec)?;
        let now = v.now().now;
        if payload.not_after.is_some_and(|t| now > t) {
            return Err(redeem_err("code_expired"));
        }
        let mut vault = self.hidden(&rec);
        let entry = SpaceAccess {
            id: payload.space.clone(),
            title: String::new(),
            source: "link".into(),
            owner: None,
            keys: payload.keys.clone(),
            tree: vault
                .spaces
                .iter()
                .find(|s| s.id == payload.space)
                .and_then(|s| s.tree.clone()),
            open_item: payload
                .open
                .as_ref()
                .and_then(|o| o.item.as_ref())
                .map(ToString::to_string),
            not_after: payload.not_after,
            unlocked_at: self.now(),
        };
        vault.spaces.retain(|s| s.id != payload.space);
        vault.spaces.push(entry);
        self.save_hidden(id, &vault)?;
        self.sync_space(id, &payload.space).await
    }

    /// Syncs an access area: pointer (anonymous), sealed root, catalog head.
    pub async fn sync_space(&self, id: &ServerId, space: &str) -> Result<UnlockOutcome> {
        let mut ctx = self.ctx(id)?;
        let mut vault = self.hidden(&ctx.rec);
        let i = vault
            .spaces
            .iter()
            .position(|s| s.id == space)
            .ok_or_else(|| ClientError::NotFound(space.to_owned()))?;
        let url = format!("{}/spaces/{space}/pointer.json", ctx.loc.public);
        let bytes = ctx.fetcher.fetch(&url, 64 * 1024).await?;
        let now = ctx.v.now().now;
        let prev = vault.spaces[i].tree.clone().unwrap_or_default();
        let ptr: SpacePointer = fsip_trust::verify_space_pointer(
            ctx.v.root(),
            &bytes,
            space,
            (prev.version > 0).then_some(prev.version),
            now,
        )?;
        if fsip_trust::spaces::key_of(&vault.spaces[i].keys, ptr.epoch).is_none() {
            // New epoch without keys: fetch again via a right, otherwise access ends
            // for new files (the operator rotated).
            if vault.spaces[i].source != "link" {
                self.refresh_space_keys(id, space).await?;
                vault = self.hidden(&self.record(id)?);
            }
            if fsip_trust::spaces::key_of(&vault.spaces[i].keys, ptr.epoch).is_none() {
                return Err(redeem_err("code_expired"));
            }
        }
        let keys = vault.spaces[i].keys.clone();
        let plain_root = self
            .fetch_sealed(&ctx, space, &keys, &ptr.snapshot.sealed)
            .await?;
        let snap = fsip_trust::verify_scoped_snapshot(
            ctx.v.root(),
            &plain_root,
            &ptr.snapshot.plain(),
            &SnapshotScope::Space(space.to_owned()),
            (prev.version > 0).then_some(prev.version),
            now,
        )?;
        let mut tree = prev;
        tree.files = snap.files.clone().unwrap_or_default();
        tree.sealed = snap.sealed.clone().unwrap_or_default();
        tree.version = snap.version;
        tree.synced_at = self.now();
        vault.spaces[i].tree = Some(tree);
        self.save_hidden(id, &vault)?;
        let head: Option<CatalogPart> = self
            .hidden_target_in(&mut ctx, Some(space), "catalog/0")
            .await?;
        let mut vault = self.hidden(&self.record(id)?);
        let l = crate::text::Localizer::new(&self.languages());
        let title = head
            .as_ref()
            .and_then(|h| h.title.as_ref())
            .map(|t| fsip_protocol::user_text::sanitize_line(&l.text(t), 80))
            .unwrap_or_default();
        let items = head.and_then(|h| h.entries).map(|e| e.len()).unwrap_or(0);
        let open_item = if let Some(s) = vault.spaces.iter_mut().find(|s| s.id == space) {
            s.title = title.clone();
            s.open_item.clone()
        } else {
            None
        };
        self.save_hidden(id, &vault)?;
        self.finish(&mut ctx)?;
        Ok(UnlockOutcome {
            space: space.to_owned(),
            title,
            items,
            open_item,
        })
    }

    /// Sync all access areas (after the public sync; errors per area
    /// leave the others untouched).
    pub(crate) async fn sync_spaces(&self, id: &ServerId) {
        let Ok(rec) = self.record(id) else { return };
        let ids: Vec<String> = self
            .hidden(&rec)
            .spaces
            .iter()
            .map(|s| s.id.clone())
            .collect();
        for s in ids {
            let _ = Box::pin(self.sync_space(id, &s)).await;
        }
    }

    /// Area keys via a right (`{me}` or `{device}/space-keys`).
    pub(crate) async fn refresh_space_keys(&self, id: &ServerId, space: &str) -> Result<()> {
        let rec = self.record(id)?;
        let mut vault = self.hidden(&rec);
        let Some(i) = vault.spaces.iter().position(|s| s.id == space) else {
            return Ok(());
        };
        let source = vault.spaces[i].source.clone();
        let v = self.verifier(&rec)?;
        let (body, binding) = if source == "device" {
            let r = self
                .device_send(&rec, "GET", &format!("space-keys/{space}"), None, None)
                .await?;
            (r, self.device_binding(&rec)?)
        } else {
            let r = self
                .me_request(&rec, "GET", &format!("space-keys/{space}"))
                .await?;
            let s = self.take_binding(&rec).await?;
            (r, s)
        };
        if body.status == 403 || body.status == 404 {
            vault.spaces.remove(i);
            return self.save_hidden(id, &vault);
        }
        let body = status_body(body, "space-keys")?;
        let file = fsip_trust::verify_space_keys(v.root(), &body, space, &binding)?;
        vault.spaces[i].keys = file.keys;
        self.save_hidden(id, &vault)
    }

    /// Adopts `spaces` from a verified list (account or device): create new areas
    /// and fetch keys, delete ended ones (spec §6.13).
    pub(crate) async fn apply_space_rights(
        &self,
        id: &ServerId,
        source: &str,
        list: &EntitlementsItems,
    ) -> Result<()> {
        let rec = self.record(id)?;
        let mut vault = self.hidden(&rec);
        let active: BTreeSet<String> = list
            .spaces
            .iter()
            .filter(|s| s.is_active() && fsip_protocol::spaces::is_space_id(&s.space))
            .map(|s| s.space.clone())
            .collect();
        let owner = Self::account_scope(&rec).map(|s| s.as_str().to_owned());
        let before = vault.spaces.len();
        vault
            .spaces
            .retain(|s| s.source != source || active.contains(&s.id));
        let mut new = Vec::new();
        for s in &active {
            if !vault.spaces.iter().any(|x| &x.id == s) {
                vault.spaces.push(SpaceAccess {
                    id: s.clone(),
                    title: String::new(),
                    source: source.into(),
                    owner: if source == "account" {
                        owner.clone()
                    } else {
                        None
                    },
                    keys: Vec::new(),
                    tree: None,
                    open_item: None,
                    not_after: None,
                    unlocked_at: self.now(),
                });
                new.push(s.clone());
            }
        }
        if vault.spaces.len() != before || !new.is_empty() {
            self.save_hidden(id, &vault)?;
        }
        for s in new {
            if Box::pin(self.refresh_space_keys(id, &s)).await.is_ok() {
                let _ = Box::pin(self.sync_space(id, &s)).await;
            }
        }
        Ok(())
    }

    /// Sections of the store view with non-public content.
    pub async fn hidden_sections(&self, id: &ServerId) -> Vec<HiddenSection> {
        let mut out = Vec::new();
        let Ok(mut ctx) = self.ctx(id) else {
            return out;
        };
        if ctx
            .rec
            .account
            .members
            .as_ref()
            .is_some_and(|m| m.files.contains_key("catalog/0"))
        {
            if let Ok(Some(c)) = self
                .hidden_target_in::<CatalogPart, _>(&mut ctx, Some(MEMBERS), "catalog/0")
                .await
            {
                out.push(HiddenSection {
                    kind: "members".into(),
                    id: None,
                    title: String::new(),
                    entries: c.entries.unwrap_or_default(),
                });
            }
        }
        let vault = self.hidden(&ctx.rec);
        for sp in vault.spaces {
            let Some(tree) = &sp.tree else { continue };
            let Some(fref) = tree.files.get("catalog/0").copied() else {
                continue;
            };
            let cached: Option<CatalogPart> = self
                .account_cached(
                    id,
                    &sealed_scope(),
                    &format!("{}:catalog/0", sp.id),
                    &fref.hash.to_string(),
                )
                .ok()
                .flatten();
            let c = match cached {
                Some(c) => Some(c),
                None => self
                    .hidden_target_in::<CatalogPart, _>(&mut ctx, Some(&sp.id), "catalog/0")
                    .await
                    .ok()
                    .flatten(),
            };
            if let Some(c) = c {
                out.push(HiddenSection {
                    kind: "space".into(),
                    id: Some(sp.id.clone()),
                    title: sp.title.clone(),
                    entries: c.entries.unwrap_or_default(),
                });
            }
        }
        let _ = self.finish(&mut ctx);
        out
    }

    /// Inline keys of a manifest from an access area (`spaces@1` spec §6.9): only
    /// if the manifest really comes from a sealed area.
    pub(crate) fn inline_keys_for(
        &self,
        rec: &ServerRecord,
        manifest: &fsip_protocol::ReleaseManifest,
    ) -> Option<fsip_delivery::ContentKeyring> {
        let keys = manifest.keys.as_ref()?;
        // Only for content of an access area this device has opened; public
        // manifests with keys are already rejected by the tool.
        let name = format!("items/{}", manifest.item);
        let vault = self.hidden(rec);
        if !vault
            .spaces
            .iter()
            .any(|s| s.tree.as_ref().is_some_and(|t| t.files.contains_key(&name)))
        {
            return None;
        }
        let mut ring = fsip_delivery::ContentKeyring::new();
        for k in keys {
            if let Ok(ck) = fsip_delivery::ContentKey::from_base64(&k.key) {
                ring.insert(k.key_id.clone(), ck);
            }
        }
        Some(ring)
    }

    // ------------------------------------------------------------------
    // Device rights (device@1)
    // ------------------------------------------------------------------

    fn device_key(&self, rec: &ServerRecord, create: bool) -> Result<Option<DpopKey>> {
        let name = secret_keys::device(&rec.server_id.to_string());
        if let Some(v) = self.os.secrets.get(&name)? {
            return Ok(Some(DpopKey::from_secret_b64(&v)?));
        }
        if !create {
            return Ok(None);
        }
        if self.policy.servers.device_rights_denied() {
            return Err(ClientError::Blocked(
                "device rights are turned off by your organization".into(),
            ));
        }
        let k = DpopKey::generate();
        self.os.secrets.set(&name, &k.to_secret_b64())?;
        Ok(Some(k))
    }

    fn device_url(rec: &ServerRecord, rel: &str) -> String {
        let ep = rec.manifest.endpoints_or_default();
        let base = ep.device_base();
        let root = if base.starts_with("https://") || base.starts_with("http://") {
            base.to_owned()
        } else {
            format!("{}{base}", rec.origin.trim_end_matches('/'))
        };
        if rel.is_empty() {
            root
        } else {
            format!("{}/{rel}", root.trim_end_matches('/'))
        }
    }

    /// Request to `{device}` with device proof (without a token); fetches the nonce on 401.
    pub(crate) async fn device_send(
        &self,
        rec: &ServerRecord,
        method: &'static str,
        rel: &str,
        json: Option<Vec<u8>>,
        idem: Option<&str>,
    ) -> Result<HttpResponse> {
        let key = self
            .device_key(rec, method == "POST" && rel == "redeem")?
            .ok_or_else(|| ClientError::State("no device access".into()))?;
        let url = Self::device_url(rec, rel);
        self.policy.check_transport(&url)?;
        self.policy.check_reference(rec.zone, &url)?;
        let mut nonce = self.volatile.device_nonce(&rec.server_id);
        for _ in 0..2 {
            let proof = key.proof(method, &url, None, nonce.as_deref(), self.now())?;
            let mut req = HttpRequest::get(url.clone());
            req.method = method;
            req.headers = vec![("DPoP".into(), proof)];
            if let Some(k) = idem {
                req.headers.push(("Idempotency-Key".into(), k.to_owned()));
            }
            req.json = json.clone();
            let resp = self.transport.request(rec.zone, req).await?;
            if let Some(n) = resp.header("dpop-nonce") {
                let n = n.to_owned();
                self.volatile
                    .set_device_nonce(&rec.server_id, Some(n.clone()));
                if resp.status == 401 && nonce.as_deref() != Some(n.as_str()) {
                    nonce = Some(n);
                    continue;
                }
            }
            return Ok(resp);
        }
        Err(ClientError::State("device proof refused".into()))
    }

    fn device_binding(&self, rec: &ServerRecord) -> Result<EntitlementBinding> {
        let key = self
            .device_key(rec, false)?
            .ok_or_else(|| ClientError::State("no device access".into()))?;
        let jkt = key.thumbprint();
        Ok(EntitlementBinding {
            server_id: rec.server_id,
            sub: Some(fsip_protocol::device::holder(&jkt)),
            cnf: Some(Cnf {
                jkt: Some(jkt),
                x5t_s256: None,
            }),
        })
    }

    async fn take_binding(&self, rec: &ServerRecord) -> Result<EntitlementBinding> {
        self.account_binding(rec).await
    }

    /// Adopts a device head (from `redeem` or `GET {device}/entitlements`).
    pub(crate) async fn absorb_device_head(&self, id: &ServerId, body: &[u8]) -> Result<()> {
        let rec = self.record(id)?;
        let binding = self.device_binding(&rec)?;
        let mut vault = self.hidden(&rec);
        let prev = vault
            .device
            .as_ref()
            .and_then(|d| d.head.as_ref())
            .map(|h| h.revision);
        let v = self.verifier(&rec)?;
        let head = fsip_trust::verify_entitlements_head(v.root(), body, &binding, prev)?;
        let url = Self::device_url(&rec, &format!("entitlements/items/{}", head.items_hash));
        let _ = url;
        let resp = self
            .device_send(
                &rec,
                "GET",
                &format!("entitlements/items/{}", head.items_hash),
                None,
                None,
            )
            .await?;
        let list_bytes = status_body(resp, "device entitlements")?;
        if !head.items_hash.matches(&list_bytes) {
            return Err(fsip_delivery::DeliveryError::HashMismatch {
                what: "entitlements",
                expected: head.items_hash,
                actual: Sha256Hash::of(&list_bytes),
            }
            .into());
        }
        let list: EntitlementsItems =
            serde_json::from_slice(&list_bytes).map_err(|e| ClientError::Protocol(e.into()))?;
        list.validate()?;
        let jkt = binding.cnf.and_then(|c| c.jkt).unwrap_or_default();
        vault.device = Some(DeviceRights {
            jkt,
            head: Some(head),
            items: Some(list.clone()),
        });
        self.save_hidden(id, &vault)?;
        Box::pin(self.apply_space_rights(id, "device", &list)).await
    }

    /// Redeem a code "only on this device" (`POST {device}/redeem`).
    pub async fn device_redeem(
        &self,
        id: &ServerId,
        code: &str,
        passphrase: Option<&str>,
    ) -> Result<Vec<String>> {
        let rec = self.record(id)?;
        if !rec.manifest.has_profile("device") || !rec.manifest.has_profile("redeem") {
            return Err(ClientError::Unsupported(
                "this store has no device access".into(),
            ));
        }
        let code =
            fsip_protocol::link::normalize_code(code).ok_or_else(|| redeem_err("not_found"))?;
        let before = self.device_items(&rec);
        let mut body = serde_json::json!({ "code": Zeroizing::new(code).as_str() });
        if let Some(p) = passphrase.filter(|p| !p.is_empty()) {
            body["passphrase"] = serde_json::Value::String(p.to_owned());
        }
        let bytes = Zeroizing::new(serde_json::to_vec(&body)?);
        let key = crate::links::random_id();
        let resp = self
            .device_send(&rec, "POST", "redeem", Some(bytes.to_vec()), Some(&key))
            .await?;
        if resp.status != 200 {
            return Err(problem_err(&resp));
        }
        self.absorb_device_head(id, &resp.body).await?;
        let after = self.device_items(&self.record(id)?);
        Ok(after.into_iter().filter(|i| !before.contains(i)).collect())
    }

    /// Active rights of this device (item IDs).
    pub(crate) fn device_items(&self, rec: &ServerRecord) -> Vec<String> {
        self.hidden(rec)
            .device
            .and_then(|d| d.items)
            .map(|l| {
                l.items
                    .iter()
                    .filter(|e| e.is_active())
                    .map(|e| e.item.to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Does this device have an active `download` right to the item?
    pub(crate) fn device_grants(&self, rec: &ServerRecord, item: &str) -> bool {
        self.hidden(rec)
            .device
            .and_then(|d| d.items)
            .is_some_and(|l| {
                l.items.iter().any(|e| {
                    e.item.as_str() == item
                        && e.is_active()
                        && e.has(&fsip_protocol::Grant::Download)
                })
            })
    }

    /// Content key via the device (`{device}/keys/{item}`).
    pub(crate) async fn device_content_keys(
        &self,
        rec: &ServerRecord,
        item: &str,
    ) -> Result<fsip_delivery::ContentKeyring> {
        let resp = self
            .device_send(rec, "GET", &format!("keys/{item}"), None, None)
            .await?;
        let body = status_body(resp, "device keys")?;
        let v = self.verifier(rec)?;
        let file = fsip_trust::verify_keys_file(
            v.root(),
            &body,
            &ItemId::new(item),
            &self.device_binding(rec)?,
        )?;
        let mut ring = fsip_delivery::ContentKeyring::new();
        ring.extend_from_keys_file(&file)?;
        Ok(ring)
    }

    /// Reload device rights (404 = none yet).
    pub async fn device_refresh(&self, id: &ServerId) -> Result<()> {
        let rec = self.record(id)?;
        if self.device_key(&rec, false)?.is_none() {
            return Ok(());
        }
        let resp = self
            .device_send(&rec, "GET", "entitlements", None, None)
            .await?;
        if resp.status == 404 {
            return Ok(());
        }
        let body = status_body(resp, "device entitlements")?;
        self.absorb_device_head(id, &body).await
    }

    /// Transfer the device's rights to the signed-in account (once, irreversible).
    pub async fn device_transfer(&self, id: &ServerId) -> Result<usize> {
        let rec = self.record(id)?;
        let sub = rec
            .account
            .sub
            .clone()
            .ok_or(ClientError::Auth(fsip_auth::AuthError::NotSignedIn))?;
        let key = self
            .device_key(&rec, false)?
            .ok_or_else(|| ClientError::State("no device access".into()))?;
        let claims = serde_json::json!({
            "aud": rec.server_id.to_string(),
            "sub": fsip_protocol::device::holder(&key.thumbprint()),
            "to": sub,
            "iat": self.now(),
            "jti": crate::links::random_id(),
        });
        let assertion = key.sign_jwt(fsip_protocol::device::TRANSFER_TYP, &claims)?;
        let body = serde_json::to_vec(&serde_json::json!({ "assertion": assertion }))?;
        let idem = crate::links::random_id();
        let resp = self
            .me_send(&rec, "POST", "device-transfer", Some(body), Some(&idem))
            .await?;
        if resp.status != 200 {
            return Err(problem_err(&resp));
        }
        let moved = self.device_items(&rec).len();
        self.absorb_entitlements_head(id, &resp.body).await?;
        // Reload the device head: transferred rights end there with `transferred` (no
        // "Access ended" notice).
        let _ = self.device_refresh(id).await;
        Ok(moved)
    }

    /// "Delete device access": delete at the server (`DELETE {device}`), then locally.
    pub async fn device_delete(&self, id: &ServerId) -> Result<()> {
        let rec = self.record(id)?;
        if self.device_key(&rec, false)?.is_some() {
            let resp = self.device_send(&rec, "DELETE", "", None, None).await?;
            if !matches!(resp.status, 204 | 404) {
                return Err(problem_err(&resp));
            }
        }
        let mut vault = self.hidden(&rec);
        vault.device = None;
        vault.spaces.retain(|s| s.source != "device");
        self.save_hidden(id, &vault)?;
        let _ = self
            .os
            .secrets
            .delete(&secret_keys::device(&rec.server_id.to_string()));
        Ok(())
    }

    /// Device rights for the UI.
    pub fn device_view(&self, id: &ServerId) -> Result<DeviceView> {
        let rec = self.record(id)?;
        let items = self.device_items(&rec);
        Ok(DeviceView {
            supported: rec.manifest.has_profile("device")
                && !self.policy.servers.device_rights_denied(),
            count: items.len(),
            items,
        })
    }
}

fn loc_origin(loc: &ServerLocations) -> String {
    // `{pub}` is absolute; the origin is everything up to the first path slash.
    let p = &loc.public;
    let after = p.find("://").map_or(0, |i| i + 3);
    match p[after..].find('/') {
        Some(i) => p[..after + i].to_owned(),
        None => p.clone(),
    }
}

fn check_hash(b: Vec<u8>, h: &Sha256Hash) -> Result<Vec<u8>> {
    if !h.matches(&b) {
        return Err(fsip_delivery::DeliveryError::HashMismatch {
            what: "object",
            expected: *h,
            actual: Sha256Hash::of(&b),
        }
        .into());
    }
    Ok(b)
}

fn status_body(resp: HttpResponse, what: &str) -> Result<Vec<u8>> {
    if resp.status == 200 {
        return Ok(resp.body);
    }
    if resp.status == 404 {
        return Err(fsip_delivery::FetchError::NotFound(what.to_owned()).into());
    }
    Err(fsip_delivery::FetchError::Status {
        status: resp.status,
        url: what.to_owned(),
    }
    .into())
}

fn redeem_err(reason: &str) -> ClientError {
    ClientError::Redeem {
        reason: reason.into(),
        retry_after: None,
    }
}

fn problem_err(resp: &HttpResponse) -> ClientError {
    let p: Option<fsip_protocol::Problem> = serde_json::from_slice(&resp.body).ok();
    ClientError::Redeem {
        reason: p
            .map(|p| p.fsip_code.to_string())
            .unwrap_or_else(|| format!("http_{}", resp.status)),
        retry_after: resp
            .header("retry-after")
            .and_then(|v| v.trim().parse().ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_from_pub() {
        let loc = ServerLocations::new(
            "https://store.example:8443",
            &fsip_protocol::server_manifest::Endpoints::default(),
        );
        assert_eq!(loc_origin(&loc), "https://store.example:8443");
    }
}
