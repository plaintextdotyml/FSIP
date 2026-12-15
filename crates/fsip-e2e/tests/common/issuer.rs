//! Authorization server for tests: discovery, token endpoint with PKCE and DPoP binding,
//! a "browser" that confirms the sign-in without a form. The test issuer signs
//! access tokens (key from `issuer_key`, known to the server via `jwks_file`).
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    missing_docs
)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Form, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fsip_server::jose::CompactJws;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::common::issuer_key;

#[derive(Default)]
pub struct AsState {
    pub issuer: String,
    pub audience: String,
    /// Account the "browser" signs in.
    pub sub: Mutex<String>,
    codes: Mutex<HashMap<String, (String, String, String)>>, // code → (challenge, redirect, sub)
    refresh: Mutex<HashMap<String, (String, String)>>,       // rt → (jkt, sub)
    counter: Mutex<u64>,
    pub tokens_issued: Mutex<u64>,
}

impl AsState {
    fn next(&self, p: &str) -> String {
        let mut c = self.counter.lock().unwrap();
        *c += 1;
        format!("{p}{c}")
    }
}

fn err(code: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({"error": code}))).into_response()
}

fn now() -> i64 {
    fsip_protocol::UtcTime::now_system().unix()
}

async fn discovery(State(s): State<Arc<AsState>>) -> Json<serde_json::Value> {
    Json(json!({
        "issuer": s.issuer,
        "authorization_endpoint": format!("{}/auth", s.issuer),
        "token_endpoint": format!("{}/token", s.issuer),
        "revocation_endpoint": format!("{}/revoke", s.issuer),
        "code_challenge_methods_supported": ["S256"],
        "dpop_signing_alg_values_supported": ["ES256"],
        "prompt_values_supported": ["create"]
    }))
}

async fn token(
    State(s): State<Arc<AsState>>,
    headers: HeaderMap,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    // DPoP proof: signature with embedded key, htm/htu, thumbprint.
    let Some(proof) = headers.get("dpop").and_then(|v| v.to_str().ok()) else {
        return err("invalid_dpop_proof");
    };
    let Ok(jws) = CompactJws::parse(proof) else {
        return err("invalid_dpop_proof");
    };
    let Some(jwk) = jws.header.jwk.clone() else {
        return err("invalid_dpop_proof");
    };
    if jws.verify(&jwk).is_err() {
        return err("invalid_dpop_proof");
    }
    let claims: serde_json::Value = serde_json::from_slice(&jws.payload).unwrap();
    if claims["htm"] != "POST" || claims["htu"] != format!("{}/token", s.issuer) {
        return err("invalid_dpop_proof");
    }
    let jkt = jwk.thumbprint().unwrap();
    if f.get("resource").map(String::as_str) != Some(s.audience.as_str()) {
        return err("invalid_target");
    }
    let sub = match f.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            let code = f.get("code").cloned().unwrap_or_default();
            let Some((challenge, redirect, sub)) = s.codes.lock().unwrap().remove(&code) else {
                return err("invalid_grant");
            };
            let verifier = f.get("code_verifier").cloned().unwrap_or_default();
            let calc = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
            if calc != challenge || f.get("redirect_uri") != Some(&redirect) {
                return err("invalid_grant");
            }
            sub
        }
        Some("refresh_token") => {
            let rt = f.get("refresh_token").cloned().unwrap_or_default();
            match s.refresh.lock().unwrap().remove(&rt) {
                Some((bound, sub)) if bound == jkt => sub,
                _ => return err("invalid_grant"),
            }
        }
        _ => return err("unsupported_grant_type"),
    };
    let t = now();
    let at = issuer_key()
        .sign(
            "at+jwt",
            &json!({"iss": s.issuer, "sub": sub, "aud": s.audience, "iat": t, "exp": t + 600,
                    "scope": "openid fsip", "jti": s.next("at-"), "cnf": {"jkt": jkt}}),
            false,
        )
        .unwrap();
    let rt = s.next("rt-");
    s.refresh.lock().unwrap().insert(rt.clone(), (jkt, sub));
    *s.tokens_issued.lock().unwrap() += 1;
    Json(
        json!({"access_token": at, "token_type": "DPoP", "expires_in": 600,
                "refresh_token": rt}),
    )
    .into_response()
}

async fn revoke(
    State(s): State<Arc<AsState>>,
    Form(f): Form<HashMap<String, String>>,
) -> StatusCode {
    if let Some(t) = f.get("token") {
        s.refresh.lock().unwrap().remove(t);
    }
    StatusCode::OK
}

/// Starts the AS on `listener`.
pub fn start(
    listener: tokio::net::TcpListener,
    issuer: &str,
    audience: &str,
    sub: &str,
) -> Arc<AsState> {
    let state = Arc::new(AsState {
        issuer: issuer.to_owned(),
        audience: audience.to_owned(),
        sub: Mutex::new(sub.to_owned()),
        ..AsState::default()
    });
    let app = Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/token", post(token))
        .route("/revoke", post(revoke))
        .with_state(state.clone());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    state
}

/// "Browser": sign-in without a form; creates a code and redirects back.
pub struct AutoLoginBrowser(pub Arc<AsState>);

impl fsip_auth::browser::BrowserOpener for AutoLoginBrowser {
    fn open(&self, url: &str) -> fsip_auth::Result<()> {
        let u = url::Url::parse(url).unwrap();
        let q: HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert!(u.as_str().starts_with(&format!("{}/auth", self.0.issuer)));
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["resource"], self.0.audience);
        let redirect = q["redirect_uri"].clone();
        let code = self.0.next("code-");
        let sub = self.0.sub.lock().unwrap().clone();
        self.0.codes.lock().unwrap().insert(
            code.clone(),
            (q["code_challenge"].clone(), redirect.clone(), sub),
        );
        let state = q["state"].clone();
        let target = url::Url::parse(&redirect).unwrap();
        let addr = format!("127.0.0.1:{}", target.port().unwrap());
        std::thread::spawn(move || {
            let mut s = std::net::TcpStream::connect(&addr).unwrap();
            write!(
                s,
                "GET /callback?code={code}&state={state} HTTP/1.1\r\nHost: x\r\n\r\n"
            )
            .unwrap();
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
        });
        Ok(())
    }
}
