//! As at the customer's site: configuration from `fsip-serverd setup` with the wizard's
//! arguments for "existing Caddy", `fsip-serverd run` behind a real
//! Caddy (HTTPS, own local CA), pairing and publishing via `admin@1`, then
//! `GET /.well-known/fsip.json` through the proxy like a client.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

#[path = "../../../../crates/fsip-provision/tests/support/mod.rs"]
mod support;

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use fsip_studio_core::Studio;
use fsip_studio_core::project::{CreateRequest, LegalForm};

const DOMAIN: &str = "store.lantern.test";

fn is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
}

fn user_exists(u: &str) -> bool {
    Command::new("id")
        .arg("-u")
        .arg(u)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn sh(c: &str) {
    assert!(
        Command::new("sh")
            .arg("-c")
            .arg(c)
            .status()
            .unwrap()
            .success(),
        "{c}"
    );
}

struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn pairing_code(out: &str) -> String {
    out.lines()
        .map(str::trim)
        .find(|l| l.len() == 21 && l.matches('-').count() == 4)
        .unwrap()
        .to_owned()
}

async fn wait_port(port: u16) {
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("port {port} is not listening");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn publish_behind_caddy() {
    let _serial = support::SERIAL.lock().await;
    let (Some(bin), Some(_)) = (support::serverd(), support::which("caddy")) else {
        eprintln!("skipped: fsip-serverd or caddy missing");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let layout = fsip_provision::plan::layout::Layout::under(&root.display().to_string());
    for d in [&layout.etc, &layout.data, &layout.store] {
        std::fs::create_dir_all(d).unwrap();
    }
    let backend_port = support::free_port();
    let args = fsip_provision::plan::setup_args_for(
        &layout,
        &fsip_provision::plan::Choices {
            domain: DOMAIN.into(),
            ..Default::default()
        },
        false,
        backend_port,
    );
    let out = Command::new(&bin)
        .args([
            "setup",
            "--non-interactive",
            "--lang",
            "en",
            "--force",
            "--no-service",
        ])
        .args(&args)
        .arg("--config")
        .arg(&layout.config)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let code = pairing_code(&String::from_utf8_lossy(&out.stdout));

    // Like systemd: the working folder is the data folder, user `fsip` with
    // `UMask=0077` (only if this test runs as root and the user exists).
    let as_fsip = is_root() && support::which("setpriv").is_some() && user_exists("fsip");
    if as_fsip {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        sh(&format!(
            "chmod 755 {r} {r}/etc {r}/var {r}/var/lib && chown root:fsip {e} {c} && chmod 0750 {e} && chmod 0640 {c} && chown -R fsip:fsip {d} && chmod 0750 {d} && chmod 0755 {s}",
            r = root.display(),
            e = layout.etc,
            c = layout.config,
            d = layout.data,
            s = layout.store
        ));
    }
    let mut cmd = if as_fsip {
        let mut c = Command::new("setpriv");
        c.args([
            "--reuid=fsip",
            "--regid=fsip",
            "--init-groups",
            "sh",
            "-c",
            "umask 077; exec \"$0\" \"$@\"",
        ])
        .arg(&bin);
        c
    } else {
        Command::new(&bin)
    };
    let _serverd = Kill(
        cmd.args(["run", "--config", &layout.config])
            .current_dir(&layout.data)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_port(backend_port).await;

    // Caddy with the wizard's block, own CA instead of Let's Encrypt.
    let https = support::free_port();
    let http = support::free_port();
    let caddy_dir = tmp.path().join("caddy");
    std::fs::create_dir_all(&caddy_dir).unwrap();
    let site = fsip_provision::plan::web::caddy(DOMAIN, &format!("127.0.0.1:{backend_port}"));
    std::fs::write(
        caddy_dir.join("Caddyfile"),
        format!(
            "{{\n\tadmin off\n\tlocal_certs\n\tskip_install_trust\n\thttps_port {https}\n\thttp_port {http}\n}}\n\n{site}"
        ),
    )
    .unwrap();
    let _caddy = Kill(
        Command::new("caddy")
            .args(["run", "--adapter", "caddyfile", "--config"])
            .arg(caddy_dir.join("Caddyfile"))
            .env("HOME", &caddy_dir)
            .env("XDG_DATA_HOME", caddy_dir.join("data"))
            .env("XDG_CONFIG_HOME", caddy_dir.join("config"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_port(https).await;
    let ca = caddy_dir.join("data/caddy/pki/authorities/local/root.crt");
    for _ in 0..100 {
        if ca.is_file() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr: std::net::SocketAddr = format!("127.0.0.1:{https}").parse().unwrap();
    let web = reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_pem(&std::fs::read(&ca).unwrap()).unwrap())
        .resolve(DOMAIN, addr)
        .no_proxy()
        .build()
        .unwrap();
    let public = format!("https://{DOMAIN}:{https}");
    let get = |p: &str| web.get(format!("{public}{p}")).send();

    // Before: nothing published yet. (Caddy issues the certificate on start.)
    let mut first = get("/.well-known/fsip.json").await;
    for _ in 0..50 {
        if first.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        first = get("/.well-known/fsip.json").await;
    }
    let r = first.unwrap();
    assert_eq!(r.status(), 404);

    // Studio: project, pairing via the local port, publishing.
    let studio = Studio::new(
        tmp.path().join("app"),
        Box::new(fsip_auth::store::MemoryStore::default()),
    );
    studio
        .create(CreateRequest {
            dir: tmp.path().join("store").display().to_string(),
            name: "Same Player".into(),
            origin: DOMAIN.into(),
            publisher: String::new(),
            root_keys: 1,
            root_threshold: 1,
            passphrase: "a long test passphrase".into(),
            remember: false,
            legal: LegalForm {
                name: "Alex Example".into(),
                country: "DE".into(),
                ..LegalForm::default()
            },
            fast_kdf: true,
        })
        .await
        .unwrap();
    studio
        .connect(
            &format!("http://127.0.0.1:{backend_port}{}", layout.admin_path),
            &code,
            "Laptop",
        )
        .await
        .unwrap();
    let o = studio.publish(None).await.unwrap();
    assert!(o.report.ok, "{:?}", o.report);

    // Is it in the store folder, readable by everyone (despite the service's UMask=0077)?
    let file = Path::new(&layout.store).join(".well-known/fsip.json");
    assert!(file.is_file(), "{} missing", file.display());
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o644);
    let wk = Path::new(&layout.store).join(".well-known");
    assert_eq!(wk.metadata().unwrap().permissions().mode() & 0o777, 0o755);

    // Through Caddy like a client.
    let r = get("/.well-known/fsip.json").await.unwrap();
    assert_eq!(r.status(), 200, "{:?}", r.headers());
    let r = get("/fsip/pub/timestamp.json").await.unwrap();
    assert_eq!(r.status(), 200);

    // After publishing, Studio checks from outside and in the diagnosis.
    studio.set_public_http(Some(web.clone()));
    let online = studio.verify_online(&o.report).await;
    // The server's public address is https://<domain> (port 443); the test
    // reaches Caddy via another port – so call the check directly.
    let _ = online;
    let exp = fsip_studio_core::diagnose::Expected {
        server_id: o_server_id(&studio).await,
        manifest: o.report.versions.manifest,
        timestamp: o.report.versions.timestamp,
        pub_dir: "fsip/pub".into(),
    };
    let f = fsip_studio_core::diagnose::public_checks(&web, &public, &exp, true).await;
    let ids: Vec<&str> = f.iter().map(|f| f.id).collect();
    assert_eq!(
        ids,
        ["tls.ok", "public.ok", "timestamp.ok", "match.ok"],
        "{f:?}"
    );
    let st = studio.server_status().await.unwrap().status;
    let ids: Vec<&str> = fsip_studio_core::diagnose::admin_findings(&st)
        .iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(ids, ["admin.ok", "storage.ok"], "{st:?}");
    let storage = st.storage.unwrap();
    assert_eq!(
        storage.store_dir.as_deref(),
        Some(layout.store.as_str()),
        "effective store folder"
    );
    assert_eq!(storage.store_writable, Some(true));
    assert_eq!(storage.manifest_served, Some(true));
    assert!(storage.last_publish.unwrap().ok);

    if !as_fsip {
        return;
    }
    // File present but not readable for the service: no more silent 404, but 500,
    // an entry in the status and a clear finding.
    sh(&format!(
        "chown root:root {f} && chmod 600 {f}",
        f = file.display()
    ));
    let r = get("/.well-known/fsip.json").await.unwrap();
    assert_eq!(r.status(), 500);
    let st = studio.runtime_status().await.unwrap();
    let storage = st.storage.clone().unwrap();
    assert!(
        storage
            .errors
            .iter()
            .any(|e| e.message.contains(".well-known/fsip.json")),
        "{storage:?}"
    );
    assert_eq!(storage.manifest_served, Some(false));
    let ids: Vec<&str> = fsip_studio_core::diagnose::admin_findings(&st)
        .iter()
        .map(|f| f.id)
        .collect();
    assert!(ids.contains(&"storage.not_served"), "{ids:?}");
    let f = fsip_studio_core::diagnose::public_checks(&web, &public, &exp, false).await;
    assert!(f.iter().any(|f| f.id == "public.status"), "{f:?}");
    sh(&format!(
        "chown fsip:fsip {f} && chmod 644 {f}",
        f = file.display()
    ));

    // Store folder not writable: "Publish" fails with a message instead of success.
    sh(&format!(
        "chown root:root {w} && chmod 755 {w}",
        w = wk.display()
    ));
    let e = studio.publish(None).await.unwrap_err();
    assert!(
        e.message.contains("fsip.json") || e.message.contains("ermission"),
        "{e:?}"
    );
    let st = studio.runtime_status().await.unwrap();
    let ids: Vec<&str> = fsip_studio_core::diagnose::admin_findings(&st)
        .iter()
        .map(|f| f.id)
        .collect();
    assert!(ids.contains(&"storage.publish_failed"), "{ids:?}");
    sh(&format!("chown fsip:fsip {w}", w = wk.display()));
    let o = studio.publish(None).await.unwrap();
    assert!(o.report.ok);
    assert_eq!(get("/.well-known/fsip.json").await.unwrap().status(), 200);
}

async fn o_server_id(studio: &Studio) -> String {
    studio
        .server()
        .await
        .unwrap()
        .info
        .unwrap()
        .server_id
        .unwrap()
}
