//! Checks for the `admin@1` module (spec §14, server guide §3): one operator admin key
//! is enough. Checks that the server rejects requests with no, a wrong, a replayed
//! or a too old signature, checks paths and hashes on upload, does not publish an
//! invalid state, and does not list `{admin}` in the server manifest.
//! None of this changes the published state.

use fsip_admin::client::{AdminClient, ClientError};
use fsip_admin::sig;
use fsip_protocol::{Envelope, Sha256Hash};
use fsip_trust::KeyPair;

use crate::{CheckResult, Outcome};

/// Settings.
#[derive(Debug)]
pub struct AdminConfig {
    /// Base URL `{admin}`.
    pub admin_url: String,
    /// Admin key with role `owner` or `publisher`.
    pub key: KeyPair,
    /// An unused pairing code (optional: checks "used twice").
    pub pairing_code: Option<String>,
}

type R = Result<Outcome, String>;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

async fn status(
    http: &reqwest::Client,
    base: &str,
    method: &str,
    rel: &str,
    body: Vec<u8>,
    auth: Option<String>,
) -> Result<u16, String> {
    let m: reqwest::Method = method.parse().map_err(|_| "method".to_owned())?;
    let mut rq = http.request(m, format!("{base}{rel}")).body(body);
    if let Some(a) = auth {
        rq = rq.header("authorization", a);
    }
    Ok(rq
        .send()
        .await
        .map_err(|e| e.to_string())?
        .status()
        .as_u16())
}

fn expect(got: u16, want: &[u16], what: &str) -> R {
    if want.contains(&got) {
        Ok(Outcome::Pass)
    } else {
        Ok(Outcome::Fail(format!("{what}: {got} instead of {want:?}")))
    }
}

fn code_is(r: Result<(), ClientError>, want: &[&str]) -> R {
    match r {
        Ok(()) => Ok(Outcome::Fail("accepted".into())),
        Err(e) if e.code().is_some_and(|c| want.contains(&c)) => Ok(Outcome::Pass),
        Err(e) => Ok(Outcome::Fail(e.to_string())),
    }
}

/// All checks.
pub async fn run(cfg: &AdminConfig) -> Vec<CheckResult> {
    let mut out = Vec::new();
    let mut push = |name: &'static str, r: R| {
        out.push(CheckResult {
            name,
            outcome: r.unwrap_or_else(Outcome::Fail),
        });
    };
    let http = match fsip_admin::client::http_client() {
        Ok(h) => h,
        Err(e) => {
            push("connection", Err(e.to_string()));
            return out;
        }
    };
    let base = cfg.admin_url.trim_end_matches('/').to_owned();
    let hello = match fsip_admin::client::hello(&http, &base).await {
        Ok(h) => h,
        Err(e) => {
            push("hello (admin@1)", Err(e.to_string()));
            return out;
        }
    };
    push("hello (admin@1)", Ok(Outcome::Pass));
    let inst = hello.instance.clone();
    let key = KeyPair::from_secret_bytes(&cfg.key.secret_bytes());
    let client = match AdminClient::connect(&base, key).await {
        Ok(c) => c,
        Err(e) => {
            push("connection", Err(e.to_string()));
            return out;
        }
    };
    let info = client.info().await;
    push(
        "own key signed in",
        info.as_ref()
            .map(|_| Outcome::Pass)
            .map_err(ToString::to_string),
    );
    push(
        "no signature → 401",
        match status(&http, &base, "GET", "/info", vec![], None).await {
            Ok(s) => expect(s, &[401], "no signature"),
            Err(e) => Err(e),
        },
    );
    let thief = KeyPair::generate();
    let forged = sig::sign_request(&thief, &inst, "GET", "/info", b"", now())
        .replace(&thief.key_id().to_string(), &cfg.key.key_id().to_string());
    push(
        "wrong signature → 401",
        match status(&http, &base, "GET", "/info", vec![], Some(forged)).await {
            Ok(s) => expect(s, &[401], "wrong signature"),
            Err(e) => Err(e),
        },
    );
    let once = sig::sign_request(&cfg.key, &inst, "GET", "/info", b"", now());
    let first = status(&http, &base, "GET", "/info", vec![], Some(once.clone())).await;
    let second = status(&http, &base, "GET", "/info", vec![], Some(once)).await;
    push(
        "replay of the same request → 401",
        match (first, second) {
            (Ok(200), Ok(s)) => expect(s, &[401], "Replay"),
            (a, b) => Ok(Outcome::Fail(format!("{a:?}, {b:?}"))),
        },
    );
    let old = sig::sign_request(&cfg.key, &inst, "GET", "/info", b"", now() - 600);
    push(
        "time older than 60 s → 401",
        match status(&http, &base, "GET", "/info", vec![], Some(old)).await {
            Ok(s) => expect(s, &[401], "old time"),
            Err(e) => Err(e),
        },
    );
    let elsewhere = sig::sign_request(&cfg.key, "other-server", "GET", "/info", b"", now());
    push(
        "signature for another server → 401",
        match status(&http, &base, "GET", "/info", vec![], Some(elsewhere)).await {
            Ok(s) => expect(s, &[401], "foreign instance"),
            Err(e) => Err(e),
        },
    );
    let h = "ab".repeat(32);
    push(
        "path outside the content-addressed folders → 400",
        code_is(
            client
                .put_blob("fsip/pub/timestamp.json", b"x".to_vec())
                .await,
            &["invalid_path"],
        ),
    );
    push(
        "path with .. → rejected",
        code_is(
            client
                .put_blob(&format!("fsip/chunks/%2e%2e/{h}"), b"x".to_vec())
                .await,
            &["invalid_path", "admin_auth", "not_found"],
        ),
    );
    let chunks = info
        .as_ref()
        .map(|i| i.chunks_dir.clone())
        .unwrap_or_else(|_| "fsip/chunks".into());
    push(
        "wrong hash → 422",
        code_is(
            client
                .put_blob(&format!("{chunks}/{h}"), b"different".to_vec())
                .await,
            &["hash_mismatch"],
        ),
    );
    let bogus = fsip_admin::proto::PublishRequest {
        roots: vec![],
        manifest: "e30=".into(),
        snapshot: Sha256Hash::of(b"missing").to_string(),
        timestamp: None,
        dry_run: true,
        files: Vec::new(),
        scoped_complete: false,
    };
    push(
        "invalid state is not published",
        code_is(
            client.publish(&bogus).await.map(|_| ()),
            &[
                "invalid_signature",
                "inconsistent",
                "invalid_request",
                "rollback",
            ],
        ),
    );
    if let Ok(i) = &info {
        let url = format!(
            "{}/.well-known/fsip.json",
            i.public_url.trim_end_matches('/')
        );
        push(
            "{admin} not in server manifest",
            async {
                let b = http
                    .get(&url)
                    .send()
                    .await
                    .map_err(|e| e.to_string())?
                    .bytes()
                    .await
                    .map_err(|e| e.to_string())?;
                let env = Envelope::from_slice(&b).map_err(|e| e.to_string())?;
                let p = String::from_utf8_lossy(&env.payload_bytes().map_err(|e| e.to_string())?)
                    .into_owned();
                let host = base.split("//").nth(1).unwrap_or(&base).to_owned();
                Ok(
                    if p.contains(&host) || p.contains("admin@") || p.contains("\"admin\"") {
                        Outcome::Fail("manifest names the administration".into())
                    } else {
                        Outcome::Pass
                    },
                )
            }
            .await,
        );
    }
    match &cfg.pairing_code {
        Some(code) => {
            let first =
                AdminClient::pair(&base, KeyPair::generate(), code, "fsip-conformance").await;
            let second =
                AdminClient::pair(&base, KeyPair::generate(), code, "fsip-conformance").await;
            push(
                "pairing code only once",
                match (first, second) {
                    (Ok((c, _)), Err(e)) if e.code() == Some("admin_auth") => {
                        let _ = client.remove_key(&c.key_id()).await;
                        Ok(Outcome::Pass)
                    }
                    (a, b) => Ok(Outcome::Fail(format!(
                        "{:?} / {:?}",
                        a.map(|_| ()),
                        b.map(|_| ())
                    ))),
                },
            );
        }
        None => push(
            "pairing code only once",
            Ok(Outcome::Skip("--pairing-code not given".into())),
        ),
    }
    out
}
