//! Ratings (`feedback@1`, level 1, change 2027-01-J): read the summary
//! (anonymously under `{pub}`, never with a token), read, set and delete the own rating
//! (only with an account under `{me}`).
//!
//! Ratings are the store's statements about third parties: not signed, never a badge, never
//! compared or sorted across stores. Nothing is stored permanently.
//! No fetch if the store is locked, "Show ratings" is off or the policy
//! forbids it; with an unconfirmed server ID only after a user action.

use std::collections::BTreeMap;

use fsip_protocol::ServerId;
use fsip_protocol::feedback::{
    FeedbackManifest, MyRating, RatingConfig, RatingSummary, SummaryResponse,
};
use serde::Serialize;

use crate::core::ClientCore;
use crate::error::{ClientError, Result};
use crate::net::Transport;
use crate::prefs::FeedbackPref;
use crate::servers::ServerRecord;

/// Ratings area of a product page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RatingView {
    /// `binary`, `stars`, `points`.
    pub scale: String,
    /// Tenths for `points`.
    pub tenths: bool,
    /// The store's labels (keys as in the manifest), resolved.
    pub labels: BTreeMap<String, String>,
    /// Summary (missing: not loaded yet or error).
    pub summary: Option<SummaryView>,
    /// Own rating.
    pub mine: Option<i64>,
    /// May rate (signed in, not read-only).
    pub can_rate: bool,
    /// The store names a sign-in (otherwise no button).
    pub has_auth: bool,
    /// Only accounts with a right to the content (`who: owners`).
    pub owners_only: bool,
    /// `verification.method`.
    pub verification: String,
    /// Load only after a click (unconfirmed server ID).
    pub deferred: bool,
    /// Host of the store for "Collected by …".
    pub host: String,
    /// Rules (`https`).
    pub rules_url: Option<String>,
}

/// Summary in the store's scale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SummaryView {
    /// Number of ratings.
    pub count: u64,
    /// `binary`: share "for" in percent.
    pub up_percent: Option<u32>,
    /// `stars`/`points`: mean as a decimal string.
    pub mean: Option<String>,
    /// Distribution (5 or 11; `binary`: [against, for]).
    pub dist: Vec<u64>,
}

/// Short form on a tile (only with `tile.rating`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardScore {
    /// Scale.
    pub scale: String,
    /// Display value ("4.3", "87%" as a number), missing with too few votes.
    pub value: Option<String>,
    /// Number of ratings.
    pub count: u64,
}

fn summary_view(cfg: &RatingConfig, s: &RatingSummary) -> SummaryView {
    let up_percent = s.up.and_then(|u| {
        (s.count > 0).then(|| u32::try_from(u.saturating_mul(100) / s.count).unwrap_or(100))
    });
    let mut dist = s.dist.clone().unwrap_or_default();
    if cfg.scale == fsip_protocol::feedback::Scale::Binary {
        dist = match s.up {
            Some(u) => vec![s.count.saturating_sub(u), u],
            None => Vec::new(),
        };
    }
    dist.truncate(cfg.buckets());
    SummaryView {
        count: s.count,
        up_percent,
        mean: s.mean.clone().filter(|m| valid_mean(m)),
        dist,
    }
}

/// Mean only as a short decimal number (no server texts in number fields).
fn valid_mean(m: &str) -> bool {
    m.len() <= 6 && m.bytes().all(|b| b.is_ascii_digit() || b == b'.') && m.contains('.')
}

impl<T: Transport> ClientCore<T> {
    /// Effective level from setting and policy (the stricter one applies).
    pub fn feedback_level(&self) -> FeedbackPref {
        let user = self.ui_prefs().map(|p| p.feedback).unwrap_or_default();
        let policy = match self.policy.ui.feedback.as_deref() {
            Some("off") => FeedbackPref::Off,
            Some("read_only") => FeedbackPref::ReadOnly,
            _ => FeedbackPref::On,
        };
        user.min(policy)
    }

    fn feedback_config(&self, rec: &ServerRecord) -> Option<(FeedbackManifest, RatingConfig)> {
        if !rec.manifest.has_profile("feedback") || rec.alarm.is_some() {
            return None;
        }
        let f = rec.manifest.feedback.clone()?;
        f.validate().ok()?;
        let r = f.rating.clone()?;
        Some((f, r))
    }

    fn feedback_url(rec: &ServerRecord, path: &str) -> String {
        let loc =
            fsip_delivery::ServerLocations::new(&rec.origin, &rec.manifest.endpoints_or_default());
        format!("{}/feedback/{path}", loc.public)
    }

    /// Summaries (at most 50 items per query), anonymously.
    pub(crate) async fn feedback_summaries(
        &self,
        rec: &ServerRecord,
        items: &[String],
    ) -> Result<Vec<RatingSummary>> {
        let mut out = Vec::new();
        for chunk in items.chunks(fsip_protocol::feedback::MAX_SUMMARY_ITEMS) {
            let q: Vec<String> = chunk
                .iter()
                .filter(|i| {
                    i.bytes().all(|b| {
                        b.is_ascii_lowercase()
                            || b.is_ascii_digit()
                            || matches!(b, b'.' | b'-' | b'_')
                    })
                })
                .cloned()
                .collect();
            if q.is_empty() {
                continue;
            }
            let url = Self::feedback_url(rec, &format!("summary?items={}", q.join(",")));
            self.policy.check_transport(&url)?;
            self.policy.check_reference(rec.zone, &url)?;
            // No token to {pub} (spec §5.11).
            let resp = self
                .transport
                .request(rec.zone, fsip_auth::http::HttpRequest::get(url.clone()))
                .await?;
            if resp.status != 200 {
                return Err(ClientError::Fetch(fsip_delivery::FetchError::Status {
                    status: resp.status,
                    url,
                }));
            }
            if resp.body.len() > 256 * 1024 {
                return Err(ClientError::State("summary too large".into()));
            }
            let r: SummaryResponse =
                serde_json::from_slice(&resp.body).map_err(|e| ClientError::Protocol(e.into()))?;
            out.extend(
                r.summaries
                    .into_iter()
                    .filter(|s| q.contains(&s.item.to_string())),
            );
        }
        Ok(out)
    }

    /// Ratings area of a product page (`None`: the store offers no ratings,
    /// the item turns them off or the user has turned them off).
    pub(crate) async fn rating_view(
        &self,
        id: &ServerId,
        page: &fsip_protocol::Item,
    ) -> Option<RatingView> {
        self.rating_view_with(id, page, false).await
    }

    async fn rating_view_with(
        &self,
        id: &ServerId,
        page: &fsip_protocol::Item,
        user_asked: bool,
    ) -> Option<RatingView> {
        let level = self.feedback_level();
        if level == FeedbackPref::Off || page.feedback == Some(false) {
            return None;
        }
        let rec = self.record(id).ok()?;
        let (f, cfg) = self.feedback_config(&rec)?;
        let l = self.localizer(id).await.ok()?;
        let labels = cfg
            .labels
            .iter()
            .flatten()
            .map(|(k, v)| {
                (
                    k.clone(),
                    crate::notify::clean_title(&l.text(v))
                        .chars()
                        .take(24)
                        .collect(),
                )
            })
            .collect();
        let deferred = !rec.confirmed && !user_asked;
        let item = page.entry.id.to_string();
        let summary = if deferred {
            None
        } else {
            self.feedback_summaries(&rec, std::slice::from_ref(&item))
                .await
                .ok()
                .and_then(|v| v.into_iter().find(|s| s.item.as_str() == item))
                .map(|s| summary_view(&cfg, &s))
        };
        let signed_in = rec.account.sub.is_some();
        let mine = if signed_in && !deferred {
            self.my_rating(&rec, &item).await.ok().flatten()
        } else {
            None
        };
        Some(RatingView {
            scale: cfg.scale.as_str().into(),
            tenths: cfg.decimals == Some(1),
            labels,
            summary,
            mine,
            can_rate: signed_in && level == FeedbackPref::On,
            has_auth: rec.manifest.has_profile("auth") && rec.manifest.auth.is_some(),
            owners_only: f.who() == "owners",
            verification: f
                .verification
                .as_ref()
                .map(|v| v.method.clone())
                .unwrap_or_else(|| "none".into()),
            deferred,
            host: crate::servers::normalize_origin(&rec.origin)
                .map(|(_, h, _)| h)
                .unwrap_or_default(),
            rules_url: f.rules_url.clone(),
        })
    }

    /// Load ratings after a click (unconfirmed server ID).
    pub async fn feedback_load(&self, id: &ServerId, item: &str) -> Result<Option<RatingView>> {
        let mut ctx = self.ctx(id)?;
        let page: fsip_protocol::Item = ctx
            .target(self, &fsip_protocol::snapshot::names::item(item))
            .await?
            .ok_or_else(|| ClientError::NotFound(item.to_owned()))?;
        self.finish(&mut ctx)?;
        Ok(self.rating_view_with(id, &page, true).await)
    }

    async fn my_rating(&self, rec: &ServerRecord, item: &str) -> Result<Option<i64>> {
        let path = format!("feedback/items/{item}/mine");
        let resp = self.me_request(rec, "GET", &path).await?;
        match resp.status {
            200 => {
                let m: MyRating = serde_json::from_slice(&resp.body)
                    .map_err(|e| ClientError::Protocol(e.into()))?;
                Ok(Some(m.rating.value))
            }
            404 => Ok(None),
            s => Err(ClientError::Fetch(fsip_delivery::FetchError::Status {
                status: s,
                url: path,
            })),
        }
    }

    /// Set (`Some`) or delete (`None`) the own rating; then the new area.
    pub async fn feedback_rate(
        &self,
        id: &ServerId,
        item: &str,
        value: Option<i64>,
    ) -> Result<Option<RatingView>> {
        if self.feedback_level() != FeedbackPref::On {
            return Err(ClientError::Blocked("ratings are read-only".into()));
        }
        let rec = self.record(id)?;
        let (_, cfg) = self
            .feedback_config(&rec)
            .ok_or_else(|| ClientError::Unsupported("this store has no ratings".into()))?;
        if item.is_empty()
            || !item.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
            })
        {
            return Err(ClientError::NotFound(item.to_owned()));
        }
        let path = format!("feedback/items/{item}/mine");
        let key = {
            let mut b = [0u8; 16];
            rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
            b.iter().map(|x| format!("{x:02x}")).collect::<String>()
        };
        let resp = match value {
            Some(v) => {
                if !cfg.valid(v) {
                    return Err(ClientError::State("value outside the scale".into()));
                }
                let body = serde_json::to_vec(&serde_json::json!({"rating": {"value": v}}))
                    .map_err(|e| ClientError::Protocol(e.into()))?;
                self.me_send(&rec, "PUT", &path, Some(body), Some(&key))
                    .await?
            }
            None => self.me_send(&rec, "DELETE", &path, None, None).await?,
        };
        if !matches!(resp.status, 200 | 201 | 204 | 404) {
            let p: Option<fsip_protocol::Problem> = serde_json::from_slice(&resp.body).ok();
            return Err(ClientError::Redeem {
                reason: p
                    .map(|p| p.fsip_code.to_string())
                    .unwrap_or_else(|| "server".into()),
                retry_after: resp
                    .header("retry-after")
                    .and_then(|v| v.trim().parse().ok()),
            });
        }
        self.feedback_load(id, item).await
    }

    /// Short forms for tiles (only if the store sets `tile.rating` in the layout).
    pub(crate) async fn card_scores(
        &self,
        id: &ServerId,
        items: &[String],
    ) -> BTreeMap<String, CardScore> {
        let mut out = BTreeMap::new();
        if self.feedback_level() == FeedbackPref::Off {
            return out;
        }
        let Ok(rec) = self.record(id) else {
            return out;
        };
        if !rec.confirmed {
            return out;
        }
        let Some((_, cfg)) = self.feedback_config(&rec) else {
            return out;
        };
        for s in self
            .feedback_summaries(&rec, items)
            .await
            .unwrap_or_default()
        {
            let v = summary_view(&cfg, &s);
            out.insert(
                s.item.to_string(),
                CardScore {
                    scale: cfg.scale.as_str().into(),
                    value: v.up_percent.map(|p| p.to_string()).or(v.mean),
                    count: v.count,
                },
            );
        }
        out
    }
}
