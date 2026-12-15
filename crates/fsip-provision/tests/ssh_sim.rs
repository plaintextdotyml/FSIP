//! Integration test against a real OpenSSH server on this machine (own
//! port, own keys, own folder) with a simulated system: `systemctl`,
//! `useradd`, `sudo`, `ss` … are small scripts (`tests/sim/bin`); all paths are
//! below a test folder ([`Layout::under`]). Caddy is real (`caddy validate`),
//! and so is `fsip-serverd` (from `target/`).
//!
//! Checked: connection, host key (fingerprint like `ssh-keygen -lf`, known,
//! different), key authentication, sudo with a password via stdin, survey,
//! plan, execution, admin key via `admin@1`, repeated execution
//! (idempotent), rollback on error (Caddy rejects the configuration) and removal.
//!
//! Without `sshd`, `ssh-keygen`, `caddy` or `fsip-serverd` the test is skipped.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod support;

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use fsip_provision::artifact;
use fsip_provision::assess;
use fsip_provision::plan::{self, AdminKey, Choices, LoginInfo, Purpose, layout::Layout};
use fsip_provision::remote::{Privilege, detect_privilege};
use fsip_provision::run::{Runner, StepState, stamp};
use fsip_provision::ssh::{self, HostKeyStatus, Login, hostkey};
use fsip_provision::{ProvisionError, Secret, survey};
use support::{SERIAL, SUDO_PW, Sim, serverd};

fn admin_key() -> (fsip_trust::KeyPair, AdminKey) {
    let kp = fsip_trust::KeyPair::generate();
    let k = AdminKey {
        public_b64: fsip_admin::sig::public_b64(&kp),
        key_id: kp.key_id().to_string(),
        name: "FSIP Studio (test)".into(),
    };
    (kp, k)
}

async fn connect(sim: &Sim) -> (ssh::Session, Privilege) {
    let p = ssh::open(&sim.target(), Duration::from_secs(10))
        .await
        .unwrap();
    let mut s = p.login(&sim.login()).await.unwrap();
    let user = sim.target().user;
    let pr = detect_privilege(&mut s, &user, Some(&Secret::new(SUDO_PW)))
        .await
        .unwrap();
    assert!(matches!(pr, Privilege::Sudo(_)));
    (s, pr)
}

fn artifacts() -> Vec<artifact::Artifact> {
    vec![artifact::from_binary(&serverd().unwrap(), "x86_64", "gnu", "0.1.0").unwrap()]
}

async fn plan_for(
    s: &survey::Survey,
    purpose: Purpose,
    choices: &Choices,
    layout: &Layout,
    arts: &[artifact::Artifact],
    admin: &AdminKey,
) -> plan::Plan {
    let login = LoginInfo {
        user: s.login_user.clone(),
        key_login: true,
        ssh_port: 22,
    };
    plan::build(plan::Request {
        purpose,
        choices,
        survey: s,
        layout,
        artifact: artifact::pick(arts, "x86_64"),
        admin: Some(admin),
        login: &login,
        entitlements_key: None,
    })
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_key_and_sign_in() {
    let Some(sim) = Sim::start("") else { return };
    let p = ssh::open(&sim.target(), Duration::from_secs(10))
        .await
        .unwrap();
    // Fingerprint exactly like `ssh-keygen -lf`.
    let lf = Command::new("ssh-keygen")
        .arg("-lf")
        .arg(sim.path("hostkey.pub"))
        .output()
        .unwrap();
    let want = String::from_utf8(lf.stdout)
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .to_owned();
    assert_eq!(p.host_key.fingerprint, want);
    assert_eq!(p.host_key.algorithm, "ssh-ed25519");
    let names = sim.target().known_names(Some(p.peer));
    let pubkey = sim.read("hostkey.pub");
    let own = format!("[127.0.0.1]:{} {}", sim.port, pubkey.trim());
    let other = format!("[127.0.0.1]:{} {}", sim.port, sim.read("client.pub").trim());
    let file = |t: &str| vec![(PathBuf::from("known_hosts"), t.to_owned())];
    assert!(matches!(
        hostkey::check(&names, &p.host_key, &file(&own)),
        HostKeyStatus::Known { line: 1, .. }
    ));
    assert_eq!(
        hostkey::check(&names, &p.host_key, &file("")),
        HostKeyStatus::Unknown
    );
    assert!(matches!(
        hostkey::check(&names, &p.host_key, &file(&other)),
        HostKeyStatus::Changed { .. }
    ));
    p.close().await;

    // Wrong key: rejected.
    let p = ssh::open(&sim.target(), Duration::from_secs(10))
        .await
        .unwrap();
    let wrong = Login::KeyFile {
        path: sim.path("hostkey"),
        passphrase: None,
    };
    assert!(matches!(
        p.login(&wrong).await,
        Err(ProvisionError::AuthFailed { .. })
    ));

    // Right key; sudo with a wrong and the right password.
    let p = ssh::open(&sim.target(), Duration::from_secs(10))
        .await
        .unwrap();
    let mut s = p.login(&sim.login()).await.unwrap();
    let user = sim.target().user;
    assert!(matches!(
        detect_privilege(&mut s, &user, Some(&Secret::new("wrong"))).await,
        Err(ProvisionError::SudoPassword)
    ));
    assert!(matches!(
        detect_privilege(&mut s, &user, None).await,
        Err(ProvisionError::SudoPassword)
    ));
    let pr = detect_privilege(&mut s, &user, Some(&Secret::new(SUDO_PW)))
        .await
        .unwrap();
    assert!(matches!(pr, Privilege::Sudo(_)));
    // The password is in no command the server has seen.
    let log = sim.read("sshd.log") + &sim.read("state/sudo-calls");
    assert!(!log.contains(SUDO_PW));
    // Upload a large file (like the program) and check the checksum on the server.
    let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    let dst = format!("{}/upload.bin", sim.path("").display());
    fsip_provision::remote::upload(&mut s, &dst, &data)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&dst).unwrap(), data);
    s.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn setup_repeat_remove() {
    let _serial = SERIAL.lock().await;
    let Some(sim) = Sim::start("") else { return };
    let layout = Layout::under(&sim.root());
    let (mut s, pr) = connect(&sim).await;
    let user = sim.target().user;

    // Survey.
    let sv = survey::collect(&mut s, &pr, &layout, &user).await.unwrap();
    assert_eq!(sv.arch, std::env::consts::ARCH);
    let caddy = sv
        .web
        .iter()
        .find(|w| w.kind == survey::WebKind::Caddy)
        .unwrap();
    assert_eq!(caddy.sites, vec!["cal.example.de", "gallery.example.de"]);
    assert_eq!(sv.caddyfile, format!("{}/etc/caddy/Caddyfile", sim.root()));
    assert!(sv.fsip.is_none());
    let arts = artifacts();
    let issues = assess::assess(&sv, &arts, &layout, false);
    assert!(!assess::blocked(&issues), "{issues:?}");
    assert_eq!(assess::web_choice(&sv), Some(assess::WebChoice::Caddy));

    // Plan and execution.
    let (kp, admin) = admin_key();
    let choices = Choices {
        domain: "store.example.test".into(),
        ..Choices::default()
    };
    let p = plan_for(&sv, Purpose::Install, &choices, &layout, &arts, &admin).await;
    let backend = p.backend.clone();
    let before = sim.read("root/etc/caddy/Caddyfile");
    let mut events = Vec::new();
    let mut runner = Runner {
        remote: &mut s,
        privilege: &pr,
        stamp: stamp(),
        secrets: vec![],
    };
    let rep = runner.run(&p, &mut |e| events.push(e)).await;
    assert!(rep.ok, "{rep:#?}\n{}", rep.log);
    assert_eq!(rep.remote_sha256.as_deref(), Some(arts[0].sha256.as_str()));
    assert!(
        rep.steps.iter().all(|r| r.state == StepState::Done),
        "{:?}",
        rep.steps
    );
    assert!(!rep.log.contains(SUDO_PW));
    // Caddy: own file, one import line, backup, reloaded (not restarted).
    let cf = sim.read("root/etc/caddy/Caddyfile");
    assert!(cf.starts_with(&before));
    assert!(cf.ends_with("import fsip.caddy\n"));
    let site = sim.read("root/etc/caddy/fsip.caddy");
    assert!(site.contains(&format!("reverse_proxy {backend}")));
    let backups: Vec<_> = std::fs::read_dir(sim.path("root/etc/caddy"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".fsip-backup-"))
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(std::fs::read_to_string(backups[0].path()).unwrap(), before);
    assert!(sim.read("state/reloads").contains("caddy"));
    assert!(!sim.read("state/calls").contains("restart caddy"));
    // Configuration behind the proxy.
    let toml = sim.read("root/etc/fsip/fsip-serverd.toml");
    assert!(toml.contains("public_url = \"https://store.example.test\""));
    assert!(toml.contains(&format!("listen = \"{backend}\"")));
    assert!(toml.contains("path = \"/fsip-admin\""));
    let unit = sim.read("root/etc/systemd/system/fsip-serverd.service");
    assert!(unit.contains("NoNewPrivileges=yes") && unit.contains("ProtectSystem=strict"));
    // Studio's admin key is registered: admin@1 answers.
    let c = fsip_admin::client::AdminClient::connect(&format!("http://{backend}/fsip-admin"), kp)
        .await
        .unwrap();
    let info = c.info().await.unwrap();
    assert_eq!(info.public_url, "https://store.example.test");
    let st = c.status().await.unwrap();
    assert_eq!(st.version, env!("CARGO_PKG_VERSION"));
    assert!(st.uptime_secs.is_some());

    // Once more: repairing changes nothing essential.
    let sv2 = survey::collect(&mut s, &pr, &layout, &user).await.unwrap();
    assert!(sv2.fsip.as_ref().is_some_and(|i| i.active && i.config));
    let p2 = plan_for(&sv2, Purpose::Install, &choices, &layout, &arts, &admin).await;
    assert_eq!(p2.purpose, Purpose::Repair);
    let mut runner = Runner {
        remote: &mut s,
        privilege: &pr,
        stamp: stamp(),
        secrets: vec![],
    };
    let rep2 = runner.run(&p2, &mut |_| {}).await;
    assert!(rep2.ok, "{}", rep2.log);
    let unchanged = rep2
        .steps
        .iter()
        .filter(|r| r.state == StepState::Unchanged)
        .count();
    assert!(unchanged >= 6, "{:?}", rep2.steps);

    // Removal (data gone): Caddy keeps its sites, FSIP is gone.
    let sv3 = survey::collect(&mut s, &pr, &layout, &user).await.unwrap();
    let rm = Choices::default();
    let p3 = plan_for(&sv3, Purpose::Remove, &rm, &layout, &arts, &admin).await;
    let mut runner = Runner {
        remote: &mut s,
        privilege: &pr,
        stamp: stamp(),
        secrets: vec![],
    };
    let rep3 = runner.run(&p3, &mut |_| {}).await;
    assert!(rep3.ok, "{}", rep3.log);
    let cf = sim.read("root/etc/caddy/Caddyfile");
    assert!(!cf.contains("fsip"), "{cf}");
    assert!(cf.contains("cal.example.de") && cf.contains("gallery.example.de"));
    assert!(!sim.path("root/etc/caddy/fsip.caddy").exists());
    for p in [
        "root/etc/fsip",
        "root/var/lib/fsip",
        "root/usr/local/bin/fsip-serverd",
    ] {
        assert!(!sim.path(p).exists(), "{p}");
    }
    assert!(!sim.path("state/pid-fsip-serverd").exists());
    assert!(!sim.read("state/users").contains("fsip"));
    s.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rollback_when_caddy_rejects() {
    let _serial = SERIAL.lock().await;
    // An existing site uses the domain via an environment variable; the
    // survey does not see this, `caddy validate` does ("ambiguous site definition").
    let Some(sim) = Sim::start("\n{$SIM_STORE_DOMAIN} {\n\trespond \"old\"\n}\n") else {
        return;
    };
    let layout = Layout::under(&sim.root());
    let (mut s, pr) = connect(&sim).await;
    let user = sim.target().user;
    let sv = survey::collect(&mut s, &pr, &layout, &user).await.unwrap();
    let arts = artifacts();
    let (_, admin) = admin_key();
    let choices = Choices {
        domain: "store.example.test".into(),
        ..Choices::default()
    };
    let p = plan_for(&sv, Purpose::Install, &choices, &layout, &arts, &admin).await;
    let before = sim.read("root/etc/caddy/Caddyfile");
    let mut runner = Runner {
        remote: &mut s,
        privilege: &pr,
        stamp: stamp(),
        secrets: vec![],
    };
    let rep = runner.run(&p, &mut |_| {}).await;
    assert!(!rep.ok);
    let last = rep.steps.last().unwrap();
    assert_eq!(
        last.state,
        StepState::Failed,
        "{:#?}\n{}",
        rep.steps,
        rep.log
    );
    assert!(
        last.detail.contains("caddy validate rejected"),
        "{}",
        last.detail
    );
    assert!(rep.undo.iter().all(|u| u.ok), "{:?}", rep.undo);
    assert!(
        rep.steps[..rep.steps.len() - 1]
            .iter()
            .all(|r| r.state == StepState::Undone),
        "{:?}",
        rep.steps
    );
    // Everything as before: Caddyfile byte-identical, no FSIP files, no service, no user.
    assert_eq!(sim.read("root/etc/caddy/Caddyfile"), before);
    assert!(!sim.path("root/etc/caddy/fsip.caddy").exists());
    for p in [
        "root/etc/fsip",
        "root/var/lib/fsip",
        "root/usr/local/bin/fsip-serverd",
        "root/etc/systemd/system/fsip-serverd.service",
    ] {
        assert!(!sim.path(p).exists(), "{p} was left behind");
    }
    assert!(!sim.path("state/pid-fsip-serverd").exists());
    assert!(!sim.read("state/users").contains("fsip"));
    assert!(!rep.log.contains(SUDO_PW));
    s.close().await;
}
