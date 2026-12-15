//! The individual attacks and checks (server guide §3).

use std::time::{Duration, Instant};

use fsip_protocol::{Cnf, EntitlementsHead, Sha256Hash};
use fsip_trust::TrustedRoot;
use fsip_trust::verify::{EntitlementBinding, verify_entitlements_head};
use serde_json::{Value, json};

use super::client::{Client, Device, Raw};
use super::{CheckResult, Outcome};

type Check = Result<Outcome, String>;

fn expect_status(r: &Raw, status: u16, code: Option<&str>) -> Result<(), String> {
    if r.status != status {
        return Err(format!("expected {status}, got {}", r.describe()));
    }
    if let Some(c) = code {
        if !r.content_type.starts_with("application/problem+json") {
            return Err(format!("not application/problem+json: {}", r.content_type));
        }
        if r.fsip_code().as_deref() != Some(c) {
            return Err(format!("expected fsip_code {c}: {}", r.describe()));
        }
    }
    Ok(())
}

/// Without a token → 401 `auth_required`.
async fn no_token(c: &Client) -> Check {
    let r = c.send("GET", &c.me("/entitlements"), &[], None).await?;
    expect_status(&r, 401, Some("auth_required"))?;
    let r = c.send("GET", &c.me("/does-not-exist"), &[], None).await?;
    expect_status(&r, 401, None)?;
    Ok(Outcome::Pass)
}

/// Token for a different server (`aud`) → 401.
async fn wrong_audience(c: &Client) -> Check {
    let dev = Device::random().map_err(|e| e.to_string())?;
    let url = c.me("/entitlements");
    let token = c.token(&dev, "https://other-server.example", true)?;
    let proof = c.proof(&dev, "GET", &url, &token)?;
    let r = c
        .send(
            "GET",
            &url,
            &[("authorization", format!("DPoP {token}")), ("dpop", proof)],
            None,
        )
        .await?;
    expect_status(&r, 401, Some("auth_required"))?;
    Ok(Outcome::Pass)
}

/// A valid call works; the same DPoP proof a second time → 401.
/// Also: unbound token, wrong `htu`, foreign DPoP key → 401.
async fn dpop_replay(c: &Client) -> Check {
    let dev = Device::random().map_err(|e| e.to_string())?;
    let url = c.me("/entitlements");
    let token = c.token(&dev, &c.cfg.audience, true)?;
    let proof = c.proof(&dev, "GET", &url, &token)?;
    let h = [("authorization", format!("DPoP {token}")), ("dpop", proof)];
    let first = c.send("GET", &url, &h, None).await?;
    expect_status(&first, 200, None).map_err(|e| format!("valid call: {e}"))?;
    let again = c.send("GET", &url, &h, None).await?;
    expect_status(&again, 401, Some("auth_required")).map_err(|e| format!("Replay: {e}"))?;

    let unbound = c.token(&dev, &c.cfg.audience, false)?;
    let r = c
        .send(
            "GET",
            &url,
            &[("authorization", format!("Bearer {unbound}"))],
            None,
        )
        .await?;
    expect_status(&r, 401, None).map_err(|e| format!("unbound Bearer token: {e}"))?;

    let wrong_htu = c.proof(&dev, "GET", &c.me("/session"), &token)?;
    let r = c
        .send(
            "GET",
            &url,
            &[
                ("authorization", format!("DPoP {token}")),
                ("dpop", wrong_htu),
            ],
            None,
        )
        .await?;
    expect_status(&r, 401, None).map_err(|e| format!("wrong htu: {e}"))?;

    let thief = Device::for_sub(dev.sub.clone()).map_err(|e| e.to_string())?;
    let stolen = c.proof(&thief, "GET", &url, &token)?;
    let r = c
        .send(
            "GET",
            &url,
            &[("authorization", format!("DPoP {token}")), ("dpop", stolen)],
            None,
        )
        .await?;
    expect_status(&r, 401, None).map_err(|e| format!("foreign DPoP key: {e}"))?;
    Ok(Outcome::Pass)
}

/// Keys without entitlement → 403; chunk access grants likewise.
async fn keys_forbidden(c: &Client) -> Check {
    let dev = Device::random().map_err(|e| e.to_string())?;
    let r = c
        .me_call(
            &dev,
            "GET",
            &format!("/keys/{}", c.cfg.protected_item),
            None,
            None,
        )
        .await?;
    expect_status(&r, 403, Some("forbidden"))?;
    let r = c
        .me_call(
            &dev,
            "POST",
            "/chunk-grant",
            Some(json!({"item": c.cfg.protected_item, "seq": 1})),
            None,
        )
        .await?;
    if r.status != 404 && r.status != 405 {
        expect_status(&r, 403, None).map_err(|e| format!("chunk-grant: {e}"))?;
    }
    Ok(Outcome::Pass)
}

async fn create_order(c: &Client, dev: &Device, offer: &str) -> Result<Value, String> {
    let r = c
        .me_call(
            dev,
            "POST",
            "/orders",
            Some(json!({"lines": [{"offer": offer, "quantity": 1}], "country": "DE"})),
            Some(&crate::ids::random_id("idem-")),
        )
        .await?;
    if r.status != 200 && r.status != 201 {
        return Err(format!("create order: {}", r.describe()));
    }
    if !fsip_protocol::OrderCreateResponse::verify_digest_from_raw(&r.body).unwrap_or(false) {
        return Err("summary_digest does not match JCS(summary)".into());
    }
    r.json().ok_or_else(|| "response not JSON".into())
}

fn confirm_body(order: &Value, digest: Option<&str>) -> Value {
    let consents: Vec<Value> = order["consents"]
        .as_array()
        .map(|a| a.iter().map(|c| c["id"].clone()).collect())
        .unwrap_or_default();
    json!({
        "payment_option": order["payment_options"][0]["id"],
        "consents": consents,
        "summary_digest": digest.map_or_else(|| order["summary_digest"].clone(), |d| json!(d)),
    })
}

/// Confirmation twice with the same `Idempotency-Key` → same response.
async fn confirm_twice(c: &Client) -> Check {
    let Some(offer) = c
        .cfg
        .paid_offer
        .clone()
        .or_else(|| c.cfg.free_offer.clone())
    else {
        return Ok(Outcome::Skip("no offer given".into()));
    };
    let dev = Device::random().map_err(|e| e.to_string())?;
    let order = create_order(c, &dev, &offer).await?;
    let id = order["order_id"].as_str().ok_or("order_id missing")?;
    let body = confirm_body(&order, None);
    let key = crate::ids::random_id("idem-");
    let rel = format!("/orders/{id}/confirm");
    let a = c
        .me_call(&dev, "POST", &rel, Some(body.clone()), Some(&key))
        .await?;
    let b = c
        .me_call(&dev, "POST", &rel, Some(body), Some(&key))
        .await?;
    if a.status != 200 {
        return Err(format!("confirmation: {}", a.describe()));
    }
    if a.status != b.status || a.json() != b.json() {
        return Err(format!(
            "repetition returns a different response: {} / {}",
            a.describe(),
            b.describe()
        ));
    }
    Ok(Outcome::Pass)
}

/// Different `summary_digest` → 409 `price_changed`.
async fn price_changed(c: &Client) -> Check {
    let Some(offer) = c.cfg.paid_offer.clone() else {
        return Ok(Outcome::Skip("no paid offer given".into()));
    };
    let dev = Device::random().map_err(|e| e.to_string())?;
    let order = create_order(c, &dev, &offer).await?;
    let id = order["order_id"].as_str().ok_or("order_id missing")?;
    let wrong = Sha256Hash::of(b"different price").to_string();
    let r = c
        .me_call(
            &dev,
            "POST",
            &format!("/orders/{id}/confirm"),
            Some(confirm_body(&order, Some(&wrong))),
            Some(&crate::ids::random_id("idem-")),
        )
        .await?;
    expect_status(&r, 409, Some("price_changed"))?;
    Ok(Outcome::Pass)
}

/// Webhook with a wrong signature → rejected (4xx).
async fn webhook_signature(c: &Client) -> Check {
    let Some(path) = c.cfg.webhook_path.clone() else {
        return Ok(Outcome::Skip("no webhook path given".into()));
    };
    let body = json!({"id": "evt_conf", "type": "payment.succeeded", "payment_ref": "pay_conf"});
    for headers in [
        vec![],
        vec![("fsip-fake-signature", "t=1,v1=00".to_owned())],
        vec![("stripe-signature", "t=1,v1=00".to_owned())],
    ] {
        let r = c
            .send(
                "POST",
                &c.url(&path),
                &headers,
                Some(body.to_string().into_bytes()),
            )
            .await?;
        if !(400..500).contains(&r.status) || r.status == 404 {
            return Err(format!(
                "webhook without a valid signature not rejected: {}",
                r.describe()
            ));
        }
    }
    Ok(Outcome::Pass)
}

async fn trusted_root(c: &Client) -> Result<TrustedRoot, String> {
    let m = c
        .send("GET", &c.url("/.well-known/fsip.json"), &[], None)
        .await?;
    if m.status != 200 {
        return Err(format!("fsip.json: {}", m.describe()));
    }
    let env = fsip_protocol::Envelope::from_slice(&m.body).map_err(|e| e.to_string())?;
    let payload: Value = serde_json::from_slice(&env.payload_bytes().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let id: fsip_protocol::ServerId =
        serde_json::from_value(payload["id"].clone()).map_err(|e| format!("id: {e}"))?;
    let r1 = c.send("GET", &c.public("/root/1.json"), &[], None).await?;
    let mut root = TrustedRoot::bootstrap(&r1.body, &id).map_err(|e| format!("root/1: {e}"))?;
    for n in 2..1000 {
        let r = c
            .send("GET", &c.public(&format!("/root/{n}.json")), &[], None)
            .await?;
        if r.status == 404 || r.status == 403 {
            break;
        }
        root = root.update(&r.body).map_err(|e| format!("root/{n}: {e}"))?;
    }
    Ok(root)
}

async fn fetch_head(
    c: &Client,
    dev: &Device,
    root: &TrustedRoot,
    prev: Option<u64>,
) -> Result<EntitlementsHead, String> {
    let r = c.me_call(dev, "GET", "/entitlements", None, None).await?;
    if r.status != 200 {
        return Err(format!("entitlements: {}", r.describe()));
    }
    let binding = EntitlementBinding {
        server_id: root.server_id(),
        sub: Some(dev.sub.clone()),
        cnf: Some(Cnf {
            jkt: Some(dev.jkt.clone()),
            x5t_s256: None,
        }),
    };
    let head = verify_entitlements_head(root, &r.body, &binding, prev)
        .map_err(|e| format!("head not verifiable: {e}"))?;
    let items = c
        .me_call(
            dev,
            "GET",
            &format!("/entitlements/items/{}", head.items_hash.to_hex()),
            None,
            None,
        )
        .await?;
    if items.status != 200 || !head.items_hash.matches(&items.body) {
        return Err(format!(
            "list does not match items_hash: {}",
            items.describe()
        ));
    }
    Ok(head)
}

/// Head verifiable with `fsip-trust` (role, `aud`, `sub`, `cnf`), list hash-bound,
/// `revision` increases after a change.
async fn entitlements_head(c: &Client) -> Check {
    let root = trusted_root(c).await?;
    let dev = Device::random().map_err(|e| e.to_string())?;
    let h1 = fetch_head(c, &dev, &root, None).await?;
    // Another device of the same account must not accept the head as its own.
    let other = Device::for_sub(dev.sub.clone()).map_err(|e| e.to_string())?;
    let r = c
        .me_call(&other, "GET", "/entitlements", None, None)
        .await?;
    let foreign = EntitlementBinding {
        server_id: root.server_id(),
        sub: Some(dev.sub.clone()),
        cnf: Some(Cnf {
            jkt: Some(dev.jkt.clone()),
            x5t_s256: None,
        }),
    };
    if verify_entitlements_head(&root, &r.body, &foreign, None).is_ok() {
        return Err("head is not bound to the DPoP key (cnf)".into());
    }
    let Some(offer) = c.cfg.free_offer.clone() else {
        let h2 = fetch_head(c, &dev, &root, Some(h1.revision)).await?;
        return Ok(if h2.revision >= h1.revision {
            Outcome::Skip("no free offer: only non-decrease checked".into())
        } else {
            Outcome::Fail("revision decreased".into())
        });
    };
    let order = create_order(c, &dev, &offer).await?;
    let id = order["order_id"].as_str().ok_or("order_id missing")?;
    let r = c
        .me_call(
            &dev,
            "POST",
            &format!("/orders/{id}/confirm"),
            Some(confirm_body(&order, None)),
            Some(&crate::ids::random_id("idem-")),
        )
        .await?;
    if r.status != 200 {
        return Err(format!("free order: {}", r.describe()));
    }
    let h2 = fetch_head(c, &dev, &root, Some(h1.revision)).await?;
    if h2.revision <= h1.revision {
        return Err(format!(
            "revision did not increase ({} → {})",
            h1.revision, h2.revision
        ));
    }
    Ok(Outcome::Pass)
}

/// `GET {pub}/events` delivers a keep-alive (comment line) in time.
async fn sse_heartbeat(c: &Client) -> Check {
    let Some(limit) = c.cfg.sse_timeout_secs else {
        return Ok(Outcome::Skip("SSE check disabled".into()));
    };
    let http = reqwest::Client::new();
    let mut resp = http
        .get(c.public("/events"))
        .header("accept", "text/event-stream")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() != 200 {
        return Err(format!("events: HTTP {}", resp.status()));
    }
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !ct.starts_with("text/event-stream") {
        return Err(format!("Content-Type {ct}"));
    }
    let start = Instant::now();
    let deadline = Duration::from_secs(limit);
    let mut buf = String::new();
    while start.elapsed() < deadline {
        let left = deadline.saturating_sub(start.elapsed());
        match tokio::time::timeout(left, resp.chunk()).await {
            Ok(Ok(Some(bytes))) => {
                buf.push_str(&String::from_utf8_lossy(&bytes));
                if buf.lines().any(|l| l.starts_with(':')) {
                    return Ok(Outcome::Pass);
                }
            }
            Ok(Ok(None)) => return Err("stream ended early".into()),
            Ok(Err(e)) => return Err(e.to_string()),
            Err(_) => break,
        }
    }
    Err(format!("no keep-alive within {limit} s"))
}

/// Runs all checks.
pub async fn run(c: &Client) -> Vec<CheckResult> {
    let mut out = Vec::new();
    macro_rules! check {
        ($name:literal, $f:expr) => {
            out.push(CheckResult {
                name: $name,
                outcome: match $f.await {
                    Ok(o) => o,
                    Err(e) => Outcome::Fail(e),
                },
            });
        };
    }
    check!("no token → 401", no_token(c));
    check!("wrong aud → 401", wrong_audience(c));
    check!("DPoP-Replay → 401", dpop_replay(c));
    check!("keys without entitlement → 403", keys_forbidden(c));
    check!("confirmation twice → same response", confirm_twice(c));
    check!("price changed → 409", price_changed(c));
    check!(
        "webhook with a wrong signature → rejected",
        webhook_signature(c)
    );
    check!(
        "entitlements head verifiable, revision monotonic",
        entitlements_head(c)
    );
    check!("SSE delivers keep-alives", sse_heartbeat(c));
    out
}
