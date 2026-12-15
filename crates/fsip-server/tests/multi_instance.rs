//! Multiple instances with shared state (Postgres, optionally Redis).
//!
//! Run only if real services are given:
//! `FSIP_TEST_POSTGRES_URL=postgres://…?sslmode=disable FSIP_TEST_REDIS_URL=redis://… \
//!  cargo test -p fsip-server --features postgres,redis --test multi_instance`
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use std::sync::Arc;

use fsip_server::conformance::client::Device;
use fsip_server::conformance::{self, Outcome};
use fsip_server::store::Stores;
use fsip_server::store::pool::PoolConfig;
use fsip_server::store::redis::RedisState;

fn env(name: &str) -> Option<String> {
    let v = std::env::var(name).ok();
    if v.is_none() {
        eprintln!("{name} not set; test skipped");
    }
    v
}

fn shared() -> Option<Stores> {
    let pg = env("FSIP_TEST_POSTGRES_URL")?;
    let mut s = Stores::postgres(&pg, PoolConfig::default()).unwrap();
    if let Some(r) = env("FSIP_TEST_REDIS_URL") {
        let state = RedisState::connect(&r, "fsiptest:", PoolConfig::default()).unwrap();
        s = s.with_redis(Arc::new(state));
    }
    Some(s)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reference_server_conforms_with_shared_state() {
    let Some(stores) = shared() else { return };
    let h = common::start(stores).await;
    let results = conformance::run_all(h.conformance()).await;
    for r in &results {
        assert_eq!(r.outcome, Outcome::Pass, "{}", r.name);
    }
}

/// A DPoP proof accepted by instance A is rejected by instance B,
/// even if B is a separate process with its own connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dpop_replay_via_other_instance_is_rejected() {
    let (Some(a_stores), Some(b_stores)) = (shared(), shared()) else {
        return;
    };
    let a = common::start(a_stores).await;
    let b = common::start_at(b_stores, Some(&a.base)).await;
    let client = a.client();
    let dev = Device::random().unwrap();
    let url = client.me("/session");
    let token = client.token(&dev, &a.base, true).unwrap();
    let proof = client.proof(&dev, "GET", &url, &token).unwrap();
    let headers = [("authorization", format!("DPoP {token}")), ("dpop", proof)];
    let first = client.send("GET", &url, &headers, None).await.unwrap();
    assert_eq!(first.status, 200, "{}", first.describe());
    let at_b = format!("{}/fsip/me/session", b.local);
    let replay = client.send("GET", &at_b, &headers, None).await.unwrap();
    assert_eq!(replay.status, 401, "{}", replay.describe());
    // A fresh proof works on B.
    let fresh = client.proof(&dev, "GET", &url, &token).unwrap();
    let ok = client
        .send(
            "GET",
            &at_b,
            &[("authorization", format!("DPoP {token}")), ("dpop", fresh)],
            None,
        )
        .await
        .unwrap();
    assert_eq!(ok.status, 200, "{}", ok.describe());
}

/// Live notices: what instance A sends arrives at B's SSE connections.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_notices_reach_the_other_instance() {
    use fsip_server::store::redis::RedisEvents;
    let (Some(url), Some(a_stores), Some(b_stores)) =
        (env("FSIP_TEST_REDIS_URL"), shared(), shared())
    else {
        return;
    };
    let channel = format!("fsiptest:events:{}", fsip_server::ids::random_id(""));
    let ev_a = RedisEvents::new(&url, &channel).unwrap();
    let ev_b = RedisEvents::new(&url, &channel).unwrap();
    let a = common::start_with(a_stores, None, Some(ev_a.clone())).await;
    let b = common::start_with(b_stores, Some(&a.base), Some(ev_b.clone())).await;
    ev_a.subscribe(Arc::downgrade(&a.server.ctx));
    ev_b.subscribe(Arc::downgrade(&b.server.ctx));
    let mut sse = reqwest::Client::new()
        .get(format!("{}/fsip/pub/events", b.local))
        .header("FSIP-Version", "2027-01")
        .send()
        .await
        .unwrap();
    assert_eq!(sse.status(), 200);
    // A Redis subscription takes a moment.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    a.server.ctx.events.publish(
        None,
        fsip_protocol::EventName::SnapshotChanged,
        fsip_protocol::EventData {
            version: Some(42),
            ..Default::default()
        },
    );
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut seen = String::new();
    while tokio::time::Instant::now() < deadline && !seen.contains("snapshot.changed") {
        let next = tokio::time::timeout(std::time::Duration::from_secs(2), sse.chunk()).await;
        if let Ok(Ok(Some(c))) = next {
            seen.push_str(&String::from_utf8_lossy(&c));
        }
    }
    assert!(seen.contains("snapshot.changed"), "{seen}");
    assert!(seen.contains("\"version\":42"), "{seen}");
}
