//! Feedback with text (`feedback@1` level 2, spec §16, change 2027-01-J3): reviews,
//! comments under news posts, replies, "helpful", decisions and
//! appeals; personal notices (`notices@1`).
//!
//! * **Plain text only.** Bodies only `application/json` up to 16 KiB (otherwise 415/413). Texts
//!   are sanitized with [`fsip_protocol::user_text`] (NFC, control and bidi characters
//!   removed, lengths checked). No field accepts URLs, images or files.
//! * **Pseudonymous.** Per author an HMAC of the `sub` is stored (never the `sub`); publicly
//!   a second, independent ID `u_…` and a public name appear; without the
//!   user's choice a generated pseudonym ("Player-7F3A").
//! * **Spam without captcha:** limiters per account and address, hourly quotas (5
//!   reviews, 20 comments or replies, 120 "helpful"), identical texts by the same
//!   author within 24 h rejected, blocks via decisions.
//! * **No leak:** under `{pub}` there are posts only for items of the public tree;
//!   otherwise the same response as for unknown ones.

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fsip_protocol::feedback::{
    AppealInfo, Decision, DecisionList, DecisionRequest, DecisionSubject, Entry, EntryAuthor,
    EntryList, EntryReplies, EntryTarget, FeedbackManifest, FeedbackProfile, MAX_BODY_BYTES,
    MAX_COMMENT_CHARS, MAX_NAME_CHARS, MyFeedback, MyRating, RatingValue, Redress, TextBody,
    TextKind,
};
use fsip_protocol::notices::{Notice, NoticeList, NoticeRef};
use fsip_protocol::user_text::{sanitize_line, sanitize_user_text};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::auth::Authenticated;
use crate::context::{Ctx, FsipContext};
use crate::error::{ApiError, ApiResult};
use crate::ratelimit::{Scope, client_ip};
use crate::store::docs::{get_json, list_json, put_json};

/// Posts: ID → [`EntryRec`].
pub const NS_ENTRY: &str = "fb.e";
/// Index per target: `<target>|<id>`.
pub const NS_TARGET: &str = "fb.t";
/// Own review per item: `<item>|<author>` → ID.
pub const NS_REVIEW: &str = "fb.r";
/// Posts per author: `<author>|<id>`.
pub const NS_AUTHOR: &str = "fb.a";
/// "Helpful": `<post>|<author>`.
pub const NS_HELPFUL: &str = "fb.h";
/// Decisions: `<author>|<id>` → [`DecisionRec`].
pub const NS_DECISION: &str = "fb.d";
/// Decision → author.
pub const NS_DECISION_INDEX: &str = "fb.di";
/// Blocks per author (until, Unix seconds).
pub const NS_BLOCK: &str = "fb.b";
/// Hourly quotas.
pub const NS_RATE: &str = "fb.q";
/// Notices per author: `<author>|<seq>`.
pub const NS_NOTICE: &str = "nt";
/// State of the notices per author.
pub const NS_NOTICE_SEQ: &str = "nt.seq";

/// Hourly quota for reviews.
pub const HOURLY_REVIEWS: u64 = 5;
/// Hourly quota for comments and replies.
pub const HOURLY_COMMENTS: u64 = 20;
/// Hourly quota for "helpful".
pub const HOURLY_HELPFUL: u64 = 120;
/// Deadline for appeals (six months).
pub const APPEAL_DAYS: i64 = 183;

/// Stored post (never contains the `sub`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntryRec {
    /// ID.
    pub id: String,
    /// `review`, `comment`, `reply`.
    pub kind: String,
    /// Target.
    pub target: EntryTarget,
    /// Author key (HMAC, internal).
    pub author: String,
    /// Public ID `u_…`.
    pub public_id: String,
    /// Public name at the time of writing.
    pub name: String,
    /// `user` or `publisher`.
    pub role: String,
    /// Entitlement to the item confirmed.
    pub owner: bool,
    /// Rating (review).
    pub rating: Option<i64>,
    /// Title.
    pub title: Option<String>,
    /// Text.
    pub text: Option<String>,
    /// Language.
    pub lang: Option<String>,
    /// Created.
    pub created: i64,
    /// Changed.
    pub edited: Option<i64>,
    /// Client statement.
    pub installed: Option<serde_json::Value>,
    /// `published`, `pending`, `removed`, `restricted`.
    pub state: String,
    /// Number of "helpful" marks.
    pub helpful: u64,
    /// Number of reports.
    #[serde(default)]
    pub reports: u32,
    /// For replies: the post being replied to.
    pub parent: Option<String>,
    /// Deleted account (author removed).
    #[serde(default)]
    pub orphaned: bool,
}

/// Stored decision with appeal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionRec {
    /// Decision.
    pub decision: Decision,
    /// Text of the appeal (operator only).
    pub appeal_text: Option<String>,
    /// State of the post before the decision (for `reversed`).
    pub prior_state: Option<String>,
}

fn hmac_hex(ctx: &FsipContext, label: &[u8], sub: &str) -> ApiResult<String> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(&ctx.secrets.rollout_secret).map_err(ApiError::internal)?;
    mac.update(label);
    mac.update(sub.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// Public author ID (`u_` + 64 bits, independent of the internal key).
pub fn public_id(ctx: &FsipContext, sub: &str) -> ApiResult<String> {
    Ok(format!(
        "u_{}",
        &hmac_hex(ctx, b"fsip feedback public v1|", sub)?[..16]
    ))
}

/// Generated pseudonym (spec §16 "Own profile"): never a real name or e-mail.
pub fn pseudonym(public_id: &str) -> String {
    let tail = public_id.trim_start_matches("u_");
    format!(
        "Player-{}",
        tail.get(..4).unwrap_or("0000").to_ascii_uppercase()
    )
}

fn tkey(t: &EntryTarget) -> String {
    match t {
        EntryTarget::Item { item } => format!("i:{item}"),
        EntryTarget::Post { feed, post } => format!("p:{feed}/{post}"),
        EntryTarget::Entry { entry } => format!("e:{entry}"),
    }
}

fn manifest(ctx: &FsipContext) -> ApiResult<FeedbackManifest> {
    ctx.feedback.manifest().ok_or(ApiError::NotFound)
}

/// Checks the body: JSON only, at most 16 KiB (spec §16; 415/413).
pub fn check_body(parts: &Parts, body: &[u8]) -> ApiResult<()> {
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
    if body.len() > MAX_BODY_BYTES {
        return Err(ApiError::Admin {
            code: "payload_too_large",
            status: 413,
            detail: format!("at most {MAX_BODY_BYTES} bytes"),
        });
    }
    Ok(())
}

/// Checks and sanitizes text: too long → 400 (never silently truncated), empty after sanitizing → 400.
pub fn clean_text(raw: &str, limit: usize, multiline: bool) -> ApiResult<String> {
    if raw.chars().count() > limit {
        return Err(ApiError::InvalidRequest(format!(
            "text longer than {limit} characters"
        )));
    }
    let t = if multiline {
        sanitize_user_text(raw, true, limit)
    } else {
        sanitize_line(raw, limit)
    };
    if t.trim().is_empty() {
        return Err(ApiError::InvalidRequest("text empty".into()));
    }
    Ok(t)
}

fn clean_lang(l: Option<&str>) -> Option<String> {
    l.filter(|l| {
        !l.is_empty() && l.len() <= 35 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
    .map(str::to_owned)
}

fn hourly(ctx: &FsipContext, author: &str, kind: &str, max: u64) -> ApiResult<()> {
    let now = ctx.now();
    let hour = now / 3600;
    let key = format!("{author}|{kind}|{hour}");
    let n: u64 = get_json(ctx.stores.docs.as_ref(), NS_RATE, &key)?.unwrap_or(0);
    if n >= max {
        return Err(ApiError::RateLimited {
            retry_after: u64::try_from((hour + 1) * 3600 - now).unwrap_or(60).max(1),
        });
    }
    put_json(ctx.stores.docs.as_ref(), NS_RATE, &key, &(n + 1))?;
    Ok(())
}

fn not_blocked(ctx: &FsipContext, author: &str) -> ApiResult<()> {
    let until: Option<i64> = get_json(ctx.stores.docs.as_ref(), NS_BLOCK, author)?;
    match until {
        Some(u) if u > ctx.now() => Err(ApiError::Forbidden("posting restricted".into())),
        _ => Ok(()),
    }
}

fn no_duplicate(ctx: &FsipContext, author: &str, text: &str) -> ApiResult<()> {
    let since = ctx.now() - 86_400;
    let recent: Vec<(String, String)> =
        list_json(ctx.stores.docs.as_ref(), NS_AUTHOR, &format!("{author}|"))?;
    for (_, id) in recent.iter().rev().take(50) {
        if let Some(e) = get_json::<EntryRec>(ctx.stores.docs.as_ref(), NS_ENTRY, id)? {
            if e.created >= since && e.text.as_deref() == Some(text) {
                return Err(ApiError::InvalidRequest("duplicate".into()));
            }
        }
    }
    Ok(())
}

fn owner_of(ctx: &FsipContext, sub: &str, item: &str) -> ApiResult<bool> {
    let set = ctx.stores.entitlements.get(sub)?;
    Ok(set.items.iter().any(|e| e.item.as_str() == item))
}

fn save(ctx: &FsipContext, e: &EntryRec, new: bool) -> ApiResult<()> {
    put_json(ctx.stores.docs.as_ref(), NS_ENTRY, &e.id, e)?;
    if new {
        let d = ctx.stores.docs.as_ref();
        d.doc_put(
            NS_TARGET,
            &format!("{}|{}", tkey(&e.target), e.id),
            e.id.as_bytes(),
        )?;
        put_json(d, NS_AUTHOR, &format!("{}|{}", e.author, e.id), &e.id)?;
    }
    Ok(())
}

/// Loads a post.
pub fn load(ctx: &FsipContext, id: &str) -> ApiResult<Option<EntryRec>> {
    if id.is_empty() || id.len() > 64 {
        return Ok(None);
    }
    Ok(get_json(ctx.stores.docs.as_ref(), NS_ENTRY, id)?)
}

fn new_id() -> String {
    crate::ids::random_id("e_")
}

fn author_of(rec: &EntryRec, ctx: &FsipContext) -> Option<EntryAuthor> {
    if rec.orphaned {
        return None;
    }
    let _ = ctx;
    Some(EntryAuthor {
        id: rec.public_id.clone(),
        name: rec.name.clone(),
        role: rec.role.clone(),
        owner: (rec.role == "user" && rec.owner).then_some(true),
    })
}

/// Public form of a post.
pub fn to_entry(ctx: &FsipContext, rec: &EntryRec, with_state: bool, with_replies: bool) -> Entry {
    let replies = if with_replies {
        let list = target_list(
            ctx,
            &EntryTarget::Entry {
                entry: rec.id.clone(),
            },
        )
        .unwrap_or_default();
        let published: Vec<&EntryRec> = list.iter().filter(|r| r.state == "published").collect();
        // The store's reply first.
        let first = published
            .iter()
            .find(|r| r.role == "publisher")
            .or_else(|| published.first())
            .map(|r| Box::new(to_entry(ctx, r, false, false)));
        (!published.is_empty()).then_some(EntryReplies {
            count: published.len() as u64,
            first,
        })
    } else {
        None
    };
    Entry {
        id: rec.id.clone(),
        kind: rec.kind.clone(),
        target: Some(rec.target.clone()),
        author: author_of(rec, ctx),
        rating: rec.rating.map(|value| RatingValue { value }),
        title: rec.title.clone(),
        text: rec.text.clone(),
        lang: rec.lang.clone(),
        created_at: fsip_protocol::UtcTime::from_unix(rec.created)
            .unwrap_or_else(fsip_protocol::UtcTime::now_system),
        edited_at: rec.edited.and_then(fsip_protocol::UtcTime::from_unix),
        installed: rec.installed.clone(),
        helpful: Some(rec.helpful),
        replies,
        state: with_state.then(|| rec.state.clone()),
    }
}

fn target_list(ctx: &FsipContext, t: &EntryTarget) -> ApiResult<Vec<EntryRec>> {
    let ids = ctx
        .stores
        .docs
        .doc_list(NS_TARGET, &format!("{}|", tkey(t)))?;
    let mut out = Vec::new();
    for (_, id) in ids {
        let id = String::from_utf8_lossy(&id).into_owned();
        if let Some(e) = load(ctx, &id)? {
            out.push(e);
        }
    }
    Ok(out)
}

/// Read parameters (spec §16).
#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    sort: Option<String>,
    cursor: Option<String>,
    limit: Option<usize>,
    lang: Option<String>,
    rating: Option<i64>,
}

fn list(
    ctx: &FsipContext,
    f: &FeedbackManifest,
    t: &EntryTarget,
    q: &ListQuery,
) -> ApiResult<EntryList> {
    let sorts = f.sorts();
    let sort = q.sort.clone().unwrap_or_else(|| sorts[0].clone());
    if !sorts.contains(&sort) {
        return Err(ApiError::InvalidRequest("sort".into()));
    }
    let limit = q.limit.unwrap_or(20).clamp(1, 50);
    let offset = match &q.cursor {
        None => 0,
        Some(c) => URL_SAFE_NO_PAD
            .decode(c)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.strip_prefix('o').and_then(|n| n.parse::<usize>().ok()))
            .ok_or_else(|| ApiError::InvalidRequest("cursor".into()))?,
    };
    let langs: Vec<String> = q
        .lang
        .as_deref()
        .map(|l| {
            l.split(',')
                .map(|s| s.trim().to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();
    let mut all: Vec<EntryRec> = target_list(ctx, t)?
        .into_iter()
        .filter(|e| e.state == "published")
        .filter(|e| q.rating.is_none_or(|r| e.rating == Some(r)))
        .filter(|e| {
            langs.is_empty()
                || e.lang.as_deref().is_some_and(|l| {
                    let l = l.to_ascii_lowercase();
                    langs
                        .iter()
                        .any(|w| l == *w || l.starts_with(&format!("{w}-")))
                })
        })
        .collect();
    match sort.as_str() {
        "helpful" => all.sort_by(|a, b| b.helpful.cmp(&a.helpful).then(b.created.cmp(&a.created))),
        "oldest" => all.sort_by_key(|a| a.created),
        "rating_high" => {
            all.sort_by(|a, b| b.rating.cmp(&a.rating).then(b.created.cmp(&a.created)))
        }
        "rating_low" => all.sort_by(|a, b| a.rating.cmp(&b.rating).then(b.created.cmp(&a.created))),
        _ => all.sort_by_key(|e| std::cmp::Reverse(e.created)),
    }
    let total = all.len();
    let entries = all
        .iter()
        .skip(offset)
        .take(limit)
        .map(|e| to_entry(ctx, e, false, !matches!(t, EntryTarget::Entry { .. })))
        .collect();
    let next = offset + limit;
    Ok(EntryList {
        entries,
        next_cursor: (next < total).then(|| URL_SAFE_NO_PAD.encode(format!("o{next}"))),
        sort: Some(sort),
    })
}

fn json_reply<T: Serialize>(status: StatusCode, v: &T, public: bool) -> Response {
    match serde_json::to_vec(v) {
        Ok(b) => {
            let mut r = (status, b).into_response();
            let h = r.headers_mut();
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
            h.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static(if public {
                    "public, max-age=30"
                } else {
                    "private, no-store"
                }),
            );
            r
        }
        Err(e) => ApiError::internal(e).into_response(),
    }
}

fn read_gate(ctx: &FsipContext, parts: &Parts) -> ApiResult<FeedbackManifest> {
    let ip = client_ip(parts, &ctx.settings.trusted_proxies);
    ctx.limiter
        .check(Scope::FeedbackRead, &format!("ip:{ip}"), ctx.now_ms())?;
    let f = manifest(ctx)?;
    if f.read.as_deref() == Some("login") {
        // Reading only under `{me}`: under `{pub}` like unknown ones.
        return Err(ApiError::NotFound);
    }
    Ok(f)
}

/// `GET {pub}/feedback/items/{item}/entries`.
pub async fn pub_item_entries(
    State(ctx): State<Ctx>,
    parts: Parts,
    Path(item): Path<String>,
    Query(q): Query<ListQuery>,
) -> Response {
    let r = (|| -> ApiResult<_> {
        let f = read_gate(&ctx, &parts)?;
        if f.review_text() == "none"
            || !crate::ids::valid_item(&item)
            || !ctx.feedback.is_public(&item)
        {
            return Err(ApiError::NotFound);
        }
        list(
            &ctx,
            &f,
            &EntryTarget::Item {
                item: fsip_protocol::ItemId::new(item.clone()),
            },
            &q,
        )
    })();
    match r {
        Ok(v) => json_reply(StatusCode::OK, &v, true),
        Err(e) => e.into_response(),
    }
}

fn valid_post_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `GET {pub}/feedback/posts/{feed}/{post}/entries`.
pub async fn pub_post_entries(
    State(ctx): State<Ctx>,
    parts: Parts,
    Path((feed, post)): Path<(String, String)>,
    Query(q): Query<ListQuery>,
) -> Response {
    let r = (|| -> ApiResult<_> {
        let f = read_gate(&ctx, &parts)?;
        if f.post_comments != Some(true)
            || !crate::ids::valid_item(&feed)
            || !valid_post_id(&post)
            || !ctx.feedback.is_public(&feed)
        {
            return Err(ApiError::NotFound);
        }
        list(&ctx, &f, &EntryTarget::Post { feed, post }, &q)
    })();
    match r {
        Ok(v) => json_reply(StatusCode::OK, &v, true),
        Err(e) => e.into_response(),
    }
}

fn root_item(ctx: &FsipContext, rec: &EntryRec) -> Option<String> {
    match &rec.target {
        EntryTarget::Item { item } => Some(item.to_string()),
        EntryTarget::Post { feed, .. } => Some(feed.clone()),
        EntryTarget::Entry { entry } => load(ctx, entry)
            .ok()
            .flatten()
            .and_then(|p| root_item(ctx, &p)),
    }
}

/// `GET {pub}/feedback/entries/{id}/replies`.
pub async fn pub_replies(
    State(ctx): State<Ctx>,
    parts: Parts,
    Path(id): Path<String>,
    Query(q): Query<ListQuery>,
) -> Response {
    let r = (|| -> ApiResult<_> {
        let f = read_gate(&ctx, &parts)?;
        let parent = load(&ctx, &id)?.ok_or(ApiError::NotFound)?;
        let public_parent = parent.state == "published"
            && root_item(&ctx, &parent).is_some_and(|i| ctx.feedback.is_public(&i));
        if !public_parent || f.replies() == "none" {
            return Err(ApiError::NotFound);
        }
        let q = ListQuery {
            sort: Some("oldest".into()),
            ..q
        };
        let mut f2 = f.clone();
        f2.sorts = Some(vec!["oldest".into()]);
        list(&ctx, &f2, &EntryTarget::Entry { entry: id }, &q)
    })();
    match r {
        Ok(v) => json_reply(StatusCode::OK, &v, true),
        Err(e) => e.into_response(),
    }
}

/// Reads the same lists under `{me}` (with `read: login` and for items outside the
/// public tree).
pub async fn me_item_entries(
    State(ctx): State<Ctx>,
    _who: Authenticated,
    Path(item): Path<String>,
    Query(q): Query<ListQuery>,
) -> Response {
    let r = (|| -> ApiResult<_> {
        let f = manifest(&ctx)?;
        if f.review_text() == "none" || !crate::ids::valid_item(&item) {
            return Err(ApiError::NotFound);
        }
        list(
            &ctx,
            &f,
            &EntryTarget::Item {
                item: fsip_protocol::ItemId::new(item),
            },
            &q,
        )
    })();
    match r {
        Ok(v) => json_reply(StatusCode::OK, &v, false),
        Err(e) => e.into_response(),
    }
}

fn profile_for(ctx: &FsipContext, who: &Authenticated) -> ApiResult<FeedbackProfile> {
    let pid = public_id(ctx, &who.sub)?;
    let author = crate::feedback::author_key(ctx, &who.sub)?;
    let until: Option<i64> = get_json(ctx.stores.docs.as_ref(), NS_BLOCK, &author)?;
    let restricted = until.filter(|u| *u > ctx.now());
    Ok(FeedbackProfile {
        public_name: pseudonym(&pid),
        author_id: pid,
        can_post: restricted.is_none(),
        restricted_until: restricted.and_then(fsip_protocol::UtcTime::from_unix),
        edit_url: None,
    })
}

/// `GET {me}/feedback/profile`.
pub async fn get_profile(State(ctx): State<Ctx>, who: Authenticated) -> Response {
    match manifest(&ctx).and_then(|_| profile_for(&ctx, &who)) {
        Ok(p) => json_reply(StatusCode::OK, &p, false),
        Err(e) => e.into_response(),
    }
}

/// Stores a review with text (from `PUT …/mine`). `None` if no text is allowed or
/// given.
pub fn upsert_review(
    ctx: &FsipContext,
    f: &FeedbackManifest,
    who: &Authenticated,
    item: &str,
    m: &MyRating,
) -> ApiResult<Option<EntryRec>> {
    let has_text = m.text.as_deref().is_some_and(|t| !t.trim().is_empty())
        || m.title.as_deref().is_some_and(|t| !t.trim().is_empty());
    match (f.review_text(), has_text) {
        ("none", true) => return Err(ApiError::InvalidRequest("review_text: none".into())),
        ("required", false) => return Err(ApiError::InvalidRequest("text required".into())),
        (_, false) => return Ok(None),
        _ => {}
    }
    let author = crate::feedback::author_key(ctx, &who.sub)?;
    not_blocked(ctx, &author)?;
    let title = m
        .title
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .map(|t| clean_text(t, f.limit(TextKind::Title), false))
        .transpose()?;
    let text = m
        .text
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .map(|t| clean_text(t, f.limit(TextKind::Review), true))
        .transpose()?;
    let d = ctx.stores.docs.as_ref();
    let rkey = format!("{item}|{author}");
    let existing: Option<String> = get_json(d, NS_REVIEW, &rkey)?;
    let now = ctx.now();
    let state = if f.moderation() == "pre" {
        "pending"
    } else {
        "published"
    };
    let rec = match existing.and_then(|id| load(ctx, &id).ok().flatten()) {
        Some(mut e) => {
            if e.state == "removed" {
                // A removed review cannot be brought back by editing.
                return Err(ApiError::Forbidden("removed".into()));
            }
            e.rating = Some(m.rating.value);
            e.title = title;
            e.text = text;
            e.lang = clean_lang(m.lang.as_deref());
            e.edited = Some(now);
            e.installed = m.installed.clone();
            e.state = state.into();
            save(ctx, &e, false)?;
            e
        }
        None => {
            hourly(ctx, &author, "review", HOURLY_REVIEWS)?;
            if let Some(t) = &text {
                no_duplicate(ctx, &author, t)?;
            }
            let pid = public_id(ctx, &who.sub)?;
            let e = EntryRec {
                id: new_id(),
                kind: "review".into(),
                target: EntryTarget::Item {
                    item: fsip_protocol::ItemId::new(item),
                },
                author: author.clone(),
                name: pseudonym(&pid),
                public_id: pid,
                role: "user".into(),
                owner: owner_of(ctx, &who.sub, item)?,
                rating: Some(m.rating.value),
                title,
                text,
                lang: clean_lang(m.lang.as_deref()),
                created: now,
                edited: None,
                installed: m.installed.clone(),
                state: state.into(),
                helpful: 0,
                reports: 0,
                parent: None,
                orphaned: false,
            };
            save(ctx, &e, true)?;
            put_json(d, NS_REVIEW, &rkey, &e.id)?;
            e
        }
    };
    Ok(Some(rec))
}

/// Own review of an item (for `GET …/mine`).
pub fn my_review(ctx: &FsipContext, sub: &str, item: &str) -> ApiResult<Option<EntryRec>> {
    let author = crate::feedback::author_key(ctx, sub)?;
    let id: Option<String> = get_json(
        ctx.stores.docs.as_ref(),
        NS_REVIEW,
        &format!("{item}|{author}"),
    )?;
    match id {
        Some(id) => load(ctx, &id),
        None => Ok(None),
    }
}

/// Deletes one's own review (from `DELETE …/mine`).
pub fn delete_review(ctx: &FsipContext, sub: &str, item: &str) -> ApiResult<bool> {
    let author = crate::feedback::author_key(ctx, sub)?;
    let d = ctx.stores.docs.as_ref();
    let key = format!("{item}|{author}");
    let id: Option<String> = get_json(d, NS_REVIEW, &key)?;
    let Some(id) = id else { return Ok(false) };
    d.doc_delete(NS_REVIEW, &key)?;
    delete_entry_rec(ctx, &id)?;
    Ok(true)
}

fn delete_entry_rec(ctx: &FsipContext, id: &str) -> ApiResult<()> {
    let d = ctx.stores.docs.as_ref();
    if let Some(e) = load(ctx, id)? {
        d.doc_delete(NS_TARGET, &format!("{}|{}", tkey(&e.target), e.id))?;
        d.doc_delete(NS_AUTHOR, &format!("{}|{}", e.author, e.id))?;
        for (k, _) in d.doc_list(NS_HELPFUL, &format!("{id}|"))? {
            d.doc_delete(NS_HELPFUL, &k)?;
        }
        // Replies by others do not remain without a reference.
        for r in target_list(
            ctx,
            &EntryTarget::Entry {
                entry: id.to_owned(),
            },
        )? {
            delete_entry_rec(ctx, &r.id)?;
        }
    }
    d.doc_delete(NS_ENTRY, id)?;
    Ok(())
}

fn write_prelude(
    ctx: &FsipContext,
    who: &Authenticated,
    parts: &Parts,
    body: &[u8],
) -> ApiResult<(FeedbackManifest, String, TextBody)> {
    let f = manifest(ctx)?;
    check_body(parts, body)?;
    let ip = client_ip(parts, &ctx.settings.trusted_proxies);
    ctx.limiter
        .check_account_and_ip(Scope::Feedback, &who.sub, &ip, ctx.now_ms())?;
    let author = crate::feedback::author_key(ctx, &who.sub)?;
    not_blocked(ctx, &author)?;
    let b: TextBody =
        serde_json::from_slice(body).map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
    Ok((f, author, b))
}

/// `POST {me}/feedback/posts/{feed}/{post}/entries`.
pub async fn post_comment(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path((feed, post)): Path<(String, String)>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let r = (|| -> ApiResult<_> {
        let (f, author, b) = write_prelude(&ctx, &who, &parts, &body)?;
        if f.post_comments != Some(true) || !crate::ids::valid_item(&feed) || !valid_post_id(&post)
        {
            return Err(ApiError::NotFound);
        }
        if f.who() == "owners" && !owner_of(&ctx, &who.sub, &feed)? {
            return Err(ApiError::Forbidden("owners only".into()));
        }
        let text = clean_text(&b.text, f.limit(TextKind::Comment), true)?;
        hourly(&ctx, &author, "comment", HOURLY_COMMENTS)?;
        no_duplicate(&ctx, &author, &text)?;
        let pid = public_id(&ctx, &who.sub)?;
        let e = EntryRec {
            id: new_id(),
            kind: "comment".into(),
            target: EntryTarget::Post { feed, post },
            author,
            name: pseudonym(&pid),
            public_id: pid,
            role: "user".into(),
            owner: false,
            rating: None,
            title: None,
            text: Some(text),
            lang: clean_lang(b.lang.as_deref()),
            created: ctx.now(),
            edited: None,
            installed: None,
            state: if f.moderation() == "pre" {
                "pending"
            } else {
                "published"
            }
            .into(),
            helpful: 0,
            reports: 0,
            parent: None,
            orphaned: false,
        };
        save(&ctx, &e, true)?;
        Ok(to_entry(&ctx, &e, true, false))
    })();
    match r {
        Ok(v) => json_reply(StatusCode::CREATED, &v, false),
        Err(e) => e.into_response(),
    }
}

/// `POST {me}/feedback/entries/{id}/replies` (only with `replies: all`; depth 1).
pub async fn post_reply(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let r = (|| -> ApiResult<_> {
        let (f, author, b) = write_prelude(&ctx, &who, &parts, &body)?;
        let parent = load(&ctx, &id)?
            .filter(|p| p.state == "published")
            .ok_or(ApiError::NotFound)?;
        if f.replies() != "all" {
            return Err(ApiError::Forbidden("replies: publisher".into()));
        }
        if parent.kind == "reply" {
            return Err(ApiError::InvalidRequest("depth 1".into()));
        }
        let text = clean_text(&b.text, f.limit(TextKind::Comment), true)?;
        hourly(&ctx, &author, "comment", HOURLY_COMMENTS)?;
        no_duplicate(&ctx, &author, &text)?;
        let pid = public_id(&ctx, &who.sub)?;
        let e = EntryRec {
            id: new_id(),
            kind: "reply".into(),
            target: EntryTarget::Entry {
                entry: parent.id.clone(),
            },
            author: author.clone(),
            name: pseudonym(&pid),
            public_id: pid,
            role: "user".into(),
            owner: false,
            rating: None,
            title: None,
            text: Some(text),
            lang: clean_lang(b.lang.as_deref()),
            created: ctx.now(),
            edited: None,
            installed: None,
            state: if f.moderation() == "pre" {
                "pending"
            } else {
                "published"
            }
            .into(),
            helpful: 0,
            reports: 0,
            parent: Some(parent.id.clone()),
            orphaned: false,
        };
        save(&ctx, &e, true)?;
        if parent.author != author {
            push_notice(&ctx, &parent.author, "feedback.reply", "entry", &parent.id)?;
        }
        Ok(to_entry(&ctx, &e, true, false))
    })();
    match r {
        Ok(v) => json_reply(StatusCode::CREATED, &v, false),
        Err(e) => e.into_response(),
    }
}

/// Store reply (role `publisher`), from `admin@1`.
pub fn publisher_reply(
    ctx: &FsipContext,
    parent_id: &str,
    text: &str,
    name: &str,
) -> ApiResult<EntryRec> {
    let f = manifest(ctx)?;
    if f.replies() == "none" {
        return Err(ApiError::Forbidden("replies: none".into()));
    }
    let parent = load(ctx, parent_id)?.ok_or(ApiError::NotFound)?;
    if parent.kind == "reply" {
        return Err(ApiError::InvalidRequest("depth 1".into()));
    }
    let text = clean_text(text, MAX_COMMENT_CHARS, true)?;
    let e = EntryRec {
        id: new_id(),
        kind: "reply".into(),
        target: EntryTarget::Entry {
            entry: parent.id.clone(),
        },
        author: "publisher".into(),
        public_id: "u_publisher".into(),
        name: sanitize_line(name, MAX_NAME_CHARS),
        role: "publisher".into(),
        owner: false,
        rating: None,
        title: None,
        text: Some(text),
        lang: None,
        created: ctx.now(),
        edited: None,
        installed: None,
        state: "published".into(),
        helpful: 0,
        reports: 0,
        parent: Some(parent.id.clone()),
        orphaned: false,
    };
    save(ctx, &e, true)?;
    push_notice(
        ctx,
        &parent.author,
        "feedback.publisher_reply",
        "entry",
        &parent.id,
    )?;
    Ok(e)
}

/// `PUT {me}/feedback/entries/{id}`: change one's own comment or reply.
pub async fn put_entry(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let r = (|| -> ApiResult<_> {
        let (f, author, b) = write_prelude(&ctx, &who, &parts, &body)?;
        let mut e = load(&ctx, &id)?
            .filter(|e| e.author == author && e.kind != "review")
            .ok_or(ApiError::NotFound)?;
        if e.state == "removed" {
            return Err(ApiError::Forbidden("removed".into()));
        }
        e.text = Some(clean_text(&b.text, f.limit(TextKind::Comment), true)?);
        e.edited = Some(ctx.now());
        if f.moderation() == "pre" {
            e.state = "pending".into();
        }
        save(&ctx, &e, false)?;
        Ok(to_entry(&ctx, &e, true, false))
    })();
    match r {
        Ok(v) => json_reply(StatusCode::OK, &v, false),
        Err(e) => e.into_response(),
    }
}

/// `DELETE {me}/feedback/entries/{id}`.
pub async fn delete_entry(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(id): Path<String>,
) -> Response {
    let r = (|| -> ApiResult<_> {
        let author = crate::feedback::author_key(&ctx, &who.sub)?;
        let e = load(&ctx, &id)?
            .filter(|e| e.author == author)
            .ok_or(ApiError::NotFound)?;
        if let EntryTarget::Item { item } = &e.target {
            ctx.stores
                .docs
                .doc_delete(NS_REVIEW, &format!("{item}|{author}"))?;
        }
        delete_entry_rec(&ctx, &id)
    })();
    match r {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

fn set_helpful(
    ctx: &FsipContext,
    who: &Authenticated,
    parts: &Parts,
    id: &str,
    on: bool,
) -> ApiResult<u64> {
    let f = manifest(ctx)?;
    if f.helpful != Some(true) {
        return Err(ApiError::NotFound);
    }
    let ip = client_ip(parts, &ctx.settings.trusted_proxies);
    ctx.limiter
        .check_account_and_ip(Scope::FeedbackRead, &who.sub, &ip, ctx.now_ms())?;
    let author = crate::feedback::author_key(ctx, &who.sub)?;
    let mut e = load(ctx, id)?
        .filter(|e| e.state == "published")
        .ok_or(ApiError::NotFound)?;
    if e.author == author {
        return Err(ApiError::Forbidden("own entry".into()));
    }
    let d = ctx.stores.docs.as_ref();
    let key = format!("{id}|{author}");
    let changed = if on {
        hourly(ctx, &author, "helpful", HOURLY_HELPFUL)?;
        d.doc_put_new(NS_HELPFUL, &key, b"1")?
    } else {
        d.doc_delete(NS_HELPFUL, &key)?
    };
    if changed {
        // Count from the index (who marked something reveals no answer).
        e.helpful = d.doc_list(NS_HELPFUL, &format!("{id}|"))?.len() as u64;
        save(ctx, &e, false)?;
    }
    Ok(e.helpful)
}

/// `PUT {me}/feedback/entries/{id}/helpful`.
pub async fn put_helpful(
    State(ctx): State<Ctx>,
    who: Authenticated,
    parts: Parts,
    Path(id): Path<String>,
) -> Response {
    match set_helpful(&ctx, &who, &parts, &id, true) {
        Ok(n) => json_reply(StatusCode::OK, &serde_json::json!({"helpful": n}), false),
        Err(e) => e.into_response(),
    }
}

/// `DELETE {me}/feedback/entries/{id}/helpful`.
pub async fn delete_helpful(
    State(ctx): State<Ctx>,
    who: Authenticated,
    parts: Parts,
    Path(id): Path<String>,
) -> Response {
    match set_helpful(&ctx, &who, &parts, &id, false) {
        Ok(n) => json_reply(StatusCode::OK, &serde_json::json!({"helpful": n}), false),
        Err(e) => e.into_response(),
    }
}

/// `GET {me}/feedback/mine`.
pub async fn get_all_mine(State(ctx): State<Ctx>, who: Authenticated) -> Response {
    let r = (|| -> ApiResult<_> {
        let author = crate::feedback::author_key(&ctx, &who.sub)?;
        let d = ctx.stores.docs.as_ref();
        let mut entries = Vec::new();
        for (_, id) in list_json::<String>(d, NS_AUTHOR, &format!("{author}|"))? {
            if let Some(e) = load(&ctx, &id)? {
                entries.push(to_entry(&ctx, &e, true, false));
            }
        }
        let helpful = d
            .doc_list(NS_HELPFUL, "")?
            .into_iter()
            .filter_map(|(k, _)| k.strip_suffix(&format!("|{author}")).map(str::to_owned))
            .collect();
        Ok(MyFeedback { entries, helpful })
    })();
    match r {
        Ok(v) => json_reply(StatusCode::OK, &v, false),
        Err(e) => e.into_response(),
    }
}

/// Deletes all posts and marks of an author (`erase`, account deletion); count.
pub fn erase_author(ctx: &FsipContext, author: &str) -> ApiResult<u64> {
    let d = ctx.stores.docs.as_ref();
    let mut n = 0;
    for (_, id) in list_json::<String>(d, NS_AUTHOR, &format!("{author}|"))? {
        delete_entry_rec(ctx, &id)?;
        n += 1;
    }
    for (k, _) in d.doc_list(NS_REVIEW, "")? {
        if k.ends_with(&format!("|{author}")) {
            d.doc_delete(NS_REVIEW, &k)?;
        }
    }
    for (k, _) in d.doc_list(NS_HELPFUL, "")? {
        if k.ends_with(&format!("|{author}")) {
            if let Some((entry, _)) = k.split_once('|') {
                d.doc_delete(NS_HELPFUL, &k)?;
                if let Some(mut e) = load(ctx, entry)? {
                    e.helpful = e.helpful.saturating_sub(1);
                    save(ctx, &e, false)?;
                }
            }
            n += 1;
        }
    }
    Ok(n)
}

// ---------------------------------------------------------------------------
// Decisions and appeals (spec §16 "Decision", DSA Art. 17, 20)
// ---------------------------------------------------------------------------

/// Creates a decision (from `admin@1`). Without `ground`, `reference`, `facts` → 400.
pub fn decide(ctx: &FsipContext, entry_id: &str, req: &DecisionRequest) -> ApiResult<Decision> {
    let mut e = load(ctx, entry_id)?.ok_or(ApiError::NotFound)?;
    let now = ctx.now_utc();
    let d = Decision {
        id: crate::ids::random_id("d_"),
        decided_at: now,
        subject: DecisionSubject {
            kind: "entry".into(),
            id: e.id.clone(),
        },
        action: req.action.clone(),
        scope: Some("all".into()),
        until: req.until,
        ground: req.ground.clone(),
        reference: sanitize_line(&req.reference, 500),
        facts: sanitize_user_text(&req.facts, true, MAX_COMMENT_CHARS),
        source: req
            .source
            .clone()
            .unwrap_or_else(|| "own_initiative".into()),
        automated_detection: req.automated_detection,
        automated_decision: false,
        redress: Some(Redress {
            appeal_until: Some(now.plus_seconds(APPEAL_DAYS * 86_400)),
            out_of_court_url: None,
            court: Some(true),
        }),
        appeal: Some(AppealInfo {
            state: "none".into(),
            reason: None,
        }),
    };
    d.validate()
        .map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
    let prior = e.state.clone();
    match d.action.as_str() {
        "removed" => e.state = "removed".into(),
        "visibility_restricted" | "edit_required" => e.state = "restricted".into(),
        "posting_suspended" | "account_restricted" => {
            let until = d.until.map(|u| u.unix()).unwrap_or(i64::MAX);
            put_json(ctx.stores.docs.as_ref(), NS_BLOCK, &e.author, &until)?;
        }
        _ => {}
    }
    save(ctx, &e, false)?;
    let rec = DecisionRec {
        decision: d.clone(),
        appeal_text: None,
        prior_state: Some(prior),
    };
    if !e.orphaned && e.role == "user" {
        put_json(
            ctx.stores.docs.as_ref(),
            NS_DECISION,
            &format!("{}|{}", e.author, d.id),
            &rec,
        )?;
        put_json(
            ctx.stores.docs.as_ref(),
            NS_DECISION_INDEX,
            &d.id,
            &e.author,
        )?;
        push_notice(ctx, &e.author, "feedback.decision", "decision", &d.id)?;
    }
    Ok(d)
}

/// Approves an entry (`pending` → `published`) or "Keep" after reports.
pub fn keep(ctx: &FsipContext, entry_id: &str) -> ApiResult<EntryRec> {
    let mut e = load(ctx, entry_id)?.ok_or(ApiError::NotFound)?;
    if e.state == "pending" || e.state == "published" {
        e.state = "published".into();
    }
    e.reports = 0;
    save(ctx, &e, false)?;
    Ok(e)
}

/// `GET {me}/feedback/decisions`.
pub async fn get_decisions(State(ctx): State<Ctx>, who: Authenticated) -> Response {
    let r = (|| -> ApiResult<_> {
        let author = crate::feedback::author_key(&ctx, &who.sub)?;
        let mut decisions: Vec<Decision> =
            list_json::<DecisionRec>(ctx.stores.docs.as_ref(), NS_DECISION, &format!("{author}|"))?
                .into_iter()
                .map(|(_, r)| r.decision)
                .collect();
        decisions.sort_by_key(|d| std::cmp::Reverse(d.decided_at));
        Ok(DecisionList { decisions })
    })();
    match r {
        Ok(v) => json_reply(StatusCode::OK, &v, false),
        Err(e) => e.into_response(),
    }
}

/// `POST {me}/feedback/decisions/{id}/appeal` with `{"text"}`.
pub async fn post_appeal(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let r = (|| -> ApiResult<_> {
        check_body(&parts, &body)?;
        let b: TextBody =
            serde_json::from_slice(&body).map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
        let text = clean_text(&b.text, MAX_COMMENT_CHARS, true)?;
        let author = crate::feedback::author_key(&ctx, &who.sub)?;
        let key = format!("{author}|{id}");
        let d = ctx.stores.docs.as_ref();
        let mut rec: DecisionRec = get_json(d, NS_DECISION, &key)?.ok_or(ApiError::NotFound)?;
        let until = rec.decision.redress.as_ref().and_then(|r| r.appeal_until);
        if until.is_some_and(|u| ctx.now_utc() > u) {
            return Err(ApiError::Forbidden("appeal period over".into()));
        }
        if rec
            .decision
            .appeal
            .as_ref()
            .is_some_and(|a| a.state != "none")
        {
            return Err(ApiError::InvalidRequest("appeal exists".into()));
        }
        rec.decision.appeal = Some(AppealInfo {
            state: "received".into(),
            reason: None,
        });
        rec.appeal_text = Some(text);
        put_json(d, NS_DECISION, &key, &rec)?;
        Ok(rec.decision)
    })();
    match r {
        Ok(v) => json_reply(StatusCode::OK, &v, false),
        Err(e) => e.into_response(),
    }
}

/// Open appeals (operator).
pub fn appeals(ctx: &FsipContext) -> ApiResult<Vec<(DecisionRec, Option<EntryRec>)>> {
    let mut out = Vec::new();
    for (_, r) in list_json::<DecisionRec>(ctx.stores.docs.as_ref(), NS_DECISION, "")? {
        if r.decision
            .appeal
            .as_ref()
            .is_some_and(|a| a.state == "received")
        {
            let e = load(ctx, &r.decision.subject.id)?;
            out.push((r, e));
        }
    }
    Ok(out)
}

/// Decides on an appeal: `upheld` or `reversed` (restores the post
/// and lifts blocks).
pub fn resolve_appeal(
    ctx: &FsipContext,
    decision_id: &str,
    outcome: &str,
    reason: &str,
) -> ApiResult<Decision> {
    if !matches!(outcome, "upheld" | "reversed") || reason.trim().is_empty() {
        return Err(ApiError::InvalidRequest(
            "outcome upheld|reversed, reason".into(),
        ));
    }
    let d = ctx.stores.docs.as_ref();
    let author: String = get_json(d, NS_DECISION_INDEX, decision_id)?.ok_or(ApiError::NotFound)?;
    let key = format!("{author}|{decision_id}");
    let mut rec: DecisionRec = get_json(d, NS_DECISION, &key)?.ok_or(ApiError::NotFound)?;
    rec.decision.appeal = Some(AppealInfo {
        state: outcome.into(),
        reason: Some(sanitize_user_text(reason, true, MAX_COMMENT_CHARS)),
    });
    if outcome == "reversed" {
        if let Some(mut e) = load(ctx, &rec.decision.subject.id)? {
            e.state = rec
                .prior_state
                .clone()
                .unwrap_or_else(|| "published".into());
            save(ctx, &e, false)?;
        }
        if matches!(
            rec.decision.action.as_str(),
            "posting_suspended" | "account_restricted"
        ) {
            d.doc_delete(NS_BLOCK, &author)?;
        }
    }
    put_json(d, NS_DECISION, &key, &rec)?;
    push_notice(ctx, &author, "feedback.decision", "decision", decision_id)?;
    Ok(rec.decision)
}

/// Numbers for a transparency report.
pub fn stats(ctx: &FsipContext) -> ApiResult<serde_json::Value> {
    let d = ctx.stores.docs.as_ref();
    let mut by_action = std::collections::BTreeMap::<String, u64>::new();
    let mut by_ground = std::collections::BTreeMap::<String, u64>::new();
    let (mut appeals, mut reversed, mut automated) = (0u64, 0u64, 0u64);
    for (_, r) in list_json::<DecisionRec>(d, NS_DECISION, "")? {
        *by_action.entry(r.decision.action.clone()).or_default() += 1;
        *by_ground.entry(r.decision.ground.clone()).or_default() += 1;
        if r.decision.automated_detection {
            automated += 1;
        }
        match r.decision.appeal.as_ref().map(|a| a.state.as_str()) {
            Some("received" | "upheld") => appeals += 1,
            Some("reversed") => {
                appeals += 1;
                reversed += 1;
            }
            _ => {}
        }
    }
    let entries: Vec<(String, EntryRec)> = list_json(d, NS_ENTRY, "")?;
    let mut by_state = std::collections::BTreeMap::<String, u64>::new();
    for (_, e) in &entries {
        *by_state.entry(e.state.clone()).or_default() += 1;
    }
    let reports = ctx.stores.reports.list(10_000)?.len();
    Ok(serde_json::json!({
        "entries": entries.len(), "entries_by_state": by_state,
        "reports": reports, "decisions_by_action": by_action, "decisions_by_ground": by_ground,
        "automated_detection": automated, "appeals": appeals, "appeals_reversed": reversed,
    }))
}

/// List for moderation (operator): all posts with their state, reports first.
pub fn queue(ctx: &FsipContext, state: Option<&str>) -> ApiResult<Vec<EntryRec>> {
    let mut all: Vec<EntryRec> = list_json::<EntryRec>(ctx.stores.docs.as_ref(), NS_ENTRY, "")?
        .into_iter()
        .map(|(_, e)| e)
        .filter(|e| match state {
            Some("reported") => e.reports > 0,
            Some(s) => e.state == s,
            None => true,
        })
        .collect();
    all.sort_by(|a, b| b.reports.cmp(&a.reports).then(b.created.cmp(&a.created)));
    all.truncate(500);
    Ok(all)
}

/// Counts a report about a post (from `reports`).
pub fn count_report(ctx: &FsipContext, entry_id: &str) -> ApiResult<()> {
    if let Some(mut e) = load(ctx, entry_id)? {
        e.reports = e.reports.saturating_add(1);
        save(ctx, &e, false)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// notices@1
// ---------------------------------------------------------------------------

/// Creates a notice (without text). At most 500 per account; the oldest gives way.
pub fn push_notice(
    ctx: &FsipContext,
    author: &str,
    kind: &str,
    to: &str,
    id: &str,
) -> ApiResult<()> {
    if author.is_empty() || author == "publisher" {
        return Ok(());
    }
    let d = ctx.stores.docs.as_ref();
    let seq: u64 = get_json(d, NS_NOTICE_SEQ, author)?.unwrap_or(0) + 1;
    put_json(d, NS_NOTICE_SEQ, author, &seq)?;
    let n = Notice {
        id: format!("n_{seq}"),
        kind: kind.into(),
        created_at: ctx.now_utc(),
        target: NoticeRef {
            to: to.into(),
            id: Some(id.into()),
            item: None,
            feed: None,
            post: None,
        },
    };
    put_json(d, NS_NOTICE, &format!("{author}|{seq:012}"), &n)?;
    let all = d.doc_list(NS_NOTICE, &format!("{author}|"))?;
    if all.len() > fsip_protocol::notices::MAX_PER_ACCOUNT {
        for (k, _) in all
            .iter()
            .take(all.len() - fsip_protocol::notices::MAX_PER_ACCOUNT)
        {
            d.doc_delete(NS_NOTICE, k)?;
        }
    }
    Ok(())
}

/// Notice to an account (from orders, entitlements).
pub fn notify_sub(ctx: &FsipContext, sub: &str, kind: &str, to: &str, id: &str) -> ApiResult<()> {
    let author = crate::feedback::author_key(ctx, sub)?;
    push_notice(ctx, &author, kind, to, id)?;
    // Live notice only to this account (`{me}/events`), without content.
    ctx.events.publish(
        Some(sub),
        fsip_protocol::EventName::Unknown("notices.changed".into()),
        fsip_protocol::EventData {
            seq: notices_seq(ctx, sub),
            ..Default::default()
        },
    );
    Ok(())
}

/// State of an account's notices (`notices_seq`).
pub fn notices_seq(ctx: &FsipContext, sub: &str) -> Option<u64> {
    let author = crate::feedback::author_key(ctx, sub).ok()?;
    get_json(ctx.stores.docs.as_ref(), NS_NOTICE_SEQ, &author)
        .ok()
        .flatten()
}

/// Parameters of `GET {me}/notices`.
#[derive(Debug, Default, Deserialize)]
pub struct NoticeQuery {
    after: Option<String>,
    limit: Option<usize>,
}

/// `GET {me}/notices?after=&limit=`.
pub async fn get_notices(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Query(q): Query<NoticeQuery>,
) -> Response {
    let r = (|| -> ApiResult<_> {
        ctx.limiter
            .check(Scope::Me, &format!("sub:{}", who.sub), ctx.now_ms())?;
        let author = crate::feedback::author_key(&ctx, &who.sub)?;
        let after: u64 = q
            .after
            .as_deref()
            .map(|c| {
                c.parse()
                    .map_err(|_| ApiError::InvalidRequest("after".into()))
            })
            .transpose()?
            .unwrap_or(0);
        let limit = q.limit.unwrap_or(50).clamp(1, 100);
        let all: Vec<(String, Notice)> =
            list_json(ctx.stores.docs.as_ref(), NS_NOTICE, &format!("{author}|"))?;
        let mut rest = all.into_iter().filter_map(|(k, n)| {
            let seq: u64 = k.rsplit('|').next()?.parse().ok()?;
            (seq > after).then_some((seq, n))
        });
        let page: Vec<(u64, Notice)> = rest.by_ref().take(limit).collect();
        let more = rest.next().is_some();
        let cursor = page.last().map(|(s, _)| s.to_string());
        Ok(NoticeList {
            notices: page.into_iter().map(|(_, n)| n).collect(),
            cursor,
            more,
        })
    })();
    match r {
        Ok(v) => json_reply(StatusCode::OK, &v, false),
        Err(e) => e.into_response(),
    }
}
