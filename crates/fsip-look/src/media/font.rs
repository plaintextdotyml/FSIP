//! Custom fonts (2.6): checks the WOFF2 header and table directory.
//!
//! **State of the reference implementation:** none of the existing memory-safe Rust
//! libraries fully performs the rebuild required in 2.6 (unpack WOFF2,
//! reverse the `glyf` transform, strip hinting, check glyph boxes,
//! write a new file from allowed tables). Custom fonts are therefore
//! **disabled** in the reference client for now: tools and server check the header and
//! directory (so errors show up early); the client never hands a store's font data
//! to the WebView and draws the fallback font (`fallback`).

use crate::limits as L;
use crate::model::AssetDecl;
use crate::msg::Message;

use super::Prepared;

/// Tables a rebuild would be allowed to keep (2.6 item 3).
pub const ALLOWED: &[&[u8; 4]] = &[
    b"cmap", b"head", b"hhea", b"hmtx", b"maxp", b"name", b"OS/2", b"post", b"glyf", b"loca",
    b"CFF ", b"CFF2", b"GSUB", b"GPOS", b"GDEF", b"fvar", b"avar", b"gvar", b"HVAR", b"MVAR",
    b"STAT", b"COLR", b"CPAL",
];

/// Known tables of the WOFF2 directory (index → tag, WOFF2 5.1).
const KNOWN: &[&[u8; 4]] = &[
    b"cmap", b"head", b"hhea", b"hmtx", b"maxp", b"name", b"OS/2", b"post", b"cvt ", b"fpgm",
    b"glyf", b"loca", b"prep", b"CFF ", b"VORG", b"EBDT", b"EBLC", b"gasp", b"hdmx", b"kern",
    b"LTSH", b"PCLT", b"VDMX", b"vhea", b"vmtx", b"BASE", b"GDEF", b"GPOS", b"GSUB", b"EBSC",
    b"JSTF", b"MATH", b"CBDT", b"CBLC", b"COLR", b"CPAL", b"SVG ", b"sbix", b"acnt", b"avar",
    b"bdat", b"bloc", b"bsln", b"cvar", b"fdsc", b"feat", b"fmtx", b"fvar", b"gvar", b"hsty",
    b"just", b"lcar", b"mort", b"morx", b"opbd", b"prop", b"trak", b"Zapf", b"Silf", b"Glat",
    b"Gloc", b"Feat", b"Sill",
];

fn base128(b: &[u8], pos: &mut usize) -> Option<u32> {
    let mut v: u32 = 0;
    for i in 0..5 {
        let x = *b.get(*pos)?;
        *pos += 1;
        if i == 0 && x == 0x80 {
            return None;
        }
        if v & 0xFE00_0000 != 0 {
            return None;
        }
        v = (v << 7) | u32::from(x & 0x7F);
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Result of the header check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Woff2Info {
    /// Tables in file order.
    pub tables: Vec<String>,
    /// Unpacked size according to the header.
    pub sfnt_size: u32,
}

/// Reads the header and table directory of a WOFF2 file.
pub fn read_woff2(b: &[u8]) -> Result<Woff2Info, String> {
    let u32_at = |o: usize| -> Option<u32> {
        b.get(o..o + 4)
            .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    };
    let u16_at =
        |o: usize| -> Option<u16> { b.get(o..o + 2).map(|s| u16::from_be_bytes([s[0], s[1]])) };
    if b.get(0..4) != Some(b"wOF2") {
        return Err("not a WOFF2 file".into());
    }
    let flavor = u32_at(4).ok_or("header")?;
    if flavor == 0x7474_6366 {
        return Err("font collections are not allowed".into());
    }
    if flavor != 0x0001_0000 && flavor != 0x4F54_544F {
        return Err("unknown outline format".into());
    }
    let length = u32_at(8).ok_or("header")?;
    if length as usize != b.len() {
        return Err("the length in the header is wrong".into());
    }
    let num_tables = u16_at(12).ok_or("header")?;
    if num_tables == 0 || num_tables > 64 {
        return Err("too many tables".into());
    }
    let sfnt_size = u32_at(16).ok_or("header")?;
    if u64::from(sfnt_size) > L::FONT_SFNT_BYTES {
        return Err("larger than 3 MB when unpacked".into());
    }
    let mut pos = 48;
    let mut tables = Vec::new();
    let mut total: u64 = 0;
    for _ in 0..num_tables {
        let flags = *b.get(pos).ok_or("directory")?;
        pos += 1;
        let tag: [u8; 4] = if flags & 0x3F == 0x3F {
            let t = b.get(pos..pos + 4).ok_or("directory")?;
            pos += 4;
            [t[0], t[1], t[2], t[3]]
        } else {
            **KNOWN.get(usize::from(flags & 0x3F)).ok_or("directory")?
        };
        let orig = base128(b, &mut pos).ok_or("directory")?;
        total += u64::from(orig);
        let version = (flags >> 6) & 3;
        let transformed = if &tag == b"glyf" || &tag == b"loca" {
            version == 0
        } else {
            version != 0
        };
        if transformed {
            base128(b, &mut pos).ok_or("directory")?;
        }
        tables.push(String::from_utf8_lossy(&tag).into_owned());
    }
    if total > L::FONT_SFNT_BYTES {
        return Err("larger than 3 MB when unpacked".into());
    }
    Ok(Woff2Info { tables, sfnt_size })
}

/// Checks a font file. The font is never handed to the UI.
pub fn check(key: &str, _decl: &AssetDecl, bytes: &[u8]) -> Result<Prepared, Vec<Message>> {
    let p = format!("/assets/{key}");
    let info = read_woff2(bytes).map_err(|why| {
        vec![
            Message::error(
                "look.font.rejected",
                &p,
                format!("{key}: {why}. The fallback font will be used."),
            )
            .with("key", key)
            .with("reason", why),
        ]
    })?;
    let mut messages = Vec::new();
    let dropped: Vec<&String> = info
        .tables
        .iter()
        .filter(|t| !ALLOWED.iter().any(|a| a.as_slice() == t.as_bytes()))
        .collect();
    if !dropped.is_empty() {
        messages.push(
            Message::note(
                "look.font.rejected",
                &p,
                format!(
                    "{key}: tables {} are not allowed and would be removed.",
                    dropped
                        .iter()
                        .map(|s| s.trim())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )
            .with("key", key),
        );
    }
    messages.push(
        Message::note(
            "look.font.disabled",
            &p,
            format!("{key}: fonts from stores are not shown yet. Clients use the fallback font."),
        )
        .with("key", key),
    );
    Ok(Prepared {
        grid: None,
        mime: "font/woff2".into(),
        data: Vec::new(),
        still: None,
        luma: None,
        alpha_max: 1.0,
        flash_blocked: false,
        size: None,
        messages,
    })
}
