//! Delegations (spec §4): publisher keys, signature requirement, preserved across key rotation.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_cli::commands::{delegate, keys, license, release};
use fsip_protocol::{Arch, ItemId, Os};

#[tokio::test]
async fn delegated_manifests_need_the_publisher() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![]);
    add_item(&p, "de.studio.spiel", "app", None);
    add_item(&p, "de.studio.tool", "app", None);
    let build = tmp.path().join("build");
    write(&build, "bin/spiel", &noise(50_000, 3));

    // The publisher creates their key, the operator delegates.
    let mut pwp = pw().with_scope(delegate::PUBLISHER_SCOPE, "herausgeber");
    let key = tmp.path().join("studio.key.json");
    let (kid, public) = delegate::keygen(&key, fast_kdf(), &mut pwp).unwrap();
    let spec = delegate::DelegationSpec {
        name: "Studio".into(),
        keys: vec![delegate::parse_public_key(&public).unwrap()],
        threshold: 1,
        items: vec![ItemId::new("de.studio.spiel")],
    };
    assert_eq!(delegate::add(&p, &spec, &mut pw()).unwrap(), 2);
    assert!(delegate::add(&p, &spec, &mut pw()).is_err(), "duplicate");
    assert!(delegate::list(&p).unwrap().contains("de.studio.spiel"));
    // The public key can also be read directly from the file.
    assert_eq!(
        delegate::parse_public_key(key.to_str().unwrap())
            .unwrap()
            .public,
        public
    );

    // Without a key or with a foreign key: rejected.
    let o = release_opts("de.studio.spiel", "1.0.0", "linux", "x64", &build);
    assert!(release::run(&p, &o, &mut pwp).is_err());
    let other = tmp.path().join("fremd.key.json");
    delegate::keygen(&other, fast_kdf(), &mut pwp).unwrap();
    let mut bad = o.clone();
    bad.publisher_keys = vec![other.clone()];
    assert!(release::run(&p, &bad, &mut pwp).is_err());
    // Non-delegated item with a publisher key: rejected.
    let mut tool = release_opts("de.studio.tool", "1.0.0", "linux", "x64", &build);
    tool.publisher_keys = vec![key.clone()];
    assert!(release::run(&p, &tool, &mut pwp).is_err());
    tool.publisher_keys.clear();
    release::run(&p, &tool, &mut pwp).unwrap();

    let mut good = o.clone();
    good.publisher_keys = vec![key.clone()];
    release::run(&p, &good, &mut pwp).unwrap();
    let out = out_dir(tmp.path());
    publish(&p, &out);

    // The client checks root v2 and the publisher signature.
    let mut c = Client::connect(&out, p.server_id().unwrap(), fsip_trust::SystemClock).await;
    c.refresh().await.unwrap();
    let m = c.manifest("de.studio.spiel", Os::Linux, Arch::X64).await;
    assert_eq!(m.item.as_str(), "de.studio.spiel");
    let env_file = std::fs::read(
        p.manifest_path(&c.releases("de.studio.spiel").await.releases[0].targets[0].manifest),
    )
    .unwrap();
    let env = fsip_protocol::Envelope::from_slice(&env_file).unwrap();
    assert!(env.signatures.iter().any(|s| s.keyid == kid.to_string()));

    // targets rotation: the publisher signature is preserved.
    keys::rotate(&p, "targets", &mut pw()).unwrap();
    publish(&p, &out);
    let mut c = Client::connect(&out, p.server_id().unwrap(), fsip_trust::SystemClock).await;
    c.refresh().await.unwrap();
    c.manifest("de.studio.spiel", Os::Linux, Arch::X64).await;

    // Adding licenses changes the head → only with the publisher key.
    assert!(license::add(&p, &ItemId::new("de.studio.spiel"), 1, &[], &[], &mut pwp).is_err());

    // Remove the delegation → possible without a publisher again.
    delegate::remove(&p, "Studio", &mut pw()).unwrap();
    let o2 = release_opts("de.studio.spiel", "1.1.0", "linux", "x64", &build);
    release::run(&p, &o2, &mut pwp).unwrap();
}
