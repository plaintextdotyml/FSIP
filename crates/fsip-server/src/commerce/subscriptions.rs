//! Subscriptions (change 2027-01-I, 4.4): a subscription is a fulfilled order with a
//! subscription offer; its ID is the order ID. Cancelling ends renewal at the end
//! of the current period (`period_end`) or immediately (`immediate`, extraordinary).
//! The response is an acknowledgment of receipt with a timestamp; the operator sends
//! the same confirmation by e-mail (the reference server only logs it).

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::Response;
use fsip_protocol::orders::{
    CancelMethod, CancelReceipt, CancelRequest, NextCharge, SubscriptionInfo, SubscriptionList,
};
use fsip_protocol::{OrderStatus, UtcTime};

use crate::auth::Authenticated;
use crate::context::{Ctx, FsipContext};
use crate::error::{ApiError, ApiResult};
use crate::idempotency::{self, Reply};
use crate::store::{OfferRecord, OrderRecord};

/// Length of a period in seconds (ISO 8601: `PnD`, `PnW`, `PnM`, `PnY`; a month
/// simplified to 30 days, a year to 365 days).
pub fn period_seconds(p: &str) -> Option<i64> {
    let body = p.strip_prefix('P')?;
    let (num, unit) = body.split_at(body.len().checked_sub(1)?);
    let n: i64 = num.parse().ok().filter(|n| *n > 0)?;
    let days = match unit {
        "D" => 1,
        "W" => 7,
        "M" => 30,
        "Y" => 365,
        _ => return None,
    };
    n.checked_mul(days * 86_400)
}

fn sub_offer(ctx: &FsipContext, o: &OrderRecord) -> Option<OfferRecord> {
    if o.status != OrderStatus::Fulfilled {
        return None;
    }
    o.lines.iter().find_map(|l| {
        ctx.stores
            .offers
            .get(&l.offer)
            .ok()
            .flatten()
            .filter(|r| r.offer.subscription.is_some())
    })
}

/// End of the current period from the start.
fn period_end(o: &OrderRecord, offer: &OfferRecord, now: i64) -> UtcTime {
    let len = offer
        .offer
        .subscription
        .as_ref()
        .and_then(|s| period_seconds(&s.period))
        .unwrap_or(30 * 86_400);
    let start = o.created_at.unix();
    let n = ((now - start).max(0) / len) + 1;
    o.created_at.plus_seconds(n * len)
}

fn view(ctx: &FsipContext, o: &OrderRecord, offer: &OfferRecord) -> SubscriptionInfo {
    let now = ctx.now();
    let end = o
        .subscription_effective_at
        .unwrap_or_else(|| period_end(o, offer, now));
    let status = match o.subscription_effective_at {
        Some(e) if e.unix() <= now => "ended",
        _ if o.subscription_canceled_at.is_some() => "canceled",
        _ => "active",
    };
    SubscriptionInfo {
        id: o.order_id.clone(),
        offer: offer.offer.id.clone(),
        name: offer.offer.name.clone(),
        status: status.to_owned(),
        current_period_end: Some(end),
        next_charge: (status == "active").then(|| NextCharge {
            amount: o.summary.totals.gross.clone(),
            currency: o.summary.currency.clone(),
            at: end,
        }),
        cancel: Some(
            offer
                .offer
                .subscription
                .as_ref()
                .and_then(|s| s.cancel.clone())
                .unwrap_or(CancelMethod {
                    method: "in_client".into(),
                    url: None,
                }),
        ),
        canceled_at: o.subscription_canceled_at,
        effective_at: o.subscription_effective_at,
    }
}

/// `GET {me}/subscriptions`.
pub async fn list(State(ctx): State<Ctx>, who: Authenticated) -> ApiResult<Json<SubscriptionList>> {
    let subscriptions = ctx
        .stores
        .orders
        .list(&who.sub)?
        .iter()
        .filter_map(|o| sub_offer(&ctx, o).map(|r| view(&ctx, o, &r)))
        .collect();
    Ok(Json(SubscriptionList { subscriptions }))
}

/// Text of the cancellation confirmation.
pub fn cancel_confirmation(id: &str, received: &UtcTime, effective: &UtcTime) -> String {
    let d = |t: &UtcTime| {
        t.to_string()
            .replace('T', " ")
            .trim_end_matches('Z')
            .to_owned()
    };
    format!(
        "Cancellation of subscription {id} received on {} (UTC), effective {} (UTC).\nKündigung des Abos {id} eingegangen am {} (UTC), wirksam zum {} (UTC).",
        d(received),
        d(effective),
        d(received),
        d(effective)
    )
}

fn cancel_inner(
    ctx: &FsipContext,
    sub: &str,
    id: &str,
    req: &CancelRequest,
) -> ApiResult<CancelReceipt> {
    let mut o = ctx
        .stores
        .orders
        .get(id)?
        .filter(|o| o.sub == sub)
        .ok_or(ApiError::NotFound)?;
    let offer = sub_offer(ctx, &o).ok_or(ApiError::NotFound)?;
    let immediate = match req.effective.as_deref() {
        None | Some("period_end") => false,
        Some("immediate") => {
            if req.reason.as_deref().is_none_or(|r| r.trim().is_empty()) {
                return Err(ApiError::InvalidRequest(
                    "immediate cancellation needs a reason".into(),
                ));
            }
            true
        }
        Some(_) => return Err(ApiError::InvalidRequest("effective".into())),
    };
    let now = ctx.now_utc();
    if o.subscription_canceled_at.is_none() {
        let prev = o.status.clone();
        o.subscription_canceled_at = Some(now);
        o.subscription_effective_at = Some(if immediate {
            now
        } else {
            period_end(&o, &offer, now.unix())
        });
        o.updated_at = now;
        if !ctx.stores.orders.update(&o, &prev)? {
            return Err(ApiError::internal("concurrent modification"));
        }
        tracing::info!(subscription = %o.order_id, "cancellation received; send the confirmation to the customer");
    }
    let received = o.subscription_canceled_at.unwrap_or(now);
    let effective = o.subscription_effective_at.unwrap_or(now);
    Ok(CancelReceipt {
        id: o.order_id.clone(),
        status: view(ctx, &o, &offer).status,
        received_at: received,
        effective_at: effective,
        confirmation: cancel_confirmation(&o.order_id, &received, &effective),
    })
}

/// `POST {me}/subscriptions/{id}/cancel`.
pub async fn cancel(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let scope = format!("subcancel:{}:{id}", who.sub);
    idempotency::run(
        ctx.stores.idempotency.as_ref(),
        &scope,
        &parts.headers,
        &body,
        ctx.now(),
        || async {
            let req: CancelRequest = if body.iter().all(u8::is_ascii_whitespace) {
                CancelRequest::default()
            } else {
                serde_json::from_slice(&body)
                    .map_err(|e| ApiError::InvalidRequest(e.to_string()))?
            };
            Reply::json(StatusCode::OK, &cancel_inner(&ctx, &who.sub, &id, &req)?)
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::period_seconds;

    #[test]
    fn periods() {
        assert_eq!(period_seconds("P1M"), Some(30 * 86_400));
        assert_eq!(period_seconds("P2W"), Some(14 * 86_400));
        assert_eq!(period_seconds("P1Y"), Some(365 * 86_400));
        assert_eq!(period_seconds("P0D"), None);
        assert_eq!(period_seconds("1M"), None);
    }
}
