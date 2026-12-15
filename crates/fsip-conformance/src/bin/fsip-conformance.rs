//! `fsip-conformance`: checks an FSIP server by URL.
//!
//! ```text
//! fsip-conformance public --url https://store.example [--server-id sha256:…] [--chunks]
//! fsip-conformance gen-issuer --out ./conf
//! fsip-conformance server --url https://store.example --issuer https://login… \
//!     --issuer-seed ./conf/issuer.seed --protected-item de.indie.game
//! fsip-conformance admin --url https://store.example:8444 --key admin.key.json [--pairing-code …]
//! fsip-conformance client      # open: client conformance
//! ```
//! `--json` prints the report as JSON. Exit code 0 = conformant, 1 = not conformant,
//! 2 = usage error.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use fsip_conformance::public::PublicConfig;
use fsip_conformance::server::ConformanceConfig;
use fsip_conformance::{Report, Section};
use fsip_server::daemon::parse_seed32;
use fsip_server::jose::{JwkSet, JwsSigner};

/// ID of the test issuer key.
const KID: &str = "fsip-conformance";

#[derive(Parser)]
#[command(
    version,
    about = "FSIP conformance tests: check third-party servers by URL"
)]
struct Cli {
    /// Report as JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Public checks without an account (any server).
    Public(PublicArgs),
    /// Public and server-guide §3 checks with a test issuer (server trusts the test issuer).
    Server(Box<ServerArgs>),
    /// Creates the test issuer: `issuer.seed` (secret) and `issuer.jwks.json`.
    GenIssuer {
        /// Target folder.
        #[arg(long)]
        out: PathBuf,
    },
    /// Administration module admin@1 (spec §14) with an operator admin key.
    Admin(AdminArgs),
    /// Client conformance (not implemented yet).
    Client,
}

#[derive(Args)]
struct AdminArgs {
    /// Base URL `{admin}`.
    #[arg(long)]
    url: String,
    /// Admin key (`fsip admin keygen`; passphrase FSIP_PASSPHRASE_ADMIN) or hex seed.
    #[arg(long)]
    key: PathBuf,
    /// An unused pairing code (checks that it is valid only once).
    #[arg(long)]
    pairing_code: Option<String>,
}

/// Admin key: sealed file (`fsip admin keygen`, passphrase from
/// `FSIP_PASSPHRASE_ADMIN` or `FSIP_PASSPHRASE`) or hex seed.
fn admin_key(path: &std::path::Path) -> Result<fsip_trust::KeyPair, String> {
    let raw = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Ok(seed) = parse_seed32(&String::from_utf8_lossy(&raw)) {
        return Ok(fsip_trust::KeyPair::from_secret_bytes(&seed));
    }
    let pass = std::env::var("FSIP_PASSPHRASE_ADMIN")
        .or_else(|_| std::env::var("FSIP_PASSPHRASE"))
        .map_err(|_| "passphrase missing: set FSIP_PASSPHRASE_ADMIN".to_owned())?;
    let f = fsip_keyfile::KeyFile::from_slice(&raw).map_err(|e| e.to_string())?;
    f.expect_role("admin").map_err(|e| e.to_string())?;
    f.open(&pass).map_err(|e| e.to_string())
}

#[derive(Args)]
struct PublicArgs {
    /// Base URL of the server.
    #[arg(long)]
    url: String,
    /// Expected server ID (independent source).
    #[arg(long)]
    server_id: Option<String>,
    /// Fetch and check every chunk.
    #[arg(long)]
    chunks: bool,
}

#[derive(Args)]
struct ServerArgs {
    #[command(flatten)]
    public: PublicArgs,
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

fn public_cfg(a: &PublicArgs) -> Result<PublicConfig, String> {
    Ok(PublicConfig {
        base_url: a.url.trim_end_matches('/').to_owned(),
        server_id: a
            .server_id
            .as_deref()
            .map(str::parse)
            .transpose()
            .map_err(|e| format!("--server-id: {e}"))?,
        check_chunks: a.chunks,
    })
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
    eprintln!("{}/issuer.seed and issuer.jwks.json written", out.display());
    Ok(())
}

async fn server_report(a: ServerArgs) -> Result<Report, String> {
    let pc = public_cfg(&a.public)?;
    let seed_text = std::fs::read_to_string(&a.issuer_seed).map_err(|e| e.to_string())?;
    let seed = parse_seed32(&seed_text).map_err(|e| e.to_string())?;
    let key = JwsSigner::ed25519_from_seed(&seed)
        .map_err(|e| e.to_string())?
        .with_kid(KID);
    let cfg = ConformanceConfig {
        audience: a.audience.unwrap_or_else(|| pc.base_url.clone()),
        base_url: pc.base_url.clone(),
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
    Ok(Report {
        sections: vec![
            Section {
                title: "public (no account)",
                results: fsip_conformance::public::run(&pc).await,
            },
            Section {
                title: "server with test issuer (server guide §3)",
                results: fsip_conformance::server::run_all(cfg).await,
            },
        ],
    })
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let report = match cli.cmd {
        Cmd::GenIssuer { out } => {
            return match gen_issuer(&out) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("Error: {e}");
                    ExitCode::from(2)
                }
            };
        }
        Cmd::Client => {
            eprintln!(
                "Client conformance is not implemented yet (open item, docs/c-api.md). \
                 Planned: a test server that serves tampered files and expects \
                 the client to reject them."
            );
            return ExitCode::from(2);
        }
        Cmd::Public(a) => match public_cfg(&a) {
            Ok(pc) => Ok(Report {
                sections: vec![Section {
                    title: "public (no account)",
                    results: fsip_conformance::public::run(&pc).await,
                }],
            }),
            Err(e) => Err(e),
        },
        Cmd::Server(a) => server_report(*a).await,
        Cmd::Admin(a) => match admin_key(&a.key) {
            Ok(key) => Ok(Report {
                sections: vec![Section {
                    title: "Administration admin@1 (spec §14)",
                    results: fsip_conformance::admin::run(&fsip_conformance::admin::AdminConfig {
                        admin_url: a.url,
                        key,
                        pairing_code: a.pairing_code,
                    })
                    .await,
                }],
            }),
            Err(e) => Err(e),
        },
    };
    match report {
        Ok(r) => {
            if cli.json {
                println!("{}", r.to_json());
            } else {
                print!("{}", r.render());
            }
            if r.passed() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::from(2)
        }
    }
}
