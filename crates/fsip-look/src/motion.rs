//! Motion (4): allowed properties, predefined motions, easing, springs
//! as keyframes and the computed flash check for keyframes (4.5).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{Easing, Keyframe, Motion};

/// Property: name, minimum, maximum, expensive?
pub const PROPS: &[(&str, f64, f64, bool)] = &[
    ("x", -400.0, 400.0, false),
    ("y", -400.0, 400.0, false),
    ("x_pct", -100.0, 100.0, false),
    ("y_pct", -100.0, 100.0, false),
    ("scale", 0.0, 3.0, false),
    ("scale_x", 0.0, 3.0, false),
    ("scale_y", 0.0, 3.0, false),
    ("rotate", -360.0, 360.0, false),
    ("skew_x", -20.0, 20.0, false),
    ("skew_y", -20.0, 20.0, false),
    ("tilt_x", -12.0, 12.0, false),
    ("tilt_y", -12.0, 12.0, false),
    ("opacity", 0.0, 1.0, false),
    ("blur", 0.0, 16.0, true),
    ("brightness", 0.5, 1.5, true),
    ("saturate", 0.0, 2.0, true),
    ("tint_alpha", 0.0, 1.0, true),
    ("glow", 0.0, 1.0, true),
    ("reveal", 0.0, 1.0, true),
    ("draw", 0.0, 1.0, true),
    ("shift", 0.0, 1.0, false),
];

/// Limits of a property.
pub fn prop(name: &str) -> Option<(f64, f64, bool)> {
    PROPS
        .iter()
        .find(|(n, ..)| *n == name)
        .map(|(_, lo, hi, e)| (*lo, *hi, *e))
}

/// Named easings.
pub const EASINGS: &[&str] = &[
    "linear",
    "in",
    "out",
    "in_out",
    "in_out_sine",
    "out_back",
    "out_expo",
    "spring_soft",
    "spring_bouncy",
];

/// Triggers.
pub const TRIGGERS: &[&str] = &[
    "enter", "in_view", "scroll", "hover", "press", "loop", "pointer",
];

/// The client's predefined motions (4.1). A custom entry with the same name
/// is an error.
pub const PREBUILT: &[&str] = &[
    "fade",
    "rise",
    "drop",
    "slide_l",
    "slide_r",
    "zoom_in",
    "zoom_out",
    "pop",
    "blur_in",
    "wipe_l",
    "wipe_r",
    "iris",
    "float",
    "sway",
    "spin_slow",
    "breathe",
    "lift",
    "tilt",
    "glow",
    "sheen",
    "zoom_art",
];

fn kf(at: f64, props: &[(&str, f64)]) -> Keyframe {
    Keyframe {
        at,
        props: props.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
        tint: None,
        easing: None,
    }
}

fn mo(keys: Vec<Keyframe>, duration: f64, easing: &str, loop_: bool, alt: bool) -> Motion {
    Motion {
        keyframes: keys,
        duration,
        delay: 0.0,
        easing: Easing::Named(easing.to_owned()),
        iterations: if loop_ { None } else { Some(1) },
        direction: if alt { "alternate" } else { "normal" }.to_owned(),
    }
}

/// Definition of a predefined motion.
pub fn prebuilt(name: &str) -> Option<Motion> {
    Some(match name {
        "fade" => mo(
            vec![kf(0.0, &[("opacity", 0.0)]), kf(1.0, &[("opacity", 1.0)])],
            320.0,
            "out",
            false,
            false,
        ),
        "rise" => mo(
            vec![
                kf(0.0, &[("opacity", 0.0), ("y", 24.0)]),
                kf(1.0, &[("opacity", 1.0), ("y", 0.0)]),
            ],
            480.0,
            "out",
            false,
            false,
        ),
        "drop" => mo(
            vec![
                kf(0.0, &[("opacity", 0.0), ("y", -24.0)]),
                kf(1.0, &[("opacity", 1.0), ("y", 0.0)]),
            ],
            480.0,
            "out",
            false,
            false,
        ),
        "slide_l" => mo(
            vec![
                kf(0.0, &[("opacity", 0.0), ("x", 32.0)]),
                kf(1.0, &[("opacity", 1.0), ("x", 0.0)]),
            ],
            480.0,
            "out",
            false,
            false,
        ),
        "slide_r" => mo(
            vec![
                kf(0.0, &[("opacity", 0.0), ("x", -32.0)]),
                kf(1.0, &[("opacity", 1.0), ("x", 0.0)]),
            ],
            480.0,
            "out",
            false,
            false,
        ),
        "zoom_in" => mo(
            vec![
                kf(0.0, &[("opacity", 0.0), ("scale", 0.92)]),
                kf(1.0, &[("opacity", 1.0), ("scale", 1.0)]),
            ],
            420.0,
            "out",
            false,
            false,
        ),
        "zoom_out" => mo(
            vec![
                kf(0.0, &[("opacity", 0.0), ("scale", 1.06)]),
                kf(1.0, &[("opacity", 1.0), ("scale", 1.0)]),
            ],
            420.0,
            "out",
            false,
            false,
        ),
        "pop" => mo(
            vec![
                kf(0.0, &[("opacity", 0.0), ("scale", 0.9)]),
                kf(1.0, &[("opacity", 1.0), ("scale", 1.0)]),
            ],
            420.0,
            "out_back",
            false,
            false,
        ),
        "blur_in" => mo(
            vec![
                kf(0.0, &[("opacity", 0.0), ("blur", 8.0)]),
                kf(1.0, &[("opacity", 1.0), ("blur", 0.0)]),
            ],
            520.0,
            "out",
            false,
            false,
        ),
        "wipe_l" => mo(
            vec![kf(0.0, &[("reveal", 0.0)]), kf(1.0, &[("reveal", 1.0)])],
            600.0,
            "in_out",
            false,
            false,
        ),
        "wipe_r" => mo(
            vec![kf(0.0, &[("reveal", 0.0)]), kf(1.0, &[("reveal", 1.0)])],
            600.0,
            "in_out",
            false,
            false,
        ),
        "iris" => mo(
            vec![kf(0.0, &[("reveal", 0.0)]), kf(1.0, &[("reveal", 1.0)])],
            700.0,
            "in_out",
            false,
            false,
        ),
        "float" => mo(
            vec![kf(0.0, &[("y", -6.0)]), kf(1.0, &[("y", 6.0)])],
            6000.0,
            "in_out_sine",
            true,
            true,
        ),
        "sway" => mo(
            vec![kf(0.0, &[("rotate", -2.0)]), kf(1.0, &[("rotate", 2.0)])],
            5000.0,
            "in_out_sine",
            true,
            true,
        ),
        "spin_slow" => mo(
            vec![kf(0.0, &[("rotate", 0.0)]), kf(1.0, &[("rotate", 360.0)])],
            60_000.0,
            "linear",
            true,
            false,
        ),
        "breathe" => mo(
            vec![kf(0.0, &[("scale", 1.0)]), kf(1.0, &[("scale", 1.04)])],
            4000.0,
            "in_out_sine",
            true,
            true,
        ),
        "lift" => mo(
            vec![kf(0.0, &[("y", 0.0)]), kf(1.0, &[("y", -4.0)])],
            200.0,
            "out",
            false,
            false,
        ),
        "tilt" => mo(
            vec![kf(0.0, &[("tilt_x", 0.0)]), kf(1.0, &[("tilt_x", 4.0)])],
            220.0,
            "out",
            false,
            false,
        ),
        "glow" => mo(
            vec![kf(0.0, &[("glow", 0.0)]), kf(1.0, &[("glow", 1.0)])],
            240.0,
            "out",
            false,
            false,
        ),
        "sheen" => mo(
            vec![kf(0.0, &[("shift", 0.0)]), kf(1.0, &[("shift", 1.0)])],
            700.0,
            "in_out",
            false,
            false,
        ),
        "zoom_art" => mo(
            vec![kf(0.0, &[("scale", 1.0)]), kf(1.0, &[("scale", 1.05)])],
            300.0,
            "out",
            false,
            false,
        ),
        _ => return None,
    })
}

/// Resolved keyframe for the UI: position, values, cubic easing up to the
/// next keyframe (or steps).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyView {
    /// Position 0…1.
    pub offset: f64,
    /// Values.
    pub props: BTreeMap<String, f64>,
    /// Cubic easing `[x1, y1, x2, y2]` up to the next keyframe.
    pub cubic: Option<[f64; 4]>,
    /// Steps up to the next keyframe.
    pub steps: Option<u32>,
}

/// Motion for the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionView {
    /// Keyframes (springs are already converted to keyframes).
    pub keys: Vec<KeyView>,
    /// Duration ms.
    pub duration: f64,
    /// Delay ms.
    pub delay: f64,
    /// Repetitions, 0 = loop.
    pub iterations: u32,
    /// Back and forth.
    pub alternate: bool,
    /// Contains expensive properties.
    pub expensive: bool,
}

/// Cubic curve of a named easing.
pub fn cubic(name: &str) -> Option<[f64; 4]> {
    Some(match name {
        "linear" => [0.0, 0.0, 1.0, 1.0],
        "in" => [0.42, 0.0, 1.0, 1.0],
        "out" => [0.0, 0.0, 0.58, 1.0],
        "in_out" => [0.42, 0.0, 0.58, 1.0],
        "in_out_sine" => [0.37, 0.0, 0.63, 1.0],
        "out_back" => [0.34, 1.56, 0.64, 1.0],
        "out_expo" => [0.16, 1.0, 0.3, 1.0],
        _ => return None,
    })
}

/// Spring as a function 0…1 → progress (damped oscillation).
fn spring(name: &str, t: f64) -> f64 {
    let (zeta, omega): (f64, f64) = if name == "spring_bouncy" {
        (0.35, 14.0)
    } else {
        (0.7, 11.0)
    };
    let wd = omega * (1.0 - zeta * zeta).sqrt();
    1.0 - (-zeta * omega * t).exp() * ((wd * t).cos() + zeta * omega / wd * (wd * t).sin())
}

fn bezier_y(c: [f64; 4], x: f64) -> f64 {
    // Solve x(t) = x by bisection, then y(t).
    let f = |a: f64, b: f64, t: f64| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if f(c[0], c[2], mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    f(c[1], c[3], (lo + hi) / 2.0)
}

/// Progress of an easing at `x` (0…1).
pub fn progress(e: &Easing, x: f64) -> f64 {
    match e {
        Easing::Named(n) if n.starts_with("spring") => spring(n, x),
        Easing::Named(n) => bezier_y(cubic(n).unwrap_or([0.0, 0.0, 0.58, 1.0]), x),
        Easing::Steps(n) => {
            let n = f64::from((*n).max(1));
            (x * n).floor().min(n) / n
        }
        Easing::Cubic(c) => bezier_y(*c, x),
    }
}

/// Value of a property at rest.
pub fn rest(name: &str) -> f64 {
    match name {
        "scale" | "scale_x" | "scale_y" | "opacity" | "brightness" | "saturate" | "reveal"
        | "draw" => 1.0,
        _ => 0.0,
    }
}

/// Value of a property at time `p` (0…1) within one loop.
pub fn sample(m: &Motion, name: &str, p: f64) -> f64 {
    let keys = &m.keyframes;
    let val = |k: &Keyframe| k.props.get(name).copied();
    // Missing values take the last known one (or the rest value).
    let mut prev: Option<(f64, f64, &Keyframe)> = None;
    let mut last = rest(name);
    for k in keys {
        let v = val(k).unwrap_or(last);
        if k.at >= p {
            if let Some((pa, pv, pk)) = prev {
                let span = (k.at - pa).max(1e-9);
                let e = pk.easing.as_ref().unwrap_or(&m.easing);
                return pv + (v - pv) * progress(e, (p - pa) / span);
            }
            return v;
        }
        last = v;
        prev = Some((k.at, v, k));
    }
    last
}

/// Converts a motion into keyframes for the UI (springs as 16 keyframes
/// per segment, so all WebViews show the same).
pub fn view(m: &Motion) -> MotionView {
    let mut keys = Vec::new();
    let names: Vec<String> = {
        let mut s: Vec<String> = m
            .keyframes
            .iter()
            .flat_map(|k| k.props.keys().cloned())
            .collect();
        s.sort();
        s.dedup();
        s
    };
    let full = |p: f64| -> BTreeMap<String, f64> {
        names.iter().map(|n| (n.clone(), sample(m, n, p))).collect()
    };
    for (i, k) in m.keyframes.iter().enumerate() {
        let e = k.easing.as_ref().unwrap_or(&m.easing);
        let next = m.keyframes.get(i + 1);
        match (e, next) {
            (Easing::Named(n), Some(nx)) if n.starts_with("spring") => {
                for j in 0..16 {
                    let p = k.at + (nx.at - k.at) * f64::from(j) / 16.0;
                    keys.push(KeyView {
                        offset: p,
                        props: full(p),
                        cubic: Some([0.0, 0.0, 1.0, 1.0]),
                        steps: None,
                    });
                }
            }
            _ => keys.push(KeyView {
                offset: k.at,
                props: full(k.at),
                cubic: match e {
                    Easing::Named(n) => cubic(n),
                    Easing::Cubic(c) => Some(*c),
                    Easing::Steps(_) => None,
                },
                steps: match e {
                    Easing::Steps(s) => Some(*s),
                    _ => None,
                },
            }),
        }
    }
    MotionView {
        keys,
        duration: m.duration,
        delay: m.delay,
        iterations: m.iterations.unwrap_or(0),
        alternate: m.direction == "alternate",
        expensive: names.iter().any(|n| prop(n).is_some_and(|(_, _, e)| e)),
    }
}

/// Highest number of flashes (pairs of opposing changes) in any
/// one-second window, for a motion with luminance-affecting
/// properties (4.5). Computes over up to 4 s of runtime.
pub fn flashes_per_second(m: &Motion) -> usize {
    let props = [
        "opacity",
        "brightness",
        "tint_alpha",
        "glow",
        "reveal",
        "scale",
    ];
    let mut worst = 0;
    let iters = m.iterations.map_or(8.0, f64::from);
    let dur = m.duration.max(1.0);
    let total = (dur * iters).min(4000.0);
    let step = 5.0; // ms
    for name in props {
        if !m.keyframes.iter().any(|k| k.props.contains_key(name)) {
            continue;
        }
        if name == "scale"
            && !m
                .keyframes
                .iter()
                .any(|k| k.props.get("scale").is_some_and(|v| *v > 1.5))
        {
            continue;
        }
        // Value over time (with direction and repetition).
        let at = |t: f64| {
            let cycle = (t / dur).floor();
            let mut p = (t - cycle * dur) / dur;
            if m.direction == "alternate" && (cycle as i64) % 2 == 1 {
                p = 1.0 - p;
            }
            sample(m, name, p)
        };
        // Look for turning points with an amplitude ≥ 0.1.
        let mut extremes: Vec<(f64, f64)> = Vec::new();
        let mut t = 0.0;
        let mut dir = 0i8;
        let mut anchor = (0.0, at(0.0));
        let mut prev = anchor.1;
        while t <= total {
            let v = at(t);
            let d = if v > prev + 1e-9 {
                1
            } else if v < prev - 1e-9 {
                -1
            } else {
                0
            };
            if d != 0 && dir != 0 && d != dir {
                // Turning point at t - step.
                let turn = (t - step, prev);
                if (turn.1 - anchor.1).abs() >= 0.1 {
                    extremes.push(turn);
                    anchor = turn;
                }
            }
            if d != 0 {
                dir = d;
            }
            prev = v;
            t += step;
        }
        // Every back-and-forth motion = two turning points = one flash.
        for (i, (t0, _)) in extremes.iter().enumerate() {
            let n = extremes[i..]
                .iter()
                .take_while(|(t1, _)| *t1 - *t0 < 1000.0)
                .count();
            worst = worst.max(n / 2);
        }
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blink(duration: f64) -> Motion {
        Motion {
            keyframes: vec![
                kf(0.0, &[("opacity", 1.0)]),
                kf(0.5, &[("opacity", 0.0)]),
                kf(1.0, &[("opacity", 1.0)]),
            ],
            duration,
            delay: 0.0,
            easing: Easing::Named("linear".into()),
            iterations: None,
            direction: "normal".into(),
        }
    }

    #[test]
    fn flash_counts() {
        // 2/s, 3/s allowed; 4/s not (P-7).
        assert!(flashes_per_second(&blink(500.0)) <= 3);
        assert!(flashes_per_second(&blink(334.0)) <= 3);
        assert!(flashes_per_second(&blink(250.0)) > 3);
        assert!(flashes_per_second(&blink(100.0)) > 3);
        // A small amplitude does not count.
        let mut m = blink(100.0);
        m.keyframes[1].props.insert("opacity".into(), 0.95);
        assert_eq!(flashes_per_second(&m), 0);
    }

    #[test]
    fn prebuilt_are_calm() {
        for n in PREBUILT {
            let m = prebuilt(n).unwrap_or_else(|| blink(1000.0));
            assert!(flashes_per_second(&m) <= 3, "{n}");
        }
    }

    #[test]
    fn spring_becomes_keys() {
        let mut m = blink(800.0);
        m.easing = Easing::Named("spring_bouncy".into());
        let v = view(&m);
        assert!(v.keys.len() >= 32);
        assert!(v.keys.iter().all(|k| k.offset >= 0.0 && k.offset <= 1.0));
    }
}
