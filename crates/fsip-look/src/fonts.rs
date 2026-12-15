//! Font library `fonts@1` (2.6): names and kinds. The reference client ships
//! a selection ([`BUNDLED`]); it substitutes other library names by kind.

/// Kind of a font.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Grotesk.
    Sans,
    /// Serif.
    Serif,
    /// Poster.
    Poster,
    /// Rounded, friendly.
    Rounded,
    /// Mono, technical.
    Mono,
    /// Pixel, game.
    Pixel,
    /// Handwriting.
    Hand,
    /// World script.
    World,
}

/// `fonts@1`: name and kind.
pub const LIBRARY: &[(&str, Kind)] = &[
    ("inter", Kind::Sans),
    ("atkinson_next", Kind::Sans),
    ("space_grotesk", Kind::Sans),
    ("bricolage", Kind::Sans),
    ("archivo", Kind::Sans),
    ("source_serif", Kind::Serif),
    ("fraunces", Kind::Serif),
    ("playfair", Kind::Serif),
    ("lora", Kind::Serif),
    ("anton", Kind::Poster),
    ("bebas_neue", Kind::Poster),
    ("oswald", Kind::Poster),
    ("dm_serif_display", Kind::Poster),
    ("cinzel", Kind::Poster),
    ("nunito", Kind::Rounded),
    ("baloo", Kind::Rounded),
    ("jetbrains_mono", Kind::Mono),
    ("atkinson_mono", Kind::Mono),
    ("orbitron", Kind::Mono),
    ("pixelify", Kind::Pixel),
    ("press_start", Kind::Pixel),
    ("silkscreen", Kind::Pixel),
    ("caveat", Kind::Hand),
    ("noto_sans", Kind::World),
    ("noto_serif", Kind::World),
];

/// Fonts the reference client ships (`apps/shared-ui/shared/fonts`).
pub const BUNDLED: &[&str] = &[
    "inter",
    "atkinson_mono",
    "fraunces",
    "space_grotesk",
    "bebas_neue",
    "nunito",
    "pixelify",
];

/// Substitute per kind.
fn by_kind(k: Kind) -> &'static str {
    match k {
        Kind::Serif => "fraunces",
        Kind::Poster => "bebas_neue",
        Kind::Rounded | Kind::Hand => "nunito",
        Kind::Mono => "atkinson_mono",
        Kind::Pixel => "pixelify",
        Kind::Sans | Kind::World => "inter",
    }
}

/// Name the client draws: a bundled font or a substitute by kind;
/// `None` for names outside `fonts@1` (then `fallback` applies, finally `inter`).
pub fn lib_name(name: &str) -> Option<&'static str> {
    let (n, k) = LIBRARY.iter().find(|(n, _)| *n == name)?;
    Some(if BUNDLED.contains(n) { n } else { by_kind(*k) })
}
