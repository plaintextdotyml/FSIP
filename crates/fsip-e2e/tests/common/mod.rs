//! Shared helpers: build a store with `fsip`, start `fsip-serverd` from TOML.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    missing_docs
)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use fsip_cli::commands::{add, export, init, release};
use fsip_cli::config::{ChunkSection, DynamicSection};
use fsip_cli::keystore::{KdfParams, Passphrases};
use fsip_cli::project::Project;
use fsip_cli::publish::{self, PublishOptions, PublishReport};
use fsip_protocol::ItemId;
use fsip_server::FsipServer;
use fsip_server::daemon::DaemonConfig;
use fsip_server::jose::{JwkSet, JwsSigner};

pub const PASS: &str = "test-passphrase";
pub const EXPORT_PASS: &str = "export-passphrase";
pub const ISSUER_SEED: [u8; 32] = [42; 32];

pub fn pw() -> Passphrases {
    Passphrases::fixed(PASS)
}

pub fn fast_kdf() -> KdfParams {
    KdfParams::TESTING
}

pub fn issuer_key() -> JwsSigner {
    JwsSigner::ed25519_from_seed(&ISSUER_SEED)
        .unwrap()
        .with_kid("e2e")
}

/// Free port (the listener stays open and is later handed to the server).
pub async fn listener() -> (tokio::net::TcpListener, String) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = l.local_addr().unwrap();
    (l, format!("http://{addr}"))
}

/// `[dynamic]` for a server with sign-in and entitlements.
pub fn dynamic(issuer: &str) -> DynamicSection {
    let auth: fsip_protocol::server_manifest::AuthConfig = serde_json::from_value(
        serde_json::json!({"issuer": issuer, "methods": ["oidc"], "required_for": "some",
                           "registration": true}),
    )
    .unwrap();
    DynamicSection {
        me: "/fsip/me".into(),
        profiles: [("auth".to_owned(), 1), ("entitlements".to_owned(), 1)]
            .into_iter()
            .collect(),
        auth: Some(auth),
        account_url: None,
    }
}

/// Project with small chunks so that files consist of several chunks.
pub fn new_project(dir: &Path, origin: &str, dynamic: Option<DynamicSection>) -> Project {
    let proj = dir.join("proj");
    let opts = init::InitOptions {
        name: "E2E-Store".into(),
        origins: vec![origin.into()],
        publisher: Some("E2E GmbH".into()),
        homepage: None,
        root_keys: 1,
        root_threshold: 1,
        kdf: fast_kdf(),
        fanout: vec![16],
    };
    init::run(&proj, &opts, &mut pw()).unwrap();
    let mut p = Project::open(&proj).unwrap();
    p.config.chunks = ChunkSection {
        min_size: 4 * 1024,
        avg_size: 16 * 1024,
        max_size: 64 * 1024,
        zstd_level: 3,
    };
    p.config.dynamic = dynamic;
    p.config.validate().unwrap();
    p.config.save(&proj.join(Project::CONFIG)).unwrap();
    std::fs::write(
        proj.join("legal.json"),
        r#"{"operator":{"name":"E2E GmbH","address":"Weg 1, 12345 Stadt, DE","email":"info@e2e.example"}}"#,
    )
    .unwrap();
    Project::open(&proj).unwrap()
}

pub fn add_item(p: &Project, id: &str, access: Option<&str>) {
    add::run(
        p,
        &add::AddOptions {
            item: ItemId::new(id),
            kind: Some("app".into()),
            name: Some(format!("Name {id}")),
            summary: None,
            description: None,
            icon: None,
            access: access.map(Into::into),
            publisher: None,
            developer: None,
            categories: vec!["tools".into()],
            tags: vec![],
            external_purchase_url: None,
            age_ratings: None,
            rating_badges: vec![],
            rating_badge_alts: vec![],
            markets: None,
            media: None,
            age_ratings_value: None,
            price_gross: None,
            offers: None,
            relations: Default::default(),
        },
    )
    .unwrap();
}

/// Target platform of the test releases. The test client (`fsip_client_core::testkit`)
/// always simulates linux/x64 with a recording executor, independent of the real system,
/// so the test runs the same on Windows, macOS and Linux.
pub const TEST_TARGET: (&str, &str) = ("linux", "x64");

pub fn release(
    p: &Project,
    id: &str,
    version: &str,
    build: &Path,
    protected: bool,
) -> release::ReleaseReport {
    let (os, arch) = TEST_TARGET;
    let o = release::ReleaseOptions {
        item: ItemId::new(id),
        channel: "stable".into(),
        version: version.into(),
        os: os.into(),
        arch: arch.into(),
        min_os: None,
        build_dir: build.to_path_buf(),
        changelog: None,
        changelog_category: None,
        update_policy: None,
        protected,
        rollout: None,
        launch: Some("bin/app".into()),
        launch_args: vec![],
        shortcut: false,
        publisher_keys: vec![],
        components: None,
    };
    release::run(p, &o, &mut pw()).unwrap()
}

pub fn publish(p: &Project, out: &Path) -> PublishReport {
    publish::run(
        p,
        out,
        PublishOptions {
            prune: false,
            force_snapshot: false,
            look: true,
        },
        &mut pw(),
    )
    .unwrap()
}

/// Deterministic, poorly compressible bytes.
pub fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed ^ 0x9E37_79B9_7F4A_7C15;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x & 0xff) as u8
        })
        .collect()
}

pub fn write(dir: &Path, rel: &str, data: &[u8]) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, data).unwrap();
}

/// Exports the keys for the server the way an operator would.
pub struct ExportedKeys {
    pub entitlements: PathBuf,
    pub content: Vec<PathBuf>,
}

pub fn export_keys(p: &Project, dir: &Path, protected_items: &[&str]) -> ExportedKeys {
    // Export passphrase: its own scope (like FSIP_PASSPHRASE_EXPORT).
    let mut pw = Passphrases::fixed(PASS).with_scope(export::EXPORT_SCOPE, EXPORT_PASS);
    let ent = dir.join("entitlements.key.json");
    export::role_key(p, "entitlements", &ent, export::ExportForm::Sealed, &mut pw).unwrap();
    let mut content = Vec::new();
    for item in protected_items {
        let out = dir.join(format!("{item}.content-keys.json"));
        export::content_keys(
            p,
            &ItemId::new(*item),
            &out,
            export::ExportForm::Sealed,
            &mut pw,
        )
        .unwrap();
        content.push(out);
    }
    ExportedKeys {
        entitlements: ent,
        content,
    }
}

/// Running `fsip-serverd` (built from TOML, like the binary).
pub struct Server {
    pub base: String,
    pub server: FsipServer,
}

pub fn daemon_toml(
    dir: &Path,
    base: &str,
    out: &Path,
    issuer: &str,
    keys: &ExportedKeys,
    seed: Option<serde_json::Value>,
) -> DaemonConfig {
    let seed_line = match seed {
        Some(v) => {
            let f = dir.join("seed.json");
            std::fs::write(&f, serde_json::to_vec(&v).unwrap()).unwrap();
            format!("seed_file = {:?}\n", f.display().to_string())
        }
        None => String::new(),
    };
    let jwks = dir.join("issuer.jwks.json");
    std::fs::write(
        &jwks,
        serde_json::to_vec(&JwkSet {
            keys: vec![issuer_key().public_jwk().clone()],
        })
        .unwrap(),
    )
    .unwrap();
    let content: Vec<String> = keys
        .content
        .iter()
        .map(|p| format!("{:?}", p.display().to_string()))
        .collect();
    let text = format!(
        r#"listen = "127.0.0.1:0"
public_url = "{base}"
development_mode = true
static_dir = {out:?}
entitlements_key_file = {ent:?}
content_keys_files = [{content}]
database = ":memory:"
sse_heartbeat_secs = 1
{seed_line}[profiles]
commerce = false
[auth]
issuer = "{issuer}"
discovery = false
jwks_file = {jwks:?}
"#,
        out = out.display().to_string(),
        ent = keys.entitlements.display().to_string(),
        content = content.join(", "),
        jwks = jwks.display().to_string(),
    );
    toml::from_str(&text).unwrap()
}

pub async fn start(listener: tokio::net::TcpListener, base: &str, cfg: &DaemonConfig) -> Server {
    let server = cfg.build_with_passphrase(Some(EXPORT_PASS)).unwrap();
    let app = server
        .router()
        .into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Server {
        base: base.to_owned(),
        server,
    }
}

/// All files below `root` (relative, with `/`).
pub fn all_files(root: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                out.push(
                    p.strip_prefix(base)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    let mut v = Vec::new();
    walk(root, root, &mut v);
    v.sort();
    v
}
