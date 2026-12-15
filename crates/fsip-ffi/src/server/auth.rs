//! DPoP verification and full request verification (token + binding) for
//! servers in C. Same rules as in the Rust SDK; none of it can be turned off.

use std::ffi::{CString, c_char, c_void};
use std::sync::Arc;

use fsip_server::auth::dpop::{DpopVerifier, DpopWindow, ProofContext};
use fsip_server::auth::{
    AuthError, Authenticator, MemoryReplayCache, NoMtls, ReplayCache, RequestCredentials,
    StaticJwks, TokenValidator,
};
use fsip_server::jose::JwkSet;
use serde_json::json;

use crate::common::{block_on, from_json};
use crate::handle::{self, impl_handle};
use crate::mem;
use crate::status::{self, FfiError, FsipStatus};

/// Replay protection callback: records `key` (`<jkt>:<jti>`) until `expires_unix`.
/// Returns 1 = new and stored, 0 = already seen **or** storage error
/// (then the request is rejected). May be called from several threads at once.
pub type FsipReplayFn = Option<
    unsafe extern "C" fn(
        user: *mut c_void,
        key: *const c_char,
        expires_unix: i64,
        now_unix: i64,
    ) -> i32,
>;

struct CallbackReplay {
    f: unsafe extern "C" fn(*mut c_void, *const c_char, i64, i64) -> i32,
    user: *mut c_void,
}

// SAFETY: the caller guarantees that the callback and `user` are thread-safe (docs).
unsafe impl Send for CallbackReplay {}
// SAFETY: as above.
unsafe impl Sync for CallbackReplay {}

impl ReplayCache for CallbackReplay {
    fn insert_new(&self, key: &str, expires_unix: i64, now_unix: i64) -> bool {
        let Ok(c) = CString::new(key) else {
            return false;
        };
        // SAFETY: caller's callback with a string valid for the duration of the call.
        unsafe { (self.f)(self.user, c.as_ptr(), expires_unix, now_unix) == 1 }
    }
}

fn replay_cache(f: FsipReplayFn, user: *mut c_void) -> Arc<dyn ReplayCache> {
    match f {
        Some(f) => Arc::new(CallbackReplay { f, user }),
        None => Arc::new(MemoryReplayCache::default()),
    }
}

fn auth_err(e: AuthError) -> FfiError {
    let status = match &e {
        AuthError::Dpop("proof reused") => FsipStatus::ErrReplay,
        AuthError::Config(_) => FsipStatus::ErrInvalidArgument,
        _ => FsipStatus::ErrAuth,
    };
    FfiError::new(status, e.to_string())
}

/// DPoP verifier with replay protection (opaque, thread-safe).
pub struct FsipDpopVerifier {
    magic: u64,
    pub(crate) inner: DpopVerifier,
}

impl_handle!(FsipDpopVerifier, DpopVerifier, 0x4653_4950_4450_5652);

/// Creates a DPoP verifier. `replay` NULL = built-in in-memory store
/// (single instance); for several processes connect a shared store
/// via callback. `max_age_secs`/`max_skew_secs` 0 = default (120/10 s);
/// capped at 300/60 s.
///
/// # Safety
/// `out` valid; the callback and `user` live as long as the verifier.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_dpop_verifier_new(
    replay: FsipReplayFn,
    user: *mut c_void,
    max_age_secs: i64,
    max_skew_secs: i64,
    out: *mut *mut FsipDpopVerifier,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        let d = DpopWindow::default();
        let w = DpopWindow {
            max_age: if max_age_secs == 0 {
                d.max_age
            } else {
                max_age_secs
            },
            max_skew: if max_skew_secs == 0 {
                d.max_skew
            } else {
                max_skew_secs
            },
        }
        .clamped();
        let h = FsipDpopVerifier::new_handle(DpopVerifier::new(replay_cache(replay, user), w));
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

/// Frees a DPoP verifier and sets `*v` to NULL.
///
/// # Safety
/// `v` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_dpop_verifier_free(v: *mut *mut FsipDpopVerifier) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(v) });
}

/// Fully verifies a DPoP proof (RFC 9449): `typ`, embedded JWK without a
/// private part, signature, `htm` = `method`, `htu` = `url` (normalized, without
/// query), `iat` within the window, `ath` = hash of `access_token`, thumbprint =
/// `expected_jkt` (from `cnf.jkt` of the verified token), `jti` not seen yet.
/// `FSIP_STATUS_ERR_REPLAY` on reuse, otherwise `FSIP_STATUS_ERR_AUTH`.
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_dpop_verify(
    v: *const FsipDpopVerifier,
    proof: *const c_char,
    method: *const c_char,
    url: *const c_char,
    access_token: *const c_char,
    expected_jkt: *const c_char,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let (dv, p, m, u, at, jkt) = unsafe {
            (
                handle::get(v)?,
                mem::string(proof, "proof")?,
                mem::string(method, "method")?,
                mem::string(url, "url")?,
                mem::string(access_token, "access_token")?,
                mem::string(expected_jkt, "expected_jkt")?,
            )
        };
        let now = fsip_protocol::UtcTime::now_system().unix();
        dv.inner
            .verify(
                p,
                &ProofContext {
                    method: m,
                    htu: u,
                    access_token: at,
                    expected_jkt: jkt,
                    now,
                },
            )
            .map_err(auth_err)
    })
}

/// Full request verification: token (JWKS) + binding (opaque, thread-safe).
pub struct FsipAuthenticator {
    magic: u64,
    pub(crate) inner: Authenticator,
}

impl_handle!(FsipAuthenticator, Authenticator, 0x4653_4950_4155_5448);

/// Creates a request verifier. `public_url` is the server's public address
/// (`https://…`; `http://` only for localhost, with a warning) – `htu` is
/// derived from it, never from `Host`. `issuer` = `iss`, `audiences` = allowed `aud`
/// (at least one), `jwks_json` = the issuer's keys (`{"keys": [...]}`).
/// `replay` as for `fsip_dpop_verifier_new`.
///
/// # Safety
/// Pointers as documented; free `out` with `fsip_authenticator_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_authenticator_new(
    public_url: *const c_char,
    issuer: *const c_char,
    audiences: *const *const c_char,
    n_audiences: usize,
    jwks_json: *const c_char,
    replay: FsipReplayFn,
    user: *mut c_void,
    out: *mut *mut FsipAuthenticator,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let (pu, iss, auds, jj) = unsafe {
            (
                mem::string(public_url, "public_url")?,
                mem::string(issuer, "issuer")?,
                mem::string_array(audiences, n_audiences, "audiences")?,
                mem::string(jwks_json, "jwks_json")?,
            )
        };
        let dev = fsip_server::transport::check_public_url(
            pu,
            fsip_server::transport::TransportMode::Development,
        )
        .map_err(|e| FfiError::arg(e.to_string()))?;
        if dev {
            fsip_server::transport::warn_development(pu);
        }
        let set: JwkSet = from_json(jj, "jwks_json")?;
        if set
            .keys
            .iter()
            .any(fsip_server::jose::Jwk::has_private_part)
        {
            return Err(FfiError::arg("jwks_json contains private keys"));
        }
        let tokens = TokenValidator::new(
            iss,
            auds.iter().map(|s| (*s).to_owned()).collect(),
            Arc::new(StaticJwks(set)),
        )
        .map_err(auth_err)?;
        let a = Authenticator::new(
            tokens,
            DpopVerifier::new(replay_cache(replay, user), DpopWindow::default()),
            Arc::new(NoMtls),
            pu,
            fsip_server::clock::system(),
        )
        .map_err(auth_err)?;
        // SAFETY: see function docs.
        unsafe { handle::write(out, FsipAuthenticator::new_handle(a)) }
    })
}

/// Frees a request verifier and sets `*a` to NULL.
///
/// # Safety
/// `a` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_authenticator_free(a: *mut *mut FsipAuthenticator) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(a) });
}

/// Verifies a request to `{me}`: `authorization` (header value `DPoP <token>`), `dpop`
/// (header value, NULL if missing), `method`, `path` (original path without query),
/// `cert_thumbprint` (mTLS, otherwise NULL). Checks the token (signature, `iss`, `aud`, `exp`,
/// `nbf`, `sub`) and binding (`cnf.jkt` + DPoP or `cnf.x5t#S256` + certificate);
/// unbound tokens and DPoP tokens used as Bearer are rejected. Writes the
/// identity `{"sub", "cnf": {"jkt"}, "token_exp", "scope", "groups", "name", "acr", "auth_time"}`.
///
/// # Safety
/// Pointers as documented; free `out_principal_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_authenticator_verify(
    a: *const FsipAuthenticator,
    authorization: *const c_char,
    dpop: *const c_char,
    method: *const c_char,
    path: *const c_char,
    cert_thumbprint: *const c_char,
    out_principal_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_principal_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let (au, az, dp, m, p, ct) = unsafe {
            (
                handle::get(a)?,
                mem::string(authorization, "authorization")?,
                mem::opt_string(dpop, "dpop")?,
                mem::string(method, "method")?,
                mem::string(path, "path")?,
                mem::opt_string(cert_thumbprint, "cert_thumbprint")?,
            )
        };
        if !p.starts_with('/') || p.contains('?') || p.contains('#') {
            return Err(FfiError::arg(
                "path: original path with leading / and without query",
            ));
        }
        let who = block_on(au.inner.verify_request(&RequestCredentials {
            authorization: az,
            dpop: dp,
            method: m,
            path: p,
            client_cert_thumbprint: ct,
        }))?
        .map_err(auth_err)?;
        let out = json!({
            "sub": who.sub,
            "cnf": who.cnf,
            "token_exp": who.token_exp,
            "scope": who.scope,
            "groups": who.groups,
            "name": who.display_name,
            "acr": who.acr,
            "auth_time": who.auth_time,
        });
        // SAFETY: see function docs.
        unsafe { mem::write_json(out_principal_json, &out) }
    })
}
