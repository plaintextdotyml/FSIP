//! Client-side sign-in: PKCE, DPoP keys and proofs, token response.
//! HTTP traffic with the authorization server stays with the caller.

use std::ffi::c_char;

use fsip_auth::DpopKey;
use fsip_auth::pkce::{Pkce, challenge_s256};
use serde_json::json;

use crate::handle::{self, impl_handle};
use crate::mem;
use crate::status::{self, FfiError, FsipStatus};

/// Creates PKCE (RFC 7636, S256): keep `verifier` secret, send `challenge` to the
/// authorization server. Thread-safe.
///
/// # Safety
/// Outputs valid; free with `fsip_string_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_pkce_generate(
    out_verifier: *mut *mut c_char,
    out_challenge: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe {
        mem::reset_string(out_verifier);
        mem::reset_string(out_challenge);
    }
    status::run(|| {
        if out_verifier.is_null() || out_challenge.is_null() {
            return Err(FfiError::new(FsipStatus::ErrNull, "output is NULL"));
        }
        let p = Pkce::generate();
        // SAFETY: see function docs.
        unsafe {
            mem::write_string(out_verifier, p.verifier().to_owned())?;
            mem::write_string(out_challenge, p.challenge().to_owned())
        }
    })
}

/// S256 challenge for a verifier (43–128 characters, RFC 7636). Thread-safe.
///
/// # Safety
/// Pointers as documented; free `out`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_pkce_challenge(
    verifier: *const c_char,
    out: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out) };
    status::run(|| {
        // SAFETY: see function docs.
        let v = unsafe { mem::string(verifier, "verifier") }?;
        let ok = (43..=128).contains(&v.len())
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b));
        if !ok {
            return Err(FfiError::arg(
                "PKCE verifier: 43–128 characters [A-Za-z0-9-._~]",
            ));
        }
        // SAFETY: see function docs.
        unsafe { mem::write_string(out, challenge_s256(v)) }
    })
}

/// DPoP key (P-256, opaque, immutable, thread-safe).
pub struct FsipDpopKey {
    magic: u64,
    pub(crate) inner: DpopKey,
}

impl_handle!(FsipDpopKey, DpopKey, 0x4653_4950_4450_4b59);

/// Creates a new DPoP key.
///
/// # Safety
/// `out` valid; free with `fsip_dpop_key_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_dpop_key_generate(out: *mut *mut FsipDpopKey) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        let h = FsipDpopKey::new_handle(DpopKey::generate());
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

/// Loads a key from `fsip_dpop_key_export` (Base64, secret).
///
/// # Safety
/// Pointers as documented; free `out`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_dpop_key_import(
    secret_b64: *const c_char,
    out: *mut *mut FsipDpopKey,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let s = unsafe { mem::string(secret_b64, "secret_b64") }?;
        let h = FsipDpopKey::new_handle(DpopKey::from_secret_b64(s)?);
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

/// Frees a DPoP key and sets `*k` to NULL.
///
/// # Safety
/// `k` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_dpop_key_free(k: *mut *mut FsipDpopKey) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(k) });
}

/// Secret part for storage in the system keychain (Base64).
/// Overwrite and free the result after use.
///
/// # Safety
/// Pointers as documented; free `out`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_dpop_key_export(
    k: *const FsipDpopKey,
    out: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out) };
    status::run(|| {
        // SAFETY: see function docs.
        let key = unsafe { handle::get(k) }?;
        // SAFETY: see function docs.
        unsafe { mem::write_string(out, key.inner.to_secret_b64().to_string()) }
    })
}

/// Thumbprint (RFC 7638, `cnf.jkt`) and public JWK as JSON.
///
/// # Safety
/// Pointers as documented; free the outputs (`out_jwk` may be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_dpop_key_public(
    k: *const FsipDpopKey,
    out_jkt: *mut *mut c_char,
    out_jwk: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe {
        mem::reset_string(out_jkt);
        mem::reset_string(out_jwk);
    }
    status::run(|| {
        // SAFETY: see function docs.
        let key = unsafe { handle::get(k) }?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_string(out_jkt, key.inner.thumbprint())?;
            if !out_jwk.is_null() {
                mem::write_string(out_jwk, key.inner.public_jwk().to_string())?;
            }
        }
        Ok(())
    })
}

/// DPoP proof (RFC 9449) for `method` + `url` (query/fragment dropped),
/// with `ath` for `access_token` (NULL at the token endpoint) and optional `nonce`.
/// `iat` = now. Every call creates a new `jti`. Thread-safe.
///
/// # Safety
/// Pointers as documented; free `out_proof`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_dpop_proof(
    k: *const FsipDpopKey,
    method: *const c_char,
    url: *const c_char,
    access_token: *const c_char,
    nonce: *const c_char,
    out_proof: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_proof) };
    status::run(|| {
        // SAFETY: see function docs.
        let (key, m, u, at, n) = unsafe {
            (
                handle::get(k)?,
                mem::string(method, "method")?,
                mem::string(url, "url")?,
                mem::opt_string(access_token, "access_token")?,
                mem::opt_string(nonce, "nonce")?,
            )
        };
        if m.is_empty() || !m.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(FfiError::arg("method: e.g. GET or POST"));
        }
        let now = fsip_protocol::UtcTime::now_system().unix();
        let p = key.inner.proof(m, u, at, n, now)?;
        // SAFETY: see function docs.
        unsafe { mem::write_string(out_proof, p) }
    })
}

/// Parses the token endpoint response (code exchange or refresh). Requires
/// `token_type: DPoP`. Writes `{"access_token", "expires_at", "refresh_token", "scope"}`
/// (`expires_at` in Unix seconds). The result contains secrets: overwrite and
/// free after use. Thread-safe.
///
/// # Safety
/// Pointers as documented; free `out_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_token_response_parse(
    body: *const u8,
    len: usize,
    out_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let b = unsafe { mem::bytes(body, len, "body") }?;
        let now = fsip_protocol::UtcTime::now_system().unix();
        let t = fsip_auth::token::parse_token_response(b, now)?;
        let out = json!({
            "access_token": t.access_token.as_str(),
            "expires_at": t.expires_at,
            "refresh_token": t.refresh_token.as_ref().map(|r| r.as_str()),
            "scope": t.scope,
        });
        // SAFETY: see function docs.
        unsafe { mem::write_string(out_json, out.to_string()) }
    })
}
