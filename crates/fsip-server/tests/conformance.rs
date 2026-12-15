//! Server conformance tests (server guide §3) against the reference server, in memory and with SQLite.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use fsip_server::conformance::{self, Outcome};
use fsip_server::store::Stores;

async fn run(stores: Stores) {
    let h = common::start(stores).await;
    let results = conformance::run_all(h.conformance()).await;
    for r in &results {
        assert_eq!(r.outcome, Outcome::Pass, "{}", r.name);
    }
    assert_eq!(results.len(), 9);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reference_server_conforms_in_memory() {
    run(Stores::in_memory()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reference_server_conforms_with_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    run(Stores::sqlite(&dir.path().join("fsip.db")).unwrap()).await;
}
