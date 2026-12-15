//! Configuration and construction of the `fsip-serverd` binary (TOML plus
//! environment variables, see [`env`](mod@env)).
//!
//! | Module | Contents |
//! | --- | --- |
//! | [`sections`] | paths, profiles, sign-in, payments, chunks, secrets |
//! | [`state`] | `[state]`: SQLite, Postgres, Redis |
//! | [`blobs`] | `[blobs]`: S3-compatible object storage |
//! | [`ops`] | `[tls]`, `[ops]`, `[log]`, `[shutdown]`, `[otel]` (evaluated by the binary) |
//! | [`env`](mod@env) | `FSIP_…` variables |
//! | [`secret`] | secrets from files |
//! | [`seed`] | seed data |

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fsip_protocol::{Envelope, ServerId};
use fsip_trust::KeyPair;
use serde::Deserialize;

use crate::app::{FsipServer, Paths, Profiles};
use crate::auth::jwks::{ChainedJwks, JwksSource, StaticJwks};
use crate::builder::{AuthSetup, ServerBuilder};
use crate::context::Settings;
use crate::jose::JwkSet;
use crate::statics::StaticConfig;

pub mod admin;
pub mod blobs;
pub mod env;
pub mod ops;
pub mod secret;
pub mod sections;
pub mod seed;
pub mod state;

pub use sections::{
    AuthConfig, ChunksConfig, PathsConfig, PaymentKind, PaymentsConfig, ProfilesConfig,
    SecretsConfig,
};
pub use seed::{Seed, SeedCode, SeedEntitlement, SeedKey, apply_seed};

/// Error while loading the configuration.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// File unreadable.
    #[error("{path}: {err}")]
    Io {
        /// Path.
        path: PathBuf,
        /// Error.
        err: std::io::Error,
    },
    /// Malformed TOML.
    #[error("configuration: {0}")]
    Toml(#[from] toml::de::Error),
    /// Invalid content.
    #[error("invalid: {0}")]
    Invalid(String),
    /// Storage.
    #[error(transparent)]
    Store(#[from] crate::store::StoreError),
    /// Construction.
    #[error(transparent)]
    Build(#[from] crate::builder::BuildError),
}

pub(crate) fn read(path: &Path) -> Result<Vec<u8>, ConfigError> {
    std::fs::read(path).map_err(|err| ConfigError::Io {
        path: path.to_owned(),
        err,
    })
}

pub(crate) fn invalid(m: impl Into<String>) -> ConfigError {
    ConfigError::Invalid(m.into())
}

/// `fsip-serverd.toml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DaemonConfig {
    /// Mode (`single`, `cluster`, `cloud`), for checks and hints.
    #[serde(default)]
    pub mode: ops::Mode,
    /// Listen address (default `0.0.0.0:8080`; `PORT` from the environment also applies).
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,
    /// Public base URL (`https://store.example`) as clients see it,
    /// also behind a load balancer. The server checks the DPoP `htu` against it.
    #[serde(alias = "public_base_url")]
    pub public_url: String,
    /// Development mode: `http://` only for `localhost`/`127.0.0.1`/`[::1]`, with a loud
    /// warning at startup. Without this switch the server requires `https://`.
    #[serde(default)]
    pub development_mode: bool,
    /// Directory created by `fsip publish`.
    pub static_dir: Option<PathBuf>,
    /// Server ID; if missing, it is computed from `{pub}/root/1.json` in the directory.
    pub server_id: Option<String>,
    /// `entitlements` key: 32-byte seed (hex or Base64) or a sealed
    /// `fsip-key-v1` file from `fsip keys export --role entitlements`. Only optional
    /// without sign-in (public store).
    pub entitlements_key_file: Option<PathBuf>,
    /// Content key files (`fsip keys export --content <id>`), sealed or plaintext.
    #[serde(default)]
    pub content_keys_files: Vec<PathBuf>,
    /// Environment variable with the passphrase of sealed key files.
    #[serde(default = "default_passphrase_env")]
    pub passphrase_env: String,
    /// SQLite file or `:memory:`.
    #[serde(default = "default_db")]
    pub database: String,
    /// Trust `X-Forwarded-For` from anyone (legacy; prefer `[proxy] trusted`).
    #[serde(default)]
    pub trust_forwarded: bool,
    /// Trusted proxies.
    #[serde(default)]
    pub proxy: ProxyConfig,
    /// State (SQLite, Postgres, Redis).
    #[serde(default)]
    pub state: state::StateConfig,
    /// Object storage instead of `static_dir`.
    pub blobs: Option<blobs::BlobsConfig>,
    /// TLS.
    #[serde(default)]
    pub tls: ops::TlsConfig,
    /// Ops port (metrics, probes).
    #[serde(default)]
    pub ops: ops::OpsConfig,
    /// Logs.
    #[serde(default)]
    pub log: ops::LogConfig,
    /// Shutdown.
    #[serde(default)]
    pub shutdown: ops::ShutdownConfig,
    /// OpenTelemetry.
    #[serde(default)]
    pub otel: ops::OtelConfig,
    /// SSE keep-alive (s).
    #[serde(default)]
    pub sse_heartbeat_secs: Option<u64>,
    /// Base URLs.
    #[serde(default)]
    pub paths: PathsConfig,
    /// Profile.
    #[serde(default)]
    pub profiles: ProfilesConfig,
    /// Sign-in. If the section is missing, it is a public store without accounts:
    /// `{me}` always answers 401; entitlements, commerce and redeeming are off.
    pub auth: Option<AuthConfig>,
    /// Payments.
    #[serde(default)]
    pub payments: PaymentsConfig,
    /// Chunks.
    #[serde(default)]
    pub chunks: ChunksConfig,
    /// Further secrets.
    #[serde(default)]
    pub secrets: SecretsConfig,
    /// Seed data (offers, codes, entitlements, keys) as JSON.
    pub seed_file: Option<PathBuf>,
    /// Administration interface `admin@1` (spec §14).
    #[serde(default)]
    pub admin: admin::AdminSection,
}

/// Default for [`DaemonConfig::passphrase_env`].
pub const DEFAULT_PASSPHRASE_ENV: &str = "FSIP_SERVERD_PASSPHRASE";

fn default_passphrase_env() -> String {
    DEFAULT_PASSPHRASE_ENV.into()
}

fn default_db() -> String {
    "fsip.db".into()
}

fn default_listen() -> SocketAddr {
    SocketAddr::from(([0, 0, 0, 0], 8080))
}

/// `[proxy]`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProxyConfig {
    /// Addresses/ranges of the load balancers and reverse proxies whose
    /// `X-Forwarded-For` counts, e.g. `["10.0.0.0/8", "127.0.0.1"]`.
    #[serde(default)]
    pub trusted: Vec<String>,
}

/// 32 bytes from hex (64 characters) or Base64.
pub fn parse_seed32(text: &str) -> Result<[u8; 32], ConfigError> {
    fsip_keyfile::parse_seed32(text)
        .map(|z| *z)
        .map_err(|e| invalid(e.to_string()))
}

fn read_seed32(path: &Path) -> Result<zeroize::Zeroizing<[u8; 32]>, ConfigError> {
    let raw = zeroize::Zeroizing::new(read(path)?);
    fsip_keyfile::parse_seed32(&String::from_utf8_lossy(&raw))
        .map_err(|e| invalid(format!("{}: {e}", path.display())))
}

impl DaemonConfig {
    /// Reads the configuration from TOML text (unknown keys are errors).
    pub fn from_toml(text: &str) -> Result<Self, ConfigError> {
        Ok(toml::from_str(text)?)
    }

    /// Reads the configuration from a file.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = String::from_utf8(read(path)?).map_err(|e| invalid(e.to_string()))?;
        Ok(toml::from_str(&text)?)
    }

    /// File (optional) plus environment variables `FSIP_…` ([`env`](mod@env)); the environment wins.
    pub fn load_layered<I>(path: Option<&Path>, vars: I) -> Result<Self, ConfigError>
    where
        I: IntoIterator<Item = (String, String)>,
    {
        let mut table: toml::Table = match path {
            Some(p) => {
                let text = String::from_utf8(read(p)?).map_err(|e| invalid(e.to_string()))?;
                toml::from_str(&text)?
            }
            None => toml::Table::new(),
        };
        let pass_env = table
            .get("passphrase_env")
            .and_then(|v| v.as_str())
            .unwrap_or(DEFAULT_PASSPHRASE_ENV)
            .to_owned();
        let used = env::overlay(&mut table, vars, &pass_env).map_err(invalid)?;
        toml::Value::Table(table)
            .try_into()
            .map_err(
                |e: toml::de::Error| match env::explain(&e.to_string(), &used) {
                    Some(m) => invalid(m),
                    None => ConfigError::Toml(e),
                },
            )
    }

    /// Trusted proxies from `[proxy] trusted` (or `trust_forwarded`).
    pub fn trusted_proxies(&self) -> Result<crate::proxy::TrustedProxies, ConfigError> {
        if self.trust_forwarded && self.proxy.trusted.is_empty() {
            return Ok(crate::proxy::TrustedProxies::any());
        }
        crate::proxy::TrustedProxies::parse(&self.proxy.trusted)
            .map_err(|e| invalid(format!("proxy.trusted: {e}")))
    }

    /// No root yet: only allowed with `[admin]` and without sign-in (the first
    /// publication fixes the server ID; `{me}` does not exist then).
    pub fn unbound(&self) -> bool {
        self.server_id.is_none()
            && self.admin.enabled
            && self.auth.is_none()
            && self.static_dir.as_ref().is_none_or(|d| {
                !d.join(self.paths.public.trim_start_matches('/'))
                    .join("root/1.json")
                    .exists()
            })
    }

    fn server_id(&self) -> Result<ServerId, ConfigError> {
        if let Some(id) = &self.server_id {
            let h = id.parse().map_err(|_| invalid("server_id"))?;
            return Ok(ServerId(h));
        }
        if self.unbound() {
            // Placeholder: without sign-in the server signs nothing with `aud`.
            return Ok(ServerId(fsip_protocol::Sha256Hash::of(b"fsip-unbound")));
        }
        let dir = self.static_dir.as_ref().ok_or_else(|| {
            invalid("server_id required (always with [blobs]; otherwise static_dir)")
        })?;
        let root1 = dir
            .join(self.paths.public.trim_start_matches('/'))
            .join("root/1.json");
        if !root1.exists() && self.admin.enabled {
            return Err(invalid(
                "no root published yet: enter server_id from FSIP Studio \
                 (required with [auth]) or start without [auth]",
            ));
        }
        let env = Envelope::from_slice(&read(&root1)?).map_err(|e| invalid(e.to_string()))?;
        let payload = env.payload_bytes().map_err(|e| invalid(e.to_string()))?;
        Ok(ServerId::from_root1_payload(&payload))
    }

    /// Passphrase from the environment variable [`DaemonConfig::passphrase_env`].
    pub fn passphrase_from_env(&self) -> Option<zeroize::Zeroizing<String>> {
        std::env::var(&self.passphrase_env)
            .ok()
            .filter(|p| !p.is_empty())
            .map(zeroize::Zeroizing::new)
    }

    fn entitlements_key(&self, pass: Option<&str>) -> Result<KeyPair, ConfigError> {
        let Some(path) = &self.entitlements_key_file else {
            if self.auth.is_some() && self.profiles.entitlements {
                return Err(invalid(
                    "entitlements_key_file missing (key of the entitlements role from \
                     `fsip keys export --role entitlements`)",
                ));
            }
            // Public store: the key never signs anything.
            return Ok(KeyPair::generate());
        };
        let raw = zeroize::Zeroizing::new(read(path)?);
        let seed = fsip_keyfile::read_seed(&raw, "entitlements", pass).map_err(|e| {
            invalid(format!(
                "{}: {e} (passphrase via {})",
                path.display(),
                self.passphrase_env
            ))
        })?;
        Ok(KeyPair::from_secret_bytes(&seed))
    }

    /// Reads all `content_keys_files` as seed-data keys.
    pub fn content_keys(&self, pass: Option<&str>) -> Result<Vec<SeedKey>, ConfigError> {
        let mut out = Vec::new();
        for path in &self.content_keys_files {
            let file = fsip_keyfile::ContentKeyFile::from_slice(&read(path)?)
                .map_err(|e| invalid(format!("{}: {e}", path.display())))?;
            let keys = file.open(pass).map_err(|e| {
                invalid(format!(
                    "{}: {e} (passphrase via {})",
                    path.display(),
                    self.passphrase_env
                ))
            })?;
            out.extend(keys.iter().map(|k| SeedKey {
                item: file.item.clone(),
                key_id: k.key_id.clone(),
                key: k.key.clone(),
                release_at: k.release_at,
            }));
        }
        Ok(out)
    }

    /// Effective profiles: without sign-in no entitlements, no commerce, no redeeming.
    pub fn effective_profiles(&self) -> Profiles {
        let p = &self.profiles;
        let accounts = self.auth.is_some();
        Profiles {
            entitlements: p.entitlements && accounts,
            commerce: p.commerce && accounts,
            redeem: p.redeem && accounts,
            live: p.live,
            health: p.health,
            reports: p.reports,
            feedback: p.feedback && accounts,
            device: p.device,
            spaces: p.spaces,
            realms: p.realms && accounts,
            notices: p.notices && accounts,
        }
    }

    fn auth_setup(&self, public_url: &str) -> Result<AuthSetup, ConfigError> {
        let Some(auth) = &self.auth else {
            // No issuer, no keys: every token fails (401).
            return Ok(AuthSetup::jwks(
                format!("{public_url}#no-sign-in"),
                vec![public_url.to_owned()],
                Arc::new(StaticJwks(JwkSet { keys: vec![] })),
            ));
        };
        let audiences = if auth.audiences.is_empty() {
            vec![public_url.to_owned()]
        } else {
            auth.audiences.clone()
        };
        Ok(AuthSetup::jwks(
            auth.issuer.clone(),
            audiences,
            Self::jwks(auth)?,
        ))
    }

    fn jwks(auth: &AuthConfig) -> Result<Arc<dyn JwksSource>, ConfigError> {
        let mut sources: Vec<Box<dyn JwksSource>> = Vec::new();
        if let Some(f) = &auth.jwks_file {
            let set: JwkSet =
                serde_json::from_slice(&read(f)?).map_err(|e| invalid(e.to_string()))?;
            if set.keys.iter().any(crate::jose::Jwk::has_private_part) {
                return Err(invalid("jwks_file contains private keys"));
            }
            tracing::warn!(
                "auth.jwks_file active: additional token issuer, only for test instances"
            );
            sources.push(Box::new(StaticJwks(set)));
        }
        if auth.discovery {
            #[cfg(feature = "jwks-http")]
            {
                let mut h =
                    crate::auth::jwks::HttpJwks::new(auth.issuer.clone(), reqwest::Client::new());
                if let Some(u) = &auth.jwks_url {
                    h = h.with_jwks_uri(u.clone());
                }
                sources.push(Box::new(h));
            }
            #[cfg(not(feature = "jwks-http"))]
            return Err(invalid("discovery needs feature jwks-http"));
        }
        if sources.is_empty() {
            return Err(invalid("no key source for tokens (discovery or jwks_file)"));
        }
        Ok(Arc::new(ChainedJwks(sources)))
    }

    /// Builds the server and loads seed data; passphrase from the environment.
    pub fn build(&self) -> Result<FsipServer, ConfigError> {
        let pass = self.passphrase_from_env();
        self.build_with_passphrase(pass.as_deref().map(String::as_str))
    }

    /// Like [`Self::build`], with an explicitly passed passphrase for sealed files.
    /// With `[blobs]` only [`Self::build_checked`] checks the root files in the storage.
    pub fn build_with_passphrase(&self, pass: Option<&str>) -> Result<FsipServer, ConfigError> {
        let (b, after) = self.prepare(pass)?;
        let server = b.build()?;
        after.start(&server);
        self.load_markets(&server);
        Ok(server)
    }

    /// Like [`Self::build_with_passphrase`], with its own clock (tests: expiry and
    /// renewal without waiting).
    pub fn build_with_clock(
        &self,
        pass: Option<&str>,
        clock: crate::clock::SharedClock,
    ) -> Result<FsipServer, ConfigError> {
        let (b, after) = self.prepare(pass)?;
        let server = b.clock(clock).build()?;
        after.start(&server);
        self.load_markets(&server);
        Ok(server)
    }

    /// Market rules from the published server manifest in the static folder
    /// (change 2027-01-I). Without a manifest the default rules apply (high-risk countries
    /// blocked). With `[blobs]` the administration reads them at startup.
    fn load_markets(&self, server: &FsipServer) {
        let Some(dir) = &self.static_dir else { return };
        let m = std::fs::read(dir.join(".well-known/fsip.json"))
            .ok()
            .and_then(|b| fsip_protocol::Envelope::from_slice(&b).ok())
            .and_then(|e| e.payload_bytes().ok())
            .and_then(|p| serde_json::from_slice::<fsip_protocol::ServerManifest>(&p).ok());
        if let Some(m) = m {
            server
                .ctx
                .markets
                .set(crate::markets::MarketPolicy::of_manifest(&m));
            server.ctx.feedback.set(m.feedback.clone());
            if let Some(items) = public_items_of_dir(dir) {
                server.ctx.feedback.set_public_items(Some(items));
            }
        }
    }

    /// Like [`Self::build_with_passphrase`], but with `[blobs]` also checks the server ID
    /// and `entitlements` key against the root files in the object storage.
    pub async fn build_checked(&self, pass: Option<&str>) -> Result<FsipServer, ConfigError> {
        let (b, after) = self.prepare(pass)?;
        let server = b.build_checked().await?;
        after.start(&server);
        Ok(server)
    }

    fn settings(&self) -> Result<Settings, ConfigError> {
        let mut settings = Settings::new(&self.public_url);
        settings.trusted_proxies = self.trusted_proxies()?;
        if let Some(h) = self.sse_heartbeat_secs {
            settings.sse_heartbeat_secs = h;
        }
        Ok(settings)
    }

    fn prepare(&self, pass: Option<&str>) -> Result<(ServerBuilder, AfterBuild), ConfigError> {
        let settings = self.settings()?;
        let auth = self.auth_setup(&settings.public_url)?;
        let key = self.entitlements_key(pass)?;
        let built = self.state.build(&self.database)?;
        let stores = built.stores.clone();
        let mut b = ServerBuilder::new(settings, self.server_id()?, key, auth)
            .stores(stores.clone())
            .profiles(self.effective_profiles())
            .paths(Paths {
                public: self.paths.public.clone(),
                me: self.paths.me.clone(),
                webhook: self.paths.webhook.clone(),
                ..Paths::default()
            });
        if let Some(bridge) = built.bridge.clone() {
            b = b.event_bridge(bridge);
        }
        if self.development_mode {
            b = b.development_mode();
        }
        b = self.statics(b)?;
        if let Some(f) = &self.secrets.chunk_grant_seed_file {
            b = b.chunk_grant_seed(*read_seed32(f)?);
        }
        if let Some(f) = &self.secrets.rollout_secret_file {
            b = b.rollout_secret(read(f)?);
        }
        if self.payments.kind == PaymentKind::Fake {
            let f = self
                .payments
                .webhook_secret_file
                .as_ref()
                .ok_or_else(|| invalid("payments.webhook_secret_file missing"))?;
            b = b.fake_payments(read(f)?.trim_ascii().to_vec());
        }
        if let Some(f) = &self.seed_file {
            let seed: Seed =
                serde_json::from_slice(&read(f)?).map_err(|e| invalid(e.to_string()))?;
            apply_seed(&stores, seed)?;
        }
        let content_keys = self.content_keys(pass)?;
        if !content_keys.is_empty() {
            apply_seed(
                &stores,
                Seed {
                    content_keys,
                    ..Seed::default()
                },
            )?;
        }
        Ok((b, AfterBuild(built)))
    }

    fn statics(&self, b: ServerBuilder) -> Result<ServerBuilder, ConfigError> {
        match (&self.static_dir, &self.blobs) {
            (Some(_), Some(_)) => Err(invalid(
                "static_dir and [blobs] are mutually exclusive; use one of them",
            )),
            (Some(dir), None) => Ok(b.statics(StaticConfig {
                root: dir.clone(),
                chunks_path: self.paths.chunks.clone(),
                require_chunk_grant: self.chunks.require_grant,
            })),
            (None, Some(cfg)) => {
                #[cfg(feature = "s3")]
                {
                    let store = cfg.build(&self.paths.chunks)?;
                    Ok(b.blob_store(crate::blob::BlobConfig {
                        store,
                        chunks_path: self.paths.chunks.clone(),
                        require_chunk_grant: self.chunks.require_grant,
                    }))
                }
                #[cfg(not(feature = "s3"))]
                {
                    let _ = b;
                    Err(cfg
                        .build(&self.paths.chunks)
                        .err()
                        .unwrap_or_else(|| invalid("s3")))
                }
            }
            (None, None) => Ok(b),
        }
    }
}

/// What remains to be done after construction (start receiving live notices).
struct AfterBuild(state::BuiltState);

impl AfterBuild {
    fn start(self, _server: &FsipServer) {
        #[cfg(feature = "redis")]
        if let Some(ev) = &self.0.events {
            ev.subscribe(Arc::downgrade(&_server.ctx));
        }
        let _ = self.0;
    }
}

/// Items of the public tree from a published folder (flat snapshot or
/// tree with nodes); `None` if it cannot be read.
fn public_items_of_dir(dir: &std::path::Path) -> Option<std::collections::HashSet<String>> {
    fn payload<T: serde::de::DeserializeOwned>(b: &[u8]) -> Option<T> {
        let e = fsip_protocol::Envelope::from_slice(b).ok()?;
        serde_json::from_slice(&e.payload_bytes().ok()?).ok()
    }
    let pubd = dir.join("fsip/pub");
    let ts: fsip_protocol::Timestamp = payload(&std::fs::read(pubd.join("timestamp.json")).ok()?)?;
    let snap: fsip_protocol::Snapshot = payload(
        &std::fs::read(pubd.join(format!("snapshot/{}.json", ts.snapshot.hash.to_hex()))).ok()?,
    )?;
    let mut files = fsip_protocol::FileMap::new();
    let mut stack: Vec<fsip_protocol::Sha256Hash> = snap.nodes.clone().unwrap_or_default();
    files.extend(snap.files.clone().unwrap_or_default());
    let mut guard = 0;
    while let Some(h) = stack.pop() {
        guard += 1;
        if guard > 100_000 {
            return None;
        }
        let b = std::fs::read(pubd.join(format!("snapshot-node/{}.json", h.to_hex()))).ok()?;
        match serde_json::from_slice::<fsip_protocol::SnapshotNode>(&b).ok()? {
            fsip_protocol::SnapshotNode::Inner { nodes } => stack.extend(nodes),
            fsip_protocol::SnapshotNode::Leaf { files: f } => files.extend(f),
        }
    }
    Some(crate::admin::publish::public_items(&files))
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use fsip_protocol::ItemId;

    use super::*;

    #[test]
    fn example_config_is_valid() {
        let text = include_str!("../../../../deploy/fsip-serverd.example.toml");
        let c: DaemonConfig = toml::from_str(text).unwrap();
        assert_eq!(c.paths.me, "/fsip/me");
        assert_eq!(c.payments.kind, PaymentKind::Fake);
    }

    #[test]
    fn example_launch_data_and_structure() {
        let seed: Seed =
            serde_json::from_str(include_str!("../../../../deploy/seed.example.json")).unwrap();
        assert_eq!(seed.offers.len(), 2);
        let dir = tempfile::tempdir().unwrap();
        let kit = fsip_trust::testkit::TestServer::new();
        let pubdir = dir.path().join("public/fsip/pub/root");
        std::fs::create_dir_all(&pubdir).unwrap();
        std::fs::write(pubdir.join("1.json"), &kit.root1.file).unwrap();
        // First a foreign key: the startup check must reject it.
        std::fs::write(dir.path().join("ent.key"), "11".repeat(32)).unwrap();
        std::fs::write(dir.path().join("wh"), "secret\n").unwrap();
        std::fs::write(dir.path().join("jwks.json"), r#"{"keys":[]}"#).unwrap();
        std::fs::write(
            dir.path().join("seed.json"),
            include_str!("../../../../deploy/seed.example.json"),
        )
        .unwrap();
        let toml_text = format!(
            r#"listen = "127.0.0.1:0"
public_url = "http://127.0.0.1:8080"
development_mode = true
static_dir = "{d}/public"
entitlements_key_file = "{d}/ent.key"
database = ":memory:"
seed_file = "{d}/seed.json"
[auth]
issuer = "http://idp"
discovery = false
jwks_file = "{d}/jwks.json"
[payments]
kind = "fake"
webhook_secret_file = "{d}/wh"
"#,
            d = dir.path().display()
        );
        let cfg: DaemonConfig = toml::from_str(&toml_text).unwrap();
        let err = cfg.build().unwrap_err().to_string();
        assert!(err.contains("entitlements"), "{err}");
        std::fs::write(
            dir.path().join("ent.key"),
            hex::encode(*kit.keys.entitlements.secret_bytes()),
        )
        .unwrap();
        let server = cfg.build().unwrap();
        assert_eq!(server.ctx.server_id, kit.server_id);
        let plain = toml_text.replace("development_mode = true\n", "");
        let cfg: DaemonConfig = toml::from_str(&plain).unwrap();
        assert!(cfg.build().unwrap_err().to_string().contains("HTTPS"));
        assert!(server.ctx.stores.offers.get("game-std").unwrap().is_some());
        let bad = toml_text.replace("discovery = false", "discovery = false\nunbekannt = 1");
        assert!(toml::from_str::<DaemonConfig>(&bad).is_err());
    }

    #[test]
    fn sealed_key_files_from_the_cli() {
        use fsip_keyfile::{ContentKeyFile, ExportedKey, KdfParams, KeyFile};
        let dir = tempfile::tempdir().unwrap();
        let kit = fsip_trust::testkit::TestServer::new();
        let ent = KeyPair::generate();
        std::fs::write(
            dir.path().join("ent.key.json"),
            KeyFile::seal("entitlements", &ent, "pw", KdfParams::TESTING)
                .unwrap()
                .to_json()
                .unwrap(),
        )
        .unwrap();
        let item = ItemId::new("de.x.spiel");
        let keys = vec![ExportedKey {
            key_id: "e1".into(),
            key: STANDARD.encode([9u8; 32]),
            release_at: None,
        }];
        std::fs::write(
            dir.path().join("ck.json"),
            ContentKeyFile::seal(item.clone(), &keys, "pw", KdfParams::TESTING)
                .unwrap()
                .to_json()
                .unwrap(),
        )
        .unwrap();
        std::fs::write(dir.path().join("jwks.json"), r#"{"keys":[]}"#).unwrap();
        let toml_text = format!(
            r#"listen = "127.0.0.1:0"
public_url = "http://127.0.0.1:8080"
development_mode = true
server_id = "{id}"
entitlements_key_file = "{d}/ent.key.json"
content_keys_files = ["{d}/ck.json"]
database = ":memory:"
[auth]
issuer = "http://idp"
discovery = false
jwks_file = "{d}/jwks.json"
"#,
            id = kit.server_id.0,
            d = dir.path().display()
        );
        let cfg: DaemonConfig = toml::from_str(&toml_text).unwrap();
        assert_eq!(cfg.passphrase_env, DEFAULT_PASSPHRASE_ENV);
        assert!(cfg.build_with_passphrase(None).is_err());
        assert!(cfg.build_with_passphrase(Some("wrong")).is_err());
        let server = cfg.build_with_passphrase(Some("pw")).unwrap();
        assert_eq!(server.ctx.secrets.entitlements_key.key_id(), ent.key_id());
        assert_eq!(server.ctx.stores.keys.keys_for(&item).unwrap().len(), 1);
    }

    #[test]
    fn environment_overrides_the_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("c.toml");
        std::fs::write(
            &f,
            "public_url = \"https://a.example\"\nentitlements_key_file = \"/k\"\n[auth]\nissuer = \"https://idp\"\n",
        )
        .unwrap();
        let v = |a: &[(&str, &str)]| {
            a.iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect::<Vec<_>>()
        };
        let c = DaemonConfig::load_layered(
            Some(&f),
            v(&[
                ("FSIP_PUBLIC_URL", "https://b.example"),
                ("FSIP_PROXY__TRUSTED", "[\"10.0.0.0/8\"]"),
                ("FSIP_LOG__FORMAT", "json"),
                ("FSIP_STATE__BACKEND", "memory"),
                ("FSIP_MODE", "cluster"),
                ("PORT", "9000"),
            ]),
        )
        .unwrap();
        assert_eq!(c.public_url, "https://b.example");
        assert_eq!(c.listen.port(), 9000);
        assert_eq!(c.log.format, ops::LogFormat::Json);
        assert_eq!(c.mode, ops::Mode::Cluster);
        assert!(
            c.trusted_proxies()
                .unwrap()
                .contains("10.1.1.1".parse().unwrap())
        );
        let err = DaemonConfig::load_layered(Some(&f), v(&[("FSIP_AUTH__ISUER", "x")]))
            .unwrap_err()
            .to_string();
        assert!(err.contains("FSIP_AUTH__ISUER"), "{err}");
        // Without any file, only from the environment.
        let c = DaemonConfig::load_layered(
            None,
            v(&[
                ("FSIP_PUBLIC_URL", "https://c.example"),
                ("FSIP_ENTITLEMENTS_KEY_FILE", "/run/secrets/k"),
                ("FSIP_AUTH__ISSUER", "https://idp"),
            ]),
        )
        .unwrap();
        assert_eq!(c.listen.port(), 8080);
        let bad =
            DaemonConfig::load_layered(Some(&f), v(&[("FSIP_PROXY__TRUSTED", "[\"x\"]")])).unwrap();
        assert!(bad.trusted_proxies().is_err());
    }

    #[test]
    fn seed32() {
        assert_eq!(parse_seed32(&"ab".repeat(32)).unwrap(), [0xab; 32]);
        assert!(parse_seed32("short").is_err());
    }
}
