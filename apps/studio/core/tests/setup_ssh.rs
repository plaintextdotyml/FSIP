//! "Set up a server" through the FSIP Studio core against a real OpenSSH server
//! with a simulated system (see `crates/fsip-provision/tests/support`):
//! confirm fingerprint, survey, DNS, plan, execute, pairing via `admin@1`
//! without a code, server status, update program, remove. Plus: the sudo password
//! afterwards appears in no file and no response; a changed host key
//! stops immediately.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

#[path = "../../../../crates/fsip-provision/tests/support/mod.rs"]
mod support;

use std::path::Path;

use fsip_provision::plan::{Choices, Purpose};
use fsip_provision::secret::Secret;
use fsip_provision::ssh::HostKeyStatus;
use fsip_studio_core::Studio;
use fsip_studio_core::project::{CreateRequest, LegalForm};
use fsip_studio_core::setup::{AuthKind, ConnectRequest, PlanRequest};
use support::{SERIAL, SUDO_PW, Sim};

fn files_containing(dir: &Path, needle: &[u8]) -> Vec<String> {
    let mut hits = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(b) = std::fs::read(&p) {
                if b.windows(needle.len()).any(|w| w == needle) {
                    hits.push(p.display().to_string());
                }
            }
        }
    }
    hits
}

fn connect_req(sim: &Sim, purpose: Purpose) -> ConnectRequest {
    let t = sim.target();
    ConnectRequest {
        host: t.host,
        port: t.port,
        user: t.user,
        auth: AuthKind::Key,
        key_path: sim.path("client").display().to_string(),
        key_passphrase: None,
        password: None,
        sudo_password: Some(Secret::new(SUDO_PW)),
        purpose,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn set_up_server_over_ssh() {
    let _serial = SERIAL.lock().await;
    let Some(sim) = Sim::start("") else { return };
    let tmp = tempfile::tempdir().unwrap();
    let studio = Studio::new(
        tmp.path().join("app"),
        Box::new(fsip_auth::store::MemoryStore::default()),
    );
    studio.set_setup_layout(fsip_provision::plan::layout::Layout::under(&sim.root()));
    studio
        .create(CreateRequest {
            dir: tmp.path().join("store").display().to_string(),
            name: "Example".into(),
            origin: "store.example.test".into(),
            publisher: "Example".into(),
            root_keys: 1,
            root_threshold: 1,
            passphrase: "a long test passphrase".into(),
            remember: false,
            legal: LegalForm {
                business: false,
                name: "Alex Example".into(),
                country: "DE".into(),
                ..LegalForm::default()
            },
            fast_kdf: true,
        })
        .await
        .unwrap();

    // Unknown host key: no sign-in without confirmation.
    let hk = studio
        .setup_connect(connect_req(&sim, Purpose::Install))
        .await
        .unwrap();
    assert_eq!(hk.status, HostKeyStatus::Unknown);
    assert!(hk.fingerprint.starts_with("SHA256:"));
    let e = studio.setup_trust(false).await.unwrap_err();
    assert_eq!(e.code, "setup_host_key_not_confirmed");
    assert_eq!(
        studio.setup_trust(true).await.unwrap_err().code,
        "setup_no_session"
    );

    // Confirmed: survey.
    studio
        .setup_connect(connect_req(&sim, Purpose::Install))
        .await
        .unwrap();
    let sv = studio.setup_trust(true).await.unwrap();
    assert!(!sv.blocked, "{:?}", sv.issues);
    assert_eq!(sv.privilege, "sudo");
    assert_eq!(sv.suggested_domain, "store.example.test");
    assert_eq!(sv.web[0].name, "Caddy");
    assert_eq!(
        sv.web[0].sites,
        vec!["cal.example.de", "gallery.example.de"]
    );
    assert!(sv.program.is_some());
    let dns = studio.setup_dns("store.example.test").await.unwrap();
    assert_eq!(dns.records[0].value, "127.0.0.1");

    // Plan and execution; check via admin@1 directly at the local port.
    let plan = studio
        .setup_plan(PlanRequest {
            choices: Choices {
                domain: "store.example.test".into(),
                ..Choices::default()
            },
            device: "Test laptop".into(),
        })
        .await
        .unwrap();
    studio.set_setup_verify_url(Some(format!("http://{}/fsip-admin", plan.backend)));
    let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let ev = events.clone();
    let out = studio
        .setup_run(Box::new(move |e| {
            if let Ok(mut v) = ev.lock() {
                v.push(serde_json::to_string(&e).unwrap_or_default());
            }
        }))
        .await
        .unwrap();
    assert!(out.ok, "{:?}\n{:?}", out.error, out.steps);
    let view = out.server.as_ref().unwrap();
    assert_eq!(view.link.as_ref().unwrap().device, "Test laptop");
    assert!(
        events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.contains("\"verify\""))
    );
    assert!(!studio.setup_active().await);
    assert!(Path::new(&out.log_path).is_file());
    let summary = studio.summary().await.unwrap();
    assert!(summary.server.is_some());
    // Status via admin@1.
    let st = studio.server_status().await.unwrap();
    assert_eq!(st.status.version, env!("CARGO_PKG_VERSION"));
    let storage = st.status.storage.clone().unwrap();
    assert_eq!(storage.store_writable, Some(true));
    assert!(storage.store_dir.unwrap().ends_with("/var/lib/fsip/public"));

    // "Check over SSH…": read-only, afterwards the session is closed.
    studio
        .setup_connect(connect_req(&sim, Purpose::Update))
        .await
        .unwrap();
    studio.setup_trust(false).await.unwrap();
    let rep = studio.diagnose_ssh().await.unwrap();
    let names: Vec<&str> = rep.sections.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["check", "folders", "config", "journal"]);
    assert!(
        rep.sections[0].text.contains("store"),
        "{}",
        rep.sections[0].text
    );
    assert!(rep.sections[2].text.contains("static_dir"));
    assert!(!studio.setup_active().await);
    assert!(!serde_json::to_string(&rep).unwrap().contains(SUDO_PW));

    // Already paired, nothing published yet ("Online: Not yet"): the wizard
    // still runs normally – detects the installation, suggests the domain,
    // repairs and pairs with a new admin key.
    let v = studio.server().await.unwrap();
    assert_eq!(v.info.as_ref().unwrap().versions.snapshot, 0);
    let first_key = summary.server.as_ref().unwrap().key_id.clone();
    studio
        .setup_connect(connect_req(&sim, Purpose::Install))
        .await
        .unwrap();
    let sv = studio.setup_trust(false).await.unwrap();
    assert!(!sv.blocked, "{:?}", sv.issues);
    assert!(sv.installed.is_some());
    assert_eq!(sv.suggested_domain, "store.example.test");
    studio
        .setup_plan(PlanRequest {
            choices: Choices {
                domain: "store.example.test".into(),
                ..Choices::default()
            },
            device: "Test laptop".into(),
        })
        .await
        .unwrap();
    let again = studio.setup_run(Box::new(|_| {})).await.unwrap();
    assert!(again.ok, "{:?}\n{:?}", again.error, again.steps);
    let relinked = studio.summary().await.unwrap().server.unwrap();
    assert_ne!(relinked.key_id, first_key);
    studio.server_status().await.unwrap();

    // The host is now known; then update the program.
    let hk = studio
        .setup_connect(connect_req(&sim, Purpose::Update))
        .await
        .unwrap();
    assert!(matches!(hk.status, HostKeyStatus::Known { .. }));
    let sv = studio.setup_trust(false).await.unwrap();
    assert!(sv.installed.as_ref().is_some_and(|i| i.active));
    studio
        .setup_plan(PlanRequest {
            choices: Choices::default(),
            device: String::new(),
        })
        .await
        .unwrap();
    let up = studio.setup_run(Box::new(|_| {})).await.unwrap();
    assert!(up.ok, "{:?}", up.steps);

    // The sudo password appears nowhere: neither in files of Studio and the project
    // nor in responses.
    assert!(files_containing(tmp.path(), SUDO_PW.as_bytes()).is_empty());
    assert!(!serde_json::to_string(&out).unwrap().contains(SUDO_PW));

    // Changed host key: hard stop before credentials are sent.
    let kh = tmp.path().join("app/known_hosts");
    let text = std::fs::read_to_string(&kh).unwrap();
    let other = sim.read("client.pub");
    let other_key: Vec<&str> = other.split_whitespace().take(2).collect();
    let name = text.split_whitespace().next().unwrap().to_owned();
    std::fs::write(&kh, format!("{name} {}\n", other_key.join(" "))).unwrap();
    let e = studio
        .setup_connect(connect_req(&sim, Purpose::Remove))
        .await
        .unwrap_err();
    assert_eq!(e.code, "setup_host_key_changed");
    assert!(!studio.setup_active().await);
    std::fs::write(&kh, text).unwrap();

    // Remove: the pairing is forgotten.
    studio
        .setup_connect(connect_req(&sim, Purpose::Remove))
        .await
        .unwrap();
    studio.setup_trust(false).await.unwrap();
    let rm = studio
        .setup_plan(PlanRequest {
            choices: Choices {
                keep_data: true,
                ..Choices::default()
            },
            device: String::new(),
        })
        .await
        .unwrap();
    assert!(
        rm.steps
            .iter()
            .all(|s| !matches!(s.kind, fsip_provision::plan::StepKind::RemoveData { .. }))
    );
    let gone = studio.setup_run(Box::new(|_| {})).await.unwrap();
    assert!(gone.ok, "{:?}", gone.steps);
    assert!(studio.summary().await.unwrap().server.is_none());
    assert!(!sim.read("root/etc/caddy/Caddyfile").contains("fsip"));
    assert!(sim.path("root/var/lib/fsip").is_dir(), "data stays");
    assert!(files_containing(tmp.path(), SUDO_PW.as_bytes()).is_empty());
}
