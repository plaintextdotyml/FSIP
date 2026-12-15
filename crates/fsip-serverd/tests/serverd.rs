//! The program as a whole: `setup` (non-interactive) → `check` → `run` with
//! HTTP/1.1 and HTTP/2, probes, metrics, clean shutdown on SIGTERM, TLS with
//! an own certificate.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use fsip_protocol::PayloadKind;
use fsip_trust::testkit::TestServer;

const BIN: &str = env!("CARGO_BIN_EXE_fsip-serverd");

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

/// A published store as from `fsip publish` (signed with the testkit).
fn store(dir: &Path) -> TestServer {
    let kit = TestServer::new();
    let manifest = serde_json::json!({
        "fsip": ["2027-01"], "version": 1,
        "server": {"name": {"de": "Teststore"}},
        "id": kit.server_id,
        "profiles": {"core": 1},
        "endpoints": {"pub": "/fsip/pub", "chunks": "/fsip/chunks"},
        "access": "public",
    });
    write(
        dir,
        ".well-known/fsip.json",
        &kit.target(PayloadKind::Server, &manifest).file,
    );
    write(dir, "fsip/pub/root/1.json", &kit.root1.file);
    let ts = serde_json::to_vec(&vec![serde_json::json!({"k": "timestamp"}); 40]).unwrap();
    write(dir, "fsip/pub/timestamp.json", &ts);
    write(
        dir,
        &format!("fsip/chunks/{}", "ab".repeat(32)),
        b"0123456789",
    );
    kit
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn setup(dir: &Path, port: u16, extra: &[&str]) -> PathBuf {
    let cfg = dir.join("etc/fsip-serverd.toml");
    let mut args: Vec<String> = [
        "setup",
        "--non-interactive",
        "--lang",
        "de",
        "--config",
        cfg.to_str().unwrap(),
        "--domain",
        "127.0.0.1",
        "--auth",
        "none",
        "--service",
        "systemd",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    args.extend([
        "--port".into(),
        port.to_string(),
        "--data-dir".into(),
        dir.join("data").to_string_lossy().into_owned(),
        "--store-dir".into(),
        dir.join("public").to_string_lossy().into_owned(),
    ]);
    if !extra.contains(&"--admin-port") && !extra.contains(&"--no-admin") {
        args.extend(["--admin-port".into(), free_port().to_string()]);
    }
    args.extend(extra.iter().map(|s| (*s).to_owned()));
    let out = Command::new(BIN).args(&args).output().unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Nächste Schritte"), "{text}");
    assert!(
        text.contains("Impressum"),
        "imprint obligation hint: {text}"
    );
    cfg
}

fn start(cfg: &Path, env: &[(&str, &str)]) -> Server {
    Server(
        Command::new(BIN)
            .args(["run", "--config", cfg.to_str().unwrap()])
            .env("FSIP_LOG", "warn")
            .envs(env.iter().copied())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    )
}

async fn wait_ready(http: &reqwest::Client, base: &str) {
    let until = Instant::now() + Duration::from_secs(20);
    let mut last = String::new();
    while Instant::now() < until {
        match http.get(format!("{base}/readyz")).send().await {
            Ok(r) if r.status() == 200 => return,
            Ok(r) => last = r.status().to_string(),
            Err(e) => last = format!("{e:?}"),
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("server not ready: {base}: {last}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn setup_check_start_stop() {
    let d = tempfile::tempdir().unwrap();
    store(&d.path().join("public"));
    let port = free_port();
    let ops = free_port();
    let admin_port = free_port();
    let ap = admin_port.to_string();
    let cfg = setup(
        d.path(),
        port,
        &[
            "--ops-listen",
            &format!("127.0.0.1:{ops}"),
            "--admin-port",
            &ap,
            "--operator",
            "business",
        ],
    );
    let text = std::fs::read_to_string(&cfg).unwrap();
    assert!(text.contains("development_mode = true"), "{text}");
    assert!(
        text.contains("[admin]") && text.contains("timestamp_key_file"),
        "{text}"
    );
    assert!(
        d.path().join("data/timestamp.key").exists(),
        "online key created"
    );
    let unit = std::fs::read_to_string(d.path().join("etc/fsip-serverd.service")).unwrap();
    assert!(unit.contains("ProtectSystem=strict"));
    assert!(
        unit.contains("CapabilityBoundingSet=\n"),
        "port ≥ 1024: no capabilities"
    );

    // Without precompression: a notice; afterwards none.
    let check = Command::new(BIN)
        .args(["check", "--lang", "de", "--config", cfg.to_str().unwrap()])
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&check.stdout).into_owned();
    assert!(check.status.success(), "{report}");
    assert!(report.contains("precompress"), "{report}");
    let pre = Command::new(BIN)
        .args(["precompress", "--config", cfg.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(pre.status.success());

    let _srv = start(&cfg, &[("FSIP_SHUTDOWN__DRAIN_SECS", "2")]);
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::new();
    wait_ready(&http, &base).await;

    // HTTP/1.1 with precompression, ETag and cache class.
    let r = http
        .get(format!("{base}/fsip/pub/timestamp.json"))
        .header("accept-encoding", "br")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-encoding"], "br");
    let etag = r.headers()["etag"].to_str().unwrap().to_owned();
    let r = http
        .get(format!("{base}/fsip/pub/timestamp.json"))
        .header("if-none-match", &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 304);

    // HTTP/2 (h2c, "prior knowledge") and Range.
    let h2 = reqwest::Client::builder()
        .http2_prior_knowledge()
        .build()
        .unwrap();
    let r = h2
        .get(format!("{base}/fsip/chunks/{}", "ab".repeat(32)))
        .header("range", "bytes=3-5")
        .send()
        .await
        .unwrap();
    assert_eq!(r.version(), reqwest::Version::HTTP_2);
    assert_eq!(r.status(), 206);
    assert_eq!(r.bytes().await.unwrap().as_ref(), b"345");

    // Administration on its own port: hello without authentication, everything else 401.
    let hello: serde_json::Value = serde_json::from_slice(
        &http
            .get(format!("http://127.0.0.1:{admin_port}/hello"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(hello["module"], "admin@1");
    let r = http
        .get(format!("http://127.0.0.1:{admin_port}/info"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    assert_eq!(r.headers()["cache-control"], "no-store");
    // Not on the public port.
    let r = http.get(format!("{base}/hello")).send().await.unwrap();
    assert_eq!(r.status(), 404);
    // Pairing code and key list via the command line on the server.
    let pair = Command::new(BIN)
        .args([
            "admin",
            "pair",
            "--lang",
            "de",
            "--config",
            cfg.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let ptext = String::from_utf8_lossy(&pair.stdout).into_owned();
    assert!(
        pair.status.success() && ptext.contains("Kopplungscode"),
        "{ptext}"
    );
    let audit = Command::new(BIN)
        .args([
            "admin",
            "audit",
            "--lang",
            "de",
            "--config",
            cfg.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let atext = String::from_utf8_lossy(&audit.stdout).into_owned();
    assert!(
        audit.status.success() && atext.contains("Kette in Ordnung"),
        "{atext}"
    );
    assert!(atext.contains("pairing.create"), "{atext}");

    // Public store: {me} always 401.
    let r = http
        .get(format!("{base}/fsip/me/session"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // Ops port: metrics count the requests.
    let m = http
        .get(format!("http://127.0.0.1:{ops}/metrics"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        m.contains("fsip_http_requests_total{group=\"chunks\",class=\"2xx\"} 1"),
        "{m}"
    );
    assert!(m.contains("fsip_ready 1"), "{m}");

    // status
    let st = Command::new(BIN)
        .args(["status", "--config", cfg.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "{}",
        String::from_utf8_lossy(&st.stdout)
    );

    // SIGTERM: /readyz becomes 503 (drain), then a clean exit with code 0.
    let mut srv = _srv;
    let pid = srv.0.id().to_string();
    assert!(
        Command::new("kill")
            .args(["-TERM", &pid])
            .status()
            .unwrap()
            .success()
    );
    let mut saw_503 = false;
    let until = Instant::now() + Duration::from_secs(30);
    let code = loop {
        if let Some(s) = srv.0.try_wait().unwrap() {
            break s;
        }
        if let Ok(r) = http.get(format!("{base}/readyz")).send().await {
            saw_503 |= r.status() == 503;
        }
        assert!(Instant::now() < until, "does not stop");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert!(code.success(), "{code:?}");
    assert!(saw_503, "/readyz reports 503 during drain");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_with_own_certificate_and_http2() {
    let d = tempfile::tempdir().unwrap();
    store(&d.path().join("public"));
    let cert = d.path().join("cert.pem");
    let key = d.path().join("key.pem");
    // Self-signed certificate in Rust (no openssl program needed; macOS has LibreSSL).
    let ck = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    std::fs::write(&cert, ck.cert.pem()).unwrap();
    std::fs::write(&key, ck.key_pair.serialize_pem()).unwrap();
    let port = free_port();
    let cfg = setup(
        d.path(),
        port,
        &[
            "--tls",
            "files",
            "--cert",
            cert.to_str().unwrap(),
            "--key",
            key.to_str().unwrap(),
            "--public-url",
            &format!("https://localhost:{port}"),
        ],
    );
    let check = Command::new(BIN)
        .args(["check", "--lang", "de", "--config", cfg.to_str().unwrap()])
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&check.stdout).into_owned();
    assert!(report.contains("Zertifikat gültig noch"), "{report}");
    let _srv = start(&cfg, &[]);
    let ca = reqwest::Certificate::from_pem(&std::fs::read(&cert).unwrap()).unwrap();
    let http = reqwest::Client::builder()
        .add_root_certificate(ca)
        .resolve("localhost", format!("127.0.0.1:{port}").parse().unwrap())
        .build()
        .unwrap();
    let base = format!("https://localhost:{port}");
    wait_ready(&http, &base).await;
    let r = http
        .get(format!("{base}/.well-known/fsip.json"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.version(), reqwest::Version::HTTP_2, "ALPN h2");
}

#[test]
fn missing_config_explains_the_way() {
    let out = Command::new(BIN)
        .arg("run")
        .env_remove("FSIP_SERVERD_CONFIG")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("fsip-serverd setup"), "{err}");
}

/// "Update server program" on a server set up with an older version: add to the configuration
/// (with backup, without changing existing values); the administration's data stays, new
/// endpoints are there afterwards.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn extend_old_config_and_new_endpoints() {
    let d = tempfile::tempdir().unwrap();
    store(&d.path().join("public"));
    let port = free_port();
    let cfg = setup(d.path(), port, &[]);
    // Data of the older version: pairing code and audit log.
    let pair = Command::new(BIN)
        .args([
            "admin",
            "pair",
            "--lang",
            "en",
            "--config",
            cfg.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(pair.status.success());
    // A configuration as an older version wrote it (without new profiles).
    let text = std::fs::read_to_string(&cfg).unwrap();
    let mut old: String = text
        .lines()
        .filter(|l| {
            !["device", "spaces", "realms", "notices"]
                .iter()
                .any(|k| l.trim_start().starts_with(&format!("{k} =")))
        })
        .map(|l| format!("{l}\n"))
        .collect();
    if !old.contains("[profiles]") {
        old.push_str("\n[profiles]\n# kept from the old version\ncommerce = false\n");
    }
    std::fs::write(&cfg, &old).unwrap();
    let run = |args: &[&str]| {
        let mut a = vec!["config-upgrade", "--config", cfg.to_str().unwrap()];
        a.extend_from_slice(args);
        Command::new(BIN).args(&a).output().unwrap()
    };
    let c = run(&["--check"]);
    assert_eq!(
        c.status.code(),
        Some(10),
        "{}",
        String::from_utf8_lossy(&c.stdout)
    );
    assert_eq!(
        std::fs::read_to_string(&cfg).unwrap(),
        old,
        "--check changes nothing"
    );
    let u = run(&[]);
    let out = String::from_utf8_lossy(&u.stdout).into_owned();
    assert!(
        u.status.success(),
        "{out}{}",
        String::from_utf8_lossy(&u.stderr)
    );
    assert!(
        out.contains("@added\tprofiles.device") && out.contains("@backup\t"),
        "{out}"
    );
    let new = std::fs::read_to_string(&cfg).unwrap();
    for line in old.lines() {
        assert!(new.contains(line), "line lost: {line}");
    }
    let backup = out
        .lines()
        .find_map(|l| l.strip_prefix("@backup\t"))
        .unwrap();
    assert_eq!(std::fs::read_to_string(backup).unwrap(), old);
    assert_eq!(run(&["--check"]).status.code(), Some(0));
    // Check and audit log as before.
    let check = Command::new(BIN)
        .args(["check", "--lang", "en", "--config", cfg.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stdout)
    );
    let audit = Command::new(BIN)
        .args([
            "admin",
            "audit",
            "--lang",
            "en",
            "--config",
            cfg.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let atext = String::from_utf8_lossy(&audit.stdout).into_owned();
    assert!(
        audit.status.success() && atext.contains("pairing.create"),
        "{atext}"
    );
    // New endpoints after the restart: `{device}` requires a proof with a nonce.
    let _srv = start(&cfg, &[]);
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::new();
    wait_ready(&http, &base).await;
    let r = http
        .get(format!("{base}/fsip/device/entitlements"))
        .header("FSIP-Version", "2027-01")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    assert!(r.headers().contains_key("dpop-nonce"));
    let r = http
        .get(format!("{base}/fsip/realms/members/x.json"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
}
