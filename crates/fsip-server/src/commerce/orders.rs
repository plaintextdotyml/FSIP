//! Orders (spec §8): create, confirm, view, withdraw.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use fsip_protocol::orders::{
    Consent, OrderConfirmRequest, OrderConfirmResponse, OrderCreateRequest, OrderCreateResponse,
    PaymentOption, PreContract, WithdrawReceipt,
};
use fsip_protocol::{
    ConfirmAction, ConfirmLabel, Entitlement, EntitlementSource, EventData, EventName, Grant,
    ItemId, LocalizedText, Order, OrderStatus, PaymentOptionType,
};
use serde::Serialize;

use super::pricing;
use crate::auth::Authenticated;
use crate::context::{Ctx, FsipContext};
use crate::error::{ApiError, ApiResult};
use crate::idempotency::{self, Reply};
use crate::ratelimit::{Scope, client_ip};
use crate::store::{OfferRecord, OrderRecord};

const MAX_LINES: usize = 50;
const MAX_QUANTITY: u32 = 100;
/// Payment method ID of the provider.
pub const OPTION_PSP: &str = "psp";
/// Payment method ID for free orders.
pub const OPTION_FREE: &str = "free";
/// Consent to an early start (digital content).
pub const CONSENT_WAIVER: &str = "withdrawal_waiver";
/// Consent to automatic renewal (subscriptions).
pub const CONSENT_RENEWAL: &str = "auto_renewal";
/// California license notice (§ 17500.6).
pub const CONSENT_LICENSE: &str = "license_not_ownership";

fn load_offers(ctx: &FsipContext, req: &OrderCreateRequest) -> ApiResult<Vec<OfferRecord>> {
    if req.lines.is_empty() || req.lines.len() > MAX_LINES {
        return Err(ApiError::InvalidRequest("lines".into()));
    }
    req.lines
        .iter()
        .map(|l| {
            if l.quantity == 0 || l.quantity > MAX_QUANTITY {
                return Err(ApiError::InvalidRequest("quantity".into()));
            }
            ctx.stores
                .offers
                .get(&l.offer)?
                .ok_or_else(|| ApiError::InvalidRequest(format!("unknown offer {}", l.offer)))
        })
        .collect()
}

fn already_owns(ctx: &FsipContext, sub: &str, offers: &[OfferRecord]) -> ApiResult<bool> {
    let set = ctx.stores.entitlements.get(sub)?;
    let now = ctx.now_utc();
    Ok(offers.iter().any(|o| {
        o.offer.subscription.is_none()
            && o.offer.item.as_ref().is_some_and(|item| {
                set.items
                    .iter()
                    .any(|e| &e.item == item && e.is_valid_at(now) && e.has(&Grant::Download))
            })
    }))
}

fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url).ok()?.host_str().map(str::to_owned)
}

/// Country and subdivision of the request, checked (two uppercase letters, ISO 3166-2).
fn buyer_location(req: &OrderCreateRequest) -> ApiResult<(Option<String>, Option<String>)> {
    let country = req
        .country
        .as_deref()
        .map(|c| c.trim().to_ascii_uppercase())
        .filter(|c| !c.is_empty());
    if country
        .as_deref()
        .is_some_and(|c| !fsip_protocol::markets::is_country(c))
    {
        return Err(ApiError::InvalidRequest("country".into()));
    }
    let region = req
        .region
        .as_deref()
        .map(|r| r.trim().to_ascii_uppercase())
        .filter(|r| !r.is_empty());
    if let Some(r) = &region {
        let ok = r.split_once('-').is_some_and(|(c, s)| {
            fsip_protocol::markets::is_country(c)
                && (1..=3).contains(&s.len())
                && s.bytes().all(|b| b.is_ascii_alphanumeric())
                && country.as_deref().is_none_or(|x| x == c)
        });
        if !ok {
            return Err(ApiError::InvalidRequest("region".into()));
        }
    }
    let country = country.or_else(|| {
        region
            .as_deref()
            .and_then(|r| r.split('-').next())
            .map(str::to_owned)
    });
    Ok((country, region))
}

/// Markets (spec §8, change 2027-01-F/-I): only against the known billing country, no
/// IP geolocation. Checks the offer's `markets` and `markets_exclude`, the store's
/// block list, high-risk countries without an unlock and the market rules.
fn check_markets(ctx: &FsipContext, country: &str, offers: &[OfferRecord]) -> ApiResult<()> {
    let policy = ctx.markets.get();
    for o in offers {
        if !fsip_protocol::markets::includes(o.offer.markets.as_deref(), Some(country))
            || fsip_protocol::markets::excluded(o.offer.markets_exclude.as_deref(), Some(country))
        {
            return Err(ApiError::RegionBlocked);
        }
        let free = pricing::parse_scaled(
            &o.offer.price.amount,
            pricing::currency_scale(&o.offer.price.currency),
        )? == 0;
        let id = o
            .offer
            .item
            .as_ref()
            .map_or(o.offer.id.as_str(), |i| i.as_str());
        let facts = fsip_protocol::markets::ItemFacts {
            id,
            kind: o.item_kind.as_deref(),
            edition: o.edition.as_deref(),
            free,
        };
        match policy.verdict(country, &facts) {
            fsip_protocol::markets::MarketVerdict::Available => {}
            _ => return Err(ApiError::RegionBlocked),
        }
    }
    Ok(())
}

fn text2(de: &str, en: &str) -> LocalizedText {
    serde_json::from_value(serde_json::json!({"de": de, "en": en}))
        .unwrap_or_else(|_| LocalizedText::from(en))
}

/// Required consents per offer and buyer country (4.3 item 2): each with a kind.
fn consents_for(
    offers: &[OfferRecord],
    free: bool,
    country: Option<&str>,
    region: Option<&str>,
) -> Vec<Consent> {
    let mut out = Vec::new();
    if free {
        return out;
    }
    let subscription = offers.iter().any(|o| o.offer.subscription.is_some());
    // Right of withdrawal for distance contracts (EU, United Kingdom; country unknown: assume
    // it to be safe); only there ask for consent to its expiry.
    let withdrawal_right = country.is_none_or(|c| {
        c.eq_ignore_ascii_case("GB")
            || fsip_protocol::markets::EU.contains(&c.to_ascii_uppercase().as_str())
    });
    if !subscription && withdrawal_right {
        out.push(Consent {
            id: CONSENT_WAIVER.into(),
            text: text2(
                "I expressly agree that the provision begins before the end of the withdrawal period. I understand that I thereby lose my right of withdrawal.",
                "I expressly agree that delivery starts before the withdrawal period ends, and I understand that I lose my right of withdrawal.",
            ),
            blocks: None,
            required: Some(true),
            consent_type: Some("digital_withdrawal_waiver".into()),
        });
    }
    if subscription {
        out.push(Consent {
            id: CONSENT_RENEWAL.into(),
            text: text2(
                "I understand that the subscription renews automatically until I cancel.",
                "I understand that the subscription renews automatically until I cancel.",
            ),
            blocks: None,
            required: Some(true),
            consent_type: Some("auto_renewal_terms".into()),
        });
    }
    // California (§ 17500.6): revocable digital good, not a subscription.
    let revocable = offers
        .iter()
        .any(|o| o.offer.subscription.is_none() && o.offer.perpetual != Some(true));
    if region.is_some_and(|r| r.eq_ignore_ascii_case("US-CA")) && revocable {
        out.push(Consent {
            id: CONSENT_LICENSE.into(),
            text: LocalizedText::from(
                "You are purchasing a license to access this digital item, not ownership. The license is subject to the linked terms and may be revoked.",
            ),
            blocks: None,
            required: Some(true),
            consent_type: Some("license_not_ownership".into()),
        });
    }
    out
}

/// Mandatory details before the button (4.3 item 4) from the offers.
fn pre_contract_for(offers: &[OfferRecord]) -> Option<Vec<PreContract>> {
    let mut out = Vec::new();
    if let Some(s) = offers.iter().find_map(|o| o.offer.subscription.as_ref()) {
        let period = s.period.as_str();
        out.push(PreContract {
            topic: "duration_and_termination".into(),
            text: text2(
                &format!("Renews automatically every {period} until you cancel. Cancel any time to the end of the period."),
                &format!("Renews automatically every {period} until you cancel. Cancel any time, effective at the end of the period."),
            ),
        });
    }
    out.push(PreContract {
        topic: "delivery".into(),
        text: text2(
            "Provided immediately after payment is received.",
            "Available right after payment.",
        ),
    });
    Some(out)
}

fn new_order(ctx: &FsipContext, sub: &str, req: &OrderCreateRequest) -> ApiResult<OrderRecord> {
    let offers = load_offers(ctx, req)?;
    let (country, region) = buyer_location(req)?;
    if let Some(country) = country.as_deref() {
        check_markets(ctx, country, &offers)?;
    }
    if already_owns(ctx, sub, &offers)? {
        return Err(ApiError::AlreadyOwned);
    }
    let summary =
        pricing::build_summary_for(&req.lines, &offers, country.as_deref(), region.as_deref())?;
    let free = pricing::gross_minor(&summary)? == 0;
    let subscription = offers.iter().any(|o| o.offer.subscription.is_some());
    let (payment_options, confirm_label) = if free {
        (
            vec![PaymentOption {
                id: OPTION_FREE.into(),
                option_type: PaymentOptionType::Free,
                label: None,
                host: None,
                cost_center: None,
                po_number: None,
            }],
            ConfirmLabel::GetFree,
        )
    } else {
        let host = ctx.payments.host();
        (
            vec![PaymentOption {
                id: OPTION_PSP.into(),
                option_type: PaymentOptionType::HostedUrl,
                label: None,
                host,
                cost_center: None,
                po_number: None,
            }],
            if subscription {
                ConfirmLabel::SubscribeWithObligationToPay
            } else {
                ConfirmLabel::OrderWithObligationToPay
            },
        )
    };
    let consents = consents_for(&offers, free, country.as_deref(), region.as_deref());
    let now = ctx.now_utc();
    Ok(OrderRecord {
        order_id: crate::ids::random_id("ord_"),
        sub: sub.to_owned(),
        status: OrderStatus::Created,
        lines: req.lines.clone(),
        summary_digest: pricing::digest(&summary)?,
        summary,
        consents,
        payment_options,
        confirm_label,
        created_at: now,
        updated_at: now,
        expires_at: now.plus_seconds(ctx.settings.order_ttl),
        withdrawable_until: None,
        payment_ref: None,
        withdrawn_at: None,
        subscription_canceled_at: None,
        payment_events: Vec::new(),
        country,
        region,
        accepted_consents: Vec::new(),
        subscription_effective_at: None,
    })
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> ApiResult<T> {
    serde_json::from_slice(body).map_err(|e| ApiError::InvalidRequest(e.to_string()))
}

/// `POST {me}/orders`.
pub async fn create(
    State(ctx): State<Ctx>,
    who: Authenticated,
    parts: Parts,
    body: Bytes,
) -> Response {
    let ip = client_ip(&parts, &ctx.settings.trusted_proxies);
    if let Err(e) = ctx
        .limiter
        .check_account_and_ip(Scope::Orders, &who.sub, &ip, ctx.now_ms())
    {
        return e.into_response();
    }
    let scope = format!("orders:{}", who.sub);
    idempotency::run(
        ctx.stores.idempotency.as_ref(),
        &scope,
        &parts.headers,
        &body,
        ctx.now(),
        || async {
            let req: OrderCreateRequest = parse(&body)?;
            let o = new_order(&ctx, &who.sub, &req)?;
            ctx.stores.orders.insert(&o)?;
            Reply::json(
                StatusCode::CREATED,
                &OrderCreateResponse {
                    order_id: o.order_id.clone(),
                    summary: o.summary.clone(),
                    consents: o.consents.clone(),
                    payment_options: o.payment_options.clone(),
                    confirm_label: o.confirm_label.clone(),
                    expires_at: o.expires_at,
                    summary_digest: o.summary_digest,
                    pre_contract: load_offers(
                        &ctx,
                        &OrderCreateRequest {
                            lines: o.lines.clone(),
                            country: None,
                            region: None,
                            postal_code: None,
                        },
                    )
                    .ok()
                    .and_then(|offers| pre_contract_for(&offers)),
                },
            )
        },
    )
    .await
}

/// Loads one's own order; foreign ones count as unknown.
fn own_order(ctx: &FsipContext, sub: &str, id: &str) -> ApiResult<OrderRecord> {
    ctx.stores
        .orders
        .get(id)?
        .filter(|o| o.sub == sub)
        .ok_or(ApiError::NotFound)
}

/// Redirect only to the client's loopback addresses, without secrets in the fragment.
fn check_return_to(r: &str) -> ApiResult<()> {
    let u = url::Url::parse(r).map_err(|_| ApiError::InvalidRequest("return_to".into()))?;
    let loopback = matches!(u.host(), Some(url::Host::Ipv4(ip)) if ip.is_loopback())
        || matches!(u.host(), Some(url::Host::Ipv6(ip)) if ip.is_loopback());
    if u.scheme() != "http" || !loopback || u.port().is_none() || !u.username().is_empty() {
        return Err(ApiError::InvalidRequest(
            "return_to must be http://127.0.0.1:<port>/… or http://[::1]:<port>/…".into(),
        ));
    }
    Ok(())
}

/// Asks the provider for the status of an open payment (for a repeated confirmation).
fn response_for_state(ctx: &FsipContext, o: &OrderRecord) -> OrderConfirmResponse {
    let url = match o.status {
        OrderStatus::PendingPayment => o
            .payment_ref
            .as_deref()
            .and_then(|r| ctx.payments.session_url(r)),
        _ => None,
    };
    OrderConfirmResponse {
        order_id: Some(o.order_id.clone()),
        status: Some(o.status.clone()),
        action: if url.is_some() {
            ConfirmAction::HostedUrl
        } else {
            ConfirmAction::None
        },
        host: url.as_deref().and_then(host_of),
        url,
    }
}

/// Unlocks a paid or free order (grant entitlements, notify).
pub fn fulfill(ctx: &FsipContext, o: &mut OrderRecord) -> ApiResult<()> {
    for l in &o.lines {
        let Some(rec) = ctx.stores.offers.get(&l.offer)? else {
            continue;
        };
        let Some(item) = rec.offer.item.clone() else {
            continue;
        };
        let grants = if rec.grants.is_empty() {
            vec![Grant::Download]
        } else {
            rec.grants.clone()
        };
        let source = if rec.offer.subscription.is_some() {
            EntitlementSource::Subscription
        } else if pricing::gross_minor(&o.summary)? == 0 {
            EntitlementSource::Free
        } else {
            EntitlementSource::Purchase
        };
        // Bundle: the same entitlement for every contained item (library, updates and
        // revocation work per item).
        let mut items = vec![ItemId::new(item.as_str())];
        items.extend(rec.bundle.iter().cloned());
        for it in items {
            crate::entitlements::grant(
                ctx,
                &o.sub,
                Entitlement {
                    item: it,
                    grant: grants.clone(),
                    source: source.clone(),
                    channels: None,
                    valid_until: None,
                    on_revoke: None,
                    seat: None,
                    state: None,
                    ended_reason: None,
                    ended_at: None,
                },
            )?;
        }
    }
    let now = ctx.now_utc();
    o.status = OrderStatus::Fulfilled;
    o.updated_at = now;
    o.withdrawable_until = Some(now.plus_seconds(ctx.settings.withdrawal_days * 86_400));
    Ok(())
}

/// Reports `order.changed` to the account.
pub fn notify(ctx: &FsipContext, o: &OrderRecord) {
    ctx.events.publish(
        Some(&o.sub),
        EventName::OrderChanged,
        EventData {
            order_id: Some(o.order_id.clone()),
            ..EventData::default()
        },
    );
}

fn confirm_inner(
    ctx: &FsipContext,
    sub: &str,
    id: &str,
    req: &OrderConfirmRequest,
) -> ApiResult<OrderConfirmResponse> {
    let mut o = own_order(ctx, sub, id)?;
    if o.status != OrderStatus::Created {
        // Already confirmed (different idempotency key): return the same state.
        if req.summary_digest != o.summary_digest {
            return Err(ApiError::PriceChanged);
        }
        return Ok(response_for_state(ctx, &o));
    }
    if ctx.now_utc() > o.expires_at {
        let prev = o.status.clone();
        o.status = OrderStatus::Expired;
        ctx.stores.orders.update(&o, &prev)?;
        return Err(ApiError::OrderExpired);
    }
    // Price changed since creation or a different digest shown → confirm again.
    let offers = load_offers(
        ctx,
        &OrderCreateRequest {
            lines: o.lines.clone(),
            country: None,
            region: None,
            postal_code: None,
        },
    )
    .map_err(|_| ApiError::PriceChanged)?;
    let current = pricing::digest(&pricing::build_summary_for(
        &o.lines,
        &offers,
        o.country.as_deref(),
        o.region.as_deref(),
    )?)?;
    if req.summary_digest != o.summary_digest || current != o.summary_digest {
        return Err(ApiError::PriceChanged);
    }
    for c in o.consents.iter().filter(|c| c.required == Some(true)) {
        if !req.consents.contains(&c.id) {
            return Err(ApiError::InvalidRequest(format!(
                "consent {} missing",
                c.id
            )));
        }
    }
    let option = o
        .payment_options
        .iter()
        .find(|p| p.id == req.payment_option)
        .cloned()
        .ok_or_else(|| ApiError::InvalidRequest("payment_option".into()))?;
    if let Some(r) = &req.return_to {
        check_return_to(r)?;
    }
    o.accepted_consents = req
        .consents
        .iter()
        .filter(|c| o.consents.iter().any(|x| &x.id == *c))
        .cloned()
        .collect();
    let prev = o.status.clone();
    let resp = match option.option_type {
        PaymentOptionType::Free => {
            fulfill(ctx, &mut o)?;
            OrderConfirmResponse {
                order_id: Some(o.order_id.clone()),
                status: Some(o.status.clone()),
                action: ConfirmAction::None,
                url: None,
                host: None,
            }
        }
        PaymentOptionType::HostedUrl => {
            let s = ctx
                .payments
                .create_session(&o, req.return_to.as_deref())
                .map_err(ApiError::internal)?;
            o.status = OrderStatus::PendingPayment;
            o.payment_ref = Some(s.payment_ref);
            o.updated_at = ctx.now_utc();
            OrderConfirmResponse {
                order_id: Some(o.order_id.clone()),
                status: Some(o.status.clone()),
                action: ConfirmAction::HostedUrl,
                host: host_of(&s.url),
                url: Some(s.url),
            }
        }
        _ => {
            return Err(ApiError::InvalidRequest(
                "payment method not supported".into(),
            ));
        }
    };
    if !ctx.stores.orders.update(&o, &prev)? {
        // Confirmed concurrently: return the current state.
        let cur = own_order(ctx, sub, id)?;
        return Ok(response_for_state(ctx, &cur));
    }
    notify(ctx, &o);
    Ok(resp)
}

/// `POST {me}/orders/{id}/confirm`.
pub async fn confirm(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let scope = format!("confirm:{}:{id}", who.sub);
    idempotency::run(
        ctx.stores.idempotency.as_ref(),
        &scope,
        &parts.headers,
        &body,
        ctx.now(),
        || async {
            let req: OrderConfirmRequest = parse(&body)?;
            let r = confirm_inner(&ctx, &who.sub, &id, &req)?;
            Reply::json(StatusCode::OK, &r)
        },
    )
    .await
}

/// `GET {me}/orders/{id}`.
pub async fn get_one(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(id): Path<String>,
) -> ApiResult<Json<Order>> {
    Ok(Json(own_order(&ctx, &who.sub, &id)?.to_order()))
}

/// Response of `GET {me}/orders`.
#[derive(Debug, Serialize)]
pub struct OrderList {
    /// Orders, newest first.
    pub orders: Vec<Order>,
}

/// `GET {me}/orders`.
pub async fn list(State(ctx): State<Ctx>, who: Authenticated) -> ApiResult<Json<OrderList>> {
    let orders = ctx
        .stores
        .orders
        .list(&who.sub)?
        .iter()
        .map(OrderRecord::to_order)
        .collect();
    Ok(Json(OrderList { orders }))
}

/// Text of the acknowledgment of receipt (the same goes to the stored address; the
/// reference server logs it, the operator handles sending the e-mail).
pub fn withdrawal_receipt(order_id: &str, at: &fsip_protocol::UtcTime) -> String {
    format!(
        "Your withdrawal from contract {order_id} was received on {} (UTC).\nDein Widerruf des Vertrags {order_id} ist am {} (UTC) eingegangen.",
        at.to_string().replace('T', " ").trim_end_matches('Z'),
        at.to_string().replace('T', " ").trim_end_matches('Z'),
    )
}

fn withdraw_inner(ctx: &FsipContext, sub: &str, id: &str) -> ApiResult<WithdrawReceipt> {
    let mut o = own_order(ctx, sub, id)?;
    let prev = o.status.clone();
    let now = ctx.now_utc();
    if o.withdrawn_at.is_none() {
        o.withdrawn_at = Some(now);
        if matches!(o.status, OrderStatus::Created | OrderStatus::PendingPayment) {
            o.status = OrderStatus::Canceled;
        }
        // A withdrawn subscription no longer renews.
        if o.subscription_canceled_at.is_none() && is_subscription_order(ctx, &o) {
            o.subscription_canceled_at = Some(now);
            o.subscription_effective_at = Some(now);
        }
        o.updated_at = now;
        if !ctx.stores.orders.update(&o, &prev)? {
            return Err(ApiError::internal("concurrent modification"));
        }
        tracing::info!(order = %o.order_id, "withdrawal received; send the confirmation to the customer");
        notify(ctx, &o);
    }
    let at = o.withdrawn_at.unwrap_or(now);
    Ok(WithdrawReceipt {
        receipt: withdrawal_receipt(&o.order_id, &at),
        order_id: o.order_id,
        status: o.status,
        received_at: at,
    })
}

fn is_subscription_order(ctx: &FsipContext, o: &OrderRecord) -> bool {
    o.lines.iter().any(|l| {
        ctx.stores
            .offers
            .get(&l.offer)
            .ok()
            .flatten()
            .is_some_and(|r| r.offer.subscription.is_some())
    })
}

/// `POST {me}/orders/{id}/withdraw`: receipt is confirmed immediately (spec §8); the
/// refund is handled by the operator or provider.
pub async fn withdraw(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let scope = format!("withdraw:{}:{id}", who.sub);
    idempotency::run(
        ctx.stores.idempotency.as_ref(),
        &scope,
        &parts.headers,
        &body,
        ctx.now(),
        || async { Reply::json(StatusCode::ACCEPTED, &withdraw_inner(&ctx, &who.sub, &id)?) },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::check_return_to;

    #[test]
    fn only_loopback_return() {
        assert!(check_return_to("http://127.0.0.1:4711/done").is_ok());
        assert!(check_return_to("http://[::1]:4711/done").is_ok());
        assert!(check_return_to("http://localhost:4711/done").is_err());
        assert!(check_return_to("https://127.0.0.1:4711/").is_err());
        assert!(check_return_to("http://evil.example:80/").is_err());
        assert!(check_return_to("fsip://cb").is_err());
    }
}
