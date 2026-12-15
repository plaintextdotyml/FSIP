//! Ratings (`feedback@1`, spec §16, level 1: rating only, change 2027-01-J).
//!
//! * `GET {pub}/feedback/summary?items=a,b`: summaries, anonymous, short
//!   cache duration, without cookies; rate-limited per address. Below [`MIN_VOTES`] votes only the
//!   count (from few votes a single one could be inferred).
//! * `GET`/`PUT`/`DELETE {me}/feedback/items/{item}/mine`, `POST {me}/feedback/erase`:
//!   only with an account, `PUT` rate-limited per account and address, JSON only up to 1 KiB.
//!
//! Stored per item are an HMAC of the `sub` (never the `sub`), the value and the
//! time. Who rated how reveals no answer. With `who: owners` only those with an
//! active or former entitlement to the item may rate.

use std::sync::RwLock;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use fsip_protocol::feedback::{
    FeedbackManifest, MAX_SUMMARY_ITEMS, MyRating, RatingConfig, RatingSummary, RatingValue, Scale,
    SummaryResponse, mean_string,
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;

use crate::auth::Authenticated;
use crate::context::{Ctx, FsipContext};
use crate::error::{ApiError, ApiResult};
use crate::ratelimit::{Scope, client_ip};

/// Below this many votes the summary names only the count.
pub const MIN_VOTES: u64 = 3;
/// Largest body when writing (spec §16: JSON up to 16 KiB).
pub const MAX_BODY: usize = fsip_protocol::feedback::MAX_BODY_BYTES;

/// Ratings from the published server manifest.
#[derive(Debug, Default)]
pub struct FeedbackGate {
    cfg: RwLock<Option<FeedbackManifest>>,
    /// Items in the public tree (`None` = unknown). Under `{pub}` there is feedback
    /// only for these; everything else answers like unknown items (spec §16, no leak from `members`
    /// or access areas).
    public: RwLock<Option<std::collections::HashSet<String>>>,
}

impl FeedbackGate {
    /// Sets the block (after a publication, at startup, in tests).
    pub fn set(&self, f: Option<FeedbackManifest>) {
        if let Ok(mut g) = self.cfg.write() {
            *g = f.filter(|f| {
                f.validate().is_ok() && (f.rating.is_some() || f.post_comments == Some(true))
            });
        }
    }

    /// Sets the items of the public tree.
    pub fn set_public_items(&self, items: Option<std::collections::HashSet<String>>) {
        if let Ok(mut g) = self.public.write() {
            *g = items;
        }
    }

    /// May something be served for `item` under `{pub}`?
    pub fn is_public(&self, item: &str) -> bool {
        self.public
            .read()
            .ok()
            .is_some_and(|g| g.as_ref().is_none_or(|s| s.contains(item)))
    }

    /// Active block (also without ratings, e.g. only comments).
    pub fn manifest(&self) -> Option<FeedbackManifest> {
        self.cfg.read().ok()?.clone()
    }

    /// Active block with ratings, otherwise `None` (endpoints answer 404).
    pub fn get(&self) -> Option<(FeedbackManifest, RatingConfig)> {
        let g = self.cfg.read().ok()?;
        let f = g.clone()?;
        let r = f.rating.clone()?;
        Some((f, r))
    }
}

fn active(ctx: &FsipContext) -> ApiResult<(FeedbackManifest, RatingConfig)> {
    ctx.feedback.get().ok_or(ApiError::NotFound)
}

fn valid_item(s: &str) -> bool {
    crate::ids::valid_item(s)
}

/// Author ID: HMAC over `sub` with a server secret (different per server,
/// not derivable from the `sub`).
pub fn author_key(ctx: &FsipContext, sub: &str) -> ApiResult<String> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(&ctx.secrets.rollout_secret).map_err(ApiError::internal)?;
    mac.update(b"fsip feedback author v1|");
    mac.update(sub.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// Summary from the distribution.
pub fn summarize(cfg: &RatingConfig, item: &str, hist: &[(i64, u64)]) -> RatingSummary {
    let mut dist = vec![0u64; cfg.buckets()];
    let (mut count, mut sum, mut up) = (0u64, 0i128, 0u64);
    for (v, n) in hist {
        if !cfg.valid(*v) {
            // Old values of a different scale do not count (spec §16: the store converts).
            continue;
        }
        count += n;
        sum += i128::from(*v) * i128::from(*n);
        if cfg.scale == Scale::Binary && *v == 1 {
            up += n;
        }
        if let Some(b) = dist.get_mut(cfg.bucket(*v)) {
            *b += n;
        }
    }
    let enough = count >= MIN_VOTES;
    RatingSummary {
        item: fsip_protocol::ItemId::new(item),
        count,
        up: (enough && cfg.scale == Scale::Binary).then_some(up),
        mean: if enough && cfg.scale != Scale::Binary {
            mean_string(sum, count, cfg.decimals == Some(1))
        } else {
            None
        },
        dist: (enough && cfg.scale != Scale::Binary).then_some(dist),
    }
}

/// Parameters of `summary`.
#[derive(Debug, Deserialize)]
pub struct SummaryQuery {
    items: String,
}

/// `GET {pub}/feedback/summary?items=…`.
pub async fn get_summary(
    State(ctx): State<Ctx>,
    parts: Parts,
    Query(q): Query<SummaryQuery>,
) -> Response {
    let ip = client_ip(&parts, &ctx.settings.trusted_proxies);
    let r = (|| {
        ctx.limiter
            .check(Scope::FeedbackRead, &format!("ip:{ip}"), ctx.now_ms())?;
        let (_, cfg) = active(&ctx)?;
        let items: Vec<&str> = q.items.split(',').filter(|s| !s.is_empty()).collect();
        if items.is_empty()
            || items.len() > MAX_SUMMARY_ITEMS
            || !items.iter().all(|i| valid_item(i))
        {
            return Err(ApiError::InvalidRequest(format!(
                "items: 1–{MAX_SUMMARY_ITEMS} Item-IDs"
            )));
        }
        let mut summaries = Vec::new();
        // Items outside the public tree are missing from the response (like unknown ones).
        for i in items.into_iter().filter(|i| ctx.feedback.is_public(i)) {
            let hist = ctx.stores.ratings.histogram(i)?;
            summaries.push(summarize(&cfg, i, &hist));
        }
        let body = serde_json::to_vec(&SummaryResponse {
            scale: cfg.scale,
            summaries,
        })
        .map_err(ApiError::internal)?;
        Ok(body)
    })();
    match r {
        Ok(body) => {
            let mut resp = (StatusCode::OK, body).into_response();
            let h = resp.headers_mut();
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
            h.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=60"),
            );
            resp
        }
        Err(e) => e.into_response(),
    }
}

fn mine_json(
    value: i64,
    at: i64,
    review: Option<&crate::community::EntryRec>,
) -> ApiResult<Vec<u8>> {
    serde_json::to_vec(&MyRating {
        rating: RatingValue { value },
        installed: None,
        updated_at: fsip_protocol::UtcTime::from_unix(at),
        title: review.and_then(|r| r.title.clone()),
        text: review.and_then(|r| r.text.clone()),
        lang: review.and_then(|r| r.lang.clone()),
        state: review.map(|r| r.state.clone()),
        id: review.map(|r| r.id.clone()),
    })
    .map_err(ApiError::internal)
}

fn json_reply(status: StatusCode, body: Vec<u8>) -> Response {
    let mut resp = (status, body).into_response();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

/// `GET {me}/feedback/items/{item}/mine`.
pub async fn get_mine(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(item): Path<String>,
) -> Response {
    let r = (|| {
        active(&ctx)?;
        if !valid_item(&item) {
            return Err(ApiError::NotFound);
        }
        let a = author_key(&ctx, &who.sub)?;
        let (v, at) = ctx
            .stores
            .ratings
            .get_rating(&item, &a)?
            .ok_or(ApiError::NotFound)?;
        let review = crate::community::my_review(&ctx, &who.sub, &item)?;
        mine_json(v, at, review.as_ref())
    })();
    match r {
        Ok(b) => json_reply(StatusCode::OK, b),
        Err(e) => e.into_response(),
    }
}

fn may_rate(ctx: &FsipContext, f: &FeedbackManifest, sub: &str, item: &str) -> ApiResult<()> {
    if f.who() == "owners" {
        let set = ctx.stores.entitlements.get(sub)?;
        // Active or former entitlement (spec §16 `who: owners`).
        if !set.items.iter().any(|e| e.item.as_str() == item) {
            return Err(ApiError::Forbidden("owners only".into()));
        }
    }
    Ok(())
}

/// `PUT {me}/feedback/items/{item}/mine` with `{"rating": {"value": n}}`.
pub async fn put_mine(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(item): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let ip = client_ip(&parts, &ctx.settings.trusted_proxies);
    let r = (|| {
        let (f, cfg) = active(&ctx)?;
        if !valid_item(&item) {
            return Err(ApiError::NotFound);
        }
        let ct = parts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if !ct.starts_with("application/json") {
            return Err(ApiError::Admin {
                code: "unsupported_media_type",
                status: 415,
                detail: "only application/json".into(),
            });
        }
        if body.len() > MAX_BODY {
            return Err(ApiError::Admin {
                code: "payload_too_large",
                status: 413,
                detail: format!("at most {MAX_BODY} bytes"),
            });
        }
        ctx.limiter
            .check_account_and_ip(Scope::Feedback, &who.sub, &ip, ctx.now_ms())?;
        let m: MyRating =
            serde_json::from_slice(&body).map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
        if !cfg.valid(m.rating.value) {
            return Err(ApiError::InvalidRequest(format!(
                "value outside the scale {}",
                cfg.scale.as_str()
            )));
        }
        may_rate(&ctx, &f, &who.sub, &item)?;
        // Check the text first: a rejected text does not store the rating either.
        let review = crate::community::upsert_review(&ctx, &f, &who, &item, &m)?;
        let a = author_key(&ctx, &who.sub)?;
        let now = ctx.now();
        ctx.stores
            .ratings
            .put_rating(&item, &a, m.rating.value, now)?;
        mine_json(m.rating.value, now, review.as_ref())
    })();
    match r {
        Ok(b) => json_reply(StatusCode::OK, b),
        Err(e) => e.into_response(),
    }
}

/// `DELETE {me}/feedback/items/{item}/mine`.
pub async fn delete_mine(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(item): Path<String>,
    parts: Parts,
) -> Response {
    let ip = client_ip(&parts, &ctx.settings.trusted_proxies);
    let r = (|| {
        active(&ctx)?;
        if !valid_item(&item) {
            return Err(ApiError::NotFound);
        }
        ctx.limiter
            .check_account_and_ip(Scope::Feedback, &who.sub, &ip, ctx.now_ms())?;
        let a = author_key(&ctx, &who.sub)?;
        let text = crate::community::delete_review(&ctx, &who.sub, &item)?;
        if !ctx.stores.ratings.delete_rating(&item, &a)? && !text {
            return Err(ApiError::NotFound);
        }
        Ok(())
    })();
    match r {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

/// `POST {me}/feedback/erase`: delete all own ratings.
pub async fn erase(State(ctx): State<Ctx>, who: Authenticated) -> Response {
    let r = (|| -> ApiResult<u64> {
        let a = author_key(&ctx, &who.sub)?;
        let n = ctx.stores.ratings.erase_author(&a)?;
        Ok(n + crate::community::erase_author(&ctx, &a)?)
    })();
    match r {
        Ok(n) => json_reply(
            StatusCode::OK,
            serde_json::json!({ "erased": n }).to_string().into_bytes(),
        ),
        Err(e) => e.into_response(),
    }
}
