//! End-to-end sign-in against an in-memory authorization server.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Mutex;

use base64::Engine as _;
use fsip_auth::browser::BrowserOpener;
use fsip_auth::http::{AuthHttp, HttpRequest, HttpResponse};
use fsip_auth::pkce::challenge_s256;
use fsip_auth::store::keys;
use fsip_auth::{AuthError, LoginOptions, MemoryStore, SecretStore, ServerSession, SessionState};
use fsip_protocol::server_manifest::AuthConfig;
use p256::ecdsa::signature::Verifier as _;

const ISSUER: &str = "https://login.example";

#[derive(Default)]
struct MockAs {
    codes: Mutex<HashMap<String, (String, String, String)>>, // code -> (challenge, redirect, resource)
    refresh: Mutex<HashMap<String, String>>,                 // token -> jkt
    revoked: Mutex<Vec<String>>,
    counter: Mutex<u32>,
    require_nonce: bool,
    token_calls: Mutex<u32>,
}

fn dec(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s)
        .unwrap()
}

/// Checks a DPoP proof and returns the JWK thumbprint.
fn check_proof(proof: &str, htm: &str, htu: &str) -> (String, serde_json::Value) {
    let p: Vec<&str> = proof.split('.').collect();
    let header: serde_json::Value = serde_json::from_slice(&dec(p[0])).unwrap();
    let claims: serde_json::Value = serde_json::from_slice(&dec(p[1])).unwrap();
    assert_eq!(header["typ"], "dpop+jwt");
    assert_eq!(header["alg"], "ES256");
    assert_eq!(claims["htm"], htm);
    assert_eq!(claims["htu"], htu);
    let jwk = &header["jwk"];
    let mut point = vec![4u8];
    point.extend(dec(jwk["x"].as_str().unwrap()));
    point.extend(dec(jwk["y"].as_str().unwrap()));
    let vk = p256::ecdsa::VerifyingKey::from_sec1_bytes(&point).unwrap();
    let sig = p256::ecdsa::Signature::from_slice(&dec(p[2])).unwrap();
    vk.verify(format!("{}.{}", p[0], p[1]).as_bytes(), &sig)
        .unwrap();
    let canonical = format!(
        r#"{{"crv":"P-256","kty":"EC","x":"{}","y":"{}"}}"#,
        jwk["x"].as_str().unwrap(),
        jwk["y"].as_str().unwrap()
    );
    use sha2::Digest;
    let jkt =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(canonical));
    (jkt, claims)
}

fn json(status: u16, v: serde_json::Value) -> HttpResponse {
    HttpResponse {
        status,
        headers: vec![],
        body: serde_json::to_vec(&v).unwrap(),
    }
}

impl MockAs {
    fn next(&self, p: &str) -> String {
        let mut c = self.counter.lock().unwrap();
        *c += 1;
        format!("{p}{c}")
    }

    fn handle(&self, req: HttpRequest) -> HttpResponse {
        match (req.method, req.url.as_str()) {
            ("GET", "https://login.example/.well-known/openid-configuration") => json(
                200,
                serde_json::json!({
                    "issuer": ISSUER,
                    "authorization_endpoint": "https://login.example/auth",
                    "token_endpoint": "https://login.example/token",
                    "revocation_endpoint": "https://login.example/revoke",
                    "code_challenge_methods_supported": ["S256"]
                }),
            ),
            ("POST", "https://login.example/token") => self.token(req),
            ("POST", "https://login.example/revoke") => {
                let f: HashMap<_, _> = req.form.unwrap().into_iter().collect();
                self.revoked.lock().unwrap().push(f["token"].clone());
                self.refresh.lock().unwrap().remove(&f["token"]);
                json(200, serde_json::json!({}))
            }
            _ => json(404, serde_json::json!({})),
        }
    }

    fn token(&self, req: HttpRequest) -> HttpResponse {
        *self.token_calls.lock().unwrap() += 1;
        let (jkt, claims) = check_proof(
            req.header_value("DPoP").unwrap(),
            "POST",
            "https://login.example/token",
        );
        if self.require_nonce && claims.get("nonce").is_none() {
            let mut r = json(400, serde_json::json!({"error": "use_dpop_nonce"}));
            r.headers.push(("DPoP-Nonce".into(), "n-1".into()));
            return r;
        }
        let f: HashMap<_, _> = req.form.unwrap().into_iter().collect();
        assert_eq!(f["client_id"], "urn:fsip:client");
        assert_eq!(f["resource"], "https://store.example");
        match f["grant_type"].as_str() {
            "authorization_code" => {
                let Some((challenge, redirect, resource)) =
                    self.codes.lock().unwrap().remove(&f["code"])
                else {
                    return json(400, serde_json::json!({"error": "invalid_grant"}));
                };
                assert_eq!(challenge_s256(&f["code_verifier"]), challenge, "PKCE");
                assert_eq!(f["redirect_uri"], redirect);
                assert_eq!(f["resource"], resource);
            }
            "refresh_token" => {
                let mut r = self.refresh.lock().unwrap();
                match r.remove(&f["refresh_token"]) {
                    Some(bound) if bound == jkt => {}
                    _ => return json(400, serde_json::json!({"error": "invalid_grant"})),
                }
            }
            other => panic!("{other}"),
        }
        let rt = self.next("rt-");
        self.refresh.lock().unwrap().insert(rt.clone(), jkt);
        json(
            200,
            serde_json::json!({"access_token": self.next("at-"), "token_type": "DPoP",
                               "expires_in": 600, "refresh_token": rt}),
        )
    }
}

impl AuthHttp for MockAs {
    fn send(
        &self,
        req: HttpRequest,
    ) -> impl std::future::Future<Output = fsip_auth::Result<HttpResponse>> + Send {
        std::future::ready(Ok(self.handle(req)))
    }
}

/// "Browser": checks the URL, creates a code and redirects back.
struct FakeBrowser<'a> {
    asrv: &'a MockAs,
    seen: Mutex<Vec<url::Url>>,
    tamper_state: bool,
}

impl BrowserOpener for FakeBrowser<'_> {
    fn open(&self, url: &str) -> fsip_auth::Result<()> {
        let u = url::Url::parse(url).unwrap();
        let q: HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(q["code_challenge_method"], "S256");
        let redirect = q["redirect_uri"].clone();
        assert!(redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"));
        let code = self.asrv.next("code-");
        self.asrv.codes.lock().unwrap().insert(
            code.clone(),
            (
                q["code_challenge"].clone(),
                redirect.clone(),
                q["resource"].clone(),
            ),
        );
        let state = if self.tamper_state {
            "wrong".to_owned()
        } else {
            q["state"].clone()
        };
        self.seen.lock().unwrap().push(u);
        let target = url::Url::parse(&redirect).unwrap();
        let addr = format!("127.0.0.1:{}", target.port().unwrap());
        std::thread::spawn(move || {
            // First a foreign path (rejected), then the redirect.
            for path in [
                "/favicon.ico".to_owned(),
                format!("/callback?code={code}&state={state}"),
            ] {
                let mut s = std::net::TcpStream::connect(&addr).unwrap();
                write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let mut out = String::new();
                let _ = s.read_to_string(&mut out);
                assert!(!out.contains(&code), "response page reflects no data");
            }
        });
        Ok(())
    }
}

fn auth(registration: bool) -> AuthConfig {
    serde_json::from_value(serde_json::json!({
        "issuer": ISSUER, "methods": ["oidc"], "registration": registration
    }))
    .unwrap()
}

#[tokio::test]
async fn login_register_refresh_rotation_logout() {
    let asrv = MockAs::default();
    let store = MemoryStore::default();
    let browser = FakeBrowser {
        asrv: &asrv,
        seen: Mutex::new(vec![]),
        tamper_state: false,
    };
    let mut s = ServerSession::new("sid", "default", auth(true), "https://store.example");
    s.login(
        &asrv,
        &browser,
        &store,
        &LoginOptions {
            create_account: true,
            ..Default::default()
        },
        || 1000,
    )
    .await
    .unwrap();
    assert_eq!(s.state(), &SessionState::SignedIn);
    let url = browser.seen.lock().unwrap()[0].clone();
    let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(q["prompt"], "create");
    assert_eq!(q["scope"], "openid fsip");
    assert_eq!(q["client_id"], "urn:fsip:client");
    // Refresh token and DPoP key in the keystore, access token not.
    let rt1 = store
        .get(&keys::refresh("sid", "default"))
        .unwrap()
        .unwrap();
    assert!(store.get(&keys::dpop("sid", "default")).unwrap().is_some());

    // Valid: no refresh.
    let calls = *asrv.token_calls.lock().unwrap();
    let at1 = s.access_token(&asrv, &store, 1100).await.unwrap();
    assert_eq!(*asrv.token_calls.lock().unwrap(), calls);
    // Shortly before expiry: refresh silently, refresh token rotates.
    let at2 = s.access_token(&asrv, &store, 1560).await.unwrap();
    assert_ne!(at1.as_str(), at2.as_str());
    let rt2 = store
        .get(&keys::refresh("sid", "default"))
        .unwrap()
        .unwrap();
    assert_ne!(rt1.as_str(), rt2.as_str());
    // DPoP header for {me}.
    let h = s
        .auth_headers(
            &asrv,
            &store,
            "GET",
            "https://store.example/fsip/me/session?x",
            1600,
        )
        .await
        .unwrap();
    assert!(h[0].1.starts_with("DPoP at-"));
    let (jkt, claims) = check_proof(&h[1].1, "GET", "https://store.example/fsip/me/session");
    assert_eq!(Some(jkt), s.jkt());
    assert!(claims.get("ath").is_some());

    // Restart: session from the keystore, access token must be fetched again.
    let mut s2 = ServerSession::new("sid", "default", auth(true), "https://store.example");
    s2.restore(&store).unwrap();
    assert_eq!(s2.state(), &SessionState::SignedIn);
    s2.access_token(&asrv, &store, 2000).await.unwrap();
    // The old refresh token (rt2) was consumed by rotation → old session expires.
    s.invalidate_access_token();
    assert!(matches!(
        s.access_token(&asrv, &store, 2100).await,
        Err(AuthError::Expired)
    ));
    assert_eq!(s.state(), &SessionState::Expired);

    // Sign-out revokes and deletes everything.
    s2.logout(&asrv, &store).await.unwrap();
    assert_eq!(s2.state(), &SessionState::Revoked);
    assert_eq!(asrv.revoked.lock().unwrap().len(), 1);
    assert!(
        store
            .get(&keys::refresh("sid", "default"))
            .unwrap()
            .is_none()
    );
    assert!(store.get(&keys::dpop("sid", "default")).unwrap().is_none());
}

#[tokio::test]
async fn rejects_bad_state_registration_and_foreign_issuer() {
    let asrv = MockAs::default();
    let store = MemoryStore::default();
    let browser = FakeBrowser {
        asrv: &asrv,
        seen: Mutex::new(vec![]),
        tamper_state: true,
    };
    let mut s = ServerSession::new("sid", "a", auth(false), "https://store.example");
    let r = s
        .login(&asrv, &browser, &store, &LoginOptions::default(), || 0)
        .await;
    assert!(matches!(r, Err(AuthError::Callback(_))), "{r:?}");
    let r = s
        .login(
            &asrv,
            &browser,
            &store,
            &LoginOptions {
                create_account: true,
                ..Default::default()
            },
            || 0,
        )
        .await;
    assert!(matches!(r, Err(AuthError::Method(_))));
    let foreign: AuthConfig = serde_json::from_value(
        serde_json::json!({"issuer": "https://evil.example", "methods": ["oidc"]}),
    )
    .unwrap();
    let mut s = ServerSession::new("sid", "a", foreign, "https://store.example");
    assert!(
        s.login(&asrv, &browser, &store, &LoginOptions::default(), || 0)
            .await
            .is_err()
    );
    let mut s = ServerSession::new("sid", "a", auth(false), "https://store.example");
    s.block("policy forbids the server");
    assert!(matches!(
        s.login(&asrv, &browser, &store, &LoginOptions::default(), || 0)
            .await,
        Err(AuthError::Method(_))
    ));
}

#[tokio::test]
async fn dpop_nonce_retry() {
    let asrv = MockAs {
        require_nonce: true,
        ..Default::default()
    };
    let store = MemoryStore::default();
    let browser = FakeBrowser {
        asrv: &asrv,
        seen: Mutex::new(vec![]),
        tamper_state: false,
    };
    let mut s = ServerSession::new("sid", "a", auth(false), "https://store.example");
    s.login(&asrv, &browser, &store, &LoginOptions::default(), || 0)
        .await
        .unwrap();
    assert_eq!(*asrv.token_calls.lock().unwrap(), 2);
}
