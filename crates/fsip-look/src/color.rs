//! Colors (2.3): only `#rrggbb` in sRGB; luminance and contrast per WCAG 2.2,
//! mixing, Oklab intermediate stops, shifting lightness at the same hue.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Color in sRGB, 8 bits per channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Black.
    pub const BLACK: Rgb = Rgb(0, 0, 0);
    /// White.
    pub const WHITE: Rgb = Rgb(255, 255, 255);

    /// Parses `#rrggbb` (lower or upper case, exactly 7 characters).
    pub fn parse(s: &str) -> Option<Rgb> {
        let b = s.as_bytes();
        if b.len() != 7 || b.first() != Some(&b'#') {
            return None;
        }
        let h = |i: usize| -> Option<u8> {
            let s = s.get(i..i + 2)?;
            if !s.bytes().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            u8::from_str_radix(s, 16).ok()
        };
        Some(Rgb(h(1)?, h(3)?, h(5)?))
    }

    /// `#rrggbb` in lowercase.
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    /// Channels 0…1.
    pub fn f(self) -> [f64; 3] {
        [
            f64::from(self.0) / 255.0,
            f64::from(self.1) / 255.0,
            f64::from(self.2) / 255.0,
        ]
    }

    /// From channels 0…1 (clamped, rounded).
    pub fn from_f(c: [f64; 3]) -> Rgb {
        let q = |x: f64| {
            let v = (x.clamp(0.0, 1.0) * 255.0).round();
            // v is guaranteed to be within 0..=255.
            v as u8
        };
        Rgb(q(c[0]), q(c[1]), q(c[2]))
    }

    /// Relative luminance per WCAG.
    pub fn luminance(self) -> f64 {
        let [r, g, b] = self.f().map(lin);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// This color with opacity `a` over `bg`.
    pub fn over(self, bg: Rgb, a: f64) -> Rgb {
        let a = a.clamp(0.0, 1.0);
        let x = self.f();
        let y = bg.f();
        Rgb::from_f([
            x[0] * a + y[0] * (1.0 - a),
            x[1] * a + y[1] * (1.0 - a),
            x[2] * a + y[2] * (1.0 - a),
        ])
    }

    /// Saturated red in the sense of 4.5: R ≥ 0.8·(R+G+B).
    pub fn is_saturated_red(self) -> bool {
        let [r, g, b] = self.f();
        r + g + b > 0.0 && r >= 0.8 * (r + g + b)
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::parse(&s).ok_or_else(|| serde::de::Error::custom("colour must be #rrggbb"))
    }
}

/// sRGB → linear.
pub fn lin(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// linear → sRGB.
pub fn unlin(c: f64) -> f64 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.max(0.0).powf(1.0 / 2.4) - 0.055
    }
}

/// Contrast of two luminances.
pub fn ratio_l(a: f64, b: f64) -> f64 {
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    (hi + 0.05) / (lo + 0.05)
}

/// Contrast of two colors.
pub fn ratio(a: Rgb, b: Rgb) -> f64 {
    ratio_l(a.luminance(), b.luminance())
}

/// Lowest contrast of a text color against a range of luminances.
pub fn ratio_range(text: Rgb, lo: f64, hi: f64) -> f64 {
    let l = text.luminance();
    ratio_l(l, lo).min(ratio_l(l, hi))
}

/// sRGB → Oklab.
pub fn to_oklab(c: Rgb) -> [f64; 3] {
    let [r, g, b] = c.f().map(lin);
    let l = 0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b;
    let m = 0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b;
    let s = 0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

/// Oklab → sRGB (clamped).
pub fn from_oklab(c: [f64; 3]) -> Rgb {
    let l = c[0] + 0.396_337_777_4 * c[1] + 0.215_803_757_3 * c[2];
    let m = c[0] - 0.105_561_345_8 * c[1] - 0.063_854_172_8 * c[2];
    let s = c[0] - 0.089_484_177_5 * c[1] - 1.291_485_548 * c[2];
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    let r = 4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s;
    let g = -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s;
    let b = -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s;
    Rgb::from_f([unlin(r), unlin(g), unlin(b)])
}

/// Mixes in Oklab (`t` 0…1).
pub fn mix_oklab(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let x = to_oklab(a);
    let y = to_oklab(b);
    from_oklab([
        x[0] + (y[0] - x[0]) * t,
        x[1] + (y[1] - x[1]) * t,
        x[2] + (y[2] - x[2]) * t,
    ])
}

/// Mixes in sRGB (`t` 0…1).
pub fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    b.over(a, t)
}

/// Moves the lightness (Oklab L) at the same hue and chroma
/// toward `toward_light` until `ok(color)` holds; `None` if that is not enough.
pub fn shift_lightness(c: Rgb, toward_light: bool, ok: impl Fn(Rgb) -> bool) -> Option<Rgb> {
    let lab = to_oklab(c);
    for i in 1..=50 {
        let d = f64::from(i) * 0.02;
        let l = if toward_light {
            (lab[0] + d).min(1.0)
        } else {
            (lab[0] - d).max(0.0)
        };
        let x = from_oklab([l, lab[1], lab[2]]);
        if ok(x) {
            return Some(x);
        }
        if l <= 0.0 || l >= 1.0 {
            break;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn hex_round_trip_and_rejects() {
        assert_eq!(Rgb::parse("#1F6f5c").unwrap().hex(), "#1f6f5c");
        for bad in [
            "red",
            "#fff",
            "#1f6f5c ",
            "rgb(1,2,3)",
            "var(--c-bg)",
            "#1f6f5g",
            "#+1+2+3",
            "",
        ] {
            assert!(Rgb::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn contrast_known_values() {
        assert!((ratio(Rgb::BLACK, Rgb::WHITE) - 21.0).abs() < 1e-9);
        assert!((ratio(Rgb::WHITE, Rgb::WHITE) - 1.0).abs() < 1e-9);
        // Black scrim 0.55 → white text ≥ 4.5:1 over any background (2.9).
        let worst = Rgb::BLACK.over(Rgb::WHITE, 0.55);
        assert!(ratio(Rgb::WHITE, worst) >= 4.5);
    }

    #[test]
    fn oklab_round_trip() {
        for c in [
            Rgb(31, 111, 92),
            Rgb(255, 0, 0),
            Rgb(12, 14, 26),
            Rgb::WHITE,
        ] {
            let back = from_oklab(to_oklab(c));
            assert!((i16::from(back.0) - i16::from(c.0)).abs() <= 1);
            assert!((i16::from(back.2) - i16::from(c.2)).abs() <= 1);
        }
    }
}
