//! `[blobs]`: files from `fsip publish` in an S3-compatible object storage
//! instead of `static_dir`.

use std::path::PathBuf;

use serde::Deserialize;

use super::{ConfigError, invalid};

/// Delivery of the chunks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlobMode {
    /// Stream through the server.
    #[default]
    Proxy,
    /// `307` to a presigned URL or `public_base_url` (chunks only).
    Redirect,
}

/// `[blobs]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlobsConfig {
    /// Kind (currently only `s3`).
    pub kind: String,
    /// Endpoint, e.g. `https://s3.eu-central-1.amazonaws.com`.
    pub endpoint: String,
    /// Region (default `us-east-1`).
    #[serde(default = "default_region")]
    pub region: String,
    /// Bucket.
    pub bucket: String,
    /// Prefix in the bucket (e.g. `store/`).
    #[serde(default)]
    pub prefix: String,
    /// Path style (MinIO, Ceph, most self-hosted storage).
    #[serde(default)]
    pub path_style: bool,
    /// Access key ID (not a secret).
    pub access_key_id: Option<String>,
    /// File with the access key ID.
    pub access_key_id_file: Option<PathBuf>,
    /// File with the secret key.
    pub secret_access_key_file: Option<PathBuf>,
    /// Secret key directly (tests only; prefer the file).
    pub secret_access_key: Option<String>,
    /// File with a session token (temporary credentials).
    pub session_token_file: Option<PathBuf>,
    /// Delivery.
    #[serde(default)]
    pub mode: BlobMode,
    /// Redirect target instead of presigned URLs (CDN in front of the bucket).
    pub public_base_url: Option<String>,
    /// Validity of presigned URLs in seconds (60–3600, default 900).
    #[serde(default = "default_presign")]
    pub presign_secs: u64,
}

fn default_region() -> String {
    "us-east-1".into()
}

fn default_presign() -> u64 {
    900
}

impl BlobsConfig {
    /// Builds the storage.
    #[cfg(feature = "s3")]
    pub fn build(
        &self,
        chunks_path: &str,
    ) -> Result<std::sync::Arc<crate::blob::s3::S3BlobStore>, ConfigError> {
        use super::secret::secret;
        use crate::blob::s3::{S3BlobStore, S3Config, S3Mode, sigv4::Credentials};
        if self.kind != "s3" {
            return Err(invalid(format!(
                "blobs.kind = {:?}: only \"s3\"",
                self.kind
            )));
        }
        let access = secret(
            self.access_key_id.as_deref(),
            self.access_key_id_file.as_deref(),
        )?
        .ok_or_else(|| invalid("blobs: access_key_id missing"))?;
        let secret_key = secret(
            self.secret_access_key.as_deref(),
            self.secret_access_key_file.as_deref(),
        )?
        .ok_or_else(|| invalid("blobs: secret_access_key_file missing"))?;
        let token = secret(None, self.session_token_file.as_deref())?;
        let endpoint = self
            .endpoint
            .parse()
            .map_err(|_| invalid(format!("blobs.endpoint {:?} is not a URL", self.endpoint)))?;
        let public_base_url = self
            .public_base_url
            .as_deref()
            .map(|u| {
                u.parse()
                    .map_err(|_| invalid(format!("blobs.public_base_url {u:?} is not a URL")))
            })
            .transpose()?;
        let store = S3BlobStore::new(S3Config {
            endpoint,
            region: self.region.clone(),
            bucket: self.bucket.clone(),
            prefix: self.prefix.clone(),
            path_style: self.path_style,
            credentials: Credentials {
                access_key_id: access.to_string(),
                secret_access_key: secret_key,
                session_token: token,
            },
            mode: match self.mode {
                BlobMode::Proxy => S3Mode::Proxy,
                BlobMode::Redirect => S3Mode::Redirect,
            },
            redirect_prefix: format!("{}/", chunks_path.trim_matches('/')),
            public_base_url,
            presign_secs: self.presign_secs,
        })?;
        Ok(std::sync::Arc::new(store))
    }

    /// Without feature `s3`, a clear error.
    #[cfg(not(feature = "s3"))]
    pub fn build(&self, _chunks_path: &str) -> Result<std::convert::Infallible, ConfigError> {
        Err(invalid(
            "[blobs]: this program was built without feature s3",
        ))
    }
}
