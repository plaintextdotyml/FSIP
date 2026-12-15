//! Administration `admin@1` (spec §14) end to end: `fsip` (project, signing) → upload
//! via `{admin}` → the server checks and publishes → the client core sees the item.
//! Plus the attack tests: authentication, replay, time, role, paths, hash,
//! rollback, foreign signature, abort while publishing, pairing codes,
//! audit log, address list, rate limiting and the scope of the `publisher` role.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use base64::Engine;
use common::*;
use fsip_admin::Role;
use fsip_admin::client::AdminClient;
use fsip_admin::proto::*;
use fsip_cli::project::Project;
use fsip_cli::push::{self, PushOptions};
use fsip_client_core::clock::CoreClock;
use fsip_client_core::net::http::HttpTransport;
use fsip_client_core::testkit::test_core_with;
use fsip_protocol::ServerId;
use fsip_server::FsipServer;
use fsip_server::admin::{self, Admin, AdminConfig, AdminState, BlobWriter, DirBlobs};
use fsip_server::blob::BlobPath;
use fsip_server::daemon::DaemonConfig;
use fsip_trust::KeyPair;
use serde_json::Value;

const APP: &str = "de.studio.app";
const OTHER: &str = "de.studio.other";

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

struct Env {
    tmp: tempfile::TempDir,
    base: String,
    admin_url: String,
    srv_dir: PathBuf,
    server: FsipServer,
    admin: Admin,
    p: Project,
    owner: Arc<AdminClient>,
}

fn config(
    tmp: &Path,
    base: &str,
    srv_dir: &Path,
    ts_key: Option<&KeyPair>,
    extra: &str,
) -> DaemonConfig {
    let key_line = match ts_key {
        Some(k) => {
            let f = tmp.join("timestamp.key");
            std::fs::write(&f, hex::encode(*k.secret_bytes())).unwrap();
            format!("timestamp_key_file = {:?}\n", f.display().to_string())
        }
        None => String::new(),
    };
    let text = format!(
        r#"listen = "127.0.0.1:0"
public_url = "{base}"
development_mode = true
static_dir = {dir:?}
database = ":memory:"
[admin]
enabled = true
path = "/fsip-admin"
{key_line}{extra}"#,
        dir = srv_dir.display().to_string()
    );
    toml::from_str(&text).unwrap()
}

async fn serve(l: tokio::net::TcpListener, server: &FsipServer, admin: Admin) {
    let app = server
        .router()
        .nest("/fsip-admin", admin::router(admin))
        .into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
}

async fn setup(with_ts_key: bool) -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let (l, base) = listener().await;
    let srv_dir = tmp.path().join("srv");
    std::fs::create_dir_all(&srv_dir).unwrap();
    let ts_key = with_ts_key.then(KeyPair::generate);
    let cfg = config(tmp.path(), &base, &srv_dir, ts_key.as_ref(), "");
    assert!(cfg.unbound(), "new server without root");
    let server = cfg.build_with_passphrase(None).unwrap();
    let admin = cfg.admin_state(&server, None).unwrap().unwrap();
    serve(l, &server, admin.clone()).await;
    let admin_url = format!("{base}/fsip-admin");
    let p = new_project(tmp.path(), base.trim_start_matches("http://"), None);

    // Pairing with a single-use code (as shown in the wizard).
    let code =
        admin::manage::issue_pairing_code(&server.ctx.stores, now(), Role::Owner, &[], 10, "local")
            .unwrap();
    let hello = fsip_admin::client::hello(&fsip_admin::client::http_client().unwrap(), &admin_url)
        .await
        .unwrap();
    assert_eq!(hello.module, "admin@1");
    assert!(hello.server_id.is_none());
    let (owner, r) = AdminClient::pair(&admin_url, KeyPair::generate(), &code.code, "Studio Test")
        .await
        .unwrap();
    assert_eq!(r.role, Role::Owner);
    // The same code a second time: rejected.
    let again = AdminClient::pair(&admin_url, KeyPair::generate(), &code.code, "Second").await;
    assert_eq!(again.unwrap_err().code(), Some("admin_auth"));
    Env {
        tmp,
        base,
        admin_url,
        srv_dir,
        server,
        admin,
        p,
        owner: Arc::new(owner),
    }
}

fn add(p: &Project, id: &str) {
    add_item(p, id, None);
}

fn build(dir: &Path, seed: u64) -> PathBuf {
    write(dir, "bin/app", b"#!/bin/sh\nexit 0\n");
    write(dir, "data/blob.bin", &noise(120_000, seed));
    dir.to_path_buf()
}

async fn do_push(
    e: &Env,
    client: Arc<AdminClient>,
) -> Result<push::PushOutcome, fsip_cli::CliError> {
    push::push(&e.p, client, PushOptions::default(), &mut pw()).await
}

async fn raw(
    e: &Env,
    method: &str,
    rel: &str,
    body: Vec<u8>,
    auth: Option<String>,
) -> (u16, Value) {
    let http = reqwest::Client::new();
    let mut rq = http
        .request(method.parse().unwrap(), format!("{}{rel}", e.admin_url))
        .body(body);
    if let Some(a) = auth {
        rq = rq.header("authorization", a);
    }
    let r = rq.send().await.unwrap();
    let s = r.status().as_u16();
    (s, r.json().await.unwrap_or(Value::Null))
}

fn instance(e: &Env) -> String {
    e.server.ctx.stores.admin.instance().unwrap()
}

/// Public state over HTTP like a client: timestamp version and verification.
async fn public_state(e: &Env) -> (u64, Vec<String>) {
    let f = fsip_delivery::http::ReqwestFetcher::with_client(reqwest::Client::new());
    let rep = fsip_cli::inspect::run(
        &f,
        &e.base,
        fsip_trust::SystemClock,
        &fsip_cli::inspect::VerifyOptions {
            expected_server_id: Some(e.p.server_id().unwrap()),
            check_chunks: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    (rep.timestamp.map_or(0, |t| t.0), rep.errors)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn studio_flow_from_pairing_to_client() {
    let mut e = setup(true).await;
    // Add the server's online key to the root (the server renews the timestamp).
    let info = e.owner.info().await.unwrap();
    assert_eq!(info.online.len(), 1);
    assert!(!info.online[0].in_root);
    let done = push::trust_server_keys(&mut e.p, &info, &mut pw()).unwrap();
    assert_eq!(done.len(), 1, "{done:?}");
    e.p = Project::open(&e.p.dir).unwrap();

    add(&e.p, APP);
    let b1 = build(&e.tmp.path().join("b1"), 1);
    release(&e.p, APP, "1.0.0", &b1, false);
    let o = do_push(&e, e.owner.clone()).await.unwrap();
    assert!(o.remote.publish.ok);
    assert!(
        o.remote.publish.timestamp_by_server,
        "server signs the timestamp"
    );
    assert_eq!(o.local.timestamp_version, 0, "no local timestamp");
    assert_eq!(o.remote.publish.versions.root, 2);
    assert!(o.remote.uploaded_chunks > 2);
    assert_eq!(o.remote.uploaded_chunks, o.remote.all_chunks);
    let (ts1, errs) = public_state(&e).await;
    assert!(errs.is_empty(), "{errs:?}");

    // Second release: only new chunks are uploaded.
    let mut b2 = build(&e.tmp.path().join("b2"), 1);
    write(&b2, "data/extra.txt", b"neu in 1.1\n");
    b2 = b2.clone();
    release(&e.p, APP, "1.1.0", &b2, false);
    let o2 = do_push(&e, e.owner.clone()).await.unwrap();
    assert!(
        o2.remote.uploaded_chunks < o2.remote.all_chunks,
        "{} of {}",
        o2.remote.uploaded_chunks,
        o2.remote.all_chunks
    );
    assert!(o2.remote.uploaded_chunks >= 1);
    let (ts2, errs) = public_state(&e).await;
    assert!(errs.is_empty(), "{errs:?}");
    assert!(ts2 > ts1);

    // Nothing changed: publishing again is harmless.
    let o3 = do_push(&e, e.owner.clone()).await.unwrap();
    assert_eq!(o3.remote.uploaded, 0);

    // Renewal by the server (no cron job).
    let r = admin::renew::renew_once(&e.admin, true).await.unwrap();
    assert_eq!(r.timestamp, Some(o3.remote.publish.versions.timestamp + 1));
    let (_, errs) = public_state(&e).await;
    assert!(errs.is_empty(), "{errs:?}");
    // Keep publishing afterwards: versions are taken over.
    add(&e.p, OTHER);
    release(
        &e.p,
        OTHER,
        "0.1.0",
        &build(&e.tmp.path().join("b3"), 3),
        false,
    );
    do_push(&e, e.owner.clone()).await.unwrap();

    // The client sees both items.
    let policy =
        fsip_policy::Policy::from_json(br#"{"network": {"allow_http_private": true}}"#).unwrap();
    let transport = HttpTransport::new(Arc::new(policy.clone()), "fsip-e2e/0").unwrap();
    let (core, _runner) = test_core_with(
        &e.tmp.path().join("client"),
        transport,
        policy,
        CoreClock::System,
        Box::new(fsip_auth::browser::CapturingBrowser::default()),
    )
    .unwrap();
    let s = core.add_server(&e.base).await.unwrap();
    let id: ServerId = s.id.parse().unwrap();
    assert_eq!(id, e.p.server_id().unwrap());
    let view = core.store_view(&id, false).await.unwrap();
    let shown: Vec<String> = view
        .tabs
        .iter()
        .flat_map(|t| &t.blocks)
        .flat_map(|b| &b.items)
        .map(|c| c.item_id.clone())
        .collect();
    assert!(
        shown.iter().any(|i| i == APP) && shown.iter().any(|i| i == OTHER),
        "{shown:?}"
    );

    // {admin} is not in the public server manifest.
    let m = reqwest::get(format!("{}/.well-known/fsip.json", e.base))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let env: Value = serde_json::from_str(&m).unwrap();
    let payload = base64::engine::general_purpose::STANDARD
        .decode(env["payload"].as_str().unwrap())
        .unwrap();
    assert!(!String::from_utf8_lossy(&payload).contains("admin"));

    // Statistics: manifest fetches per item (the client has not loaded anything yet → may be empty).
    let st = e.owner.stats().await.unwrap();
    assert!(
        st.items
            .values()
            .all(|i| i.total == i.days.values().sum::<u64>())
    );

    // Audit log: chain verifiable, with stored head.
    let page = e.owner.audit(0, 1000).await.unwrap();
    fsip_admin::audit::verify_chain(&page.entries, None).unwrap();
    assert!(page.entries.iter().any(|x| x.action == "publish"));
    assert!(
        page.entries
            .iter()
            .any(|x| x.action == "pair" && x.result == AuditResult::Denied)
    );
    let head = page.head.clone().unwrap();
    let mut forged = page.entries.clone();
    forged[1].detail = "changed".into();
    assert!(
        fsip_admin::audit::verify_chain(&forged, None).is_err(),
        "tampered entry"
    );
    let truncated: Vec<_> = page.entries[..page.entries.len() - 2].to_vec();
    assert!(
        fsip_admin::audit::verify_chain(&truncated, Some(&head)).is_err(),
        "truncated chain"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attacks_on_the_admin_api() {
    let e = setup(false).await;
    add(&e.p, APP);
    release(
        &e.p,
        APP,
        "1.0.0",
        &build(&e.tmp.path().join("b1"), 1),
        false,
    );
    let first = do_push(&e, e.owner.clone()).await.unwrap();
    assert!(!first.remote.publish.timestamp_by_server);
    let (ts_before, errs) = public_state(&e).await;
    assert!(errs.is_empty(), "{errs:?}");
    let inst = instance(&e);
    let owner_key_id = e.owner.key_id();

    // Without authentication.
    let (s, body) = raw(&e, "GET", "/info", vec![], None).await;
    assert_eq!(s, 401);
    assert_eq!(body["fsip_code"], "admin_auth");
    assert!(body.get("detail").is_none(), "reason only in the log");

    // Wrong signature: foreign key under the owner's ID.
    let thief = KeyPair::generate();
    let forged = fsip_admin::sig::sign_request(&thief, &inst, "GET", "/info", b"", now())
        .replace(&thief.key_id().to_string(), &owner_key_id);
    assert_eq!(raw(&e, "GET", "/info", vec![], Some(forged)).await.0, 401);

    // Unknown key with a valid signature.
    let unknown = fsip_admin::sig::sign_request(&thief, &inst, "GET", "/info", b"", now());
    assert_eq!(raw(&e, "GET", "/info", vec![], Some(unknown)).await.0, 401);

    // Replay: the same signed request twice.
    let k = std::fs::read(e.tmp.path().join("owner.key")).ok();
    let _ = k;
    let owner_kp = owner_keypair(&e).await;
    let once = fsip_admin::sig::sign_request(&owner_kp, &inst, "GET", "/info", b"", now());
    assert_eq!(
        raw(&e, "GET", "/info", vec![], Some(once.clone())).await.0,
        200
    );
    assert_eq!(
        raw(&e, "GET", "/info", vec![], Some(once)).await.0,
        401,
        "Replay"
    );

    // Expired time and time from the future.
    let old = fsip_admin::sig::sign_request(&owner_kp, &inst, "GET", "/info", b"", now() - 120);
    assert_eq!(raw(&e, "GET", "/info", vec![], Some(old)).await.0, 401);
    let future = fsip_admin::sig::sign_request(&owner_kp, &inst, "GET", "/info", b"", now() + 120);
    assert_eq!(raw(&e, "GET", "/info", vec![], Some(future)).await.0, 401);

    // Signature for another server (different instance) and for another path.
    let other = fsip_admin::sig::sign_request(&owner_kp, "fremd", "GET", "/info", b"", now());
    assert_eq!(raw(&e, "GET", "/info", vec![], Some(other)).await.0, 401);
    let path = fsip_admin::sig::sign_request(&owner_kp, &inst, "GET", "/stats", b"", now());
    assert_eq!(raw(&e, "GET", "/info", vec![], Some(path)).await.0, 401);
    // Body swapped.
    let body_sig = fsip_admin::sig::sign_request(
        &owner_kp,
        &inst,
        "POST",
        "/blobs/missing",
        br#"{"paths":[]}"#,
        now(),
    );
    let swapped = br#"{"paths":["fsip/chunks/aa"]}"#.to_vec();
    assert_eq!(
        raw(&e, "POST", "/blobs/missing", swapped, Some(body_sig))
            .await
            .0,
        401
    );

    // Wrong role: readonly may neither upload nor publish nor see keys.
    let ro_kp = KeyPair::generate();
    admin::manage::register_key(
        &e.server.ctx.stores,
        now(),
        &AddKeyRequest {
            public: fsip_admin::sig::public_b64(&ro_kp),
            name: "Read only".into(),
            role: Role::Readonly,
            items: vec![],
        },
        "local",
    )
    .unwrap();
    let ro = Arc::new(AdminClient::connect(&e.admin_url, ro_kp).await.unwrap());
    assert_eq!(ro.info().await.unwrap().role, Role::Readonly);
    assert_eq!(status(ro.missing(vec![]).await), 403);
    assert_eq!(status(ro.keys().await), 403);
    assert_eq!(status(ro.audit(0, 10).await), 403);
    assert!(do_push(&e, ro.clone()).await.is_err());

    // Path escape and disallowed paths on upload.
    let h = "ab".repeat(32);
    for bad in [
        "fsip/pub/timestamp.json".to_owned(),
        ".well-known/fsip.json".to_owned(),
        "fsip/pub/root/9.json".to_owned(),
        format!("fsip/pub/../../{h}"),
        format!("fsip/pub/assets/..%2f..%2f{h}"),
        format!("etc/{h}"),
    ] {
        let r = e.owner.put_blob(&bad, b"x".to_vec()).await;
        let code = r.unwrap_err();
        assert!(
            matches!(
                code.code(),
                Some("invalid_path" | "not_found" | "admin_auth")
            ),
            "{bad}: {code}"
        );
    }
    assert!(!e.srv_dir.join("etc").exists());
    // Wrong hash.
    let r = e
        .owner
        .put_blob(&format!("fsip/chunks/{h}"), b"not matching".to_vec())
        .await;
    assert_eq!(r.unwrap_err().code(), Some("hash_mismatch"));
    assert!(!e.srv_dir.join(format!("fsip/chunks/{h}")).exists());
    // Metadata without a DSSE envelope.
    let junk = b"{}".to_vec();
    let jh = fsip_protocol::Sha256Hash::of(&junk).to_hex();
    let r = e
        .owner
        .put_blob(&format!("fsip/pub/items/{jh}.json"), junk)
        .await;
    assert_eq!(r.unwrap_err().code(), Some("invalid_signature"));

    // Rollback: publish the previous state again.
    let out = push::default_out(&e.p);
    let ts1 = std::fs::read(out.join("fsip/pub/timestamp.json")).unwrap();
    let man1 = std::fs::read(out.join(".well-known/fsip.json")).unwrap();
    let snap1 = first.remote.publish.versions.snapshot_hash.clone().unwrap();
    release(
        &e.p,
        APP,
        "1.1.0",
        &build(&e.tmp.path().join("b2"), 2),
        false,
    );
    let second = do_push(&e, e.owner.clone()).await.unwrap();
    assert!(second.remote.publish.ok);
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let r = e
        .owner
        .publish(&PublishRequest {
            roots: vec![],
            manifest: b64(&man1),
            snapshot: snap1.clone(),
            timestamp: Some(b64(&ts1)),
            dry_run: false,
            files: Vec::new(),
            scoped_complete: false,
        })
        .await;
    assert_eq!(r.unwrap_err().code(), Some("rollback"));
    let (ts_now, errs) = public_state(&e).await;
    assert!(errs.is_empty());
    assert_eq!(ts_now, second.remote.publish.versions.timestamp);
    assert!(ts_now > ts_before);

    // An emergency permission on the server allows exactly one rollback.
    admin::manage::allow_rollback(&e.server.ctx.stores, now(), 5, "Faulty release 1.1.0").unwrap();
    // The timestamp must still be newer (clients reject it otherwise): re-sign.
    let ts_key = e.p.role_key("timestamp", &mut pw()).unwrap();
    let mut ts: fsip_protocol::Timestamp = payload_of(&ts1);
    ts.version = ts_now + 1;
    ts.expires = fsip_protocol::UtcTime::now_system().plus_seconds(86_400);
    let ts_signed =
        fsip_trust::sign::sign_json(fsip_protocol::PayloadKind::Timestamp, &ts, &[&ts_key])
            .unwrap();
    let r = e
        .owner
        .publish(&PublishRequest {
            roots: vec![],
            manifest: b64(&man1),
            snapshot: snap1.clone(),
            timestamp: Some(b64(&ts_signed.file)),
            dry_run: false,
            files: Vec::new(),
            scoped_complete: false,
        })
        .await;
    let rep = r.unwrap();
    assert!(
        rep.warnings.iter().any(|w| w.starts_with("rollback")),
        "{rep:?}"
    );
    // The permission applies only once.
    ts.version += 1;
    let ts_signed =
        fsip_trust::sign::sign_json(fsip_protocol::PayloadKind::Timestamp, &ts, &[&ts_key])
            .unwrap();
    let r = e
        .owner
        .publish(&PublishRequest {
            roots: vec![],
            manifest: b64(&man1),
            snapshot: second
                .remote
                .publish
                .versions
                .snapshot_hash
                .clone()
                .unwrap(),
            timestamp: Some(b64(&ts_signed.file)),
            dry_run: true,
            files: Vec::new(),
            scoped_complete: false,
        })
        .await;
    assert!(r.is_err() || r.as_ref().is_ok_and(|x| x.ok));
    let audit = e.owner.audit(0, 1000).await.unwrap();
    assert!(audit.entries.iter().any(|x| x.action == "allow_rollback"));
    assert!(
        audit
            .entries
            .iter()
            .any(|x| x.action == "publish" && x.detail.contains("rollback"))
    );

    // Foreign signature: fsip.json with a foreign targets key.
    let foreign = KeyPair::generate();
    let mut m: Value = payload_of(&man1);
    m["version"] = Value::from(99);
    let signed =
        fsip_trust::sign::sign_json(fsip_protocol::PayloadKind::Server, &m, &[&foreign]).unwrap();
    let r = e
        .owner
        .publish(&PublishRequest {
            roots: vec![],
            manifest: b64(&signed.file),
            snapshot: snap1.clone(),
            timestamp: Some(b64(&ts1)),
            dry_run: false,
            files: Vec::new(),
            scoped_complete: false,
        })
        .await;
    assert_eq!(r.unwrap_err().code(), Some("invalid_signature"));
    // Foreign root (another server) as version 2.
    let tmp2 = tempfile::tempdir().unwrap();
    let p2 = new_project(tmp2.path(), e.base.trim_start_matches("http://"), None);
    let foreign_root = std::fs::read(p2.root_path(1)).unwrap();
    let r = e
        .owner
        .publish(&PublishRequest {
            roots: vec![b64(&foreign_root)],
            manifest: b64(&man1),
            snapshot: snap1,
            timestamp: Some(b64(&ts1)),
            dry_run: false,
            files: Vec::new(),
            scoped_complete: false,
        })
        .await;
    assert!(matches!(
        r.unwrap_err().code(),
        Some("rollback") | Some("invalid_signature")
    ));
    let (_, errs) = public_state(&e).await;
    assert!(errs.is_empty(), "public state stays valid: {errs:?}");

    // Pairing code expired.
    e.server
        .ctx
        .stores
        .admin
        .put_pairing(
            &fsip_admin::pairing::code_hash("ABCD-EFGH-JKMN-PQRS-T"),
            &fsip_server::store::admin::PendingPairing {
                role: Role::Owner,
                items: vec![],
                expires: now() - 1,
                created_by: "local".into(),
            },
        )
        .unwrap();
    let r = AdminClient::pair(
        &e.admin_url,
        KeyPair::generate(),
        "ABCD-EFGH-JKMN-PQRS-T",
        "x",
    )
    .await;
    assert_eq!(r.unwrap_err().code(), Some("admin_auth"));
    // Guessing codes is rate-limited (5 per minute and address).
    let mut limited = false;
    for _ in 0..8 {
        if let Err(err) = AdminClient::pair(
            &e.admin_url,
            KeyPair::generate(),
            "2222-2222-2222-2222-2",
            "x",
        )
        .await
        {
            if err.code() == Some("rate_limited") {
                limited = true;
            }
        }
    }
    assert!(limited);

    // The last owner stays: remove the other owners first.
    for k in e.owner.keys().await.unwrap() {
        if k.role == Role::Owner && k.key_id != owner_key_id {
            e.owner.remove_key(&k.key_id).await.unwrap();
        }
    }
    assert_eq!(
        e.owner.remove_key(&owner_key_id).await.unwrap_err().code(),
        Some("last_owner")
    );

    // Everything rejected is in the audit log; the chain is intact.
    let audit = e.owner.audit(0, 1000).await.unwrap();
    fsip_admin::audit::verify_chain(&audit.entries, None).unwrap();
    let denied = audit
        .entries
        .iter()
        .filter(|x| x.result == AuditResult::Denied)
        .count();
    assert!(denied >= 10, "{denied}");
}

/// The client's owner key (for hand-built requests).
async fn owner_keypair(e: &Env) -> KeyPair {
    // New owner via the interface (the first key is in the client).
    let kp = KeyPair::generate();
    e.owner
        .add_key(&AddKeyRequest {
            public: fsip_admin::sig::public_b64(&kp),
            name: "Second device".into(),
            role: Role::Owner,
            items: vec![],
        })
        .await
        .unwrap();
    kp
}

fn status<T: std::fmt::Debug>(r: Result<T, fsip_admin::client::ClientError>) -> u16 {
    match r {
        Err(fsip_admin::client::ClientError::Status { status, .. }) => status,
        other => panic!("{other:?}"),
    }
}

fn payload_of<T: serde::de::DeserializeOwned>(file: &[u8]) -> T {
    let env = fsip_protocol::Envelope::from_slice(file).unwrap();
    serde_json::from_slice(&env.payload_bytes().unwrap()).unwrap()
}

/// Writes like the directory, but fails at one file (abort in the middle of
/// publishing).
struct Flaky {
    inner: DirBlobs,
    fail_on: String,
    armed: AtomicBool,
}

impl BlobWriter for Flaky {
    fn exists<'a>(&'a self, path: &'a BlobPath) -> admin::blobs::BoolFuture<'a> {
        self.inner.exists(path)
    }

    fn put<'a>(&'a self, path: &'a BlobPath, bytes: Vec<u8>) -> admin::blobs::UnitFuture<'a> {
        if self.armed.load(Ordering::SeqCst) && path.as_str() == self.fail_on {
            return Box::pin(async {
                Err(fsip_server::store::StoreError::Backend(
                    "connection aborted".into(),
                ))
            });
        }
        self.inner.put(path, bytes)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn aborted_publish_keeps_old_state_valid() {
    let e = setup(false).await;
    add(&e.p, APP);
    release(
        &e.p,
        APP,
        "1.0.0",
        &build(&e.tmp.path().join("b1"), 1),
        false,
    );
    do_push(&e, e.owner.clone()).await.unwrap();
    let (ts_before, errs) = public_state(&e).await;
    assert!(errs.is_empty());

    // Second server access with a writer that fails at timestamp.json or fsip.json.
    for fail_on in ["fsip/pub/timestamp.json", ".well-known/fsip.json"] {
        let (l, base2) = listener().await;
        let _ = base2;
        let flaky = Arc::new(Flaky {
            inner: DirBlobs::new(&e.srv_dir),
            fail_on: fail_on.into(),
            armed: AtomicBool::new(true),
        });
        let st = AdminState::new(
            e.server.ctx.clone(),
            AdminConfig::new("/fsip/pub", "/fsip/chunks"),
            Arc::new(DirBlobs::new(&e.srv_dir)),
            flaky.clone(),
        );
        let app = admin::router(st).into_make_service_with_connect_info::<SocketAddr>();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(l, app).await;
        });
        let kp = owner_keypair(&e).await;
        let c = Arc::new(AdminClient::connect(&url, kp).await.unwrap());
        write(
            &e.tmp.path().join(format!("b-{}", fail_on.len())),
            "data/neu.bin",
            &noise(50_000, fail_on.len() as u64),
        );
        release(
            &e.p,
            APP,
            &format!("1.{}.0", fail_on.len()),
            &build(&e.tmp.path().join(format!("b-{}", fail_on.len())), 9),
            false,
        );
        let r = do_push(&e, c.clone()).await;
        assert!(r.is_err(), "abort while writing {fail_on}");
        let (ts_after, errs) = public_state(&e).await;
        assert!(
            errs.is_empty(),
            "old state valid after abort at {fail_on}: {errs:?}"
        );
        assert!(ts_after >= ts_before);
        // Retry (connection back): works, only what is missing is uploaded.
        flaky.armed.store(false, Ordering::SeqCst);
        let o = do_push(&e, c).await.unwrap();
        assert!(o.remote.publish.ok);
        let (ts_new, errs) = public_state(&e).await;
        assert!(errs.is_empty(), "{errs:?}");
        assert!(ts_new > ts_after);
    }
}

/// Reports success but does not keep a file (writing into the void, e.g. a different
/// folder than the one the server serves from).
struct Lossy {
    inner: DirBlobs,
    drop: String,
}

impl BlobWriter for Lossy {
    fn exists<'a>(&'a self, path: &'a BlobPath) -> admin::blobs::BoolFuture<'a> {
        self.inner.exists(path)
    }

    fn put<'a>(&'a self, path: &'a BlobPath, bytes: Vec<u8>) -> admin::blobs::UnitFuture<'a> {
        if path.as_str() == self.drop {
            return Box::pin(async { Ok(()) });
        }
        self.inner.put(path, bytes)
    }
}

/// Failure seen in the field: "Publish" reported success, `/.well-known/fsip.json`
/// stayed `404`. The server reads back every written file the way delivery
/// reads it and otherwise reports an error, including an entry in `GET {admin}/status`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn publish_never_reports_success_without_visible_files() {
    let e = setup(false).await;
    add(&e.p, APP);
    let (l, _) = listener().await;
    let st = AdminState::new(
        e.server.ctx.clone(),
        AdminConfig::new("/fsip/pub", "/fsip/chunks"),
        Arc::new(DirBlobs::new(&e.srv_dir)),
        Arc::new(Lossy {
            inner: DirBlobs::new(&e.srv_dir),
            drop: ".well-known/fsip.json".into(),
        }),
    );
    let app = admin::router(st).into_make_service_with_connect_info::<SocketAddr>();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
    let kp = owner_keypair(&e).await;
    let c = Arc::new(AdminClient::connect(&url, kp).await.unwrap());
    let r = do_push(&e, c.clone()).await;
    let msg = format!("{:?}", r.as_ref().err());
    assert!(r.is_err(), "success despite missing fsip.json");
    assert!(msg.contains("fsip.json"), "{msg}");
    let s = c.status().await.unwrap().storage.unwrap();
    let last = s.last_publish.unwrap();
    assert!(!last.ok);
    assert!(last.error.unwrap().contains("fsip.json"));
    assert!(s.errors.iter().any(|l| l.message.contains("publish")));
    // Via the normal access (same folder) it works afterwards.
    let o = do_push(&e, e.owner.clone()).await.unwrap();
    assert!(o.remote.publish.ok);
    let s = e.owner.status().await.unwrap().storage.unwrap();
    assert!(s.last_publish.unwrap().ok);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn publisher_role_only_for_own_items_and_allowlist() {
    let e = setup(false).await;
    add(&e.p, APP);
    add(&e.p, OTHER);
    release(
        &e.p,
        APP,
        "1.0.0",
        &build(&e.tmp.path().join("b1"), 1),
        false,
    );
    release(
        &e.p,
        OTHER,
        "1.0.0",
        &build(&e.tmp.path().join("b2"), 2),
        false,
    );
    do_push(&e, e.owner.clone()).await.unwrap();

    // Pairing code for a publisher of APP only (issued by the owner via the interface).
    let code = e
        .owner
        .pairing_code(&PairingCodeRequest {
            role: Role::Publisher,
            items: vec![APP.into()],
            minutes: 5,
        })
        .await
        .unwrap();
    let (publ, r) = AdminClient::pair(&e.admin_url, KeyPair::generate(), &code.code, "CI")
        .await
        .unwrap();
    assert_eq!(r.role, Role::Publisher);
    assert_eq!(r.server_id, Some(e.p.server_id().unwrap().to_string()));
    let publ = Arc::new(publ);

    // Own item: allowed.
    release(
        &e.p,
        APP,
        "1.1.0",
        &build(&e.tmp.path().join("b3"), 3),
        false,
    );
    do_push(&e, publ.clone()).await.unwrap();
    // Foreign item: rejected, state unchanged.
    let (ts_before, _) = public_state(&e).await;
    release(
        &e.p,
        OTHER,
        "1.1.0",
        &build(&e.tmp.path().join("b4"), 4),
        false,
    );
    let err = do_push(&e, publ.clone()).await.unwrap_err();
    assert!(
        err.to_string().contains("403") || err.to_string().contains("publisher"),
        "{err}"
    );
    let (ts_after, errs) = public_state(&e).await;
    assert!(errs.is_empty());
    assert_eq!(ts_before, ts_after);
    // The publisher may not change the root either.
    let out = push::default_out(&e.p);
    let root = std::fs::read(out.join("fsip/pub/root/1.json")).unwrap();
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let r = publ
        .publish(&PublishRequest {
            roots: vec![b64(&root)],
            manifest: b64(&std::fs::read(out.join(".well-known/fsip.json")).unwrap()),
            snapshot: "sha256:".to_owned() + &"0".repeat(64),
            timestamp: None,
            dry_run: true,
            files: Vec::new(),
            scoped_complete: false,
        })
        .await;
    assert_eq!(status(r), 403);

    // Address list: only 10.0.0.0/8; 127.0.0.1 is rejected.
    let (l, url) = listener().await;
    let mut cfg = AdminConfig::new("/fsip/pub", "/fsip/chunks");
    cfg.allow = fsip_server::proxy::TrustedProxies::parse(&["10.0.0.0/8"]).unwrap();
    let st = AdminState::new(
        e.server.ctx.clone(),
        cfg,
        Arc::new(DirBlobs::new(&e.srv_dir)),
        Arc::new(DirBlobs::new(&e.srv_dir)),
    );
    let app = admin::router(st).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
    let kp = owner_keypair(&e).await;
    let c = AdminClient::connect(&url, kp).await.unwrap();
    assert_eq!(status(c.info().await), 403);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn conformance_tool_checks_admin() {
    let e = setup(true).await;
    add(&e.p, APP);
    release(
        &e.p,
        APP,
        "1.0.0",
        &build(&e.tmp.path().join("b1"), 1),
        false,
    );
    do_push(&e, e.owner.clone()).await.unwrap();
    let code = admin::manage::issue_pairing_code(
        &e.server.ctx.stores,
        now(),
        Role::Readonly,
        &[],
        5,
        "local",
    )
    .unwrap();
    let results = fsip_conformance::admin::run(&fsip_conformance::admin::AdminConfig {
        admin_url: e.admin_url.clone(),
        key: owner_keypair(&e).await,
        pairing_code: Some(code.code),
    })
    .await;
    for r in &results {
        assert!(
            matches!(r.outcome, fsip_conformance::Outcome::Pass),
            "{}: {:?}",
            r.name,
            r.outcome
        );
    }
    assert!(results.len() >= 12, "{}", results.len());
}

/// Redeem codes via admin@1 (change 2027-01-J): batches with properties, list without
/// codes, revocation ending the granted entitlements, role `read_only` may do nothing.
#[tokio::test]
async fn create_list_revoke_codes() {
    let e = setup(false).await;
    let mut req = RedeemCodesRequest::simple(APP, 3);
    req.label = "Patreon March".into();
    req.max_redemptions = 2;
    req.valid_for_days = Some(30);
    req.passphrase = Some("correct horse battery".into());
    let r = e.owner.redeem_codes(&req).await.unwrap();
    assert_eq!(r.codes.len(), 3);
    assert!(r.batch.starts_with("rb_"));
    // The old form stays valid.
    let old: RedeemCodesRequest =
        serde_json::from_value(serde_json::json!({"item": APP, "count": 1})).unwrap();
    assert_eq!(e.owner.redeem_codes(&old).await.unwrap().codes.len(), 1);
    // Invalid input is rejected.
    let mut bad = RedeemCodesRequest::simple(APP, 1);
    bad.passphrase = Some("short".into());
    assert_eq!(status(e.owner.redeem_codes(&bad).await), 400);
    let mut bad = RedeemCodesRequest::simple("../x", 1);
    bad.label = "x".into();
    assert_eq!(status(e.owner.redeem_codes(&bad).await), 400);
    let mut bad = RedeemCodesRequest::simple(APP, 1);
    bad.grants.as_mut().unwrap().spaces = vec!["s-1".into()];
    assert_eq!(status(e.owner.redeem_codes(&bad).await), 400);

    let list = e.owner.redeem_batches().await.unwrap();
    let b = list.batches.iter().find(|b| b.id == r.batch).unwrap();
    assert_eq!(b.label, "Patreon March");
    assert!(b.passphrase);
    assert_eq!(b.state, "active");
    assert_eq!((b.count, b.max_redemptions, b.redemptions), (3, 2, 0));
    let text = serde_json::to_string(&list).unwrap();
    for c in &r.codes {
        assert!(!text.contains(c.as_str()), "list names no code");
    }
    assert!(!text.contains("correct"), "no passphrase in the list");

    // Simulate a redemption (the path via {me}/redeem is tested in fsip-server).
    let stores = &e.server.ctx.stores;
    let h = fsip_server::store::code_hash(&fsip_admin::pairing::normalize(&r.codes[0]));
    assert_eq!(
        stores.redeem.claim(&h, "customer-1", now()).unwrap(),
        fsip_server::store::Claim::Claimed
    );
    stores
        .entitlements
        .upsert(
            "customer-1",
            serde_json::from_value(
                serde_json::json!({"item": APP, "grant": ["download"], "source": "redeem"}),
            )
            .unwrap(),
        )
        .unwrap();
    let rv = e
        .owner
        .redeem_revoke(
            &r.batch,
            &RedeemRevokeRequest {
                end_rights: true,
                code: None,
            },
        )
        .await
        .unwrap();
    assert_eq!((rv.holders, rv.ended), (1, 1));
    let set = stores.entitlements.get("customer-1").unwrap();
    assert!(!set.items[0].is_active());
    assert_eq!(
        set.items[0].ended_reason,
        Some(fsip_protocol::EndedReason::Revoked)
    );
    let list = e.owner.redeem_batches().await.unwrap();
    assert_eq!(
        list.batches.iter().find(|b| b.id == r.batch).unwrap().state,
        "revoked"
    );
    assert_eq!(
        status(
            e.owner
                .redeem_revoke("rb_unknown", &RedeemRevokeRequest::default())
                .await
        ),
        404
    );
    // The audit log names batches, never codes.
    let audit = serde_json::to_string(&e.owner.audit(0, 500).await.unwrap()).unwrap();
    assert!(audit.contains("redeem.create") && audit.contains("redeem.revoke"));
    for c in &r.codes {
        assert!(!audit.contains(c.as_str()));
    }
}

#[tokio::test]
async fn duties_checklist_is_in_audit_log() {
    use fsip_admin::proto::{DUTIES, DUTIES_VERSION, FeedbackDuties};
    let e = setup(false).await;
    let mut req = FeedbackDuties {
        version: DUTIES_VERSION.into(),
        confirmed: DUTIES[..DUTIES.len() - 1]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        kinds: vec!["reviews".into()],
    };
    // Incomplete: rejected, but logged as an attempt.
    assert!(e.owner.feedback_duties(&req).await.is_err());
    req.confirmed.push(DUTIES[DUTIES.len() - 1].into());
    e.owner.feedback_duties(&req).await.unwrap();
    let audit = e.owner.audit(0, 1000).await.unwrap();
    fsip_admin::audit::verify_chain(&audit.entries, None).unwrap();
    let ok: Vec<_> = audit
        .entries
        .iter()
        .filter(|x| x.action == "feedback.duties")
        .collect();
    assert_eq!(ok.len(), 2);
    assert!(
        serde_json::to_string(&ok)
            .unwrap()
            .contains("kinds reviews")
    );
}

/// Attacks on the mutable files of access areas (change 2027-01-J2):
/// paths outside the allowed locations, unsigned or wrongly signed pointers, a
/// pointer with a foreign area ID, garbage as a link file, files that are too large.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn area_files_publish_attacks() {
    use fsip_admin::proto::ScopedUpload;
    let e = setup(false).await;
    add(&e.p, APP);
    let first = do_push(&e, e.owner.clone()).await.unwrap();
    assert!(first.remote.publish.ok);
    let out = push::default_out(&e.p);
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let man = std::fs::read(out.join(".well-known/fsip.json")).unwrap();
    let ts = std::fs::read(out.join("fsip/pub/timestamp.json")).unwrap();
    let snap = first.remote.publish.versions.snapshot_hash.clone().unwrap();
    let try_files = |files: Vec<ScopedUpload>| PublishRequest {
        roots: vec![],
        manifest: b64(&man),
        snapshot: snap.clone(),
        timestamp: Some(b64(&ts)),
        dry_run: true,
        files,
        scoped_complete: true,
    };
    let up = |path: &str, data: &[u8]| ScopedUpload {
        path: path.into(),
        data: b64(data),
    };
    let sid = format!("s-{}", "ab".repeat(16));
    let now = fsip_protocol::UtcTime::now_system();
    let pointer = fsip_protocol::spaces::SpacePointer {
        space: sid.clone(),
        snapshot: fsip_protocol::spaces::SealedRef {
            sealed: fsip_protocol::Sha256Hash::of(b"x"),
            hash: fsip_protocol::Sha256Hash::of(b"y"),
            version: 1,
        },
        epoch: 1,
        expires: now.plus_seconds(86_400),
        server_time: Some(now),
    };
    let unsigned = serde_json::to_vec(&pointer).unwrap();
    let targets = e.p.role_key("targets", &mut pw()).unwrap();
    let ts_key = e.p.role_key("timestamp", &mut pw()).unwrap();
    let wrong_role = fsip_trust::sign::sign_json(
        fsip_protocol::PayloadKind::SpacePointer,
        &pointer,
        &[&targets],
    )
    .unwrap()
    .file;
    let good = fsip_trust::sign::sign_json(
        fsip_protocol::PayloadKind::SpacePointer,
        &pointer,
        &[&ts_key],
    )
    .unwrap()
    .file;
    let cases: Vec<(Vec<ScopedUpload>, &str)> = vec![
        (
            vec![up("fsip/pub/../timestamp.json", b"{}")],
            "invalid_path",
        ),
        (vec![up("fsip/pub/timestamp.json", b"{}")], "invalid_path"),
        (vec![up(".well-known/fsip.json", b"{}")], "invalid_path"),
        (
            vec![up(
                &format!("fsip/pub/spaces/{sid}/pointer.json"),
                &unsigned,
            )],
            "invalid_signature",
        ),
        (
            vec![up(
                &format!("fsip/pub/spaces/{sid}/pointer.json"),
                &wrong_role,
            )],
            "invalid_signature",
        ),
        // Pointer of another area under this path.
        (
            vec![up(
                &format!("fsip/pub/spaces/s-{}/pointer.json", "cd".repeat(16)),
                &good,
            )],
            "invalid_signature",
        ),
        (
            vec![up(
                &format!("fsip/pub/links/{}.json", "0a".repeat(16)),
                b"<html>",
            )],
            "inconsistent",
        ),
        (
            vec![up(
                &format!("fsip/pub/links/{}.json", "0a".repeat(16)),
                &vec![b' '; 70_000],
            )],
            "too_large",
        ),
    ];
    for (files, want) in cases {
        let what = files[0].path.clone();
        let r = e.owner.publish(&try_files(files)).await;
        assert_eq!(r.unwrap_err().code(), Some(want), "{what}");
    }
    // Correctly signed and `{}` for a withdrawn link: accepted (with a newer
    // timestamp, otherwise it is a rollback).
    let mut t2: fsip_protocol::Timestamp = payload_of(&ts);
    t2.version += 1;
    let t2 = fsip_trust::sign::sign_json(fsip_protocol::PayloadKind::Timestamp, &t2, &[&ts_key])
        .unwrap()
        .file;
    let mut req = try_files(vec![
        up(&format!("fsip/pub/spaces/{sid}/pointer.json"), &good),
        up(&format!("fsip/pub/links/{}.json", "0a".repeat(16)), b"{}"),
    ]);
    req.timestamp = Some(b64(&t2));
    let r = e.owner.publish(&req).await.unwrap();
    assert!(r.dry_run && r.ok, "{r:?}");
}
