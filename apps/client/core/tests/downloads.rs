//! Download manager (client guide §3a, server guide §2): retry after 429/503, parallelism per host,
//! chunk-exact resume after a restart, priority, wait reasons, cancelling.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::path::Path;
use std::sync::Arc;

use fsip_client_core::ClientCore;
use fsip_client_core::downloads::{DownloadSettings, JobClass, JobState, WaitReason};
use fsip_client_core::install::InstallOptions;
use fsip_client_core::net::dir::{DirTransport, Fault};
use fsip_client_core::platform::FixedPowerNet;
use fsip_client_core::testkit::{TestStore, test_core};
use fsip_policy::TimeWindow;
use fsip_protocol::ServerId;
use serde_json::json;

const CHUNKS: &str = "/fsip/chunks/";

/// File made of `n` different chunks (the testkit splits into 64 bytes).
fn big(n: usize, salt: u8) -> Vec<u8> {
    (0..n * 64)
        .map(|i| ((i / 64) as u8).wrapping_mul(31) ^ salt ^ (i as u8))
        .collect()
}

fn store(net: &Path, extra: serde_json::Value) -> TestStore {
    let mut s = TestStore::new(net, "store.example");
    s.manifest_extra = extra;
    s.add_item("de.x.app", "App", &[("linux", "x64")], json!({}));
    s.add_item("de.x.two", "Two", &[("linux", "x64")], json!({}));
    let data = big(24, 1);
    s.add_release(
        "de.x.app",
        1,
        "1.0",
        &[("bin/app", b"#!/bin/sh\nexit 0\n"), ("data/blob", &data)],
        json!([]),
        None,
        None,
    );
    s.add_release(
        "de.x.two",
        1,
        "1.0",
        &[
            ("bin/two", b"#!/bin/sh\nexit 0\n"),
            ("data/blob", &big(4, 9)),
        ],
        json!([]),
        None,
        None,
    );
    s.publish();
    s
}

async fn setup(
    base: &Path,
    extra: serde_json::Value,
) -> (TestStore, ClientCore<DirTransport>, ServerId) {
    let net = base.join("net");
    let s = store(&net, extra);
    let (core, _) = test_core(&base.join("client"), &net, fsip_policy::Policy::default()).unwrap();
    let id: ServerId = core
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id).await.unwrap();
    (s, core, id)
}

fn job_state(core: &ClientCore<DirTransport>, item: &str) -> (JobState, Option<WaitReason>) {
    let j = core
        .jobs()
        .into_iter()
        .rev()
        .find(|j| j.item_id == item)
        .unwrap();
    (j.state, j.wait_reason)
}

#[tokio::test]
async fn retry_after_is_honored_and_503_without_header_backs_off() {
    let tmp = tempfile::tempdir().unwrap();
    let (_s, core, id) = setup(tmp.path(), json!({})).await;
    let f = core.transport().dir_fetcher();
    f.add_fault(Fault {
        prefix: CHUNKS.into(),
        status: 429,
        retry_after: Some(5),
        times: 1,
        after: 0,
    });
    core.enqueue_install(&id, "de.x.app", "App", &InstallOptions::default())
        .unwrap();
    assert_eq!(core.pump_downloads().await, 1);
    let j = core.jobs().pop().unwrap();
    assert_eq!(j.state, JobState::Waiting);
    assert_eq!(j.wait_reason, Some(WaitReason::RateLimited));
    assert!(j.retry_after_server);
    let retry_at = j.retry_at.unwrap();
    assert_eq!(retry_at, core.clock_now() + 5);
    // No request to the host before expiry.
    let before = f.requests_with_prefix(CHUNKS);
    assert_eq!(core.pump_downloads().await, 0);
    assert_eq!(f.requests_with_prefix(CHUNKS), before);
    // "Try now" does not change a server's Retry-After.
    core.download_now(j.id).unwrap();
    assert_eq!(core.pump_downloads().await, 0);
    core.clock().advance(6);
    assert_eq!(core.pump_downloads().await, 1);
    assert_eq!(job_state(&core, "de.x.app").0, JobState::Done);

    // 503 without Retry-After: retry with a growing interval.
    f.add_fault(Fault {
        prefix: CHUNKS.into(),
        status: 503,
        retry_after: None,
        times: 2,
        after: 0,
    });
    core.enqueue_install(&id, "de.x.two", "Two", &InstallOptions::default())
        .unwrap();
    core.pump_downloads().await;
    let j = core.jobs().pop().unwrap();
    assert_eq!(j.wait_reason, Some(WaitReason::Backoff));
    assert!(!j.retry_after_server);
    let first = j.retry_at.unwrap() - core.clock_now();
    assert!((1..=2).contains(&first), "{first}");
    core.clock().advance(first);
    core.pump_downloads().await;
    let j = core.jobs().pop().unwrap();
    assert_eq!(j.attempts, 2);
    let second = j.retry_at.unwrap() - core.clock_now();
    assert!((1..=4).contains(&second), "{second}");
    core.clock().advance(60);
    core.pump_downloads().await;
    assert_eq!(job_state(&core, "de.x.two").0, JobState::Done);
}

#[tokio::test]
async fn max_parallel_is_never_exceeded() {
    let tmp = tempfile::tempdir().unwrap();
    let (_s, core, id) = setup(tmp.path(), json!({"delivery": {"max_parallel": 2}})).await;
    let f = core.transport().dir_fetcher();
    f.set_delay_ms(15);
    core.install(&id, "de.x.app", &InstallOptions::default())
        .await
        .unwrap();
    assert_eq!(f.max_in_flight(), 2);

    // Without a setting at most 4 per host.
    let tmp2 = tempfile::tempdir().unwrap();
    let (_s2, core2, id2) = setup(tmp2.path(), json!({})).await;
    let f2 = core2.transport().dir_fetcher();
    f2.set_delay_ms(15);
    core2
        .install(&id2, "de.x.app", &InstallOptions::default())
        .await
        .unwrap();
    assert_eq!(f2.max_in_flight(), 4);
}

#[tokio::test]
async fn finished_chunks_are_not_reloaded_after_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    let net = base.join("net");
    let _s = store(&net, json!({"delivery": {"max_parallel": 1}}));
    let client = base.join("client");
    let id = {
        let (core, _) = test_core(&client, &net, fsip_policy::Policy::default()).unwrap();
        let id: ServerId = core
            .add_server("store.example")
            .await
            .unwrap()
            .id
            .parse()
            .unwrap();
        core.sync(&id).await.unwrap();
        let f = core.transport().dir_fetcher();
        // After 10 chunks the connection breaks.
        f.add_fault(Fault {
            prefix: CHUNKS.into(),
            status: 503,
            retry_after: Some(30),
            times: 1,
            after: 10,
        });
        core.enqueue_install(&id, "de.x.app", "App", &InstallOptions::default())
            .unwrap();
        core.pump_downloads().await;
        let j = core.jobs().pop().unwrap();
        assert_eq!(j.state, JobState::Waiting);
        assert!(j.bytes_done > 0 && j.bytes_done < j.bytes_total, "{j:?}");
        assert_eq!(f.requests_with_prefix(CHUNKS), 11);
        id
    };
    // Restart: new instance on the same database, same staging folder.
    let (core, _) = test_core(&client, &net, fsip_policy::Policy::default()).unwrap();
    core.recover_jobs().unwrap();
    core.clock().advance(31);
    assert_eq!(core.pump_downloads().await, 1);
    assert_eq!(job_state(&core, "de.x.app").0, JobState::Done);
    let lib = core.library().await.unwrap();
    assert_eq!(lib[0].item_id, "de.x.app");
    let chunks_total = 1 + 24; // launch file + blob
    let refetched = core.transport().dir_fetcher().requests_with_prefix(CHUNKS);
    assert_eq!(
        refetched,
        chunks_total - 10,
        "only missing chunks downloaded"
    );
    let _ = id;
}

#[tokio::test]
async fn user_job_preempts_automatic_which_resumes() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut s, core, id) = setup(tmp.path(), json!({"delivery": {"max_parallel": 1}})).await;
    core.install(&id, "de.x.app", &InstallOptions::default())
        .await
        .unwrap();
    s.add_release(
        "de.x.app",
        2,
        "2.0",
        &[
            ("bin/app", b"#!/bin/sh\nexit 0\n"),
            ("data/blob", &big(24, 2)),
        ],
        json!([]),
        None,
        None,
    );
    s.publish();
    core.sync(&id).await.unwrap();
    core.check_updates(&id).await.unwrap();
    assert_eq!(core.run_auto_updates(&id).await, 1);
    let auto = core.jobs().pop().unwrap();
    assert_eq!(auto.class, JobClass::Auto);
    // Automatic updates start with a random delay (spec §9).
    assert!(auto.retry_at.is_some());
    core.clock().advance(1000);
    let core = Arc::new(core);
    let f = core.transport().dir_fetcher();
    f.set_delay_ms(10);
    let claimed = core.claim_next().await.unwrap();
    assert_eq!(claimed.id, auto.id);
    let runner = {
        let c = core.clone();
        tokio::spawn(async move { c.run_job(claimed).await.0 })
    };
    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    let user = core
        .enqueue_install(&id, "de.x.two", "Two", &InstallOptions::default())
        .unwrap();
    let after = runner.await.unwrap();
    assert_eq!(after.state, JobState::Queued, "auto-update makes room");
    assert!(after.bytes_done > 0);
    // Then the user job first, then the update.
    let next = core.claim_next().await.unwrap();
    assert_eq!(next.id, user.id);
    let _ = core.run_job(next).await;
    core.pump_downloads().await;
    let lib = core.library().await.unwrap();
    assert!(lib.iter().any(|l| l.item_id == "de.x.two"));
    assert_eq!(
        lib.iter()
            .find(|l| l.item_id == "de.x.app")
            .unwrap()
            .version,
        "2.0"
    );
}

#[tokio::test]
async fn wait_reasons_window_battery_metered_storage() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut s, core, id) = setup(tmp.path(), json!({})).await;
    core.install(&id, "de.x.app", &InstallOptions::default())
        .await
        .unwrap();
    s.add_release(
        "de.x.app",
        2,
        "2.0",
        &[
            ("bin/app", b"#!/bin/sh\nexit 0\n"),
            ("data/blob", &big(24, 3)),
        ],
        json!([]),
        None,
        None,
    );
    s.publish();
    core.sync(&id).await.unwrap();
    core.check_updates(&id).await.unwrap();
    core.run_auto_updates(&id).await;
    core.clock().advance(1000);

    // A time window that does not apply now.
    let now_min = ((core.clock_now().rem_euclid(86_400)) / 60) as u32;
    let from = (now_min + 120) % 1440;
    let to = (now_min + 180) % 1440;
    let hm = |m: u32| format!("{:02}:{:02}", m / 60, m % 60);
    core.set_download_settings(DownloadSettings {
        window: Some(TimeWindow {
            from: hm(from),
            to: hm(to),
        }),
        ..DownloadSettings::default()
    })
    .unwrap();
    assert_eq!(core.pump_downloads().await, 0);
    assert_eq!(
        job_state(&core, "de.x.app"),
        (JobState::Waiting, Some(WaitReason::Window))
    );
    // A user job ignores the window.
    core.enqueue_install(&id, "de.x.two", "Two", &InstallOptions::default())
        .unwrap();
    assert_eq!(core.pump_downloads().await, 1);
    assert_eq!(job_state(&core, "de.x.two").0, JobState::Done);
    core.set_download_settings(DownloadSettings::default())
        .unwrap();

    // Battery 10 %.
    core.download_manager().set_power(Arc::new(FixedPowerNet {
        on_battery: true,
        percent: Some(10),
        ..FixedPowerNet::default()
    }));
    core.clock().advance(400);
    assert_eq!(core.pump_downloads().await, 0);
    assert_eq!(job_state(&core, "de.x.app").1, Some(WaitReason::Battery));
    // Metered connection.
    core.download_manager().set_power(Arc::new(FixedPowerNet {
        metered: true,
        ..FixedPowerNet::default()
    }));
    core.clock().advance(400);
    assert_eq!(core.pump_downloads().await, 0);
    assert_eq!(job_state(&core, "de.x.app").1, Some(WaitReason::Metered));
    assert_eq!(core.downloads().global_wait, Some(WaitReason::Metered));
    core.download_manager()
        .set_power(Arc::new(FixedPowerNet::default()));

    // Full disk: waits without a retry loop, then continues.
    core.download_manager().set_space_override(Some(0));
    core.clock().advance(400);
    assert_eq!(core.pump_downloads().await, 1);
    let j = core
        .jobs()
        .into_iter()
        .find(|j| j.item_id == "de.x.app" && !j.state.is_final())
        .unwrap();
    assert_eq!(j.wait_reason, Some(WaitReason::DiskSpace));
    assert_eq!(j.retry_at, Some(core.clock_now() + 600));
    assert_eq!(core.pump_downloads().await, 0);
    core.download_manager().set_space_override(None);
    core.clock().advance(601);
    assert_eq!(core.pump_downloads().await, 1);
    let lib = core.library().await.unwrap();
    assert_eq!(
        lib.iter()
            .find(|l| l.item_id == "de.x.app")
            .unwrap()
            .version,
        "2.0"
    );
}

#[tokio::test]
async fn cancel_discards_staging_and_reorder() {
    let tmp = tempfile::tempdir().unwrap();
    let (_s, core, id) = setup(tmp.path(), json!({})).await;
    let f = core.transport().dir_fetcher();
    f.add_fault(Fault {
        prefix: CHUNKS.into(),
        status: 503,
        retry_after: Some(100),
        times: 1,
        after: 3,
    });
    let a = core
        .enqueue_install(&id, "de.x.app", "App", &InstallOptions::default())
        .unwrap();
    let b = core
        .enqueue_install(&id, "de.x.two", "Two", &InstallOptions::default())
        .unwrap();
    // Order: b to the front.
    core.download_move(b.id, -1).unwrap();
    let order: Vec<u64> = core.downloads().jobs.iter().map(|j| j.job_id).collect();
    assert_eq!(order, [b.id, a.id]);
    core.download_next(a.id).unwrap();
    let order: Vec<u64> = core.downloads().jobs.iter().map(|j| j.job_id).collect();
    assert_eq!(order, [a.id, b.id]);
    // a starts, fails (503), staging contains parts.
    let j = core.claim_next().await.unwrap();
    assert_eq!(j.id, a.id);
    let _ = core.run_job(j).await;
    let staging = tmp
        .path()
        .join("client/apps")
        .read_dir()
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let st = staging.join("de-x-app.fsip-staging");
    assert!(st.exists(), "{st:?}");
    core.download_cancel(a.id).unwrap();
    assert!(!st.exists());
    assert_eq!(job_state(&core, "de.x.app").0, JobState::Canceled);
    // The host stays blocked until `Retry-After` expires – also for b.
    core.clock().advance(101);
    // Pause and resume.
    core.download_pause(b.id).unwrap();
    assert_eq!(core.pump_downloads().await, 0);
    core.download_resume(b.id).unwrap();
    assert_eq!(core.pump_downloads().await, 1);
    assert_eq!(job_state(&core, "de.x.two").0, JobState::Done);
    let v = core.downloads();
    assert_eq!(v.badge_count, 0);
    core.downloads_clear_finished().unwrap();
    assert!(core.downloads().jobs.is_empty());
}

#[tokio::test]
async fn install_never_enqueues_twice() {
    let tmp = tempfile::tempdir().unwrap();
    let (_s, core, id) = setup(tmp.path(), json!({})).await;
    let a = core
        .enqueue_install(&id, "de.x.app", "App", &InstallOptions::default())
        .unwrap();
    // "Install" again while the job is waiting: the same job.
    let b = core
        .enqueue_install(&id, "de.x.app", "App", &InstallOptions::default())
        .unwrap();
    assert_eq!(a.id, b.id);
    // Also paused: the same job (and enqueued again).
    core.download_pause(a.id).unwrap();
    let c = core
        .enqueue_install(&id, "de.x.app", "App", &InstallOptions::default())
        .unwrap();
    assert_eq!(c.id, a.id);
    assert_eq!(
        core.jobs()
            .iter()
            .filter(|j| j.item_id == "de.x.app" && !j.state.is_final())
            .count(),
        1
    );
    assert_eq!(core.pump_downloads().await, 1);
    // Installed: no new job.
    assert!(
        core.enqueue_install(&id, "de.x.app", "App", &InstallOptions::default())
            .is_err()
    );
}
