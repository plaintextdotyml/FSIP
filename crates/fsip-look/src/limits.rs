//! Limits and budgets of `look@1` (2.x, 3.x, 7.3). Tools, server and client
//! use the same numbers.

/// `look` document: bytes (2.1).
pub const DOC_BYTES: usize = 256 * 1024;
/// `look` document: depth (2.1).
pub const DOC_DEPTH: usize = 12;
/// Entries in `assets` (2.2).
pub const ASSETS: usize = 64;
/// Assets without video, all variants together (7.3).
pub const ASSET_BYTES: u64 = 16 * 1024 * 1024;
/// Decoded pixels of all assets (7.3).
pub const ASSET_PIXELS: u64 = 96_000_000;
/// Video: bytes per rendition (3.3).
pub const VIDEO_BYTES: u64 = 8 * 1024 * 1024;
/// Videos per look (without variants); with variants [`VIDEOS_WITH_VARIANTS`].
pub const VIDEOS: usize = 2;
/// Videos including variants.
pub const VIDEOS_WITH_VARIANTS: usize = 4;
/// Video: maximum width.
pub const VIDEO_W: u32 = 1920;
/// Video: maximum height.
pub const VIDEO_H: u32 = 1080;
/// Video: maximum frame rate.
pub const VIDEO_FPS: f64 = 30.0;
/// Video: maximum duration in ms.
pub const VIDEO_MS: u64 = 20_000;
/// Video: maximum average bit rate (bit/s).
pub const VIDEO_BITRATE: u64 = 6_000_000;
/// Fonts per look.
pub const FONTS: usize = 4;
/// Bytes per font.
pub const FONT_BYTES: u64 = 400 * 1024;
/// Unpacked size per font.
pub const FONT_SFNT_BYTES: u64 = 3 * 1024 * 1024;
/// Image: longest side (3.2).
pub const IMAGE_SIDE: u32 = 3840;
/// Image: pixels.
pub const IMAGE_PIXELS: u64 = 8_300_000;
/// Image: bytes.
pub const IMAGE_BYTES: u64 = 1536 * 1024;
/// Pattern: smallest side.
pub const PATTERN_MIN: u32 = 16;
/// Pattern: largest side.
pub const PATTERN_MAX: u32 = 1024;
/// Pattern: bytes.
pub const PATTERN_BYTES: u64 = 256 * 1024;
/// Animated image: side.
pub const ANIM_SIDE: u32 = 1024;
/// Animated image: frames.
pub const ANIM_FRAMES: u32 = 150;
/// Animated image: duration per loop (ms).
pub const ANIM_MS: u64 = 10_000;
/// Animated image: bytes.
pub const ANIM_BYTES: u64 = 2 * 1024 * 1024;
/// Animated image: shortest frame duration (ms).
pub const ANIM_FRAME_MIN_MS: u64 = 40;
/// Vector asset: bytes (3.4).
pub const VECTOR_BYTES: u64 = 256 * 1024;
/// Vector: paths.
pub const VECTOR_PATHS: usize = 256;
/// Vector: segments in total.
pub const VECTOR_SEGMENTS: usize = 8000;
/// Styles (5.5).
pub const STYLES: usize = 48;
/// Tile styles (2.8).
pub const TILES: usize = 8;
/// Motions (4.1).
pub const MOTIONS: usize = 32;
/// Named shadows (2.5).
pub const SHADOWS: usize = 4;
/// Layers per shadow.
pub const SHADOW_LAYERS: usize = 2;
/// Layers per surface or style.
pub const LAYERS: usize = 6;
/// Layers of the stage (`page`).
pub const PAGE_LAYERS: usize = 4;
/// Fills per surface.
pub const FILLS: usize = 4;
/// Stops per gradient.
pub const STOPS: usize = 8;
/// Variants (6.1).
pub const VARIANTS: usize = 8;
/// Longest period of a variant (days).
pub const VARIANT_DAYS: i64 = 400;
/// Keyframes per motion.
pub const KEYFRAMES: usize = 12;
/// Segments of a mask path.
pub const MASK_SEGMENTS: usize = 64;
/// Subpaths of a mask path.
pub const MASK_SUBPATHS: usize = 4;
/// Maximum length of short texts (names, alt texts).
pub const TEXT_CHARS: usize = 200;
/// Maximum length of a decorative text.
pub const TEXT_DECO_CHARS: usize = 24;
/// Flashes per second (WCAG 2.3.1, 4.5).
pub const FLASHES_PER_SECOND: usize = 3;
/// Nine-slice image: largest inset in the image (px, per side).
pub const SLICE_INSET: f64 = 256.0;
/// Nine-slice image: longest side of the image (px).
pub const SLICE_SIDE: u32 = 1024;
/// Nine-slice image: largest declared border width (px, before `scale`).
pub const SLICE_WIDTH: f64 = 64.0;
/// Nine-slice image: largest drawn border width (px, after `scale`).
pub const SLICE_DRAWN: f64 = 96.0;
/// Nine-slice image in buttons: largest drawn border width (px).
pub const SLICE_DRAWN_BUTTON: f64 = 24.0;
/// Nine-slice image: smallest and largest factor.
pub const SLICE_SCALE: (f64, f64) = (0.5, 4.0);
/// Buttons: minimum height of the hit area (px).
pub const BUTTON_MIN_H: f64 = 32.0;
/// Buttons: largest minimum height (px).
pub const BUTTON_MAX_H: f64 = 64.0;
