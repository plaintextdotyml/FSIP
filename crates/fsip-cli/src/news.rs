//! News and devlogs (spec §6 "News", change 2027-01-J): posts of an item of kind
//! `feed` live in `items/<feed>/news.json`; `fsip publish` turns them into the head
//! `news/<feed>/0`, archive parts and per post `posts/<feed>/<id>` (role `targets`).

use std::collections::BTreeMap;
use std::path::Path;

use fsip_protocol::news::{
    MAX_POST_BYTES, MAX_POSTS_PER_PART, NewsPart, Notify, Post, PostCover, PostRelease,
    PostSummary, PostType, valid_post_id,
};
use fsip_protocol::snapshot::names;
use fsip_protocol::{ContentKind, Item, ItemId, LocalizedText, PayloadKind, UtcTime};
use serde::{Deserialize, Serialize};

use crate::error::{CliError, IoContext, Result};
use crate::fsutil;
use crate::project::Project;

/// Content of `items/<feed>/news.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewsFile {
    /// Posts (any order; published newest first).
    #[serde(default)]
    pub posts: Vec<Post>,
}

/// Path of a feed's posts.
pub fn news_path(p: &Project, feed: &ItemId) -> std::path::PathBuf {
    p.item_dir(feed).join("news.json")
}

/// Posts of a feed (empty if there are none).
pub fn load(p: &Project, feed: &ItemId) -> Result<NewsFile> {
    Ok(fsutil::read_json_opt(&news_path(p, feed))?.unwrap_or_default())
}

/// Saves the posts of a feed.
pub fn save(p: &Project, feed: &ItemId, f: &NewsFile) -> Result<()> {
    fsutil::write_json_pretty(&news_path(p, feed), f)
}

/// Details for a new post (`fsip post add`, Studio "New post").
#[derive(Debug, Clone, Default, Deserialize)]
pub struct NewPost {
    /// ID (empty: from the title).
    #[serde(default)]
    pub id: String,
    /// `news`, `devlog`, `patch_notes`, `event`, `sale`.
    pub kind: String,
    /// Title.
    pub title: String,
    /// One line (empty: first paragraph).
    #[serde(default)]
    pub summary: String,
    /// Text as Markdown (subset as for descriptions).
    #[serde(default)]
    pub body: String,
    /// Affected item.
    #[serde(default)]
    pub item: Option<String>,
    /// Release `seq` (patch notes).
    #[serde(default)]
    pub release: Option<u64>,
    /// `none`, `list`, `alert`.
    #[serde(default)]
    pub notify: Option<String>,
    /// Cover image (path) and alternative text.
    #[serde(default)]
    pub cover: Option<String>,
    /// Alternative text of the cover image.
    #[serde(default)]
    pub cover_alt: Option<String>,
    /// Start (event, RFC 3339).
    #[serde(default)]
    pub starts_at: Option<String>,
    /// End (sale, event).
    #[serde(default)]
    pub ends_at: Option<String>,
    /// Pin to the top.
    #[serde(default)]
    pub pinned: bool,
    /// Language of the texts (default `en`).
    #[serde(default)]
    pub lang: Option<String>,
}

fn image_ok(bytes: &[u8], name: &str) -> Result<()> {
    crate::commands::add::check_image(bytes, crate::commands::add::MAX_MEDIA_BYTES)
        .map(|_| ())
        .map_err(|e| invalid(format!("{name}: {e}")))
}

fn invalid(m: impl Into<String>) -> CliError {
    CliError::Usage(m.into())
}

fn slug(title: &str) -> String {
    let mut s = String::new();
    for c in title.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
        if s.len() >= 48 {
            break;
        }
    }
    let s = s.trim_end_matches('-').to_owned();
    if s.is_empty() { "post".into() } else { s }
}

fn text(lang: &str, v: &str) -> LocalizedText {
    LocalizedText::Map(BTreeMap::from([(lang.to_owned(), v.to_owned())]))
}

fn time(v: &Option<String>, what: &str) -> Result<Option<UtcTime>> {
    v.as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            let s = s.trim();
            let full = if s.len() == 10 {
                format!("{s}T00:00:00Z")
            } else {
                s.to_owned()
            };
            full.parse()
                .map_err(|_| invalid(format!("{what}: date (YYYY-MM-DD or RFC 3339)")))
        })
        .transpose()
}

/// Checks that `feed` is an item of kind `feed`.
pub fn feed_item(p: &Project, feed: &str) -> Result<ItemId> {
    let id = crate::project::parse_item_id(feed)?;
    let it: Item = fsutil::read_json(&p.item_path(&id))?;
    if it.entry.kind != ContentKind::Feed {
        return Err(invalid(format!(
            "{feed} is not a news feed (item kind feed: `fsip add {feed} --kind feed`)"
        )));
    }
    Ok(id)
}

/// New or changed post (the same ID replaces; `updated_at` is set).
pub fn add_post(p: &Project, feed: &ItemId, n: &NewPost, now: UtcTime) -> Result<Post> {
    let lang = n.lang.clone().unwrap_or_else(|| "en".into());
    if n.title.trim().is_empty() {
        return Err(invalid("title missing"));
    }
    let id = if n.id.trim().is_empty() {
        slug(&n.title)
    } else {
        n.id.trim().to_owned()
    };
    if !valid_post_id(&id) {
        return Err(invalid(format!("post ID {id:?}: a–z, 0–9, - (1–64)")));
    }
    let kind: PostType = serde_json::from_value(serde_json::Value::String(n.kind.clone()))
        .map_err(|_| invalid("type: news, devlog, patch_notes, event, sale"))?;
    if kind == PostType::Other {
        return Err(invalid("type: news, devlog, patch_notes, event, sale"));
    }
    let notify = match n.notify.as_deref().unwrap_or("list") {
        "none" => Notify::None,
        "list" => Notify::List,
        "alert" => Notify::Alert,
        o => return Err(invalid(format!("notify {o}: none, list, alert"))),
    };
    let item = n
        .item
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(crate::project::parse_item_id)
        .transpose()?;
    if let Some(i) = &item {
        if !p.item_path(i).exists() {
            return Err(invalid(format!("item {i} does not exist")));
        }
    }
    let release = match (n.release, &item) {
        (Some(seq), Some(i)) => Some(PostRelease {
            item: i.clone(),
            seq,
        }),
        (Some(_), None) => return Err(invalid("release needs item")),
        _ => None,
    };
    let base = p.dir.clone();
    let blocks = crate::markdown::to_blocks(&n.body, |img| {
        let path = base.join(&img.path);
        let bytes = std::fs::read(&path).at(&path)?;
        image_ok(&bytes, &img.path)?;
        crate::commands::add::store_asset(p, &bytes)
    })?;
    let cover = match &n.cover {
        Some(c) if !c.is_empty() => {
            let path = Path::new(c);
            let bytes = std::fs::read(path).at(path)?;
            image_ok(&bytes, c)?;
            let alt = n
                .cover_alt
                .as_deref()
                .filter(|a| !a.trim().is_empty())
                .ok_or_else(|| invalid("cover image without alternative text (--alt)"))?;
            Some(PostCover {
                asset: crate::commands::add::store_asset(p, &bytes)?,
                alt: text(&lang, alt),
            })
        }
        _ => None,
    };
    let summary = if n.summary.trim().is_empty() {
        crate::markdown::first_paragraph(&n.body, 280)
    } else {
        Some(n.summary.trim().to_owned())
    };
    let mut f = load(p, feed)?;
    let previous = f.posts.iter().find(|x| x.head.id == id).cloned();
    let head = PostSummary {
        id: id.clone(),
        kind,
        title: text(&lang, n.title.trim()),
        summary: summary.map(|s| text(&lang, &s)),
        published_at: previous.as_ref().map_or(now, |x| x.head.published_at),
        updated_at: previous.as_ref().map(|_| now),
        item,
        release,
        cover,
        pinned: n.pinned.then_some(true),
        starts_at: time(&n.starts_at, "starts_at")?,
        ends_at: time(&n.ends_at, "ends_at")?,
        notify: Some(notify),
        feedback: None,
    };
    let post = Post {
        feed: feed.clone(),
        head,
        blocks,
        author: None,
    };
    post.validate()?;
    let size = serde_json::to_vec(&post).map(|v| v.len()).unwrap_or(0);
    if size > MAX_POST_BYTES {
        return Err(invalid(format!("post larger than {MAX_POST_BYTES} bytes")));
    }
    f.posts.retain(|x| x.head.id != id);
    f.posts.push(post.clone());
    save(p, feed, &f)?;
    Ok(post)
}

/// Removes a post; `false` if it did not exist.
pub fn remove_post(p: &Project, feed: &ItemId, id: &str) -> Result<bool> {
    let mut f = load(p, feed)?;
    let before = f.posts.len();
    f.posts.retain(|x| x.head.id != id);
    if f.posts.len() == before {
        return Ok(false);
    }
    save(p, feed, &f)?;
    Ok(true)
}

/// Posts newest first; pinned ones on top.
pub fn ordered(posts: &[Post]) -> Vec<Post> {
    let mut v = posts.to_vec();
    v.sort_by(|a, b| {
        let pa = a.head.pinned == Some(true);
        let pb = b.head.pinned == Some(true);
        pb.cmp(&pa)
            .then(b.head.published_at.cmp(&a.head.published_at))
            .then(a.head.id.cmp(&b.head.id))
    });
    v
}

/// Documents of a feed: head, archive parts, posts.
pub fn docs(feed: &ItemId, posts: &[Post]) -> Result<Vec<crate::publish::content::Doc>> {
    let posts = ordered(posts);
    let summaries: Vec<PostSummary> = posts.iter().map(|x| x.head.clone()).collect();
    let chunks: Vec<&[PostSummary]> = summaries.chunks(MAX_POSTS_PER_PART).collect();
    let parts = u32::try_from(chunks.len().saturating_sub(1)).unwrap_or(u32::MAX);
    let mut out = Vec::new();
    for (i, c) in chunks.iter().enumerate().take(1000) {
        let n = u32::try_from(i).unwrap_or(u32::MAX);
        let part = NewsPart {
            feed: feed.clone(),
            version: Some(0),
            part: n,
            parts: (n == 0).then_some(parts),
            posts: c.to_vec(),
        };
        part.validate()?;
        out.push(crate::publish::content::doc(
            names::news(feed.as_str(), n),
            PayloadKind::News,
            "news",
            &part,
        )?);
    }
    if posts.is_empty() {
        let part = NewsPart {
            feed: feed.clone(),
            version: Some(0),
            part: 0,
            parts: Some(0),
            posts: Vec::new(),
        };
        out.push(crate::publish::content::doc(
            names::news(feed.as_str(), 0),
            PayloadKind::News,
            "news",
            &part,
        )?);
    }
    for x in &posts {
        out.push(crate::publish::content::doc(
            names::post(feed.as_str(), &x.head.id),
            PayloadKind::Post,
            "posts",
            x,
        )?);
    }
    Ok(out)
}
