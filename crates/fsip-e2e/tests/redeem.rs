//! Redeeming in the client (spec §8 "Redeeming", change 2027-01-J) end to end: `fsip-serverd`
//! with a start code → client core over HTTP: rejected without sign-in, redeemed after
//! sign-in (the difference of the lists yields the unlocked item), repeating it
//! has no effect, an unknown code has its own reason; a link with the code leaves nothing
//! in logs or the database.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;
#[path = "common/issuer.rs"]
mod issuer;

use std::sync::Arc;

use common::*;
use fsip_client_core::ClientError;
use fsip_client_core::clock::CoreClock;
use fsip_client_core::net::http::HttpTransport;
use fsip_client_core::testkit::test_core_with;
use fsip_protocol::ServerId;
use serde_json::json;

const PAID: &str = "de.e2e.kauf";
const CUSTOMER: &str = "customer-1";
const CODE: &str = "GIFT-7KQ2-M4NX";

#[tokio::test]
async fn redeem_in_the_client() {
    let tmp = tempfile::tempdir().unwrap();
    let (store_l, base) = listener().await;
    let (as_l, issuer) = listener().await;
    let mut d = dynamic(&issuer);
    d.profiles.insert("redeem".into(), 1);
    let p = new_project(tmp.path(), base.trim_start_matches("http://"), Some(d));
    add_item(&p, PAID, Some("purchase"));
    let build = tmp.path().join("paid");
    write(&build, "bin/app", b"#!/bin/sh\necho paid\n");
    release(&p, PAID, "1.0.0", &build, true);
    let out = tmp.path().join("www");
    publish(&p, &out);
    let keys = export_keys(&p, tmp.path(), &[PAID]);
    let seed = json!({"redeem_codes": [{"code": CODE, "entitlement":
        {"item": PAID, "grant": ["download"], "source": "redeem"}}]});
    let cfg = daemon_toml(tmp.path(), &base, &out, &issuer, &keys, Some(seed));
    let _srv = start(store_l, &base, &cfg).await;
    let asrv = issuer::start(as_l, &issuer, &base, CUSTOMER);

    let policy =
        fsip_policy::Policy::from_json(br#"{"network": {"allow_http_private": true}}"#).unwrap();
    let transport = HttpTransport::new(Arc::new(policy.clone()), "fsip-e2e/0").unwrap();
    let client_dir = tmp.path().join("client");
    let (core, _runner) = test_core_with(
        &client_dir,
        transport,
        policy,
        CoreClock::System,
        Box::new(issuer::AutoLoginBrowser(asrv.clone())),
    )
    .unwrap();
    let id: ServerId = core.add_server(&base).await.unwrap().id.parse().unwrap();
    core.sync(&id).await.unwrap();

    // Link with code: only a plan, nothing redeemed, nothing fetched.
    let link = format!(
        "fsip://{}/unlock#c1.{CODE}",
        base.trim_start_matches("http://")
    );
    let plan = core.link_push(&link).unwrap().unwrap();
    assert_eq!(plan.action, "unlock");
    assert_eq!(plan.known.as_deref(), Some(id.to_string().as_str()));
    assert_eq!(plan.code.as_deref(), Some(CODE));

    // Without sign-in: no redeeming (account needed).
    let e = core.redeem(&id, CODE, None).await.unwrap_err();
    assert!(
        matches!(&e, ClientError::Redeem { reason, .. } if reason == "holder_not_allowed"),
        "{e}"
    );
    core.login(&id, false).await.unwrap();
    let r = core.redeem(&id, &CODE.to_lowercase(), None).await.unwrap();
    assert_eq!(r.unlocked.len(), 1, "{r:?}");
    assert_eq!(r.unlocked[0].item, PAID);
    assert_ne!(r.unlocked[0].name, PAID, "name from the catalog");
    // The same holder again: no effect, no error.
    let again = core.redeem(&id, CODE, None).await.unwrap();
    assert!(again.unlocked.is_empty());
    let e = core.redeem(&id, "NIX-NIX-NIX", None).await.unwrap_err();
    assert!(
        matches!(&e, ClientError::Redeem { reason, .. } if reason == "not_found"),
        "{e}"
    );
    core.link_close(&plan.id).unwrap();
    assert!(core.link_current().unwrap().is_none());

    // The code is in no file of the client (database, logs).
    drop(core);
    let norm = CODE.replace('-', "");
    for f in walk(&client_dir) {
        let bytes = std::fs::read(&f).unwrap_or_default();
        for needle in [CODE.as_bytes(), norm.as_bytes()] {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle),
                "Code in {}",
                f.display()
            );
        }
    }
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}
