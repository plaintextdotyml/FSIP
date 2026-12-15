//! Check against two running instances (mode "cluster"): a DPoP proof
//! accepted by instance A must be rejected by instance B.
//!
//! Runs only with details from the environment (otherwise skipped):
//!
//! ```text
//! FSIP_LIVE_A=http://127.0.0.1:18081 FSIP_LIVE_B=http://127.0.0.1:18082 \
//! FSIP_LIVE_PUBLIC=http://127.0.0.1:18080 FSIP_LIVE_ISSUER=https://login.test \
//! FSIP_LIVE_ISSUER_SEED=/path/issuer.seed \
//!   cargo test -p fsip-serverd --test live_cluster -- --nocapture
//! ```
//! The test issuer comes from `fsip-conformance-server gen-issuer`
//! (`[auth] jwks_file` of both instances points to its `issuer.jwks.json`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use fsip_server::conformance::ConformanceConfig;
use fsip_server::conformance::client::{Client, Device};
use fsip_server::jose::JwsSigner;

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

#[tokio::test]
async fn dpop_replay_across_two_processes() {
    let (Some(a), Some(b), Some(public), Some(issuer), Some(seed)) = (
        env("FSIP_LIVE_A"),
        env("FSIP_LIVE_B"),
        env("FSIP_LIVE_PUBLIC"),
        env("FSIP_LIVE_ISSUER"),
        env("FSIP_LIVE_ISSUER_SEED"),
    ) else {
        eprintln!("FSIP_LIVE_* not set; skipped");
        return;
    };
    let seed = fsip_server::daemon::parse_seed32(&std::fs::read_to_string(seed).unwrap()).unwrap();
    let key = JwsSigner::ed25519_from_seed(&seed)
        .unwrap()
        .with_kid("fsip-conformance");
    let client = Client::new(ConformanceConfig {
        base_url: public.clone(),
        issuer,
        audience: public.clone(),
        issuer_key: key,
        pub_path: "/fsip/pub".into(),
        me_path: "/fsip/me".into(),
        protected_item: "x".into(),
        paid_offer: None,
        free_offer: None,
        webhook_path: None,
        sse_timeout_secs: None,
    })
    .unwrap();
    let dev = Device::random().unwrap();
    let htu = client.me("/session");
    let token = client.token(&dev, &public, true).unwrap();
    let proof = client.proof(&dev, "GET", &htu, &token).unwrap();
    let h = [("authorization", format!("DPoP {token}")), ("dpop", proof)];
    let at_a = format!("{a}/fsip/me/session");
    let at_b = format!("{b}/fsip/me/session");
    let first = client.send("GET", &at_a, &h, None).await.unwrap();
    println!("A, new proof:             {}", first.status);
    assert_eq!(first.status, 200, "{}", first.describe());
    let replay = client.send("GET", &at_b, &h, None).await.unwrap();
    println!(
        "B, same proof:          {} {}",
        replay.status,
        replay.fsip_code().unwrap_or_default()
    );
    assert_eq!(replay.status, 401, "{}", replay.describe());
    let fresh = client.proof(&dev, "GET", &htu, &token).unwrap();
    let ok = client
        .send(
            "GET",
            &at_b,
            &[("authorization", format!("DPoP {token}")), ("dpop", fresh)],
            None,
        )
        .await
        .unwrap();
    println!("B, new proof:             {}", ok.status);
    assert_eq!(ok.status, 200, "{}", ok.describe());
}
