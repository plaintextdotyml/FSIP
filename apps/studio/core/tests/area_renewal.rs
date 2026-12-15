//! Renewal of area pointers by the server (change 2027-01-J): a pointer close
//! to expiry is re-signed with the online key (same content), the client
//! opens the area even after the original expiry. Without renewal Studio
//! shows "Areas expire on …".
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use common::*;
use fsip_client_core::clock::CoreClock;
use fsip_protocol::spaces::SpacePointer;
use fsip_protocol::{Envelope, ServerId};
use fsip_studio_core::access::LinkForm;

/// Shared, adjustable clock for server and client.
struct Shared(Arc<AtomicI64>);

impl fsip_trust::Clock for Shared {
    fn now_unix(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn now() -> i64 {
    fsip_protocol::UtcTime::now_system().unix()
}

fn read_pointer(path: &std::path::Path) -> SpacePointer {
    let env = Envelope::from_slice(&std::fs::read(path).unwrap()).unwrap();
    serde_json::from_slice(&env.payload_bytes().unwrap()).unwrap()
}

async fn store_with_area(
    tmp: &std::path::Path,
    srv: &TestServer,
) -> (fsip_studio_core::Studio, String, String) {
    let studio = new_store(tmp, srv, "bereich").await;
    save_item(&studio, "de.indie.open", "Open Game", "For everyone").await;
    save_item(&studio, "de.indie.bonus", "Patron Bonus", "Link only").await;
    let v = studio
        .access_create("patrons", "Patrons", "static")
        .await
        .unwrap();
    let space = v.spaces[0].id.clone();
    studio
        .access_place("de.indie.bonus", "patrons")
        .await
        .unwrap();
    let link = studio
        .access_link(LinkForm {
            space: "patrons".into(),
            label: "Tier".into(),
            passphrase_mode: "none".into(),
            ..LinkForm::default()
        })
        .await
        .unwrap();
    let o = studio.publish(None).await.unwrap();
    assert!(o.report.ok, "{:?}", o.report);
    (studio, space, link.link)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_renews_pointer_and_client_opens_area() {
    let tmp = tempfile::tempdir().unwrap();
    let t = Arc::new(AtomicI64::new(now()));
    let srv = start_server_opts(tmp.path(), None, true, Arc::new(Shared(t.clone()))).await;
    let (studio, space, link) = store_with_area(tmp.path(), &srv).await;
    let v = studio.server().await.unwrap();
    assert!(v.info.as_ref().unwrap().renews_areas);
    assert!(v.areas_expire.is_none(), "{:?}", v.areas_expire);

    let core = client_clock(
        &tmp.path().join("client"),
        br#"{"network": {"allow_http_private": true}}"#,
        CoreClock::Manual(t.clone()),
    );
    let id: ServerId = core
        .add_server(&srv.base)
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id).await.unwrap();
    let plan = core.link_push(&link).unwrap().unwrap();
    core.link_unlock_space(&plan.id, None).await.unwrap();

    let ptr_file = tmp
        .path()
        .join("srv/fsip/pub/spaces")
        .join(&space)
        .join("pointer.json");
    let old = read_pointer(&ptr_file);

    // Not due: nothing happens.
    let r = fsip_server::admin::renew::renew_once(&srv.admin, false)
        .await
        .unwrap();
    assert!(r.pointers.is_empty(), "{r:?}");

    // Shortly before expiry: the server re-signs the pointer (same content).
    t.store(old.expires.unix() - 86_400, Ordering::SeqCst);
    let r = fsip_server::admin::renew::renew_once(&srv.admin, false)
        .await
        .unwrap();
    assert_eq!(r.pointers.len(), 1, "{r:?}");
    let new = read_pointer(&ptr_file);
    assert!(new.expires > old.expires);
    assert_eq!(new.snapshot, old.snapshot);
    assert_eq!(new.epoch, old.epoch);
    assert_eq!(new.space, old.space);

    // After the original expiry: timestamp renewed, pointer not due again.
    t.store(old.expires.unix() + 86_400, Ordering::SeqCst);
    let r = fsip_server::admin::renew::renew_once(&srv.admin, false)
        .await
        .unwrap();
    assert!(r.timestamp.is_some() && r.pointers.is_empty(), "{r:?}");
    core.sync(&id).await.unwrap();
    let out = core.sync_space(&id, &space).await.unwrap();
    assert_eq!(out.items, 1);
    let view = core.store_view(&id, false).await.unwrap();
    assert_eq!(view.unlocked.len(), 1);
    assert_eq!(view.unlocked[0].items[0].item_id, "de.indie.bonus");

    // The old pointer alone would have expired by now.
    assert!(old.expires.unix() < t.load(Ordering::SeqCst));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_renewal_studio_shows_expiry() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server_opts(tmp.path(), None, false, fsip_server::clock::system()).await;
    let (studio, space, _) = store_with_area(tmp.path(), &srv).await;
    let v = studio.server().await.unwrap();
    assert!(!v.info.as_ref().unwrap().renews_areas);
    let when: fsip_protocol::UtcTime = v.areas_expire.expect("notice").parse().unwrap();
    let ptr = read_pointer(
        &tmp.path()
            .join("srv/fsip/pub/spaces")
            .join(&space)
            .join("pointer.json"),
    );
    assert_eq!(when, ptr.expires);
    // Text of the notice in the UI.
    let en = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/i18n/en.js"),
    )
    .unwrap();
    assert!(en.contains(
        "\"overview.areasExpire\": \"Areas expire on {date} – publish again or enable automatic renewal\""
    ));
}
