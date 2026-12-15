//! HTTP client for `admin@1` and uploading an `fsip publish` folder.
//!
//! Every request is signed ([`crate::sig`]); the signed path is **relative to
//! `{admin}`** (`/info`, `/blobs/missing`), so reverse proxy prefixes change
//! nothing. The client never follows redirects.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use fsip_protocol::{Envelope, Sha256Hash};
use fsip_trust::KeyPair;
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::paths::BlobKind;
use crate::proto::*;
use crate::sig;

/// Client errors.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// Network or TLS.
    #[error("connection: {0}")]
    Http(String),
    /// Server response with problem details.
    #[error("{status} {code}: {detail}")]
    Status {
        /// HTTP-Status.
        status: u16,
        /// `fsip_code`.
        code: String,
        /// Explanation.
        detail: String,
    },
    /// File.
    #[error("{path}: {err}")]
    Io {
        /// Path.
        path: PathBuf,
        /// Error.
        err: std::io::Error,
    },
    /// Unexpected data.
    #[error("{0}")]
    Protocol(String),
}

impl ClientError {
    /// `fsip_code` of a server response.
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Status { code, .. } => Some(code),
            _ => None,
        }
    }
}

/// Result.
pub type Result<T> = std::result::Result<T, ClientError>;

fn http_err(e: reqwest::Error) -> ClientError {
    ClientError::Http(e.to_string())
}

/// An admin tool connected to a server.
#[derive(Debug)]
pub struct AdminClient {
    base: String,
    http: reqwest::Client,
    key: KeyPair,
    instance: String,
}

/// HTTP client without redirects, with timeouts.
pub fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .user_agent(concat!("fsip-admin/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(http_err)
}

/// Normalizes the base URL: `https://…` (or `http://` for this machine),
/// without a trailing slash, without a query.
pub fn normalize_base(base: &str) -> Result<String> {
    let b = base.trim().trim_end_matches('/');
    let local = ["http://localhost", "http://127.0.0.1", "http://[::1]"]
        .iter()
        .any(|p| b == *p || b.starts_with(&format!("{p}:")) || b.starts_with(&format!("{p}/")));
    if !(b.starts_with("https://") || local) || b.contains(['?', '#', ' ']) {
        return Err(ClientError::Protocol(format!(
            "{base}: URL must start with https:// (http:// only for this machine)"
        )));
    }
    Ok(b.to_owned())
}

async fn problem(resp: reqwest::Response) -> ClientError {
    let status = resp.status().as_u16();
    let v: serde_json::Value = resp.json().await.unwrap_or_default();
    ClientError::Status {
        status,
        code: v["fsip_code"].as_str().unwrap_or("unknown").to_owned(),
        detail: v["detail"]
            .as_str()
            .or_else(|| v["title"].as_str())
            .unwrap_or_default()
            .to_owned(),
    }
}

/// `GET {admin}/hello` without authentication.
pub async fn hello(http: &reqwest::Client, base: &str) -> Result<Hello> {
    let base = normalize_base(base)?;
    let r = http
        .get(format!("{base}/hello"))
        .send()
        .await
        .map_err(http_err)?;
    if !r.status().is_success() {
        return Err(problem(r).await);
    }
    let h: Hello = r.json().await.map_err(http_err)?;
    if h.module != crate::MODULE {
        return Err(ClientError::Protocol(format!(
            "server speaks {} instead of {}",
            h.module,
            crate::MODULE
        )));
    }
    Ok(h)
}

impl AdminClient {
    /// Connects (reads `instance` via `hello`).
    pub async fn connect(base: &str, key: KeyPair) -> Result<Self> {
        let http = http_client()?;
        let h = hello(&http, base).await?;
        Ok(Self {
            base: normalize_base(base)?,
            http,
            key,
            instance: h.instance,
        })
    }

    /// Pairs a new admin key with a pairing code.
    pub async fn pair(
        base: &str,
        key: KeyPair,
        code: &str,
        name: &str,
    ) -> Result<(Self, PairResponse)> {
        let c = Self::connect(base, key).await?;
        let body = PairRequest {
            code: code.trim().to_owned(),
            name: name.to_owned(),
            public: sig::public_b64(&c.key),
        };
        let resp: PairResponse = c.json(Method::POST, "/pair", Some(&body)).await?;
        if resp.key_id != c.key.key_id().to_string() {
            return Err(ClientError::Protocol(
                "server confirms a different key".into(),
            ));
        }
        Ok((c, resp))
    }

    /// Base address.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Server instance ID.
    pub fn instance(&self) -> &str {
        &self.instance
    }

    /// Own key ID.
    pub fn key_id(&self) -> String {
        self.key.key_id().to_string()
    }

    async fn send(
        &self,
        method: Method,
        rel: &str,
        body: Vec<u8>,
        content_type: &str,
    ) -> Result<reqwest::Response> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let auth = sig::sign_request(&self.key, &self.instance, method.as_str(), rel, &body, now);
        let r = self
            .http
            .request(method, format!("{}{rel}", self.base))
            .header(reqwest::header::AUTHORIZATION, auth)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(body)
            .send()
            .await
            .map_err(http_err)?;
        if r.status().is_success() {
            Ok(r)
        } else {
            Err(problem(r).await)
        }
    }

    async fn json<T: DeserializeOwned, B: Serialize>(
        &self,
        method: Method,
        rel: &str,
        body: Option<&B>,
    ) -> Result<T> {
        let bytes = match body {
            Some(b) => serde_json::to_vec(b).map_err(|e| ClientError::Protocol(e.to_string()))?,
            None => Vec::new(),
        };
        let r = self.send(method, rel, bytes, "application/json").await?;
        if r.status() == StatusCode::NO_CONTENT {
            return serde_json::from_value(serde_json::Value::Null)
                .map_err(|e| ClientError::Protocol(e.to_string()));
        }
        r.json().await.map_err(http_err)
    }

    /// Public file of the server without authentication (`public_url` from `info`).
    pub async fn fetch_public(&self, public_url: &str, rel: &str) -> Result<Vec<u8>> {
        let url = format!(
            "{}/{}",
            public_url.trim_end_matches('/'),
            rel.trim_start_matches('/')
        );
        let r = self.http.get(&url).send().await.map_err(http_err)?;
        if !r.status().is_success() {
            return Err(ClientError::Protocol(format!("{url}: {}", r.status())));
        }
        let b = r.bytes().await.map_err(http_err)?;
        if b.len() > 8 * 1024 * 1024 {
            return Err(ClientError::Protocol(format!("{url}: too large")));
        }
        Ok(b.to_vec())
    }

    /// `GET {admin}/info`.
    pub async fn info(&self) -> Result<Info> {
        self.json::<_, ()>(Method::GET, "/info", None).await
    }

    /// Which paths is the server missing?
    pub async fn missing(&self, paths: Vec<String>) -> Result<Vec<String>> {
        let r: MissingResponse = self
            .json(
                Method::POST,
                "/blobs/missing",
                Some(&MissingRequest { paths }),
            )
            .await?;
        Ok(r.missing)
    }

    /// Uploads a content-addressed file.
    pub async fn put_blob(&self, path: &str, bytes: Vec<u8>) -> Result<()> {
        self.send(
            Method::PUT,
            &format!("/blobs/{path}"),
            bytes,
            "application/octet-stream",
        )
        .await
        .map(|_| ())
    }

    /// Publishes (or checks with `dry_run`).
    pub async fn publish(&self, req: &PublishRequest) -> Result<PublishReport> {
        self.json(Method::POST, "/publish", Some(req)).await
    }

    /// Admin keys.
    pub async fn keys(&self) -> Result<Vec<AdminKeyInfo>> {
        self.json::<_, ()>(Method::GET, "/keys", None).await
    }

    /// Add a key.
    pub async fn add_key(&self, req: &AddKeyRequest) -> Result<AdminKeyInfo> {
        self.json(Method::POST, "/keys", Some(req)).await
    }

    /// Remove a key.
    pub async fn remove_key(&self, key_id: &str) -> Result<()> {
        self.send(
            Method::DELETE,
            &format!("/keys/{key_id}"),
            Vec::new(),
            "application/json",
        )
        .await
        .map(|_| ())
    }

    /// Create a pairing code.
    pub async fn pairing_code(&self, req: &PairingCodeRequest) -> Result<PairingCodeResponse> {
        self.json(Method::POST, "/pairing-codes", Some(req)).await
    }

    /// Audit log from `after`.
    pub async fn audit(&self, after: u64, limit: u32) -> Result<AuditPage> {
        self.json::<_, ()>(
            Method::GET,
            &format!("/audit?after={after}&limit={limit}"),
            None,
        )
        .await
    }

    /// Runtime details of the server program (`GET {admin}/status`).
    pub async fn status(&self) -> Result<RuntimeStatus> {
        self.json::<_, ()>(Method::GET, "/status", None).await
    }

    /// Statistics.
    pub async fn stats(&self) -> Result<Stats> {
        self.json::<_, ()>(Method::GET, "/stats", None).await
    }

    /// Entitlements of an account.
    pub async fn entitlements(&self, sub: &str) -> Result<EntitlementsView> {
        self.json::<_, ()>(Method::GET, &format!("/entitlements/{}", enc(sub)), None)
            .await
    }

    /// Grant an entitlement.
    pub async fn grant(
        &self,
        sub: &str,
        item: &str,
        req: &GrantRequest,
    ) -> Result<EntitlementsView> {
        self.json(
            Method::PUT,
            &format!("/entitlements/{}/{}", enc(sub), enc(item)),
            Some(req),
        )
        .await
    }

    /// End an entitlement.
    pub async fn revoke(&self, sub: &str, item: &str, reason: &str) -> Result<EntitlementsView> {
        self.json(
            Method::DELETE,
            &format!("/entitlements/{}/{}", enc(sub), enc(item)),
            Some(&RevokeRequest {
                reason: reason.to_owned(),
            }),
        )
        .await
    }

    /// Create redeem codes.
    pub async fn redeem_codes(&self, req: &RedeemCodesRequest) -> Result<RedeemCodesResponse> {
        self.json(Method::POST, "/redeem-codes", Some(req)).await
    }

    /// `GET {admin}/redeem-codes`: batches with counters (never the codes).
    pub async fn redeem_batches(&self) -> Result<RedeemBatchList> {
        self.json::<_, ()>(Method::GET, "/redeem-codes", None).await
    }

    /// `POST {admin}/redeem-codes/{id}/revoke`.
    pub async fn redeem_revoke(
        &self,
        batch: &str,
        req: &RedeemRevokeRequest,
    ) -> Result<RedeemRevokeResponse> {
        let path = format!("/redeem-codes/{}/revoke", enc(batch));
        self.json(Method::POST, &path, Some(req)).await
    }

    /// Reports.
    pub async fn reports(&self) -> Result<ReportList> {
        self.json::<_, ()>(Method::GET, "/reports", None).await
    }

    /// Handle a report.
    pub async fn update_report(&self, id: &str, upd: &ReportUpdate) -> Result<ReportView> {
        self.json(Method::POST, &format!("/reports/{}", enc(id)), Some(upd))
            .await
    }

    /// Moderation: queue (`state`: `pending`, `reported`, `published`, `removed`,
    /// `restricted`).
    pub async fn feedback_queue(&self, state: Option<&str>) -> Result<serde_json::Value> {
        let path = match state {
            Some(s) => format!("/feedback?state={}", enc(s)),
            None => "/feedback".into(),
        };
        self.json::<_, ()>(Method::GET, &path, None).await
    }

    /// Moderation: decision on a post (required fields: reason, reference, facts).
    pub async fn feedback_decision(
        &self,
        id: &str,
        req: &fsip_protocol::feedback::DecisionRequest,
    ) -> Result<fsip_protocol::feedback::Decision> {
        self.json(
            Method::POST,
            &format!("/feedback/{}/decision", enc(id)),
            Some(req),
        )
        .await
    }

    /// Moderation: keep or approve a post.
    pub async fn feedback_keep(&self, id: &str) -> Result<serde_json::Value> {
        self.json::<_, ()>(Method::POST, &format!("/feedback/{}/keep", enc(id)), None)
            .await
    }

    /// Moderation: the store's reply.
    pub async fn feedback_reply(&self, id: &str, req: &FeedbackReply) -> Result<serde_json::Value> {
        self.json(
            Method::POST,
            &format!("/feedback/{}/reply", enc(id)),
            Some(req),
        )
        .await
    }

    /// Write the confirmed duties checklist to the audit log.
    pub async fn feedback_duties(&self, req: &FeedbackDuties) -> Result<serde_json::Value> {
        self.json(Method::POST, "/feedback/duties", Some(req)).await
    }

    /// Moderation: open appeals.
    pub async fn feedback_appeals(&self) -> Result<serde_json::Value> {
        self.json::<_, ()>(Method::GET, "/feedback/appeals", None)
            .await
    }

    /// Moderation: decide on an appeal.
    pub async fn feedback_resolve(
        &self,
        id: &str,
        req: &AppealResolution,
    ) -> Result<fsip_protocol::feedback::Decision> {
        self.json(
            Method::POST,
            &format!("/feedback/appeals/{}", enc(id)),
            Some(req),
        )
        .await
    }

    /// Numbers for a transparency report.
    pub async fn feedback_stats(&self) -> Result<serde_json::Value> {
        self.json::<_, ()>(Method::GET, "/feedback/stats", None)
            .await
    }

    /// Store area keys (level "server").
    pub async fn put_space_keys(&self, id: &str, req: &SpaceKeysPut) -> Result<serde_json::Value> {
        self.json(Method::PUT, &format!("/spaces/{}/keys", enc(id)), Some(req))
            .await
    }

    /// Write a confirmation for a high-risk country to the audit log.
    pub async fn acknowledge_market(&self, req: &MarketAcknowledge) -> Result<MarketAcknowledged> {
        self.json(Method::POST, "/markets/acknowledge", Some(req))
            .await
    }

    /// Create or change an offer.
    pub async fn put_offer(&self, id: &str, offer: &OfferPut) -> Result<()> {
        let body = serde_json::to_vec(offer).map_err(|e| ClientError::Protocol(e.to_string()))?;
        self.send(
            Method::PUT,
            &format!("/offers/{}", enc(id)),
            body,
            "application/json",
        )
        .await
        .map(|_| ())
    }
}

/// Percent-encoding for a path segment (only unreserved characters stay).
pub fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Upload progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Sync: what is the server missing?
    Checking,
    /// Uploading the missing files.
    Uploading,
    /// Checking and publishing.
    Publishing,
}

/// Stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Phase.
    pub phase: Phase,
    /// Files done.
    pub done: usize,
    /// Total files (in this phase).
    pub total: usize,
    /// Of which chunks (new).
    pub new_chunks: usize,
    /// Total chunks in the state.
    pub all_chunks: usize,
    /// Uploaded bytes.
    pub bytes: u64,
    /// Bytes to load.
    pub bytes_total: u64,
}

/// Result of [`push_dir`].
#[derive(Debug, Clone, Default)]
pub struct PushReport {
    /// Uploaded files.
    pub uploaded: usize,
    /// Of which chunks.
    pub uploaded_chunks: usize,
    /// Already present.
    pub skipped: usize,
    /// Total chunks.
    pub all_chunks: usize,
    /// Uploaded bytes.
    pub bytes: u64,
    /// Result of the publication.
    pub publish: PublishReport,
}

/// Options for [`push_dir`].
#[derive(Default)]
pub struct PushOptions {
    /// Check only (files are uploaded anyway; they are invisible).
    pub dry_run: bool,
    /// Hash of the snapshot root; otherwise from `timestamp.json` or the highest root in the folder.
    pub snapshot: Option<Sha256Hash>,
    /// Concurrent uploads (1–8, default 4).
    pub parallel: usize,
    /// Progress.
    pub progress: Option<Box<dyn Fn(Progress) + Send + Sync>>,
}

impl std::fmt::Debug for PushOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushOptions")
            .field("dry_run", &self.dry_run)
            .field("snapshot", &self.snapshot)
            .finish_non_exhaustive()
    }
}

fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) -> Result<()> {
    let rd = std::fs::read_dir(dir).map_err(|err| ClientError::Io {
        path: dir.to_path_buf(),
        err,
    })?;
    for e in rd {
        let e = e.map_err(|err| ClientError::Io {
            path: dir.to_path_buf(),
            err,
        })?;
        let p = e.path();
        let ft = e.file_type().map_err(|err| ClientError::Io {
            path: p.clone(),
            err,
        })?;
        if ft.is_dir() {
            walk(&p, root, out)?;
        } else if ft.is_file() {
            if let Ok(rel) = p.strip_prefix(root) {
                let rel: Vec<String> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect();
                out.push(rel.join("/"));
            }
        }
    }
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|err| ClientError::Io {
        path: path.to_path_buf(),
        err,
    })
}

fn payload<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let env = Envelope::from_slice(bytes).map_err(|e| ClientError::Protocol(e.to_string()))?;
    let p = env
        .payload_bytes()
        .map_err(|e| ClientError::Protocol(e.to_string()))?;
    serde_json::from_slice(&p).map_err(|e| ClientError::Protocol(e.to_string()))
}

/// Finds the snapshot root: from `timestamp.json`, otherwise the highest version in the folder.
fn find_snapshot(out: &Path, pub_dir: &str) -> Result<Sha256Hash> {
    if let Ok(bytes) = std::fs::read(out.join(pub_dir).join("timestamp.json")) {
        let ts: fsip_protocol::Timestamp = payload(&bytes)?;
        return Ok(ts.snapshot.hash);
    }
    let dir = out.join(pub_dir).join("snapshot");
    let mut best: Option<(u64, Sha256Hash)> = None;
    for e in std::fs::read_dir(&dir).map_err(|err| ClientError::Io {
        path: dir.clone(),
        err,
    })? {
        let Ok(e) = e else { continue };
        let bytes = read(&e.path())?;
        let snap: fsip_protocol::Snapshot = payload(&bytes)?;
        if best.as_ref().is_none_or(|(v, _)| snap.version > *v) {
            best = Some((snap.version, Sha256Hash::of(&bytes)));
        }
    }
    best.map(|(_, h)| h)
        .ok_or_else(|| ClientError::Protocol("no snapshot in the folder".into()))
}

/// Folder in the output folder with files the server should sign or replace
/// (pointer payloads without signature, `{}` for withdrawn links). Never uploaded.
pub const SCOPED_DIR: &str = ".fsip-scoped";

/// Uploads a folder created by `fsip publish` and publishes it:
/// missing content-addressed files, then new root versions, the server manifest
/// and (if the server does not sign it itself) the timestamp in one step.
pub async fn push_dir(
    client: Arc<AdminClient>,
    out: &Path,
    opts: PushOptions,
) -> Result<PushReport> {
    let info = client.info().await?;
    if !info.role.can_publish() {
        return Err(ClientError::Protocol(format!(
            "role {} may not publish",
            info.role.as_str()
        )));
    }
    let report = |p: Progress| {
        if let Some(f) = &opts.progress {
            f(p);
        }
    };
    let mut files = Vec::new();
    walk(out, out, &mut files)?;
    files.sort();
    let blobs: Vec<_> = files
        .iter()
        .filter_map(|f| {
            crate::paths::classify_scoped(
                f,
                &info.pub_dir,
                &info.chunks_dir,
                info.realms_dir.as_deref(),
            )
        })
        .collect();
    let all_chunks = blobs.iter().filter(|b| b.kind == BlobKind::Chunk).count();
    let mut missing = Vec::new();
    let batch = info.limits.max_batch.clamp(1, 10_000);
    let mut checked = 0;
    for part in blobs.chunks(batch) {
        missing.extend(
            client
                .missing(part.iter().map(|b| b.path.clone()).collect())
                .await?,
        );
        checked += part.len();
        report(Progress {
            phase: Phase::Checking,
            done: checked,
            total: blobs.len(),
            new_chunks: 0,
            all_chunks,
            bytes: 0,
            bytes_total: 0,
        });
    }
    // Metadata last, chunks first (an abort leaves only invisible files behind).
    let rank = |p: &String| match crate::paths::classify_scoped(
        p,
        &info.pub_dir,
        &info.chunks_dir,
        info.realms_dir.as_deref(),
    )
    .map(|b| b.kind)
    {
        Some(BlobKind::Chunk) => 0,
        Some(BlobKind::Asset) => 1,
        Some(BlobKind::Meta("snapshot")) => 3,
        _ => 2,
    };
    missing.sort_by_key(|p| (rank(p), p.clone()));
    let mut bytes_total = 0;
    for m in &missing {
        bytes_total += std::fs::metadata(out.join(m)).map_or(0, |md| md.len());
    }
    let new_chunks = missing.iter().filter(|p| rank(p) == 0).count();
    let mut rep = PushReport {
        skipped: blobs.len() - missing.len(),
        all_chunks,
        ..PushReport::default()
    };
    let parallel = if opts.parallel == 0 {
        4
    } else {
        opts.parallel.clamp(1, 8)
    };
    let mut set = tokio::task::JoinSet::new();
    let mut queue = missing.into_iter();
    let total = queue.len();
    loop {
        while set.len() < parallel {
            let Some(rel) = queue.next() else { break };
            let bytes = read(&out.join(&rel))?;
            let c = client.clone();
            set.spawn(async move {
                let n = bytes.len() as u64;
                c.put_blob(&rel, bytes).await.map(|()| n)
            });
        }
        let Some(res) = set.join_next().await else {
            break;
        };
        let n = res.map_err(|e| ClientError::Protocol(e.to_string()))??;
        rep.uploaded += 1;
        rep.bytes += n;
        report(Progress {
            phase: Phase::Uploading,
            done: rep.uploaded,
            total,
            new_chunks,
            all_chunks,
            bytes: rep.bytes,
            bytes_total,
        });
    }
    rep.uploaded_chunks = new_chunks;

    // Publish.
    report(Progress {
        phase: Phase::Publishing,
        done: 0,
        total: 1,
        new_chunks,
        all_chunks,
        bytes: rep.bytes,
        bytes_total,
    });
    let pub_dir = out.join(&info.pub_dir);
    let mut roots = Vec::new();
    let mut n = info.versions.root + 1;
    while let Ok(b) = std::fs::read(pub_dir.join("root").join(format!("{n}.json"))) {
        roots.push(STANDARD.encode(b));
        n += 1;
    }
    if info.versions.root > 0
        && !pub_dir
            .join("root")
            .join(format!("{}.json", info.versions.root))
            .exists()
    {
        return Err(ClientError::Protocol(format!(
            "server has root v{}, this folder does not; update the project first",
            info.versions.root
        )));
    }
    let manifest = read(&out.join(".well-known/fsip.json"))?;
    let snapshot = match opts.snapshot {
        Some(h) => h,
        None => find_snapshot(out, &info.pub_dir)?,
    };
    // Does the server sign? What counts is the newest root after this publication.
    let latest_root: Option<fsip_protocol::Root> =
        std::fs::read(pub_dir.join("root").join(format!("{}.json", n - 1)))
            .ok()
            .and_then(|b| payload(&b).ok());
    let server_signs = info.online.iter().any(|k| {
        k.role == "timestamp"
            && (k.in_root
                || latest_root.as_ref().is_some_and(|r| {
                    r.roles
                        .timestamp
                        .keyids
                        .iter()
                        .any(|id| id.to_string() == k.key_id)
                }))
    });
    let timestamp = if server_signs {
        None
    } else {
        Some(STANDARD.encode(read(&pub_dir.join("timestamp.json"))?))
    };
    // Access areas: link files and pointers in their place; what the server should sign
    // (or replace: withdrawn links) lives under `SCOPED_DIR` and wins.
    let mut scoped: std::collections::BTreeMap<String, Vec<u8>> = std::collections::BTreeMap::new();
    let mut any_scoped = false;
    for f in &files {
        let (rel, over) = match f.strip_prefix(&format!("{SCOPED_DIR}/")) {
            Some(r) => (r, true),
            None => (f.as_str(), false),
        };
        if over {
            any_scoped = true;
        }
        if crate::paths::scoped_file(rel, &info.pub_dir, info.realms_dir.as_deref()).is_none() {
            continue;
        }
        any_scoped = true;
        if over || !scoped.contains_key(rel) {
            scoped.insert(rel.to_owned(), read(&out.join(f))?);
        }
    }
    let scoped_files: Vec<ScopedUpload> = scoped
        .into_iter()
        .map(|(path, data)| ScopedUpload {
            path,
            data: STANDARD.encode(data),
        })
        .collect();
    rep.publish = client
        .publish(&PublishRequest {
            roots,
            manifest: STANDARD.encode(manifest),
            snapshot: snapshot.to_string(),
            timestamp,
            dry_run: opts.dry_run,
            files: scoped_files,
            scoped_complete: any_scoped || out.join(SCOPED_DIR).exists(),
        })
        .await?;
    report(Progress {
        phase: Phase::Publishing,
        done: 1,
        total: 1,
        new_chunks,
        all_chunks,
        bytes: rep.bytes,
        bytes_total,
    });
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(
            normalize_base("https://a.example/adm/").unwrap(),
            "https://a.example/adm"
        );
        assert!(normalize_base("http://a.example").is_err());
        assert!(normalize_base("http://127.0.0.1:9").is_ok());
        assert!(normalize_base("http://localhost.evil").is_err());
        assert_eq!(enc("a b/ä"), "a%20b%2F%C3%A4");
    }
}
