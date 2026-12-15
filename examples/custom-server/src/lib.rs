//! A minimal custom FSIP server: files from a custom store (here the file system
//! via `tokio::fs`), state in SQLite, sign-in against a JWKS file.
//! The SDK takes care of all security requirements.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;

use fsip_protocol::{Envelope, ServerId};
use fsip_server::sdk::{
    AuthSetup, BlobFuture, BlobPath, BlobStore, BuildError, FsipServer, SdkBuilder, StaticJwks,
    Stores,
};

/// Custom store: reads published files from a folder.
/// The SDK has already checked the path (no `..`, no hidden files).
#[derive(Debug, Clone)]
pub struct FsBlobStore(pub PathBuf);

impl BlobStore for FsBlobStore {
    fn get<'a>(&'a self, path: &'a BlobPath) -> BlobFuture<'a> {
        Box::pin(async move {
            match tokio::fs::read(self.0.join(path.as_str())).await {
                Ok(b) => Ok(Some(b)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(fsip_server::sdk::StoreError::Backend(e.to_string())),
            }
        })
    }
}

/// Startup settings.
#[derive(Debug, Clone)]
pub struct Config {
    /// Folder from `fsip publish`.
    pub dir: PathBuf,
    /// Public address (`https://…`; `http://127.0.0.1:…` turns on development mode).
    pub public_url: String,
    /// Seed (32 bytes) of the `entitlements` role.
    pub entitlements_seed: [u8; 32],
    /// Issuer of the access tokens.
    pub issuer: String,
    /// JWKS of the issuer (JSON).
    pub jwks_json: String,
    /// SQLite file for entitlements and state (replay, rate limits, idempotency).
    pub database: PathBuf,
}

/// Startup error.
#[derive(Debug)]
pub enum StartError {
    /// Invalid input.
    Input(String),
    /// Mandatory check of the SDK.
    Build(BuildError),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Input(m) => f.write_str(m),
            Self::Build(e) => write!(f, "{e}"),
        }
    }
}

/// Builds the server (and checks the published root files).
pub async fn build(cfg: &Config) -> Result<FsipServer, StartError> {
    let input = |e: &dyn std::fmt::Display| StartError::Input(e.to_string());
    let root1 = std::fs::read(cfg.dir.join("fsip/pub/root/1.json")).map_err(|e| input(&e))?;
    let payload = Envelope::from_slice(&root1)
        .and_then(|e| e.payload_bytes())
        .map_err(|e| input(&e))?;
    let jwks = serde_json::from_str(&cfg.jwks_json).map_err(|e| input(&e))?;
    let stores = Stores::sqlite(&cfg.database).map_err(|e| input(&e))?;
    let mut b = SdkBuilder::new()
        .public_url(cfg.public_url.clone())
        .identity(
            ServerId::from_root1_payload(&payload),
            fsip_trust::KeyPair::from_secret_bytes(&cfg.entitlements_seed),
        )
        .auth(AuthSetup::jwks(
            cfg.issuer.clone(),
            vec![cfg.public_url.clone()],
            Arc::new(StaticJwks(jwks)),
        ))
        .stores(stores)
        .blob_store(
            Arc::new(FsBlobStore(cfg.dir.clone())),
            "/fsip/chunks",
            false,
        );
    if cfg.public_url.starts_with("http://") {
        b = b.development_mode(); // localhost only; the SDK checks and warns
    }
    b.build_checked().await.map_err(StartError::Build)
}
