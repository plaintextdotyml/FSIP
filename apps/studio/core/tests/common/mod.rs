//! Shared test helpers: server in development mode with `admin@1`, pairing code,
//! client core over HTTP.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use fsip_client_core::clock::CoreClock;
use fsip_client_core::net::http::HttpTransport;
use fsip_client_core::testkit::test_core_with;

/// Passphrase of the test projects (also seals the keys in `tests/fixtures`).
pub const PASS: &str = "eine lange Test-Passphrase";

/// Running test server.
pub struct TestServer {
    /// `http://127.0.0.1:<port>`.
    pub base: String,
    /// The server (for pairing codes).
    pub server: fsip_server::FsipServer,
    /// Admin API (for renewal by the server).
    pub admin: fsip_server::admin::Admin,
}

impl TestServer {
    /// Address of `admin@1`.
    pub fn admin_url(&self) -> String {
        format!("{}/fsip-admin", self.base)
    }

    /// One-time pairing code (role owner).
    pub fn pairing_code(&self) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        fsip_server::admin::manage::issue_pairing_code(
            &self.server.ctx.stores,
            now,
            fsip_admin::Role::Owner,
            &[],
            10,
            "local",
        )
        .unwrap()
        .code
    }
}

/// Starts a server in development mode with the admin API and its own
/// timestamp key under `dir`.
pub async fn start_server(dir: &Path) -> TestServer {
    start_server_as(dir, None).await
}

/// Like [`start_server`], but with its own public address (store domain,
/// e.g. `https://store.example.test`); it stays reachable at `base`.
pub async fn start_server_as(dir: &Path, public_url: Option<&str>) -> TestServer {
    start_server_opts(dir, public_url, true, fsip_server::clock::system()).await
}

/// Like [`start_server`] with the `admin.renew` setting and its own clock.
pub async fn start_server_opts(
    dir: &Path,
    public_url: Option<&str>,
    renew: bool,
    clock: fsip_server::clock::SharedClock,
) -> TestServer {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let public = public_url.map_or_else(|| base.clone(), str::to_owned);
    let srv = dir.join("srv");
    std::fs::create_dir_all(&srv).unwrap();
    let key = dir.join("ts.key");
    std::fs::write(
        &key,
        hex::encode(*fsip_trust::KeyPair::generate().secret_bytes()),
    )
    .unwrap();
    let cfg: fsip_server::daemon::DaemonConfig = toml::from_str(&format!(
        "listen = \"127.0.0.1:0\"\npublic_url = \"{public}\"\ndevelopment_mode = true\nstatic_dir = {:?}\ndatabase = \":memory:\"\n[admin]\nenabled = true\npath = \"/fsip-admin\"\ntimestamp_key_file = {:?}\nrenew = {renew}\n",
        srv.display().to_string(),
        key.display().to_string()
    ))
    .unwrap();
    let server = cfg.build_with_clock(None, clock).unwrap();
    let admin = cfg.admin_state(&server, None).unwrap().unwrap();
    let app = server
        .router()
        .nest("/fsip-admin", fsip_server::admin::router(admin.clone()))
        .into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
    TestServer {
        base,
        server,
        admin,
    }
}

/// Client core over HTTP (HTTP allowed only on the local network, as in debug builds).
pub fn client(dir: &Path) -> fsip_client_core::ClientCore<HttpTransport> {
    client_with(dir, br#"{"network": {"allow_http_private": true}}"#)
}

/// Client core as in release builds: HTTPS only.
pub fn client_https_only(dir: &Path) -> fsip_client_core::ClientCore<HttpTransport> {
    client_with(dir, b"{}")
}

fn client_with(dir: &Path, policy: &[u8]) -> fsip_client_core::ClientCore<HttpTransport> {
    client_clock(dir, policy, CoreClock::System)
}

/// Client core over HTTP with its own clock.
pub fn client_clock(
    dir: &Path,
    policy: &[u8],
    clock: CoreClock,
) -> fsip_client_core::ClientCore<HttpTransport> {
    let policy = fsip_policy::Policy::from_json(policy).unwrap();
    let transport = HttpTransport::new(Arc::new(policy.clone()), "studio-test/0").unwrap();
    let (core, _runner) = test_core_with(
        dir,
        transport,
        policy,
        clock,
        Box::new(fsip_auth::browser::CapturingBrowser::default()),
    )
    .unwrap();
    core
}

/// New, paired store for tests (legal notice complete, passphrase remembered
/// in memory only).
pub async fn new_store(dir: &Path, srv: &TestServer, name: &str) -> fsip_studio_core::Studio {
    let studio = fsip_studio_core::Studio::new(
        dir.join(format!("app-{name}")),
        Box::new(fsip_auth::store::MemoryStore::default()),
    );
    studio
        .create(fsip_studio_core::project::CreateRequest {
            dir: dir.join(name).display().to_string(),
            name: name.into(),
            origin: srv.base.trim_start_matches("http://").into(),
            publisher: String::new(),
            root_keys: 1,
            root_threshold: 1,
            passphrase: PASS.into(),
            remember: false,
            legal: fsip_studio_core::project::LegalForm {
                name: "Alex Example".into(),
                address: "Weg 1, 12345 Stadt".into(),
                email: "anna@example.test".into(),
                country: "DE".into(),
                ..Default::default()
            },
            fast_kdf: true,
        })
        .await
        .unwrap();
    studio
        .connect(&srv.admin_url(), &srv.pairing_code(), "Laptop")
        .await
        .unwrap();
    studio
}

/// Creates a content item or changes its short text.
pub async fn save_item(studio: &fsip_studio_core::Studio, id: &str, name: &str, summary: &str) {
    let new = studio.item(id).await.is_err();
    let mut f = if new {
        fsip_studio_core::items::ItemForm {
            id: id.into(),
            new: true,
            kind: "app".into(),
            access: "free".into(),
            description: "A game for testing with enough text for the check.".into(),
            ..Default::default()
        }
    } else {
        studio.item(id).await.unwrap()
    };
    f.name = name.into();
    f.summary = summary.into();
    studio.save_item(f).await.unwrap();
}

/// Release from a small file (Linux x64) in channel `channel`.
pub async fn add_release(
    studio: &fsip_studio_core::Studio,
    dir: &Path,
    id: &str,
    version: &str,
    channel: &str,
) -> u64 {
    let file = dir.join(format!("{id}-{version}.sh"));
    std::fs::write(&file, format!("#!/bin/sh\necho {id} {version}\n")).unwrap();
    studio
        .create_release(fsip_studio_core::releases::ReleaseForm {
            item: id.into(),
            path: file.display().to_string(),
            version: version.into(),
            os: "linux".into(),
            arch: "x64".into(),
            launch: file.file_name().unwrap().to_string_lossy().into_owned(),
            channel: channel.into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .seq
}

/// Summary of a content item from the client's view (short text, version).
pub async fn client_view(
    core: &fsip_client_core::ClientCore<HttpTransport>,
    id: &fsip_protocol::ServerId,
    item: &str,
) -> Option<(String, Option<String>)> {
    core.sync(id).await.unwrap();
    match core.product(id, item).await {
        Ok(p) => Some((p.card.summary, p.release.map(|r| r.version))),
        Err(_) => None,
    }
}
