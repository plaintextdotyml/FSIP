//! `fsip-example-custom-server <dir> <public_url> <entitlements-seed-hex> <issuer> <jwks.json> <db>`
#![forbid(unsafe_code)]

use std::net::SocketAddr;
use std::process::ExitCode;

use fsip_example_custom_server::{Config, build};

#[tokio::main]
async fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [dir, url, seed, issuer, jwks, db] = a.as_slice() else {
        eprintln!("usage: <dir> <public_url> <seed-hex> <issuer> <jwks.json> <db>");
        return ExitCode::from(2);
    };
    let seed = match hex::decode(seed.trim())
        .ok()
        .and_then(|v| v.try_into().ok())
    {
        Some(s) => s,
        None => {
            eprintln!("seed: 64 hex characters expected");
            return ExitCode::from(2);
        }
    };
    let cfg = Config {
        dir: dir.into(),
        public_url: url.clone(),
        entitlements_seed: seed,
        issuer: issuer.clone(),
        jwks_json: std::fs::read_to_string(jwks).unwrap_or_default(),
        database: db.into(),
    };
    let server = match build(&cfg).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("startup aborted: {e}");
            return ExitCode::FAILURE;
        }
    };
    let Ok(listener) = tokio::net::TcpListener::bind("127.0.0.1:8080").await else {
        eprintln!("127.0.0.1:8080 is in use");
        return ExitCode::FAILURE;
    };
    let app = server
        .router()
        .into_make_service_with_connect_info::<SocketAddr>();
    match axum::serve(listener, app).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
