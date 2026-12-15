//! Session per server and account with the states from appendix B2.

use std::time::Duration;

use fsip_protocol::AuthMethod;
use fsip_protocol::server_manifest::AuthConfig;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::authorize::{AuthParams, build};
use crate::browser::BrowserOpener;
use crate::discovery::{ProviderMetadata, discover};
use crate::dpop::DpopKey;
use crate::error::{AuthError, Result};
use crate::http::AuthHttp;
use crate::loopback::LoopbackServer;
use crate::store::{SecretStore, keys};
use crate::token::{self, TokenSet};

/// Sign-in state (appendix B2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SessionState {
    /// Not signed in.
    SignedOut,
    /// Refresh token present and last refreshed successfully.
    SignedIn,
    /// Refresh failed due to the network.
    Offline,
    /// Server rejects the refresh token or `session_expires` was reached.
    Expired,
    /// `session.revoked` or signed out.
    Revoked,
    /// Policy forbids the server or method.
    BlockedByPolicy {
        /// Reason.
        reason: String,
    },
}

/// Sign-in options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginOptions {
    /// "Create account" (`prompt=create`, only with `auth.registration`).
    pub create_account: bool,
    /// Step-up (`acr_values`).
    pub acr_values: Option<String>,
    /// Step-up (`max_age`).
    pub max_age: Option<u64>,
    /// Maximum time to wait for the browser.
    pub timeout: Duration,
}

impl Default for LoginOptions {
    fn default() -> Self {
        Self {
            create_account: false,
            acr_values: None,
            max_age: None,
            timeout: Duration::from_secs(600),
        }
    }
}

/// Session with an FSIP server.
#[derive(Debug)]
pub struct ServerSession {
    server_id: String,
    account: String,
    auth: AuthConfig,
    params: AuthParams,
    meta: Option<ProviderMetadata>,
    dpop: Option<DpopKey>,
    tokens: Option<TokenSet>,
    state: SessionState,
    allow_http_loopback: bool,
}

impl ServerSession {
    /// New session; `server_base` is the FSIP server's base URL (`resource`).
    pub fn new(server_id: &str, account: &str, auth: AuthConfig, server_base: &str) -> Self {
        Self {
            server_id: server_id.to_owned(),
            account: account.to_owned(),
            params: AuthParams::from_manifest(&auth, server_base),
            auth,
            meta: None,
            dpop: None,
            tokens: None,
            state: SessionState::SignedOut,
            allow_http_loopback: false,
        }
    }

    /// Allows HTTP to loopback addresses (tests and local development only).
    pub fn allow_http_loopback(mut self, yes: bool) -> Self {
        self.allow_http_loopback = yes;
        self
    }

    /// State.
    pub fn state(&self) -> &SessionState {
        &self.state
    }

    /// Does the server offer "Create account"?
    pub fn offers_registration(&self) -> bool {
        self.auth.offers_registration()
    }

    /// Thumbprint of the DPoP key (`cnf.jkt`), if any.
    pub fn jkt(&self) -> Option<String> {
        self.dpop.as_ref().map(DpopKey::thumbprint)
    }

    /// Blocks the session (policy).
    pub fn block(&mut self, reason: impl Into<String>) {
        self.tokens = None;
        self.state = SessionState::BlockedByPolicy {
            reason: reason.into(),
        };
    }

    /// Restores a stored sign-in (at startup).
    pub fn restore(&mut self, store: &dyn SecretStore) -> Result<()> {
        if matches!(self.state, SessionState::BlockedByPolicy { .. }) {
            return Ok(());
        }
        let rt = store.get(&keys::refresh(&self.server_id, &self.account))?;
        let key = store.get(&keys::dpop(&self.server_id, &self.account))?;
        if let (Some(rt), Some(key)) = (rt, key) {
            self.dpop = Some(DpopKey::from_secret_b64(&key)?);
            self.tokens = Some(TokenSet {
                access_token: Zeroizing::new(String::new()),
                expires_at: 0,
                refresh_token: Some(rt),
                scope: None,
            });
            self.state = SessionState::SignedIn;
        }
        Ok(())
    }

    async fn metadata<H: AuthHttp>(&mut self, http: &H) -> Result<ProviderMetadata> {
        if let Some(m) = &self.meta {
            return Ok(m.clone());
        }
        let m = discover(http, &self.auth.issuer, self.allow_http_loopback).await?;
        self.meta = Some(m.clone());
        Ok(m)
    }

    fn dpop_key(&mut self, store: &dyn SecretStore) -> Result<DpopKey> {
        if let Some(k) = &self.dpop {
            return Ok(k.clone());
        }
        let name = keys::dpop(&self.server_id, &self.account);
        let k = match store.get(&name)? {
            Some(s) => DpopKey::from_secret_b64(&s)?,
            None => {
                let k = DpopKey::generate();
                store.set(&name, &k.to_secret_b64())?;
                k
            }
        };
        self.dpop = Some(k.clone());
        Ok(k)
    }

    fn keep(&mut self, store: &dyn SecretStore, t: TokenSet) -> Result<()> {
        if let Some(rt) = &t.refresh_token {
            store.set(&keys::refresh(&self.server_id, &self.account), rt)?;
        }
        self.tokens = Some(t);
        self.state = SessionState::SignedIn;
        Ok(())
    }

    /// Sign in or create an account in the system browser with a loopback redirect.
    pub async fn login<H: AuthHttp>(
        &mut self,
        http: &H,
        browser: &dyn BrowserOpener,
        store: &dyn SecretStore,
        opts: &LoginOptions,
        now: impl Fn() -> i64,
    ) -> Result<()> {
        if let SessionState::BlockedByPolicy { reason } = &self.state {
            return Err(AuthError::Method(reason.clone()));
        }
        if !self.auth.methods.contains(&AuthMethod::Oidc) {
            return Err(AuthError::Method("server does not offer oidc".into()));
        }
        if opts.create_account && !self.offers_registration() {
            return Err(AuthError::Method(
                "server does not offer registration".into(),
            ));
        }
        let meta = self.metadata(http).await?;
        let dpop = self.dpop_key(store)?;
        let server = LoopbackServer::bind().await?;
        let params = AuthParams {
            create_account: opts.create_account,
            acr_values: opts.acr_values.clone(),
            max_age: opts.max_age,
            ..self.params.clone()
        };
        let req = build(&meta, &params, server.redirect_uri())?;
        browser.open(&req.url)?;
        let cb = server.wait(&req.state, opts.timeout).await?;
        let t = token::exchange_code(
            http,
            &meta,
            &params.client_id,
            &params.resource,
            &req.redirect_uri,
            &cb.code,
            req.pkce.verifier(),
            &dpop,
            now(),
        )
        .await?;
        self.keep(store, t)
    }

    /// Valid access token, silently refreshed shortly before expiry (appendix B2 "Signed in").
    pub async fn access_token<H: AuthHttp>(
        &mut self,
        http: &H,
        store: &dyn SecretStore,
        now: i64,
    ) -> Result<Zeroizing<String>> {
        match &self.state {
            SessionState::SignedIn | SessionState::Offline => {}
            SessionState::Expired => return Err(AuthError::Expired),
            SessionState::BlockedByPolicy { reason } => {
                return Err(AuthError::Method(reason.clone()));
            }
            _ => return Err(AuthError::NotSignedIn),
        }
        let t = self.tokens.as_ref().ok_or(AuthError::NotSignedIn)?;
        if t.valid_for(now, 60) {
            return Ok(t.access_token.clone());
        }
        let rt = t.refresh_token.clone().ok_or(AuthError::Expired)?;
        let meta = match self.metadata(http).await {
            Ok(m) => m,
            Err(e @ AuthError::Network(_)) => {
                self.state = SessionState::Offline;
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        let dpop = self.dpop_key(store)?;
        match token::refresh(
            http,
            &meta,
            &self.params.client_id,
            &self.params.resource,
            &rt,
            &dpop,
            now,
        )
        .await
        {
            Ok(t) => {
                let at = t.access_token.clone();
                self.keep(store, t)?;
                Ok(at)
            }
            Err(AuthError::Expired) => {
                self.tokens = None;
                let _ = store.delete(&keys::refresh(&self.server_id, &self.account));
                self.state = SessionState::Expired;
                Err(AuthError::Expired)
            }
            Err(e @ AuthError::Network(_)) => {
                self.state = SessionState::Offline;
                Err(e)
            }
            Err(e) => Err(e),
        }
    }

    /// Headers for a request to `{me}`: `Authorization: DPoP …` and the `DPoP` proof.
    pub async fn auth_headers<H: AuthHttp>(
        &mut self,
        http: &H,
        store: &dyn SecretStore,
        method: &str,
        url: &str,
        now: i64,
    ) -> Result<Vec<(String, String)>> {
        let at = self.access_token(http, store, now).await?;
        let dpop = self.dpop_key(store)?;
        let proof = dpop.proof(method, url, Some(&at), None, now)?;
        Ok(vec![
            ("Authorization".into(), format!("DPoP {}", at.as_str())),
            ("DPoP".into(), proof),
        ])
    }

    /// Server answers `401` with an expired token: drop the access token so that the
    /// next [`access_token`](Self::access_token) refreshes.
    pub fn invalidate_access_token(&mut self) {
        if let Some(t) = &mut self.tokens {
            t.access_token = Zeroizing::new(String::new());
            t.expires_at = 0;
        }
    }

    /// `session_expires` from `{me}/session` reached → "Expired".
    pub fn mark_expired(&mut self, store: &dyn SecretStore) {
        self.tokens = None;
        let _ = store.delete(&keys::refresh(&self.server_id, &self.account));
        self.state = SessionState::Expired;
    }

    fn wipe(&mut self, store: &dyn SecretStore) -> Result<()> {
        self.tokens = None;
        self.dpop = None;
        store.delete(&keys::refresh(&self.server_id, &self.account))?;
        store.delete(&keys::dpop(&self.server_id, &self.account))?;
        Ok(())
    }

    /// Sign out: revoke the refresh token (RFC 7009), then delete all secrets (spec §5).
    pub async fn logout<H: AuthHttp>(&mut self, http: &H, store: &dyn SecretStore) -> Result<()> {
        let rt = self.tokens.as_ref().and_then(|t| t.refresh_token.clone());
        if let Some(rt) = rt {
            if let Ok(meta) = self.metadata(http).await {
                // Revocation is best effort; local data is deleted in any case.
                let _ = token::revoke(http, &meta, &self.params.client_id, &rt).await;
            }
        }
        self.wipe(store)?;
        self.state = SessionState::Revoked;
        Ok(())
    }

    /// `session.revoked` event: delete token and keys.
    pub fn on_session_revoked(&mut self, store: &dyn SecretStore) -> Result<()> {
        self.wipe(store)?;
        self.state = SessionState::Revoked;
        Ok(())
    }
}
