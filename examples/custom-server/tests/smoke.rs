//! The example server inherits the SDK's requirements: path rules, file types,
//! cache headers, sign-in for `{me}`, the HTTPS requirement and the startup check.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::body::Body;
use axum::http::{Request, StatusCode};
use fsip_example_custom_server::{Config, StartError, build};
use fsip_trust::testkit::TestServer;
use tower::ServiceExt;

fn setup(url: &str, seed: [u8; 32]) -> (tempfile::TempDir, Config) {
    let kit = TestServer::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("fsip/pub/root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("1.json"), &kit.root1.file).unwrap();
    std::fs::write(dir.path().join("fsip/pub/evil.html"), "<script>").unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(dir.path().join(".git/config"), "x").unwrap();
    let seed = if seed == [0; 32] {
        *kit.keys.entitlements.secret_bytes()
    } else {
        seed
    };
    let cfg = Config {
        dir: dir.path().to_owned(),
        public_url: url.into(),
        entitlements_seed: seed,
        issuer: "https://idp.example".into(),
        jwks_json: r#"{"keys":[]}"#.into(),
        database: dir.path().join("state.db"),
    };
    (dir, cfg)
}

async fn get(app: &axum::Router, path: &str) -> (StatusCode, Option<String>) {
    let r = app
        .clone()
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let cc = r
        .headers()
        .get("cache-control")
        .map(|v| v.to_str().unwrap().to_owned());
    (r.status(), cc)
}

#[tokio::test]
async fn custom_store_with_built_in_rules() {
    let (_d, cfg) = setup("https://store.example", [0; 32]);
    let app = build(&cfg)
        .await
        .map_err(|e| e.to_string())
        .unwrap()
        .router();
    let (s, cc) = get(&app, "/fsip/pub/root/1.json").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(cc.as_deref(), Some("public, max-age=60"));
    for bad in [
        "/fsip/pub/evil.html",
        "/.git/config",
        "/fsip/pub/../root/1.json",
        "/missing.json",
    ] {
        assert_eq!(get(&app, bad).await.0, StatusCode::NOT_FOUND, "{bad}");
    }
    assert_eq!(
        get(&app, "/fsip/me/session").await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn http_and_foreign_key_abort() {
    let (_d, cfg) = setup("http://store.example", [0; 32]);
    assert!(matches!(build(&cfg).await, Err(StartError::Build(_))));
    let (_d, cfg) = setup("http://127.0.0.1:9", [0; 32]);
    assert!(build(&cfg).await.is_ok(), "development mode for localhost");
    let (_d, mut cfg) = setup("https://store.example", [0; 32]);
    cfg.entitlements_seed = [7; 32];
    let err = build(&cfg)
        .await
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(err.contains("entitlements"), "{err}");
}
