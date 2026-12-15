//! Store design (`look@1`, draft 7): sync of the signed look,
//! loading all files in a fixed order with a hard length limit, verification and
//! rebuild with `fsip-look`, cache per (look hash, checker version),
//! turning off by user and policy. The UI only gets the resolved
//! look and newly created files; never a store's fonts.

use std::collections::BTreeMap;

use fsip_delivery::Fetcher as _;
use fsip_look::json::StrictJson;
use fsip_look::{BundleOptions, Options, Resolved};
use fsip_policy::LookLevel;
use fsip_protocol::ServerId;
use serde::{Deserialize, Serialize};

use crate::core::ClientCore;
use crate::error::{ClientError, Result};
use crate::net::Transport;
use crate::prefs::{StoreDesigns, StoreMotion};
use crate::scope::CacheScope;

const CACHE_RESOLVED: &str = "look-resolved";
const CACHE_ASSETS: &str = "look-assets";

/// What the UI draws for a store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookView {
    /// `full` (design), `static` (without motion and video), `colors` (color only),
    /// `default` (the store has no look), `off` (turned off).
    pub state: String,
    /// Why not `full`: `user`, `store`, `policy`, `unverified`, `locked`,
    /// `rejected`, `clock`; empty otherwise.
    pub reason: Option<String>,
    /// Code of the first rejection (diagnosis "Design not shown").
    pub code: Option<String>,
    /// Resolved look (only with `full`/`static`).
    pub resolved: Option<Resolved>,
    /// Motion per the user (`full`, `reduced`, `off`); the system can lower it further.
    pub motion: String,
    /// Play videos.
    pub video: bool,
    /// Use the look's fonts.
    pub fonts: bool,
    /// Motion of this store paused.
    pub paused: bool,
    /// "Use this store's design" is on.
    pub store_design: bool,
    /// The user may change the settings (policy).
    pub user_can_change: bool,
    /// Hash of the look (key for files).
    pub hash: Option<String>,
}

/// Verified file for the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookAsset {
    /// `data:` URL of the newly created file (image: PNG; video: verified unchanged).
    pub url: String,
    /// Still image for animated images.
    pub still: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Cached {
    rejected: bool,
    code: Option<String>,
    resolved: Option<Resolved>,
}

/// Preferred video codecs per platform (3.3, measurement C-17 open).
pub fn video_codecs() -> Vec<String> {
    let list: &[&str] = if cfg!(target_os = "macos") {
        &["h264", "vp9", "av1"]
    } else {
        &["vp9", "h264", "av1"]
    };
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn level_name(l: LookLevel) -> &'static str {
    match l {
        LookLevel::Off => "off",
        LookLevel::Colors => "colors",
        LookLevel::Static => "static",
        LookLevel::Full => "full",
    }
}

impl<T: Transport> ClientCore<T> {
    /// Design of a store. `tz_offset_min`: offset of the wall clock from UTC in
    /// minutes (for variants with `clock: local`).
    pub async fn store_look(&self, id: &ServerId, tz_offset_min: i32) -> Result<LookView> {
        let rec = self.record(id)?;
        let rules = &self.policy().ui.store_look;
        let prefs = self.ui_prefs()?;
        let sp = self.server_prefs(id);
        let user_ok = rules.user_can_change;
        let mut v = LookView {
            state: "off".into(),
            reason: None,
            code: None,
            resolved: None,
            motion: match if user_ok {
                prefs.store_motion
            } else {
                StoreMotion::Full
            } {
                StoreMotion::Full => "full",
                StoreMotion::Reduced => "reduced",
                StoreMotion::Off => "off",
            }
            .into(),
            video: rules.video && (!user_ok || prefs.store_videos),
            fonts: rules.custom_fonts && (!user_ok || prefs.store_fonts),
            paused: sp.motion_paused,
            store_design: sp.design,
            user_can_change: user_ok,
            hash: None,
        };
        // Locked (ID changed): always without a look (T3).
        if rec.alarm.is_some() {
            v.reason = Some("locked".into());
            return Ok(v);
        }
        let mut level = rules.level;
        let mut reason = (level < LookLevel::Full).then_some("policy");
        if !rec.confirmed && !rec.managed && rules.unverified < level {
            level = rules.unverified;
            reason = Some("unverified");
        }
        if user_ok {
            let user = match prefs.store_designs {
                StoreDesigns::On => LookLevel::Full,
                StoreDesigns::Colors => LookLevel::Colors,
                StoreDesigns::Off => LookLevel::Off,
            };
            if user < level {
                level = user;
                reason = Some("user");
            }
            if !sp.design && level > LookLevel::Off {
                level = LookLevel::Off;
                reason = Some("store");
            }
        }
        v.reason = reason.map(str::to_owned);
        if level <= LookLevel::Colors {
            // With "off" and "colors only" the client loads neither look nor files (7.2 no. 7).
            v.state = level_name(level).into();
            return Ok(v);
        }
        let name = fsip_protocol::snapshot::names::LOOK;
        let Some(fref) = rec.files.get(name).copied() else {
            v.state = "default".into();
            v.reason = None;
            return Ok(v);
        };
        let hash = fref.hash.to_string();
        v.hash = Some(hash.clone());
        let key = format!("{hash}:{}", fsip_look::CHECKER_VERSION);
        let cached: Option<Cached> =
            self.db
                .cached(id, &CacheScope::public(), CACHE_RESOLVED, &key)?;
        // Variants change by date: the resolved state only applies to the same day.
        let now = (!rec.status.clock_warning).then(|| self.now());
        let day = now.map_or(0, |n| (n + i64::from(tz_offset_min) * 60).div_euclid(3600));
        let key_day = format!("{key}:{day}");
        let cached = cached.filter(|_| {
            self.db
                .cached::<String>(id, &CacheScope::public(), "look-day", &key_day)
                .ok()
                .flatten()
                .is_some()
        });
        let c = match cached {
            Some(c) => c,
            None => {
                let c = self.check_look(id, now, tz_offset_min).await?;
                self.db
                    .put_cache(id, &CacheScope::public(), CACHE_RESOLVED, &key, &c)?;
                self.db
                    .put_cache(id, &CacheScope::public(), "look-day", &key_day, &key_day)?;
                c
            }
        };
        if c.rejected {
            v.state = "off".into();
            v.reason = Some("rejected".into());
            v.code = c.code;
            return Ok(v);
        }
        if rec.status.clock_warning {
            v.reason = Some("clock".into());
        }
        v.state = level_name(level).into();
        v.resolved = c.resolved;
        Ok(v)
    }

    async fn check_look(
        &self,
        id: &ServerId,
        now: Option<i64>,
        tz_offset_min: i32,
    ) -> Result<Cached> {
        let name = fsip_protocol::snapshot::names::LOOK;
        let mut ctx = self.ctx(id)?;
        let doc: Option<StrictJson> = ctx.target(self, name).await?;
        self.finish(&mut ctx)?;
        let Some(doc) = doc else {
            return Ok(Cached::default());
        };
        let bytes = serde_json::to_vec(&doc.0).map_err(|e| ClientError::State(e.to_string()))?;
        if let Err(e) = fsip_look::json::check_value(&doc.0) {
            return Ok(Cached {
                rejected: true,
                code: Some(format!("look.json: {e}")),
                resolved: None,
            });
        }
        let d = fsip_look::check_document(&bytes);
        if d.rejected() {
            return Ok(Cached {
                rejected: true,
                code: d
                    .messages
                    .iter()
                    .find(|m| m.is_error())
                    .map(|m| m.code.clone()),
                resolved: None,
            });
        }
        // Files: sorted keys, hard length limit = `bytes`, exactly one
        // video version per preference list (T10). Policy upper bound per store.
        let codecs = video_codecs();
        let mut decls: BTreeMap<String, fsip_look::AssetDecl> = BTreeMap::new();
        for l in d.base.iter().chain(d.variants.iter().map(|(_, l)| l)) {
            for (k, a) in &l.assets {
                decls.entry(k.clone()).or_insert_with(|| a.clone());
            }
        }
        let max = self.policy().ui.store_look.max_bytes;
        let mut total = 0u64;
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for (k, a) in &decls {
            let (h, n) = if a.kind == "video" {
                match codecs
                    .iter()
                    .find_map(|c| a.renditions.iter().find(|r| &r.codec == c))
                {
                    Some(r) => (r.hash.clone(), r.bytes),
                    None => continue,
                }
            } else {
                (a.hash.clone(), a.bytes)
            };
            total = total.saturating_add(n);
            if total > max {
                return Ok(Cached {
                    rejected: true,
                    code: Some("look.budget.bytes".into()),
                    resolved: None,
                });
            }
            let hex = h.trim_start_matches("sha256:");
            let url = format!("{}/assets/{hex}", ctx.loc.public);
            let limit = usize::try_from(n).unwrap_or(usize::MAX);
            if let Ok(b) = ctx.fetcher.fetch(&url, limit).await {
                files.insert(k.clone(), b);
            }
        }
        let b = fsip_look::check_bundle(
            &bytes,
            &mut |k, _, _| files.get(k).cloned(),
            &BundleOptions {
                resolve: Options {
                    now,
                    local_offset: i64::from(tz_offset_min) * 60,
                },
                all_renditions: false,
                video_codecs: codecs.clone(),
                resolve_variants: false,
            },
        );
        if b.rejected {
            return Ok(Cached {
                rejected: true,
                code: b
                    .messages
                    .iter()
                    .find(|m| m.is_error())
                    .map(|m| m.code.clone()),
                resolved: None,
            });
        }
        // Remember newly created files (never fonts: fsip-look passes none on).
        let mut assets: BTreeMap<String, LookAsset> = BTreeMap::new();
        for (k, p) in &b.prepared {
            if p.mime == "font/woff2" || (p.data.is_empty() && p.still.is_none()) {
                continue;
            }
            let url = if p.data.is_empty() {
                None
            } else {
                Some(format!(
                    "data:{};base64,{}",
                    p.mime,
                    crate::core::b64(&p.data)
                ))
            };
            let still = p
                .still
                .as_ref()
                .map(|s| format!("data:image/png;base64,{}", crate::core::b64(s)));
            assets.insert(
                k.clone(),
                LookAsset {
                    url: url.or_else(|| still.clone()).unwrap_or_default(),
                    still,
                },
            );
        }
        let rec = self.record(id)?;
        let hash = rec
            .files
            .get(name)
            .map(|f| f.hash.to_string())
            .unwrap_or_default();
        self.db.put_cache(
            id,
            &CacheScope::public(),
            CACHE_ASSETS,
            &format!("{hash}:{}", fsip_look::CHECKER_VERSION),
            &assets,
        )?;
        Ok(Cached {
            rejected: false,
            code: None,
            resolved: b.resolved,
        })
    }

    /// Verified file of a look for the UI (only after [`Self::store_look`]).
    pub fn look_asset(&self, id: &ServerId, key: &str) -> Result<LookAsset> {
        let rec = self.record(id)?;
        let name = fsip_protocol::snapshot::names::LOOK;
        let hash = rec
            .files
            .get(name)
            .map(|f| f.hash.to_string())
            .ok_or_else(|| ClientError::NotFound("look".into()))?;
        let all: BTreeMap<String, LookAsset> = self
            .db
            .cached(
                id,
                &CacheScope::public(),
                CACHE_ASSETS,
                &format!("{hash}:{}", fsip_look::CHECKER_VERSION),
            )?
            .ok_or_else(|| ClientError::NotFound("look".into()))?;
        all.get(key)
            .cloned()
            .ok_or_else(|| ClientError::NotFound(format!("look asset {key}")))
    }

    /// "Use this store's design" and pause per store.
    pub fn set_store_look_prefs(
        &self,
        id: &ServerId,
        design: Option<bool>,
        paused: Option<bool>,
    ) -> Result<()> {
        self.record(id)?;
        let mut p = self.server_prefs(id);
        if let Some(d) = design {
            p.design = d;
        }
        if let Some(x) = paused {
            p.motion_paused = x;
        }
        self.put_server_prefs(id, &p)
    }

    /// Flash check for frames of a video that the UI samples before the first
    /// display (3.3): `true` = show only the still image.
    pub fn look_video_flashes(&self, samples: &[fsip_look::flash::Sample]) -> bool {
        let ok = samples.len() <= 4000
            && samples.iter().all(|s| {
                s.luma.len() == fsip_look::flash::GRID * fsip_look::flash::GRID
                    && s.red.len() == s.luma.len()
                    && s.t.is_finite()
                    && s.luma.iter().all(|l| l.is_finite())
            });
        !ok || fsip_look::flash::flashes_per_second(samples) > fsip_look::limits::FLASHES_PER_SECOND
    }
}
