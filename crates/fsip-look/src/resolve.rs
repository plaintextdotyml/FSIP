//! Resolver (P-5, P-6): turns the checked look and the media check results
//! into the resolved look: per scheme only `#rrggbb`, numbers within
//! limits, names from lists, contrast decisions, scrim colors,
//! motions as keyframes. The UI draws from this alone.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::color::{self, Rgb};
use crate::fx;
use crate::media::vector::Vector;
use crate::model::*;
use crate::motion::{self, MotionView};
use crate::msg::Message;

/// Version of the "resolved look" format.
pub const FORMAT: u32 = 1;

/// Media check result per asset, as far as the resolver needs it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssetState {
    /// Checked and usable.
    pub ok: bool,
    /// Luminance percentiles.
    pub luma: Option<[f64; 2]>,
    /// Still image only.
    pub flash_blocked: bool,
    /// Highest pixel opacity.
    pub alpha_max: Option<f64>,
    /// Vector (for `vector`).
    pub vector: Option<Vector>,
    /// Luminance in cells (center of nine-slice images).
    #[serde(skip)]
    pub grid: Option<crate::media::image::LumaGrid>,
}

/// Options.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Now (Unix seconds, secured time); `None` = base look only.
    pub now: Option<i64>,
    /// Offset of the wall clock from UTC in seconds (for `clock: local`).
    pub local_offset: i64,
}

/// Gradient stop (resolved).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StopView {
    /// Position.
    pub at: f64,
    /// Color.
    pub color: Rgb,
    /// Opacity.
    pub alpha: f64,
}

/// Fill (resolved).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FillView {
    /// Color.
    Color {
        /// Color.
        color: Rgb,
        /// Opacity.
        alpha: f64,
    },
    /// Linear.
    Linear {
        /// Angle.
        angle: f64,
        /// Stops (for Oklab with intermediate stops).
        stops: Vec<StopView>,
    },
    /// Radial.
    Radial {
        /// Center.
        at: [f64; 2],
        /// Radius.
        radius: f64,
        /// Form.
        shape: String,
        /// Stops.
        stops: Vec<StopView>,
    },
    /// Conic.
    Conic {
        /// Center.
        at: [f64; 2],
        /// Start.
        from: f64,
        /// Stops.
        stops: Vec<StopView>,
    },
    /// Image.
    Image {
        /// Asset.
        asset: String,
        /// Fit.
        fit: String,
        /// Position.
        position: [f64; 2],
        /// Opacity.
        alpha: f64,
    },
    /// Pattern.
    Pattern {
        /// Asset.
        asset: String,
        /// Size.
        size: f64,
        /// Opacity.
        alpha: f64,
        /// Blend mode.
        blend: String,
    },
    /// Nine-slice image (2027-01-K2).
    Slice {
        /// Asset.
        asset: String,
        /// Insets in the image (px): top, right, bottom, left.
        slice: [f64; 4],
        /// Drawn borders (px, after `scale` and limits).
        width: [f64; 4],
        /// Draw the center.
        fill: bool,
        /// `stretch`, `repeat`, `round`, `space`.
        repeat: String,
        /// Without smoothing.
        pixelated: bool,
        /// Opacity.
        alpha: f64,
    },
}

/// Button in one state (resolved, 2027-01-K2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ButtonFaceView {
    /// Fills (empty: transparent).
    pub fills: Vec<FillView>,
    /// Border: color, width, opacity.
    pub border: Option<(Rgb, f64, f64)>,
    /// Shadow.
    pub shadow: Vec<ShadowView>,
    /// Glow.
    pub glow: Option<ShadowView>,
    /// Text color (≥ 4.5:1 against the button or against `plate`).
    pub text: Rgb,
    /// Plate behind the label when the color alone is not enough.
    pub plate: Option<Veil>,
    /// Ring in the scrim's text color: otherwise the button does not stand out
    /// 3:1 from its plate.
    pub ring: bool,
}

/// Button style (resolved, 2027-01-K2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ButtonView {
    /// Radius px (`None`: shape from `mask`).
    pub radius: Option<f64>,
    /// Form.
    pub mask: String,
    /// Text case.
    pub case: String,
    /// Letter spacing em.
    pub tracking: f64,
    /// Horizontal padding px.
    pub padding: f64,
    /// Minimum height px.
    pub min_height: f64,
    /// Motion on press.
    pub motion: String,
    /// States the look styles itself (otherwise the client's feedback).
    pub states: Vec<String>,
    /// Rest state.
    pub idle: ButtonFaceView,
    /// Pointer over it, focus.
    pub hover: ButtonFaceView,
    /// Pressed.
    pub press: ButtonFaceView,
    /// Unavailable (the client additionally dims it).
    pub disabled: ButtonFaceView,
    /// Busy, progress (the client draws its bar on top).
    pub busy: ButtonFaceView,
    /// Color of the progress bar (≥ 3:1 against `busy`).
    pub progress: Rgb,
    /// Text on the bar (≥ 4.5:1).
    pub on_progress: Rgb,
}

/// Shadow layer (resolved).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowView {
    /// x.
    pub x: f64,
    /// y.
    pub y: f64,
    /// Blur.
    pub blur: f64,
    /// Spread.
    pub spread: f64,
    /// Color.
    pub color: Rgb,
    /// Opacity.
    pub alpha: f64,
}

/// Scrim behind text (2.9 level 3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Veil {
    /// Black or white.
    pub color: Rgb,
    /// Opacity.
    pub alpha: f64,
}

/// Text decision of a surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextView {
    /// Text color.
    pub color: Rgb,
    /// Secondary text color.
    pub muted: Rgb,
    /// Scrim.
    pub veil: Option<Veil>,
}

/// Colors of a scrim plate (5.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Guard {
    /// Plate color.
    pub plate: Rgb,
    /// Opacity of the plate (≥ 0.85, visible) or 0 (invisible).
    pub alpha: f64,
    /// Text on the plate.
    pub text: Rgb,
    /// Secondary text on the plate.
    pub text_2: Rgb,
    /// Line.
    pub line: Rgb,
    /// Accent (primary button), ≥ 3:1 against the plate.
    pub accent: Rgb,
    /// Text on the accent, ≥ 4.5:1.
    pub on_accent: Rgb,
    /// Dark plate?
    pub dark: bool,
}

/// Layer (resolved).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerView {
    /// Kind.
    pub kind: String,
    /// Asset.
    pub asset: Option<String>,
    /// Fill.
    pub fill: Option<FillView>,
    /// Effect (name for this client).
    pub fx: Option<String>,
    /// Effect parameters.
    pub params: BTreeMap<String, f64>,
    /// Effect colors.
    pub colors: Vec<Rgb>,
    /// Seed.
    pub seed: u32,
    /// Animated.
    pub animate: bool,
    /// Decorative text.
    pub text: Option<String>,
    /// `back`/`front`.
    pub z: String,
    /// Anchor point.
    pub anchor: [f64; 2],
    /// Offset.
    pub offset: [f64; 2],
    /// Size.
    pub size: LayerSize,
    /// Rotation.
    pub rotate: f64,
    /// Mirroring.
    pub flip: String,
    /// Opacity.
    pub opacity: f64,
    /// Mask.
    pub mask: Option<Mask>,
    /// Blend mode.
    pub blend: String,
    /// Blur.
    pub blur: f64,
    /// Bleed.
    pub bleed: f64,
    /// Narrow.
    pub narrow: String,
    /// Motion.
    pub motion: Vec<Trigger>,
}

/// Surface (resolved).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurfaceView {
    /// Fills.
    pub fills: Vec<FillView>,
    /// Radius px.
    pub radius: Option<f64>,
    /// Border: color, width, opacity.
    pub border: Option<(Rgb, f64, f64)>,
    /// Shadow.
    pub shadow: Vec<ShadowView>,
    /// Sheen.
    pub gloss: Option<Gloss>,
    /// Padding px.
    pub padding: Option<f64>,
    /// `scroll`/`fixed`.
    pub attach: String,
    /// Parallax.
    pub parallax: f64,
    /// Width.
    pub width: String,
    /// Minimum height.
    pub min_height: f64,
    /// Top edge.
    pub edge_top: Option<Edge>,
    /// Bottom edge.
    pub edge_bottom: Option<Edge>,
    /// Glass.
    pub glass: f64,
    /// Text.
    pub text: TextView,
    /// Protective plate.
    pub guard: Guard,
    /// Layers.
    pub layers: Vec<LayerView>,
    /// Busy background (image, video, effect): plates always visible.
    pub busy: bool,
}

/// Title of a style.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleView {
    /// Role.
    pub role: String,
    /// Size.
    pub size: Option<f64>,
    /// Fill the width.
    pub fit: bool,
    /// Color (checked).
    pub color: Option<Rgb>,
}

/// Style (resolved).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyleView {
    /// Surface.
    pub surface: SurfaceView,
    /// Title.
    pub title: Option<TitleView>,
    /// Tile style.
    pub tile: Option<String>,
    /// Alignment.
    pub align: String,
    /// Motion.
    pub motion: Vec<Trigger>,
    /// Scheme of the style.
    pub scheme: String,
    /// Accent of the style.
    pub accent: Rgb,
    /// Text on the accent.
    pub on_accent: Rgb,
}

/// Tile style (resolved, scheme-dependent part).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileView {
    /// Variant.
    pub variant: String,
    /// Aspect ratio.
    pub aspect: String,
    /// Radius px.
    pub radius: Option<f64>,
    /// Mask.
    pub mask: Option<Mask>,
    /// Position of the name.
    pub name: String,
    /// Surface.
    pub surface: SurfaceView,
    /// Sheen.
    pub gloss: Option<Gloss>,
    /// Hover.
    pub hover: String,
    /// Details.
    pub meta: Vec<String>,
}

/// Ein Schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SchemeView {
    /// All roles.
    pub colors: BTreeMap<String, Rgb>,
    /// Text on the accent.
    pub on_accent: Rgb,
    /// Accent as a marker on `bg` (≥ 3:1).
    pub accent_mark: Rgb,
    /// Surfaces (all eight; default where the look names none).
    pub surfaces: BTreeMap<String, SurfaceView>,
    /// Styles.
    pub styles: BTreeMap<String, StyleView>,
    /// Tile styles.
    pub tiles: BTreeMap<String, TileView>,
    /// Button styles (`primary`, `secondary`, `link`), only those the look names.
    #[serde(default)]
    pub buttons: BTreeMap<String, ButtonView>,
}

/// Font of a role (resolved).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoleView {
    /// Library name (bundled).
    pub font: String,
    /// Weight.
    pub weight: f64,
    /// Letter spacing em.
    pub tracking: f64,
    /// Line height.
    pub leading: f64,
    /// Text case.
    pub case: String,
    /// Style.
    pub style: String,
    /// Size px.
    pub size: f64,
}

/// Typography (resolved).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypeView {
    /// Poster.
    pub display: RoleView,
    /// Headings.
    pub heading: RoleView,
    /// Text.
    pub text: RoleView,
    /// Features.
    pub features: Vec<String>,
}

/// Asset for the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetView {
    /// Kind.
    pub kind: String,
    /// Width.
    pub w: Option<u32>,
    /// Height.
    pub h: Option<u32>,
    /// Alt-Text.
    pub alt: Option<String>,
    /// Ornament.
    pub decorative: bool,
    /// Poster (video).
    pub poster: Option<String>,
    /// Still image only.
    pub still_only: bool,
    /// Vector.
    pub vector: Option<Vector>,
}

/// Resolved look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolved {
    /// Format version.
    pub format: u32,
    /// Checker version.
    pub checker: u32,
    /// Active variant.
    pub variant: Option<String>,
    /// Schemes of the stage.
    pub schemes: Vec<String>,
    /// Motion level of the look.
    pub motion_level: String,
    /// Density.
    pub density: String,
    /// Radii px.
    pub radius: BTreeMap<String, f64>,
    /// Typography.
    #[serde(rename = "type")]
    pub type_: TypeView,
    /// Mask of the tile images.
    pub tile_mask: Option<Mask>,
    /// Mask of the images.
    pub image_mask: Option<Mask>,
    /// Motions (custom and used predefined ones).
    pub motions: BTreeMap<String, MotionView>,
    /// Product page.
    pub product: ProductSpec,
    /// Files.
    pub assets: BTreeMap<String, AssetView>,
    /// Light.
    pub light: Option<SchemeView>,
    /// Dark.
    pub dark: Option<SchemeView>,
    /// Minimum age.
    pub age_rating: Option<u8>,
}

/// The client's default palette per scheme.
pub fn client_palette(dark: bool) -> BTreeMap<String, Rgb> {
    let p = |s: &str| Rgb::parse(s).unwrap_or(Rgb::BLACK);
    let mut m = BTreeMap::new();
    let (bg, surface, surface_2, text, muted, line, accent) = if dark {
        (
            "#1c1c1f", "#242428", "#18181a", "#ececee", "#a3a5ac", "#2d2d32", "#8d919c",
        )
    } else {
        (
            "#ffffff", "#ffffff", "#f6f6f7", "#1a1b1f", "#63656d", "#ececef", "#3b3e46",
        )
    };
    for (k, v) in [
        ("bg", bg),
        ("surface", surface),
        ("surface_2", surface_2),
        ("text", text),
        ("text_muted", muted),
        ("line", line),
        ("accent", accent),
    ] {
        m.insert(k.to_owned(), p(v));
    }
    m
}

fn full_palette(look: &Look, dark: bool, accent_override: Option<Rgb>) -> BTreeMap<String, Rgb> {
    let mut m = client_palette(dark);
    let own = if dark {
        &look.palette_dark
    } else {
        &look.palette_light
    };
    for (k, v) in own {
        m.insert(k.clone(), *v);
    }
    if let Some(a) = accent_override {
        m.insert("accent".into(), a);
    }
    let accent = m.get("accent").copied().unwrap_or(Rgb::BLACK);
    m.entry("accent_2".into()).or_insert(accent);
    for i in 1..=8 {
        m.entry(format!("c{i}")).or_insert(accent);
    }
    m
}

/// Possible range of the background: darkest and lightest color.
#[derive(Debug, Clone, Copy)]
struct Range {
    lo: Rgb,
    hi: Rgb,
}

impl Range {
    fn solid(c: Rgb) -> Self {
        Self { lo: c, hi: c }
    }
    fn any() -> Self {
        Self {
            lo: Rgb::BLACK,
            hi: Rgb::WHITE,
        }
    }
    fn union(self, o: Self) -> Self {
        let pick = |a: Rgb, b: Rgb, dark: bool| {
            if (a.luminance() < b.luminance()) == dark {
                a
            } else {
                b
            }
        };
        Self {
            lo: pick(pick(self.lo, self.hi, true), pick(o.lo, o.hi, true), true),
            hi: pick(
                pick(self.lo, self.hi, false),
                pick(o.lo, o.hi, false),
                false,
            ),
        }
    }
    fn lum(&self) -> (f64, f64) {
        let (a, b) = (self.lo.luminance(), self.hi.luminance());
        (a.min(b), a.max(b))
    }
    /// Overlays color(s) with opacity.
    fn over(self, colors: &[(Rgb, f64)]) -> Self {
        let mut lo = None::<Rgb>;
        let mut hi = None::<Rgb>;
        for (c, a) in colors {
            for base in [self.lo, self.hi] {
                let x = c.over(base, *a);
                if lo.is_none_or(|l| x.luminance() < l.luminance()) {
                    lo = Some(x);
                }
                if hi.is_none_or(|h| x.luminance() > h.luminance()) {
                    hi = Some(x);
                }
            }
        }
        Self {
            lo: lo.unwrap_or(self.lo),
            hi: hi.unwrap_or(self.hi),
        }
    }
}

fn gray_of(l: f64) -> Rgb {
    let v = color::unlin(l.clamp(0.0, 1.0));
    Rgb::from_f([v, v, v])
}

struct Ctx<'a> {
    look: &'a Look,
    pal: BTreeMap<String, Rgb>,
    assets: &'a BTreeMap<String, AssetState>,
    msgs: &'a mut Vec<Message>,
    scheme: &'static str,
}

impl Ctx<'_> {
    fn c(&self, r: &ColorRef) -> Rgb {
        match r {
            ColorRef::Hex(c) => *c,
            ColorRef::Role(n) => self.pal.get(n).copied().unwrap_or(Rgb::BLACK),
        }
    }

    fn asset_ok(&self, k: &str) -> bool {
        self.assets.get(k).is_some_and(|a| a.ok)
    }

    fn stops(&self, space: &str, stops: &[Stop]) -> Vec<StopView> {
        let base: Vec<StopView> = stops
            .iter()
            .map(|s| StopView {
                at: s.at,
                color: self.c(&s.color),
                alpha: s.alpha,
            })
            .collect();
        if space != "oklab" {
            return base;
        }
        // Oklab: 16 intermediate stops per segment, computed in sRGB.
        let mut out = Vec::new();
        for w in base.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            for i in 0..16 {
                let t = f64::from(i) / 16.0;
                out.push(StopView {
                    at: a.at + (b.at - a.at) * t,
                    color: color::mix_oklab(a.color, b.color, t),
                    alpha: a.alpha + (b.alpha - a.alpha) * t,
                });
            }
        }
        if let Some(l) = base.last() {
            out.push(l.clone());
        }
        out
    }

    fn fill(&self, f: &Fill) -> Option<FillView> {
        self.fill_in(f, crate::limits::SLICE_DRAWN)
    }

    fn fill_in(&self, f: &Fill, max_drawn: f64) -> Option<FillView> {
        Some(match f {
            Fill::Slice {
                asset,
                insets,
                width,
                center,
                repeat,
                scale,
                pixelated,
                alpha,
            } => {
                if !self.asset_ok(asset) {
                    return None;
                }
                let mut w = width.unwrap_or(*insets).map(|n| n * scale);
                let widest = w.iter().copied().fold(0.0, f64::max);
                if widest > max_drawn {
                    let k = max_drawn / widest;
                    w = w.map(|n| (n * k * 100.0).round() / 100.0);
                }
                FillView::Slice {
                    asset: asset.clone(),
                    slice: *insets,
                    width: w,
                    fill: center != "none",
                    repeat: repeat.clone(),
                    pixelated: *pixelated,
                    alpha: *alpha,
                }
            }
            Fill::Color { color, alpha } => FillView::Color {
                color: self.c(color),
                alpha: *alpha,
            },
            Fill::Linear {
                angle,
                space,
                stops,
            } => FillView::Linear {
                angle: *angle,
                stops: self.stops(space, stops),
            },
            Fill::Radial {
                at,
                radius,
                shape,
                space,
                stops,
            } => FillView::Radial {
                at: *at,
                radius: *radius,
                shape: shape.clone(),
                stops: self.stops(space, stops),
            },
            Fill::Conic {
                at,
                from,
                space,
                stops,
            } => FillView::Conic {
                at: *at,
                from: *from,
                stops: self.stops(space, stops),
            },
            Fill::Image {
                asset,
                fit,
                position,
                alpha,
            } => {
                if !self.asset_ok(asset) {
                    return None;
                }
                FillView::Image {
                    asset: asset.clone(),
                    fit: fit.clone(),
                    position: *position,
                    alpha: *alpha,
                }
            }
            Fill::Pattern {
                asset,
                size,
                alpha,
                blend,
            } => {
                if !self.asset_ok(asset) {
                    return None;
                }
                FillView::Pattern {
                    asset: asset.clone(),
                    size: *size,
                    alpha: *alpha,
                    blend: blend.clone(),
                }
            }
        })
    }

    /// Range of the background after the fills.
    fn range_of(&self, base: Range, fills: &[FillView]) -> Range {
        let mut r = base;
        for f in fills {
            r = match f {
                FillView::Color { color, alpha } => r.over(&[(*color, *alpha)]),
                FillView::Linear { stops, .. }
                | FillView::Radial { stops, .. }
                | FillView::Conic { stops, .. } => {
                    let cs: Vec<(Rgb, f64)> = stops.iter().map(|s| (s.color, s.alpha)).collect();
                    r.over(&cs)
                }
                FillView::Image { asset, alpha, .. } => {
                    let l = self
                        .assets
                        .get(asset)
                        .and_then(|a| a.luma)
                        .unwrap_or([0.0, 1.0]);
                    r.over(&[(gray_of(l[0]), *alpha), (gray_of(l[1]), *alpha)])
                }
                FillView::Pattern {
                    asset,
                    alpha,
                    blend,
                    ..
                } => {
                    let st = self.assets.get(asset);
                    let l = st.and_then(|a| a.luma).unwrap_or([0.0, 1.0]);
                    let a = alpha * st.and_then(|s| s.alpha_max).unwrap_or(1.0);
                    let (lo, hi) = r.lum();
                    match blend.as_str() {
                        // Multiply only darkens, negative multiply only lightens.
                        "multiply" => Range {
                            lo: gray_of(lo * (1.0 - a + a * l[0])),
                            hi: r.hi,
                        },
                        "screen" => Range {
                            lo: r.lo,
                            hi: gray_of(1.0 - (1.0 - hi) * (1.0 - a * l[1])),
                        },
                        "normal" => r.over(&[(gray_of(l[0]), a), (gray_of(l[1]), a)]),
                        _ => r.over(&[(Rgb::BLACK, a / 2.0), (Rgb::WHITE, a / 2.0)]),
                    }
                }
                FillView::Slice {
                    asset,
                    alpha,
                    fill,
                    slice,
                    ..
                } => {
                    // Text and labels sit in the center: only it counts. Without
                    // a center the background stays.
                    if !*fill {
                        r
                    } else {
                        let st = self.assets.get(asset);
                        let center = st.and_then(|s| s.grid.as_ref()).and_then(|g| {
                            let [w, h] = g.size;
                            g.range([
                                slice[3],
                                slice[0],
                                f64::from(w) - slice[1],
                                f64::from(h) - slice[2],
                            ])
                        });
                        let (l, amin, amax) = match center {
                            Some((lo, hi, a0, a1)) if lo <= hi => ([lo, hi], a0, a1),
                            Some((_, _, a0, a1)) => ([0.0, 0.0], a0, a1),
                            None => (
                                st.and_then(|a| a.luma).unwrap_or([0.0, 1.0]),
                                0.0,
                                st.and_then(|s| s.alpha_max).unwrap_or(1.0),
                            ),
                        };
                        let a = alpha * amax;
                        let o = r.over(&[(gray_of(l[0]), a), (gray_of(l[1]), a)]);
                        if a >= 0.999 && amin >= 0.999 {
                            o
                        } else {
                            r.union(o)
                        }
                    }
                }
            };
        }
        r
    }

    fn layer(&self, l: &Layer) -> Option<LayerView> {
        if let Some(a) = &l.asset {
            if !self.asset_ok(a) {
                return None;
            }
            if l.kind == "video" {
                let poster = self.look.assets.get(a).and_then(|d| d.poster.as_ref());
                if !poster.is_some_and(|p| self.asset_ok(p)) {
                    return None;
                }
            }
        }
        let (fxname, params, colors) = match &l.fx {
            Some(f) => {
                let name = if fx::rendered(&f.name) {
                    f.name.clone()
                } else {
                    return None;
                };
                (
                    Some(name),
                    f.params.clone(),
                    f.colors.iter().map(|c| self.c(c)).collect(),
                )
            }
            None => (None, BTreeMap::new(), Vec::new()),
        };
        Some(LayerView {
            kind: l.kind.clone(),
            asset: l.asset.clone(),
            fill: l.fill.as_ref().and_then(|f| self.fill(f)),
            fx: fxname,
            params,
            colors,
            seed: l.fx.as_ref().map_or(1, |f| f.seed),
            animate: l.fx.as_ref().is_none_or(|f| f.animate),
            text: l.text.clone(),
            z: l.z.clone(),
            anchor: l.anchor,
            offset: l.offset,
            size: l.size.clone(),
            rotate: l.rotate,
            flip: l.flip.clone(),
            opacity: l.opacity,
            mask: l.mask.clone(),
            blend: l.blend.clone(),
            blur: l.blur,
            bleed: l.bleed,
            narrow: l.narrow.clone(),
            motion: l.motion.clone(),
        })
    }

    /// Range after a layer (2.9): video and animated images in the worst
    /// case; images with their percentiles; effects with their largest coverage.
    fn layer_range(&self, r: Range, l: &LayerView) -> Range {
        let a = l.opacity;
        match l.kind.as_str() {
            "video" | "anim" => Range::any(),
            // Vectors: the colors of their paths (fill, stroke) with their opacity;
            // where there is no path the background stays (2027-01-K2).
            "vector"
                if l.asset
                    .as_ref()
                    .and_then(|k| self.assets.get(k))
                    .is_some_and(|s| s.vector.is_some()) =>
            {
                let v = l
                    .asset
                    .as_ref()
                    .and_then(|k| self.assets.get(k))
                    .and_then(|s| s.vector.as_ref());
                let mut cs: Vec<(Rgb, f64)> = Vec::new();
                for p in v.map(|v| v.paths.as_slice()).unwrap_or_default() {
                    if let Some(f) = &p.fill {
                        cs.push((self.c(f), p.alpha * a));
                    }
                    if let Some(st) = &p.stroke {
                        cs.push((self.c(&st.color), st.alpha * a));
                    }
                }
                if cs.is_empty() {
                    r
                } else {
                    r.union(r.over(&cs))
                }
            }
            "image" | "pattern" | "vector" => {
                let p = l
                    .asset
                    .as_ref()
                    .and_then(|k| self.assets.get(k))
                    .and_then(|s| s.luma)
                    .unwrap_or([0.0, 1.0]);
                r.over(&[(gray_of(p[0]), a), (gray_of(p[1]), a)])
            }
            "fill" => match &l.fill {
                Some(f) => {
                    let r2 = self.range_of(r, std::slice::from_ref(f));
                    r.over(&[(r2.lo, a), (r2.hi, a)])
                }
                None => r,
            },
            // The vignette only darkens the edges: the lightest point stays.
            "fx" if l.fx.as_deref() == Some("vignette") => {
                let alpha = l.params.get("alpha").copied().unwrap_or(1.0) * a;
                Range {
                    lo: Rgb::BLACK.over(r.lo, alpha),
                    hi: r.hi,
                }
            }
            "fx" => {
                let name = l.fx.as_deref().unwrap_or("");
                let (cov, def) = fx::coverage(name);
                let alpha = l.params.get("alpha").copied().unwrap_or(1.0)
                    * l.params.get("intensity").copied().unwrap_or(1.0).max(0.5)
                    * cov
                    * a;
                let mut cs: Vec<(Rgb, f64)> = l.colors.iter().map(|c| (*c, alpha)).collect();
                if cs.is_empty() {
                    cs.push((Rgb::parse(def).unwrap_or(Rgb::WHITE), alpha));
                }
                r.over(&cs)
            }
            "text_deco" => {
                let c = self.pal.get("text").copied().unwrap_or(Rgb::BLACK);
                r.over(&[(c, a.min(0.35))])
            }
            _ => r,
        }
    }

    fn radius(&self, r: Option<&String>) -> Option<f64> {
        let r = r?;
        Some(match r.as_str() {
            "pill" => 999.0,
            "none" => 0.0,
            k => self.look.shape.radius.get(k).copied().unwrap_or(match k {
                "s" => 6.0,
                "m" => 12.0,
                "l" => 20.0,
                _ => 28.0,
            }),
        })
    }

    fn shadow(&self, name: Option<&String>) -> Vec<ShadowView> {
        name.and_then(|n| self.look.shape.shadows.get(n))
            .map(|ls| {
                ls.iter()
                    .map(|s| ShadowView {
                        x: s.x,
                        y: s.y,
                        blur: s.blur,
                        spread: s.spread,
                        color: self.c(&s.color),
                        alpha: s.alpha,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Text decision following the correction ladder (2.9).
    fn text(&mut self, range: Range, wish: Rgb, muted_wish: Rgb, place: &str) -> TextView {
        let path = format!("/surfaces/{place}");
        self.text_at(range, wish, muted_wish, place, &path)
    }

    /// Like [`Self::text`], with its own JSON Pointer for the message.
    fn text_at(
        &mut self,
        range: Range,
        wish: Rgb,
        muted_wish: Rgb,
        place: &str,
        path: &str,
    ) -> TextView {
        let (lo, hi) = range.lum();
        let ok = |c: Rgb| color::ratio_range(c, lo, hi) >= 4.5;
        let mut veil = None;
        let mut fixed = None;
        // Wide ranges (images, video, busy effects): mid grays satisfy
        // the computation but read poorly, so go straight to the scrim.
        let wide = hi - lo > 0.35;
        let good = |c: Rgb| color::ratio_range(c, lo, hi) >= 7.0;
        let color = if ok(wish) {
            wish
        } else {
            let mid = (lo + hi) / 2.0;
            let light = mid < 0.18;
            let shifted = if wide {
                None
            } else {
                color::shift_lightness(wish, light, good)
                    .or_else(|| color::shift_lightness(wish, light, ok))
                    .or_else(|| color::shift_lightness(wish, !light, ok))
            };
            if let Some(c) = shifted {
                fixed = Some(c);
                c
            } else if !wide && (ok(Rgb::WHITE) || ok(Rgb::BLACK)) {
                let c = if color::ratio_range(Rgb::WHITE, lo, hi)
                    >= color::ratio_range(Rgb::BLACK, lo, hi)
                {
                    Rgb::WHITE
                } else {
                    Rgb::BLACK
                };
                fixed = Some(c);
                c
            } else {
                // Scrim: smallest opacity that ensures 4.5:1 (at most 0.55).
                let need = |text: Rgb, v: Rgb| -> f64 {
                    let mut a = 0.05;
                    while a < 0.55 {
                        let r = range.over(&[(v, a)]);
                        let (l2, h2) = r.lum();
                        if color::ratio_range(text, l2, h2) >= 4.5 {
                            return a;
                        }
                        a += 0.05;
                    }
                    0.55
                };
                let (wa, ba) = (need(Rgb::WHITE, Rgb::BLACK), need(Rgb::BLACK, Rgb::WHITE));
                // White on a dark scrim is the calmer choice for images and video.
                let (t, v, a) = if wa <= ba + 0.1 {
                    (Rgb::WHITE, Rgb::BLACK, wa)
                } else {
                    (Rgb::BLACK, Rgb::WHITE, ba)
                };
                veil = Some(Veil { color: v, alpha: a });
                fixed = Some(t);
                t
            }
        };
        if let Some(c) = fixed {
            let before = color::ratio_range(wish, lo, hi);
            let how = if veil.is_some() {
                "Clients add a veil behind the text"
            } else {
                "Clients use"
            };
            let text = match &veil {
                Some(v) => format!(
                    "Text on “{place}” ({}): contrast {:.1}:1. {how} ({} at {:.0} %).",
                    self.scheme,
                    before,
                    v.color.hex(),
                    v.alpha * 100.0
                ),
                None => format!(
                    "Text on “{place}” ({}): contrast {:.1}:1. {how} {}.",
                    self.scheme,
                    before,
                    c.hex()
                ),
            };
            self.msgs.push(
                Message::note("look.contrast_fixed", path, text)
                    .with("place", place)
                    .with("scheme", self.scheme)
                    .with("before", format!("{before:.1}"))
                    .with("from", wish.hex())
                    .with("to", c.hex()),
            );
        }
        let eff = match &veil {
            Some(v) => range.over(&[(v.color, v.alpha)]),
            None => range,
        };
        let (l2, h2) = eff.lum();
        let mut muted = muted_wish;
        let mut t = 0.0;
        while color::ratio_range(muted, l2, h2) < 4.5 && t < 1.0 {
            t += 0.1;
            muted = color::mix(muted_wish, color, t);
        }
        TextView { color, muted, veil }
    }

    /// Scrim plate for a background (5.2).
    fn guard(&self, range: Range, busy: bool) -> Guard {
        let (lo, hi) = range.lum();
        let dark_ground = (lo + hi) / 2.0 < 0.2;
        let client = client_palette(dark_ground);
        let text = client.get("text").copied().unwrap_or(Rgb::BLACK);
        let text_2 = client.get("text_muted").copied().unwrap_or(Rgb::BLACK);
        // Calm, solid or gently graded background: plate invisible.
        let calm = (hi - lo) < 0.12 && !busy;
        let surf = self.pal.get("surface").copied().unwrap_or(Rgb::WHITE);
        let (plate, alpha) = if calm && color::ratio_range(text, lo, hi) >= 4.5 {
            (range.lo, 0.0)
        } else {
            // Visible plate: neutral, slightly tinted toward the store surface.
            let neutral = if dark_ground {
                Rgb(22, 22, 26)
            } else {
                Rgb::WHITE
            };
            // Tinted up to 40 % toward the store surface as long as the text keeps 7:1.
            let p = [0.4, 0.25, 0.12]
                .into_iter()
                .map(|t| color::mix(neutral, surf, t))
                .find(|p| color::ratio(text, *p) >= 7.0)
                .unwrap_or(neutral);
            (p, 0.92)
        };
        // Text against the plate over the whole range.
        let (l2, h2) = if alpha == 0.0 {
            (lo, hi)
        } else {
            let (a, b) = range.over(&[(plate, alpha)]).lum();
            let p = plate.luminance();
            (a.min(p), b.max(p))
        };
        let text = if color::ratio_range(text, l2, h2) >= 4.5 {
            text
        } else if color::ratio_range(Rgb::WHITE, l2, h2) >= color::ratio_range(Rgb::BLACK, l2, h2) {
            Rgb::WHITE
        } else {
            Rgb::BLACK
        };
        let plate_mid = gray_of((l2 + h2) / 2.0);
        let accent = self.pal.get("accent").copied().unwrap_or(Rgb::BLACK);
        let (accent, on_accent) = button_colors(accent, l2, h2);
        let line = color::mix(plate_mid, text, 0.12);
        Guard {
            plate,
            alpha,
            text,
            text_2: {
                let mut m = text_2;
                let mut t = 0.0;
                while color::ratio_range(m, l2, h2) < 4.5 && t < 1.0 {
                    t += 0.1;
                    m = color::mix(text_2, text, t);
                }
                m
            },
            line,
            accent,
            on_accent,
            dark: dark_ground,
        }
    }

    fn surface(&mut self, name: &str, s: Option<&Surface>, base: Range) -> SurfaceView {
        let empty = Surface::default();
        let s = s.unwrap_or(&empty);
        let fills: Vec<FillView> = s.fills.iter().filter_map(|f| self.fill(f)).collect();
        let layers: Vec<LayerView> = s.layers.iter().filter_map(|l| self.layer(l)).collect();
        let mut range = self.range_of(base, &fills);
        for l in &layers {
            range = self.layer_range(range, l);
        }
        let busy = layers
            .iter()
            .any(|l| !matches!(l.kind.as_str(), "fill" | "text_deco" | "vector"))
            || fills
                .iter()
                .any(|f| matches!(f, FillView::Image { .. } | FillView::Pattern { .. }));
        let wish = s.text.as_ref().map_or_else(
            || self.pal.get("text").copied().unwrap_or(Rgb::BLACK),
            |c| self.c(c),
        );
        let muted_wish = self.pal.get("text_muted").copied().unwrap_or(wish);
        let text = self.text(range, wish, muted_wish, name);
        let guard = self.guard(range, busy);
        SurfaceView {
            fills,
            radius: self.radius(s.radius.as_ref()),
            border: s
                .border
                .as_ref()
                .map(|b| (self.c(&b.color), b.width, b.alpha)),
            shadow: self.shadow(s.shadow.as_ref()),
            gloss: s.gloss.clone().filter(|g| g.kind != "none"),
            padding: s.padding.as_ref().map(|p| match p.as_str() {
                "none" => 0.0,
                "s" => 12.0,
                "m" => 20.0,
                "l" => 32.0,
                _ => 48.0,
            }),
            attach: s.attach.clone().unwrap_or_else(|| "scroll".into()),
            parallax: s.parallax,
            width: s.width.clone().unwrap_or_else(|| "normal".into()),
            min_height: s.min_height,
            edge_top: s.edge_top.clone(),
            edge_bottom: s.edge_bottom.clone(),
            glass: s.glass,
            text,
            guard,
            layers,
            busy,
        }
    }
}

impl Ctx<'_> {
    /// One state of a button: fills over the range of the scrim plates,
    /// label following the correction ladder, ring if the button does not stand out
    /// 3:1 from every plate (2027-01-K2).
    fn button_face(
        &mut self,
        kind: &str,
        state: &str,
        f: &ButtonFace,
        plates: &[Rgb],
        base: Range,
    ) -> (ButtonFaceView, Range) {
        let max = crate::limits::SLICE_DRAWN_BUTTON;
        let fills: Vec<FillView> = match &f.fills {
            Some(list) => list.iter().filter_map(|x| self.fill_in(x, max)).collect(),
            None if kind == "primary" => vec![FillView::Color {
                color: self.pal.get("accent").copied().unwrap_or(Rgb::BLACK),
                alpha: 1.0,
            }],
            None => Vec::new(),
        };
        let range = self.range_of(base, &fills);
        let (lo, hi) = range.lum();
        let wish = match &f.text {
            Some(c) => self.c(c),
            None if fills.is_empty() => self.pal.get("text").copied().unwrap_or(Rgb::BLACK),
            None => {
                let dark = Rgb(17, 18, 20);
                if color::ratio_range(Rgb::WHITE, lo, hi) >= color::ratio_range(dark, lo, hi) {
                    Rgb::WHITE
                } else {
                    dark
                }
            }
        };
        let path = if state == "idle" {
            format!("/buttons/{kind}")
        } else {
            format!("/buttons/{kind}/{state}")
        };
        let tv = self.text_at(range, wish, wish, &format!("button {kind} {state}"), &path);
        let border = f
            .border
            .as_ref()
            .map(|b| (self.c(&b.color), b.width, b.alpha));
        let border_ok = border.is_some_and(|(c, w, a)| {
            w >= 1.0 && a >= 0.9 && plates.iter().all(|p| color::ratio(c, *p) >= 3.0)
        });
        // A border from an image stands out if its darkest or lightest
        // part reaches 3:1; colors and gradients border the plate everywhere.
        let frame_luma = fills.iter().find_map(|f| match f {
            FillView::Slice { asset, .. } => Some(
                self.assets
                    .get(asset)
                    .and_then(|a| a.luma)
                    .unwrap_or([lo, hi]),
            ),
            _ => None,
        });
        let stands_out = |p: Rgb| {
            if let Some([flo, fhi]) = frame_luma {
                color::ratio(p, gray_of(flo)).max(color::ratio(p, gray_of(fhi))) >= 3.0
            } else {
                color::ratio_range(p, lo, hi) >= 3.0
            }
        };
        let ring = kind != "link"
            && !fills.is_empty()
            && !border_ok
            && plates.iter().any(|p| !stands_out(*p));
        let ring = ring || (kind == "primary" && fills.is_empty() && !border_ok);
        let glow = f
            .glow
            .as_ref()
            .filter(|g| g.size > 0.0 && g.alpha > 0.0)
            .map(|g| ShadowView {
                x: 0.0,
                y: 0.0,
                blur: g.size,
                spread: 0.0,
                color: self.c(&g.color),
                alpha: g.alpha,
            });
        let shadow = match f.shadow.as_deref() {
            Some("none") | None => Vec::new(),
            Some(n) => self.shadow(Some(&n.to_owned())),
        };
        (
            ButtonFaceView {
                fills,
                border,
                shadow,
                glow,
                text: tv.color,
                plate: tv.veil,
                ring,
            },
            range,
        )
    }

    /// Button style of a scheme.
    fn button(&mut self, kind: &str, b: &ButtonStyle, plates: &[Rgb], page: Range) -> ButtonView {
        // Links and chips sit on the page without a scrim plate.
        let page_plates = [page.lo, page.hi];
        let plates = if kind == "link" {
            &page_plates[..]
        } else {
            plates
        };
        let (mut lo, mut hi) = (Rgb::WHITE, Rgb::BLACK);
        for p in plates {
            if p.luminance() < lo.luminance() {
                lo = *p;
            }
            if p.luminance() > hi.luminance() {
                hi = *p;
            }
        }
        let base = if plates.is_empty() {
            Range::solid(self.pal.get("bg").copied().unwrap_or(Rgb::WHITE))
        } else {
            Range { lo, hi }
        };
        let merge = |s: Option<&ButtonFace>| -> ButtonFace {
            let Some(s) = s else { return b.face.clone() };
            ButtonFace {
                fills: s.fills.clone().or_else(|| b.face.fills.clone()),
                border: s.border.clone().or_else(|| b.face.border.clone()),
                shadow: s.shadow.clone().or_else(|| b.face.shadow.clone()),
                glow: s.glow.clone().or_else(|| b.face.glow.clone()),
                text: s.text.clone().or_else(|| b.face.text.clone()),
            }
        };
        let (idle, _) = self.button_face(kind, "idle", &b.face, plates, base);
        let mut faces = Vec::new();
        let mut busy_range = base;
        for st in ["hover", "press", "disabled", "busy"] {
            let given = b.states.get(st);
            if given.is_none() {
                faces.push(idle.clone());
                if st == "busy" {
                    busy_range = self.range_of(base, &idle.fills);
                }
                continue;
            }
            let (fv, r) = self.button_face(kind, st, &merge(given), plates, base);
            if st == "busy" {
                busy_range = r;
            }
            faces.push(fv);
        }
        let (blo, bhi) = busy_range.lum();
        let accent = self.pal.get("accent").copied().unwrap_or(Rgb::BLACK);
        let (progress, on_progress) = button_colors(accent, blo, bhi);
        let mut it = faces.into_iter();
        let mut next = || it.next().unwrap_or_else(|| idle.clone());
        let (hover, press, disabled, busy) = (next(), next(), next(), next());
        let h_min = crate::limits::BUTTON_MIN_H;
        // Corner shapes cut off the ring: if a state needs the ring, `round` applies.
        let clip = !matches!(b.mask.as_str(), "rect" | "round" | "pill" | "squircle");
        let needs_ring = [&idle, &hover, &press, &busy].iter().any(|f| f.ring);
        let mask = if clip && needs_ring {
            self.msgs.push(
                Message::note(
                    "look.contrast_fixed",
                    &format!("/buttons/{kind}/mask"),
                    format!(
                        "Button {kind} ({}) does not stand out 3:1 from its plate. Clients add a ring and use the shape “round”.",
                        self.scheme
                    ),
                )
                .with("place", format!("button {kind}"))
                .with("scheme", self.scheme),
            );
            "round".to_owned()
        } else {
            b.mask.clone()
        };
        ButtonView {
            radius: self.radius(b.radius.as_ref()),
            mask,
            case: b.case.clone(),
            tracking: b.tracking,
            padding: b
                .padding
                .unwrap_or(if kind == "link" { 14.0 } else { 20.0 }),
            min_height: b
                .min_height
                .unwrap_or(if kind == "link" { h_min } else { 36.0 })
                .max(h_min),
            motion: b.motion.clone(),
            states: b.states.keys().cloned().collect(),
            idle,
            hover,
            press,
            disabled,
            busy,
            progress,
            on_progress,
        }
    }
}

/// Button color with readable text, ≥ 3:1 against the background (2.9).
fn button_colors(accent: Rgb, lo: f64, hi: f64) -> (Rgb, Rgb) {
    let label_ok =
        |a: Rgb| color::ratio(Rgb::WHITE, a) >= 4.5 || color::ratio(Rgb(17, 18, 20), a) >= 4.5;
    let ground_ok = |a: Rgb| color::ratio_range(a, lo, hi) >= 3.0;
    let ok = |a: Rgb| label_ok(a) && ground_ok(a);
    let a = if ok(accent) {
        accent
    } else {
        let toward_light = (lo + hi) / 2.0 < 0.2;
        color::shift_lightness(accent, toward_light, ok)
            .or_else(|| color::shift_lightness(accent, !toward_light, ok))
            .unwrap_or(if toward_light {
                Rgb(236, 236, 238)
            } else {
                Rgb(26, 27, 31)
            })
    };
    let on = if color::ratio(Rgb::WHITE, a) >= color::ratio(Rgb(17, 18, 20), a) {
        Rgb::WHITE
    } else {
        Rgb(17, 18, 20)
    };
    (a, on)
}

fn role(
    r: Option<&RoleType>,
    def_weight: f64,
    def_size: f64,
    def_track: f64,
    def_lead: f64,
    factor: f64,
) -> RoleView {
    match r {
        Some(r) => RoleView {
            font: r.font.clone(),
            weight: r.weight,
            tracking: r.tracking,
            leading: r.leading.unwrap_or(def_lead),
            case: r.case.clone(),
            style: r.style.clone(),
            size: r.size.unwrap_or(def_size * factor),
        },
        None => RoleView {
            font: "inter".into(),
            weight: def_weight,
            tracking: def_track,
            leading: def_lead,
            case: "none".into(),
            style: "normal".into(),
            size: def_size * factor,
        },
    }
}

/// Picks the variant at the given time (the later one in the list wins).
pub fn pick_variant<'a>(
    base: &'a Look,
    variants: &'a [(VariantMeta, Look)],
    o: &Options,
) -> (&'a Look, Option<String>) {
    let Some(now) = o.now else {
        return (base, None);
    };
    let mut out = (base, None);
    for (m, l) in variants {
        let t = if m.clock == "local" {
            now + o.local_offset
        } else {
            now
        };
        if m.from <= t && t < m.until {
            out = (l, Some(m.id.clone()));
        }
    }
    out
}

fn used_motions(l: &Look) -> BTreeSet<String> {
    let mut s = BTreeSet::new();
    let mut add = |ts: &[Trigger]| s.extend(ts.iter().map(|t| t.use_.clone()));
    for sf in l.surfaces.values() {
        for x in &sf.layers {
            add(&x.motion);
        }
    }
    for st in l.styles.values() {
        add(&st.motion);
        for x in &st.layers {
            add(&x.motion);
        }
        if let Some(sf) = &st.surface {
            for x in &sf.layers {
                add(&x.motion);
            }
        }
    }
    for t in l.tiles.values() {
        s.insert(t.hover.clone());
    }
    s
}

/// Resolves a checked look.
pub fn resolve(
    look: &Look,
    variant: Option<String>,
    assets: &BTreeMap<String, AssetState>,
    msgs: &mut Vec<Message>,
) -> Resolved {
    let factor = match look.type_.scale.as_str() {
        "compact" => 0.94,
        "expressive" => 1.12,
        "poster" => 1.28,
        _ => 1.0,
    };
    let type_ = TypeView {
        display: role(look.type_.display.as_ref(), 700.0, 40.0, -0.02, 1.1, factor),
        heading: role(
            look.type_.heading.as_ref(),
            650.0,
            20.0,
            -0.01,
            1.25,
            factor,
        ),
        text: role(look.type_.text.as_ref(), 400.0, 15.0, 0.0, 1.5, 1.0),
        features: look.type_.features.clone(),
    };
    let mut motions = BTreeMap::new();
    for name in used_motions(look) {
        let m = look
            .motions
            .get(&name)
            .cloned()
            .or_else(|| motion::prebuilt(&name));
        if let Some(m) = m {
            motions.insert(name, motion::view(&m));
        }
    }
    let scheme_view = |dark: bool, msgs: &mut Vec<Message>| -> SchemeView {
        let pal = full_palette(look, dark, None);
        let mut cx = Ctx {
            look,
            pal: pal.clone(),
            assets,
            msgs,
            scheme: if dark { "dark" } else { "light" },
        };
        let bg = pal.get("bg").copied().unwrap_or(Rgb::WHITE);
        let mut surfaces = BTreeMap::new();
        let page = cx.surface("page", look.surfaces.get("page"), Range::solid(bg));
        let page_range = cx.range_of(Range::solid(bg), &page.fills);
        surfaces.insert("page".to_owned(), page);
        for name in crate::check::SURFACES.iter().filter(|n| **n != "page") {
            let sv = cx.surface(name, look.surfaces.get(*name), page_range);
            surfaces.insert((*name).to_owned(), sv);
        }
        let tile_base = cx.range_of(
            page_range,
            &surfaces
                .get("tile")
                .map(|s| s.fills.clone())
                .unwrap_or_default(),
        );
        let mut tiles = BTreeMap::new();
        for (k, t) in &look.tiles {
            let surf = match &t.surface {
                Some(s) => cx.surface("tile", Some(s), tile_base),
                None => cx.surface("tile", look.surfaces.get("tile"), page_range),
            };
            tiles.insert(
                k.clone(),
                TileView {
                    variant: t.variant.clone(),
                    aspect: t.aspect.clone(),
                    radius: cx.radius(t.radius.as_ref()),
                    mask: t.mask.clone().or_else(|| look.shape.tile_mask.clone()),
                    name: t.name.clone(),
                    surface: SurfaceView {
                        shadow: if t.shadow.is_some() {
                            cx.shadow(t.shadow.as_ref())
                        } else {
                            surf.shadow.clone()
                        },
                        ..surf
                    },
                    gloss: t.gloss.clone().filter(|g| g.kind != "none"),
                    hover: t.hover.clone(),
                    meta: t.meta.clone(),
                },
            );
        }
        let accent = pal.get("accent").copied().unwrap_or(Rgb::BLACK);
        let (bl, bh) = Range::solid(bg).lum();
        let (_, on_accent) = button_colors(accent, bl, bh);
        let accent_mark = if color::ratio(accent, bg) >= 3.0 {
            accent
        } else {
            color::shift_lightness(accent, bg.luminance() < 0.2, |a| color::ratio(a, bg) >= 3.0)
                .unwrap_or(accent)
        };
        let mut styles = BTreeMap::new();
        for (k, st) in &look.styles {
            let sdark = st.scheme.as_deref().map_or(dark, |s| s == "dark");
            let spal = full_palette(look, sdark, st.accent);
            let mut sx = Ctx {
                look,
                pal: spal.clone(),
                assets,
                msgs: &mut *cx.msgs,
                scheme: if sdark { "dark" } else { "light" },
            };
            let sbg = if sdark == dark {
                page_range
            } else {
                Range::solid(spal.get("bg").copied().unwrap_or(Rgb::BLACK))
            };
            let mut surf = sx.surface(&format!("style {k}"), st.surface.as_ref(), sbg);
            surf.layers
                .extend(st.layers.iter().filter_map(|l| sx.layer(l)));
            if !st.layers.is_empty() {
                let mut r = sx.range_of(sbg, &surf.fills);
                for l in &surf.layers {
                    r = sx.layer_range(r, l);
                }
                surf.busy |= surf
                    .layers
                    .iter()
                    .any(|l| !matches!(l.kind.as_str(), "fill" | "text_deco" | "vector"));
                let wish = st
                    .surface
                    .as_ref()
                    .and_then(|s| s.text.as_ref())
                    .map_or_else(
                        || spal.get("text").copied().unwrap_or(Rgb::BLACK),
                        |c| sx.c(c),
                    );
                let muted = spal.get("text_muted").copied().unwrap_or(wish);
                surf.text = sx.text(r, wish, muted, &format!("style {k}"));
                surf.guard = sx.guard(r, surf.busy);
            }
            let sacc = spal.get("accent").copied().unwrap_or(accent);
            let title = st.title.as_ref().map(|t| {
                let c = t.color.as_ref().map(|c| sx.c(c));
                // Check the title color against the background (large text 3:1), otherwise the text color.
                let c = c.filter(|c| {
                    let r = sx.range_of(sbg, &surf.fills);
                    let r = match &surf.text.veil {
                        Some(v) => r.over(&[(v.color, v.alpha)]),
                        None => r,
                    };
                    let (lo, hi) = r.lum();
                    !surf.busy && color::ratio_range(*c, lo, hi) >= 3.0
                });
                TitleView {
                    role: t.role.clone(),
                    size: t.size,
                    fit: t.fit,
                    color: c,
                }
            });
            let (_, s_on) = button_colors(sacc, 0.0, 1.0);
            styles.insert(
                k.clone(),
                StyleView {
                    surface: surf,
                    title,
                    tile: st.tile.clone(),
                    align: st.align.clone(),
                    motion: st.motion.clone(),
                    scheme: sx.scheme.to_owned(),
                    accent: sacc,
                    on_accent: s_on,
                },
            );
        }
        // Buttons sit on the scrim plates of surfaces, tiles and styles.
        let mut plates: Vec<Rgb> = surfaces
            .values()
            .map(|s| s.guard.plate)
            .chain(tiles.values().map(|t| t.surface.guard.plate))
            .chain(
                styles
                    .values()
                    .filter(|s| s.scheme == cx.scheme)
                    .map(|s| s.surface.guard.plate),
            )
            .collect();
        plates.sort_by_key(|c| c.hex());
        plates.dedup();
        let mut buttons = BTreeMap::new();
        for (k, b) in &look.buttons {
            let bv = cx.button(k, b, &plates, page_range);
            buttons.insert(k.clone(), bv);
        }
        SchemeView {
            colors: pal,
            on_accent,
            accent_mark,
            surfaces,
            styles,
            tiles,
            buttons,
        }
    };
    let light = look
        .schemes
        .iter()
        .any(|s| s == "light")
        .then(|| scheme_view(false, msgs));
    let dark = look
        .schemes
        .iter()
        .any(|s| s == "dark")
        .then(|| scheme_view(true, msgs));
    let assets_view = look
        .assets
        .iter()
        .filter(|(k, _)| assets.get(*k).is_some_and(|a| a.ok))
        .map(|(k, a)| {
            let st = assets.get(k);
            (
                k.clone(),
                AssetView {
                    kind: a.kind.clone(),
                    w: a.w,
                    h: a.h,
                    alt: a.alt.clone(),
                    decorative: a.decorative || a.alt.is_none(),
                    poster: a
                        .poster
                        .clone()
                        .filter(|p| assets.get(p).is_some_and(|s| s.ok)),
                    still_only: st.is_some_and(|s| s.flash_blocked),
                    vector: st.and_then(|s| s.vector.clone()),
                },
            )
        })
        .collect();
    Resolved {
        format: FORMAT,
        checker: crate::CHECKER_VERSION,
        variant,
        schemes: look.schemes.clone(),
        motion_level: look.motion_level.clone(),
        density: look.density.clone(),
        radius: ["s", "m", "l", "xl"]
            .iter()
            .map(|k| {
                let d = match *k {
                    "s" => 6.0,
                    "m" => 12.0,
                    "l" => 20.0,
                    _ => 28.0,
                };
                (
                    (*k).to_owned(),
                    look.shape.radius.get(*k).copied().unwrap_or(d),
                )
            })
            .collect(),
        type_,
        tile_mask: look.shape.tile_mask.clone(),
        image_mask: look.shape.image_mask.clone(),
        motions,
        product: look.product.clone(),
        assets: assets_view,
        light,
        dark,
        age_rating: look.age_rating,
    }
}
