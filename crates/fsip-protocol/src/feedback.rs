//! User feedback (`feedback@1`, spec §16, change 2027-01-J).
//!
//! Level 1: **ratings** on a declared scale (`binary`, `stars`, `points`).
//! Level 2 (round 6.8): review text, comments under news posts, replies
//! (`none`, `publisher`, `all`), "helpful", decisions and appeals. All
//! texts are plain text ([`crate::user_text`]).
//!
//! Ratings are third-party statements collected by the store: not signed, never a
//! badge, never compared across servers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::ItemId;
use crate::error::ProtocolError;
use crate::text::LocalizedText;

/// Scale of a rating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    /// Thumbs: `1` for, `0` against.
    Binary,
    /// Stars `1` to `5`.
    Stars,
    /// Points `0` to `10` (with `decimals: 1` tenths `0` to `100`).
    Points,
}

impl Scale {
    /// Name as in the JSON.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Binary => "binary",
            Self::Stars => "stars",
            Self::Points => "points",
        }
    }
}

/// `rating` in the manifest block.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatingConfig {
    /// Scale.
    pub scale: Scale,
    /// Only with `points`: `0` (whole points, default) or `1` (tenths).
    pub decimals: Option<u8>,
    /// Labels: `binary` → `up`, `down`; `stars` → `1`…`5`; `points` → `min`, `max`.
    pub labels: Option<BTreeMap<String, LocalizedText>>,
}

impl RatingConfig {
    /// Smallest and largest allowed value.
    pub fn range(&self) -> (i64, i64) {
        match self.scale {
            Scale::Binary => (0, 1),
            Scale::Stars => (1, 5),
            Scale::Points if self.decimals == Some(1) => (0, 100),
            Scale::Points => (0, 10),
        }
    }

    /// Is `value` on the scale?
    pub fn valid(&self, value: i64) -> bool {
        let (lo, hi) = self.range();
        (lo..=hi).contains(&value)
    }

    /// Number of bars in the distribution (`binary` 2, `stars` 5, `points` 11).
    pub fn buckets(&self) -> usize {
        match self.scale {
            Scale::Binary => 2,
            Scale::Stars => 5,
            Scale::Points => 11,
        }
    }

    /// Bar of a value (with tenths, by whole points).
    pub fn bucket(&self, value: i64) -> usize {
        let v = match (self.scale, self.decimals) {
            (Scale::Stars, _) => value - 1,
            (Scale::Points, Some(1)) => value / 10,
            _ => value,
        };
        usize::try_from(v.max(0)).unwrap_or(0)
    }
}

/// How the store ensures that ratings come from users of the item
/// (Directive 2005/29/EC Art. 7(6)).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verification {
    /// `owners`, `accounts` or `none`.
    pub method: String,
    /// Statement on the store's website (`https`).
    pub info_url: Option<String>,
}

/// `feedback` block in the server manifest (spec §16 "Declaration in the server manifest").
#[skip_serializing_none]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedbackManifest {
    /// Rating (missing = none).
    pub rating: Option<RatingConfig>,
    /// Review text: `none` (default), `optional`, `required` (level 2).
    pub review_text: Option<String>,
    /// Comments under posts (level 2).
    pub post_comments: Option<bool>,
    /// Replies: `none`, `publisher`, `all` (level 2).
    pub replies: Option<String>,
    /// "Helpful" (level 2).
    pub helpful: Option<bool>,
    /// Who may rate: `accounts` (default), `owners`.
    pub who: Option<String>,
    /// Reading: `public` (default), `login`.
    pub read: Option<String>,
    /// Moderation: `post` (default) or `pre` (visible only after approval).
    pub moderation: Option<String>,
    /// Upper limits of text lengths (at most 4,000 / 2,000 / 120).
    pub max_chars: Option<MaxChars>,
    /// Sort orders; the first value is the default.
    pub sorts: Option<Vec<String>>,
    /// Minimum age according to the store (display only; the server must enforce it).
    pub min_age: Option<u8>,
    /// Proof of authenticity (required with `rating`).
    pub verification: Option<Verification>,
    /// Rules for posts and moderation (`https`).
    pub rules_url: Option<String>,
}

impl FeedbackManifest {
    /// Effective `who` (`accounts` or `owners`).
    pub fn who(&self) -> &str {
        self.who.as_deref().unwrap_or("accounts")
    }

    /// Rules from spec §16: scale and labels, `verification` with `rating`, only
    /// `https` URLs, level 2 parts off in this version.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        let bad = |m: &str| Err(ProtocolError::Invalid(format!("feedback: {m}")));
        if let Some(r) = &self.rating {
            if r.decimals.is_some() && r.scale != Scale::Points {
                return bad("decimals only with points");
            }
            if r.decimals.is_some_and(|d| d > 1) {
                return bad("decimals 0 or 1");
            }
            let allowed: &[&str] = match r.scale {
                Scale::Binary => &["up", "down"],
                Scale::Stars => &["1", "2", "3", "4", "5"],
                Scale::Points => &["min", "max"],
            };
            for (k, v) in r.labels.iter().flatten() {
                if !allowed.contains(&k.as_str()) {
                    return bad(&format!("label {k} does not match the scale"));
                }
                let long = match v {
                    LocalizedText::Plain(s) => s.chars().count() > 24,
                    LocalizedText::Map(m) => m.values().any(|s| s.chars().count() > 24),
                };
                if long {
                    return bad("label longer than 24 characters");
                }
            }
            match &self.verification {
                None => return bad("verification missing (required with rating)"),
                Some(v) if !matches!(v.method.as_str(), "owners" | "accounts" | "none") => {
                    return bad("verification.method: owners, accounts, none");
                }
                _ => {}
            }
        }
        if !matches!(self.who(), "accounts" | "owners") {
            return bad("who: accounts, owners");
        }
        if !matches!(self.read.as_deref().unwrap_or("public"), "public" | "login") {
            return bad("read: public, login");
        }
        for u in [
            self.rules_url.as_deref(),
            self.verification
                .as_ref()
                .and_then(|v| v.info_url.as_deref()),
        ]
        .into_iter()
        .flatten()
        {
            if !u.starts_with("https://") || u.len() > 2048 {
                return bad("URLs must be https");
            }
        }
        if !matches!(self.review_text(), "none" | "optional" | "required") {
            return bad("review_text: none, optional, required");
        }
        if self.review_text() != "none" && self.rating.is_none() {
            return bad("review_text needs rating");
        }
        if !matches!(self.replies(), "none" | "publisher" | "all") {
            return bad("replies: none, publisher, all");
        }
        if !matches!(self.moderation(), "post" | "pre") {
            return bad("moderation: post, pre");
        }
        if let Some(m) = &self.max_chars {
            if m.review.is_some_and(|v| v == 0 || v > MAX_REVIEW_CHARS)
                || m.comment.is_some_and(|v| v == 0 || v > MAX_COMMENT_CHARS)
                || m.title.is_some_and(|v| v == 0 || v > MAX_TITLE_CHARS)
            {
                return bad("max_chars above the limits 4000/2000/120");
            }
        }
        if let Some(s) = &self.sorts {
            if s.is_empty() || s.iter().any(|v| !SORTS.contains(&v.as_str())) {
                return bad("sorts: helpful, newest, oldest, rating_high, rating_low");
            }
            if self.helpful != Some(true) && s.iter().any(|v| v == "helpful") {
                return bad("sorts: helpful only with helpful");
            }
        }
        Ok(())
    }

    /// Effective `review_text`.
    pub fn review_text(&self) -> &str {
        self.review_text.as_deref().unwrap_or("none")
    }

    /// Effective `replies`.
    pub fn replies(&self) -> &str {
        self.replies.as_deref().unwrap_or("none")
    }

    /// Effective `moderation`.
    pub fn moderation(&self) -> &str {
        self.moderation.as_deref().unwrap_or("post")
    }

    /// Does the store offer user texts (reviews, comments, user
    /// replies)? Then the operator duties from spec §16 "Law" apply.
    pub fn has_user_text(&self) -> bool {
        self.review_text() != "none" || self.post_comments == Some(true) || self.replies() == "all"
    }

    /// Effective upper limit for a text kind.
    pub fn limit(&self, kind: TextKind) -> usize {
        let m = self.max_chars.unwrap_or_default();
        match kind {
            TextKind::Review => m.review.unwrap_or(MAX_REVIEW_CHARS),
            TextKind::Comment => m.comment.unwrap_or(MAX_COMMENT_CHARS),
            TextKind::Title => m.title.unwrap_or(MAX_TITLE_CHARS),
        }
        .min(match kind {
            TextKind::Review => MAX_REVIEW_CHARS,
            TextKind::Comment => MAX_COMMENT_CHARS,
            TextKind::Title => MAX_TITLE_CHARS,
        })
    }

    /// Sort orders (default: `newest`; with "helpful", `helpful` first).
    pub fn sorts(&self) -> Vec<String> {
        match &self.sorts {
            Some(s) if !s.is_empty() => s.clone(),
            _ if self.helpful == Some(true) => vec!["helpful".into(), "newest".into()],
            _ => vec!["newest".into(), "oldest".into()],
        }
    }
}

/// Upper limit for review texts (characters).
pub const MAX_REVIEW_CHARS: usize = 4000;
/// Upper limit for comments, replies and appeals (characters).
pub const MAX_COMMENT_CHARS: usize = 2000;
/// Upper limit for titles (characters).
pub const MAX_TITLE_CHARS: usize = 120;
/// Upper limit for public names (characters).
pub const MAX_NAME_CHARS: usize = 32;
/// Maximum body size at write endpoints.
pub const MAX_BODY_BYTES: usize = 16 * 1024;
/// Allowed sort orders.
pub const SORTS: [&str; 5] = ["helpful", "newest", "oldest", "rating_high", "rating_low"];

/// Text kind for [`FeedbackManifest::limit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    /// Review.
    Review,
    /// Comment, reply, appeal.
    Comment,
    /// Title.
    Title,
}

/// Upper limits of text lengths.
#[skip_serializing_none]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaxChars {
    /// Review.
    pub review: Option<usize>,
    /// Comment and reply.
    pub comment: Option<usize>,
    /// Title.
    pub title: Option<usize>,
}

/// Summary of an item (`GET {pub}/feedback/summary`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatingSummary {
    /// Item.
    pub item: ItemId,
    /// Number of ratings.
    pub count: u64,
    /// `binary`: number of thumbs up (missing with too few votes).
    pub up: Option<u64>,
    /// `stars`, `points`: mean as a decimal string with one decimal place.
    pub mean: Option<String>,
    /// Distribution (5 or 11 values; missing for `binary`).
    pub dist: Option<Vec<u64>>,
}

/// Response of `GET {pub}/feedback/summary?items=…`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryResponse {
    /// Scale in which the summaries apply.
    pub scale: Scale,
    /// Per item.
    pub summaries: Vec<RatingSummary>,
}

/// Value of a rating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatingValue {
    /// Whole number on the scale.
    pub value: i64,
}

/// Body and response of `PUT`/`GET {me}/feedback/items/{item}/mine`: rating and
/// (level 2) title and text.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MyRating {
    /// Rating.
    pub rating: RatingValue,
    /// Title (level 2).
    pub title: Option<String>,
    /// Text (level 2).
    pub text: Option<String>,
    /// Language (BCP 47).
    pub lang: Option<String>,
    /// State of one's own post (response): `published`, `pending`, `removed`, `restricted`.
    pub state: Option<String>,
    /// ID of the post (response, if text is present).
    pub id: Option<String>,
    /// Unverified client statement about the installed version.
    pub installed: Option<serde_json::Value>,
    /// Time (response).
    pub updated_at: Option<crate::time::UtcTime>,
}

/// Target of a post.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EntryTarget {
    /// Review of an item.
    Item {
        /// Item.
        item: ItemId,
    },
    /// Comment on a news post.
    Post {
        /// Feed.
        feed: String,
        /// Post.
        post: String,
    },
    /// Reply to a post.
    Entry {
        /// Post.
        entry: String,
    },
}

/// Author of a post (public).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryAuthor {
    /// Pseudonymous ID per store (never the `sub`, not derivable from it).
    pub id: String,
    /// Public name (at most 32 characters).
    pub name: String,
    /// `user`, `publisher`, `moderator`.
    pub role: String,
    /// The server confirms an entitlement to the item.
    pub owner: Option<bool>,
}

/// Replies to a post (short form).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryReplies {
    /// Number of published replies.
    pub count: u64,
    /// First reply (usually the store's).
    pub first: Option<Box<Entry>>,
}

/// A post (`review`, `comment`, `reply`, spec §16 "Post").
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// ID.
    pub id: String,
    /// `review`, `comment`, `reply`.
    pub kind: String,
    /// Target.
    pub target: Option<EntryTarget>,
    /// Author; missing = deleted account.
    pub author: Option<EntryAuthor>,
    /// Rating (`review` only).
    pub rating: Option<RatingValue>,
    /// Title (`review` only).
    pub title: Option<String>,
    /// Text.
    pub text: Option<String>,
    /// Language.
    pub lang: Option<String>,
    /// Created.
    pub created_at: crate::time::UtcTime,
    /// Changed.
    pub edited_at: Option<crate::time::UtcTime>,
    /// Unverified statement about the installed version.
    pub installed: Option<serde_json::Value>,
    /// Number of "helpful" marks.
    pub helpful: Option<u64>,
    /// Replies.
    pub replies: Option<EntryReplies>,
    /// State (only in one's own lists and for moderation).
    pub state: Option<String>,
}

/// Response of the read endpoints.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryList {
    /// Posts.
    pub entries: Vec<Entry>,
    /// Opaque continuation value.
    pub next_cursor: Option<String>,
    /// Sort order used.
    pub sort: Option<String>,
}

/// Body for comments and replies.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextBody {
    /// Text.
    pub text: String,
    /// Language.
    pub lang: Option<String>,
}

/// Own profile `GET {me}/feedback/profile`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedbackProfile {
    /// Public name (a pseudonym if none was chosen).
    pub public_name: String,
    /// Own author ID.
    pub author_id: String,
    /// May write.
    pub can_post: bool,
    /// Restricted until.
    pub restricted_until: Option<crate::time::UtcTime>,
    /// Change the name (store website, same host as `account_url` or `auth.issuer`).
    pub edit_url: Option<String>,
}

/// Remedies for a decision.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redress {
    /// Appeal possible until.
    pub appeal_until: Option<crate::time::UtcTime>,
    /// Out-of-court dispute settlement.
    pub out_of_court_url: Option<String>,
    /// Courts available.
    pub court: Option<bool>,
}

/// State of an appeal.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppealInfo {
    /// `none`, `received`, `upheld`, `reversed`.
    pub state: String,
    /// Reasoning of the decision on the appeal.
    pub reason: Option<String>,
}

/// Subject of a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionSubject {
    /// `entry` or `account`.
    #[serde(rename = "type")]
    pub kind: String,
    /// ID.
    pub id: String,
}

/// Decision (spec §16 "Decision", DSA Art. 17).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// ID.
    pub id: String,
    /// Time.
    pub decided_at: crate::time::UtcTime,
    /// Subject.
    pub subject: DecisionSubject,
    /// `removed`, `visibility_restricted`, `edit_required`, `posting_suspended`,
    /// `account_restricted`; for reports also `no_action`.
    pub action: String,
    /// Scope (`all`).
    pub scope: Option<String>,
    /// Limited until.
    pub until: Option<crate::time::UtcTime>,
    /// `illegal` or `terms`.
    pub ground: String,
    /// Legal basis or clause.
    pub reference: String,
    /// Facts.
    pub facts: String,
    /// `notice` or `own_initiative`.
    pub source: String,
    /// Detected automatically.
    pub automated_detection: bool,
    /// Decided automatically.
    pub automated_decision: bool,
    /// Remedies.
    pub redress: Option<Redress>,
    /// Appeal.
    pub appeal: Option<AppealInfo>,
}

/// Allowed measures.
pub const DECISION_ACTIONS: [&str; 5] = [
    "removed",
    "visibility_restricted",
    "edit_required",
    "posting_suspended",
    "account_restricted",
];

impl Decision {
    /// Required fields (spec §16): measure from the list, `ground` `illegal`/`terms`,
    /// `reference` and `facts` not empty, `source` `notice`/`own_initiative`.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        let bad = |m: &str| Err(ProtocolError::Invalid(format!("decision: {m}")));
        if !DECISION_ACTIONS.contains(&self.action.as_str()) && self.action != "no_action" {
            return bad("action");
        }
        if !matches!(self.ground.as_str(), "illegal" | "terms") {
            return bad("ground: illegal, terms");
        }
        if self.reference.trim().is_empty() || self.facts.trim().is_empty() {
            return bad("reference and facts are required");
        }
        if self.reference.chars().count() > 500 || self.facts.chars().count() > MAX_COMMENT_CHARS {
            return bad("reference/facts too long");
        }
        if !matches!(self.source.as_str(), "notice" | "own_initiative") {
            return bad("source: notice, own_initiative");
        }
        Ok(())
    }
}

/// List `GET {me}/feedback/decisions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionList {
    /// Decisions, newest first.
    pub decisions: Vec<Decision>,
}

/// Body of a decision by the operator (`POST {admin}/feedback/{id}/decision`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionRequest {
    /// Measure.
    pub action: String,
    /// `illegal` or `terms`.
    pub ground: String,
    /// Legal basis or clause.
    pub reference: String,
    /// Facts.
    pub facts: String,
    /// `notice` or `own_initiative`.
    pub source: Option<String>,
    /// Limited until (for `posting_suspended`).
    pub until: Option<crate::time::UtcTime>,
    /// Detected automatically.
    #[serde(default)]
    pub automated_detection: bool,
}

/// Own posts `GET {me}/feedback/mine`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MyFeedback {
    /// Own posts with state.
    pub entries: Vec<Entry>,
    /// Posts marked as helpful.
    pub helpful: Vec<String>,
}

/// Maximum number of items per summary query.
pub const MAX_SUMMARY_ITEMS: usize = 50;

/// Mean with one decimal place (rounded, decimal string).
pub fn mean_string(sum: i128, count: u64, tenths: bool) -> Option<String> {
    if count == 0 {
        return None;
    }
    // Exactly one tenth: sum·10 / count, rounded half up.
    let scaled = if tenths { sum } else { sum * 10 };
    let c = i128::from(count);
    let q = (scaled * 2 + c) / (2 * c);
    Some(format!("{}.{}", q / 10, q % 10))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(v: serde_json::Value) -> FeedbackManifest {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn scale_rules() {
        let ok = m(serde_json::json!({
            "rating": {"scale": "stars", "labels": {"1": {"en": "Poor"}, "5": {"en": "Excellent"}}},
            "verification": {"method": "owners"}, "who": "owners"
        }));
        ok.validate().unwrap();
        let r = ok.rating.clone().unwrap();
        assert!(r.valid(5) && !r.valid(0) && !r.valid(6));
        assert_eq!(r.bucket(5), 4);
        // Invalid without verification.
        assert!(
            m(serde_json::json!({"rating": {"scale": "binary"}}))
                .validate()
                .is_err()
        );
        // decimals only with points.
        assert!(
            m(
                serde_json::json!({"rating": {"scale": "stars", "decimals": 1},
            "verification": {"method": "none"}})
            )
            .validate()
            .is_err()
        );
        let p = RatingConfig {
            scale: Scale::Points,
            decimals: Some(1),
            labels: None,
        };
        assert!(p.valid(100) && !p.valid(101), "tenths 0–100");
        assert_eq!(p.bucket(84), 8);
        // Label for the wrong scale, too long; text comes with level 2.
        assert!(
            m(
                serde_json::json!({"rating": {"scale": "binary", "labels": {"5": "x"}},
            "verification": {"method": "none"}})
            )
            .validate()
            .is_err()
        );
        assert!(
            m(
                serde_json::json!({"rating": {"scale": "binary", "labels": {"up": "x".repeat(25)}},
            "verification": {"method": "none"}})
            )
            .validate()
            .is_err()
        );
        // Level 2: text with a rating is allowed, without a rating not.
        assert!(
            m(
                serde_json::json!({"rating": {"scale": "binary"}, "review_text": "optional",
            "verification": {"method": "none"}})
            )
            .validate()
            .is_ok()
        );
        assert!(
            m(serde_json::json!({"review_text": "optional"}))
                .validate()
                .is_err()
        );
        assert!(
            m(serde_json::json!({"replies": "everyone"}))
                .validate()
                .is_err()
        );
        assert!(
            m(serde_json::json!({"max_chars": {"review": 5000}}))
                .validate()
                .is_err()
        );
        assert!(
            m(serde_json::json!({"sorts": ["helpful"]}))
                .validate()
                .is_err()
        );
        let full = m(
            serde_json::json!({"rating": {"scale": "stars"}, "review_text": "optional",
            "post_comments": true, "replies": "publisher", "helpful": true, "moderation": "pre",
            "sorts": ["helpful", "newest"], "verification": {"method": "owners"}}),
        );
        assert!(full.validate().is_ok());
        assert!(full.has_user_text());
        assert_eq!(full.limit(TextKind::Review), 4000);
        assert!(
            m(serde_json::json!({"rules_url": "http://x"}))
                .validate()
                .is_err()
        );
    }

    #[test]
    fn average() {
        assert_eq!(mean_string(43, 10, false).as_deref(), Some("4.3"));
        assert_eq!(mean_string(845, 10, true).as_deref(), Some("8.5"));
        assert_eq!(mean_string(2, 3, false).as_deref(), Some("0.7"));
        assert_eq!(mean_string(0, 0, false), None);
    }
}
