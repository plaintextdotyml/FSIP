//! News and devlogs (spec §6 "News", change 2027-01-J): heads `news/<feed>/0` and
//! posts `posts/<feed>/<id>` from the signed snapshot, verified like every
//! `targets` file. Titles are store texts; the UI sets them only as text.

use fsip_protocol::news::{NewsPart, Post, PostSummary, news_name, post_name};
use fsip_protocol::{ItemId, ServerId};
use serde::Serialize;

use crate::core::ClientCore;
use crate::dto::TextBlock;
use crate::error::{ClientError, Result};
use crate::net::Transport;
use crate::text::Localizer;

/// A post as a row ("News" section, `news` block, "All posts").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostRow {
    /// Feed.
    pub feed: String,
    /// ID.
    pub id: String,
    /// `news`, `devlog`, `patch_notes`, `event`, `sale`.
    pub kind: String,
    /// Title.
    pub title: String,
    /// One line.
    pub summary: Option<String>,
    /// Published (Unix seconds).
    pub published_at: i64,
    /// Affected content.
    pub item: Option<String>,
    /// Pinned.
    pub pinned: bool,
    /// Cover image (hash) and alt text.
    pub cover: Option<(String, String)>,
    /// Start (event).
    pub starts_at: Option<i64>,
    /// End (offer, event).
    pub ends_at: Option<i64>,
}

/// "News" section (product page) or `news` block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewsSection {
    /// Feed.
    pub feed: String,
    /// The newest posts.
    pub posts: Vec<PostRow>,
    /// There are more ("All posts").
    pub more: bool,
}

/// A post (own page).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostView {
    /// Head.
    pub row: PostRow,
    /// Modified (Unix seconds).
    pub updated_at: Option<i64>,
    /// Author.
    pub author: Option<String>,
    /// Blocks.
    pub blocks: Vec<TextBlock>,
    /// Release (patch notes): item and `seq`.
    pub release: Option<(String, u64)>,
    /// Name of the feed (catalog).
    pub feed_name: String,
}

pub(crate) fn row(feed: &ItemId, p: &PostSummary, l: &Localizer) -> PostRow {
    PostRow {
        feed: feed.to_string(),
        id: p.id.clone(),
        kind: p.kind.as_str().into(),
        title: l.text(&p.title),
        summary: l.opt(p.summary.as_ref()),
        published_at: p.published_at.unix(),
        item: p.item.as_ref().map(ToString::to_string),
        pinned: p.pinned == Some(true),
        cover: p.cover.as_ref().map(|c| (c.asset.to_hex(), l.text(&c.alt))),
        starts_at: p.starts_at.map(|t| t.unix()),
        ends_at: p.ends_at.map(|t| t.unix()),
    }
}

impl<T: Transport> ClientCore<T> {
    /// Head or archive part of a feed (verified; `None` if the snapshot does not name it).
    pub(crate) async fn news_part(
        &self,
        id: &ServerId,
        feed: &str,
        part: u32,
    ) -> Result<Option<NewsPart>> {
        let mut ctx = self.ctx(id)?;
        let p: Option<NewsPart> = ctx.target(self, &news_name(feed, part)).await?;
        self.finish(&mut ctx)?;
        if let Some(p) = &p {
            if p.feed.as_str() != feed || p.part != part {
                return Err(ClientError::Trust(fsip_trust::TrustError::Binding(
                    "news".into(),
                )));
            }
            p.validate()?;
        }
        Ok(p)
    }

    /// "News" section: posts whose `item` is this content, or all if no
    /// post of the feed carries an `item` (spec §6 "News" no. 6). Without `item` (block,
    /// feed page) all.
    pub(crate) async fn news_section(
        &self,
        id: &ServerId,
        feed: &ItemId,
        item: Option<&str>,
        limit: usize,
        l: &Localizer,
    ) -> Result<Option<NewsSection>> {
        let Some(head) = self.news_part(id, feed.as_str(), 0).await? else {
            return Ok(None);
        };
        let any_item = head.posts.iter().any(|p| p.item.is_some());
        let shown: Vec<&PostSummary> = head
            .posts
            .iter()
            .filter(|p| match item {
                Some(i) if any_item && i != feed.as_str() => {
                    p.item.as_ref().is_some_and(|x| x.as_str() == i)
                }
                _ => true,
            })
            .collect();
        if shown.is_empty() {
            return Ok(None);
        }
        Ok(Some(NewsSection {
            feed: feed.to_string(),
            more: shown.len() > limit || head.parts.unwrap_or(0) > 0,
            posts: shown.iter().take(limit).map(|p| row(feed, p, l)).collect(),
        }))
    }

    /// All posts of a feed (head and loaded archive parts), newest first.
    pub async fn news_feed(
        &self,
        id: &ServerId,
        feed: &str,
        item: Option<&str>,
    ) -> Result<NewsSection> {
        self.connect(id, crate::connection::Freshness::Recent)
            .await?;
        let l = self.localizer(id).await?;
        let feed_id = ItemId::new(feed);
        let mut posts = Vec::new();
        let head = self
            .news_part(id, feed, 0)
            .await?
            .ok_or_else(|| ClientError::NotFound(format!("news {feed}")))?;
        let parts = head.parts.unwrap_or(0).min(50);
        posts.extend(head.posts);
        for n in 1..=parts {
            if let Some(p) = self.news_part(id, feed, n).await? {
                posts.extend(p.posts);
            }
        }
        let any_item = posts.iter().any(|p| p.item.is_some());
        Ok(NewsSection {
            feed: feed.to_owned(),
            more: false,
            posts: posts
                .iter()
                .filter(|p| match item {
                    Some(i) if any_item && i != feed => {
                        p.item.as_ref().is_some_and(|x| x.as_str() == i)
                    }
                    _ => true,
                })
                .map(|p| row(&feed_id, p, &l))
                .collect(),
        })
    }

    /// A post.
    pub async fn post(&self, id: &ServerId, feed: &str, post: &str) -> Result<PostView> {
        self.connect(id, crate::connection::Freshness::Recent)
            .await?;
        let l = self.localizer(id).await?;
        let mut ctx = self.ctx(id)?;
        let p: Post = ctx
            .target(self, &post_name(feed, post))
            .await?
            .ok_or_else(|| ClientError::NotFound(format!("post {post}")))?;
        self.finish(&mut ctx)?;
        if p.feed.as_str() != feed || p.head.id != post {
            return Err(ClientError::Trust(fsip_trust::TrustError::Binding(
                "post".into(),
            )));
        }
        p.validate()?;
        let names = self.catalog_names(id).await;
        Ok(PostView {
            row: row(&p.feed, &p.head, &l),
            updated_at: p.head.updated_at.map(|t| t.unix()),
            author: p.author.clone(),
            blocks: crate::product::text_blocks(&p.blocks, &l),
            release: p.head.release.as_ref().map(|r| (r.item.to_string(), r.seq)),
            feed_name: names.get(feed).cloned().unwrap_or_else(|| feed.to_owned()),
        })
    }
}
