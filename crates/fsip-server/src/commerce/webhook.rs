//! Notifications from the payment provider: only with a verified signature, idempotent (server guide §2.5).

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::request::Parts;
use fsip_protocol::OrderStatus;
use serde::Serialize;

use super::orders::{fulfill, notify};
use super::payment::{PaymentError, PaymentEvent, PaymentOutcome};
use crate::context::{Ctx, FsipContext};
use crate::error::{ApiError, ApiResult};
use crate::ratelimit::{Scope, client_ip};

/// Acknowledgment to the provider.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct WebhookAck {
    /// Processed (or processed earlier).
    pub received: bool,
}

/// Applies a verified notification. Repeated events change nothing.
pub fn apply_event(ctx: &FsipContext, ev: &PaymentEvent) -> ApiResult<()> {
    let mut o = ctx
        .stores
        .orders
        .by_payment_ref(&ev.payment_ref)?
        .ok_or(ApiError::NotFound)?;
    if o.payment_events.contains(&ev.event_id) {
        return Ok(());
    }
    let prev = o.status.clone();
    o.payment_events.push(ev.event_id.clone());
    match (&ev.outcome, &o.status) {
        (PaymentOutcome::Succeeded, OrderStatus::PendingPayment | OrderStatus::Created) => {
            fulfill(ctx, &mut o)?;
        }
        (PaymentOutcome::Failed, OrderStatus::PendingPayment) => {
            o.status = OrderStatus::Failed;
        }
        (PaymentOutcome::Refunded, OrderStatus::Paid | OrderStatus::Fulfilled) => {
            o.status = OrderStatus::Refunded;
            for l in &o.lines {
                let Some(rec) = ctx.stores.offers.get(&l.offer)? else {
                    continue;
                };
                let mut items: Vec<fsip_protocol::ItemId> =
                    rec.offer.item.clone().into_iter().collect();
                items.extend(rec.bundle.iter().cloned());
                for item in items {
                    crate::entitlements::end(
                        ctx,
                        &o.sub,
                        &item,
                        fsip_protocol::EndedReason::Refunded,
                    )?;
                }
            }
        }
        // Other transitions (e.g. payment after expiry) are only logged.
        _ => {
            tracing::warn!(order = %o.order_id, status = %prev.as_str(), "payment event without a transition")
        }
    }
    o.updated_at = ctx.now_utc();
    if !ctx.stores.orders.update(&o, &prev)? {
        return Err(ApiError::internal("concurrent modification"));
    }
    if o.status != prev {
        notify(ctx, &o);
    }
    Ok(())
}

/// Checks and processes a notification.
pub fn process(ctx: &FsipContext, headers: &HeaderMap, body: &[u8]) -> ApiResult<()> {
    let ev = ctx
        .payments
        .verify_webhook(headers, body, ctx.now())
        .map_err(|e| match e {
            PaymentError::Provider(m) => ApiError::Internal(m),
            other => {
                tracing::warn!(reason = %other, "webhook discarded");
                ApiError::Unauthorized(other.to_string())
            }
        })?;
    apply_event(ctx, &ev)
}

/// `POST /webhooks/payment` (path configurable).
pub async fn post_webhook(
    State(ctx): State<Ctx>,
    parts: Parts,
    body: Bytes,
) -> ApiResult<Json<WebhookAck>> {
    let ip = client_ip(&parts, &ctx.settings.trusted_proxies);
    ctx.limiter
        .check(Scope::Webhook, &format!("ip:{ip}"), ctx.now_ms())?;
    process(&ctx, &parts.headers, &body)?;
    Ok(Json(WebhookAck { received: true }))
}
