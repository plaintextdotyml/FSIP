//! Authentication at `{admin}` (spec §14): signed request, time window, replay,
//! role, address list and rate limiting, with every decision in the audit log.

use axum::http::request::Parts;
use fsip_admin::proto::{AdminKeyInfo, AuditEntry, AuditResult, Role};
use fsip_admin::sig;

use super::{AdminState, err};
use crate::error::ApiError;
use crate::ratelimit::{Limit, client_ip};

/// Rate limit per address and per key.
pub const LIMIT: Limit = Limit::new(120, 600);
/// Rate limit for pairing per address.
pub const PAIR_LIMIT: Limit = Limit::new(5, 5);

/// Who is asking.
#[derive(Debug, Clone)]
pub struct Caller {
    /// Key.
    pub key: AdminKeyInfo,
    /// Address.
    pub ip: String,
}

/// What an action requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Any role.
    Any,
    /// `owner` or `publisher`.
    Publish,
    /// `owner` or `support`.
    Support,
    /// Only `owner`.
    Owner,
}

impl Need {
    fn allows(self, r: Role) -> bool {
        match self {
            Self::Any => true,
            Self::Publish => r.can_publish(),
            Self::Support => r.can_support(),
            Self::Owner => r == Role::Owner,
        }
    }
}

/// Writes an entry to the audit log. A storage error is only
/// logged; the request itself has already been rejected or executed by then.
#[allow(clippy::too_many_arguments)]
pub fn audit(
    st: &AdminState,
    key_id: &str,
    role: &str,
    action: &str,
    target: &str,
    result: AuditResult,
    detail: &str,
    ip: &str,
) {
    let e = AuditEntry {
        seq: 0,
        time: super::rfc3339(st.ctx.now()),
        key_id: key_id.to_owned(),
        role: role.to_owned(),
        action: action.to_owned(),
        target: target.chars().take(300).collect(),
        result,
        detail: detail.chars().take(1000).collect(),
        ip: ip.to_owned(),
        prev: String::new(),
        hash: String::new(),
    };
    if let Err(e) = st.ctx.stores.admin.audit_append(e) {
        tracing::error!(error = %e, "audit log not written");
    }
}

/// Entry for the success of an action.
pub fn audit_ok(st: &AdminState, c: &Caller, action: &str, target: &str, detail: &str) {
    audit(
        st,
        &c.key.key_id,
        c.key.role.as_str(),
        action,
        target,
        AuditResult::Ok,
        detail,
        &c.ip,
    );
}

/// Entry for an error after successful authentication.
pub fn audit_fail(st: &AdminState, c: &Caller, action: &str, target: &str, e: &ApiError) {
    let result = match e {
        ApiError::Admin { status, .. } if *status < 500 => AuditResult::Denied,
        ApiError::Forbidden(_) | ApiError::InvalidRequest(_) | ApiError::NotFound => {
            AuditResult::Denied
        }
        _ => AuditResult::Failed,
    };
    audit(
        st,
        &c.key.key_id,
        c.key.role.as_str(),
        action,
        target,
        result,
        &e.to_string(),
        &c.ip,
    );
}

fn take(st: &AdminState, key: &str, limit: Limit) -> Result<(), ApiError> {
    match st.ctx.stores.rate_limits.take(key, limit, st.ctx.now_ms()) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(wait)) => Err(ApiError::RateLimited { retry_after: wait }),
        Err(e) => Err(ApiError::internal(e)),
    }
}

/// Address of the tool; checks the address list and the rate limit per address.
pub fn gate(
    st: &AdminState,
    parts: &Parts,
    action: &str,
    limit: Limit,
) -> Result<String, ApiError> {
    let ip = client_ip(parts, &st.ctx.settings.trusted_proxies);
    if !st.cfg.allow.is_empty() {
        let allowed = ip
            .parse::<std::net::IpAddr>()
            .is_ok_and(|a| st.cfg.allow.contains(a));
        if !allowed {
            audit(
                st,
                "-",
                "",
                action,
                "",
                AuditResult::Denied,
                "address not allowed",
                &ip,
            );
            return Err(ApiError::Forbidden("address not allowed".into()));
        }
    }
    take(
        st,
        &format!("admin:{action_scope}:{ip}", action_scope = scope(action)),
        limit,
    )?;
    Ok(ip)
}

fn scope(action: &str) -> &'static str {
    if action == "pair" { "pair" } else { "ip" }
}

/// Path with query relative to `{admin}`, as signed.
pub fn signed_path(parts: &Parts) -> String {
    parts
        .uri
        .path_and_query()
        .map_or_else(|| parts.uri.path().to_owned(), |p| p.as_str().to_owned())
}

/// Verifies the signature of a request against a public key: header,
/// time window, signature, then nonce (replay) in the shared state.
pub fn check_signature(
    st: &AdminState,
    parts: &Parts,
    body: &[u8],
    instance: &str,
    expected_key: Option<&str>,
    public_b64: impl FnOnce(&str) -> Result<String, String>,
) -> Result<sig::SignedHeader, String> {
    let value = parts
        .headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or("Authorization missing")?;
    let h = sig::parse_header(value).map_err(|e| e.to_string())?;
    if expected_key.is_some_and(|k| k != h.key_id) {
        return Err("key does not match the body".into());
    }
    let now = st.ctx.now();
    if (now - h.ts).abs() > sig::MAX_SKEW_SECS {
        return Err(format!("time outside the window ({} s)", now - h.ts));
    }
    let public = public_b64(&h.key_id)?;
    let (vk, id) = sig::parse_public(&public).map_err(|e| e.to_string())?;
    if id.to_string() != h.key_id {
        return Err("key ID does not match".into());
    }
    sig::verify(
        &vk,
        &h,
        instance,
        parts.method.as_str(),
        &signed_path(parts),
        body,
    )
    .map_err(|e| e.to_string())?;
    let replay_key = format!("admin:{}:{}", h.key_id, h.nonce);
    if !st
        .ctx
        .stores
        .replay
        .insert_new(&replay_key, h.ts + sig::NONCE_TTL_SECS, now)
    {
        return Err("nonce replayed".into());
    }
    Ok(h)
}

/// Authenticates a registered admin key and checks the role.
pub fn authenticate(
    st: &AdminState,
    parts: &Parts,
    body: &[u8],
    need: Need,
    action: &str,
) -> Result<Caller, ApiError> {
    let ip = gate(st, parts, action, LIMIT)?;
    let instance = st.ctx.stores.admin.instance().map_err(ApiError::internal)?;
    let mut found: Option<AdminKeyInfo> = None;
    let res = check_signature(st, parts, body, &instance, None, |id| {
        let k = st
            .ctx
            .stores
            .admin
            .key(id)
            .map_err(|e| e.to_string())?
            .ok_or("key not registered")?;
        let p = k.public.clone();
        found = Some(k);
        Ok(p)
    });
    let header_key = parts
        .headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| sig::parse_header(v).ok())
        .map_or_else(|| "-".to_owned(), |h| h.key_id);
    let key = match (res, found) {
        (Ok(_), Some(k)) => k,
        (res, _) => {
            let reason = res.err().unwrap_or_else(|| "key unknown".to_owned());
            audit(
                st,
                &header_key,
                "",
                action,
                &signed_path(parts),
                AuditResult::Denied,
                &reason,
                &ip,
            );
            return Err(err("admin_auth", 401, reason));
        }
    };
    take(st, &format!("admin:key:{}", key.key_id), LIMIT)?;
    if !need.allows(key.role) {
        audit(
            st,
            &key.key_id,
            key.role.as_str(),
            action,
            &signed_path(parts),
            AuditResult::Denied,
            "role without permission",
            &ip,
        );
        return Err(ApiError::Forbidden(format!(
            "role {} may not {action}",
            key.role.as_str()
        )));
    }
    Ok(Caller { key, ip })
}
