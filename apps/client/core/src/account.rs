//! Sign-in, session, entitlements and content keys (spec §5, spec §8, appendix B2).

use fsip_auth::http::{HttpRequest, HttpResponse};
use fsip_auth::store::keys as secret_keys;
use fsip_auth::{LoginOptions, ServerSession, SessionState};
use fsip_delivery::{ContentKey, ContentKeyring, Fetcher};
use fsip_protocol::{
    AuthMethod, Cnf, EntitlementsHead, EntitlementsItems, ItemId, ReleaseManifest, ServerId,
    Session, Sha256Hash, UtcTime,
};
use fsip_trust::EntitlementBinding;
use serde::{Deserialize, Serialize};

use crate::core::ClientCore;
use crate::dto::ServerSummary;
use crate::error::{ClientError, Result};
use crate::net::Transport;
use crate::scope::CacheScope;
use crate::servers::ServerRecord;
use crate::sync::ServerCtx;

/// Account without multi-account selection (appendix B2: one is active).
pub const DEFAULT_ACCOUNT: &str = "default";

/// Verified entitlements (local database; signed, therefore unforgeable).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredEntitlements {
    /// Head.
    pub head: EntitlementsHead,
    /// List.
    pub items: EntitlementsItems,
}

/// Session data of a server. Only `state`, the account scope (hash) and the
/// encrypted record are stored; the personal fields are stored
/// encrypted in `sealed` (decision 7) or, without a key store, only in
/// memory. Older databases with plaintext fields are migrated at startup
/// ([`ClientCore::migrate_account_data`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountInfo {
    /// State (appendix B2).
    pub state: Option<SessionState>,
    /// Display name.
    #[serde(default, skip_serializing)]
    pub display_name: Option<String>,
    /// Pseudonymous ID.
    #[serde(default, skip_serializing)]
    pub sub: Option<String>,
    /// Groups.
    #[serde(default, skip_serializing)]
    pub groups: Vec<String>,
    /// Session end.
    #[serde(default, skip_serializing)]
    pub session_expires: Option<UtcTime>,
    /// Entitlements.
    #[serde(default, skip_serializing)]
    pub entitlements: Option<StoredEntitlements>,
    /// Area `members` (`realms@1`): file list and high-water marks.
    #[serde(default, skip_serializing)]
    pub members: Option<crate::hidden::ScopeTree>,
    /// Account scope (`konto:<hash>`), no plaintext.
    #[serde(default)]
    pub scope: Option<String>,
    /// Encrypted personal fields (`enc:v1:…`).
    #[serde(default)]
    pub sealed: Option<String>,
}

/// Personal fields (content of [`AccountInfo::sealed`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonalAccount {
    /// Display name.
    pub display_name: Option<String>,
    /// Pseudonymous ID.
    pub sub: Option<String>,
    /// Groups.
    pub groups: Vec<String>,
    /// Session end.
    pub session_expires: Option<UtcTime>,
    /// Entitlements.
    pub entitlements: Option<StoredEntitlements>,
    /// Area `members`.
    #[serde(default)]
    pub members: Option<crate::hidden::ScopeTree>,
}

impl PersonalAccount {
    /// From the record's fields.
    pub fn of(a: &AccountInfo) -> Self {
        Self {
            display_name: a.display_name.clone(),
            sub: a.sub.clone(),
            groups: a.groups.clone(),
            session_expires: a.session_expires,
            entitlements: a.entitlements.clone(),
            members: a.members.clone(),
        }
    }

    /// Nothing personal?
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Write into the record.
    pub fn apply(self, a: &mut AccountInfo) {
        a.display_name = self.display_name;
        a.sub = self.sub;
        a.groups = self.groups;
        a.session_expires = self.session_expires;
        a.entitlements = self.entitlements;
        a.members = self.members;
    }
}

impl AccountInfo {
    /// State as text for the UI.
    pub fn state_name(&self) -> String {
        match &self.state {
            None | Some(SessionState::SignedOut) => "signed_out".into(),
            Some(SessionState::SignedIn) => "signed_in".into(),
            Some(SessionState::Offline) => "offline".into(),
            Some(SessionState::Expired) => "expired".into(),
            Some(SessionState::Revoked) => "revoked".into(),
            Some(SessionState::BlockedByPolicy { .. }) => "blocked".into(),
        }
    }
}

fn me_url(rec: &ServerRecord, path: &str) -> String {
    let loc =
        fsip_delivery::ServerLocations::new(&rec.origin, &rec.manifest.endpoints_or_default());
    format!("{}/{path}", loc.me)
}

impl<T: Transport> ClientCore<T> {
    /// Takes a server's session from the table (or creates it and restores it
    /// from the key store). Put back with [`Self::put_session`].
    async fn take_session(&self, rec: &ServerRecord) -> Result<ServerSession> {
        let auth = rec
            .manifest
            .auth
            .clone()
            .ok_or_else(|| ClientError::Unsupported("server without sign-in".into()))?;
        let existing = self.sessions.lock().await.remove(&rec.server_id);
        let mut s = match existing {
            Some(s) => s,
            None => {
                // HTTP to the authorization server only to loopback and only if the
                // policy allows HTTP on private networks (development, demo).
                let mut s = ServerSession::new(
                    &rec.server_id.to_string(),
                    DEFAULT_ACCOUNT,
                    auth,
                    &rec.origin,
                )
                .allow_http_loopback(self.policy.network.allow_http_private);
                let _ = s.restore(self.os.secrets.as_ref());
                s
            }
        };
        if let Err(e) = self.policy.check_auth_method(&AuthMethod::Oidc) {
            s.block(e.to_string());
        }
        Ok(s)
    }

    async fn put_session(&self, id: &ServerId, s: ServerSession) {
        self.sessions.lock().await.insert(*id, s);
    }

    fn save_state(&self, id: &ServerId, state: SessionState) -> Result<()> {
        let mut rec = self.record(id)?;
        rec.account.state = Some(state);
        self.save_record(&rec)
    }

    /// Sign in or create an account (`prompt=create`) in the system browser (spec §5).
    pub async fn login(&self, id: &ServerId, create_account: bool) -> Result<ServerSummary> {
        let rec = self.record(id)?;
        let issuer = rec
            .manifest
            .auth
            .as_ref()
            .map(|a| a.issuer.clone())
            .ok_or_else(|| ClientError::Unsupported("server without sign-in".into()))?;
        // The authorization server is subject to the transport and zone rules too.
        self.policy.check_transport(&issuer)?;
        self.policy.check_reference(rec.zone, &issuer)?;
        let opts = LoginOptions {
            create_account,
            ..LoginOptions::default()
        };
        let clock = self.clock.clone();
        let mut s = self.take_session(&rec).await?;
        let r = s
            .login(
                self.transport.auth_http(),
                self.os.browser.as_ref(),
                self.os.secrets.as_ref(),
                &opts,
                || fsip_trust::Clock::now_unix(&clock),
            )
            .await;
        let state = s.state().clone();
        self.put_session(id, s).await;
        r?;
        self.save_state(id, state)?;
        // Reload session info and entitlements on a best-effort basis.
        let _ = self.refresh_account(id).await;
        // Jobs waiting for a sign-in continue (server guide §3.7).
        self.wake_login_jobs(id);
        Ok(self.summary(&self.record(id)?))
    }

    /// Sign out: revoke, delete tokens/keys/personal data (spec §5, appendix B2).
    pub async fn logout(&self, id: &ServerId) -> Result<()> {
        let rec = self.record(id)?;
        let mut s = self.take_session(&rec).await?;
        let r = s
            .logout(self.transport.auth_http(), self.os.secrets.as_ref())
            .await;
        self.put_session(id, s).await;
        r?;
        // Cancel jobs for protected content and discard their staging (server guide §3.5).
        self.cancel_account_jobs(id);
        // Access areas and personal notices obtained via the account belong to the
        // account (client guide §2.13, client guide §6.6).
        self.drop_account_spaces(id)?;
        self.db.notices_delete_personal(&id.to_string())?;
        self.db.delete_setting(&format!("notices_cursor:{id}"))?;
        self.wipe_account(id, SessionState::Revoked)
    }

    /// Deletes all personal data of a server: account scopes in the cache,
    /// the accounts' content keys in the key store, entitlements and
    /// session data (server guide §7.13). High-water marks (`revision`, versions) stay in the
    /// server's verification state (server guide §7.16); public data stays too.
    pub(crate) fn wipe_account(&self, id: &ServerId, state: SessionState) -> Result<()> {
        self.wipe_personal_data(id)?;
        let mut rec = self.record(id)?;
        rec.account = AccountInfo {
            state: Some(state),
            ..AccountInfo::default()
        };
        self.save_record(&rec)
    }

    /// Delete account scopes and remembered keys (without session state).
    fn wipe_personal_data(&self, id: &ServerId) -> Result<()> {
        let mut failed = Vec::new();
        // Data keys first: afterwards any remainder in the WAL or free pages is
        // unreadable (decision 7).
        let mut names = self.db.personal_secret_names(id)?;
        names.sort_by_key(|n| !n.ends_with("/dek"));
        for name in names {
            if let Err(e) = self.os.secrets.delete(&name) {
                failed.push(e.to_string());
            }
        }
        if let Some(e) = failed.first() {
            // Keep the names so a later attempt still finds them.
            return Err(ClientError::State(format!(
                "account keys could not be deleted: {e}"
            )));
        }
        self.volatile.forget(id);
        self.db.drop_personal(id)?;
        self.db.checkpoint()
    }

    /// Account switch (server guide §7.14): if another `sub` signs in, first delete everything
    /// personal of the previous account.
    fn switch_account_if_needed(&self, rec: &mut ServerRecord, new_sub: &str) -> Result<()> {
        let changed = rec.account.sub.as_deref().is_some_and(|old| old != new_sub);
        if changed {
            self.wipe_personal_data(&rec.server_id)?;
            rec.account.entitlements = None;
            rec.account.groups.clear();
            rec.account.display_name = None;
        }
        Ok(())
    }

    /// Scope of the signed-in account; `None` without a known `sub`.
    pub(crate) fn account_scope(rec: &ServerRecord) -> Option<CacheScope> {
        CacheScope::for_sub(rec.account.sub.as_deref())
    }

    /// Store a personal entry in the key store and remember its name
    /// (name first, so deletion reliably finds it).
    fn put_personal_secret(
        &self,
        id: &ServerId,
        scope: &CacheScope,
        name: &str,
        value: &str,
    ) -> Result<()> {
        self.db.remember_secret(id, scope, name)?;
        // Best effort as before: without storage the key is fetched again later.
        let _ = self.os.secrets.set(name, value);
        Ok(())
    }

    /// Event `session.revoked`.
    pub async fn session_revoked(&self, id: &ServerId) -> Result<()> {
        let rec = self.record(id)?;
        let mut s = self.take_session(&rec).await?;
        let r = s.on_session_revoked(self.os.secrets.as_ref());
        self.put_session(id, s).await;
        r?;
        self.wipe_account(id, SessionState::Revoked)
    }

    /// Request to `{me}` with DPoP; on 401 once more with a renewed token.
    pub(crate) async fn me_request(
        &self,
        rec: &ServerRecord,
        method: &'static str,
        path: &str,
    ) -> Result<HttpResponse> {
        self.me_send(rec, method, path, None, None).await
    }

    /// Like [`Self::me_request`], with a JSON body and `Idempotency-Key` (spec §3).
    pub(crate) async fn me_send(
        &self,
        rec: &ServerRecord,
        method: &'static str,
        path: &str,
        json: Option<Vec<u8>>,
        idempotency_key: Option<&str>,
    ) -> Result<HttpResponse> {
        self.auth_send(rec, method, me_url(rec, path), json, idempotency_key)
            .await
    }

    /// Request with token and DPoP to an address of the verified manifest (`{me}` or
    /// `{realms}` in mode `token`); on 401 once more with a renewed token.
    pub(crate) async fn auth_send(
        &self,
        rec: &ServerRecord,
        method: &'static str,
        url: String,
        json: Option<Vec<u8>>,
        idempotency_key: Option<&str>,
    ) -> Result<HttpResponse> {
        self.policy.check_transport(&url)?;
        self.policy.check_reference(rec.zone, &url)?;
        for attempt in 0..2 {
            let now = self.now();
            let mut s = self.take_session(rec).await?;
            if attempt > 0 {
                s.invalidate_access_token();
            }
            let headers = s
                .auth_headers(
                    self.transport.auth_http(),
                    self.os.secrets.as_ref(),
                    method,
                    &url,
                    now,
                )
                .await
                .map_err(ClientError::from);
            self.put_session(&rec.server_id, s).await;
            let headers = match headers {
                Ok(h) => h,
                Err(e) => {
                    if let ClientError::Auth(fsip_auth::AuthError::Expired) = e {
                        // A rejected refresh token counts as a revocation (server guide §7.13).
                        self.wipe_account(&rec.server_id, SessionState::Expired)?;
                    }
                    return Err(e);
                }
            };
            let mut req = HttpRequest::get(url.clone());
            req.method = method;
            req.headers = headers;
            req.json = json.clone();
            if let Some(key) = idempotency_key {
                req.headers
                    .push(("Idempotency-Key".to_owned(), key.to_owned()));
            }
            let resp = self.transport.request(rec.zone, req).await?;
            if resp.status != 401 {
                return Ok(resp);
            }
        }
        Err(ClientError::Auth(fsip_auth::AuthError::NotSignedIn))
    }

    /// Loads `{me}/session` and – with profile `entitlements` – the entitlements.
    pub async fn refresh_account(&self, id: &ServerId) -> Result<ServerSummary> {
        let rec = self.record(id)?;
        let resp = self.me_request(&rec, "GET", "session").await?;
        if resp.status != 200 {
            return Err(ClientError::Fetch(fsip_delivery::FetchError::Status {
                status: resp.status,
                url: me_url(&rec, "session"),
            }));
        }
        let session: Session =
            serde_json::from_slice(&resp.body).map_err(|e| ClientError::Protocol(e.into()))?;
        let mut rec = self.record(id)?;
        self.switch_account_if_needed(&mut rec, &session.sub)?;
        rec.account.display_name = session.display_name.clone();
        rec.account.groups = session.groups.clone().unwrap_or_default();
        rec.account.sub = Some(session.sub.clone());
        rec.account.session_expires = Some(session.session_expires);
        rec.account.state = Some(SessionState::SignedIn);
        if session.session_expires.unix() <= self.now() {
            rec.account.state = Some(SessionState::Expired);
            self.save_record(&rec)?;
            let mut s = self.take_session(&rec).await?;
            s.mark_expired(self.os.secrets.as_ref());
            self.put_session(id, s).await;
            return Err(ClientError::Auth(fsip_auth::AuthError::Expired));
        }
        self.save_record(&rec)?;
        if rec.manifest.has_profile("entitlements") {
            self.fetch_entitlements(id).await?;
        }
        Ok(self.summary(&self.record(id)?))
    }

    /// Account binding (`aud`, `sub`, `cnf`).
    pub(crate) async fn account_binding(&self, rec: &ServerRecord) -> Result<EntitlementBinding> {
        self.binding(rec).await
    }

    async fn binding(&self, rec: &ServerRecord) -> Result<EntitlementBinding> {
        let s = self.take_session(rec).await?;
        let jkt = s.jkt();
        self.put_session(&rec.server_id, s).await;
        Ok(EntitlementBinding {
            server_id: rec.server_id,
            sub: rec.account.sub.clone(),
            cnf: jkt.map(|j| Cnf {
                jkt: Some(j),
                x5t_s256: None,
            }),
        })
    }

    /// Load entitlements: signed head (binding to `aud`/`sub`/`cnf`, `revision`
    /// increases) and hash-bound list (spec §8).
    pub async fn fetch_entitlements(&self, id: &ServerId) -> Result<()> {
        let rec = self.record(id)?;
        let resp = self.me_request(&rec, "GET", "entitlements").await?;
        if resp.status != 200 {
            return Err(ClientError::Fetch(fsip_delivery::FetchError::Status {
                status: resp.status,
                url: me_url(&rec, "entitlements"),
            }));
        }
        self.absorb_entitlements_head(id, &resp.body).await
    }

    /// Adopts a signed entitlements head (from `GET {me}/entitlements` or
    /// as a response to `redeem`): binding, increasing `revision`, list via `items_hash`.
    pub(crate) async fn absorb_entitlements_head(&self, id: &ServerId, body: &[u8]) -> Result<()> {
        let rec = self.record(id)?;
        let binding = self.binding(&rec).await?;
        let previous = rec.account.entitlements.as_ref().map(|e| e.head.revision);
        let mut v = self.verifier(&rec)?;
        // Signature, binding (`aud`/`sub`/`cnf`) and increasing `revision`: an old head
        // is rejected before anything is removed.
        let head = v.verify_entitlements(body, &binding)?;
        let list = self.entitlement_items(&rec, &head).await?;
        list.validate()?;
        let mut rec = self.record(id)?;
        Self::absorb(&mut rec, &v);
        let fresh = previous.is_none_or(|p| head.revision > p);
        rec.account.entitlements = Some(StoredEntitlements {
            head,
            items: list.clone(),
        });
        self.save_record(&rec)?;
        if fresh {
            // End of a right only after a freshly verified list (spec §8).
            self.apply_entitlement_list(&rec, &list)?;
        }
        // Access areas from rights (`spaces@1` spec §6.12/13).
        if !list.spaces.is_empty() || rec.manifest.has_profile("spaces") {
            Box::pin(self.apply_space_rights(id, "account", &list)).await?;
        }
        Ok(())
    }

    /// Content names from the verified catalog (for UI messages).
    pub(crate) async fn catalog_names(
        &self,
        id: &ServerId,
    ) -> std::collections::HashMap<String, String> {
        let l = crate::text::Localizer::new(&self.languages());
        self.catalog(id)
            .await
            .map(|(_, entries)| {
                entries
                    .into_iter()
                    .map(|e| (e.id.to_string(), l.text(&e.name)))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Entitlement list: from the account scope of the cache (by
    /// `items_hash`), otherwise loaded, verified and stored only in the account scope.
    async fn entitlement_items(
        &self,
        rec: &ServerRecord,
        head: &EntitlementsHead,
    ) -> Result<EntitlementsItems> {
        const NAME: &str = "entitlements/items";
        let hash = head.items_hash.to_hex();
        let scope = Self::account_scope(rec);
        if let Some(scope) = &scope {
            if let Some(list) = self.account_cached(&rec.server_id, scope, NAME, &hash)? {
                return Ok(list);
            }
        }
        let path = format!("entitlements/items/{hash}");
        let items = self.me_request(rec, "GET", &path).await?;
        if !head.items_hash.matches(&items.body) {
            return Err(fsip_delivery::DeliveryError::HashMismatch {
                what: "entitlement list",
                expected: head.items_hash,
                actual: Sha256Hash::of(&items.body),
            }
            .into());
        }
        let list: EntitlementsItems =
            serde_json::from_slice(&items.body).map_err(|e| ClientError::Protocol(e.into()))?;
        // Without a known account store nothing personal (never in the "anonymous" scope).
        if let Some(scope) = &scope {
            self.put_account_cache(&rec.server_id, scope, NAME, &hash, &list)?;
        }
        Ok(list)
    }

    /// May the content be loaded (install, update, repair)? Only with the
    /// `download` right from the verified list; if `valid_until` has passed by secured
    /// time, no new downloads (spec §8 "End of a right" no. 2).
    /// After `offline_until`, stored keys are no longer used.
    pub(crate) fn download_grant_missing(
        &self,
        rec: &ServerRecord,
        item: &ItemId,
        access: &str,
    ) -> Option<String> {
        if !matches!(access, "entitlement" | "purchase")
            || !rec.manifest.has_profile("entitlements")
        {
            return None;
        }
        // An active right of this device is enough (`device@1` spec §8.6).
        if self.device_grants(rec, item.as_str()) {
            return None;
        }
        let ent = rec.account.entitlements.as_ref()?;
        let secure = rec.trust.time.peek(self.now());
        match ent.items.for_item(item) {
            Some(e) if !e.is_active() => Some("access ended".into()),
            Some(e) if !e.is_valid_at(secure.now) => Some("access expired".into()),
            _ => None,
        }
    }

    /// Content keys for encrypted chunks: license key (spec §8, without
    /// backend), `{me}/keys/{item}` (verified, binding) or key store.
    pub(crate) async fn content_keys<F: Fetcher>(
        &self,
        ctx: &mut ServerCtx<F>,
        item: &str,
        manifest: &ReleaseManifest,
        _access: &str,
        license: Option<&str>,
    ) -> Result<ContentKeyring> {
        let _ = &ctx.fetcher;
        // Free content of an access area: keys in the sealed manifest.
        if let Some(ring) = self.inline_keys_for(&ctx.rec, manifest) {
            return Ok(ring);
        }
        // Right only on this device (`device@1`): keys via `{device}/keys`.
        let account_right = ctx
            .rec
            .account
            .entitlements
            .as_ref()
            .and_then(|e| e.items.for_item(&ItemId::new(item)))
            .is_some_and(|e| e.is_active());
        if !account_right && license.is_none() && self.device_grants(&ctx.rec, item) {
            return Box::pin(self.device_content_keys(&ctx.rec, item)).await;
        }
        let mut ring = ContentKeyring::new();
        // Only key IDs from chunks that the manifest package also names.
        let needed: std::collections::BTreeSet<String> = manifest
            .license_wrapped_keys
            .iter()
            .flatten()
            .map(|w| w.key_id.clone())
            .collect();
        let sid = ctx.rec.server_id.to_string();
        let scope = Self::account_scope(&ctx.rec);
        // Remembered license key (updates with a new key epoch).
        let stored = if license.is_none() {
            self.os.secrets.get(&secret_keys::license(&sid, item))?
        } else {
            None
        };
        let license = license.or(stored.as_ref().map(|s| s.as_str()));
        if let (Some(lic), Some(w)) = (license, manifest.license_wrapped_keys.as_ref()) {
            // Manifests from `fsip` carry wrappings for all licenses: take only matching ones.
            ring = fsip_delivery::license::unwrap_license_keys_any(
                w,
                lic,
                &ctx.rec.server_id,
                &manifest.item,
            )?;
            let _ = self.os.secrets.set(&secret_keys::license(&sid, item), lic);
            for (id, k) in ring.iter() {
                let _ = self.os.secrets.set(
                    &secret_keys::license_content_key(&sid, item, id),
                    &crate::core::b64(k.as_bytes()),
                );
            }
        } else if ctx.rec.manifest.has_profile("entitlements")
            && matches!(
                ctx.rec.account.state,
                Some(SessionState::SignedIn | SessionState::Offline)
            )
        {
            let resp = self
                .me_request(&ctx.rec, "GET", &format!("keys/{item}"))
                .await?;
            match resp.status {
                200 => {
                    let binding = self.binding(&ctx.rec).await?;
                    let file = fsip_trust::verify_keys_file(
                        ctx.v.root(),
                        &resp.body,
                        &ItemId::new(item),
                        &binding,
                    )?;
                    ring.extend_from_keys_file(&file)?;
                    // Remember only with a known account, otherwise only for this operation.
                    if let Some(scope) = &scope {
                        for k in &file.keys {
                            let name = secret_keys::account_content_key(
                                &sid,
                                scope.as_str(),
                                item,
                                &k.key_id,
                            );
                            self.put_personal_secret(&ctx.rec.server_id, scope, &name, &k.key)?;
                        }
                    }
                }
                403 | 404 => {}
                s => {
                    return Err(ClientError::Fetch(fsip_delivery::FetchError::Status {
                        status: s,
                        url: format!("keys/{item}"),
                    }));
                }
            }
        }
        for id in needed {
            // Never read the old storage without an account reference again, only clean it up.
            let _ = self
                .os
                .secrets
                .delete(&secret_keys::content_key(&sid, item, &id));
            if ring.get(&id).is_some() {
                continue;
            }
            if let Some(k) = self.stored_content_key(&sid, scope.as_ref(), item, &id)? {
                ring.insert(id, ContentKey::from_base64(&k)?);
            }
        }
        Ok(ring)
    }

    /// Remembered content key: from a license or from the signed-in account.
    /// Keys of other (previous) accounts are never read.
    fn stored_content_key(
        &self,
        sid: &str,
        scope: Option<&CacheScope>,
        item: &str,
        key_id: &str,
    ) -> Result<Option<zeroize::Zeroizing<String>>> {
        if let Some(k) = self
            .os
            .secrets
            .get(&secret_keys::license_content_key(sid, item, key_id))?
        {
            return Ok(Some(k));
        }
        match scope {
            Some(scope) => Ok(self.os.secrets.get(&secret_keys::account_content_key(
                sid,
                scope.as_str(),
                item,
                key_id,
            ))?),
            None => Ok(None),
        }
    }
}
