//! Operations sections for `fsip-serverd` (TLS, ops port, logs,
//! shutdown, tracing). The SDK does not evaluate them; they live here so that
//! a single configuration file describes everything and unknown keys
//! are still errors.

use std::net::SocketAddr;
use std::path::PathBuf;

use serde::Deserialize;

/// Mode (only for checks and hints; the program is the same).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// One machine, one process, everything included.
    #[default]
    Single,
    /// Multiple instances behind a load balancer, shared state.
    Cluster,
    /// Kubernetes, object storage, CDN.
    Cloud,
}

impl Mode {
    /// Name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Cluster => "cluster",
            Self::Cloud => "cloud",
        }
    }
}

/// Where TLS terminates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TlsMode {
    /// No TLS here: at the load balancer/reverse proxy (or development mode).
    #[default]
    Off,
    /// Own certificate (PEM files).
    Files,
    /// Automatic via ACME (Let's Encrypt), challenge `tls-alpn-01` on port 443.
    Acme,
}

/// `[tls]`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TlsConfig {
    /// Kind.
    #[serde(default)]
    pub mode: TlsMode,
    /// Certificate chain (PEM), with `files`.
    pub cert_file: Option<PathBuf>,
    /// Private key (PEM), with `files`.
    pub key_file: Option<PathBuf>,
    /// Domains for ACME (default: host from `public_url`).
    #[serde(default)]
    pub acme_domains: Vec<String>,
    /// Contact e-mail for ACME (expiry warnings).
    pub acme_email: Option<String>,
    /// Storage for the ACME account and certificates (must survive restarts).
    pub acme_cache_dir: Option<PathBuf>,
    /// Let's Encrypt staging environment (no rate limits, not trusted).
    #[serde(default)]
    pub acme_staging: bool,
    /// Additionally accept HTTP on this address and redirect to HTTPS.
    pub redirect_http: Option<SocketAddr>,
}

/// `[ops]`: ops port for Prometheus metrics and probes.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct OpsConfig {
    /// Address of the ops port (`/metrics`, `/livez`, `/readyz`). Empty = off.
    pub listen: Option<SocketAddr>,
    /// Offer `/metrics`.
    pub metrics: bool,
    /// `/livez` and `/readyz` also on the main port (for load balancers and
    /// Kubernetes probes without their own port).
    pub probes_on_main: bool,
}

impl Default for OpsConfig {
    fn default() -> Self {
        Self {
            listen: None,
            metrics: true,
            probes_on_main: true,
        }
    }
}

/// Log format.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    /// Human-readable text.
    #[default]
    Text,
    /// One JSON line per entry (Loki, Elasticsearch, Cloud Logging).
    Json,
}

/// `[log]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LogConfig {
    /// Format.
    pub format: LogFormat,
    /// Level: `error`, `warn`, `info`, `debug`.
    pub level: String,
    /// Log every request (method, path without query, status, duration).
    pub access: bool,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            format: LogFormat::Text,
            level: "info".into(),
            access: false,
        }
    }
}

/// `[shutdown]`: clean shutdown on SIGTERM/Ctrl-C.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ShutdownConfig {
    /// For this long `/readyz` already reports 503 but still accepts (the load balancer
    /// takes the instance out of rotation during this time).
    pub drain_secs: u64,
    /// Wait at most this long for running requests (SSE connections end immediately).
    pub grace_secs: u64,
}

impl Default for ShutdownConfig {
    fn default() -> Self {
        Self {
            drain_secs: 5,
            grace_secs: 20,
        }
    }
}

/// `[otel]`: OpenTelemetry tracing (binary with feature `otel`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OtelConfig {
    /// OTLP/HTTP endpoint, e.g. `http://otel-collector:4318`. If missing, tracing is off.
    pub endpoint: Option<String>,
    /// Service name (default `fsip-serverd`).
    pub service_name: Option<String>,
}
