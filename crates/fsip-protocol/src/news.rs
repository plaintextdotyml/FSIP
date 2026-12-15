//! News and devlogs (spec §6 "News", item kind `feed`, change 2027-01-J): signed,
//! statically servable files of the `targets` role.
//!
//! * `news/<feed>/0`: head with the latest posts, at most 200 (short form);
//!   `news/<feed>/1…n`: older ones (archive).
//! * `posts/<feed>/<post>`: one post with description blocks, at most 256 KiB.
//!
//! The `feeds` profile (personal lists under `{me}/feeds`) is something else.

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::blocks::Blocks;
use crate::common::ItemId;
use crate::error::ProtocolError;
use crate::hash::Sha256Hash;
use crate::text::LocalizedText;
use crate::time::UtcTime;

/// Maximum number of posts per head or archive part.
pub const MAX_POSTS_PER_PART: usize = 200;
/// Maximum size of a post in bytes.
pub const MAX_POST_BYTES: usize = 256 * 1024;
/// Maximum length of a title in characters.
pub const MAX_TITLE_CHARS: usize = 120;
/// Maximum length of a summary in characters.
pub const MAX_SUMMARY_CHARS: usize = 300;

/// Kind of a post. The client shows unknown values as `news`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostType {
    /// News.
    News,
    /// Devlog.
    Devlog,
    /// Changes of a release (SHOULD carry `release`).
    PatchNotes,
    /// Event (MUST carry `starts_at`).
    Event,
    /// Sale (MUST carry `ends_at`; counts as advertising).
    Sale,
    /// Unknown (like `news`).
    #[serde(other)]
    Other,
}

impl PostType {
    /// Name as in the JSON (`Other` → `news`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::News | Self::Other => "news",
            Self::Devlog => "devlog",
            Self::PatchNotes => "patch_notes",
            Self::Event => "event",
            Self::Sale => "sale",
        }
    }
}

/// How a post would like to notify (client guide §6). Limits are set by the client alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Notify {
    /// Not in the list.
    None,
    /// In the client's list (default).
    #[default]
    List,
    /// May ask for a system notification.
    Alert,
}

/// Reference to a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostRelease {
    /// Item.
    pub item: ItemId,
    /// `seq` of the release.
    pub seq: u64,
}

/// Cover image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostCover {
    /// Asset (SHA-256 of the raster image).
    pub asset: Sha256Hash,
    /// Alternative text (required).
    pub alt: LocalizedText,
}

/// Short form of a post (in the head and in the archive).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostSummary {
    /// ID: 1–64 characters from `a–z`, `0–9`, `-`.
    pub id: String,
    /// Kind.
    #[serde(rename = "type")]
    pub kind: PostType,
    /// Title (at most 120 characters per language).
    pub title: LocalizedText,
    /// One line (at most 300 characters).
    pub summary: Option<LocalizedText>,
    /// Published.
    pub published_at: UtcTime,
    /// Last changed.
    pub updated_at: Option<UtcTime>,
    /// Affected item.
    pub item: Option<ItemId>,
    /// Release (for `patch_notes`).
    pub release: Option<PostRelease>,
    /// Cover image.
    pub cover: Option<PostCover>,
    /// Pinned to the top.
    pub pinned: Option<bool>,
    /// Start (for `event`).
    pub starts_at: Option<UtcTime>,
    /// End (for `sale`, also for `event`).
    pub ends_at: Option<UtcTime>,
    /// Notification (default `list`).
    pub notify: Option<Notify>,
    /// Turn off comments (`feedback@1`, level 2).
    pub feedback: Option<bool>,
}

impl PostSummary {
    /// Effective notification.
    pub fn notify(&self) -> Notify {
        self.notify.unwrap_or_default()
    }

    /// Rules from spec §6 "News" items 1, 3 and 4.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if !valid_post_id(&self.id) {
            return Err(ProtocolError::Invalid(format!(
                "post: invalid ID {:?}",
                self.id
            )));
        }
        let long = |t: &LocalizedText, max: usize| match t {
            LocalizedText::Plain(v) => v.chars().count() > max,
            LocalizedText::Map(m) => m.values().any(|v| v.chars().count() > max),
        };
        if long(&self.title, MAX_TITLE_CHARS) {
            return Err(ProtocolError::Invalid(format!(
                "post {}: title longer than {MAX_TITLE_CHARS} characters",
                self.id
            )));
        }
        if self
            .summary
            .as_ref()
            .is_some_and(|s| long(s, MAX_SUMMARY_CHARS))
        {
            return Err(ProtocolError::Invalid(format!(
                "post {}: summary too long",
                self.id
            )));
        }
        match self.kind {
            PostType::Event if self.starts_at.is_none() => Err(ProtocolError::Invalid(format!(
                "post {}: event without starts_at",
                self.id
            ))),
            PostType::Sale if self.ends_at.is_none() => Err(ProtocolError::Invalid(format!(
                "post {}: sale without ends_at",
                self.id
            ))),
            _ => Ok(()),
        }
    }
}

/// Head `news/<feed>/0` or archive part `news/<feed>/<n>`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewsPart {
    /// Feed ID (item ID of the item of kind `feed`).
    pub feed: ItemId,
    /// Version (increasing).
    pub version: Option<u64>,
    /// Part (0 = head).
    #[serde(default)]
    pub part: u32,
    /// Number of archive parts (head only).
    pub parts: Option<u32>,
    /// Posts, newest first.
    pub posts: Vec<PostSummary>,
}

impl NewsPart {
    /// Rules from spec §6 "News" item 2: at most 200 per part, unique IDs, descending.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.posts.len() > MAX_POSTS_PER_PART {
            return Err(ProtocolError::Invalid(format!(
                "news/{}: more than {MAX_POSTS_PER_PART} posts",
                self.feed
            )));
        }
        let mut seen = std::collections::BTreeSet::new();
        for p in &self.posts {
            p.validate()?;
            if !seen.insert(p.id.as_str()) {
                return Err(ProtocolError::Invalid(format!(
                    "news/{}: duplicate post {}",
                    self.feed, p.id
                )));
            }
        }
        if self
            .posts
            .windows(2)
            .any(|w| w[0].published_at < w[1].published_at && w[1].pinned != Some(true))
        {
            return Err(ProtocolError::Invalid(format!(
                "news/{}: posts not in descending date order",
                self.feed
            )));
        }
        Ok(())
    }
}

/// A post `posts/<feed>/<post>`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    /// Feed.
    pub feed: ItemId,
    /// Short form.
    #[serde(flatten)]
    pub head: PostSummary,
    /// Description blocks (spec §6), Markdown subset like product pages.
    pub blocks: Blocks,
    /// Author (the store's text).
    pub author: Option<String>,
}

impl Post {
    /// Rules from spec §6 "News" item 3.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.head.validate()
    }
}

/// `news` on a product page: show posts of a feed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemNews {
    /// Feed.
    pub feed: ItemId,
}

/// Valid post ID (spec §6 "News" item 1).
pub fn valid_post_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Logical name of the head or archive part.
pub fn news_name(feed: &str, part: u32) -> String {
    format!("news/{feed}/{part}")
}

/// Logical name of a post.
pub fn post_name(feed: &str, post: &str) -> String {
    format!("posts/{feed}/{post}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(id: &str, kind: &str, at: &str) -> PostSummary {
        serde_json::from_value(serde_json::json!({
            "id": id, "type": kind, "title": {"en": "T"}, "published_at": at
        }))
        .unwrap()
    }

    #[test]
    fn rules() {
        assert!(valid_post_id("devlog-12"));
        assert!(!valid_post_id("Devlog"));
        assert!(!valid_post_id("../x"));
        assert!(!valid_post_id(&"a".repeat(65)));
        let mut p = summary("a", "devlog", "2026-12-01T00:00:00Z");
        p.validate().unwrap();
        assert_eq!(p.notify(), Notify::List);
        p.kind = PostType::Sale;
        assert!(p.validate().is_err(), "sale without ends_at");
        let unknown = summary("b", "party", "2026-12-01T00:00:00Z");
        assert_eq!(unknown.kind.as_str(), "news");
        let part = NewsPart {
            feed: ItemId::new("de.x.news"),
            version: Some(1),
            part: 0,
            parts: None,
            posts: vec![
                summary("alt", "news", "2026-01-01T00:00:00Z"),
                summary("neu", "news", "2026-12-01T00:00:00Z"),
            ],
        };
        assert!(part.validate().is_err(), "not descending");
        let long = PostSummary {
            title: LocalizedText::Plain("x".repeat(121)),
            ..summary("c", "news", "2026-12-01T00:00:00Z")
        };
        assert!(long.validate().is_err());
    }
}
