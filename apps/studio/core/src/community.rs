//! Store → Community (ratings without text, `feedback@1` level 1) and posts of
//! news feeds (spec §6 "News"). Both live in the project (`feedback.json`,
//! `items/<feed>/news.json`) and go out with the next publish.

pub use fsip_cli::news::NewPost;
use fsip_protocol::feedback::{FeedbackManifest, RatingConfig, Scale, Verification};
use fsip_protocol::news::{Notify, Post};
use fsip_protocol::{ContentKind, ItemId, LocalizedText, UtcTime};
use serde::{Deserialize, Serialize};

use fsip_admin::proto::{DUTIES, DUTIES_VERSION, FeedbackDuties};

use crate::Studio;
use crate::error::{Result, invalid};

/// State of "Community".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommunityView {
    /// Ratings on.
    pub enabled: bool,
    /// `binary`, `stars`, `points`.
    pub scale: String,
    /// Points in tenths.
    pub tenths: bool,
    /// `accounts` or `owners`.
    pub who: String,
    /// Proof: `owners`, `accounts`, `none`.
    pub verification: String,
    /// Rules (`https`).
    pub rules_url: String,
    /// The project has a server (`[dynamic]`); nothing works without one.
    pub has_server: bool,
    /// Notice from the EU profile on the authenticity of reviews.
    pub hint: String,
    /// Review text: `none`, `optional`, `required` (level 2).
    pub review_text: String,
    /// Comments under news posts.
    pub post_comments: bool,
    /// Replies: `none`, `publisher`, `all`.
    pub replies: String,
    /// "Helpful".
    pub helpful: bool,
    /// `post` or `pre` (visible only after approval).
    pub moderation: String,
    /// Confirmed duties checklist (version and time), otherwise `None`.
    pub duties: Option<DutiesRecord>,
    /// Checklist items.
    pub duty_ids: Vec<String>,
}

/// Confirmation of the duties checklist, stored in the project under
/// `state/community-duties.json` and in the server's audit log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DutiesRecord {
    /// Checklist version.
    pub version: String,
    /// Time (RFC 3339).
    pub at: String,
    /// Text kinds enabled at the time of confirmation.
    pub kinds: Vec<String>,
}

/// "Community" input.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CommunityForm {
    /// Ratings on.
    pub enabled: bool,
    /// `binary`, `stars`, `points`.
    pub scale: String,
    /// Points in tenths.
    #[serde(default)]
    pub tenths: bool,
    /// `accounts` or `owners`.
    #[serde(default)]
    pub who: String,
    /// Rules (`https`, empty = none).
    #[serde(default)]
    pub rules_url: String,
    /// Review text: `none` (default), `optional`, `required`.
    #[serde(default)]
    pub review_text: String,
    /// Comments under news posts.
    #[serde(default)]
    pub post_comments: bool,
    /// Replies: `none`, `publisher` (default with text), `all` (only explicitly).
    #[serde(default)]
    pub replies: String,
    /// "Helpful".
    #[serde(default)]
    pub helpful: bool,
    /// `post` (default) or `pre`.
    #[serde(default)]
    pub moderation: String,
    /// Checklist items confirmed with this save.
    #[serde(default)]
    pub confirmed: Vec<String>,
}

fn rules_of(f: &CommunityForm) -> Result<Option<String>> {
    let rules = f.rules_url.trim();
    if !rules.is_empty() && !rules.starts_with("https://") {
        return Err(invalid("rules address must start with https://").with("field", "rules_url"));
    }
    Ok((!rules.is_empty()).then(|| rules.to_owned()))
}

fn scale_name(s: Scale) -> &'static str {
    match s {
        Scale::Binary => "binary",
        Scale::Stars => "stars",
        Scale::Points => "points",
    }
}

fn reviews_hint() -> String {
    fsip_profiles::bundled()
        .ok()
        .and_then(|set| set.resolve("EU"))
        .and_then(|p| {
            p.rules()
                .into_iter()
                .find(|r| r.id == "eu.reviews.verification")
        })
        .and_then(|r| r.hint.map(|h| h.shown(true)))
        .unwrap_or_default()
}

fn view_of(p: &fsip_cli::project::Project, linked: bool) -> Result<CommunityView> {
    let f = fsip_cli::feedback::load(p)?;
    let rating = f.as_ref().and_then(|f| f.rating.as_ref());
    Ok(CommunityView {
        enabled: rating.is_some(),
        scale: rating.map_or("binary", |r| scale_name(r.scale)).to_owned(),
        tenths: rating.is_some_and(|r| r.decimals == Some(1)),
        who: f.as_ref().map_or("accounts", |f| f.who()).to_owned(),
        verification: f
            .as_ref()
            .and_then(|f| f.verification.as_ref())
            .map_or_else(|| "accounts".to_owned(), |v| v.method.clone()),
        rules_url: f
            .as_ref()
            .and_then(|f| f.rules_url.clone())
            .unwrap_or_default(),
        has_server: linked || p.config.dynamic.is_some(),
        hint: reviews_hint(),
        review_text: f.as_ref().map_or("none", |f| f.review_text()).to_owned(),
        post_comments: f.as_ref().is_some_and(|f| f.post_comments == Some(true)),
        replies: f.as_ref().map_or("none", |f| f.replies()).to_owned(),
        helpful: f.as_ref().is_some_and(|f| f.helpful == Some(true)),
        moderation: f.as_ref().map_or("post", |f| f.moderation()).to_owned(),
        duties: duties_of(p),
        duty_ids: DUTIES.iter().map(|d| (*d).to_owned()).collect(),
    })
}

fn duties_path(p: &fsip_cli::project::Project) -> std::path::PathBuf {
    p.path("state").join("community-duties.json")
}

/// Valid confirmation (current version), otherwise `None`.
fn duties_of(p: &fsip_cli::project::Project) -> Option<DutiesRecord> {
    let r: DutiesRecord = fsip_cli::fsutil::read_json_opt(&duties_path(p)).ok()??;
    (r.version == DUTIES_VERSION).then_some(r)
}

/// Text kinds that show user text (require the checklist).
pub fn text_kinds(m: Option<&FeedbackManifest>) -> Vec<String> {
    let Some(m) = m else { return Vec::new() };
    let mut out = Vec::new();
    if m.review_text() != "none" {
        out.push("reviews".to_owned());
    }
    if m.post_comments == Some(true) {
        out.push("comments".to_owned());
    }
    if m.replies() == "all" {
        out.push("replies_all".to_owned());
    }
    out
}

/// Builds the block from the input (`None`: ratings off).
pub fn manifest_of(f: &CommunityForm) -> Result<Option<FeedbackManifest>> {
    let review_text = match f.review_text.as_str() {
        "" | "none" => None,
        v @ ("optional" | "required") => Some(v.to_owned()),
        o => return Err(invalid(format!("review_text {o}")).with("field", "review_text")),
    };
    if !f.enabled && review_text.is_some() {
        return Err(invalid("review text needs ratings").with("field", "review_text"));
    }
    let text = review_text.is_some() || f.post_comments;
    let replies = match f.replies.as_str() {
        // Store replies are the default as soon as there is text (decision v1).
        "" => text.then(|| "publisher".to_owned()),
        "none" => None,
        v @ ("publisher" | "all") if text => Some(v.to_owned()),
        "publisher" | "all" => None,
        o => return Err(invalid(format!("replies {o}")).with("field", "replies")),
    };
    let moderation = match f.moderation.as_str() {
        "" | "post" => None,
        "pre" if text => Some("pre".to_owned()),
        "pre" => None,
        o => return Err(invalid(format!("moderation {o}")).with("field", "moderation")),
    };
    let helpful = (f.helpful && review_text.is_some()).then_some(true);
    if !f.enabled {
        if !f.post_comments {
            return Ok(None);
        }
        let m = FeedbackManifest {
            post_comments: Some(true),
            replies,
            moderation,
            rules_url: rules_of(f)?,
            ..FeedbackManifest::default()
        };
        m.validate().map_err(|e| invalid(e.to_string()))?;
        return Ok(Some(m));
    }
    let scale = match f.scale.as_str() {
        "binary" => Scale::Binary,
        "stars" => Scale::Stars,
        "points" => Scale::Points,
        o => return Err(invalid(format!("scale {o}")).with("field", "scale")),
    };
    let who = if f.who == "owners" {
        "owners"
    } else {
        "accounts"
    };
    let rules = rules_of(f)?;
    let m = FeedbackManifest {
        rating: Some(RatingConfig {
            scale,
            decimals: (scale == Scale::Points && f.tenths).then_some(1),
            labels: None,
        }),
        who: Some(who.to_owned()),
        // Proof follows from "who": owners only → verified purchases, otherwise accounts.
        verification: Some(Verification {
            method: who.to_owned(),
            info_url: None,
        }),
        rules_url: rules,
        review_text,
        post_comments: f.post_comments.then_some(true),
        replies,
        helpful,
        moderation,
        ..FeedbackManifest::default()
    };
    m.validate().map_err(|e| invalid(e.to_string()))?;
    Ok(Some(m))
}

/// A news feed of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeedRow {
    /// ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// Number of posts.
    pub posts: usize,
}

/// Row of the post list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostRowView {
    /// ID.
    pub id: String,
    /// `news`, `devlog`, `patch_notes`, `event`, `sale`.
    pub kind: String,
    /// Title.
    pub title: String,
    /// One line.
    pub summary: String,
    /// Published (RFC 3339).
    pub published_at: String,
    /// Modified.
    pub updated_at: Option<String>,
    /// Pinned.
    pub pinned: bool,
    /// `none`, `list`, `alert`.
    pub notify: String,
    /// With cover image.
    pub cover: bool,
}

/// Post for editing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostFormView {
    /// ID.
    pub id: String,
    /// Kind.
    pub kind: String,
    /// Title.
    pub title: String,
    /// One line.
    pub summary: String,
    /// Text (Markdown).
    pub body: String,
    /// Affected content.
    pub item: String,
    /// Release-`seq`.
    pub release: Option<u64>,
    /// `none`, `list`, `alert`.
    pub notify: String,
    /// Cover image present.
    pub has_cover: bool,
    /// Alt text of the cover image.
    pub cover_alt: String,
    /// Start (event).
    pub starts_at: String,
    /// End.
    pub ends_at: String,
    /// Pinned.
    pub pinned: bool,
}

fn text(t: &LocalizedText) -> String {
    t.resolve(&["en", "de"]).unwrap_or_default().to_owned()
}

fn notify_name(n: Option<Notify>) -> &'static str {
    match n.unwrap_or_default() {
        Notify::None => "none",
        Notify::List => "list",
        Notify::Alert => "alert",
    }
}

fn row_of(x: &Post) -> PostRowView {
    let h = &x.head;
    PostRowView {
        id: h.id.clone(),
        kind: h.kind.as_str().to_owned(),
        title: text(&h.title),
        summary: h.summary.as_ref().map(text).unwrap_or_default(),
        published_at: h.published_at.to_string(),
        updated_at: h.updated_at.map(|t| t.to_string()),
        pinned: h.pinned == Some(true),
        notify: notify_name(h.notify).to_owned(),
        cover: h.cover.is_some(),
    }
}

/// Markdown source of a post (Studio keeps it so images survive
/// editing).
fn source_path(p: &fsip_cli::project::Project, feed: &ItemId, id: &str) -> std::path::PathBuf {
    p.item_dir(feed).join("posts").join(format!("{id}.md"))
}

fn feed_of(p: &fsip_cli::project::Project, feed: &str) -> Result<ItemId> {
    Ok(fsip_cli::news::feed_item(p, feed)?)
}

impl Studio {
    /// Store → Community.
    pub async fn community(&self) -> Result<CommunityView> {
        self.with(|o| view_of(&o.p, o.meta.server.is_some())).await
    }

    /// Save Store → Community. User text (reviews, comments, replies from
    /// everyone) is only enabled once the duties checklist is fully confirmed; the
    /// confirmation goes to the server's audit log and the project.
    pub async fn set_community(&self, form: CommunityForm) -> Result<CommunityView> {
        let (kinds, need_duties, linked) = self
            .with(|o| {
                let m = manifest_of(&form)?;
                let linked = o.meta.server.is_some();
                if m.is_some() && !linked && o.p.config.dynamic.is_none() {
                    return Err(crate::error::StudioError::new(
                        "needs_server",
                        "ratings need a connected FSIP server",
                    ));
                }
                let kinds = text_kinds(m.as_ref());
                let need = !kinds.is_empty() && duties_of(&o.p).is_none();
                Ok((kinds, need, linked))
            })
            .await?;
        if need_duties {
            let req = FeedbackDuties {
                version: DUTIES_VERSION.to_owned(),
                confirmed: form.confirmed.clone(),
                kinds: kinds.clone(),
            };
            if !req.complete() {
                return Err(crate::error::StudioError::new(
                    "duties_required",
                    "confirm every point of the checklist before turning on texts",
                ));
            }
            if !linked {
                return Err(crate::error::StudioError::new(
                    "needs_server",
                    "texts need a paired FSIP server (the confirmation goes to its audit log)",
                ));
            }
            self.client().await?.feedback_duties(&req).await?;
            let rec = DutiesRecord {
                version: DUTIES_VERSION.to_owned(),
                at: UtcTime::now_system().to_string(),
                kinds,
            };
            self.with(|o| {
                let path = duties_path(&o.p);
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d).map_err(|e| invalid(e.to_string()))?;
                }
                fsip_cli::fsutil::write_json_pretty(&path, &rec)?;
                Ok(())
            })
            .await?;
        }
        self.with(|o| {
            let m = manifest_of(&form)?;
            fsip_cli::feedback::save(&o.p, m.as_ref())?;
            view_of(&o.p, o.meta.server.is_some())
        })
        .await
    }

    /// News feeds of the project (content of kind `feed`).
    pub async fn feeds(&self) -> Result<Vec<FeedRow>> {
        self.with(|o| {
            let mut out = Vec::new();
            for id in o.p.item_ids().unwrap_or_default() {
                let Ok(it) =
                    fsip_cli::fsutil::read_json::<fsip_protocol::Item>(&o.p.item_path(&id))
                else {
                    continue;
                };
                if it.entry.kind != ContentKind::Feed {
                    continue;
                }
                let posts = fsip_cli::news::load(&o.p, &id)
                    .map(|f| f.posts.len())
                    .unwrap_or(0);
                out.push(FeedRow {
                    id: id.to_string(),
                    name: text(&it.entry.name),
                    posts,
                });
            }
            Ok(out)
        })
        .await
    }

    /// Posts of a feed, newest first (pinned on top).
    pub async fn posts(&self, feed: &str) -> Result<Vec<PostRowView>> {
        self.with(|o| {
            let feed = feed_of(&o.p, feed)?;
            let f = fsip_cli::news::load(&o.p, &feed)?;
            Ok(fsip_cli::news::ordered(&f.posts)
                .iter()
                .map(row_of)
                .collect())
        })
        .await
    }

    /// A post for editing.
    pub async fn post_form(&self, feed: &str, id: &str) -> Result<PostFormView> {
        self.with(|o| {
            let feed = feed_of(&o.p, feed)?;
            let f = fsip_cli::news::load(&o.p, &feed)?;
            let x = f
                .posts
                .iter()
                .find(|x| x.head.id == id)
                .ok_or_else(|| invalid(format!("no post {id}")))?;
            let h = &x.head;
            let body = std::fs::read_to_string(source_path(&o.p, &feed, id))
                .unwrap_or_else(|_| crate::items::blocks_markdown(&x.blocks));
            Ok(PostFormView {
                id: h.id.clone(),
                kind: h.kind.as_str().to_owned(),
                title: text(&h.title),
                summary: h.summary.as_ref().map(text).unwrap_or_default(),
                body,
                item: h.item.as_ref().map(ToString::to_string).unwrap_or_default(),
                release: h.release.as_ref().map(|r| r.seq),
                notify: notify_name(h.notify).to_owned(),
                has_cover: h.cover.is_some(),
                cover_alt: h.cover.as_ref().map(|c| text(&c.alt)).unwrap_or_default(),
                starts_at: h.starts_at.map(|t| t.to_string()).unwrap_or_default(),
                ends_at: h.ends_at.map(|t| t.to_string()).unwrap_or_default(),
                pinned: h.pinned == Some(true),
            })
        })
        .await
    }

    /// Create or replace a post (same ID). Without a new cover image the
    /// previous one stays; the alt text can still be changed.
    pub async fn post_save(&self, feed: &str, form: NewPost) -> Result<PostRowView> {
        self.with(|o| {
            let feed = feed_of(&o.p, feed)?;
            let before = fsip_cli::news::load(&o.p, &feed)?;
            let previous_cover = before
                .posts
                .iter()
                .find(|x| !form.id.is_empty() && x.head.id == form.id)
                .and_then(|x| x.head.cover.clone());
            let now = UtcTime::now_system();
            let post = fsip_cli::news::add_post(&o.p, &feed, &form, now)?;
            let mut post = post;
            if post.head.cover.is_none() {
                if let Some(mut c) = previous_cover {
                    if let Some(alt) = form.cover_alt.as_deref().filter(|a| !a.trim().is_empty()) {
                        c.alt = LocalizedText::Plain(alt.trim().to_owned());
                    }
                    post.head.cover = Some(c);
                    let mut f = fsip_cli::news::load(&o.p, &feed)?;
                    for x in &mut f.posts {
                        if x.head.id == post.head.id {
                            x.head.cover.clone_from(&post.head.cover);
                        }
                    }
                    fsip_cli::news::save(&o.p, &feed, &f)?;
                }
            }
            let src = source_path(&o.p, &feed, &post.head.id);
            if let Some(dir) = src.parent() {
                std::fs::create_dir_all(dir).map_err(|e| invalid(e.to_string()))?;
            }
            std::fs::write(&src, &form.body).map_err(|e| invalid(e.to_string()))?;
            Ok(row_of(&post))
        })
        .await
    }

    /// Remove a post.
    pub async fn post_remove(&self, feed: &str, id: &str) -> Result<bool> {
        self.with(|o| {
            let feed = feed_of(&o.p, feed)?;
            let gone = fsip_cli::news::remove_post(&o.p, &feed, id)?;
            let src = source_path(&o.p, &feed, id);
            if src.exists() {
                std::fs::remove_file(&src).map_err(|e| invalid(e.to_string()))?;
            }
            Ok(gone)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_follows_form() {
        let off = manifest_of(&CommunityForm::default()).unwrap();
        assert!(off.is_none());
        let m = manifest_of(&CommunityForm {
            enabled: true,
            scale: "points".into(),
            tenths: true,
            who: "owners".into(),
            ..CommunityForm::default()
        })
        .unwrap()
        .unwrap();
        let r = m.rating.unwrap();
        assert_eq!(r.scale, Scale::Points);
        assert_eq!(r.decimals, Some(1));
        assert_eq!(m.verification.unwrap().method, "owners");
        let stars = manifest_of(&CommunityForm {
            enabled: true,
            scale: "stars".into(),
            tenths: true,
            ..CommunityForm::default()
        })
        .unwrap()
        .unwrap();
        assert_eq!(stars.rating.unwrap().decimals, None);
        assert!(
            manifest_of(&CommunityForm {
                enabled: true,
                scale: "points".into(),
                rules_url: "http://x".into(),
                ..CommunityForm::default()
            })
            .is_err()
        );
        assert!(
            manifest_of(&CommunityForm {
                enabled: true,
                scale: "emoji".into(),
                ..CommunityForm::default()
            })
            .is_err()
        );
    }

    #[test]
    fn texts_are_off_by_default_and_replies_from_store() {
        let base = CommunityForm {
            enabled: true,
            scale: "stars".into(),
            ..CommunityForm::default()
        };
        let m = manifest_of(&base).unwrap().unwrap();
        assert_eq!(m.review_text(), "none");
        assert!(!m.has_user_text());
        assert!(text_kinds(Some(&m)).is_empty());
        let with_text = CommunityForm {
            review_text: "optional".into(),
            helpful: true,
            ..base.clone()
        };
        let m = manifest_of(&with_text).unwrap().unwrap();
        assert_eq!(m.replies(), "publisher");
        assert_eq!(text_kinds(Some(&m)), vec!["reviews"]);
        let all = CommunityForm {
            replies: "all".into(),
            ..with_text.clone()
        };
        let m = manifest_of(&all).unwrap().unwrap();
        assert_eq!(text_kinds(Some(&m)), vec!["reviews", "replies_all"]);
        // There are no replies without text; no review text without a rating either.
        let m = manifest_of(&CommunityForm {
            replies: "all".into(),
            ..base.clone()
        })
        .unwrap()
        .unwrap();
        assert_eq!(m.replies(), "none");
        assert!(
            manifest_of(&CommunityForm {
                enabled: false,
                review_text: "optional".into(),
                ..CommunityForm::default()
            })
            .is_err()
        );
        let comments = manifest_of(&CommunityForm {
            post_comments: true,
            ..CommunityForm::default()
        })
        .unwrap()
        .unwrap();
        assert!(comments.rating.is_none());
        assert_eq!(text_kinds(Some(&comments)), vec!["comments"]);
    }

    #[test]
    fn checklist_needs_all_items() {
        let mut d = FeedbackDuties {
            version: DUTIES_VERSION.into(),
            confirmed: DUTIES.iter().map(|s| (*s).to_owned()).collect(),
            kinds: vec!["reviews".into()],
        };
        assert!(d.complete());
        d.confirmed.pop();
        assert!(!d.complete());
        d.confirmed.push("youth".into());
        d.confirmed.push("other".into());
        assert!(!d.complete());
    }
}
