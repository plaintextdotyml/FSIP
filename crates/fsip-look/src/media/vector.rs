//! Custom vector format `application/vnd.fsip.vector+json` (3.4): only paths with
//! `M`, `L`, `Q`, `C`, `Z`, fills and strokes; no text, no images, no
//! filters, no references. The client draws it itself.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::limits as L;
use crate::model::{ColorRef, PathCmd, ROLES};
use crate::msg::Message;

use super::Prepared;

/// Stroke.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    /// Color.
    pub color: ColorRef,
    /// Width 0.25…64.
    pub width: f64,
    /// `butt`, `round`, `square`.
    pub cap: String,
    /// `miter`, `round`, `bevel`.
    pub join: String,
    /// Opacity.
    pub alpha: f64,
    /// Dash pattern.
    pub dash: Vec<f64>,
}

/// Path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VPath {
    /// ID for motion.
    pub id: Option<String>,
    /// Commands.
    pub d: Vec<PathCmd>,
    /// Fill color.
    pub fill: Option<ColorRef>,
    /// Fill opacity.
    pub alpha: f64,
    /// `nonzero` or `evenodd`.
    pub rule: String,
    /// Stroke.
    pub stroke: Option<Stroke>,
}

/// Checked vector graphic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vector {
    /// Width, height.
    pub view: [f64; 2],
    /// Paths.
    pub paths: Vec<VPath>,
}

fn color(v: &Value) -> Option<ColorRef> {
    let s = v.as_str()?;
    crate::color::Rgb::parse(s)
        .map(ColorRef::Hex)
        .or_else(|| ROLES.contains(&s).then(|| ColorRef::Role(s.to_owned())))
}

/// Reads and checks a vector graphic.
pub fn parse(bytes: &[u8]) -> Result<Vector, String> {
    let v = crate::json::parse(bytes).map_err(|e| e.to_string())?;
    let o = v.as_object().ok_or("not an object")?;
    for k in o.keys() {
        if !matches!(k.as_str(), "vector" | "view" | "paths") {
            return Err(format!("“{k}” is not part of the vector format"));
        }
    }
    if o.get("vector").and_then(Value::as_u64) != Some(1) {
        return Err("vector must be 1".into());
    }
    let view = o
        .get("view")
        .and_then(Value::as_array)
        .ok_or("view is missing")?;
    let (w, h) = match (
        view.first().and_then(Value::as_f64),
        view.get(1).and_then(Value::as_f64),
    ) {
        (Some(w), Some(h))
            if view.len() == 2 && (1.0..=4096.0).contains(&w) && (1.0..=4096.0).contains(&h) =>
        {
            (w, h)
        }
        _ => return Err("view is two numbers from 1 to 4096".into()),
    };
    let paths = o
        .get("paths")
        .and_then(Value::as_array)
        .ok_or("paths is missing")?;
    if paths.len() > L::VECTOR_PATHS {
        return Err(format!("at most {} paths", L::VECTOR_PATHS));
    }
    let mut segments = 0;
    let mut out = Vec::new();
    for p in paths {
        let po = p.as_object().ok_or("a path is an object")?;
        for k in po.keys() {
            if !matches!(
                k.as_str(),
                "id" | "d" | "fill" | "alpha" | "rule" | "stroke"
            ) {
                return Err(format!("“{k}” is not part of a path"));
            }
        }
        let id = match po.get("id") {
            None => None,
            Some(Value::String(s)) if crate::check::is_name(s) => Some(s.clone()),
            Some(_) => return Err("id is a short lowercase name".into()),
        };
        let d = po
            .get("d")
            .and_then(Value::as_array)
            .ok_or("d is missing")?;
        let mut cmds = Vec::new();
        for c in d {
            let a = c.as_array().ok_or("a command is a list")?;
            let op = a.first().and_then(Value::as_str).ok_or("command")?;
            let need = match op {
                "M" | "L" => 2,
                "Q" => 4,
                "C" => 6,
                "Z" => 0,
                _ => return Err("commands are M, L, Q, C, Z".into()),
            };
            if a.len() != need + 1 {
                return Err(format!("{op} takes {need} numbers"));
            }
            let mut pts = Vec::new();
            for (i, x) in a.iter().skip(1).enumerate() {
                let n = x.as_f64().ok_or("coordinates are numbers")?;
                let lim = if i % 2 == 0 { w } else { h };
                if !(-lim..=2.0 * lim).contains(&n) {
                    return Err("a coordinate is outside the allowed area".into());
                }
                pts.push(n);
            }
            cmds.push(PathCmd {
                op: op.chars().next().unwrap_or('Z'),
                pts,
            });
            segments += 1;
        }
        if segments > L::VECTOR_SEGMENTS {
            return Err(format!("at most {} segments", L::VECTOR_SEGMENTS));
        }
        if cmds.first().map(|c| c.op) != Some('M') {
            return Err("a path starts with M".into());
        }
        let fill = match po.get("fill") {
            None => None,
            Some(f) => Some(color(f).ok_or("fill is #rrggbb or a palette role")?),
        };
        let stroke = match po.get("stroke") {
            None => None,
            Some(s) => {
                let so = s.as_object().ok_or("stroke is an object")?;
                let dash: Vec<f64> = so
                    .get("dash")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_f64)
                            .filter(|x| (0.0..=4096.0).contains(x))
                            .take(8)
                            .collect()
                    })
                    .unwrap_or_default();
                Some(Stroke {
                    color: so.get("color").and_then(color).ok_or("stroke colour")?,
                    width: so
                        .get("width")
                        .and_then(Value::as_f64)
                        .unwrap_or(1.0)
                        .clamp(0.25, 64.0),
                    cap: match so.get("cap").and_then(Value::as_str) {
                        Some(c @ ("butt" | "round" | "square")) => c.to_owned(),
                        _ => "butt".into(),
                    },
                    join: match so.get("join").and_then(Value::as_str) {
                        Some(c @ ("miter" | "round" | "bevel")) => c.to_owned(),
                        _ => "miter".into(),
                    },
                    alpha: so
                        .get("alpha")
                        .and_then(Value::as_f64)
                        .unwrap_or(1.0)
                        .clamp(0.0, 1.0),
                    dash,
                })
            }
        };
        out.push(VPath {
            id,
            d: cmds,
            fill,
            alpha: po
                .get("alpha")
                .and_then(Value::as_f64)
                .unwrap_or(1.0)
                .clamp(0.0, 1.0),
            rule: match po.get("rule").and_then(Value::as_str) {
                Some("evenodd") => "evenodd".into(),
                _ => "nonzero".into(),
            },
            stroke,
        });
    }
    Ok(Vector {
        view: [w, h],
        paths: out,
    })
}

/// Checks a vector asset.
pub fn check(key: &str, bytes: &[u8]) -> Result<Prepared, Vec<Message>> {
    let v = parse(bytes).map_err(|why| {
        vec![
            Message::error(
                "look.asset.broken",
                &format!("/assets/{key}"),
                format!("{key}: {why}."),
            )
            .with("key", key)
            .with("reason", why),
        ]
    })?;
    let data = serde_json::to_vec(&v).map_err(|e| {
        vec![Message::error(
            "look.asset.broken",
            &format!("/assets/{key}"),
            e.to_string(),
        )]
    })?;
    Ok(Prepared {
        grid: None,
        mime: "application/vnd.fsip.vector+json".into(),
        data,
        still: None,
        luma: None,
        alpha_max: 1.0,
        flash_blocked: false,
        size: Some([v.view[0] as u32, v.view[1] as u32]),
        messages: Vec::new(),
    })
}
