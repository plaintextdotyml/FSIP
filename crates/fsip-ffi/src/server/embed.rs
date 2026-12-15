//! Embedded server: an existing C HTTP server passes requests to the SDK
//! (`fsip_server_handle`) and sends the response back. All obligations of the
//! Rust SDK apply unchanged (configuration like `fsip-serverd`, TOML).

use std::ffi::{CString, c_char};
use std::net::SocketAddr;
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderName, HeaderValue, Method, Request};
use tower::ServiceExt;

use crate::handle::{self, impl_handle};
use crate::mem;
use crate::status::{self, FfiError, FsipStatus};

/// Maximum size of a response passed through the C ABI.
const MAX_RESPONSE: usize = 64 * 1024 * 1024;
/// Maximum duration of a request.
const TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) struct Embedded {
    router: axum::Router,
    rt: tokio::runtime::Runtime,
}

/// Embedded FSIP server (opaque, thread-safe).
pub struct FsipServer {
    magic: u64,
    pub(crate) inner: Embedded,
}

impl_handle!(FsipServer, Embedded, 0x4653_4950_5352_5652);

pub(crate) struct ResponseData {
    status: u16,
    headers: Vec<(CString, CString)>,
    body: Vec<u8>,
}

/// Response of the embedded server (opaque, immutable).
pub struct FsipResponse {
    magic: u64,
    pub(crate) inner: ResponseData,
}

impl_handle!(FsipResponse, ResponseData, 0x4653_4950_5245_5350);

/// Creates a server from a configuration in `fsip-serverd` format (TOML,
/// see `deploy/fsip-serverd.example.toml`; `listen` is ignored). `passphrase`
/// (NULL allowed) opens sealed key files. Fails with
/// `FSIP_STATUS_ERR_INVALID_ARGUMENT` and a clear message if an obligation
/// is violated (no HTTPS without `development_mode`, key not in the root …).
///
/// # Safety
/// Pointers as documented; free `out` with `fsip_server_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_server_new(
    config_toml: *const c_char,
    passphrase: *const c_char,
    out: *mut *mut FsipServer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let (cfg, pw) = unsafe {
            (
                mem::string(config_toml, "config_toml")?,
                mem::opt_string(passphrase, "passphrase")?,
            )
        };
        let c: fsip_server::daemon::DaemonConfig =
            toml_from_str(cfg).map_err(|e| FfiError::parse(format!("configuration: {e}")))?;
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|e| FfiError::new(FsipStatus::ErrInternal, e.to_string()))?;
        // Build inside the runtime (stores and clocks may expect it).
        let server = rt
            .block_on(async { c.build_with_passphrase(pw) })
            .map_err(|e| FfiError::arg(e.to_string()))?;
        let h = FsipServer::new_handle(Embedded {
            router: server.router(),
            rt,
        });
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

fn toml_from_str(s: &str) -> Result<fsip_server::daemon::DaemonConfig, String> {
    fsip_server::daemon::DaemonConfig::from_toml(s).map_err(|e| e.to_string())
}

/// Frees the server and sets `*s` to NULL. Do not call concurrently with
/// `fsip_server_handle`.
///
/// # Safety
/// `s` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_server_free(s: *mut *mut FsipServer) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(s) });
}

/// Handles a request. `path` with query (e.g. `/fsip/me/session`), headers as
/// two arrays of equal length `n_headers`, body `body`/`body_len`, `remote_addr` =
/// caller address (`ip` or `ip:port`, for limits; NULL = unknown).
/// Event streams (SSE) are not supported here (`FSIP_STATUS_ERR_UNSUPPORTED`).
/// Thread-safe.
///
/// # Safety
/// Pointers as documented; free `out` with `fsip_response_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_server_handle(
    s: *const FsipServer,
    method: *const c_char,
    path: *const c_char,
    header_names: *const *const c_char,
    header_values: *const *const c_char,
    n_headers: usize,
    body: *const u8,
    body_len: usize,
    remote_addr: *const c_char,
    out: *mut *mut FsipResponse,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let (srv, m, p, names, values, b, ra) = unsafe {
            (
                handle::get(s)?,
                mem::string(method, "method")?,
                mem::string(path, "path")?,
                mem::string_array(header_names, n_headers, "header_names")?,
                mem::string_array(header_values, n_headers, "header_values")?,
                mem::bytes(body, body_len, "body")?,
                mem::opt_string(remote_addr, "remote_addr")?,
            )
        };
        if !p.starts_with('/') {
            return Err(FfiError::arg("path starts with /"));
        }
        let method = Method::from_bytes(m.as_bytes()).map_err(|_| FfiError::arg("method"))?;
        let mut req = Request::builder()
            .method(method)
            .uri(p)
            .body(Body::from(b.to_vec()))
            .map_err(|e| FfiError::arg(e.to_string()))?;
        for (n, v) in names.iter().zip(values.iter()) {
            let name = HeaderName::from_bytes(n.as_bytes())
                .map_err(|_| FfiError::arg(format!("Header-Name {n}")))?;
            let value = HeaderValue::from_str(v)
                .map_err(|_| FfiError::arg(format!("header value for {n}")))?;
            req.headers_mut().append(name, value);
        }
        let addr: SocketAddr = match ra {
            Some(a) => a
                .parse::<SocketAddr>()
                .or_else(|_| {
                    a.parse::<std::net::IpAddr>()
                        .map(|ip| SocketAddr::new(ip, 0))
                })
                .map_err(|_| FfiError::arg("remote_addr"))?,
            None => SocketAddr::from(([0, 0, 0, 0], 0)),
        };
        req.extensions_mut().insert(ConnectInfo(addr));
        let router = srv.inner.router.clone();
        let data = srv.inner.rt.block_on(async move {
            let resp = tokio::time::timeout(TIMEOUT, router.oneshot(req))
                .await
                .map_err(|_| FfiError::new(FsipStatus::ErrNetwork, "timeout"))?
                .map_err(|e| FfiError::new(FsipStatus::ErrInternal, e.to_string()))?;
            let is_sse = resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with("text/event-stream"));
            if is_sse {
                return Err(FfiError::new(
                    FsipStatus::ErrUnsupported,
                    "event streams (SSE) are not supported over the C ABI",
                ));
            }
            let status = resp.status().as_u16();
            let mut headers = Vec::new();
            for (k, v) in resp.headers() {
                let (Ok(k), Ok(v)) = (CString::new(k.as_str()), CString::new(v.as_bytes())) else {
                    continue;
                };
                headers.push((k, v));
            }
            let body = tokio::time::timeout(
                TIMEOUT,
                axum::body::to_bytes(resp.into_body(), MAX_RESPONSE),
            )
            .await
            .map_err(|_| FfiError::new(FsipStatus::ErrNetwork, "timeout"))?
            .map_err(|e| FfiError::new(FsipStatus::ErrTooLarge, e.to_string()))?;
            Ok(ResponseData {
                status,
                headers,
                body: body.to_vec(),
            })
        })?;
        // SAFETY: see function docs.
        unsafe { handle::write(out, FsipResponse::new_handle(data)) }
    })
}

/// Frees a response and sets `*r` to NULL.
///
/// # Safety
/// `r` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_response_free(r: *mut *mut FsipResponse) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(r) });
}

/// HTTP status, header count and body of the response. `out_body` points into the
/// response (do not free; valid until `fsip_response_free`).
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_response_get(
    r: *const FsipResponse,
    out_status: *mut u16,
    out_header_count: *mut usize,
    out_body: *mut *const u8,
    out_body_len: *mut usize,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let d = &unsafe { handle::get(r) }?.inner;
        // SAFETY: see function docs.
        unsafe {
            mem::write_out(out_status, d.status, "out_status")?;
            mem::write_out(out_header_count, d.headers.len(), "out_header_count")?;
            mem::write_out(out_body, d.body.as_ptr(), "out_body")?;
            mem::write_out(out_body_len, d.body.len(), "out_body_len")
        }
    })
}

/// Header `i` of the response. The pointers point into the response (do not free;
/// valid until `fsip_response_free`).
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_response_header(
    r: *const FsipResponse,
    i: usize,
    out_name: *mut *const c_char,
    out_value: *mut *const c_char,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let d = &unsafe { handle::get(r) }?.inner;
        let (k, v) = d
            .headers
            .get(i)
            .ok_or_else(|| FfiError::arg(format!("header {i} does not exist")))?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_out(out_name, k.as_ptr(), "out_name")?;
            mem::write_out(out_value, v.as_ptr(), "out_value")
        }
    })
}
