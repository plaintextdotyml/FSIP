//! Attacks from client guide §4: old timestamps, swapped chunks, paths with `..`,
//! foreign server IDs, references into the local network. A conforming client MUST reject all of them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::path::Path;

use fsip_client_core::ClientError;
use fsip_client_core::install::InstallOptions;
use fsip_client_core::testkit::{TestStore, test_core};
use fsip_protocol::{PayloadKind, ServerId};
use fsip_trust::TrustError;
use serde_json::json;

const APP: &[u8] = b"#!/bin/sh\nexit 0\n";

fn simple(net: &Path) -> TestStore {
    let mut s = TestStore::new(net, "store.example");
    s.add_item("de.x.app", "App", &[("linux", "x64")], json!({}));
    s.add_release(
        "de.x.app",
        1,
        "1",
        &[("bin/app", APP)],
        json!([]),
        None,
        None,
    );
    s.publish();
    s
}

async fn added(
    tmp: &Path,
    net: &Path,
) -> (
    fsip_client_core::ClientCore<fsip_client_core::net::dir::DirTransport>,
    ServerId,
) {
    let (core, _) = test_core(&tmp.join("client"), net, fsip_policy::Policy::default()).unwrap();
    let id = core
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    (core, id)
}

#[tokio::test]
async fn old_timestamp_is_rejected_and_state_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = simple(&net);
    let old_ts = s.timestamp_file();
    s.add_release(
        "de.x.app",
        2,
        "2",
        &[("bin/app", APP)],
        json!([]),
        None,
        None,
    );
    s.publish();
    let (core, id) = added(tmp.path(), &net).await;
    let v = core.sync(&id).await.unwrap().snapshot_version;
    // Replay of an old (validly signed) timestamp.
    s.write("fsip/pub/timestamp.json", &old_ts);
    let e = core.sync(&id).await.unwrap_err();
    assert!(
        matches!(e, ClientError::Trust(TrustError::Rollback { .. })),
        "{e}"
    );
    assert_eq!(core.servers().unwrap()[0].snapshot_version, Some(v));
    // Expired timestamp: no new downloads.
    s.timestamp_validity = 60;
    s.publish();
    core.clock().advance(3600);
    let e = core.sync(&id).await.unwrap_err();
    assert!(
        matches!(e, ClientError::Trust(TrustError::Expired { .. })),
        "{e}"
    );
    // The last verified timestamp is valid for one more day – then no more downloads.
    core.clock().advance(2 * 86_400);
    let e = core
        .install(&id, "de.x.app", &InstallOptions::default())
        .await
        .unwrap_err();
    assert!(
        matches!(e, ClientError::Trust(TrustError::Expired { .. })),
        "{e}"
    );
    assert!(core.library().await.unwrap().is_empty());
}

#[tokio::test]
async fn manipulated_chunk_is_rejected_without_install() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let s = simple(&net);
    let chunks = s.host_dir().join("fsip/chunks");
    for e in std::fs::read_dir(&chunks).unwrap().flatten() {
        std::fs::write(e.path(), b"boese").unwrap();
    }
    let (core, id) = added(tmp.path(), &net).await;
    core.sync(&id).await.unwrap();
    let e = core
        .install(&id, "de.x.app", &InstallOptions::default())
        .await
        .unwrap_err();
    assert!(
        matches!(
            e,
            ClientError::Delivery(fsip_delivery::DeliveryError::HashMismatch { .. })
        ),
        "{e}"
    );
    assert!(core.library().await.unwrap().is_empty());
    assert!(
        !tmp.path()
            .join("client/apps")
            .read_dir()
            .map(|mut d| d.any(|e| e.unwrap().path().join("de-x-app").exists()))
            .unwrap_or(false)
    );
    assert_eq!(
        core.downloads().jobs[0].state,
        fsip_client_core::downloads::JobState::Failed
    );
}

#[tokio::test]
async fn dotdot_path_and_bad_steps_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = TestStore::new(&net, "store.example");
    s.add_item("de.x.evil", "Evil", &[("linux", "x64")], json!({}));
    s.add_release(
        "de.x.evil",
        1,
        "1",
        &[("../../outside", APP)],
        json!([]),
        None,
        None,
    );
    s.add_item("de.x.steps", "Steps", &[("linux", "x64")], json!({}));
    s.add_release(
        "de.x.steps",
        1,
        "1",
        &[("bin/a", APP)],
        json!([{"type": "file_association", "extension": ".desktop", "launch": "default"}]),
        None,
        None,
    );
    s.add_item("de.x.script", "Script", &[("linux", "x64")], json!({}));
    s.add_release(
        "de.x.script",
        1,
        "1",
        &[("bin/a", APP)],
        json!([{"type": "x-run-script", "cmd": "rm -rf ~"}]),
        None,
        None,
    );
    s.publish();
    let (core, id) = added(tmp.path(), &net).await;
    core.sync(&id).await.unwrap();
    let e = core
        .install(&id, "de.x.evil", &InstallOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(e, ClientError::Delivery(_)), "{e}");
    assert!(
        !tmp.path().join("client/outside").exists()
            && !tmp.path().join("client/apps/outside").exists()
    );
    // Blocked extension: the signed head already violates the structure rules.
    assert!(
        core.install(&id, "de.x.steps", &InstallOptions::default())
            .await
            .is_err()
    );
    let e = core
        .install(&id, "de.x.script", &InstallOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(e, ClientError::Install(_)), "{e}");
    assert!(core.library().await.unwrap().is_empty());
}

#[tokio::test]
async fn foreign_server_ids_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    // fsip.json names the ID of another server.
    let s = simple(&net);
    let other = TestStore::new(&tmp.path().join("other"), "store.example");
    let m: serde_json::Value = json!({
        "fsip": ["2027-01"], "version": 99, "server": {"name": "Fremd"},
        "id": other.server.server_id.to_string(), "profiles": {"core": 1}
    });
    let forged = s.server.target(PayloadKind::Server, &m);
    s.write(".well-known/fsip.json", &forged.file);
    let (core, _) = test_core(
        &tmp.path().join("client"),
        &net,
        fsip_policy::Policy::default(),
    )
    .unwrap();
    let e = core.add_server("store.example").await.unwrap_err();
    assert!(
        matches!(e, ClientError::Trust(TrustError::ServerIdMismatch { .. })),
        "{e}"
    );

    // The policy names another ID than the server.
    s.write_server_manifest();
    let policy = fsip_policy::Policy::from_json(
        json!({"servers": {"managed": [{"origin": "https://store.example",
                                        "server_id": other.server.server_id.to_string()}]}})
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let (pcore, _) = test_core(&tmp.path().join("client2"), &net, policy).unwrap();
    assert!(matches!(
        pcore.add_server("store.example").await,
        Err(ClientError::Policy(_))
    ));

    // Remembered ID (TOFU), then another server appears at the same address:
    // as long as it is in the list, that is an alarm.
    core.add_server("store.example").await.unwrap();
    std::fs::remove_dir_all(&net).unwrap();
    let _impostor = simple(&net);
    let e = core.add_server("store.example").await.unwrap_err();
    assert!(matches!(e, ClientError::IdentityAlarm { .. }), "{e}");
}

#[tokio::test]
async fn internet_server_may_not_reference_lan() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = TestStore::new(&net, "store.example");
    s.chunks_endpoint = Some("https://192.168.1.10/fsip/chunks".into());
    s.add_item("de.x.app", "App", &[("linux", "x64")], json!({}));
    s.add_release(
        "de.x.app",
        1,
        "1",
        &[("bin/app", APP)],
        json!([]),
        None,
        None,
    );
    s.publish();
    // The chunks would even be available at the LAN address.
    let lan = net.join("192.168.1.10/fsip/chunks");
    std::fs::create_dir_all(&lan).unwrap();
    for e in std::fs::read_dir(s.host_dir().join("fsip/chunks"))
        .unwrap()
        .flatten()
    {
        std::fs::copy(e.path(), lan.join(e.file_name())).unwrap();
    }
    let (core, id) = added(tmp.path(), &net).await;
    core.sync(&id).await.unwrap();
    let e = core
        .install(&id, "de.x.app", &InstallOptions::default())
        .await
        .unwrap_err();
    assert!(e.to_string().contains("Zone rule"), "{e}");
    // The default policy rejects servers reachable only via HTTP.
    assert!(matches!(
        core.add_server("http://store.example").await,
        Err(ClientError::Policy(_))
    ));
}

#[tokio::test]
async fn origin_not_in_root_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    // Serve a foreign server's signed files under one's own domain.
    let s = simple(&net);
    let mirror = net.join("mirror.example");
    copy_dir(&s.host_dir(), &mirror);
    let (core, _) = test_core(
        &tmp.path().join("client"),
        &net,
        fsip_policy::Policy::default(),
    )
    .unwrap();
    let e = core.add_server("mirror.example").await.unwrap_err();
    assert!(
        matches!(e, ClientError::Trust(TrustError::OriginNotAllowed(_))),
        "{e}"
    );
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

/// Security review H4: if `root/` is behind an access rule (401/403) or the
/// server answers 5xx, the client must not treat that as "no newer root". Otherwise
/// it would never see a key rotation. Only 404 ends the chain.
#[tokio::test]
async fn root_chain_401_403_5xx_is_not_end_of_chain() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let _s = simple(&net);
    let (core, id) = added(tmp.path(), &net).await;
    core.sync(&id).await.unwrap();
    let next_root = "/fsip/pub/root/2.json";
    for status in [401u16, 403, 500, 503] {
        core.transport().set_status(next_root, Some(status));
        let e = core.sync(&id).await.unwrap_err();
        assert!(matches!(e, ClientError::KeyCheck(_)), "{status}: {e}");
        assert_eq!(e.code(), "key_check");
        let s = &core.servers().unwrap()[0];
        assert_eq!(s.badge, "key_check", "{status}");
        assert!(
            s.key_check
                .as_deref()
                .unwrap()
                .contains(&status.to_string())
        );
        // Warning state: no downloads, not even via the product page.
        let e = core
            .install(&id, "de.x.app", &InstallOptions::default())
            .await
            .unwrap_err();
        assert!(matches!(e, ClientError::Blocked(_)), "{status}: {e}");
        let p = core.product(&id, "de.x.app").await.unwrap();
        assert!(p.blocked_reason.unwrap().contains("Key check"));
        // The ping also checks the chain and does not lift the warning.
        assert!(matches!(
            core.ping(&id).await.unwrap_err(),
            ClientError::KeyCheck(_)
        ));
        assert!(core.servers().unwrap()[0].key_check.is_some());
    }
    // Only a successful check (404 = end) allows downloads again.
    core.transport().set_status(next_root, None);
    core.ping(&id).await.unwrap();
    let s = &core.servers().unwrap()[0];
    assert!(s.key_check.is_none());
    assert_ne!(s.badge, "key_check");
    core.install(&id, "de.x.app", &InstallOptions::default())
        .await
        .unwrap();
}

/// The same applies on first contact: a 403 on `root/2` is not silently skipped.
#[tokio::test]
async fn add_server_with_forbidden_root_chain_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let _s = simple(&net);
    let (core, _) = test_core(
        &tmp.path().join("client"),
        &net,
        fsip_policy::Policy::default(),
    )
    .unwrap();
    core.transport()
        .set_status("/fsip/pub/root/2.json", Some(403));
    let e = core.add_server("store.example").await.unwrap_err();
    assert!(matches!(e, ClientError::KeyCheck(_)), "{e}");
    assert!(core.servers().unwrap().is_empty());
    // 404 (no newer root) is the regular end.
    core.transport()
        .set_status("/fsip/pub/root/2.json", Some(404));
    core.add_server("store.example").await.unwrap();
}
