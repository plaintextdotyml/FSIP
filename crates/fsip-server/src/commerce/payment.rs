//! Payment provider as a trait (spec §1: never the client) and a fake implementation
//! with a local payment page and an HMAC-signed webhook (server guide §2.5).

use axum::http::HeaderMap;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::store::OrderRecord;

/// Errors of the payment provider.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PaymentError {
    /// Signature missing or wrong.
    #[error("webhook signature invalid")]
    BadSignature,
    /// Timestamp too old or in the future.
    #[error("webhook timestamp outside the window")]
    Stale,
    /// Malformed content.
    #[error("webhook content malformed: {0}")]
    Malformed(String),
    /// Provider unreachable.
    #[error("payment service: {0}")]
    Provider(String),
}

/// A created payment session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentSession {
    /// Reference at the provider (links webhook and order).
    pub payment_ref: String,
    /// Payment page for the system browser.
    pub url: String,
}

/// Result of a verified notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaymentOutcome {
    /// Paid.
    Succeeded,
    /// Failed.
    Failed,
    /// Refunded.
    Refunded,
}

/// Verified notification from the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentEvent {
    /// Event ID (for idempotency).
    pub event_id: String,
    /// Payment reference.
    pub payment_ref: String,
    /// Result.
    pub outcome: PaymentOutcome,
}

/// Integration of a payment provider.
pub trait PaymentProvider: Send + Sync {
    /// Creates a payment session. `return_to` is a checked loopback address.
    fn create_session(
        &self,
        order: &OrderRecord,
        return_to: Option<&str>,
    ) -> Result<PaymentSession, PaymentError>;
    /// Payment page of an existing session (for repeated confirmations).
    fn session_url(&self, payment_ref: &str) -> Option<String>;
    /// Host of the payment pages (display only in `payment_options`).
    fn host(&self) -> Option<String>;
    /// Checks the signature and content of a webhook notification. Without a valid signature
    /// it MUST be discarded.
    fn verify_webhook(
        &self,
        headers: &HeaderMap,
        body: &[u8],
        now: i64,
    ) -> Result<PaymentEvent, PaymentError>;
}

/// No payment provider: free orders only.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoPayments;

impl PaymentProvider for NoPayments {
    fn create_session(
        &self,
        _: &OrderRecord,
        _: Option<&str>,
    ) -> Result<PaymentSession, PaymentError> {
        Err(PaymentError::Provider(
            "no payment service configured".into(),
        ))
    }
    fn session_url(&self, _: &str) -> Option<String> {
        None
    }
    fn host(&self) -> Option<String> {
        None
    }
    fn verify_webhook(
        &self,
        _: &HeaderMap,
        _: &[u8],
        _: i64,
    ) -> Result<PaymentEvent, PaymentError> {
        Err(PaymentError::BadSignature)
    }
}

/// Header of the fake signature: `t=<unix>,v1=<hex(HMAC-SHA256(secret, "<t>.<body>"))>`.
pub const FAKE_SIGNATURE_HEADER: &str = "fsip-fake-signature";
/// Allowed deviation of the timestamp.
pub const WEBHOOK_TOLERANCE: i64 = 300;

/// Fake provider: payment page at `{public_url}/fake-pay/{ref}`.
pub struct FakePayments {
    public_url: String,
    secret: zeroize::Zeroizing<Vec<u8>>,
    return_to: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl std::fmt::Debug for FakePayments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakePayments")
            .field("public_url", &self.public_url)
            .finish_non_exhaustive()
    }
}

/// Signs a webhook body (fake provider and tests).
pub fn sign_webhook(secret: &[u8], t: i64, body: &[u8]) -> String {
    let mut mac = match Hmac::<Sha256>::new_from_slice(secret) {
        Ok(m) => m,
        Err(_) => return String::new(),
    };
    mac.update(t.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("t={t},v1={}", hex::encode(mac.finalize().into_bytes()))
}

impl FakePayments {
    /// New fake with a webhook secret.
    pub fn new(public_url: &str, secret: Vec<u8>) -> Self {
        Self {
            public_url: public_url.trim_end_matches('/').to_owned(),
            secret: zeroize::Zeroizing::new(secret),
            return_to: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// Webhook secret (for the fake payment page, which notifies itself).
    pub fn secret(&self) -> &[u8] {
        &self.secret
    }

    /// Stored redirect of a session.
    pub fn return_to(&self, payment_ref: &str) -> Option<String> {
        self.return_to.lock().ok()?.get(payment_ref).cloned()
    }
}

impl PaymentProvider for FakePayments {
    fn create_session(
        &self,
        _order: &OrderRecord,
        return_to: Option<&str>,
    ) -> Result<PaymentSession, PaymentError> {
        let payment_ref = crate::ids::random_id("pay_");
        if let (Some(r), Ok(mut m)) = (return_to, self.return_to.lock()) {
            m.insert(payment_ref.clone(), r.to_owned());
        }
        Ok(PaymentSession {
            url: self.session_url(&payment_ref).unwrap_or_default(),
            payment_ref,
        })
    }

    fn session_url(&self, payment_ref: &str) -> Option<String> {
        Some(format!("{}/fake-pay/{payment_ref}", self.public_url))
    }

    fn host(&self) -> Option<String> {
        url::Url::parse(&self.public_url)
            .ok()?
            .host_str()
            .map(str::to_owned)
    }

    fn verify_webhook(
        &self,
        headers: &HeaderMap,
        body: &[u8],
        now: i64,
    ) -> Result<PaymentEvent, PaymentError> {
        let sig = headers
            .get(FAKE_SIGNATURE_HEADER)
            .and_then(|v| v.to_str().ok())
            .ok_or(PaymentError::BadSignature)?;
        let mut t = None;
        let mut v1 = None;
        for part in sig.split(',') {
            match part.trim().split_once('=') {
                Some(("t", x)) => t = x.parse::<i64>().ok(),
                Some(("v1", x)) => v1 = hex::decode(x).ok(),
                _ => {}
            }
        }
        let (t, v1) = t.zip(v1).ok_or(PaymentError::BadSignature)?;
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.secret).map_err(|_| PaymentError::BadSignature)?;
        mac.update(t.to_string().as_bytes());
        mac.update(b".");
        mac.update(body);
        // Constant-time comparison.
        mac.verify_slice(&v1)
            .map_err(|_| PaymentError::BadSignature)?;
        if (now - t).abs() > WEBHOOK_TOLERANCE {
            return Err(PaymentError::Stale);
        }
        let v: serde_json::Value =
            serde_json::from_slice(body).map_err(|e| PaymentError::Malformed(e.to_string()))?;
        let field = |k: &str| {
            v.get(k)
                .and_then(|x| x.as_str())
                .map(str::to_owned)
                .ok_or_else(|| PaymentError::Malformed(k.to_owned()))
        };
        let outcome = match field("type")?.as_str() {
            "payment.succeeded" => PaymentOutcome::Succeeded,
            "payment.failed" => PaymentOutcome::Failed,
            "payment.refunded" => PaymentOutcome::Refunded,
            other => return Err(PaymentError::Malformed(format!("type {other}"))),
        };
        Ok(PaymentEvent {
            event_id: field("id")?,
            payment_ref: field("payment_ref")?,
            outcome,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn signature_check() {
        let p = FakePayments::new("http://x", b"secret".to_vec());
        let body = br#"{"id":"e1","type":"payment.succeeded","payment_ref":"pay_1"}"#;
        let mut h = HeaderMap::new();
        h.insert(
            FAKE_SIGNATURE_HEADER,
            HeaderValue::from_str(&sign_webhook(b"secret", 100, body)).unwrap(),
        );
        assert_eq!(
            p.verify_webhook(&h, body, 100).unwrap().payment_ref,
            "pay_1"
        );
        assert_eq!(p.verify_webhook(&h, body, 1000), Err(PaymentError::Stale));
        h.insert(
            FAKE_SIGNATURE_HEADER,
            HeaderValue::from_str(&sign_webhook(b"wrong", 100, body)).unwrap(),
        );
        assert_eq!(
            p.verify_webhook(&h, body, 100),
            Err(PaymentError::BadSignature)
        );
        assert_eq!(
            p.verify_webhook(&HeaderMap::new(), body, 100),
            Err(PaymentError::BadSignature)
        );
    }
}
