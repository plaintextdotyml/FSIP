//! Channels end to end: Studio publishes Stable and Beta; the client follows
//! Stable, switches to Beta (normal update), back to Stable (no
//! automatic downgrade, reinstall only on request) and afterwards gets
//! newer Stable versions as a normal update again.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_client_core::install::InstallOptions;
use fsip_protocol::ServerId;

const ITEM: &str = "de.test.snake";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn channels_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = new_store(tmp.path(), &srv, "store").await;
    save_item(&studio, ITEM, "Snake", "Schlange").await;
    add_release(&studio, tmp.path(), ITEM, "1.0.0", "stable").await;
    studio.publish(None).await.unwrap();

    let core = client(&tmp.path().join("client"));
    let id: ServerId = core
        .add_server(&srv.base)
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id).await.unwrap();
    core.install(&id, ITEM, &InstallOptions::default())
        .await
        .unwrap();
    let ch = core.channels(&id, ITEM).await.unwrap();
    assert_eq!(ch.following, "stable");
    assert_eq!(ch.options.len(), 1, "only channels that exist: {ch:?}");

    // Beta appears only for those who switch.
    add_release(&studio, tmp.path(), ITEM, "1.1.0-beta", "beta").await;
    studio.publish(None).await.unwrap();
    core.sync(&id).await.unwrap();
    let lib = core.check_updates(&id).await.unwrap();
    assert!(lib[0].update.is_none(), "Stable users see no Beta update");
    let ch = core.channels(&id, ITEM).await.unwrap();
    let names: Vec<&str> = ch.options.iter().map(|o| o.channel.as_str()).collect();
    assert_eq!(names, ["stable", "beta"]);

    let sw = core.set_channel(&id, ITEM, "beta").await.unwrap();
    assert_eq!(sw.outcome, "update");
    assert_eq!(sw.version.as_deref(), Some("1.1.0-beta"));
    let v = core.update(&id, ITEM).await.unwrap();
    assert_eq!(v.version, "1.1.0-beta");
    assert_eq!(v.channel, "beta");
    assert_eq!(v.follow_channel, "beta");

    // Back to Stable: Stable only has older versions → no automatic downgrade.
    let sw = core.set_channel(&id, ITEM, "stable").await.unwrap();
    assert_eq!(sw.outcome, "reinstall");
    assert_eq!(sw.version.as_deref(), Some("1.0.0"));
    let lib = core.check_updates(&id).await.unwrap();
    assert!(lib[0].update.is_none());
    assert_eq!(lib[0].version, "1.1.0-beta");
    assert_eq!(lib[0].follow_channel, "stable");
    // A normal update does not downgrade either.
    assert!(core.update(&id, ITEM).await.is_err());
    assert_eq!(
        core.channels(&id, ITEM).await.unwrap().installed_version,
        "1.1.0-beta"
    );

    // Reinstall on explicit request.
    core.reinstall_in_channel(&id, ITEM).unwrap();
    let v = core.update(&id, ITEM).await.unwrap();
    assert_eq!(v.version, "1.0.0");
    assert_eq!(v.channel, "stable");
    assert!(!core.channels(&id, ITEM).await.unwrap().reinstall_pending);

    // New Stable version: normal update; Beta versions stay out.
    add_release(&studio, tmp.path(), ITEM, "1.2.0", "stable").await;
    add_release(&studio, tmp.path(), ITEM, "1.3.0-beta", "beta").await;
    studio.publish(None).await.unwrap();
    core.sync(&id).await.unwrap();
    let lib = core.check_updates(&id).await.unwrap();
    assert_eq!(lib[0].update.as_ref().unwrap().version, "1.2.0");
    assert_eq!(core.update(&id, ITEM).await.unwrap().version, "1.2.0");

    // Unknown channel is rejected.
    assert!(core.set_channel(&id, ITEM, "nightly").await.is_err());
}
