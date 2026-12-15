//! `fsip-look`: checker and resolver for the FSIP profile `look@1`, the same
//! library in client, CLI, FSIP Studio and server ("one checker for all").
//!
//! Flow (7.1): parse the document strictly ([`json`]) → check schema, limits, budgets,
//! flash protection and variants ([`check`]) → check and rebuild every file
//! ([`media`]) → resolve: palette per scheme, contrast correction, scrims,
//! motions as keyframes ([`resolve`]). The UI draws only from the
//! resolved look; strings from the store never become CSS.

pub mod check;
pub mod color;
pub mod flash;
pub mod fonts;
pub mod fx;
pub mod json;
pub mod limits;
pub mod media;
pub mod model;
pub mod motion;
pub mod msg;
pub mod resolve;
pub mod templates;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use check::DocCheck;
pub use media::Prepared;
pub use model::{AssetDecl, Look};
pub use msg::{Message, Severity};
pub use resolve::{AssetState, Options, Resolved};

/// Checker version. A new version re-checks cached looks.
pub const CHECKER_VERSION: u32 = 1;

/// File kind of a `look` document (spec §1.5).
pub const PAYLOAD_TYPE: &str = "application/vnd.fsip.look+json";

/// Logical name in the snapshot.
pub const SNAPSHOT_NAME: &str = "look/v1";

/// Reads and checks a document (without files).
pub fn check_document(bytes: &[u8]) -> DocCheck {
    match json::parse(bytes) {
        Ok(v) => check::check_value(&v),
        Err(e) => DocCheck {
            base: None,
            variants: Vec::new(),
            messages: vec![Message::error(
                "look.json",
                "",
                format!("The look cannot be read: {e}."),
            )],
        },
    }
}

/// Budget usage (for the check bar in Studio and `fsip look check`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Budgets {
    /// Bytes of the files without video.
    pub bytes: u64,
    /// Limit.
    pub bytes_max: u64,
    /// Bytes of the videos (largest rendition per video).
    pub video_bytes: u64,
    /// Entries in `assets`.
    pub assets: usize,
    /// Limit.
    pub assets_max: usize,
    /// Layers in total.
    pub layers: usize,
    /// Custom motions.
    pub motions: usize,
    /// Limit.
    pub motions_max: usize,
    /// Styles.
    pub styles: usize,
    /// Limit.
    pub styles_max: usize,
    /// Effects.
    pub effects: usize,
    /// Decoded megapixels.
    pub megapixels: f64,
    /// Nine-slice images (surfaces, tiles, styles, buttons).
    #[serde(default)]
    pub slices: usize,
    /// Button styles.
    #[serde(default)]
    pub buttons: usize,
}

/// Budget usage of a look.
pub fn budgets(l: &Look) -> Budgets {
    let mut b = Budgets {
        bytes_max: limits::ASSET_BYTES,
        assets_max: limits::ASSETS,
        motions_max: limits::MOTIONS,
        styles_max: limits::STYLES,
        assets: l.assets.len(),
        motions: l.motions.len(),
        styles: l.styles.len(),
        ..Budgets::default()
    };
    for a in l.assets.values() {
        if a.kind == "video" {
            b.video_bytes += a.renditions.iter().map(|r| r.bytes).max().unwrap_or(0);
        } else {
            b.bytes += a.bytes;
        }
        if let (Some(w), Some(h)) = (a.w, a.h) {
            b.megapixels += f64::from(w) * f64::from(h) * f64::from(a.frames.unwrap_or(1)) / 1e6;
        }
    }
    let mut count = |ls: &[model::Layer]| {
        b.layers += ls.len();
        b.effects += ls.iter().filter(|x| x.kind == "fx").count();
    };
    for s in l.surfaces.values() {
        count(&s.layers);
    }
    for s in l.styles.values() {
        count(&s.layers);
        if let Some(sf) = &s.surface {
            count(&sf.layers);
        }
    }
    let slices = |fs: &[model::Fill]| {
        fs.iter()
            .filter(|f| matches!(f, model::Fill::Slice { .. }))
            .count()
    };
    b.slices = l.surfaces.values().map(|s| slices(&s.fills)).sum::<usize>()
        + l.tiles
            .values()
            .filter_map(|t| t.surface.as_ref())
            .map(|s| slices(&s.fills))
            .sum::<usize>()
        + l.styles
            .values()
            .filter_map(|t| t.surface.as_ref())
            .map(|s| slices(&s.fills))
            .sum::<usize>()
        + l.buttons
            .values()
            .flat_map(|b| std::iter::once(&b.face).chain(b.states.values()))
            .filter_map(|f| f.fills.as_deref())
            .map(slices)
            .sum::<usize>();
    b.buttons = l.buttons.len();
    b
}

/// Options for [`check_bundle`].
#[derive(Debug, Clone, Default)]
pub struct BundleOptions {
    /// Time and clock for variants.
    pub resolve: Options,
    /// Check all video renditions (tools, server); otherwise only the first one that
    /// `video_codecs` names (client).
    pub all_renditions: bool,
    /// The client's codec preference list.
    pub video_codecs: Vec<String>,
    /// Also resolve variants to collect contrast notices for all variants.
    pub resolve_variants: bool,
}

/// Result of a complete check.
#[derive(Debug, Clone, Default)]
pub struct Bundle {
    /// Document rejected (the client shows the default).
    pub rejected: bool,
    /// Messages (document, files, contrast).
    pub messages: Vec<Message>,
    /// Resolved look (base look or active variant).
    pub resolved: Option<Resolved>,
    /// Rebuilt files per key (video: chosen rendition).
    pub prepared: BTreeMap<String, Prepared>,
    /// Budgets of the base look.
    pub budgets: Budgets,
}

/// Returns the bytes of a file (key, entry, rendition) or `None`.
pub type Fetch<'a> = dyn FnMut(&str, &AssetDecl, usize) -> Option<Vec<u8>> + 'a;

/// Checks a document including files and resolves it. `fetch(key, decl, rendition)`
/// returns the bytes of a file (video: of the rendition) or `None` if it is missing.
/// Files are requested in a fixed order (sorted keys) (T10).
pub fn check_bundle(bytes: &[u8], fetch: &mut Fetch<'_>, o: &BundleOptions) -> Bundle {
    let doc = check_document(bytes);
    let mut out = Bundle {
        rejected: doc.rejected(),
        messages: doc.messages.clone(),
        ..Bundle::default()
    };
    let Some(base) = doc.base.as_ref().filter(|_| !out.rejected) else {
        out.rejected = true;
        return out;
    };
    out.budgets = budgets(base);
    // File table across all variants (variants cannot extend it, but
    // a patch can change entries): union.
    let mut decls: BTreeMap<String, AssetDecl> = base.assets.clone();
    for (_, l) in &doc.variants {
        for (k, a) in &l.assets {
            decls.entry(k.clone()).or_insert_with(|| a.clone());
        }
    }
    let mut states: BTreeMap<String, AssetState> = BTreeMap::new();
    for (k, d) in &decls {
        let renditions: Vec<usize> = if d.kind != "video" {
            vec![0]
        } else if o.all_renditions {
            (0..d.renditions.len()).collect()
        } else {
            o.video_codecs
                .iter()
                .find_map(|c| d.renditions.iter().position(|r| &r.codec == c))
                .into_iter()
                .collect()
        };
        let mut state = AssetState::default();
        let mut all_ok = !renditions.is_empty();
        for r in renditions {
            match fetch(k, d, r) {
                None => {
                    all_ok = false;
                    out.messages.push(
                        Message::error(
                            "look.asset.missing",
                            &format!("/assets/{k}"),
                            format!("{k}: the file is missing."),
                        )
                        .with("key", k),
                    );
                }
                Some(b) => match media::check_asset(k, d, &b, r) {
                    Ok(p) => {
                        out.messages.extend(p.messages.iter().cloned());
                        state.luma = state.luma.or(p.luma);
                        state.alpha_max = Some(p.alpha_max);
                        state.grid = state.grid.take().or_else(|| p.grid.clone());
                        state.flash_blocked |= p.flash_blocked;
                        if d.kind == "vector" {
                            state.vector = media::vector::parse(&b).ok();
                        }
                        out.prepared.entry(k.clone()).or_insert(p);
                    }
                    Err(m) => {
                        all_ok = false;
                        out.messages.extend(m);
                    }
                },
            }
        }
        // The reference client never passes fonts on (media::font).
        state.ok = all_ok && d.kind != "font";
        states.insert(k.clone(), state);
    }
    if let Some(now) = o.resolve.now {
        for (m, _) in &doc.variants {
            let t = if m.clock == "local" {
                now + o.resolve.local_offset
            } else {
                now
            };
            if m.until <= t {
                let when = time::OffsetDateTime::from_unix_timestamp(m.until)
                    .map(|d| format!("{} {}, {}", d.month(), d.day(), d.year()))
                    .unwrap_or_default();
                out.messages.push(
                    Message::note(
                        "look.variant.expired",
                        "/variants",
                        format!("Variant “{}” ended on {when}.", m.id),
                    )
                    .with("variant", &m.id),
                );
            }
        }
    }
    let (look, variant) = resolve::pick_variant(base, &doc.variants, &o.resolve);
    let mut rmsgs = Vec::new();
    out.resolved = Some(resolve::resolve(look, variant, &states, &mut rmsgs));
    if o.resolve_variants {
        resolve::resolve(base, None, &states, &mut rmsgs);
        for (m, l) in &doc.variants {
            resolve::resolve(l, Some(m.id.clone()), &states, &mut rmsgs);
        }
    }
    let mut seen = BTreeSet::new();
    for m in rmsgs {
        if seen.insert((m.path.clone(), m.text.clone())) {
            out.messages.push(m);
        }
    }
    out
}
