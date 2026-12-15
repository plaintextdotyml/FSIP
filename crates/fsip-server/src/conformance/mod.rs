//! Server conformance tests (server guide §3): attack a running server via its
//! base URL. Only if everything is rejected does it count as conformant.
//!
//! Prerequisite: the server trusts a test issuer whose private key
//! the check knows (`[auth] jwks_file` in the reference server). The check uses it
//! to issue tokens for random accounts and binds them via DPoP.

pub mod checks;
pub mod client;

use crate::jose::JwsSigner;

/// Settings of a check run.
pub struct ConformanceConfig {
    /// Base URL (like the server's `public_url`).
    pub base_url: String,
    /// `iss` of the test issuer (must match the server's `issuer`).
    pub issuer: String,
    /// Correct audience (`aud`).
    pub audience: String,
    /// Private key of the test issuer.
    pub issuer_key: JwsSigner,
    /// `{pub}`.
    pub pub_path: String,
    /// `{me}`.
    pub me_path: String,
    /// Item with keys (for "keys without entitlement").
    pub protected_item: String,
    /// Paid offer (order, idempotency, price change).
    pub paid_offer: Option<String>,
    /// Free offer (revision increases after an order).
    pub free_offer: Option<String>,
    /// Webhook path of the payment provider.
    pub webhook_path: Option<String>,
    /// Maximum wait for an SSE keep-alive in seconds (`None` = do not check).
    pub sse_timeout_secs: Option<u64>,
}

impl std::fmt::Debug for ConformanceConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConformanceConfig")
            .field("base_url", &self.base_url)
            .field("issuer", &self.issuer)
            .finish_non_exhaustive()
    }
}

/// Result of a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Passed.
    Pass,
    /// Failed, with a reason.
    Fail(String),
    /// Skipped (prerequisite missing), with a reason.
    Skip(String),
}

/// A named check with its result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    /// Name.
    pub name: &'static str,
    /// Result.
    pub outcome: Outcome,
}

/// All checks one after another.
pub async fn run_all(cfg: ConformanceConfig) -> Vec<CheckResult> {
    match client::Client::new(cfg) {
        Ok(c) => checks::run(&c).await,
        Err(e) => vec![CheckResult {
            name: "client",
            outcome: Outcome::Fail(e),
        }],
    }
}

/// `true` if nothing failed.
pub fn all_passed(results: &[CheckResult]) -> bool {
    results
        .iter()
        .all(|r| !matches!(r.outcome, Outcome::Fail(_)))
}
