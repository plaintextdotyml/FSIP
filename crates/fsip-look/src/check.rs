//! Checks a `look` document against `look/v1` (2–6, 7.3, 8.2): schema, limits,
//! budgets, references, flash protection for keyframes, variants. The result is the checked
//! model plus messages; only numbers within limits and names from lists get through.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::color::Rgb;
use crate::fonts;
use crate::fx;
use crate::limits as L;
use crate::model::*;
use crate::motion;
use crate::msg::{Message, join};

/// Surfaces (2.4).
pub const SURFACES: &[&str] = &[
    "page",
    "masthead",
    "section",
    "hero",
    "tile",
    "panel",
    "product_header",
    "footer",
];
/// Surfaces that may carry layers.
pub const LAYER_SURFACES: &[&str] = &["page", "masthead", "hero", "product_header", "footer"];
/// Surfaces in which a video may sit (3.3).
pub const VIDEO_SURFACES: &[&str] = &["masthead", "hero", "product_header"];
/// Masks (2.5).
pub const MASKS: &[&str] = &[
    "rect", "round", "pill", "circle", "squircle", "hex", "octagon", "diamond", "ticket", "arch",
    "tab", "slant_l", "slant_r", "notch", "blob_1", "blob_2", "blob_3", "blob_4", "star", "heart",
];
/// Edge shapes.
pub const EDGES: &[&str] = &[
    "none",
    "wave",
    "wave_soft",
    "slant_l",
    "slant_r",
    "curve_in",
    "curve_out",
    "zigzag",
    "torn",
    "steps",
    "drip",
];
/// Blend modes.
pub const BLENDS: &[&str] = &["normal", "multiply", "screen", "overlay", "soft_light"];
/// Tile variants.
pub const TILE_VARIANTS: &[&str] = &[
    "row",
    "card",
    "cover",
    "capsule",
    "banner",
    "icon_grid",
    "list",
    "ticket",
    "polaroid",
    "frame",
];
/// Aspect ratios.
pub const ASPECTS: &[&str] = &["1:1", "4:3", "3:2", "16:9", "21:9", "2:3", "3:4"];
/// Predefined responses to pointer and focus.
pub const HOVERS: &[&str] = &[
    "none", "tint", "lift", "zoom_art", "tilt", "glow", "reveal", "sheen",
];
/// Arrangements of the product header.
pub const ARRANGES: &[&str] = &[
    "plain",
    "art_right",
    "art_left",
    "art_behind",
    "banner_top",
    "split",
];
/// OpenType features.
pub fn feature_ok(f: &str) -> bool {
    matches!(
        f,
        "liga" | "dlig" | "tnum" | "lnum" | "onum" | "pnum" | "smcp" | "case" | "zero" | "swsh"
    ) || f
        .strip_prefix("ss")
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=20).contains(&n) && f.len() == 4)
}

/// Button kinds (change 2027-01-K2).
pub const BUTTON_KINDS: &[&str] = &["primary", "secondary", "link"];
/// Button states.
pub const BUTTON_STATES: &[&str] = &["hover", "press", "disabled", "busy"];
/// Button shapes.
pub const BUTTON_MASKS: &[&str] = &[
    "rect", "round", "pill", "squircle", "hex", "octagon", "slant_l", "slant_r", "notch", "ticket",
];
/// Motions on press.
pub const BUTTON_MOTIONS: &[&str] = &["none", "sink", "squish", "pop"];

/// Codes whose errors only remove the affected part (the client shows the rest).
pub const DROP_CODES: &[&str] = &["look.flash"];

/// Is the text a valid name (`^[a-z][a-z0-9_]{0,31}$`)?
pub fn is_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && b.first().is_some_and(u8::is_ascii_lowercase)
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

fn css_like(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c,
            ';' | ':'
                | '('
                | ')'
                | '{'
                | '}'
                | '<'
                | '>'
                | '"'
                | '\''
                | '\\'
                | '/'
                | '#'
                | '%'
                | '!'
                | '@'
                | ','
                | '*'
        ) || c.is_whitespace()
            || c.is_control()
    }) || s.starts_with("--")
}

/// Forbidden characters in texts: control characters and bidi override characters.
fn bad_text_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

/// Check context.
pub struct V<'a> {
    msgs: &'a mut Vec<Message>,
    asset_kinds: BTreeMap<String, String>,
    asset_sizes: BTreeMap<String, (u32, u32)>,
    motions: BTreeSet<String>,
    shadows: BTreeSet<String>,
    tiles: BTreeSet<String>,
    /// Motions dropped because of a flash error.
    dropped_motions: BTreeSet<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Out {
    /// Outside: error (security or budget relevant).
    Error,
    /// Outside: clamp with a notice.
    Clamp,
}

impl<'a> V<'a> {
    fn err(&mut self, code: &str, path: &str, text: impl Into<String>) {
        self.msgs.push(Message::error(code, path, text));
    }
    fn note(&mut self, code: &str, path: &str, text: impl Into<String>) {
        self.msgs.push(Message::note(code, path, text));
    }

    /// Object with allowed keys; report unknown ones (`x-` silently).
    fn obj<'v>(
        &mut self,
        v: &'v Value,
        path: &str,
        allowed: &[&str],
    ) -> Option<&'v Map<String, Value>> {
        let Some(m) = v.as_object() else {
            self.err("look.schema", path, "This must be an object.");
            return None;
        };
        for k in m.keys() {
            if !allowed.contains(&k.as_str()) && !k.starts_with("x-") {
                let p = join(path, k);
                self.msgs.push(
                    Message::note(
                        "look.unknown",
                        &p,
                        format!("“{k}” is not part of look@1 and is ignored."),
                    )
                    .with("field", k),
                );
            }
        }
        Some(m)
    }

    fn num(
        &mut self,
        m: &Map<String, Value>,
        path: &str,
        key: &str,
        lo: f64,
        hi: f64,
        out: Out,
    ) -> Option<f64> {
        let v = m.get(key)?;
        let p = join(path, key);
        let Some(n) = v.as_f64().filter(|n| n.is_finite()) else {
            self.err("look.schema", &p, "This must be a number.");
            return None;
        };
        if n < lo || n > hi {
            if out == Out::Error {
                self.msgs.push(
                    Message::error(
                        "look.schema",
                        &p,
                        format!("{} is outside {} to {}.", fmt(n), fmt(lo), fmt(hi)),
                    )
                    .with("value", fmt(n))
                    .with("min", fmt(lo))
                    .with("max", fmt(hi)),
                );
                return None;
            }
            let c = n.clamp(lo, hi);
            self.msgs.push(
                Message::note(
                    "look.clamped",
                    &p,
                    format!(
                        "{} is outside {} to {}. Clients use {}.",
                        fmt(n),
                        fmt(lo),
                        fmt(hi),
                        fmt(c)
                    ),
                )
                .with("value", fmt(n))
                .with("used", fmt(c)),
            );
            return Some(c);
        }
        Some(n)
    }

    fn numd(
        &mut self,
        m: &Map<String, Value>,
        path: &str,
        key: &str,
        lo: f64,
        hi: f64,
        def: f64,
    ) -> f64 {
        self.num(m, path, key, lo, hi, Out::Clamp).unwrap_or(def)
    }

    fn int(
        &mut self,
        m: &Map<String, Value>,
        path: &str,
        key: &str,
        lo: u64,
        hi: u64,
    ) -> Option<u64> {
        let v = m.get(key)?;
        let p = join(path, key);
        let Some(n) = v.as_u64() else {
            self.err("look.schema", &p, "This must be a whole number.");
            return None;
        };
        if n < lo || n > hi {
            self.msgs.push(
                Message::error("look.schema", &p, format!("{n} is outside {lo} to {hi}."))
                    .with("value", n)
                    .with("min", lo)
                    .with("max", hi),
            );
            return None;
        }
        Some(n)
    }

    fn boolean(&mut self, m: &Map<String, Value>, path: &str, key: &str) -> bool {
        match m.get(key) {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => {
                self.err(
                    "look.schema",
                    &join(path, key),
                    "This must be true or false.",
                );
                false
            }
        }
    }

    /// Name from a list; unknown valid names: substitute (8.2) or error.
    fn pick(
        &mut self,
        m: &Map<String, Value>,
        path: &str,
        key: &str,
        list: &[&str],
        fallback: Option<&str>,
    ) -> Option<String> {
        let v = m.get(key)?;
        self.pick_value(v, &join(path, key), list, fallback)
    }

    fn pick_value(
        &mut self,
        v: &Value,
        p: &str,
        list: &[&str],
        fallback: Option<&str>,
    ) -> Option<String> {
        let Some(s) = v.as_str() else {
            self.err("look.schema", p, "This must be a name.");
            return None;
        };
        if list.contains(&s) {
            return Some(s.to_owned());
        }
        if !is_name(s) {
            self.msgs.push(
                Message::error(
                    "look.css_like",
                    p,
                    format!("Only names are allowed here: {}.", list.join(", ")),
                )
                .with("allowed", list.join(", ")),
            );
            return None;
        }
        match fallback {
            Some(f) => {
                self.msgs.push(
                    Message::note(
                        "look.unknown",
                        p,
                        format!("“{s}” is not known. Clients use “{f}”."),
                    )
                    .with("value", s)
                    .with("used", f),
                );
                Some(f.to_owned())
            }
            None => {
                self.msgs.push(
                    Message::error(
                        "look.schema",
                        p,
                        format!("“{s}” is not allowed. Use {}.", list.join(", ")),
                    )
                    .with("value", s)
                    .with("allowed", list.join(", ")),
                );
                None
            }
        }
    }

    fn color_value(&mut self, v: &Value, p: &str) -> Option<ColorRef> {
        let Some(s) = v.as_str() else {
            self.err(
                "look.schema",
                p,
                "Colours are written as #rrggbb or a palette role.",
            );
            return None;
        };
        if let Some(c) = Rgb::parse(s) {
            return Some(ColorRef::Hex(c));
        }
        if ROLES.contains(&s) {
            return Some(ColorRef::Role(s.to_owned()));
        }
        if css_like(s) || !is_name(s) {
            self.err("look.css_like", p, "Colours are written as #rrggbb.");
        } else {
            self.msgs.push(
                Message::error("look.schema", p, format!("“{s}” is not a palette role."))
                    .with("value", s),
            );
        }
        None
    }

    fn color(&mut self, m: &Map<String, Value>, path: &str, key: &str) -> Option<ColorRef> {
        let v = m.get(key)?;
        self.color_value(v, &join(path, key))
    }

    fn text(
        &mut self,
        m: &Map<String, Value>,
        path: &str,
        key: &str,
        max: usize,
    ) -> Option<String> {
        let v = m.get(key)?;
        let p = join(path, key);
        let Some(s) = v.as_str() else {
            self.err("look.schema", &p, "This must be a text.");
            return None;
        };
        if s.chars().count() > max {
            self.msgs.push(
                Message::error(
                    "look.schema",
                    &p,
                    format!("The text is longer than {max} characters."),
                )
                .with("max", max),
            );
            return None;
        }
        if s.chars().any(bad_text_char) {
            self.err(
                "look.schema",
                &p,
                "The text contains control or direction characters.",
            );
            return None;
        }
        Some(s.to_owned())
    }

    /// Reference to an asset of an allowed kind.
    fn asset_ref(&mut self, v: &Value, p: &str, kinds: &[&str]) -> Option<String> {
        let Some(s) = v.as_str() else {
            self.err("look.schema", p, "This must be a key from assets.");
            return None;
        };
        if !is_name(s) {
            self.msgs.push(
                Message::error(
                    "look.asset.ref",
                    p,
                    "Files are named by a key from assets, never by an address or hash.",
                )
                .with("value", s.chars().take(60).collect::<String>()),
            );
            return None;
        }
        match self.asset_kinds.get(s) {
            None => {
                self.msgs.push(
                    Message::error("look.asset.ref", p, format!("“{s}” is not in assets."))
                        .with("key", s),
                );
                None
            }
            Some(k) if !kinds.contains(&k.as_str()) => {
                self.msgs.push(
                    Message::error(
                        "look.schema",
                        p,
                        format!("“{s}” is a {k}; this needs {}.", kinds.join(" or ")),
                    )
                    .with("key", s),
                );
                None
            }
            Some(_) => Some(s.to_owned()),
        }
    }

    fn pair(
        &mut self,
        m: &Map<String, Value>,
        path: &str,
        key: &str,
        lo: f64,
        hi: f64,
        def: [f64; 2],
    ) -> [f64; 2] {
        let Some(v) = m.get(key) else { return def };
        let p = join(path, key);
        match v.as_array().map(|a| {
            (
                a.first().and_then(Value::as_f64),
                a.get(1).and_then(Value::as_f64),
                a.len(),
            )
        }) {
            Some((Some(a), Some(b), 2)) => {
                let c = [a.clamp(lo, hi), b.clamp(lo, hi)];
                if c != [a, b] {
                    self.note(
                        "look.clamped",
                        &p,
                        format!("Values are limited to {} to {}.", fmt(lo), fmt(hi)),
                    );
                }
                c
            }
            _ => {
                self.err("look.schema", &p, "This must be two numbers.");
                def
            }
        }
    }
}

fn fmt(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

/// Result of checking the document.
#[derive(Debug, Clone)]
pub struct DocCheck {
    /// Base look (`None` if rejected).
    pub base: Option<Look>,
    /// Variants with time window and complete look.
    pub variants: Vec<(VariantMeta, Look)>,
    /// Messages.
    pub messages: Vec<Message>,
}

impl DocCheck {
    /// Rejected (errors that do not just remove a part)?
    pub fn rejected(&self) -> bool {
        self.base.is_none()
            || self
                .messages
                .iter()
                .any(|m| m.is_error() && !DROP_CODES.contains(&m.code.as_str()))
    }
}

/// Checks a parsed document (base look and every variant).
pub fn check_value(doc: &Value) -> DocCheck {
    let mut messages = Vec::new();
    let base = look(doc, &mut messages);
    let mut variants = Vec::new();
    if let Some(list) = doc.get("variants") {
        variants = check_variants(doc, list, &mut messages);
    }
    budgets_across(doc, &mut messages);
    DocCheck {
        base,
        variants,
        messages,
    }
}

fn check_variants(doc: &Value, list: &Value, msgs: &mut Vec<Message>) -> Vec<(VariantMeta, Look)> {
    let mut out = Vec::new();
    let Some(arr) = list.as_array() else {
        msgs.push(Message::error(
            "look.schema",
            "/variants",
            "This must be a list.",
        ));
        return out;
    };
    if arr.len() > L::VARIANTS {
        msgs.push(
            Message::error(
                "look.budget.count",
                "/variants",
                format!(
                    "There are {} variants. The limit is {}.",
                    arr.len(),
                    L::VARIANTS
                ),
            )
            .with("count", arr.len())
            .with("max", L::VARIANTS),
        );
        return out;
    }
    let mut ids = BTreeSet::new();
    let mut base = doc.clone();
    if let Some(o) = base.as_object_mut() {
        o.remove("variants");
    }
    for (i, v) in arr.iter().enumerate() {
        let path = format!("/variants/{i}");
        let mut local = Vec::new();
        let meta = {
            let mut vv = V {
                msgs: &mut local,
                asset_kinds: BTreeMap::new(),
                asset_sizes: BTreeMap::new(),
                motions: BTreeSet::new(),
                shadows: BTreeSet::new(),
                tiles: BTreeSet::new(),
                dropped_motions: BTreeSet::new(),
            };
            variant_meta(&mut vv, v, &path, &mut ids)
        };
        msgs.append(&mut local);
        let Some(meta) = meta else { continue };
        let Some(patch) = v.get("patch") else {
            msgs.push(Message::error(
                "look.schema",
                &join(&path, "patch"),
                "A variant needs a patch.",
            ));
            continue;
        };
        if !patch.is_object() {
            msgs.push(Message::error(
                "look.schema",
                &join(&path, "patch"),
                "This must be an object.",
            ));
            continue;
        }
        let mut merged = base.clone();
        merge_patch(&mut merged, patch);
        let mut vm = Vec::new();
        let look = look(&merged, &mut vm);
        // Do not repeat messages the base look already has.
        for m in vm {
            if !msgs
                .iter()
                .any(|x| x.code == m.code && x.path == m.path && x.text == m.text)
            {
                let mut m = m;
                m.path = format!("{path}{}", m.path);
                msgs.push(m);
            }
        }
        if let Some(l) = look {
            out.push((meta, l));
        }
    }
    out
}

fn variant_meta(
    v: &mut V<'_>,
    val: &Value,
    path: &str,
    ids: &mut BTreeSet<String>,
) -> Option<VariantMeta> {
    let m = v.obj(val, path, &["id", "from", "until", "clock", "patch"])?;
    let id = match m.get("id").and_then(Value::as_str) {
        Some(s) if is_name(s) => s.to_owned(),
        _ => {
            v.err(
                "look.schema",
                &join(path, "id"),
                "A variant needs an id (a short lowercase name).",
            );
            return None;
        }
    };
    if !ids.insert(id.clone()) {
        v.err(
            "look.schema",
            &join(path, "id"),
            format!("The id “{id}” is used twice."),
        );
        return None;
    }
    let clock = v
        .pick(m, path, "clock", &["utc", "local"], None)
        .unwrap_or_else(|| "utc".into());
    let t = |v: &mut V<'_>, key: &str| -> Option<i64> {
        let p = join(path, key);
        let Some(s) = m.get(key).and_then(Value::as_str) else {
            v.err("look.schema", &p, "A variant needs from and until.");
            return None;
        };
        let r = if clock == "utc" {
            parse_utc(s)
        } else {
            parse_local(s)
        };
        if r.is_none() {
            v.err(
                "look.schema",
                &p,
                if clock == "utc" {
                    "Use a time like 2026-12-01T00:00:00Z."
                } else {
                    "Use a local time like 2026-12-31T18:00:00 (no zone)."
                },
            );
        }
        r
    };
    let from = t(v, "from");
    let until = t(v, "until");
    let (from, until) = (from?, until?);
    if until <= from {
        v.err(
            "look.schema",
            &join(path, "until"),
            "until must be after from.",
        );
        return None;
    }
    if until - from > L::VARIANT_DAYS * 86_400 {
        v.err(
            "look.schema",
            &join(path, "until"),
            format!("A variant lasts at most {} days.", L::VARIANT_DAYS),
        );
        return None;
    }
    Some(VariantMeta {
        id,
        from,
        until,
        clock,
    })
}

/// UTC time with `Z` → Unix seconds.
pub fn parse_utc(s: &str) -> Option<i64> {
    if !s.ends_with('Z') {
        return None;
    }
    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(time::OffsetDateTime::unix_timestamp)
}

/// Wall-clock time without a zone → seconds (computed as UTC).
pub fn parse_local(s: &str) -> Option<i64> {
    let fmt = time::macros::format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
    time::PrimitiveDateTime::parse(s, &fmt)
        .ok()
        .map(|t| t.assume_utc().unix_timestamp())
}

/// JSON Merge Patch (RFC 7396).
pub fn merge_patch(target: &mut Value, patch: &Value) {
    if let Value::Object(p) = patch {
        if !target.is_object() {
            *target = Value::Object(Map::new());
        }
        if let Value::Object(t) = target {
            for (k, v) in p {
                if v.is_null() {
                    t.remove(k);
                } else {
                    merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
        }
    } else {
        *target = patch.clone();
    }
}

/// Budgets over all variants (the file table is shared).
fn budgets_across(doc: &Value, msgs: &mut Vec<Message>) {
    let Some(assets) = doc.get("assets").and_then(Value::as_object) else {
        return;
    };
    let videos = assets
        .values()
        .filter(|a| a.get("kind").and_then(Value::as_str) == Some("video"))
        .count();
    if videos > L::VIDEOS_WITH_VARIANTS {
        msgs.push(
            Message::error(
                "look.budget.count",
                "/assets",
                format!(
                    "The look has {videos} videos. The limit is {}.",
                    L::VIDEOS_WITH_VARIANTS
                ),
            )
            .with("count", videos)
            .with("max", L::VIDEOS_WITH_VARIANTS),
        );
    }
}

/// Checks one look (without variants).
pub fn look(doc: &Value, msgs: &mut Vec<Message>) -> Option<Look> {
    let n_before = msgs.len();
    let mut v = V {
        msgs,
        asset_kinds: BTreeMap::new(),
        asset_sizes: BTreeMap::new(),
        motions: BTreeSet::new(),
        shadows: BTreeSet::new(),
        tiles: BTreeSet::new(),
        dropped_motions: BTreeSet::new(),
    };
    let top = [
        "look",
        "name",
        "schemes",
        "assets",
        "palette",
        "type",
        "shape",
        "density",
        "surfaces",
        "tiles",
        "styles",
        "motions",
        "product",
        "buttons",
        "motion_level",
        "variants",
        "age_rating",
        "version",
    ];
    let m = v.obj(doc, "", &top)?;
    match m.get("look") {
        Some(Value::Number(n)) if n.as_u64() == Some(1) => {}
        Some(_) => {
            v.err(
                "look.version",
                "/look",
                "This client reads look version 1 only.",
            );
            return None;
        }
        None => {
            v.err("look.schema", "/look", "The field look (1) is missing.");
            return None;
        }
    }
    let mut out = Look {
        density: "regular".into(),
        motion_level: "full".into(),
        ..Look::default()
    };
    out.schemes = schemes(&mut v, m);
    out.name = v.text(m, "", "name", L::TEXT_CHARS);
    if let Some(a) = m.get("assets") {
        out.assets = assets(&mut v, a);
    }
    v.asset_kinds = out
        .assets
        .iter()
        .map(|(k, a)| (k.clone(), a.kind.clone()))
        .collect();
    v.asset_sizes = out
        .assets
        .iter()
        .filter_map(|(k, a)| Some((k.clone(), (a.w?, a.h?))))
        .collect();
    if let Some(p) = m.get("palette") {
        let (l, d) = palette(&mut v, p);
        out.palette_light = l;
        out.palette_dark = d;
    }
    if let Some(t) = m.get("type") {
        out.type_ = type_spec(&mut v, t);
    }
    if let Some(s) = m.get("shape") {
        out.shape = shape(&mut v, s);
    }
    v.shadows = out.shape.shadows.keys().cloned().collect();
    if let Some(d) = v.pick(m, "", "density", &["compact", "regular", "airy"], None) {
        out.density = d;
    }
    if let Some(mo) = m.get("motions") {
        out.motions = motions(&mut v, mo);
    }
    v.motions = out.motions.keys().cloned().collect();
    if let Some(t) = m.get("tiles") {
        out.tiles = tiles(&mut v, t);
    }
    v.tiles = out.tiles.keys().cloned().collect();
    if let Some(s) = m.get("surfaces") {
        out.surfaces = surfaces(&mut v, s);
    }
    if let Some(s) = m.get("styles") {
        out.styles = styles(&mut v, s);
    }
    if let Some(p) = m.get("product") {
        out.product = product(&mut v, p);
    }
    if let Some(b) = m.get("buttons") {
        out.buttons = buttons(&mut v, b);
    }
    if let Some(l) = v.pick(m, "", "motion_level", &["full", "reduced", "off"], None) {
        out.motion_level = l;
    }
    match m.get("age_rating") {
        None | Some(Value::Null) => {}
        Some(_) => out.age_rating = v.int(m, "", "age_rating", 0, 21).map(|n| n as u8),
    }
    // Motions with a flash error are dropped together with their uses.
    let dropped = std::mem::take(&mut v.dropped_motions);
    if !dropped.is_empty() {
        drop_motions(&mut out, &dropped);
    }
    referenced_videos(&mut v, &out);
    budgets(&mut v, &out);
    let failed = v.msgs[n_before..]
        .iter()
        .any(|x| x.is_error() && !DROP_CODES.contains(&x.code.as_str()));
    (!failed).then_some(out)
}

fn drop_motions(l: &mut Look, dropped: &BTreeSet<String>) {
    for d in dropped {
        l.motions.remove(d);
    }
    let fix = |ts: &mut Vec<Trigger>| ts.retain(|t| !dropped.contains(&t.use_));
    let fix_layers = |ls: &mut Vec<Layer>| ls.iter_mut().for_each(|x| fix(&mut x.motion));
    for s in l.surfaces.values_mut() {
        fix_layers(&mut s.layers);
    }
    for s in l.styles.values_mut() {
        fix_layers(&mut s.layers);
        fix(&mut s.motion);
        if let Some(sf) = &mut s.surface {
            fix_layers(&mut sf.layers);
        }
    }
    for t in l.tiles.values_mut() {
        if dropped.contains(&t.hover) {
            t.hover = "none".into();
        }
    }
}

fn schemes(v: &mut V<'_>, m: &Map<String, Value>) -> Vec<String> {
    let Some(s) = m.get("schemes") else {
        v.err(
            "look.schema",
            "/schemes",
            "schemes is missing: use [\"light\"], [\"dark\"] or both.",
        );
        return vec!["light".into(), "dark".into()];
    };
    let list: Vec<String> = s
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let ok = matches!(
        list.iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice(),
        ["light"] | ["dark"] | ["light", "dark"] | ["dark", "light"]
    ) && s.as_array().is_some_and(|a| a.len() == list.len());
    if !ok {
        v.err(
            "look.schema",
            "/schemes",
            "Use [\"light\"], [\"dark\"] or [\"light\", \"dark\"].",
        );
        return vec!["light".into(), "dark".into()];
    }
    let mut list = list;
    list.sort();
    list
}

fn is_hash(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(|h| {
        h.len() == 64
            && h.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

const ASSET_KINDS: &[&str] = &["image", "pattern", "vector", "video", "anim", "font"];

fn assets(v: &mut V<'_>, a: &Value) -> BTreeMap<String, AssetDecl> {
    let mut out = BTreeMap::new();
    let Some(m) = a.as_object() else {
        v.err("look.schema", "/assets", "assets must be an object.");
        return out;
    };
    if m.len() > L::ASSETS {
        v.msgs.push(
            Message::error(
                "look.budget.count",
                "/assets",
                format!(
                    "assets has {} entries. The limit is {}.",
                    m.len(),
                    L::ASSETS
                ),
            )
            .with("count", m.len())
            .with("max", L::ASSETS),
        );
        return out;
    }
    for (k, val) in m {
        let p = join("/assets", k);
        if !is_name(k) {
            v.err(
                "look.schema",
                &p,
                "Keys are short lowercase names (a–z, 0–9, _).",
            );
            continue;
        }
        if let Some(d) = asset(v, val, &p, k) {
            out.insert(k.clone(), d);
        }
    }
    // Video posters must be images.
    for (k, d) in &out {
        if d.kind == "video" {
            let ok = d
                .poster
                .as_ref()
                .and_then(|p| out.get(p))
                .is_some_and(|p| p.kind == "image");
            if !ok {
                v.msgs.push(
                    Message::error(
                        "look.schema",
                        &join(&join("/assets", k), "poster"),
                        "A video needs a poster: the key of an image.",
                    )
                    .with("key", k),
                );
            }
        }
    }
    out
}

fn mime_for(kind: &str) -> &'static [&'static str] {
    match kind {
        "image" => &["image/png", "image/jpeg", "image/webp"],
        "pattern" => &["image/png", "image/webp"],
        "anim" => &["image/webp", "image/png", "image/apng"],
        "vector" => &["application/vnd.fsip.vector+json"],
        "font" => &["font/woff2"],
        _ => &[],
    }
}

fn asset(v: &mut V<'_>, val: &Value, p: &str, key: &str) -> Option<AssetDecl> {
    let m = v.obj(
        val,
        p,
        &[
            "hash",
            "kind",
            "mime",
            "bytes",
            "w",
            "h",
            "ms",
            "fps",
            "frames",
            "poster",
            "renditions",
            "alt",
            "decorative",
            "license",
            "fallback",
            "x2",
            "still",
        ],
    )?;
    let kind = match m.get("kind").and_then(Value::as_str) {
        Some(k) if ASSET_KINDS.contains(&k) => k.to_owned(),
        Some(k) if is_name(k) => {
            v.note(
                "look.unknown",
                &join(p, "kind"),
                format!("The kind “{k}” is not known; {key} is not loaded."),
            );
            return None;
        }
        _ => {
            v.err(
                "look.schema",
                &join(p, "kind"),
                "kind is one of image, pattern, vector, video, anim, font.",
            );
            return None;
        }
    };
    let hash = m.get("hash").and_then(Value::as_str).map(str::to_owned);
    match &hash {
        Some(h) if is_hash(h) => {}
        Some(_) => {
            v.err(
                "look.asset.ref",
                &join(p, "hash"),
                "Write the hash as sha256: and 64 lowercase hex digits.",
            );
            return None;
        }
        None if kind != "video" => {
            v.err("look.schema", &join(p, "hash"), "hash is missing.");
            return None;
        }
        None => {}
    }
    let mime = if kind == "video" {
        String::new()
    } else {
        let Some(mi) = m.get("mime").and_then(Value::as_str) else {
            v.err("look.schema", &join(p, "mime"), "mime is missing.");
            return None;
        };
        if mi == "image/svg+xml" {
            v.msgs.push(
                Message::error(
                    "look.asset.format",
                    &join(p, "mime"),
                    format!(
                        "{key}: SVG is not sent to clients. Import it as a vector or an image."
                    ),
                )
                .with("key", key),
            );
            return None;
        }
        if !mime_for(&kind).contains(&mi) {
            v.msgs.push(
                Message::error(
                    "look.asset.format",
                    &join(p, "mime"),
                    format!(
                        "{key}: {mi} is not allowed for a {kind}. Use {}.",
                        mime_for(&kind).join(", ")
                    ),
                )
                .with("key", key),
            );
            return None;
        }
        mi.to_owned()
    };
    let max_bytes = match kind.as_str() {
        "image" => L::IMAGE_BYTES,
        "pattern" => L::PATTERN_BYTES,
        "anim" => L::ANIM_BYTES,
        "vector" => L::VECTOR_BYTES,
        "font" => L::FONT_BYTES,
        _ => L::VIDEO_BYTES,
    };
    let bytes = if kind == "video" && !m.contains_key("bytes") {
        0
    } else {
        let Some(b) = m.get("bytes") else {
            v.err("look.schema", &join(p, "bytes"), "bytes is missing.");
            return None;
        };
        match b.as_u64() {
            Some(n) if n > 0 && n <= max_bytes => n,
            Some(n) => {
                v.msgs.push(
                    Message::error(
                        "look.asset.limit",
                        &join(p, "bytes"),
                        format!(
                            "{key}: {} is larger than the limit of {} for a {kind}.",
                            human(n),
                            human(max_bytes)
                        ),
                    )
                    .with("key", key)
                    .with("bytes", n)
                    .with("max", max_bytes),
                );
                return None;
            }
            None => {
                v.err(
                    "look.schema",
                    &join(p, "bytes"),
                    "bytes must be a whole number.",
                );
                return None;
            }
        }
    };
    let raster = matches!(kind.as_str(), "image" | "pattern" | "anim" | "video");
    let (lo, hi) = match kind.as_str() {
        "image" => (1, L::IMAGE_SIDE),
        "pattern" => (L::PATTERN_MIN, L::PATTERN_MAX),
        "anim" => (1, L::ANIM_SIDE),
        _ => (1, L::VIDEO_W.max(L::VIDEO_H)),
    };
    let mut w = None;
    let mut h = None;
    if raster {
        for (key2, slot) in [("w", &mut w), ("h", &mut h)] {
            let Some(n) = m.get(key2) else {
                v.err("look.schema", &join(p, key2), format!("{key2} is missing."));
                return None;
            };
            match n.as_u64() {
                Some(n) if n >= u64::from(lo) && n <= u64::from(hi) => *slot = Some(n as u32),
                _ => {
                    v.msgs.push(
                        Message::error(
                            "look.asset.limit",
                            &join(p, key2),
                            format!("{key}: {key2} must be {lo} to {hi} px."),
                        )
                        .with("key", key),
                    );
                    return None;
                }
            }
        }
        if let (Some(a), Some(b)) = (w, h) {
            let px = u64::from(a) * u64::from(b);
            if kind == "image" && px > L::IMAGE_PIXELS {
                v.msgs.push(
                    Message::error(
                        "look.asset.limit",
                        p,
                        format!("{key}: {a} × {b} has more than 8.3 megapixels."),
                    )
                    .with("key", key),
                );
                return None;
            }
            if kind == "video" && (a > L::VIDEO_W || b > L::VIDEO_H) {
                v.msgs.push(
                    Message::error(
                        "look.asset.limit",
                        p,
                        format!("{key}: videos are at most 1920 × 1080."),
                    )
                    .with("key", key),
                );
                return None;
            }
        }
    }
    let ms = match kind.as_str() {
        "anim" => Some(v.int(m, p, "ms", 1, L::ANIM_MS)?),
        "video" => Some(v.int(m, p, "ms", 1, L::VIDEO_MS)?),
        _ => None,
    };
    let frames = if kind == "anim" {
        Some(v.int(m, p, "frames", 1, u64::from(L::ANIM_FRAMES))? as u32)
    } else {
        None
    };
    let fps = if kind == "video" {
        v.num(m, p, "fps", 1.0, L::VIDEO_FPS, Out::Error)
    } else {
        None
    };
    let mut renditions = Vec::new();
    if kind == "video" {
        let Some(list) = m.get("renditions").and_then(Value::as_array) else {
            v.err(
                "look.schema",
                &join(p, "renditions"),
                "A video needs renditions (WebM with VP9 first).",
            );
            return None;
        };
        if list.is_empty() || list.len() > 3 {
            v.err(
                "look.schema",
                &join(p, "renditions"),
                "A video has 1 to 3 renditions.",
            );
            return None;
        }
        for (i, r) in list.iter().enumerate() {
            let rp = join(&join(p, "renditions"), &i.to_string());
            let rm = v.obj(r, &rp, &["hash", "mime", "codec", "bytes"])?;
            let rh = rm.get("hash").and_then(Value::as_str).unwrap_or_default();
            if !is_hash(rh) {
                v.err(
                    "look.asset.ref",
                    &join(&rp, "hash"),
                    "Write the hash as sha256: and 64 lowercase hex digits.",
                );
                return None;
            }
            let mime = v.pick(rm, &rp, "mime", &["video/webm", "video/mp4"], None)?;
            let codec = v.pick(rm, &rp, "codec", &["vp9", "h264", "av1"], None)?;
            let ok = matches!(
                (mime.as_str(), codec.as_str()),
                ("video/webm", "vp9" | "av1") | ("video/mp4", "h264")
            );
            if !ok {
                v.msgs.push(
                    Message::error(
                        "look.video.format",
                        &rp,
                        "Use WebM with VP9 or AV1, or MP4 with H.264.",
                    )
                    .with("key", key),
                );
                return None;
            }
            let Some(b) = rm.get("bytes").and_then(Value::as_u64).filter(|b| *b > 0) else {
                v.err("look.schema", &join(&rp, "bytes"), "bytes is missing.");
                return None;
            };
            if b > L::VIDEO_BYTES {
                v.msgs.push(
                    Message::error(
                        "look.asset.limit",
                        &join(&rp, "bytes"),
                        format!("{key}: a video is at most 8 MB per rendition."),
                    )
                    .with("key", key),
                );
                return None;
            }
            renditions.push(Rendition {
                hash: rh.to_owned(),
                mime,
                codec,
                bytes: b,
            });
        }
        if renditions.first().map(|r| r.codec.as_str()) != Some("vp9") {
            v.msgs.push(
                Message::error(
                    "look.video.format",
                    &join(p, "renditions"),
                    format!("{key}: the first rendition must be WebM with VP9."),
                )
                .with("key", key),
            );
            return None;
        }
    }
    let poster = match m.get("poster") {
        Some(Value::String(s)) if is_name(s) => Some(s.clone()),
        Some(_) => {
            v.err(
                "look.asset.ref",
                &join(p, "poster"),
                "poster is the key of an image.",
            );
            return None;
        }
        None => None,
    };
    let alt = v.text(m, p, "alt", L::TEXT_CHARS);
    let decorative = v.boolean(m, p, "decorative");
    if kind == "image" && alt.is_none() && !decorative {
        v.msgs.push(
            Message::note(
                "look.alt_missing",
                p,
                format!("Image “{key}” has no description. It is treated as decoration."),
            )
            .with("key", key),
        );
    }
    let license = v.text(m, p, "license", L::TEXT_CHARS);
    let fallback = m
        .get("fallback")
        .and_then(Value::as_str)
        .map(|f| fonts::lib_name(f).unwrap_or("inter").to_owned());
    if kind == "font" && license.is_none() {
        v.msgs.push(
            Message::warning(
                "look.font.rejected",
                p,
                format!("{key}: name the licence of the font."),
            )
            .with("key", key),
        );
    }
    Some(AssetDecl {
        hash: hash
            .or_else(|| renditions.first().map(|r| r.hash.clone()))
            .unwrap_or_default(),
        kind,
        mime,
        bytes: if bytes == 0 {
            renditions.first().map_or(0, |r| r.bytes)
        } else {
            bytes
        },
        w,
        h,
        ms,
        fps,
        frames,
        poster,
        renditions,
        alt,
        decorative,
        license,
        fallback,
    })
}

/// Human-readable size.
pub fn human(n: u64) -> String {
    let n = n as f64;
    if n >= 1_000_000.0 {
        format!("{:.1} MB", n / 1_000_000.0)
    } else if n >= 1000.0 {
        format!("{:.0} KB", n / 1000.0)
    } else {
        format!("{n} bytes")
    }
}

fn palette(v: &mut V<'_>, p: &Value) -> (BTreeMap<String, Rgb>, BTreeMap<String, Rgb>) {
    let Some(m) = p.as_object() else {
        v.err("look.schema", "/palette", "palette must be an object.");
        return Default::default();
    };
    let per_scheme = !m.is_empty()
        && m.keys()
            .all(|k| k == "light" || k == "dark" || k.starts_with("x-"));
    let one = |v: &mut V<'_>, val: &Value, path: &str| -> BTreeMap<String, Rgb> {
        let mut out = BTreeMap::new();
        let Some(m) = v.obj(val, path, ROLES) else {
            return out;
        };
        for (k, c) in m {
            if !ROLES.contains(&k.as_str()) {
                continue;
            }
            let pp = join(path, k);
            match c.as_str().and_then(Rgb::parse) {
                Some(rgb) => {
                    out.insert(k.clone(), rgb);
                }
                None => v.err("look.css_like", &pp, "Colours are written as #rrggbb."),
            }
        }
        out
    };
    if per_scheme {
        let l = m
            .get("light")
            .map(|x| one(v, x, "/palette/light"))
            .unwrap_or_default();
        let d = m
            .get("dark")
            .map(|x| one(v, x, "/palette/dark"))
            .unwrap_or_default();
        (l, d)
    } else {
        let both = one(v, p, "/palette");
        (both.clone(), both)
    }
}

fn type_spec(v: &mut V<'_>, t: &Value) -> TypeSpec {
    let mut out = TypeSpec {
        scale: "regular".into(),
        ..TypeSpec::default()
    };
    let Some(m) = v.obj(
        t,
        "/type",
        &["display", "heading", "text", "scale", "features"],
    ) else {
        return out;
    };
    for (role, lo, hi) in [
        ("display", 28.0, 160.0),
        ("heading", 15.0, 40.0),
        ("text", 13.0, 18.0),
    ] {
        if let Some(r) = m.get(role) {
            let rt = role_type(v, r, &join("/type", role), role, lo, hi);
            match role {
                "display" => out.display = rt,
                "heading" => out.heading = rt,
                _ => out.text = rt,
            }
        }
    }
    if let Some(s) = v.pick(
        m,
        "/type",
        "scale",
        &["compact", "regular", "expressive", "poster"],
        None,
    ) {
        out.scale = s;
    }
    if let Some(f) = m.get("features") {
        match f.as_array() {
            Some(list) if list.len() <= 8 => {
                for (i, x) in list.iter().enumerate() {
                    match x.as_str() {
                        Some(s) if feature_ok(s) => out.features.push(s.to_owned()),
                        _ => v.note(
                            "look.unknown",
                            &format!("/type/features/{i}"),
                            "This OpenType feature is not supported and is ignored.",
                        ),
                    }
                }
            }
            _ => v.err(
                "look.schema",
                "/type/features",
                "features is a list of up to 8 names.",
            ),
        }
    }
    out
}

fn role_type(
    v: &mut V<'_>,
    r: &Value,
    path: &str,
    role: &str,
    lo: f64,
    hi: f64,
) -> Option<RoleType> {
    let m = v.obj(
        r,
        path,
        &[
            "font", "weight", "tracking", "leading", "case", "style", "size", "axes", "fallback",
        ],
    )?;
    let font_s = m.get("font").and_then(Value::as_str).unwrap_or("lib:inter");
    let fallback = m
        .get("fallback")
        .and_then(Value::as_str)
        .and_then(fonts::lib_name);
    let mut asset = None;
    let font = if let Some(name) = font_s.strip_prefix("lib:") {
        match fonts::lib_name(name) {
            Some(n) => n.to_owned(),
            None if is_name(name) => {
                let f = fallback.unwrap_or("inter");
                v.msgs.push(
                    Message::note(
                        "look.font.fallback",
                        &join(path, "font"),
                        format!(
                            "The font “{name}” is not in the client library. Clients use “{f}”."
                        ),
                    )
                    .with("font", name)
                    .with("used", f),
                );
                f.to_owned()
            }
            None => {
                v.err(
                    "look.css_like",
                    &join(path, "font"),
                    "Fonts are written as lib:name or asset:key.",
                );
                return None;
            }
        }
    } else if let Some(key) = font_s.strip_prefix("asset:") {
        asset = v.asset_ref(
            &Value::String(key.to_owned()),
            &join(path, "font"),
            &["font"],
        );
        asset.as_ref()?;
        fallback.unwrap_or("inter").to_owned()
    } else {
        v.err(
            "look.css_like",
            &join(path, "font"),
            "Fonts are written as lib:name or asset:key.",
        );
        return None;
    };
    let min_leading = if role == "text" { 1.3 } else { 0.9 };
    Some(RoleType {
        font,
        asset,
        weight: v.numd(
            m,
            path,
            "weight",
            100.0,
            900.0,
            if role == "text" { 400.0 } else { 700.0 },
        ),
        tracking: v.numd(m, path, "tracking", -0.06, 0.25, 0.0),
        leading: v.num(m, path, "leading", min_leading, 2.0, Out::Clamp),
        case: v
            .pick(
                m,
                path,
                "case",
                &["none", "upper", "lower", "small_caps"],
                None,
            )
            .unwrap_or_else(|| "none".into()),
        style: v
            .pick(m, path, "style", &["normal", "italic"], None)
            .unwrap_or_else(|| "normal".into()),
        size: v.num(m, path, "size", lo, hi, Out::Clamp),
        axes: {
            let mut a = BTreeMap::new();
            if let Some(x) = m.get("axes").and_then(Value::as_object) {
                for (k, val) in x.iter().take(8) {
                    let ok = k.len() == 4 && k.bytes().all(|b| b.is_ascii_alphanumeric());
                    match (ok, val.as_f64()) {
                        (true, Some(n)) if n.is_finite() && n.abs() <= 10_000.0 => {
                            a.insert(k.clone(), n);
                        }
                        _ => v.note(
                            "look.unknown",
                            &join(&join(path, "axes"), k),
                            "This axis is ignored.",
                        ),
                    }
                }
            }
            a
        },
    })
}

fn mask(v: &mut V<'_>, val: &Value, p: &str) -> Option<Mask> {
    if val.is_string() {
        return v.pick_value(val, p, MASKS, Some("round")).map(Mask::Named);
    }
    let m = v.obj(val, p, &["path"])?;
    let Some(list) = m.get("path").and_then(Value::as_array) else {
        v.err("look.schema", p, "A mask is a name or {\"path\": [...]}.");
        return None;
    };
    let pp = join(p, "path");
    if list.len() > L::MASK_SEGMENTS {
        v.msgs.push(
            Message::error(
                "look.schema",
                &pp,
                format!("A mask path has at most {} segments.", L::MASK_SEGMENTS),
            )
            .with("max", L::MASK_SEGMENTS),
        );
        return None;
    }
    let mut cmds = Vec::new();
    let mut subpaths = 0;
    for (i, c) in list.iter().enumerate() {
        let cp = join(&pp, &i.to_string());
        let Some(arr) = c.as_array() else {
            v.err(
                "look.schema",
                &cp,
                "Each command is a list like [\"L\", 1, 0.5].",
            );
            return None;
        };
        let op = arr.first().and_then(Value::as_str).unwrap_or("");
        let need = match op {
            "M" | "L" => 2,
            "Q" => 4,
            "C" => 6,
            "Z" => 0,
            _ => {
                v.err(
                    "look.schema",
                    &cp,
                    "Commands are M, L, Q, C and Z (absolute).",
                );
                return None;
            }
        };
        if op == "M" {
            subpaths += 1;
        }
        if arr.len() != need + 1 {
            v.err("look.schema", &cp, format!("{op} takes {need} numbers."));
            return None;
        }
        let mut pts = Vec::new();
        for x in arr.iter().skip(1) {
            match x.as_f64() {
                Some(n) if (-0.25..=1.25).contains(&n) => pts.push(n),
                _ => {
                    v.err(
                        "look.schema",
                        &cp,
                        "Coordinates are numbers from -0.25 to 1.25.",
                    );
                    return None;
                }
            }
        }
        if i == 0 && op != "M" {
            v.err("look.schema", &cp, "A path starts with M.");
            return None;
        }
        cmds.push(PathCmd {
            op: op.chars().next().unwrap_or('Z'),
            pts,
        });
    }
    if subpaths > L::MASK_SUBPATHS {
        v.err(
            "look.schema",
            &pp,
            format!("A mask has at most {} parts.", L::MASK_SUBPATHS),
        );
        return None;
    }
    Some(Mask::Path(cmds))
}

fn shape(v: &mut V<'_>, s: &Value) -> Shape {
    let mut out = Shape::default();
    let Some(m) = v.obj(
        s,
        "/shape",
        &["radius", "tile_mask", "image_mask", "shadows"],
    ) else {
        return out;
    };
    if let Some(r) = m.get("radius") {
        if let Some(rm) = v.obj(r, "/shape/radius", &["s", "m", "l", "xl"]) {
            for k in ["s", "m", "l", "xl"] {
                if let Some(n) = v.num(rm, "/shape/radius", k, 0.0, 40.0, Out::Clamp) {
                    out.radius.insert(k.to_owned(), n);
                }
            }
        }
    }
    if let Some(x) = m.get("tile_mask") {
        out.tile_mask = mask(v, x, "/shape/tile_mask");
    }
    if let Some(x) = m.get("image_mask") {
        out.image_mask = mask(v, x, "/shape/image_mask");
    }
    if let Some(sh) = m.get("shadows") {
        let Some(sm) = sh.as_object() else {
            v.err(
                "look.schema",
                "/shape/shadows",
                "shadows must be an object.",
            );
            return out;
        };
        if sm.len() > L::SHADOWS {
            v.msgs.push(
                Message::error(
                    "look.budget.count",
                    "/shape/shadows",
                    format!(
                        "There are {} shadows. The limit is {}.",
                        sm.len(),
                        L::SHADOWS
                    ),
                )
                .with("count", sm.len())
                .with("max", L::SHADOWS),
            );
            return out;
        }
        for (name, layers) in sm {
            let p = join("/shape/shadows", name);
            if !is_name(name) {
                v.err("look.schema", &p, "Names are short lowercase names.");
                continue;
            }
            let Some(list) = layers.as_array() else {
                v.err("look.schema", &p, "A shadow is a list of layers.");
                continue;
            };
            if list.is_empty() || list.len() > L::SHADOW_LAYERS {
                v.err("look.schema", &p, "A shadow has 1 or 2 layers.");
                continue;
            }
            let mut ls = Vec::new();
            for (i, l) in list.iter().enumerate() {
                let lp = join(&p, &i.to_string());
                let Some(lm) = v.obj(l, &lp, &["x", "y", "blur", "spread", "color", "alpha"])
                else {
                    continue;
                };
                let color = v
                    .color(lm, &lp, "color")
                    .unwrap_or(ColorRef::Hex(Rgb::BLACK));
                let max_alpha = if matches!(color, ColorRef::Role(_)) {
                    0.6
                } else {
                    0.5
                };
                ls.push(ShadowLayer {
                    x: v.numd(lm, &lp, "x", -24.0, 24.0, 0.0),
                    y: v.numd(lm, &lp, "y", -24.0, 24.0, 0.0),
                    blur: v.numd(lm, &lp, "blur", 0.0, 48.0, 0.0),
                    spread: v.numd(lm, &lp, "spread", -8.0, 8.0, 0.0),
                    alpha: v.numd(lm, &lp, "alpha", 0.0, max_alpha, 0.25),
                    color,
                });
            }
            out.shadows.insert(name.clone(), ls);
        }
    }
    out
}

fn stops(v: &mut V<'_>, m: &Map<String, Value>, p: &str) -> Option<Vec<Stop>> {
    let Some(list) = m.get("stops").and_then(Value::as_array) else {
        v.err("look.schema", &join(p, "stops"), "A gradient needs stops.");
        return None;
    };
    if list.len() < 2 || list.len() > L::STOPS {
        v.msgs.push(
            Message::error(
                "look.budget.count",
                &join(p, "stops"),
                format!("A gradient has 2 to {} stops.", L::STOPS),
            )
            .with("max", L::STOPS),
        );
        return None;
    }
    let mut out = Vec::new();
    let mut last = -1.0;
    for (i, s) in list.iter().enumerate() {
        let sp = join(&join(p, "stops"), &i.to_string());
        let sm = v.obj(s, &sp, &["at", "color", "alpha"])?;
        let at = v.num(sm, &sp, "at", 0.0, 1.0, Out::Error)?;
        if at < last {
            v.err(
                "look.schema",
                &join(&sp, "at"),
                "Stops go from 0 to 1 in order.",
            );
            return None;
        }
        last = at;
        let color = v.color(sm, &sp, "color")?;
        out.push(Stop {
            at,
            color,
            alpha: v.numd(sm, &sp, "alpha", 0.0, 1.0, 1.0),
        });
    }
    Some(out)
}

fn fill(v: &mut V<'_>, f: &Value, p: &str) -> Option<Fill> {
    let m = f.as_object();
    let Some(m) = m else {
        v.err("look.schema", p, "A fill is an object.");
        return None;
    };
    if m.contains_key("color") {
        let m = v.obj(f, p, &["color", "alpha"])?;
        return Some(Fill::Color {
            color: v.color(m, p, "color")?,
            alpha: v.numd(m, p, "alpha", 0.0, 1.0, 1.0),
        });
    }
    if let Some(g) = m.get("gradient") {
        let m = v.obj(
            f,
            p,
            &[
                "gradient", "angle", "space", "stops", "at", "radius", "shape", "from",
            ],
        )?;
        let kind = v.pick_value(
            g,
            &join(p, "gradient"),
            &["linear", "radial", "conic"],
            None,
        )?;
        let space = v
            .pick(m, p, "space", &["srgb", "oklab"], None)
            .unwrap_or_else(|| "srgb".into());
        let stops = stops(v, m, p)?;
        return Some(match kind.as_str() {
            "linear" => Fill::Linear {
                angle: v.numd(m, p, "angle", 0.0, 360.0, 180.0),
                space,
                stops,
            },
            "radial" => Fill::Radial {
                at: v.pair(m, p, "at", 0.0, 1.0, [0.5, 0.5]),
                radius: v.numd(m, p, "radius", 0.05, 2.0, 0.75),
                shape: v
                    .pick(m, p, "shape", &["circle", "ellipse"], None)
                    .unwrap_or_else(|| "ellipse".into()),
                space,
                stops,
            },
            _ => Fill::Conic {
                at: v.pair(m, p, "at", 0.0, 1.0, [0.5, 0.5]),
                from: v.numd(m, p, "from", 0.0, 360.0, 0.0),
                space,
                stops,
            },
        });
    }
    if let Some(a) = m.get("image") {
        let m = v.obj(f, p, &["image", "fit", "position", "alpha"])?;
        let asset = v.asset_ref(a, &join(p, "image"), &["image"])?;
        return Some(Fill::Image {
            asset,
            fit: v
                .pick(m, p, "fit", &["cover", "contain", "stretch"], None)
                .unwrap_or_else(|| "cover".into()),
            position: v.pair(m, p, "position", 0.0, 1.0, [0.5, 0.5]),
            alpha: v.numd(m, p, "alpha", 0.0, 1.0, 1.0),
        });
    }
    if let Some(a) = m.get("pattern") {
        let m = v.obj(f, p, &["pattern", "size", "alpha", "blend"])?;
        let asset = v.asset_ref(a, &join(p, "pattern"), &["pattern"])?;
        return Some(Fill::Pattern {
            asset,
            size: v.numd(m, p, "size", 16.0, 1024.0, 256.0),
            alpha: v.numd(m, p, "alpha", 0.0, 1.0, 1.0),
            blend: v
                .pick(m, p, "blend", BLENDS, Some("normal"))
                .unwrap_or_else(|| "normal".into()),
        });
    }
    if let Some(a) = m.get("slice") {
        return slice(v, f, a, p);
    }
    v.err(
        "look.schema",
        p,
        "A fill has color, gradient, image, pattern or slice.",
    );
    None
}

/// Four numbers (top, right, bottom, left).
fn quad(v: &mut V<'_>, m: &Map<String, Value>, p: &str, key: &str) -> Option<[f64; 4]> {
    let x = m.get(key)?;
    let qp = join(p, key);
    let nums: Vec<f64> = x
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    match (x.as_array().map(Vec::len), nums.as_slice()) {
        (Some(4), [t, r, b, l]) if nums.iter().all(|n| n.is_finite()) => Some([*t, *r, *b, *l]),
        _ => {
            v.err(
                "look.schema",
                &qp,
                "This must be four numbers: top, right, bottom, left.",
            );
            None
        }
    }
}

/// Nine-slice image (change 2027-01-K2).
fn slice(v: &mut V<'_>, f: &Value, a: &Value, p: &str) -> Option<Fill> {
    let m = v.obj(
        f,
        p,
        &[
            "slice",
            "insets",
            "width",
            "center",
            "repeat",
            "scale",
            "pixelated",
            "alpha",
        ],
    )?;
    let asset = v.asset_ref(a, &join(p, "slice"), &["image", "pattern"])?;
    let (w, h) = v.asset_sizes.get(&asset).copied().unwrap_or((0, 0));
    if w > L::SLICE_SIDE || h > L::SLICE_SIDE {
        v.msgs.push(
            Message::error(
                "look.slice",
                &join(p, "slice"),
                format!(
                    "“{asset}” is {w} × {h} px. A nine-slice image is at most {} px on each side.",
                    L::SLICE_SIDE
                ),
            )
            .with("key", &asset),
        );
        return None;
    }
    let Some(insets) = quad(v, m, p, "insets") else {
        if !m.contains_key("insets") {
            v.err(
                "look.slice",
                &join(p, "insets"),
                "A slice needs insets: four numbers in image pixels.",
            );
        }
        return None;
    };
    let ip = join(p, "insets");
    if insets
        .iter()
        .any(|n| *n < 0.0 || *n > L::SLICE_INSET || n.fract() != 0.0)
    {
        v.err(
            "look.slice",
            &ip,
            format!("Insets are whole pixels from 0 to {}.", fmt(L::SLICE_INSET)),
        );
        return None;
    }
    if insets.iter().all(|n| *n == 0.0) {
        v.err(
            "look.slice",
            &ip,
            "All insets are 0. Use an image fill instead, or set the frame edges.",
        );
        return None;
    }
    let [t, r, b, l] = insets;
    if t + b >= f64::from(h) || l + r >= f64::from(w) {
        v.msgs.push(
            Message::error(
                "look.slice",
                &ip,
                format!(
                    "The insets leave no middle in the {w} × {h} px image. Top plus bottom must be less than {h}, left plus right less than {w}."
                ),
            )
            .with("key", &asset),
        );
        return None;
    }
    let width = match quad(v, m, p, "width") {
        Some(q) => {
            let c = q.map(|n| n.clamp(0.0, L::SLICE_WIDTH));
            if c != q {
                v.note(
                    "look.clamped",
                    &join(p, "width"),
                    format!("Edge widths are 0 to {} px.", fmt(L::SLICE_WIDTH)),
                );
            }
            Some(c)
        }
        None => None,
    };
    let (lo, hi) = L::SLICE_SCALE;
    let mut scale = v.numd(m, p, "scale", lo, hi, 1.0);
    let widest = width.unwrap_or(insets).iter().copied().fold(0.0, f64::max);
    if widest * scale > L::SLICE_DRAWN {
        let s = (L::SLICE_DRAWN / widest).max(lo);
        v.note(
            "look.clamped",
            &join(p, "scale"),
            format!(
                "Edges are drawn at most {} px wide. Clients use scale {}.",
                fmt(L::SLICE_DRAWN),
                fmt(s)
            ),
        );
        scale = s;
    }
    Some(Fill::Slice {
        asset,
        insets,
        width: width.map(|q| q.map(|n| n.min(L::SLICE_DRAWN / scale))),
        center: v
            .pick(m, p, "center", &["fill", "none"], None)
            .unwrap_or_else(|| "fill".into()),
        repeat: v
            .pick(
                m,
                p,
                "repeat",
                &["stretch", "repeat", "round", "space"],
                Some("stretch"),
            )
            .unwrap_or_else(|| "stretch".into()),
        scale,
        pixelated: v.boolean(m, p, "pixelated"),
        alpha: v.numd(m, p, "alpha", 0.0, 1.0, 1.0),
    })
}

/// Fills of a surface or button (1…4, at most one nine-slice image).
fn fill_list(v: &mut V<'_>, f: &Value, fp: &str, what: &str) -> Vec<Fill> {
    let mut out = Vec::new();
    match f.as_array() {
        Some(list) if list.is_empty() => v.err("look.schema", fp, "fills has 1 to 4 fills."),
        Some(list) if list.len() > L::FILLS => v.msgs.push(
            Message::error(
                "look.budget.count",
                fp,
                format!("A {what} has at most {} fills.", L::FILLS),
            )
            .with("max", L::FILLS),
        ),
        Some(list) => {
            for (i, x) in list.iter().enumerate() {
                if let Some(f) = fill(v, x, &join(fp, &i.to_string())) {
                    out.push(f);
                }
            }
            if out
                .iter()
                .filter(|f| matches!(f, Fill::Slice { .. }))
                .count()
                > 1
            {
                v.err(
                    "look.slice",
                    fp,
                    format!("A {what} has at most one nine-slice image."),
                );
            }
        }
        None => v.err("look.schema", fp, "fills is a list."),
    }
    out
}

fn gloss(v: &mut V<'_>, val: &Value, p: &str) -> Option<Gloss> {
    const G: &[&str] = &["none", "soft", "edge", "sheen", "inner"];
    if val.is_string() {
        return v.pick_value(val, p, G, Some("none")).map(|kind| Gloss {
            kind,
            strength: 0.5,
        });
    }
    let m = v.obj(val, p, &["kind", "strength"])?;
    Some(Gloss {
        kind: v
            .pick(m, p, "kind", G, Some("none"))
            .unwrap_or_else(|| "none".into()),
        strength: v.numd(m, p, "strength", 0.0, 1.0, 0.5),
    })
}

fn triggers(v: &mut V<'_>, val: &Value, p: &str, content: bool) -> Vec<Trigger> {
    let mut out: Vec<Trigger> = Vec::new();
    let Some(list) = val.as_array() else {
        v.err("look.schema", p, "motion is a list of triggers.");
        return out;
    };
    for (i, t) in list.iter().enumerate().take(8) {
        let tp = join(p, &i.to_string());
        let Some(m) = v.obj(t, &tp, &["on", "use", "stagger", "range"]) else {
            continue;
        };
        let on = match m.get("on").and_then(Value::as_str) {
            Some(s) if motion::TRIGGERS.contains(&s) => s.to_owned(),
            Some(s) if is_name(s) => {
                v.note(
                    "look.unknown",
                    &join(&tp, "on"),
                    format!("The trigger “{s}” is not known; this entry is skipped."),
                );
                continue;
            }
            _ => {
                v.err(
                    "look.schema",
                    &join(&tp, "on"),
                    "on is enter, in_view, scroll, hover, press, loop or pointer.",
                );
                continue;
            }
        };
        if content && matches!(on.as_str(), "scroll" | "loop" | "pointer") {
            v.err(
                "look.schema",
                &join(&tp, "on"),
                format!("Content moves only on enter, in_view, hover or press, not on {on}."),
            );
            continue;
        }
        let use_ = match m.get("use").and_then(Value::as_str) {
            Some(s) if v.motions.contains(s) || motion::PREBUILT.contains(&s) => s.to_owned(),
            Some(s) if v.dropped_motions.contains(s) => continue,
            Some(s) => {
                v.msgs.push(
                    Message::error(
                        "look.schema",
                        &join(&tp, "use"),
                        format!("The motion “{s}” is not defined."),
                    )
                    .with("value", s.chars().take(40).collect::<String>()),
                );
                continue;
            }
            None => {
                v.err("look.schema", &join(&tp, "use"), "use names a motion.");
                continue;
            }
        };
        if out.iter().any(|x| x.on == on) {
            v.note(
                "look.unknown",
                &tp,
                format!("Only the first {on} entry applies."),
            );
            continue;
        }
        let stagger = v.numd(m, &tp, "stagger", 0.0, 120.0, 0.0);
        let range = v
            .pick(m, &tp, "range", &["cover", "page", "enter_only"], None)
            .unwrap_or_else(|| "cover".into());
        out.push(Trigger {
            on,
            use_,
            stagger,
            range,
        });
    }
    out
}

fn fx_spec(v: &mut V<'_>, m: &Map<String, Value>, p: &str, front: bool) -> Option<FxSpec> {
    let name = match m.get("fx").and_then(Value::as_str) {
        Some(s) if is_name(s) => s.to_owned(),
        _ => {
            v.err(
                "look.css_like",
                &join(p, "fx"),
                "fx is the name of an effect.",
            );
            return None;
        }
    };
    let fallback = match m.get("fallback").and_then(Value::as_str) {
        None | Some("none") => None,
        Some(s) if fx::group(s).is_some() => Some(s.to_owned()),
        Some(_) => {
            v.err(
                "look.schema",
                &join(p, "fallback"),
                "fallback is an effect from fx@1 or none.",
            );
            return None;
        }
    };
    let name = if fx::group(&name).is_some() {
        name
    } else {
        let msg = match &fallback {
            Some(f) => format!("Effect “{name}” is not known. Clients show the fallback “{f}”."),
            None => format!("Effect “{name}” is not known. Clients leave it out."),
        };
        v.msgs
            .push(Message::note("look.fx.unknown", &join(p, "fx"), msg).with("fx", &name));
        fallback.clone()?
    };
    if front && !fx::front_ok(&name) {
        v.msgs.push(
            Message::error(
                "look.schema",
                &join(p, "z"),
                format!("Effect “{name}” cannot run in front of content."),
            )
            .with("fx", &name),
        );
        return None;
    }
    let mut params = BTreeMap::new();
    let mut colors = Vec::new();
    let mut seed = 1;
    let mut animate = true;
    if let Some(pv) = m.get("params") {
        let pp = join(p, "params");
        if let Some(pm) = pv.as_object() {
            for (k, val) in pm {
                let kp = join(&pp, k);
                if k == "colors" {
                    match val.as_array() {
                        Some(a) if a.len() <= 3 => {
                            for (i, c) in a.iter().enumerate() {
                                if let Some(c) = v.color_value(c, &join(&kp, &i.to_string())) {
                                    colors.push(c);
                                }
                            }
                        }
                        _ => v.err("look.schema", &kp, "colors is a list of up to 3 colours."),
                    }
                } else if k == "seed" {
                    match val.as_u64() {
                        Some(n) if n <= u64::from(u32::MAX) => seed = n as u32,
                        _ => v.err("look.schema", &kp, "seed is a whole number."),
                    }
                } else if k == "animate" {
                    match val.as_bool() {
                        Some(b) => animate = b,
                        None => v.err("look.schema", &kp, "animate is true or false."),
                    }
                } else if let Some((_, lo, hi, _)) = fx::PARAMS.iter().find(|(n, ..)| n == k) {
                    if let Some(n) = v.num(pm, &pp, k, *lo, *hi, Out::Clamp) {
                        params.insert(k.clone(), n);
                    }
                } else {
                    v.note(
                        "look.unknown",
                        &kp,
                        format!("“{k}” is not a parameter of {name} and is ignored."),
                    );
                }
            }
        } else {
            v.err("look.schema", &pp, "params is an object.");
        }
    }
    if front {
        let a = params.get("alpha").copied().unwrap_or(1.0);
        if a > fx::FRONT_ALPHA {
            v.note(
                "look.clamped",
                &join(p, "params"),
                "Effects in front of content are limited to 40 % opacity.",
            );
            params.insert("alpha".into(), fx::FRONT_ALPHA);
        }
    }
    Some(FxSpec {
        name,
        params,
        colors,
        seed,
        animate,
    })
}

const LAYER_KINDS: &[&str] = &[
    "image",
    "pattern",
    "vector",
    "anim",
    "video",
    "fill",
    "fx",
    "text_deco",
];

fn layer(v: &mut V<'_>, val: &Value, p: &str, host: &str, index: usize) -> Option<Layer> {
    let m = v.obj(
        val,
        p,
        &[
            "kind", "asset", "fill", "fx", "params", "fallback", "text", "z", "anchor", "offset",
            "size", "rotate", "flip", "opacity", "mask", "blend", "blur", "bleed", "narrow",
            "motion",
        ],
    )?;
    let kind = match m.get("kind").and_then(Value::as_str) {
        Some(k) if LAYER_KINDS.contains(&k) => k.to_owned(),
        Some(k) if is_name(k) => {
            v.note(
                "look.unknown",
                &join(p, "kind"),
                format!("The layer kind “{k}” is not known; the layer is left out."),
            );
            return None;
        }
        _ => {
            v.err(
                "look.schema",
                &join(p, "kind"),
                format!("kind is one of {}.", LAYER_KINDS.join(", ")),
            );
            return None;
        }
    };
    let z = v
        .pick(m, p, "z", &["back", "front"], None)
        .unwrap_or_else(|| "back".into());
    let front = z == "front";
    if front && kind != "fx" {
        v.err(
            "look.schema",
            &join(p, "z"),
            "Only effects may sit in front of content.",
        );
        return None;
    }
    if kind == "video" {
        if !VIDEO_SURFACES.contains(&host) {
            v.err(
                "look.schema",
                &join(p, "kind"),
                "Videos are only allowed in masthead, hero and product_header.",
            );
            return None;
        }
        if index != 0 {
            v.err(
                "look.schema",
                &join(p, "kind"),
                "A video is the lowest layer (first in the list).",
            );
            return None;
        }
    }
    let asset = match kind.as_str() {
        "image" | "pattern" | "vector" | "anim" | "video" => {
            let Some(a) = m.get("asset") else {
                v.err(
                    "look.schema",
                    &join(p, "asset"),
                    "This layer needs an asset.",
                );
                return None;
            };
            let kinds: &[&str] = match kind.as_str() {
                "image" => &["image"],
                "pattern" => &["pattern"],
                "vector" => &["vector"],
                "anim" => &["anim"],
                _ => &["video"],
            };
            Some(v.asset_ref(a, &join(p, "asset"), kinds)?)
        }
        _ => None,
    };
    let fill = if kind == "fill" {
        let Some(f) = m.get("fill") else {
            v.err("look.schema", &join(p, "fill"), "This layer needs a fill.");
            return None;
        };
        Some(fill(v, f, &join(p, "fill"))?)
    } else {
        None
    };
    let fx = if kind == "fx" {
        Some(fx_spec(v, m, p, front)?)
    } else {
        None
    };
    let text = if kind == "text_deco" {
        let Some(t) = v.text(m, p, "text", L::TEXT_DECO_CHARS) else {
            v.err(
                "look.schema",
                &join(p, "text"),
                "A text layer needs a text of at most 24 characters.",
            );
            return None;
        };
        Some(t)
    } else {
        None
    };
    let offset = v.pair(m, p, "offset", -400.0, 400.0, [0.0, 0.0]);
    let mut size = LayerSize::default();
    if let Some(sv) = m.get("size") {
        let sp = join(p, "size");
        if let Some(sm) = v.obj(sv, &sp, &["w", "h", "pct"]) {
            size.w = v.num(sm, &sp, "w", 1.0, 2000.0, Out::Clamp);
            size.h = v.num(sm, &sp, "h", 1.0, 2000.0, Out::Clamp);
            size.pct = v.num(sm, &sp, "pct", 1.0, 200.0, Out::Clamp);
        }
    }
    let mut opacity = v.numd(m, p, "opacity", 0.0, 1.0, 1.0);
    if kind == "text_deco" && opacity > 0.35 {
        v.note(
            "look.clamped",
            &join(p, "opacity"),
            "Decorative text is limited to 35 % opacity.",
        );
        opacity = 0.35;
    }
    let default_narrow = if offset[0].abs() > 200.0 || offset[1].abs() > 200.0 {
        "hide"
    } else {
        "keep"
    };
    Some(Layer {
        kind,
        asset,
        fill,
        fx,
        text,
        z,
        anchor: v.pair(m, p, "anchor", 0.0, 1.0, [0.5, 0.5]),
        offset,
        size,
        rotate: v.numd(m, p, "rotate", -180.0, 180.0, 0.0),
        flip: v.pick(m, p, "flip", &["x", "y"], None).unwrap_or_default(),
        opacity,
        mask: m.get("mask").and_then(|x| mask(v, x, &join(p, "mask"))),
        blend: v
            .pick(m, p, "blend", BLENDS, Some("normal"))
            .unwrap_or_else(|| "normal".into()),
        blur: v.numd(m, p, "blur", 0.0, 16.0, 0.0),
        bleed: v.numd(m, p, "bleed", 0.0, 120.0, 0.0),
        narrow: v
            .pick(m, p, "narrow", &["keep", "scale", "hide"], None)
            .unwrap_or_else(|| default_narrow.into()),
        motion: m
            .get("motion")
            .map(|x| triggers(v, x, &join(p, "motion"), false))
            .unwrap_or_default(),
    })
}

fn layers(v: &mut V<'_>, val: &Value, p: &str, host: &str, max: usize) -> Vec<Layer> {
    let Some(list) = val.as_array() else {
        v.err("look.schema", p, "layers is a list.");
        return Vec::new();
    };
    if list.len() > max {
        v.msgs.push(
            Message::error(
                "look.budget.layers",
                p,
                format!("“{host}” has {} layers. The limit is {max}.", list.len()),
            )
            .with("block", host)
            .with("count", list.len())
            .with("max", max),
        );
        return Vec::new();
    }
    let out: Vec<Layer> = list
        .iter()
        .enumerate()
        .filter_map(|(i, l)| layer(v, l, &join(p, &i.to_string()), host, i))
        .collect();
    let fx_count = out.iter().filter(|l| l.kind == "fx").count();
    if fx_count > 1 {
        v.err("look.schema", p, "A surface has at most one effect.");
        return Vec::new();
    }
    out
}

const RADII: &[&str] = &["s", "m", "l", "xl", "pill", "none"];

fn surface(v: &mut V<'_>, val: &Value, p: &str, name: &str) -> Option<Surface> {
    let m = v.obj(
        val,
        p,
        &[
            "fills",
            "radius",
            "border",
            "shadow",
            "gloss",
            "padding",
            "attach",
            "parallax",
            "width",
            "min_height",
            "edge_top",
            "edge_bottom",
            "glass",
            "text",
            "layers",
        ],
    )?;
    let mut s = Surface::default();
    if let Some(f) = m.get("fills") {
        s.fills = fill_list(v, f, &join(p, "fills"), "surface");
    }
    s.radius = v.pick(m, p, "radius", RADII, None);
    if let Some(b) = m.get("border") {
        s.border = border(v, b, &join(p, "border"));
    }
    if let Some(sh) = m.get("shadow") {
        let sp = join(p, "shadow");
        match sh.as_str() {
            Some("none") => {}
            Some(n) if v.shadows.contains(n) => s.shadow = Some(n.to_owned()),
            Some(n) if is_name(n) => v.msgs.push(
                Message::error(
                    "look.schema",
                    &sp,
                    format!("The shadow “{n}” is not defined in shape.shadows."),
                )
                .with("value", n),
            ),
            _ => v.err(
                "look.css_like",
                &sp,
                "shadow is the name of a shadow from shape.shadows.",
            ),
        }
    }
    if let Some(g) = m.get("gloss") {
        s.gloss = gloss(v, g, &join(p, "gloss"));
    }
    s.padding = v.pick(m, p, "padding", &["none", "s", "m", "l", "xl"], None);
    if name == "page" {
        s.attach = v.pick(m, p, "attach", &["scroll", "fixed"], None);
        s.parallax = v.numd(m, p, "parallax", 0.0, 0.3, 0.0);
        s.width = v.pick(m, p, "width", &["normal", "wide", "full"], None);
    }
    s.min_height = v.numd(m, p, "min_height", 0.0, 720.0, 0.0);
    for (key, slot) in [
        ("edge_top", &mut s.edge_top),
        ("edge_bottom", &mut s.edge_bottom),
    ] {
        let Some(e) = m.get(key) else { continue };
        let ep = join(p, key);
        if e.is_string() {
            if let Some(shape) = v.pick_value(e, &ep, EDGES, Some("none")) {
                *slot = (shape != "none").then_some(Edge {
                    shape,
                    height: 32.0,
                });
            }
        } else if let Some(em) = v.obj(e, &ep, &["shape", "height"]) {
            let shape = v
                .pick(em, &ep, "shape", EDGES, Some("none"))
                .unwrap_or_else(|| "none".into());
            let height = v.numd(em, &ep, "height", 8.0, 96.0, 32.0);
            *slot = (shape != "none").then_some(Edge { shape, height });
        }
    }
    s.glass = v.numd(m, p, "glass", 0.0, 20.0, 0.0);
    match m.get("text") {
        None => {}
        Some(Value::String(t)) if t == "auto" => {}
        Some(t) => s.text = v.color_value(t, &join(p, "text")),
    }
    if let Some(l) = m.get("layers") {
        let lp = join(p, "layers");
        if LAYER_SURFACES.contains(&name) || name.starts_with("style:") {
            let max = if name == "page" {
                L::PAGE_LAYERS
            } else {
                L::LAYERS
            };
            s.layers = layers(v, l, &lp, name.trim_start_matches("style:"), max);
        } else {
            v.err("look.schema", &lp, format!("“{name}” cannot carry layers."));
        }
    }
    Some(s)
}

fn surfaces(v: &mut V<'_>, val: &Value) -> BTreeMap<String, Surface> {
    let mut out = BTreeMap::new();
    let Some(m) = v.obj(val, "/surfaces", SURFACES) else {
        return out;
    };
    for (k, s) in m {
        if !SURFACES.contains(&k.as_str()) {
            continue;
        }
        if let Some(sf) = surface(v, s, &join("/surfaces", k), k) {
            out.insert(k.clone(), sf);
        }
    }
    out
}

fn tiles(v: &mut V<'_>, val: &Value) -> BTreeMap<String, TileStyle> {
    let mut out = BTreeMap::new();
    let Some(m) = val.as_object() else {
        v.err("look.schema", "/tiles", "tiles is an object.");
        return out;
    };
    if m.len() > L::TILES {
        v.msgs.push(
            Message::error(
                "look.budget.count",
                "/tiles",
                format!(
                    "There are {} tile styles. The limit is {}.",
                    m.len(),
                    L::TILES
                ),
            )
            .with("count", m.len())
            .with("max", L::TILES),
        );
        return out;
    }
    for (k, t) in m {
        let p = join("/tiles", k);
        if !is_name(k) {
            v.err("look.schema", &p, "Names are short lowercase names.");
            continue;
        }
        let Some(tm) = v.obj(
            t,
            &p,
            &[
                "variant", "aspect", "radius", "mask", "name", "surface", "shadow", "gloss",
                "hover", "meta",
            ],
        ) else {
            continue;
        };
        let variant = v
            .pick(tm, &p, "variant", TILE_VARIANTS, Some("card"))
            .unwrap_or_else(|| "row".into());
        let aspect =
            v.pick(tm, &p, "aspect", ASPECTS, None)
                .unwrap_or_else(|| match variant.as_str() {
                    "cover" => "2:3".into(),
                    "capsule" | "banner" => "16:9".into(),
                    _ => "4:3".into(),
                });
        let hover = match tm.get("hover").and_then(Value::as_str) {
            None => "tint".to_owned(),
            Some(h) if HOVERS.contains(&h) || v.motions.contains(h) => h.to_owned(),
            Some(h) if is_name(h) => {
                v.note(
                    "look.unknown",
                    &join(&p, "hover"),
                    format!("“{h}” is not known. Clients use “none”."),
                );
                "none".to_owned()
            }
            Some(_) => {
                v.err("look.css_like", &join(&p, "hover"), "hover is a name.");
                "none".to_owned()
            }
        };
        let mut meta = Vec::new();
        if let Some(ml) = tm.get("meta").and_then(Value::as_array) {
            for (i, x) in ml.iter().enumerate() {
                if let Some(s) = v.pick_value(
                    x,
                    &join(&join(&p, "meta"), &i.to_string()),
                    &["kind", "publisher", "platforms", "updated", "tags"],
                    None,
                ) {
                    if meta.len() < 2 {
                        meta.push(s);
                    } else {
                        v.note(
                            "look.clamped",
                            &join(&p, "meta"),
                            "A tile shows at most 2 facts.",
                        );
                    }
                }
            }
        }
        let shadow = match tm.get("shadow").and_then(Value::as_str) {
            Some(n) if v.shadows.contains(n) => Some(n.to_owned()),
            Some("none") | None => None,
            Some(n) => {
                v.msgs.push(
                    Message::error(
                        "look.schema",
                        &join(&p, "shadow"),
                        "The shadow is not defined in shape.shadows.",
                    )
                    .with("value", n.chars().take(40).collect::<String>()),
                );
                None
            }
        };
        out.insert(
            k.clone(),
            TileStyle {
                variant,
                aspect,
                radius: v.pick(tm, &p, "radius", RADII, None),
                mask: tm.get("mask").and_then(|x| mask(v, x, &join(&p, "mask"))),
                name: v
                    .pick(tm, &p, "name", &["below", "overlay", "hover"], None)
                    .unwrap_or_else(|| "below".into()),
                surface: tm
                    .get("surface")
                    .and_then(|s| surface(v, s, &join(&p, "surface"), "tile")),
                shadow,
                gloss: tm
                    .get("gloss")
                    .and_then(|g| gloss(v, g, &join(&p, "gloss"))),
                hover,
                meta,
            },
        );
    }
    out
}

fn styles(v: &mut V<'_>, val: &Value) -> BTreeMap<String, Style> {
    let mut out = BTreeMap::new();
    let Some(m) = val.as_object() else {
        v.err("look.schema", "/styles", "styles is an object.");
        return out;
    };
    if m.len() > L::STYLES {
        v.msgs.push(
            Message::error(
                "look.budget.count",
                "/styles",
                format!("There are {} styles. The limit is {}.", m.len(), L::STYLES),
            )
            .with("count", m.len())
            .with("max", L::STYLES),
        );
        return out;
    }
    for (k, s) in m {
        let p = join("/styles", k);
        if !is_name(k) {
            v.err("look.schema", &p, "Names are short lowercase names.");
            continue;
        }
        let Some(sm) = v.obj(
            s,
            &p,
            &[
                "surface", "layers", "title", "tile", "align", "motion", "scheme", "accent",
            ],
        ) else {
            continue;
        };
        let mut st = Style {
            align: "start".into(),
            ..Style::default()
        };
        st.surface = sm
            .get("surface")
            .and_then(|x| surface(v, x, &join(&p, "surface"), &format!("style:{k}")));
        if let Some(l) = sm.get("layers") {
            st.layers = layers(v, l, &join(&p, "layers"), k, L::LAYERS);
        }
        if let Some(t) = sm.get("title") {
            let tp = join(&p, "title");
            if let Some(tm) = v.obj(t, &tp, &["role", "size", "color"]) {
                let role = v
                    .pick(tm, &tp, "role", &["display", "heading"], None)
                    .unwrap_or_else(|| "heading".into());
                let fit = tm.get("size").and_then(Value::as_str) == Some("fit");
                let size = if fit {
                    None
                } else {
                    v.num(tm, &tp, "size", 15.0, 160.0, Out::Clamp)
                };
                st.title = Some(TitleSpec {
                    role,
                    size,
                    fit,
                    color: v.color(tm, &tp, "color"),
                });
            }
        }
        st.tile = match sm.get("tile").and_then(Value::as_str) {
            Some(t) if t == "default" || v.tiles.contains(t) => Some(t.to_owned()),
            Some(t) => {
                v.msgs.push(
                    Message::error(
                        "look.schema",
                        &join(&p, "tile"),
                        "The tile style is not defined in tiles.",
                    )
                    .with("value", t.chars().take(40).collect::<String>()),
                );
                None
            }
            None => None,
        };
        st.align = v
            .pick(sm, &p, "align", &["start", "center", "end"], None)
            .unwrap_or_else(|| "start".into());
        st.motion = sm
            .get("motion")
            .map(|x| triggers(v, x, &join(&p, "motion"), true))
            .unwrap_or_default();
        st.scheme = v.pick(sm, &p, "scheme", &["light", "dark"], None);
        st.accent = match sm.get("accent").and_then(Value::as_str) {
            Some(a) => match Rgb::parse(a) {
                Some(c) => Some(c),
                None => {
                    v.err(
                        "look.css_like",
                        &join(&p, "accent"),
                        "Colours are written as #rrggbb.",
                    );
                    None
                }
            },
            None => None,
        };
        out.insert(k.clone(), st);
    }
    out
}

fn motions(v: &mut V<'_>, val: &Value) -> BTreeMap<String, Motion> {
    let mut out = BTreeMap::new();
    let Some(m) = val.as_object() else {
        v.err("look.schema", "/motions", "motions is an object.");
        return out;
    };
    if m.len() > L::MOTIONS {
        v.msgs.push(
            Message::error(
                "look.budget.count",
                "/motions",
                format!(
                    "There are {} motions. The limit is {}.",
                    m.len(),
                    L::MOTIONS
                ),
            )
            .with("count", m.len())
            .with("max", L::MOTIONS),
        );
        return out;
    }
    for (k, mv) in m {
        let p = join("/motions", k);
        if !is_name(k) {
            v.err("look.schema", &p, "Names are short lowercase names.");
            continue;
        }
        if motion::PREBUILT.contains(&k.as_str()) {
            v.msgs.push(
                Message::error(
                    "look.schema",
                    &p,
                    format!("“{k}” is a built-in motion. Choose another name."),
                )
                .with("value", k),
            );
            continue;
        }
        if let Some(mo) = one_motion(v, mv, &p, k) {
            out.insert(k.clone(), mo);
        }
    }
    out
}

fn easing(v: &mut V<'_>, val: &Value, p: &str) -> Option<Easing> {
    if val.is_string() {
        return v
            .pick_value(val, p, motion::EASINGS, Some("out"))
            .map(Easing::Named);
    }
    let m = v.obj(val, p, &["steps", "cubic"])?;
    if let Some(n) = v.int(m, p, "steps", 2, 24) {
        return Some(Easing::Steps(n as u32));
    }
    if let Some(c) = m.get("cubic").and_then(Value::as_array) {
        let nums: Vec<f64> = c.iter().filter_map(Value::as_f64).collect();
        if nums.len() == 4 && c.len() == 4 {
            let x1 = nums[0].clamp(0.0, 1.0);
            let x2 = nums[2].clamp(0.0, 1.0);
            let y1 = nums[1].clamp(-1.0, 2.0);
            let y2 = nums[3].clamp(-1.0, 2.0);
            return Some(Easing::Cubic([x1, y1, x2, y2]));
        }
    }
    v.err(
        "look.schema",
        p,
        "easing is a name, {\"steps\": n} or {\"cubic\": [x1, y1, x2, y2]}.",
    );
    None
}

fn one_motion(v: &mut V<'_>, mv: &Value, p: &str, name: &str) -> Option<Motion> {
    let m = v.obj(
        mv,
        p,
        &[
            "keyframes",
            "duration",
            "delay",
            "easing",
            "iterations",
            "direction",
        ],
    )?;
    let Some(list) = m.get("keyframes").and_then(Value::as_array) else {
        v.err(
            "look.schema",
            &join(p, "keyframes"),
            "A motion needs keyframes.",
        );
        return None;
    };
    if list.len() < 2 || list.len() > L::KEYFRAMES {
        v.msgs.push(
            Message::error(
                "look.schema",
                &join(p, "keyframes"),
                format!("A motion has 2 to {} keyframes.", L::KEYFRAMES),
            )
            .with("count", list.len())
            .with("max", L::KEYFRAMES),
        );
        return None;
    }
    let iterations = match m.get("iterations") {
        None => Some(1),
        Some(Value::String(s)) if s == "loop" => None,
        Some(_) => Some(v.int(m, p, "iterations", 1, 10)? as u32),
    };
    let max_dur = if iterations.is_none() {
        120_000.0
    } else {
        20_000.0
    };
    if m.get("duration")
        .and_then(Value::as_f64)
        .is_some_and(|d| d < 0.0)
    {
        v.err(
            "look.schema",
            &join(p, "duration"),
            "duration cannot be negative.",
        );
        return None;
    }
    let mut keys = Vec::new();
    let mut last = -1.0;
    for (i, k) in list.iter().enumerate() {
        let kp = join(&join(p, "keyframes"), &i.to_string());
        let Some(km) = k.as_object() else {
            v.err("look.schema", &kp, "A keyframe is an object.");
            return None;
        };
        let at = v.num(km, &kp, "at", 0.0, 1.0, Out::Error)?;
        if at <= last {
            v.err(
                "look.schema",
                &join(&kp, "at"),
                "Keyframes go from 0 to 1 in order.",
            );
            return None;
        }
        last = at;
        let mut props = BTreeMap::new();
        let mut tint = None;
        let mut kease = None;
        for (pk, pv) in km {
            match pk.as_str() {
                "at" => {}
                "easing" => kease = easing(v, pv, &join(&kp, "easing")),
                "tint" => tint = v.color_value(pv, &join(&kp, "tint")),
                "reveal_from" => {
                    v.pick_value(
                        pv,
                        &join(&kp, "reveal_from"),
                        &["left", "right", "top", "bottom", "center", "iris"],
                        None,
                    );
                }
                "x" | "y" if pv.is_object() => {
                    let pp = join(&kp, pk);
                    if let Some(om) = v.obj(pv, &pp, &["pct"]) {
                        if let Some(n) = v.num(om, &pp, "pct", -100.0, 100.0, Out::Clamp) {
                            props.insert(format!("{pk}_pct"), n);
                        }
                    }
                }
                other if other.starts_with("x-") => {}
                other => match motion::prop(other) {
                    Some((lo, hi, _)) => {
                        if let Some(n) = v.num(km, &kp, other, lo, hi, Out::Clamp) {
                            props.insert(other.to_owned(), n);
                        }
                    }
                    None => {
                        v.msgs.push(
                            Message::note(
                                "look.unknown",
                                &join(&kp, other),
                                format!("“{other}” is not a motion property; motion “{name}” is left out."),
                            )
                            .with("field", other),
                        );
                        return None;
                    }
                },
            }
        }
        keys.push(Keyframe {
            at,
            props,
            tint,
            easing: kease,
        });
    }
    if keys.first().map(|k| k.at) != Some(0.0) || keys.last().map(|k| k.at) != Some(1.0) {
        v.err(
            "look.schema",
            &join(p, "keyframes"),
            "The first keyframe is at 0 and the last at 1.",
        );
        return None;
    }
    let mo = Motion {
        keyframes: keys,
        duration: v.numd(m, p, "duration", 80.0, max_dur, 480.0),
        delay: v.numd(m, p, "delay", 0.0, 2000.0, 0.0),
        easing: m
            .get("easing")
            .and_then(|e| easing(v, e, &join(p, "easing")))
            .unwrap_or(Easing::Named("out".into())),
        iterations,
        direction: v
            .pick(m, p, "direction", &["normal", "alternate"], None)
            .unwrap_or_else(|| "normal".into()),
    };
    flash_rules(v, &mo, p, name);
    Some(mo)
}

/// 4.5: flashes, minimum duration for loops, red flashes.
fn flash_rules(v: &mut V<'_>, mo: &Motion, p: &str, name: &str) {
    let lum = ["opacity", "brightness", "tint_alpha", "glow", "reveal"];
    let touches = mo.keyframes.iter().any(|k| {
        lum.iter().any(|x| k.props.contains_key(*x))
            || k.props.get("scale").is_some_and(|s| *s > 1.5)
    });
    if !touches {
        return;
    }
    let n = motion::flashes_per_second(mo);
    if n > L::FLASHES_PER_SECOND {
        v.msgs.push(
            Message::error(
                "look.flash",
                p,
                format!(
                    "Motion “{name}” flashes {n} times a second. The limit is {}.",
                    L::FLASHES_PER_SECOND
                ),
            )
            .with("motion", name)
            .with("count", n),
        );
        v.dropped_motions.insert(name.to_owned());
        return;
    }
    if mo.iterations.is_none() && mo.duration < 1000.0 {
        v.msgs.push(
            Message::error(
                "look.flash",
                &join(p, "duration"),
                format!("Motion “{name}” changes brightness in a loop faster than once a second."),
            )
            .with("motion", name),
        );
        v.dropped_motions.insert(name.to_owned());
        return;
    }
    // Red flashes: saturated red in loops with opacity changes above 0.2.
    let red = mo
        .keyframes
        .iter()
        .any(|k| matches!(k.tint, Some(ColorRef::Hex(c)) if c.is_saturated_red()));
    if red && mo.iterations.is_none() {
        let a: Vec<f64> = mo
            .keyframes
            .iter()
            .filter_map(|k| k.props.get("tint_alpha").copied())
            .collect();
        let span =
            a.iter().copied().fold(f64::MIN, f64::max) - a.iter().copied().fold(f64::MAX, f64::min);
        if a.len() >= 2 && span > 0.2 {
            v.msgs.push(
                Message::error(
                    "look.flash",
                    p,
                    format!("Motion “{name}” pulses saturated red. Keep the change under 0.2."),
                )
                .with("motion", name),
            );
            v.dropped_motions.insert(name.to_owned());
        }
    }
}

fn border(v: &mut V<'_>, b: &Value, bp: &str) -> Option<Border> {
    let bm = v.obj(b, bp, &["color", "width", "alpha"])?;
    Some(Border {
        color: v
            .color(bm, bp, "color")
            .unwrap_or(ColorRef::Role("line".into())),
        width: v.numd(bm, bp, "width", 0.0, 4.0, 1.0),
        alpha: v.numd(bm, bp, "alpha", 0.0, 1.0, 1.0),
    })
}

/// Appearance of a button in one state.
fn button_face(v: &mut V<'_>, m: &Map<String, Value>, p: &str) -> ButtonFace {
    let mut f = ButtonFace::default();
    if let Some(x) = m.get("fills") {
        let fp = join(p, "fills");
        let list = fill_list(v, x, &fp, "button");
        if list
            .iter()
            .any(|f| matches!(f, Fill::Image { .. } | Fill::Pattern { .. }))
        {
            v.err(
                "look.schema",
                &fp,
                "Buttons take colour, gradient and slice fills.",
            );
        }
        f.fills = Some(list);
    }
    if let Some(b) = m.get("border") {
        f.border = border(v, b, &join(p, "border"));
    }
    if let Some(sh) = m.get("shadow") {
        let sp = join(p, "shadow");
        match sh.as_str() {
            Some("none") => f.shadow = Some("none".into()),
            Some(n) if v.shadows.contains(n) => f.shadow = Some(n.to_owned()),
            Some(n) if is_name(n) => v.msgs.push(
                Message::error(
                    "look.schema",
                    &sp,
                    format!("The shadow “{n}” is not defined in shape.shadows."),
                )
                .with("value", n),
            ),
            _ => v.err(
                "look.css_like",
                &sp,
                "shadow is the name of a shadow from shape.shadows.",
            ),
        }
    }
    if let Some(g) = m.get("glow") {
        let gp = join(p, "glow");
        if g.as_str() == Some("none") {
            f.glow = Some(Glow {
                color: ColorRef::Role("accent".into()),
                size: 0.0,
                alpha: 0.0,
            });
        } else if let Some(gm) = v.obj(g, &gp, &["color", "size", "alpha"]) {
            f.glow = Some(Glow {
                color: v
                    .color(gm, &gp, "color")
                    .unwrap_or(ColorRef::Role("accent".into())),
                size: v.numd(gm, &gp, "size", 0.0, 24.0, 12.0),
                alpha: v.numd(gm, &gp, "alpha", 0.0, 0.8, 0.5),
            });
        }
    }
    match m.get("text") {
        None => {}
        Some(Value::String(t)) if t == "auto" => {}
        Some(t) => f.text = v.color_value(t, &join(p, "text")),
    }
    f
}

/// Button styles (change 2027-01-K2): appearance only; the client draws the label, price,
/// progress and states with its own font.
fn buttons(v: &mut V<'_>, val: &Value) -> BTreeMap<String, ButtonStyle> {
    let mut out = BTreeMap::new();
    let Some(m) = v.obj(val, "/buttons", BUTTON_KINDS) else {
        return out;
    };
    for (k, b) in m {
        if !BUTTON_KINDS.contains(&k.as_str()) {
            continue;
        }
        let p = join("/buttons", k);
        let Some(bm) = v.obj(
            b,
            &p,
            &[
                "fills",
                "border",
                "shadow",
                "glow",
                "text",
                "radius",
                "mask",
                "case",
                "tracking",
                "padding",
                "min_height",
                "motion",
                "hover",
                "press",
                "disabled",
                "busy",
            ],
        ) else {
            continue;
        };
        let face = button_face(v, bm, &p);
        let min_height = match v.num(bm, &p, "min_height", 0.0, 1000.0, Out::Error) {
            Some(n) if n < L::BUTTON_MIN_H => {
                v.note(
                    "look.clamped",
                    &join(&p, "min_height"),
                    format!(
                        "Buttons are at least {} px high. Clients use {}.",
                        fmt(L::BUTTON_MIN_H),
                        fmt(L::BUTTON_MIN_H)
                    ),
                );
                Some(L::BUTTON_MIN_H)
            }
            Some(n) if n > L::BUTTON_MAX_H => {
                v.note(
                    "look.clamped",
                    &join(&p, "min_height"),
                    format!(
                        "{} is outside {} to {}. Clients use {}.",
                        fmt(n),
                        fmt(L::BUTTON_MIN_H),
                        fmt(L::BUTTON_MAX_H),
                        fmt(L::BUTTON_MAX_H)
                    ),
                );
                Some(L::BUTTON_MAX_H)
            }
            x => x,
        };
        let mut states = BTreeMap::new();
        for st in BUTTON_STATES {
            let Some(sv) = bm.get(*st) else { continue };
            let sp = join(&p, st);
            if let Some(sm) = v.obj(sv, &sp, &["fills", "border", "shadow", "glow", "text"]) {
                let f = button_face(v, sm, &sp);
                states.insert((*st).to_owned(), f);
            }
        }
        out.insert(
            k.clone(),
            ButtonStyle {
                face,
                radius: v.pick(bm, &p, "radius", RADII, None),
                mask: v
                    .pick(bm, &p, "mask", BUTTON_MASKS, Some("pill"))
                    .unwrap_or_else(|| {
                        if bm.contains_key("radius") {
                            "round".into()
                        } else {
                            "pill".into()
                        }
                    }),
                case: v
                    .pick(bm, &p, "case", &["none", "upper", "small_caps"], None)
                    .unwrap_or_else(|| "none".into()),
                tracking: v.numd(bm, &p, "tracking", -0.02, 0.2, 0.0),
                padding: v.num(bm, &p, "padding", 8.0, 40.0, Out::Clamp),
                min_height,
                motion: v
                    .pick(bm, &p, "motion", BUTTON_MOTIONS, Some("none"))
                    .unwrap_or_else(|| "none".into()),
                states,
            },
        );
    }
    out
}

fn product(v: &mut V<'_>, val: &Value) -> ProductSpec {
    let mut out = ProductSpec::default();
    let Some(m) = v.obj(val, "/product", &["header", "gallery"]) else {
        return out;
    };
    if let Some(h) = m.get("header") {
        let p = "/product/header";
        if let Some(hm) = v.obj(
            h,
            p,
            &["arrange", "surface", "title", "backdrop", "backdrop_dim"],
        ) {
            out.arrange = v
                .pick(hm, p, "arrange", ARRANGES, Some("plain"))
                .unwrap_or_else(|| "plain".into());
            out.title = v
                .pick(hm, p, "title", &["text", "logo_or_text"], None)
                .unwrap_or_else(|| "text".into());
            if let Some(b) = hm.get("backdrop") {
                match b.as_str() {
                    Some("none") | Some("item") => {
                        out.backdrop = b.as_str().unwrap_or("none").to_owned()
                    }
                    Some(_) => {
                        if let Some(a) = v.asset_ref(b, &join(p, "backdrop"), &["image"]) {
                            out.backdrop = a;
                        }
                    }
                    None => v.err(
                        "look.schema",
                        &join(p, "backdrop"),
                        "backdrop is none, item or an image key.",
                    ),
                }
            }
            out.backdrop_dim = v.numd(hm, p, "backdrop_dim", 0.0, 0.8, 0.35);
            if let Some(s) = hm.get("surface").and_then(Value::as_str) {
                if s != "product_header" {
                    v.note(
                        "look.unknown",
                        &join(p, "surface"),
                        "The product header always uses the surface product_header.",
                    );
                }
            }
        }
    }
    if let Some(g) = m.get("gallery") {
        let p = "/product/gallery";
        if let Some(gm) = v.obj(g, p, &["radius", "tile"]) {
            out.gallery_radius = v.pick(gm, p, "radius", RADII, None);
        }
    }
    out
}

/// Videos a look actually uses (at most 2).
fn referenced_videos(v: &mut V<'_>, l: &Look) {
    let mut keys = BTreeSet::new();
    let mut scan = |ls: &[Layer]| {
        for x in ls {
            if x.kind == "video" {
                if let Some(a) = &x.asset {
                    keys.insert(a.clone());
                }
            }
        }
    };
    for s in l.surfaces.values() {
        scan(&s.layers);
    }
    for s in l.styles.values() {
        scan(&s.layers);
        if let Some(sf) = &s.surface {
            scan(&sf.layers);
        }
    }
    if keys.len() > L::VIDEOS {
        v.msgs.push(
            Message::error(
                "look.budget.count",
                "",
                format!(
                    "The look shows {} videos. The limit is {}.",
                    keys.len(),
                    L::VIDEOS
                ),
            )
            .with("count", keys.len())
            .with("max", L::VIDEOS),
        );
    }
}

/// Budgets from the file table (7.3).
fn budgets(v: &mut V<'_>, l: &Look) {
    let mut bytes = 0u64;
    let mut pixels = 0u64;
    let mut largest: Option<(&str, u64)> = None;
    let mut fonts = 0;
    for (k, a) in &l.assets {
        if a.kind == "video" {
            continue;
        }
        bytes += a.bytes;
        if largest.is_none_or(|(_, b)| a.bytes > b) {
            largest = Some((k, a.bytes));
        }
        if let (Some(w), Some(h)) = (a.w, a.h) {
            pixels += u64::from(w) * u64::from(h) * u64::from(a.frames.unwrap_or(1));
        }
        if a.kind == "font" {
            fonts += 1;
        }
    }
    if bytes > L::ASSET_BYTES {
        let (k, b) = largest.unwrap_or(("", 0));
        v.msgs.push(
            Message::error(
                "look.budget.bytes",
                "/assets",
                format!(
                    "Images and fonts add up to {}. The limit is 16 MB. Largest: {k} ({}).",
                    human(bytes),
                    human(b)
                ),
            )
            .with("bytes", bytes)
            .with("largest", k),
        );
    }
    if pixels > L::ASSET_PIXELS {
        v.msgs.push(
            Message::error(
                "look.budget.pixels",
                "/assets",
                format!(
                    "Images add up to {} megapixels. The limit is 96.",
                    pixels / 1_000_000
                ),
            )
            .with("megapixels", pixels / 1_000_000),
        );
    }
    if fonts > L::FONTS {
        v.msgs.push(
            Message::error(
                "look.budget.count",
                "/assets",
                format!("The look has {fonts} fonts. The limit is {}.", L::FONTS),
            )
            .with("count", fonts)
            .with("max", L::FONTS),
        );
    }
}
