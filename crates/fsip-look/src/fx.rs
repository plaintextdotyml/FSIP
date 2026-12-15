//! Effect library `fx@1` (4.6): names, groups, parameters. Effects are client
//! code; the look only picks the name and numbers.

/// Group of an effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// Precipitation.
    Precipitation,
    /// Sky.
    Sky,
    /// Light.
    Light,
    /// Surface.
    Surface,
    /// Material.
    Material,
    /// Pattern.
    Pattern,
}

/// All names of `fx@1` with their group.
pub const LIBRARY: &[(&str, Group)] = &[
    ("snow", Group::Precipitation),
    ("rain", Group::Precipitation),
    ("petals", Group::Precipitation),
    ("leaves", Group::Precipitation),
    ("confetti", Group::Precipitation),
    ("embers", Group::Precipitation),
    ("bubbles", Group::Precipitation),
    ("dust", Group::Precipitation),
    ("stars", Group::Sky),
    ("starfield", Group::Sky),
    ("aurora", Group::Sky),
    ("clouds", Group::Sky),
    ("fog", Group::Sky),
    ("fireflies", Group::Sky),
    ("particles_soft", Group::Sky),
    ("light_rays", Group::Light),
    ("bokeh", Group::Light),
    ("spotlight", Group::Light),
    ("glints", Group::Light),
    ("vignette", Group::Light),
    ("waves", Group::Surface),
    ("ripples", Group::Surface),
    ("flow", Group::Surface),
    ("mesh_gradient", Group::Surface),
    ("caustics", Group::Surface),
    ("grain", Group::Material),
    ("paper", Group::Material),
    ("scanlines", Group::Material),
    ("halftone", Group::Material),
    ("noise", Group::Material),
    ("grid_floor", Group::Pattern),
    ("dots", Group::Pattern),
    ("lines", Group::Pattern),
    ("topography", Group::Pattern),
    ("circuit", Group::Pattern),
];

/// Effects the reference client draws. Other valid names from `fx@1` count
/// as "unknown" for this client: `fallback` applies (8.2).
pub const RENDERED: &[&str] = &[
    "snow",
    "stars",
    "grain",
    "waves",
    "light_rays",
    "particles_soft",
    "scanlines",
    "grid_floor",
    "vignette",
    "aurora",
];

/// Effects that stay still at motion level `off` (4.6).
pub const STATIC_OK: &[&str] = &[
    "grain",
    "paper",
    "vignette",
    "halftone",
    "dots",
    "lines",
    "scanlines",
];

/// Number parameters: name, minimum, maximum, default.
pub const PARAMS: &[(&str, f64, f64, f64)] = &[
    ("density", 0.0, 1.0, 0.5),
    ("speed", 0.0, 1.0, 0.5),
    ("size", 0.0, 1.0, 0.5),
    ("wind", -1.0, 1.0, 0.0),
    ("height", 0.0, 1.0, 0.5),
    ("angle", 0.0, 360.0, 200.0),
    ("spread", 0.0, 1.0, 0.5),
    ("intensity", 0.0, 1.0, 0.5),
    ("amplitude", 0.0, 1.0, 0.5),
    ("scale", 0.0, 1.0, 0.5),
    ("perspective", 0.0, 1.0, 0.5),
    ("alpha", 0.0, 1.0, 1.0),
];

/// Group of a name, `None` for names outside `fx@1`.
pub fn group(name: &str) -> Option<Group> {
    LIBRARY.iter().find(|(n, _)| *n == name).map(|(_, g)| *g)
}

/// May the effect run in front of the content (`z: front`)?
pub fn front_ok(name: &str) -> bool {
    matches!(group(name), Some(Group::Precipitation | Group::Material)) || name == "vignette"
}

/// Does the reference client draw the effect?
pub fn rendered(name: &str) -> bool {
    RENDERED.contains(&name)
}

/// Highest opacity of an effect in front of the content.
pub const FRONT_ALPHA: f64 = 0.4;

/// How much an effect changes the background of a glyph at most:
/// share of the covered area (averaged over the area of a glyph) and
/// default color. Contrast is computed against this mix (2.9).
pub fn coverage(name: &str) -> (f64, &'static str) {
    match name {
        "stars" | "starfield" | "glints" => (0.08, "#ffffff"),
        "snow" | "petals" | "confetti" | "bubbles" | "dust" | "embers" | "rain" | "leaves" => {
            (0.2, "#ffffff")
        }
        "particles_soft" | "fireflies" | "bokeh" => (0.25, "#ffffff"),
        "grain" | "noise" | "paper" | "halftone" => (0.1, "#808080"),
        "scanlines" | "lines" | "dots" => (0.35, "#000000"),
        "grid_floor" | "circuit" | "topography" => (0.35, "#ffffff"),
        "vignette" => (1.0, "#000000"),
        "light_rays" | "spotlight" | "caustics" | "aurora" | "mesh_gradient" | "flow" => {
            (0.5, "#ffffff")
        }
        _ => (1.0, "#ffffff"),
    }
}
