//! Flash check for frame sequences (3.2, 3.3; WCAG 2.3.1): pairs of opposing
//! luminance changes and saturated red changes over more than a quarter of the
//! image, counted per arbitrary one-second window.

use serde::{Deserialize, Serialize};

/// Grid every frame is scaled down to for the check.
pub const GRID: usize = 4;

/// One frame of the sequence: time and, per cell, relative luminance and whether
/// the cell is saturated red.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Time in ms since start.
    pub t: f64,
    /// Luminance per cell (row by row, `GRID`×`GRID`).
    pub luma: Vec<f64>,
    /// Saturated red per cell.
    pub red: Vec<bool>,
}

/// Scales an RGBA image down to the check grid.
pub fn sample_rgba(t: f64, w: u32, h: u32, rgba: &[u8]) -> Sample {
    let (w, h) = (w as usize, h as usize);
    let mut sum = [0.0f64; GRID * GRID];
    let mut r_sum = [0.0f64; GRID * GRID];
    let mut g_sum = [0.0f64; GRID * GRID];
    let mut b_sum = [0.0f64; GRID * GRID];
    let mut n = [0u32; GRID * GRID];
    let step = ((w * h) / 20_000).max(1);
    let mut i = 0;
    while i < w * h {
        let x = i % w;
        let y = i / w;
        let cell = (y * GRID / h.max(1)).min(GRID - 1) * GRID + (x * GRID / w.max(1)).min(GRID - 1);
        if let Some(px) = rgba.get(i * 4..i * 4 + 4) {
            let a = f64::from(px[3]) / 255.0;
            let c = [px[0], px[1], px[2]].map(|v| crate::color::lin(f64::from(v) / 255.0) * a);
            if let (Some(s), Some(r), Some(g), Some(b), Some(k)) = (
                sum.get_mut(cell),
                r_sum.get_mut(cell),
                g_sum.get_mut(cell),
                b_sum.get_mut(cell),
                n.get_mut(cell),
            ) {
                *s += 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                *r += c[0];
                *g += c[1];
                *b += c[2];
                *k += 1;
            }
        }
        i += step;
    }
    let mut luma = Vec::with_capacity(GRID * GRID);
    let mut red = Vec::with_capacity(GRID * GRID);
    for c in 0..GRID * GRID {
        let k = f64::from(n.get(c).copied().unwrap_or(0).max(1));
        luma.push(sum.get(c).copied().unwrap_or(0.0) / k);
        let (r, g, b) = (
            r_sum.get(c).copied().unwrap_or(0.0) / k,
            g_sum.get(c).copied().unwrap_or(0.0) / k,
            b_sum.get(c).copied().unwrap_or(0.0) / k,
        );
        red.push(r + g + b > 0.05 && r >= 0.8 * (r + g + b));
    }
    Sample { t, luma, red }
}

/// Highest number of flashes in any one-second window.
pub fn flashes_per_second(frames: &[Sample]) -> usize {
    let cells = GRID * GRID;
    let quarter = cells / 4 + 1; // "more than a quarter"
    // Transitions: time and direction (+1 brighter, −1 darker), general and red.
    let mut general: Vec<(f64, i8)> = Vec::new();
    let mut red: Vec<(f64, i8)> = Vec::new();
    // Reference frame per cell: changes count against the last extreme value.
    let Some(first) = frames.first() else {
        return 0;
    };
    let mut anchor = first.luma.clone();
    let mut anchor_red = first.red.clone();
    for f in frames.iter().skip(1) {
        let mut up = 0;
        let mut down = 0;
        for c in 0..cells {
            let (Some(a), Some(b)) = (anchor.get(c), f.luma.get(c)) else {
                continue;
            };
            let darker = a.min(*b);
            if (b - a).abs() >= 0.1 && darker < 0.8 {
                if b > a {
                    up += 1;
                } else {
                    down += 1;
                }
            }
        }
        let dir = if up >= quarter {
            1
        } else if down >= quarter {
            -1
        } else {
            0
        };
        if dir != 0 {
            if general.last().map(|x| x.1) != Some(dir) {
                general.push((f.t, dir));
            }
            anchor.clone_from(&f.luma);
        }
        let changed = (0..cells)
            .filter(|c| anchor_red.get(*c) != f.red.get(*c))
            .count();
        if changed >= quarter {
            let d = if f.red.iter().filter(|x| **x).count()
                > anchor_red.iter().filter(|x| **x).count()
            {
                1
            } else {
                -1
            };
            if red.last().map(|x| x.1) != Some(d) {
                red.push((f.t, d));
            }
            anchor_red.clone_from(&f.red);
        }
    }
    let count = |list: &[(f64, i8)]| {
        let mut worst = 0;
        for (i, (t0, _)) in list.iter().enumerate() {
            let n = list[i..]
                .iter()
                .take_while(|(t1, _)| *t1 - *t0 < 1000.0)
                .count();
            worst = worst.max(n / 2);
        }
        worst
    };
    count(&general).max(count(&red))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seq(hz: f64, secs: f64, fps: f64, a: [u8; 3], b: [u8; 3], cover: usize) -> Vec<Sample> {
        let mut out = Vec::new();
        let mut t = 0.0;
        while t < secs * 1000.0 {
            let on = ((t / 1000.0 * hz * 2.0).floor() as i64) % 2 == 0;
            let mut rgba = vec![128u8; 64 * 64 * 4];
            for y in 0..64 {
                for x in 0..64 {
                    let i = (y * 64 + x) * 4;
                    // `cover` cells of 16 (row by row) change.
                    let cell = (y * 4 / 64) * 4 + x * 4 / 64;
                    let c = if cell < cover {
                        if on { a } else { b }
                    } else {
                        [128, 128, 128]
                    };
                    rgba[i..i + 3].copy_from_slice(&c);
                    rgba[i + 3] = 255;
                }
            }
            out.push(sample_rgba(t, 64, 64, &rgba));
            t += 1000.0 / fps;
        }
        out
    }

    #[test]
    fn rates() {
        let bw = |hz| flashes_per_second(&seq(hz, 3.0, 30.0, [255; 3], [0; 3], 16));
        assert!(bw(2.0) <= 3);
        assert!(bw(3.0) <= 3);
        assert!(bw(4.0) > 3);
        assert!(bw(10.0) > 3);
    }

    #[test]
    fn small_area_and_red() {
        // Only 2 of 16 cells: below a quarter.
        assert!(flashes_per_second(&seq(10.0, 2.0, 30.0, [255; 3], [0; 3], 2)) <= 3);
        // Red flash at the same luminance.
        let r = seq(8.0, 2.0, 30.0, [255, 0, 0], [60, 60, 60], 16);
        assert!(flashes_per_second(&r) > 3);
    }
}
