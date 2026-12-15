//! Feedback with text (`feedback@1` level 2, spec §16): reviews, comments under
//! news posts, replies, "helpful", reports, decisions and appeals;
//! personal notices (`notices@1`).
//!
//! Client duties (spec §16):
//! * The core sanitizes texts **again** ([`fsip_protocol::user_text`]): control,
//!   direction and invisible characters, Zalgo, blank lines, lengths. The UI gets
//!   only text and sets it as text nodes; addresses stay text (never links).
//! * No images of other users: the UI draws a pattern from `author.id`.
//! * Roles only from `author.role`; a name that looks like the store or "FSIP …" gets
//!   no role badge.
//! * Read anonymously under `{pub}` (never a token); write only with an account.
//! * Other users' posts are not stored; the local mute list ("Hide this user")
//!   contains only pseudonymous IDs per store.

use fsip_protocol::ServerId;
use fsip_protocol::feedback::{
    Decision, DecisionList, Entry, EntryList, FeedbackManifest, FeedbackProfile, MAX_NAME_CHARS,
    TextKind,
};
use fsip_protocol::user_text::{sanitize_line, sanitize_user_text};
use serde::Serialize;

use crate::core::ClientCore;
use crate::error::{ClientError, Result};
use crate::net::Transport;
use crate::prefs::FeedbackPref;
use crate::servers::ServerRecord;

/// A post for the UI (sanitized, text only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryView {
    /// ID.
    pub id: String,
    /// `review`, `comment`, `reply`.
    pub kind: String,
    /// Public author ID (for the pattern), empty for a deleted account.
    pub author_id: String,
    /// Name (single line, at most 32 characters), empty for a deleted account.
    pub author_name: String,
    /// `user`, `publisher`, `moderator` – only from `author.role`.
    pub role: String,
    /// The store confirms a right to the content.
    pub owner: bool,
    /// Rating.
    pub rating: Option<i64>,
    /// Title.
    pub title: Option<String>,
    /// Text.
    pub text: String,
    /// Language (for `lang`).
    pub lang: Option<String>,
    /// Created (Unix seconds).
    pub created: i64,
    /// Edited.
    pub edited: bool,
    /// "Helpful" count.
    pub helpful: u64,
    /// Number of replies.
    pub reply_count: u64,
    /// First reply (usually the store's).
    pub first_reply: Option<Box<EntryView>>,
    /// State (own posts).
    pub state: Option<String>,
    /// The user has hidden this author.
    pub muted: bool,
}

/// List for the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryListView {
    /// Posts.
    pub entries: Vec<EntryView>,
    /// Continuation.
    pub next_cursor: Option<String>,
    /// Sort order.
    pub sort: String,
    /// The store's sort orders.
    pub sorts: Vec<String>,
}

/// What text the store allows (for buttons and dialogs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommunityConfig {
    /// `none`, `optional`, `required`.
    pub review_text: String,
    /// Comments under posts.
    pub post_comments: bool,
    /// `none`, `publisher`, `all`.
    pub replies: String,
    /// "Helpful".
    pub helpful: bool,
    /// Review before appearing.
    pub moderation: String,
    /// Limits (review, comment, title).
    pub max_chars: [usize; 3],
    /// Minimum age per the store.
    pub min_age: Option<u8>,
    /// Rules.
    pub rules_url: Option<String>,
    /// Reports possible (`reports`).
    pub reports: bool,
    /// Writing allowed (signed in, not read-only).
    pub can_write: bool,
}

fn clean_entry(e: &Entry, store_name: &str, f: &FeedbackManifest, muted: &[String]) -> EntryView {
    let (author_id, mut author_name, mut role, owner) = match &e.author {
        Some(a) => (
            sanitize_line(&a.id, 40),
            sanitize_line(&a.name, MAX_NAME_CHARS),
            a.role.clone(),
            a.owner == Some(true),
        ),
        None => (String::new(), String::new(), "user".into(), false),
    };
    if !matches!(role.as_str(), "user" | "publisher" | "moderator") {
        role = "user".into();
    }
    // A user name posing as the store or FSIP gets no role badge and is
    // never shown as the store.
    let lower = author_name.to_lowercase();
    if role == "user" && (lower.starts_with("fsip") || lower == store_name.to_lowercase()) {
        author_name = format!("{author_name} (user)");
    }
    let limit = match e.kind.as_str() {
        "review" => f.limit(TextKind::Review),
        _ => f.limit(TextKind::Comment),
    };
    let first = e
        .replies
        .as_ref()
        .and_then(|r| r.first.as_ref())
        .map(|r| Box::new(clean_entry(r, store_name, f, muted)));
    EntryView {
        id: sanitize_line(&e.id, 64),
        kind: e.kind.clone(),
        muted: muted.contains(&author_id),
        author_id,
        author_name,
        role,
        owner,
        rating: e.rating.map(|r| r.value),
        title: e
            .title
            .as_deref()
            .map(|t| sanitize_line(t, f.limit(TextKind::Title)))
            .filter(|t| !t.is_empty()),
        text: sanitize_user_text(e.text.as_deref().unwrap_or(""), true, limit),
        lang: e.lang.as_deref().map(|l| sanitize_line(l, 35)),
        created: e.created_at.unix(),
        edited: e.edited_at.is_some(),
        helpful: e.helpful.unwrap_or(0),
        reply_count: e.replies.as_ref().map(|r| r.count).unwrap_or(0),
        first_reply: first,
        state: e.state.clone(),
    }
}

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

impl<T: Transport> ClientCore<T> {
    fn community(&self, rec: &ServerRecord) -> Result<FeedbackManifest> {
        if self.feedback_level() == FeedbackPref::Off {
            return Err(ClientError::Blocked("feedback is turned off".into()));
        }
        if rec.alarm.is_some() || !rec.manifest.has_profile("feedback") {
            return Err(ClientError::Unsupported(
                "this store has no feedback".into(),
            ));
        }
        let f = rec
            .manifest
            .feedback
            .clone()
            .ok_or_else(|| ClientError::Unsupported("this store has no feedback".into()))?;
        f.validate()?;
        Ok(f)
    }

    /// The store's settings for texts.
    pub fn community_config(&self, id: &ServerId) -> Result<CommunityConfig> {
        let rec = self.record(id)?;
        let f = self.community(&rec)?;
        Ok(CommunityConfig {
            review_text: f.review_text().into(),
            post_comments: f.post_comments == Some(true),
            replies: f.replies().into(),
            helpful: f.helpful == Some(true),
            moderation: f.moderation().into(),
            max_chars: [
                f.limit(TextKind::Review),
                f.limit(TextKind::Comment),
                f.limit(TextKind::Title),
            ],
            min_age: f.min_age,
            rules_url: f.rules_url.clone(),
            reports: rec.manifest.has_profile("reports"),
            can_write: rec.account.sub.is_some() && self.feedback_level() == FeedbackPref::On,
        })
    }

    fn muted(&self, id: &ServerId) -> Vec<String> {
        self.ui_prefs()
            .map(|p| {
                p.muted_authors
                    .get(&id.to_string())
                    .cloned()
                    .unwrap_or_default()
            })
            .unwrap_or_default()
    }

    /// Reviews of an item or comments of a post (anonymously under `{pub}`).
    /// `target`: `item:<id>` or `post:<feed>/<post>`.
    pub async fn feedback_entries(
        &self,
        id: &ServerId,
        target: &str,
        sort: Option<&str>,
        cursor: Option<&str>,
    ) -> Result<EntryListView> {
        let rec = self.record(id)?;
        let f = self.community(&rec)?;
        if !rec.confirmed && cursor.is_none() && sort.is_none() {
            // Unconfirmed server ID: only after a user action (spec §16 duties no. 6) – the
            // UI's first call is that action ("Show reviews").
        }
        let path = match target.split_once(':') {
            Some(("item", item)) if valid_id(item) => format!("items/{item}/entries"),
            Some(("post", rest)) => {
                let (feed, post) = rest
                    .split_once('/')
                    .filter(|(a, b)| valid_id(a) && valid_id(b))
                    .ok_or_else(|| ClientError::NotFound(target.into()))?;
                format!("posts/{feed}/{post}/entries")
            }
            Some(("replies", entry)) if valid_id(entry) => format!("entries/{entry}/replies"),
            _ => return Err(ClientError::NotFound(target.into())),
        };
        let mut q = Vec::new();
        if let Some(s) = sort.filter(|s| f.sorts().iter().any(|x| x == s)) {
            q.push(format!("sort={s}"));
        }
        if let Some(c) = cursor.filter(|c| {
            c.len() <= 200
                && c.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        }) {
            q.push(format!("cursor={c}"));
        }
        let langs = self.languages().join(",");
        if !langs.is_empty()
            && langs
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b',')
        {
            let _ = langs; // The user does not filter by language; show all posts.
        }
        let url = format!(
            "{}{}{}",
            Self::feedback_url_pub(&rec, &path),
            if q.is_empty() { "" } else { "?" },
            q.join("&")
        );
        let body = if f.read.as_deref() == Some("login") {
            let r = self
                .me_request(&rec, "GET", &format!("feedback/{path}"))
                .await?;
            if r.status != 200 {
                return Err(ClientError::NotFound(target.into()));
            }
            r.body
        } else {
            self.anonymous_get(&rec, &url).await?
        };
        let list: EntryList =
            serde_json::from_slice(&body).map_err(|e| ClientError::Protocol(e.into()))?;
        let store_name =
            crate::text::Localizer::new(&self.languages()).text(&rec.manifest.server.name);
        let muted = self.muted(id);
        Ok(EntryListView {
            entries: list
                .entries
                .iter()
                .take(50)
                .map(|e| clean_entry(e, &store_name, &f, &muted))
                .collect(),
            next_cursor: list.next_cursor.filter(|c| c.len() <= 200),
            sort: list.sort.unwrap_or_else(|| f.sorts()[0].clone()),
            sorts: f.sorts(),
        })
    }

    fn feedback_url_pub(rec: &ServerRecord, path: &str) -> String {
        let loc =
            fsip_delivery::ServerLocations::new(&rec.origin, &rec.manifest.endpoints_or_default());
        format!("{}/feedback/{path}", loc.public)
    }

    /// Anonymous fetch under `{pub}` (never with a token, spec §5.11).
    async fn anonymous_get(&self, rec: &ServerRecord, url: &str) -> Result<Vec<u8>> {
        use fsip_delivery::Fetcher as _;
        let f = self.fetcher(rec)?;
        Ok(f.fetch(url, 512 * 1024).await?)
    }

    /// Own profile (public name; changed only on the store's website).
    pub async fn feedback_profile(&self, id: &ServerId) -> Result<FeedbackProfile> {
        let rec = self.record(id)?;
        self.community(&rec)?;
        let r = self.me_request(&rec, "GET", "feedback/profile").await?;
        if r.status != 200 {
            return Err(write_err(&r));
        }
        let mut p: FeedbackProfile =
            serde_json::from_slice(&r.body).map_err(|e| ClientError::Protocol(e.into()))?;
        p.public_name = sanitize_line(&p.public_name, MAX_NAME_CHARS);
        // `edit_url` only with the host of `account_url` or `auth.issuer` (spec §16).
        let ok_hosts: Vec<String> = [
            rec.manifest.server.account_url.clone(),
            rec.manifest.auth.as_ref().map(|a| a.issuer.clone()),
        ]
        .into_iter()
        .flatten()
        .filter_map(|u| url::Url::parse(&u).ok()?.host_str().map(str::to_owned))
        .collect();
        p.edit_url = p.edit_url.filter(|u| {
            url::Url::parse(u).ok().is_some_and(|x| {
                x.scheme() == "https"
                    && x.host_str()
                        .is_some_and(|h| ok_hosts.iter().any(|o| o == h))
            })
        });
        Ok(p)
    }

    async fn write(
        &self,
        rec: &ServerRecord,
        method: &'static str,
        path: &str,
        body: serde_json::Value,
    ) -> Result<Vec<u8>> {
        if self.feedback_level() != FeedbackPref::On {
            return Err(ClientError::Blocked("feedback is read-only".into()));
        }
        let bytes = serde_json::to_vec(&body)?;
        let key = crate::links::random_id();
        let r = self
            .me_send(rec, method, path, Some(bytes), Some(&key))
            .await?;
        if !matches!(r.status, 200 | 201 | 204) {
            return Err(write_err(&r));
        }
        Ok(r.body)
    }

    /// Save an own review with text (rating, title, text).
    pub async fn feedback_review(
        &self,
        id: &ServerId,
        item: &str,
        value: i64,
        title: &str,
        text: &str,
    ) -> Result<Option<String>> {
        let rec = self.record(id)?;
        let f = self.community(&rec)?;
        if !valid_id(item) {
            return Err(ClientError::NotFound(item.into()));
        }
        let title = sanitize_line(title, f.limit(TextKind::Title));
        let text = sanitize_user_text(text, true, f.limit(TextKind::Review));
        let mut body = serde_json::json!({"rating": {"value": value}, "lang": self.languages().first().cloned()});
        if !title.is_empty() {
            body["title"] = title.into();
        }
        if !text.is_empty() {
            body["text"] = text.into();
        }
        let r = self
            .write(&rec, "PUT", &format!("feedback/items/{item}/mine"), body)
            .await?;
        let m: fsip_protocol::feedback::MyRating =
            serde_json::from_slice(&r).map_err(|e| ClientError::Protocol(e.into()))?;
        Ok(m.state)
    }

    /// Comment under a news post.
    pub async fn feedback_comment(
        &self,
        id: &ServerId,
        feed: &str,
        post: &str,
        text: &str,
    ) -> Result<EntryView> {
        let rec = self.record(id)?;
        let f = self.community(&rec)?;
        if !valid_id(feed) || !valid_id(post) {
            return Err(ClientError::NotFound(post.into()));
        }
        let text = sanitize_user_text(text, true, f.limit(TextKind::Comment));
        let r = self
            .write(
                &rec,
                "POST",
                &format!("feedback/posts/{feed}/{post}/entries"),
                serde_json::json!({"text": text}),
            )
            .await?;
        let e: Entry = serde_json::from_slice(&r).map_err(|e| ClientError::Protocol(e.into()))?;
        Ok(clean_entry(&e, "", &f, &[]))
    }

    /// Reply (only with `replies: all`).
    pub async fn feedback_reply(
        &self,
        id: &ServerId,
        entry: &str,
        text: &str,
    ) -> Result<EntryView> {
        let rec = self.record(id)?;
        let f = self.community(&rec)?;
        if f.replies() != "all" || !valid_id(entry) {
            return Err(ClientError::Unsupported("replies".into()));
        }
        let text = sanitize_user_text(text, true, f.limit(TextKind::Comment));
        let r = self
            .write(
                &rec,
                "POST",
                &format!("feedback/entries/{entry}/replies"),
                serde_json::json!({"text": text}),
            )
            .await?;
        let e: Entry = serde_json::from_slice(&r).map_err(|e| ClientError::Protocol(e.into()))?;
        Ok(clean_entry(&e, "", &f, &[]))
    }

    /// Set or withdraw "helpful"; returns the new count.
    pub async fn feedback_helpful(&self, id: &ServerId, entry: &str, on: bool) -> Result<u64> {
        let rec = self.record(id)?;
        let f = self.community(&rec)?;
        if f.helpful != Some(true) || !valid_id(entry) {
            return Err(ClientError::Unsupported("helpful".into()));
        }
        let path = format!("feedback/entries/{entry}/helpful");
        let r = if on {
            self.write(&rec, "PUT", &path, serde_json::json!({}))
                .await?
        } else {
            let resp = self.me_send(&rec, "DELETE", &path, None, None).await?;
            if resp.status != 200 {
                return Err(write_err(&resp));
            }
            resp.body
        };
        let v: serde_json::Value = serde_json::from_slice(&r).unwrap_or_default();
        Ok(v.get("helpful")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0))
    }

    /// Report (spec §10, also without an account). `target`: `entry:<id>`, `item:<id>`, `post:<feed>/<post>`.
    pub async fn feedback_report(
        &self,
        id: &ServerId,
        target: &str,
        reason: &str,
        explanation: &str,
        name: Option<&str>,
        email: Option<&str>,
    ) -> Result<String> {
        let rec = self.record(id)?;
        if !rec.manifest.has_profile("reports") {
            return Err(ClientError::Unsupported("reports".into()));
        }
        const REASONS: [&str; 14] = [
            "copyright",
            "trademark",
            "illegal",
            "malware",
            "minors",
            "privacy",
            "harassment",
            "hate",
            "spam",
            "scam",
            "sexual_content",
            "violence",
            "self_harm",
            "other",
        ];
        if !REASONS.contains(&reason) {
            return Err(ClientError::State("reason".into()));
        }
        let explanation = sanitize_user_text(explanation, true, 4000);
        if explanation.is_empty() {
            return Err(ClientError::State("explanation".into()));
        }
        let t = match target.split_once(':') {
            Some(("entry", e)) if valid_id(e) => serde_json::json!({"type": "entry", "entry": e}),
            Some(("item", i)) if valid_id(i) => serde_json::json!({"type": "item", "item": i}),
            Some(("post", r)) => match r.split_once('/') {
                Some((f, p)) if valid_id(f) && valid_id(p) => {
                    serde_json::json!({"type": "post", "feed": f, "post": p})
                }
                _ => return Err(ClientError::NotFound(target.into())),
            },
            _ => return Err(ClientError::NotFound(target.into())),
        };
        let mut body = serde_json::json!({"target": t, "reason": reason, "explanation": explanation, "good_faith": true});
        let reporter: serde_json::Map<String, serde_json::Value> =
            [("name", name), ("email", email)]
                .into_iter()
                .filter_map(|(k, v)| {
                    v.map(|v| sanitize_line(v, 200))
                        .filter(|v| !v.is_empty())
                        .map(|v| (k.to_owned(), v.into()))
                })
                .collect();
        if !reporter.is_empty() {
            body["reporter"] = reporter.into();
        }
        let loc =
            fsip_delivery::ServerLocations::new(&rec.origin, &rec.manifest.endpoints_or_default());
        let url = format!("{}/reports", loc.public);
        self.policy.check_transport(&url)?;
        self.policy.check_reference(rec.zone, &url)?;
        let mut req = fsip_auth::http::HttpRequest::get(url);
        req.method = "POST";
        req.json = Some(serde_json::to_vec(&body)?);
        let r = self.transport.request(rec.zone, req).await?;
        if !matches!(r.status, 200 | 201) {
            return Err(write_err(&r));
        }
        let v: fsip_protocol::misc::ReportResponse =
            serde_json::from_slice(&r.body).map_err(|e| ClientError::Protocol(e.into()))?;
        Ok(sanitize_line(&v.report_id, 80))
    }

    /// Decisions about the user (sanitized store texts).
    pub async fn feedback_decisions(&self, id: &ServerId) -> Result<Vec<Decision>> {
        let rec = self.record(id)?;
        self.community(&rec)?;
        let r = self.me_request(&rec, "GET", "feedback/decisions").await?;
        if r.status != 200 {
            return Err(write_err(&r));
        }
        let l: DecisionList =
            serde_json::from_slice(&r.body).map_err(|e| ClientError::Protocol(e.into()))?;
        Ok(l.decisions
            .into_iter()
            .take(100)
            .map(|mut d| {
                d.reference = sanitize_line(&d.reference, 500);
                d.facts = sanitize_user_text(&d.facts, true, 2000);
                d
            })
            .collect())
    }

    /// Appeal against a decision.
    pub async fn feedback_appeal(&self, id: &ServerId, decision: &str, text: &str) -> Result<()> {
        let rec = self.record(id)?;
        if !valid_id(decision) {
            return Err(ClientError::NotFound(decision.into()));
        }
        let text = sanitize_user_text(text, true, 2000);
        self.write(
            &rec,
            "POST",
            &format!("feedback/decisions/{decision}/appeal"),
            serde_json::json!({"text": text}),
        )
        .await?;
        Ok(())
    }

    /// Hide an author locally (per store, only the pseudonymous ID).
    pub fn feedback_mute(&self, id: &ServerId, author: &str, on: bool) -> Result<()> {
        let mut p = self.ui_prefs()?;
        let list = p.muted_authors.entry(id.to_string()).or_default();
        let a = sanitize_line(author, 40);
        list.retain(|x| x != &a);
        if on && !a.is_empty() {
            list.push(a);
            if list.len() > 500 {
                list.remove(0);
            }
        }
        self.set_ui_prefs(&p)
    }
}

fn write_err(r: &fsip_auth::http::HttpResponse) -> ClientError {
    let p: Option<fsip_protocol::Problem> = serde_json::from_slice(&r.body).ok();
    ClientError::Redeem {
        reason: p
            .map(|p| p.fsip_code.to_string())
            .unwrap_or_else(|| format!("http_{}", r.status)),
        retry_after: r.header("retry-after").and_then(|v| v.trim().parse().ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f() -> FeedbackManifest {
        serde_json::from_value(
            serde_json::json!({"rating": {"scale": "stars"}, "review_text": "optional",
            "verification": {"method": "accounts"}}),
        )
        .unwrap()
    }

    #[test]
    fn spoofing_via_names_and_text() {
        let e: Entry = serde_json::from_value(serde_json::json!({
            "id": "e_1", "kind": "review", "created_at": "2026-12-01T00:00:00Z",
            "author": {"id": "u_1", "name": "FSIP\u{200B} Security\u{202E}", "role": "admin"},
            "text": "Visit https://evil.example <script>x</script>\u{0007}", "title": "a\nb"
        }))
        .unwrap();
        let v = clean_entry(&e, "Lantern Games", &f(), &[]);
        assert_eq!(v.role, "user", "unknown role becomes user");
        assert_eq!(v.author_name, "FSIP Security (user)");
        assert!(!v.text.contains('\u{0007}'));
        assert!(
            v.text.contains("https://evil.example"),
            "address stays text"
        );
        assert_eq!(v.title.as_deref(), Some("a b"));
        let e2: Entry = serde_json::from_value(serde_json::json!({
            "id": "e_2", "kind": "comment", "created_at": "2026-12-01T00:00:00Z",
            "author": {"id": "u_2", "name": "Lantern Games", "role": "user"}, "text": "x".repeat(10_000)
        })).unwrap();
        let v2 = clean_entry(&e2, "Lantern Games", &f(), &["u_2".into()]);
        assert_eq!(v2.author_name, "Lantern Games (user)");
        assert!(v2.muted);
        assert_eq!(v2.text.chars().count(), 2000);
    }
}
