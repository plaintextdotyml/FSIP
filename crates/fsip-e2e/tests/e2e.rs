//! End to end: `fsip` (init/add/release/publish/keys export) → `fsip-serverd`
//! (static + dynamic, built from TOML) → client core over HTTP: add server,
//! catalog, install, second release with chunk reuse, protected
//! release with sign-in (test issuer, DPoP) → entitlements → keys → installation.
//! Attacks: chunks stay unreadable without an entitlement.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;
#[path = "common/issuer.rs"]
mod issuer;

use std::sync::Arc;

use common::*;

use fsip_client_core::ClientError;
use fsip_client_core::clock::CoreClock;
use fsip_client_core::install::InstallOptions;
use fsip_client_core::net::http::HttpTransport;
use fsip_client_core::testkit::test_core_with;
use fsip_delivery::{ContentKey, ContentKeyring, Fetcher, ServerLocations, decode_chunk};
use fsip_protocol::{Envelope, ItemId, ReleaseManifest, ServerId};
use serde_json::json;

const APP: &str = "de.e2e.app";
const PAID: &str = "de.e2e.kauf";
const CUSTOMER: &str = "customer-1";

fn build_v1(dir: &std::path::Path) -> Vec<u8> {
    let big = noise(300_000, 1);
    write(dir, "bin/app", b"#!/bin/sh\necho v1\n");
    write(dir, "data/big.bin", &big);
    write(dir, "data/other.bin", &noise(60_000, 2));
    big
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn packing_tool_server_client() {
    let tmp = tempfile::tempdir().unwrap();
    let (store_l, base) = listener().await;
    let (as_l, issuer) = listener().await;

    // ── Operator: build the store with fsip ──────────────────────────────────
    let p = new_project(
        tmp.path(),
        base.trim_start_matches("http://"),
        Some(dynamic(&issuer)),
    );
    add_item(&p, APP, None);
    add_item(&p, PAID, Some("purchase"));
    let b1 = tmp.path().join("build1");
    let big_v1 = build_v1(&b1);
    release(&p, APP, "1.0.0", &b1, false);
    let paid_build = tmp.path().join("paid");
    write(&paid_build, "bin/app", b"#!/bin/sh\necho paid\n");
    write(&paid_build, "data/level.bin", &noise(80_000, 7));
    release(&p, PAID, "1.0.0", &paid_build, true);
    let out = tmp.path().join("www");
    publish(&p, &out);

    // ── fsip-serverd: keys from `fsip keys export`, entitlement for customer-1 ─
    let keys = export_keys(&p, tmp.path(), &[PAID]);
    let seed = json!({"entitlements": [{"sub": CUSTOMER, "entitlement":
        {"item": PAID, "grant": ["download"], "source": "purchase"}}]});
    let cfg = daemon_toml(tmp.path(), &base, &out, &issuer, &keys, Some(seed));
    let srv = start(store_l, &base, &cfg).await;
    let asrv = issuer::start(as_l, &issuer, &base, CUSTOMER);

    // ── Client over HTTP (policy allows HTTP only on the local network) ───────
    let policy =
        fsip_policy::Policy::from_json(br#"{"network": {"allow_http_private": true}}"#).unwrap();
    let transport = HttpTransport::new(Arc::new(policy.clone()), "fsip-e2e/0").unwrap();
    let (core, _runner) = test_core_with(
        &tmp.path().join("client"),
        transport,
        policy,
        CoreClock::System,
        Box::new(issuer::AutoLoginBrowser(asrv.clone())),
    )
    .unwrap();
    let summary = core.add_server(&base).await.unwrap();
    let id: ServerId = summary.id.parse().unwrap();
    assert_eq!(id, p.server_id().unwrap());
    let r = core.sync(&id).await.unwrap();
    assert!(
        r.changed.iter().any(|n| n == &format!("releases/{APP}")),
        "{r:?}"
    );
    let view = core.store_view(&id, false).await.unwrap();
    let shown: Vec<String> = view
        .tabs
        .iter()
        .flat_map(|t| &t.blocks)
        .flat_map(|b| &b.items)
        .map(|c| c.item_id.clone())
        .collect();
    assert!(shown.iter().any(|i| i == APP), "{shown:?}");

    // Install (free).
    let lib = core
        .install(&id, APP, &InstallOptions::default())
        .await
        .unwrap();
    assert_eq!(lib.version, "1.0.0");
    let dir = std::path::PathBuf::from(&lib.install_dir);
    assert_eq!(std::fs::read(dir.join("data/big.bin")).unwrap(), big_v1);
    let first = lib.last_transfer.unwrap();
    assert_eq!(first.reused_chunks, 0);
    assert!(first.fetched_chunks >= 8, "{first:?}");

    // ── Second release: small change in the middle of a large file ───────────
    let b2 = tmp.path().join("build2");
    build_v1(&b2);
    let mut big_v2 = big_v1.clone();
    for b in &mut big_v2[150_000..150_100] {
        *b ^= 0x5a;
    }
    write(&b2, "data/big.bin", &big_v2);
    write(&b2, "bin/app", b"#!/bin/sh\necho v2\n");
    release(&p, APP, "1.1.0", &b2, false);
    publish(&p, &out);
    let r = core.sync(&id).await.unwrap();
    assert!(
        r.changed.iter().any(|n| n == &format!("releases/{APP}")),
        "{r:?}"
    );
    let lib = core.update(&id, APP).await.unwrap();
    assert_eq!(lib.version, "1.1.0");
    assert_eq!(std::fs::read(dir.join("data/big.bin")).unwrap(), big_v2);
    assert_eq!(
        std::fs::read(dir.join("bin/app")).unwrap(),
        b"#!/bin/sh\necho v2\n"
    );
    let t = lib.last_transfer.unwrap();
    assert_eq!(t.reused_files, 1, "other.bin unchanged: {t:?}");
    assert!(
        t.reused_chunks >= 5 && t.reused_bytes >= 200_000,
        "chunks from big.bin reused: {t:?}"
    );
    assert!(
        t.fetched_chunks <= 4 && t.fetched_chunks >= 1,
        "only new chunks fetched: {t:?}"
    );
    assert!(t.fetched_bytes < 100_000, "{t:?}");

    // ── Protected, without sign-in: no keys → installation fails ─────────────
    let e = core
        .install(&id, PAID, &InstallOptions::default())
        .await
        .unwrap_err();
    assert!(
        matches!(e, ClientError::Delivery(_)),
        "not decryptable without a key: {e}"
    );

    // ── Sign in (PKCE + DPoP) → entitlements → {me}/keys → installation ──────
    core.login(&id, false).await.unwrap();
    assert!(*asrv.tokens_issued.lock().unwrap() >= 1);
    let s = core
        .servers()
        .unwrap()
        .into_iter()
        .find(|s| s.id == summary.id)
        .unwrap();
    assert_eq!(s.session, "signed_in", "{s:?}");
    assert!(s.registration, "auth.registration from [dynamic.auth]");
    let lib = core
        .install(&id, PAID, &InstallOptions::default())
        .await
        .unwrap();
    let pdir = std::path::PathBuf::from(&lib.install_dir);
    assert_eq!(
        std::fs::read(pdir.join("data/level.bin")).unwrap(),
        noise(80_000, 7)
    );

    // ── Personal data per account (security review H1, B.7) ──────────────────
    account_data_is_separated_and_wiped(&core, &id, &asrv).await;

    // ── End of an entitlement (spec §8): keep, remove without policy, remove with policy ─
    revocation(&srv, &core, &id, &tmp.path().join("client2"), &base, &asrv).await;

    // ── Attacks ───────────────────────────────────────────────────────────────
    attack_chunks_without_entitlement(&base, &issuer, &p).await;
}

fn ent(on_revoke: Option<fsip_protocol::OnRevoke>) -> fsip_protocol::Entitlement {
    fsip_protocol::Entitlement {
        item: ItemId::new(PAID),
        grant: vec![fsip_protocol::Grant::Download],
        source: fsip_protocol::EntitlementSource::Purchase,
        channels: None,
        valid_until: None,
        on_revoke,
        seat: None,
        state: None,
        ended_reason: None,
        ended_at: None,
    }
}

/// Refund after installation: the item stays launchable, no updates,
/// keys deleted. `remove` without a managed server → only an offer; with policy
/// `auto_remove` and a managed server → removed (saves backed up, logged).
async fn revocation(
    srv: &Server,
    core: &fsip_client_core::ClientCore<HttpTransport>,
    id: &ServerId,
    other_dir: &std::path::Path,
    base: &str,
    asrv: &std::sync::Arc<issuer::AsState>,
) {
    use fsip_client_core::access::{AccessState, Removal};
    use fsip_protocol::{EndedReason, OnRevoke};
    let ctx = &srv.server.ctx;
    let item = ItemId::new(PAID);
    core.login(id, false).await.unwrap();
    core.uninstall(id, PAID, fsip_client_core::install::SaveChoice::Delete)
        .await
        .unwrap();
    let lib = core
        .install(id, PAID, &InstallOptions::default())
        .await
        .unwrap();
    assert_eq!(lib.access.state, AccessState::Active);
    let names = core.db().personal_secret_names(id).unwrap();
    assert!(
        names
            .iter()
            .any(|n| n.contains(&format!("/content/{PAID}/")))
    );

    // An expired or old head is not an end: a sync without a new revision
    // changes nothing.
    core.refresh_account(id).await.unwrap();
    let lib = core.library().await.unwrap();
    assert_eq!(
        lib.iter().find(|l| l.item_id == PAID).unwrap().access.state,
        AccessState::Active
    );

    // Refund (keep).
    fsip_server::entitlements::end(ctx, CUSTOMER, &item, EndedReason::Refunded).unwrap();
    core.refresh_account(id).await.unwrap();
    let v = core
        .library()
        .await
        .unwrap()
        .into_iter()
        .find(|l| l.item_id == PAID)
        .unwrap();
    assert_eq!(v.access.state, AccessState::Ended);
    assert_eq!(v.access.reason.as_deref(), Some("refunded"));
    assert_eq!(v.access.removal, Removal::None);
    let names = core.db().personal_secret_names(id).unwrap();
    assert!(
        !names
            .iter()
            .any(|n| n.contains(&format!("/content/{PAID}/"))),
        "content keys deleted: {names:?}"
    );
    assert!(matches!(
        core.enqueue_update(
            id,
            PAID,
            fsip_client_core::downloads::JobClass::User,
            false,
            None
        ),
        Err(ClientError::AccessEnded)
    ));
    // It stays launchable (no start block): the core attempts the start; the
    // test file just is not executable.
    match core.launch(id, PAID, None, true, false).await {
        Ok(()) | Err(ClientError::Io(_)) => {}
        Err(e) => panic!("start blocked: {e}"),
    }

    // Bought again: the marker disappears.
    fsip_server::entitlements::grant(ctx, CUSTOMER, ent(Some(OnRevoke::Remove))).unwrap();
    core.refresh_account(id).await.unwrap();
    let v = core
        .library()
        .await
        .unwrap()
        .into_iter()
        .find(|l| l.item_id == PAID)
        .unwrap();
    assert_eq!(v.access.state, AccessState::Active);

    // remove, server not managed → only an offer, nothing deleted.
    fsip_server::entitlements::end(ctx, CUSTOMER, &item, EndedReason::RoleRemoved).unwrap();
    core.refresh_account(id).await.unwrap();
    let v = core
        .library()
        .await
        .unwrap()
        .into_iter()
        .find(|l| l.item_id == PAID)
        .unwrap();
    assert_eq!(v.access.removal, Removal::Offered);
    assert!(v.access.notice_pending);
    assert!(core.apply_removals().await.is_empty());
    assert!(std::path::Path::new(&v.install_dir).exists());
    core.revoke_notice_shown(id, PAID).unwrap();

    // Policy auto_remove and a managed server → removed automatically.
    fsip_server::entitlements::grant(ctx, CUSTOMER, ent(Some(OnRevoke::Remove))).unwrap();
    let policy = fsip_policy::Policy::from_json(
        format!(
            r#"{{"network": {{"allow_http_private": true}},
                "entitlements": {{"auto_remove": true}},
                "servers": {{"managed": [{{"origin": "{base}"}}]}}}}"#
        )
        .as_bytes(),
    )
    .unwrap();
    let transport = HttpTransport::new(Arc::new(policy.clone()), "fsip-e2e/0").unwrap();
    let (c2, _r) = test_core_with(
        other_dir,
        transport,
        policy,
        CoreClock::System,
        Box::new(issuer::AutoLoginBrowser(asrv.clone())),
    )
    .unwrap();
    for (o, r) in c2.add_managed_servers().await {
        r.unwrap_or_else(|e| panic!("{o}: {e}"));
    }
    c2.sync(id).await.unwrap();
    c2.login(id, false).await.unwrap();
    let v = c2
        .install(id, PAID, &InstallOptions::default())
        .await
        .unwrap();
    fsip_server::entitlements::end(ctx, CUSTOMER, &item, EndedReason::RoleRemoved).unwrap();
    c2.refresh_account(id).await.unwrap();
    let lv = c2
        .library()
        .await
        .unwrap()
        .into_iter()
        .find(|l| l.item_id == PAID)
        .unwrap();
    assert_eq!(lv.access.removal, Removal::Scheduled);
    let log = c2.apply_removals().await;
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].outcome, "removed");
    assert_eq!(log[0].reason.as_deref(), Some("role_removed"));
    assert!(!std::path::Path::new(&v.install_dir).exists());
    assert_eq!(c2.removal_log().len(), 1);
    assert!(
        c2.library()
            .await
            .unwrap()
            .iter()
            .all(|l| l.item_id != PAID)
    );
    // Grant again for the following checks.
    fsip_server::entitlements::grant(ctx, CUSTOMER, ent(None)).unwrap();

    // Without a persistent keystore (Linux without Secret Service): account data only
    // in memory, no account rows on disk.
    let policy =
        fsip_policy::Policy::from_json(br#"{"network": {"allow_http_private": true}}"#).unwrap();
    let transport = HttpTransport::new(Arc::new(policy.clone()), "fsip-e2e/0").unwrap();
    let dir3 = other_dir.with_extension("no-store");
    let (c3, _r) = fsip_client_core::testkit::test_core_with_secrets(
        &dir3,
        transport,
        policy,
        CoreClock::System,
        Box::new(issuer::AutoLoginBrowser(asrv.clone())),
        Box::new(fsip_auth::MemoryStore::default()),
    )
    .unwrap();
    let s3 = c3.add_server(base).await.unwrap();
    let id3: ServerId = s3.id.parse().unwrap();
    c3.sync(&id3).await.unwrap();
    c3.login(&id3, false).await.unwrap();
    let srv3 = c3.servers().unwrap().remove(0);
    assert_eq!(srv3.session, "signed_in");
    assert_eq!(c3.db().personal_count(&id3).unwrap(), 0);
    c3.db().checkpoint().unwrap();
    let raw = std::fs::read(dir3.join("data/client.db")).unwrap();
    let hay = String::from_utf8_lossy(&raw);
    assert!(!hay.contains(CUSTOMER) && !hay.contains("enc:v1:"));
}

/// Content keys and the entitlement list live only in the account's scope. An
/// account switch deletes the previous account's data; the new account cannot use its
/// keys; signing out deletes everything personal, public data stays.
async fn account_data_is_separated_and_wiped(
    core: &fsip_client_core::ClientCore<HttpTransport>,
    id: &ServerId,
    asrv: &std::sync::Arc<issuer::AsState>,
) {
    use fsip_client_core::install::SaveChoice;
    use fsip_client_core::scope::CacheScope;
    let db = core.db();
    let names = db.personal_secret_names(id).unwrap();
    assert!(!names.is_empty(), "account keys remembered");
    let customer = CacheScope::account(CUSTOMER).unwrap();
    for n in &names {
        assert!(n.contains(customer.as_str()), "key name with account: {n}");
        assert!(!n.contains(CUSTOMER), "ID only as a hash: {n}");
        assert!(core.secrets().get(n).unwrap().is_some());
    }
    assert!(
        db.cache_count(id, &customer).unwrap() >= 1,
        "list in the account scope"
    );
    let public_before = db.cache_count(id, &CacheScope::public()).unwrap();
    assert!(public_before > 0);
    // Never anything personal in the public scope.
    let ent: Option<serde_json::Value> = db
        .cached(id, &CacheScope::public(), "entitlements/items", "x")
        .unwrap();
    assert!(ent.is_none());

    // Account data is stored only encrypted in the database (decision 7).
    db.checkpoint().unwrap();
    let data = core.config().data_dir.clone();
    let mut bytes = std::fs::read(data.join("client.db")).unwrap();
    bytes.extend(std::fs::read(data.join("client.db-wal")).unwrap_or_default());
    let hay = String::from_utf8_lossy(&bytes);
    assert!(!hay.contains(CUSTOMER), "no `sub` in plaintext");
    assert!(
        !hay.contains("entitlements/items"),
        "no row name in plaintext"
    );
    assert!(hay.contains("enc:v1:"), "encrypted records present");
    let copy = std::fs::read(data.join("client.db")).unwrap();

    // Account switch without signing out: different `sub` → customer-1's data gone.
    core.uninstall(id, PAID, SaveChoice::Delete).await.unwrap();
    *asrv.sub.lock().unwrap() = "customer-2".into();
    core.login(id, false).await.unwrap();
    for n in &names {
        assert!(core.secrets().get(n).unwrap().is_none(), "deleted: {n}");
    }
    assert_eq!(db.cache_count(id, &customer).unwrap(), 0);
    // customer-2 has no entitlement and cannot get customer-1's keys.
    let e = core
        .install(id, PAID, &InstallOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(e, ClientError::Delivery(_)), "{e}");

    // Back to customer-1: keys again from the server, installation works.
    *asrv.sub.lock().unwrap() = CUSTOMER.into();
    core.login(id, false).await.unwrap();
    core.install(id, PAID, &InstallOptions::default())
        .await
        .unwrap();
    let names = db.personal_secret_names(id).unwrap();
    assert!(!names.is_empty());

    // Sign out: everything personal gone, public data stays.
    core.logout(id).await.unwrap();
    assert_eq!(db.personal_count(id).unwrap(), 0);
    for n in &names {
        assert!(core.secrets().get(n).unwrap().is_none(), "deleted: {n}");
    }
    assert_eq!(
        db.cache_count(id, &CacheScope::public()).unwrap(),
        public_before
    );
    let s = core
        .servers()
        .unwrap()
        .into_iter()
        .find(|s| s.id == id.to_string())
        .unwrap();
    assert_eq!(s.session, "revoked");
    // After signing out the data key is gone: a copy of the database taken
    // earlier contains only unreadable records.
    assert!(
        names
            .iter()
            .all(|n| core.secrets().get(n).unwrap().is_none())
    );
    let dek = fsip_auth::store::keys::dek(&id.to_string(), customer.as_str());
    assert!(core.secrets().get(&dek).unwrap().is_none());
    assert!(String::from_utf8_lossy(&copy).contains("enc:v1:"));
}

/// Whoever fetches the encrypted chunks without an entitlement and key
/// gets nothing readable; the server gives no keys to another account.
async fn attack_chunks_without_entitlement(
    base: &str,
    issuer: &str,
    p: &fsip_cli::project::Project,
) {
    let fetcher = fsip_delivery::http::ReqwestFetcher::new("attacker/0").unwrap();
    let loc = ServerLocations::new(base, &Default::default());
    // Manifest of the protected item from the project (served publicly).
    let list: fsip_protocol::ReleaseList =
        serde_json::from_slice(&std::fs::read(p.releases_path(&ItemId::new(PAID))).unwrap())
            .unwrap();
    let mhash = list.releases[0].targets[0].manifest;
    let head_file = fetcher
        .fetch(
            &loc.content(fsip_delivery::fetch::dirs::MANIFESTS, &mhash),
            1 << 20,
        )
        .await
        .unwrap();
    let head: ReleaseManifest = serde_json::from_slice(
        &Envelope::from_slice(&head_file)
            .unwrap()
            .payload_bytes()
            .unwrap(),
    )
    .unwrap();
    let parts = fsip_delivery::load_parts(&fetcher, &loc, &head)
        .await
        .unwrap();
    let plan = fsip_delivery::InstallPlan::from_parts(&head, &parts).unwrap();
    let chunk = plan.files[0].chunks[0].clone();
    assert!(chunk.key_id.is_some(), "protected chunks are encrypted");
    let stored = fetcher
        .fetch(&loc.chunk_urls(&chunk.hash, None)[0], 1 << 24)
        .await
        .unwrap();
    let item = ItemId::new(PAID);
    assert!(decode_chunk(&chunk, &stored, &ContentKeyring::new(), &item).is_err());
    let mut guessed = ContentKeyring::new();
    guessed.insert(
        chunk.key_id.clone().unwrap(),
        ContentKey::from_bytes([0u8; 32]),
    );
    assert!(decode_chunk(&chunk, &stored, &guessed, &item).is_err());

    // Another account with a valid, bound token: no entitlement → 403.
    let conf = fsip_server::conformance::ConformanceConfig {
        base_url: base.to_owned(),
        issuer: issuer.to_owned(),
        audience: base.to_owned(),
        issuer_key: issuer_key(),
        pub_path: "/fsip/pub".into(),
        me_path: "/fsip/me".into(),
        protected_item: PAID.into(),
        paid_offer: None,
        free_offer: None,
        webhook_path: None,
        sse_timeout_secs: None,
    };
    let client = fsip_server::conformance::client::Client::new(conf).unwrap();
    let other = fsip_server::conformance::client::Device::for_sub("customer-2".into()).unwrap();
    let r = client
        .me_call(&other, "GET", &format!("/keys/{PAID}"), None, None)
        .await
        .unwrap();
    assert_eq!(r.status, 403, "{}", r.describe());
    let r = client
        .me_call(&other, "GET", "/entitlements", None, None)
        .await
        .unwrap();
    assert_eq!(r.status, 200, "{}", r.describe());
    // The rightful customer gets the keys (cross-check via the same path).
    let customer = fsip_server::conformance::client::Device::for_sub(CUSTOMER.into()).unwrap();
    let r = client
        .me_call(&customer, "GET", &format!("/keys/{PAID}"), None, None)
        .await
        .unwrap();
    assert_eq!(r.status, 200, "{}", r.describe());
}
