//! Checked model of a look: only numbers within limits, names from fixed lists,
//! colors as a role or `#rrggbb`, references only to keys from `assets`.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::color::Rgb;

/// Color roles of the palette (2.3).
pub const ROLES: &[&str] = &[
    "bg",
    "surface",
    "surface_2",
    "text",
    "text_muted",
    "line",
    "accent",
    "accent_2",
    "c1",
    "c2",
    "c3",
    "c4",
    "c5",
    "c6",
    "c7",
    "c8",
];

/// Color: palette role or `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColorRef {
    /// Role (from [`ROLES`]).
    Role(String),
    /// Fixed color.
    Hex(Rgb),
}

impl Serialize for ColorRef {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            ColorRef::Role(r) => s.serialize_str(r),
            ColorRef::Hex(c) => s.serialize_str(&c.hex()),
        }
    }
}

impl<'de> Deserialize<'de> for ColorRef {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if let Some(c) = Rgb::parse(&s) {
            Ok(ColorRef::Hex(c))
        } else if ROLES.contains(&s.as_str()) {
            Ok(ColorRef::Role(s))
        } else {
            Err(serde::de::Error::custom("unknown colour"))
        }
    }
}

/// Gradient stop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    /// Position 0…1.
    pub at: f64,
    /// Color.
    pub color: ColorRef,
    /// Opacity 0…1.
    pub alpha: f64,
}

/// Fill (2.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fill {
    /// Solid color.
    Color {
        /// Color.
        color: ColorRef,
        /// Opacity.
        alpha: f64,
    },
    /// Linear gradient.
    Linear {
        /// Angle 0…360.
        angle: f64,
        /// `srgb` or `oklab`.
        space: String,
        /// Stops.
        stops: Vec<Stop>,
    },
    /// Radial gradient.
    Radial {
        /// Center (0…1 per axis).
        at: [f64; 2],
        /// Radius (0.05…2 of the longer side).
        radius: f64,
        /// `circle` or `ellipse`.
        shape: String,
        /// Color space.
        space: String,
        /// Stops.
        stops: Vec<Stop>,
    },
    /// Conic gradient.
    Conic {
        /// Center.
        at: [f64; 2],
        /// Start angle.
        from: f64,
        /// Color space.
        space: String,
        /// Stops.
        stops: Vec<Stop>,
    },
    /// Image.
    Image {
        /// Asset key.
        asset: String,
        /// `cover`, `contain`, `stretch`.
        fit: String,
        /// Anchor point.
        position: [f64; 2],
        /// Opacity.
        alpha: f64,
    },
    /// Pattern (tiled).
    Pattern {
        /// Asset key.
        asset: String,
        /// Tile size in px.
        size: f64,
        /// Opacity.
        alpha: f64,
        /// Blend mode.
        blend: String,
    },
    /// Nine-slice image (change 2027-01-K2): corners stay, edges and center
    /// stretch or tile (like CSS `border-image`).
    Slice {
        /// Asset key (`image` or `pattern`).
        asset: String,
        /// Insets in the image in px: top, right, bottom, left.
        insets: [f64; 4],
        /// Drawn border width in px (before `scale`); `None` = `insets`.
        width: Option<[f64; 4]>,
        /// Draw the center (`fill`) or leave it empty (`none`).
        center: String,
        /// `stretch`, `repeat`, `round`, `space`.
        repeat: String,
        /// Factor 0.5…4.
        scale: f64,
        /// Scale up without smoothing (pixel art).
        pixelated: bool,
        /// Opacity.
        alpha: f64,
    },
}

/// Border line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Border {
    /// Color.
    pub color: ColorRef,
    /// Width 0…4 px.
    pub width: f64,
    /// Opacity.
    pub alpha: f64,
}

/// Edge shape (2.5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    /// Name from the fixed list.
    pub shape: String,
    /// Height 8…96 px.
    pub height: f64,
}

/// Sheen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gloss {
    /// `none`, `soft`, `edge`, `sheen`, `inner`.
    pub kind: String,
    /// Strength 0…1.
    pub strength: f64,
}

/// Path command (`M`, `L`, `Q`, `C`, `Z`) with coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathCmd {
    /// Command.
    pub op: char,
    /// Numbers (0, 2, 4 or 6).
    pub pts: Vec<f64>,
}

/// Mask: fixed name or a simple path in the 0…1 box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mask {
    /// Name from the fixed list.
    Named(String),
    /// Path.
    Path(Vec<PathCmd>),
}

/// Layers of a shadow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowLayer {
    /// Offset x.
    pub x: f64,
    /// Offset y.
    pub y: f64,
    /// Blur.
    pub blur: f64,
    /// Spread.
    pub spread: f64,
    /// Color.
    pub color: ColorRef,
    /// Opacity.
    pub alpha: f64,
}

/// Effect parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FxSpec {
    /// Name from `fx@1` (drawn by this client) or substitute.
    pub name: String,
    /// Numbers (name → value, within range).
    pub params: BTreeMap<String, f64>,
    /// Up to three colors.
    pub colors: Vec<ColorRef>,
    /// Seed.
    pub seed: u32,
    /// Animated (`animate`, for material effects).
    pub animate: bool,
}

/// Trigger of a motion (4.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trigger {
    /// `enter`, `in_view`, `scroll`, `hover`, `press`, `loop`, `pointer`.
    pub on: String,
    /// Name of the motion (custom or predefined).
    #[serde(rename = "use")]
    pub use_: String,
    /// Stagger in ms.
    pub stagger: f64,
    /// `cover`, `page`, `enter_only` (`scroll` only).
    pub range: String,
}

/// Size of a layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LayerSize {
    /// Width px.
    pub w: Option<f64>,
    /// Height px.
    pub h: Option<f64>,
    /// Share of the block width in %.
    pub pct: Option<f64>,
}

/// Layer (5.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    /// Art: `image`, `pattern`, `vector`, `anim`, `video`, `fill`, `fx`, `text_deco`.
    pub kind: String,
    /// Asset (image, pattern, vector, animation, video).
    pub asset: Option<String>,
    /// Fill (`fill`).
    pub fill: Option<Fill>,
    /// Effect (`fx`).
    pub fx: Option<FxSpec>,
    /// Decorative text (`text_deco`).
    pub text: Option<String>,
    /// `back` or `front`.
    pub z: String,
    /// Anchor point 0…1.
    pub anchor: [f64; 2],
    /// Offset px.
    pub offset: [f64; 2],
    /// Size.
    pub size: LayerSize,
    /// Rotation.
    pub rotate: f64,
    /// Mirroring: `x`, `y` or empty.
    pub flip: String,
    /// Opacity.
    pub opacity: f64,
    /// Mask.
    pub mask: Option<Mask>,
    /// Blend mode.
    pub blend: String,
    /// Blur.
    pub blur: f64,
    /// Bleed px.
    pub bleed: f64,
    /// Behavior below 900 px.
    pub narrow: String,
    /// Motion.
    pub motion: Vec<Trigger>,
}

/// Surface (2.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Surface {
    /// Fills from bottom to top.
    pub fills: Vec<Fill>,
    /// Radius level.
    pub radius: Option<String>,
    /// Border.
    pub border: Option<Border>,
    /// Name of a shadow.
    pub shadow: Option<String>,
    /// Sheen.
    pub gloss: Option<Gloss>,
    /// Padding.
    pub padding: Option<String>,
    /// `scroll`, `fixed` (`page` only).
    pub attach: Option<String>,
    /// Parallax 0…0,3.
    pub parallax: f64,
    /// `normal`, `wide`, `full` (`page` only).
    pub width: Option<String>,
    /// Minimum height px.
    pub min_height: f64,
    /// Top edge.
    pub edge_top: Option<Edge>,
    /// Bottom edge.
    pub edge_bottom: Option<Edge>,
    /// Glass 0…20 px.
    pub glass: f64,
    /// Text color (`None` = auto).
    pub text: Option<ColorRef>,
    /// Layers.
    pub layers: Vec<Layer>,
}

/// Motion (4.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    /// Keyframes.
    pub keyframes: Vec<Keyframe>,
    /// Duration ms.
    pub duration: f64,
    /// Delay ms.
    pub delay: f64,
    /// Easing.
    pub easing: Easing,
    /// Repetitions (`None` = loop).
    pub iterations: Option<u32>,
    /// `normal` or `alternate`.
    pub direction: String,
}

/// Keyframe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    /// Position 0…1.
    pub at: f64,
    /// Properties (name → value).
    pub props: BTreeMap<String, f64>,
    /// Tint color.
    pub tint: Option<ColorRef>,
    /// Easing until the next keyframe.
    pub easing: Option<Easing>,
}

/// Easing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    /// Named.
    Named(String),
    /// Steps.
    Steps(u32),
    /// Cubic curve.
    Cubic([f64; 4]),
}

/// Font of a role (2.6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoleType {
    /// Library name (`inter`, …); custom fonts go through `fallback`.
    pub font: String,
    /// Custom font (`asset:`), if given.
    pub asset: Option<String>,
    /// Weight.
    pub weight: f64,
    /// Letter spacing em.
    pub tracking: f64,
    /// Line height.
    pub leading: Option<f64>,
    /// Text case.
    pub case: String,
    /// `normal` or `italic`.
    pub style: String,
    /// Size px (`None`: from the scale).
    pub size: Option<f64>,
    /// Axes of variable fonts.
    pub axes: BTreeMap<String, f64>,
}

/// Typography.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TypeSpec {
    /// Poster text, titles.
    pub display: Option<RoleType>,
    /// Headings.
    pub heading: Option<RoleType>,
    /// Body text.
    pub text: Option<RoleType>,
    /// Scale.
    pub scale: String,
    /// OpenType features.
    pub features: Vec<String>,
}

/// Shapes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Shape {
    /// Radii `s`, `m`, `l`, `xl`.
    pub radius: BTreeMap<String, f64>,
    /// Mask of the tile images.
    pub tile_mask: Option<Mask>,
    /// Mask of the images.
    pub image_mask: Option<Mask>,
    /// Named shadows.
    pub shadows: BTreeMap<String, Vec<ShadowLayer>>,
}

/// Tile style (2.8).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileStyle {
    /// Variant.
    pub variant: String,
    /// Aspect ratio.
    pub aspect: String,
    /// Radius level.
    pub radius: Option<String>,
    /// Mask of the image.
    pub mask: Option<Mask>,
    /// Position of the name.
    pub name: String,
    /// Surface.
    pub surface: Option<Surface>,
    /// Shadow.
    pub shadow: Option<String>,
    /// Sheen.
    pub gloss: Option<Gloss>,
    /// Response to pointer and focus.
    pub hover: String,
    /// Details on the tile.
    pub meta: Vec<String>,
}

/// Title of a style.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleSpec {
    /// Role `display` or `heading`.
    pub role: String,
    /// Size px (`None` = `fit` or the scale).
    pub size: Option<f64>,
    /// Fills the width.
    pub fit: bool,
    /// Color.
    pub color: Option<ColorRef>,
}

/// Style of a block (5.5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Style {
    /// Surface.
    pub surface: Option<Surface>,
    /// Layers.
    pub layers: Vec<Layer>,
    /// Title.
    pub title: Option<TitleSpec>,
    /// Tile style.
    pub tile: Option<String>,
    /// Alignment.
    pub align: String,
    /// Motion.
    pub motion: Vec<Trigger>,
    /// Own scheme.
    pub scheme: Option<String>,
    /// Own accent.
    pub accent: Option<Rgb>,
}

/// Product page (5.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProductSpec {
    /// Arrangement of the header.
    pub arrange: String,
    /// Title: `text` or `logo_or_text`.
    pub title: String,
    /// Background: `none`, `item` or an asset key.
    pub backdrop: String,
    /// Dimming of the background.
    pub backdrop_dim: f64,
    /// Radius of the gallery.
    pub gallery_radius: Option<String>,
}

impl Default for ProductSpec {
    fn default() -> Self {
        Self {
            arrange: "plain".into(),
            title: "text".into(),
            backdrop: "none".into(),
            backdrop_dim: 0.35,
            gallery_radius: None,
        }
    }
}

/// Rendition of a video file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rendition {
    /// Hash.
    pub hash: String,
    /// File kind.
    pub mime: String,
    /// Codec.
    pub codec: String,
    /// Bytes.
    pub bytes: u64,
}

/// File table entry (2.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetDecl {
    /// Hash (`sha256:…`); for video, of the first rendition.
    pub hash: String,
    /// Kind.
    pub kind: String,
    /// File kind.
    pub mime: String,
    /// Bytes.
    pub bytes: u64,
    /// Width.
    pub w: Option<u32>,
    /// Height.
    pub h: Option<u32>,
    /// Duration ms (video, animation).
    pub ms: Option<u64>,
    /// Frame rate (video).
    pub fps: Option<f64>,
    /// Frames (animation).
    pub frames: Option<u32>,
    /// Poster (video: key of an `image`).
    pub poster: Option<String>,
    /// Video renditions.
    pub renditions: Vec<Rendition>,
    /// Alt-Text.
    pub alt: Option<String>,
    /// Purely decorative.
    pub decorative: bool,
    /// License (font).
    pub license: Option<String>,
    /// Fallback font (font).
    pub fallback: Option<String>,
}

/// Glow of a button.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Glow {
    /// Color.
    pub color: ColorRef,
    /// Size 0…24 px.
    pub size: f64,
    /// Opacity 0…0.8.
    pub alpha: f64,
}

/// Appearance of a button in one state (change 2027-01-K2). Missing fields
/// are taken from the rest state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ButtonFace {
    /// Fills.
    pub fills: Option<Vec<Fill>>,
    /// Border.
    pub border: Option<Border>,
    /// Name of a shadow (`Some("none")` = none).
    pub shadow: Option<String>,
    /// Glow.
    pub glow: Option<Glow>,
    /// Desired text color.
    pub text: Option<ColorRef>,
}

/// Button style (`buttons.primary`, `secondary`, `link`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ButtonStyle {
    /// Rest state.
    pub face: ButtonFace,
    /// Radius level.
    pub radius: Option<String>,
    /// Shape from [`crate::check::BUTTON_MASKS`].
    pub mask: String,
    /// Text case: `none`, `upper`, `small_caps`.
    pub case: String,
    /// Letter spacing em.
    pub tracking: f64,
    /// Horizontal padding px.
    pub padding: Option<f64>,
    /// Minimum height px (≥ 32).
    pub min_height: Option<f64>,
    /// Motion on press: `none`, `sink`, `squish`, `pop`.
    pub motion: String,
    /// States `hover`, `press`, `disabled`, `busy`.
    pub states: BTreeMap<String, ButtonFace>,
}

/// Checked look (base look, or base look plus variant).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Look {
    /// `light`, `dark` or both.
    pub schemes: Vec<String>,
    /// Name (text or `t:`).
    pub name: Option<String>,
    /// Files.
    pub assets: BTreeMap<String, AssetDecl>,
    /// Light palette.
    pub palette_light: BTreeMap<String, Rgb>,
    /// Dark palette.
    pub palette_dark: BTreeMap<String, Rgb>,
    /// Typography.
    pub type_: TypeSpec,
    /// Shapes.
    pub shape: Shape,
    /// Density.
    pub density: String,
    /// Surfaces.
    pub surfaces: BTreeMap<String, Surface>,
    /// Tile styles.
    pub tiles: BTreeMap<String, TileStyle>,
    /// Styles.
    pub styles: BTreeMap<String, Style>,
    /// Custom motions.
    pub motions: BTreeMap<String, Motion>,
    /// Product page.
    pub product: ProductSpec,
    /// Button styles (change 2027-01-K2).
    pub buttons: BTreeMap<String, ButtonStyle>,
    /// Motion level of the look.
    pub motion_level: String,
    /// Minimum age of the look.
    pub age_rating: Option<u8>,
}

/// Time window of a variant (6.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VariantMeta {
    /// ID.
    pub id: String,
    /// Start (Unix seconds; with `local`, wall-clock time computed as UTC).
    pub from: i64,
    /// End.
    pub until: i64,
    /// `utc` or `local`.
    pub clock: String,
}
