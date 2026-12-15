//! Ratings in the client (`feedback@1`, level 1, change 2027-01-J) end to end:
//! `fsip` declares the block in the manifest, `fsip-serverd` reads it at startup, the
//! client shows the summary (anonymously, without a token), rates only with an account,
//! loads nothing with "Show ratings: Off" and, for an unconfirmed server ID, only after a click.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;
#[path = "common/issuer.rs"]
mod issuer;

use std::sync::{Arc, Mutex};

use common::*;
use fsip_auth::http::{HttpRequest, HttpResponse};
use fsip_client_core::clock::CoreClock;
use fsip_client_core::net::http::HttpTransport;
use fsip_client_core::net::{ByteStream, Transport};
use fsip_client_core::testkit::test_core_with;
use fsip_policy::Zone;
use fsip_protocol::ServerId;

const APP: &str = "de.e2e.app";
const CUSTOMER: &str = "customer-1";

/// Records every request to `{me}`/`{pub}` and whether a token was attached.
struct Recording {
    inner: HttpTransport,
    seen: Arc<Mutex<Vec<(String, bool)>>>,
}

impl Transport for Recording {
    type F = <HttpTransport as Transport>::F;
    type A = <HttpTransport as Transport>::A;

    fn fetcher(&self, zone: Zone) -> fsip_client_core::Result<Self::F> {
        self.inner.fetcher(zone)
    }

    fn auth_http(&self) -> &Self::A {
        self.inner.auth_http()
    }

    fn request(
        &self,
        zone: Zone,
        req: HttpRequest,
    ) -> impl Future<Output = fsip_client_core::Result<HttpResponse>> + Send {
        let token = req.headers.iter().any(|(k, _)| {
            k.eq_ignore_ascii_case("authorization") || k.eq_ignore_ascii_case("dpop")
        });
        if let Ok(mut s) = self.seen.lock() {
            s.push((req.url.clone(), token));
        }
        self.inner.request(zone, req)
    }

    fn stream(
        &self,
        zone: Zone,
        url: &str,
        headers: Vec<(String, String)>,
    ) -> impl Future<Output = fsip_client_core::Result<ByteStream>> + Send {
        self.inner.stream(zone, url, headers)
    }
}

#[tokio::test]
async fn ratings_in_the_client() {
    let tmp = tempfile::tempdir().unwrap();
    let (store_l, base) = listener().await;
    let (as_l, issuer) = listener().await;
    let p = new_project(
        tmp.path(),
        base.trim_start_matches("http://"),
        Some(dynamic(&issuer)),
    );
    add_item(&p, APP, None);
    let b = tmp.path().join("b");
    write(&b, "bin/app", b"#!/bin/sh\necho 1\n");
    release(&p, APP, "1.0.0", &b, false);
    std::fs::write(
        fsip_cli::feedback::path(&p),
        br#"{"rating": {"scale": "stars", "labels": {"1": {"en": "Poor"}, "5": {"en": "Excellent"}}},
             "verification": {"method": "accounts"}}"#,
    )
    .unwrap();
    let out = tmp.path().join("www");
    publish(&p, &out);
    let keys = export_keys(&p, tmp.path(), &[]);
    let cfg = daemon_toml(tmp.path(), &base, &out, &issuer, &keys, None);
    let _srv = start(store_l, &base, &cfg).await;
    let asrv = issuer::start(as_l, &issuer, &base, CUSTOMER);

    let policy =
        fsip_policy::Policy::from_json(br#"{"network": {"allow_http_private": true}}"#).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let transport = Recording {
        inner: HttpTransport::new(Arc::new(policy.clone()), "fsip-e2e/0").unwrap(),
        seen: seen.clone(),
    };
    let (core, _runner) = test_core_with(
        &tmp.path().join("client"),
        transport,
        policy,
        CoreClock::System,
        Box::new(issuer::AutoLoginBrowser(asrv.clone())),
    )
    .unwrap();
    let id: ServerId = core.add_server(&base).await.unwrap().id.parse().unwrap();
    core.sync(&id).await.unwrap();

    // Unconfirmed server ID: no fetch until the click.
    let pv = core.product(&id, APP).await.unwrap();
    let r = pv.rating.unwrap();
    assert!(r.deferred && r.summary.is_none());
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|(u, _)| !u.contains("/feedback/"))
    );
    let r = core.feedback_load(&id, APP).await.unwrap().unwrap();
    assert_eq!(r.scale, "stars");
    assert_eq!(r.summary.as_ref().unwrap().count, 0);
    assert_eq!(r.labels.get("5").map(String::as_str), Some("Excellent"));
    assert!(!r.can_rate, "no rating without an account");

    // Confirmed and signed in: rate, change, delete.
    core.confirm_server(&id).unwrap();
    core.login(&id, false).await.unwrap();
    let r = core
        .feedback_rate(&id, APP, Some(4))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.mine, Some(4));
    assert_eq!(r.summary.as_ref().unwrap().count, 1);
    assert!(
        core.feedback_rate(&id, APP, Some(9)).await.is_err(),
        "outside the scale"
    );
    let r = core.feedback_rate(&id, APP, None).await.unwrap().unwrap();
    assert_eq!(r.mine, None);
    // No token to {pub}/feedback, always one to {me}/feedback.
    for (u, token) in seen.lock().unwrap().iter() {
        if u.contains("/fsip/pub/feedback/") {
            assert!(!token, "Token an {u}");
        }
        if u.contains("/fsip/me/feedback/") {
            assert!(token);
        }
    }

    // "Show ratings: Off": no section, no request.
    let mut prefs = core.ui_prefs().unwrap();
    prefs.feedback = fsip_client_core::prefs::FeedbackPref::Off;
    core.set_ui_prefs(&prefs).unwrap();
    let before = seen.lock().unwrap().len();
    assert!(core.product(&id, APP).await.unwrap().rating.is_none());
    assert!(
        seen.lock().unwrap()[before..]
            .iter()
            .all(|(u, _)| !u.contains("/feedback/"))
    );
}
