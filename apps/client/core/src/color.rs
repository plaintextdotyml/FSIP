//! Accent colors per server: the user's own choice, otherwise the server's suggestion
//! (`layout.style.accent`), otherwise a fixed color from the server ID. Only `#rrggbb`;
//! the text color on the accent (white or black) follows the higher contrast per
//! WCAG 2.2.

use fsip_protocol::ServerId;

use crate::dto::AccentView;
use crate::error::{ClientError, Result};

/// Color as RGB.
pub type Rgb = [u8; 3];

/// Colors for servers without a suggestion (strong, easy to tell apart).
pub const AUTO_PALETTE: [Rgb; 8] = [
    [0x1f, 0x6f, 0xd6], // Blau
    [0xe0, 0x5a, 0x1c], // Orange
    [0x22, 0x96, 0x4a], // green
    [0x84, 0x3c, 0xe6], // Violett
    [0xd1, 0x2f, 0x6a], // Pink
    [0x0b, 0x93, 0x8f], // Petrol
    [0xd9, 0x9a, 0x00], // Gold
    [0x4f, 0x5f, 0xe8], // Indigo
];

/// Parses exactly `#rrggbb` (case-insensitive). Anything else → `None`.
pub fn parse_hex(s: &str) -> Option<Rgb> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let p = |i: usize| h.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok());
    Some([p(0)?, p(2)?, p(4)?])
}

/// `#rrggbb` in lowercase.
pub fn to_hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Checks and normalizes a color value.
pub fn normalize(s: &str) -> Result<String> {
    parse_hex(s)
        .map(to_hex)
        .ok_or_else(|| ClientError::Unsupported(format!("color {s:?} (expected #rrggbb)")))
}

/// Relative luminance per WCAG.
pub fn luminance(c: Rgb) -> f64 {
    let ch = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.040_45 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c[0]) + 0.7152 * ch(c[1]) + 0.0722 * ch(c[2])
}

/// Contrast ratio of two colors (1 to 21).
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// White or black – whichever has the higher contrast on `bg`.
pub fn text_on(bg: Rgb) -> Rgb {
    const WHITE: Rgb = [0xff; 3];
    const BLACK: Rgb = [0; 3];
    if contrast(WHITE, bg) >= contrast(BLACK, bg) {
        WHITE
    } else {
        BLACK
    }
}

/// Fixed color from the server ID (same server → same color).
pub fn auto_color(id: &ServerId) -> Rgb {
    let b = id.0.as_bytes().first().copied().unwrap_or(0);
    AUTO_PALETTE[usize::from(b) % AUTO_PALETTE.len()]
}

/// Effective accent: own choice before the server's suggestion before the color from the ID.
/// Invalid values are skipped.
/// Neutral color of the design language ("Plate", graphite) if the store provides none.
pub const NEUTRAL: [u8; 3] = [0x4a, 0x52, 0x5e];

/// Accent color: the store determines its look (client's decision);
/// without a valid store color, [`NEUTRAL`] applies. `user` remains for older
/// callers (stored custom colors) and is no longer set by the client.
pub fn accent(user: Option<&str>, server: Option<&str>, id: &ServerId) -> AccentView {
    let _ = id;
    let (c, source) = user
        .and_then(parse_hex)
        .map(|c| (c, "user"))
        .or_else(|| server.and_then(parse_hex).map(|c| (c, "server")))
        .unwrap_or((NEUTRAL, "neutral"));
    AccentView {
        color: to_hex(c),
        text: to_hex(text_on(c)),
        source: source.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsip_protocol::Sha256Hash;

    #[test]
    fn parse_only_hex6() {
        assert_eq!(parse_hex("#FFcc00"), Some([0xff, 0xcc, 0]));
        for bad in [
            "red",
            "#fff",
            "#ffcc00;x",
            "ffcc00",
            "#gg0000",
            "#ffcc00 ",
            "url(x)",
            "#ÿÿÿ",
        ] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
        assert_eq!(normalize("#ABCDEF").unwrap(), "#abcdef");
        assert!(normalize("#abc").is_err());
    }

    #[test]
    fn text_colour_meets_contrast() {
        // Every palette color: text reaches at least 4.5:1 (WCAG AA).
        for c in AUTO_PALETTE {
            assert!(contrast(text_on(c), c) >= 4.5, "{}", to_hex(c));
        }
        assert_eq!(text_on([0xff, 0xee, 0x58]), [0; 3]);
        assert_eq!(text_on([0x10, 0x20, 0x60]), [0xff; 3]);
        assert!((contrast([0; 3], [0xff; 3]) - 21.0).abs() < 1e-9);
    }

    #[test]
    fn precedence() {
        let id = ServerId(Sha256Hash::from_bytes([3; 32]));
        assert_eq!(accent(Some("#112233"), Some("#ffffff"), &id).source, "user");
        let s = accent(Some("broken"), Some("#FFFFFF"), &id);
        assert_eq!(
            (s.color.as_str(), s.text.as_str(), s.source.as_str()),
            ("#ffffff", "#000000", "server")
        );
        let a = accent(None, Some("javascript:"), &id);
        assert_eq!(a.source, "neutral");
        assert_eq!(a.color, to_hex(NEUTRAL));
        assert_eq!(a.text, "#ffffff");
    }
}
