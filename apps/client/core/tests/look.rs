//! Design `look@1` in the client: sync, verification, files, turning off by
//! user, policy and server ID state (draft 7.2, 7.5; A-42).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use fsip_client_core::prefs::{StoreDesigns, UiPrefs};
use fsip_client_core::testkit::{TestStore, test_core};
use fsip_protocol::ServerId;
use serde_json::json;

fn store(
    net: &std::path::Path,
    look: serde_json::Value,
    files: &[fsip_look::templates::TemplateAsset],
) -> TestStore {
    let mut s = TestStore::new(net, "store.example");
    s.add_item(
        "de.firma.tool",
        "Firma Tool",
        &[("linux", "x64")],
        json!({}),
    );
    for f in files {
        s.write(
            &format!(
                "fsip/pub/assets/{}",
                fsip_look::media::hash_of(&f.bytes).trim_start_matches("sha256:")
            ),
            &f.bytes,
        );
    }
    s.look = Some(look);
    s.publish();
    s
}

#[tokio::test]
async fn look_is_checked_and_switchable() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let (doc, files) = fsip_look::templates::template("pixel", &Default::default()).unwrap();
    let mut s = store(&net, doc, &files);
    let mut policy = fsip_policy::Policy::default();
    let (core, _) = test_core(&tmp.path().join("c"), &net, policy.clone()).unwrap();
    let id: ServerId = core
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id).await.unwrap();

    // Unconfirmed server ID: policy default `static`.
    let v = core.store_look(&id, 60).await.unwrap();
    assert_eq!(
        (v.state.as_str(), v.reason.as_deref()),
        ("static", Some("unverified"))
    );
    let r = v.resolved.unwrap();
    assert_eq!(r.type_.display.font, "pixelify");
    let a = core.look_asset(&id, "sky").unwrap();
    assert!(a.url.starts_with("data:image/png;base64,"));

    // Confirmed: full design.
    core.confirm_server(&id).unwrap();
    let v = core.store_look(&id, 60).await.unwrap();
    assert_eq!(v.state, "full");

    // User: colors only, off; per store off.
    core.set_ui_prefs(&UiPrefs {
        store_designs: StoreDesigns::Colors,
        ..Default::default()
    })
    .unwrap();
    let v = core.store_look(&id, 60).await.unwrap();
    assert_eq!((v.state.as_str(), v.resolved.is_none()), ("colors", true));
    core.set_ui_prefs(&UiPrefs {
        store_designs: StoreDesigns::Off,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(core.store_look(&id, 60).await.unwrap().state, "off");
    core.set_ui_prefs(&UiPrefs::default()).unwrap();
    core.set_store_look_prefs(&id, Some(false), None).unwrap();
    let v = core.store_look(&id, 60).await.unwrap();
    assert_eq!(
        (v.state.as_str(), v.reason.as_deref()),
        ("off", Some("store"))
    );
    core.set_store_look_prefs(&id, Some(true), Some(true))
        .unwrap();
    let v = core.store_look(&id, 60).await.unwrap();
    assert!(v.paused && v.state == "full");

    // Policy: level and user right.
    policy.ui.store_look.level = fsip_policy::LookLevel::Colors;
    policy.ui.store_look.user_can_change = false;
    let (core2, _) = test_core(&tmp.path().join("c2"), &net, policy).unwrap();
    let id2: ServerId = core2
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core2.sync(&id2).await.unwrap();
    let v = core2.store_look(&id2, 0).await.unwrap();
    assert_eq!(
        (v.state.as_str(), v.reason.as_deref(), v.user_can_change),
        ("colors", Some("policy"), false)
    );

    // A rejected look: default with code (fallback).
    s.look = Some(json!({"look": 1, "schemes": ["light"], "palette": {"accent": "url(x)"}}));
    s.publish();
    core.sync(&id).await.unwrap();
    let v = core.store_look(&id, 0).await.unwrap();
    assert_eq!(
        (v.state.as_str(), v.reason.as_deref(), v.code.as_deref()),
        ("off", Some("rejected"), Some("look.css_like"))
    );

    // Without a look: default.
    s.look = None;
    s.publish();
    core.sync(&id).await.unwrap();
    assert_eq!(core.store_look(&id, 0).await.unwrap().state, "default");
}

#[test]
fn video_samples_are_checked_by_the_core() {
    let tmp = tempfile::tempdir().unwrap();
    let (core, _) = test_core(tmp.path(), tmp.path(), fsip_policy::Policy::default()).unwrap();
    let frame = |t: f64, l: f64| fsip_look::flash::Sample {
        t,
        luma: vec![l; 16],
        red: vec![false; 16],
    };
    let blink: Vec<_> = (0..60)
        .map(|i| frame(f64::from(i) * 50.0, if i % 2 == 0 { 0.0 } else { 1.0 }))
        .collect();
    assert!(core.look_video_flashes(&blink));
    let calm: Vec<_> = (0..60).map(|i| frame(f64::from(i) * 50.0, 0.3)).collect();
    assert!(!core.look_video_flashes(&calm));
    // Nonsensical samples: rather the still image.
    assert!(core.look_video_flashes(&[fsip_look::flash::Sample {
        t: f64::NAN,
        luma: vec![],
        red: vec![]
    }]));
}
