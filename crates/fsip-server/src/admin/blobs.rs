//! Writing the served files and the endpoints `blobs/missing` and
//! `PUT blobs/{path}` (spec §14 "Uploading").
//!
//! Only content-addressed files can be uploaded ([`fsip_admin::paths::classify`]);
//! the hash of the bytes MUST match the name. Such files are invisible to clients
//! until a snapshot points to them, so uploading can be resumed at any time
//! and is never a half state.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use fsip_admin::paths::{BlobKind, classify_scoped};
use fsip_admin::proto::{MissingRequest, MissingResponse};

use super::auth::{Need, audit_fail, audit_ok, authenticate};
use super::{Admin, MAX_BATCH, err};
use crate::blob::{BlobFuture, BlobPath, BlobStore, MemoryBlobStore};
use crate::error::ApiError;
use crate::store::{StoreError, StoreResult};

/// Future without a value.
pub type UnitFuture<'a> = Pin<Box<dyn Future<Output = StoreResult<()>> + Send + 'a>>;
/// Future with a boolean.
pub type BoolFuture<'a> = Pin<Box<dyn Future<Output = StoreResult<bool>> + Send + 'a>>;

/// Write access to the served files.
pub trait BlobWriter: Send + Sync {
    /// Does the file exist?
    fn exists<'a>(&'a self, path: &'a BlobPath) -> BoolFuture<'a>;
    /// Stores a file atomically (an existing one is replaced).
    fn put<'a>(&'a self, path: &'a BlobPath, bytes: Vec<u8>) -> UnitFuture<'a>;
}

/// Read and write a directory from `fsip publish` (`static_dir`).
#[derive(Debug, Clone)]
pub struct DirBlobs {
    root: PathBuf,
}

impl DirBlobs {
    /// For `root` (created if needed).
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    fn file(&self, path: &BlobPath) -> PathBuf {
        self.root.join(path.as_str())
    }
}

fn io(e: std::io::Error) -> StoreError {
    StoreError::Backend(e.to_string())
}

/// Creates missing folders readable for everyone (`0755`), even under the service's
/// `UMask=0077`: the files are public anyway, and tools of other users
/// (`fsip-serverd check` as administrator, a web server) should be able to read them.
fn create_public_dirs(dir: &Path) -> std::io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    if let Some(parent) = dir.parent() {
        create_public_dirs(parent)?;
    }
    match std::fs::create_dir(dir) {
        Ok(()) => set_mode(dir, 0o755),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && dir.is_dir() => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(unix)]
fn set_mode(p: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(_: &Path, _: u32) -> std::io::Result<()> {
    Ok(())
}

/// Writes atomically: temporary file in the same folder, `fsync`, rename; the file
/// is then readable for everyone (`0644`, public content).
/// Precompressed siblings (`.br`, `.zst`, `.gz`) of a replaced file are
/// deleted so that an old version is never served.
pub fn write_atomic(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = file
        .parent()
        .ok_or_else(|| std::io::Error::other("no folder"))?;
    create_public_dirs(dir)?;
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(
        ".{name}.{}.tmp",
        crate::store::admin::random_instance()
    ));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    set_mode(&tmp, 0o644)?;
    for ext in ["br", "zst", "gz"] {
        let _ = std::fs::remove_file(dir.join(format!("{name}.{ext}")));
    }
    std::fs::rename(&tmp, file).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

impl BlobStore for DirBlobs {
    fn get<'a>(&'a self, path: &'a BlobPath) -> BlobFuture<'a> {
        let f = self.file(path);
        Box::pin(async move {
            match tokio::fs::read(&f).await {
                Ok(b) => Ok(Some(b)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(io(e)),
            }
        })
    }
}

impl BlobWriter for DirBlobs {
    fn exists<'a>(&'a self, path: &'a BlobPath) -> BoolFuture<'a> {
        let f = self.file(path);
        Box::pin(async move { Ok(tokio::fs::metadata(&f).await.is_ok_and(|m| m.is_file())) })
    }

    fn put<'a>(&'a self, path: &'a BlobPath, bytes: Vec<u8>) -> UnitFuture<'a> {
        let f = self.file(path);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || write_atomic(&f, &bytes))
                .await
                .map_err(|e| StoreError::Backend(e.to_string()))?
                .map_err(io)
        })
    }
}

impl BlobWriter for MemoryBlobStore {
    fn exists<'a>(&'a self, path: &'a BlobPath) -> BoolFuture<'a> {
        Box::pin(async move { Ok(self.get(path).await?.is_some()) })
    }

    fn put<'a>(&'a self, path: &'a BlobPath, bytes: Vec<u8>) -> UnitFuture<'a> {
        let r = MemoryBlobStore::put(self, path.as_str(), bytes);
        Box::pin(async move { r })
    }
}

#[cfg(feature = "s3")]
impl BlobWriter for crate::blob::s3::S3BlobStore {
    fn exists<'a>(&'a self, path: &'a BlobPath) -> BoolFuture<'a> {
        Box::pin(async move { self.client().exists(path.as_str()).await })
    }

    fn put<'a>(&'a self, path: &'a BlobPath, bytes: Vec<u8>) -> UnitFuture<'a> {
        Box::pin(async move {
            let rel = path.as_str();
            let ct = if rel.ends_with(".json") {
                "application/json"
            } else {
                "application/octet-stream"
            };
            let cc = crate::statics::CacheClass::for_path(rel).header();
            self.client().put(rel, bytes, ct, cc).await
        })
    }
}

/// Reading and writing from one source.
pub fn pair<T: BlobStore + BlobWriter + 'static>(
    store: Arc<T>,
) -> (Arc<dyn BlobStore>, Arc<dyn BlobWriter>) {
    (store.clone(), store)
}

/// `POST {admin}/blobs/missing`.
pub async fn missing(State(st): State<Admin>, parts: Parts, body: Bytes) -> Response {
    let c = match authenticate(&st, &parts, &body, Need::Publish, "blobs.missing") {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let res = async {
        let req: MissingRequest =
            serde_json::from_slice(&body).map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
        if req.paths.len() > MAX_BATCH {
            return Err(err("too_large", 413, format!("at most {MAX_BATCH} paths")));
        }
        let mut out = Vec::new();
        for p in req.paths {
            let r = classify_scoped(
                &p,
                &st.cfg.pub_dir,
                &st.cfg.chunks_dir,
                st.cfg.realms_dir.as_deref(),
            )
            .ok_or_else(|| err("invalid_path", 400, format!("path not allowed: {p}")))?;
            let bp = BlobPath::parse(&r.path)
                .ok_or_else(|| err("invalid_path", 400, format!("path not allowed: {p}")))?;
            if !st.write.exists(&bp).await? {
                out.push(r.path);
            }
        }
        Ok::<_, ApiError>(MissingResponse { missing: out })
    }
    .await;
    match res {
        Ok(r) => Json(r).into_response(),
        Err(e) => {
            audit_fail(&st, &c, "blobs.missing", "", &e);
            e.into_response()
        }
    }
}

/// `PUT {admin}/blobs/{path}`: check the path, size, hash, then store.
pub async fn put_blob(
    State(st): State<Admin>,
    UrlPath(path): UrlPath<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let c = match authenticate(&st, &parts, &body, Need::Publish, "blobs.put") {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let res = async {
        let r = classify_scoped(
            &path,
            &st.cfg.pub_dir,
            &st.cfg.chunks_dir,
            st.cfg.realms_dir.as_deref(),
        )
        .ok_or_else(|| err("invalid_path", 400, format!("path not allowed: {path}")))?;
        let max = match r.kind {
            BlobKind::Meta(_) => st.cfg.max_meta,
            BlobKind::Asset | BlobKind::Chunk | BlobKind::Sealed | BlobKind::Members => {
                st.cfg.max_blob
            }
        };
        if body.len() as u64 > max {
            return Err(err(
                "too_large",
                413,
                format!("{} > {max} Bytes", body.len()),
            ));
        }
        if !r.hash.matches(&body) {
            return Err(err(
                "hash_mismatch",
                422,
                format!("SHA-256 of the bytes does not match {path}"),
            ));
        }
        match r.kind {
            // Signed file kinds are always DSSE envelopes.
            BlobKind::Meta(
                "snapshot" | "catalog" | "items" | "releases" | "layout" | "look" | "strings"
                | "search-index",
            ) => {
                fsip_protocol::Envelope::from_slice(&body).map_err(|e| {
                    err(
                        "invalid_signature",
                        422,
                        format!("not a DSSE envelope: {e}"),
                    )
                })?;
            }
            // Nodes, deltas, manifest heads and parts: at least JSON.
            BlobKind::Meta(_) => {
                serde_json::from_slice::<serde_json::Value>(&body)
                    .map_err(|e| err("inconsistent", 422, format!("not JSON: {e}")))?;
            }
            // Sealed: magic "FSP1" at the start (the content stays unreadable for the server).
            BlobKind::Sealed => {
                if !body.starts_with(fsip_protocol::spaces::SEALED_MAGIC) {
                    return Err(err("inconsistent", 422, "not a sealed piece".to_owned()));
                }
            }
            BlobKind::Asset | BlobKind::Chunk | BlobKind::Members => {}
        }
        let bp = BlobPath::parse(&r.path)
            .ok_or_else(|| err("invalid_path", 400, format!("path not allowed: {path}")))?;
        let existed = st.write.exists(&bp).await?;
        if !existed {
            st.write.put(&bp, body.to_vec()).await.map_err(|e| {
                st.ctx
                    .storage
                    .error(st.ctx.now(), format!("upload {}: {e}", bp.as_str()));
                err(
                    "storage",
                    500,
                    format!("{} could not be stored: {e}", bp.as_str()),
                )
            })?;
        }
        Ok::<_, ApiError>(existed)
    }
    .await;
    match res {
        Ok(existed) => {
            if !existed
                && !matches!(
                    classify_scoped(
                        &path,
                        &st.cfg.pub_dir,
                        &st.cfg.chunks_dir,
                        st.cfg.realms_dir.as_deref()
                    )
                    .map(|r| r.kind),
                    Some(BlobKind::Chunk)
                )
            {
                // Do not log chunks individually (thousands per release).
                audit_ok(&st, &c, "blobs.put", &path, "");
            }
            if existed {
                StatusCode::OK.into_response()
            } else {
                StatusCode::CREATED.into_response()
            }
        }
        Err(e) => {
            audit_fail(&st, &c, "blobs.put", &path, &e);
            e.into_response()
        }
    }
}
