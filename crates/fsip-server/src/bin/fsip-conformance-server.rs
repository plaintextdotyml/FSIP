//! `fsip-conformance-server`: server conformance tests (server guide §3) against a base URL.
//!
//! ```text
//! fsip-conformance-server gen-issuer --out ./conf        # keys + JWKS for the server
//! fsip-conformance-server run --base-url https://store.example \
//!     --issuer https://login.store.example --issuer-seed ./conf/issuer.seed \
//!     --protected-item de.indie.game --paid-offer game-std --free-offer demo-free \
//!     --webhook-path /webhooks/payment
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fsip_server::conformance::{self, ConformanceConfig, Outcome};
use fsip_server::daemon::parse_seed32;
use fsip_server::jose::{JwkSet, JwsSigner};

/// ID of the test issuer key.
const KID: &str = "fsip-conformance";

#[derive(Parser)]
#[command(version, about = "FSIP server conformance tests (server guide §3)")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Creates the test issuer: `issuer.seed` (secret) and `issuer.jwks.json` (for `[auth] jwks_file`).
    GenIssuer {
        /// Target folder.
        #[arg(long)]
        out: PathBuf,
    },
    /// Runs all checks.
    Run(Box<RunArgs>),
}

#[derive(clap::Args)]
struct RunArgs {
    /// Base URL of the server (like `public_url`).
    #[arg(long)]
    base_url: String,
    /// `iss` of the test issuer (= `[auth] issuer` of the server).
    #[arg(long)]
    issuer: String,
    /// Audience; default: base URL.
    #[arg(long)]
    audience: Option<String>,
    /// Seed file of the test issuer (from `gen-issuer`).
    #[arg(long)]
    issuer_seed: PathBuf,
    /// Item with keys.
    #[arg(long)]
    protected_item: String,
    /// Paid offer.
    #[arg(long)]
    paid_offer: Option<String>,
    /// Free offer.
    #[arg(long)]
    free_offer: Option<String>,
    /// Webhook path.
    #[arg(long)]
    webhook_path: Option<String>,
    /// `{pub}`.
    #[arg(long, default_value = "/fsip/pub")]
    pub_path: String,
    /// `{me}`.
    #[arg(long, default_value = "/fsip/me")]
    me_path: String,
    /// How long to wait for an SSE keep-alive (0 = do not check).
    #[arg(long, default_value_t = 35)]
    sse_timeout: u64,
}

fn gen_issuer(out: &std::path::Path) -> Result<(), String> {
    let mut seed = [0u8; 32];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut seed);
    let signer = JwsSigner::ed25519_from_seed(&seed)
        .map_err(|e| e.to_string())?
        .with_kid(KID);
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    std::fs::write(out.join("issuer.seed"), hex::encode(seed)).map_err(|e| e.to_string())?;
    let jwks = JwkSet {
        keys: vec![signer.public_jwk().clone()],
    };
    let text = serde_json::to_string_pretty(&jwks).map_err(|e| e.to_string())?;
    std::fs::write(out.join("issuer.jwks.json"), text).map_err(|e| e.to_string())?;
    println!("{}/issuer.seed and issuer.jwks.json written", out.display());
    Ok(())
}

async fn run(a: RunArgs) -> Result<bool, String> {
    let seed_text = std::fs::read_to_string(&a.issuer_seed).map_err(|e| e.to_string())?;
    let seed = parse_seed32(&seed_text).map_err(|e| e.to_string())?;
    let key = JwsSigner::ed25519_from_seed(&seed)
        .map_err(|e| e.to_string())?
        .with_kid(KID);
    let cfg = ConformanceConfig {
        audience: a
            .audience
            .unwrap_or_else(|| a.base_url.trim_end_matches('/').to_owned()),
        base_url: a.base_url,
        issuer: a.issuer,
        issuer_key: key,
        pub_path: a.pub_path,
        me_path: a.me_path,
        protected_item: a.protected_item,
        paid_offer: a.paid_offer,
        free_offer: a.free_offer,
        webhook_path: a.webhook_path,
        sse_timeout_secs: (a.sse_timeout > 0).then_some(a.sse_timeout),
    };
    let results = conformance::run_all(cfg).await;
    for r in &results {
        match &r.outcome {
            Outcome::Pass => println!("ok      {}", r.name),
            Outcome::Skip(why) => println!("skip    {} ({why})", r.name),
            Outcome::Fail(why) => println!("FAIL  {}: {why}", r.name),
        }
    }
    Ok(conformance::all_passed(&results))
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let res = match cli.cmd {
        Cmd::GenIssuer { out } => gen_issuer(&out).map(|()| true),
        Cmd::Run(a) => run(*a).await,
    };
    match res {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
