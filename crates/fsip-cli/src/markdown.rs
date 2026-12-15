//! Small Markdown reader for descriptions and changelogs → description blocks (spec §6).
//!
//! Supports: `#` headings, paragraphs, lists (`-`, `*`, `1.`), code blocks
//! (```), callouts (`> `), images (`![alt](path)`) and standalone links
//! (`<https://…>`). Inline markup stays as text (the spec allows
//! bold/italic/link as a small subset). HTML is never generated.

use fsip_protocol::{Blocks, KnownBlock, LocalizedText, OpenTagged, Sha256Hash};

/// Image reference the caller must store as an asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRef {
    /// Path as in the Markdown.
    pub path: String,
    /// Alt-Text.
    pub alt: String,
}

/// Converts Markdown into blocks. `asset` resolves image paths into hashes; an error
/// there aborts.
pub fn to_blocks<E>(
    md: &str,
    mut asset: impl FnMut(&ImageRef) -> Result<Sha256Hash, E>,
) -> Result<Blocks, E> {
    let mut out = Blocks::new();
    let mut para: Vec<String> = Vec::new();
    let mut list: Option<(bool, Vec<String>)> = None;
    let mut code: Option<(Option<String>, Vec<String>)> = None;

    for line in md.lines() {
        if let Some((lang, lines)) = code.as_mut() {
            if line.trim_start().starts_with("```") {
                out.push(block(KnownBlock::Code {
                    code: lines.join("\n"),
                    language: lang.clone(),
                }));
                code = None;
            } else {
                lines.push(line.to_owned());
            }
            continue;
        }
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("```") {
            flush(&mut out, &mut para, &mut list);
            let lang = (!rest.trim().is_empty()).then(|| rest.trim().to_owned());
            code = Some((lang, Vec::new()));
        } else if t.is_empty() {
            flush(&mut out, &mut para, &mut list);
        } else if let Some((level, text)) = heading(t) {
            flush(&mut out, &mut para, &mut list);
            out.push(block(KnownBlock::Heading {
                text: text.into(),
                level: Some(level),
            }));
        } else if let Some((ordered, item)) = list_item(t) {
            flush_para(&mut out, &mut para);
            match list.as_mut() {
                Some((o, items)) if *o == ordered => items.push(item.to_owned()),
                _ => {
                    flush(&mut out, &mut para, &mut list);
                    list = Some((ordered, vec![item.to_owned()]));
                }
            }
        } else if let Some(text) = t.strip_prefix('>') {
            flush(&mut out, &mut para, &mut list);
            out.push(block(KnownBlock::Notice {
                text: text.trim().into(),
                level: Some("info".into()),
            }));
        } else if let Some(img) = image(t) {
            flush(&mut out, &mut para, &mut list);
            let h = asset(&img)?;
            out.push(block(KnownBlock::Image {
                asset: h,
                alt: img.alt.as_str().into(),
                caption: None,
            }));
        } else if let Some(url) = t.strip_prefix('<').and_then(|r| r.strip_suffix('>')) {
            flush(&mut out, &mut para, &mut list);
            out.push(block(KnownBlock::Link {
                url: url.to_owned(),
                text: None,
            }));
        } else {
            if list.is_some() {
                flush(&mut out, &mut para, &mut list);
            }
            para.push(t.to_owned());
        }
    }
    if let Some((lang, lines)) = code {
        out.push(block(KnownBlock::Code {
            code: lines.join("\n"),
            language: lang,
        }));
    }
    flush(&mut out, &mut para, &mut list);
    Ok(out)
}

/// First paragraph as a short text (for `summary`), at most `max` characters.
pub fn first_paragraph(md: &str, max: usize) -> Option<String> {
    let text: Vec<&str> = md
        .lines()
        .map(str::trim)
        .skip_while(|l| l.is_empty() || l.starts_with('#'))
        .take_while(|l| !l.is_empty())
        .collect();
    let joined = plain_inline(&text.join(" "));
    if joined.is_empty() {
        return None;
    }
    Some(shorten(&joined, max))
}

/// Truncates to at most `max` characters, at a word boundary, with "…".
fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let cut: String = s.chars().take(max.saturating_sub(1)).collect();
    let at_word = cut
        .rfind(char::is_whitespace)
        .filter(|&i| i > cut.len() / 2)
        .map_or(cut.as_str(), |i| &cut[..i]);
    format!("{}…", at_word.trim_end_matches([',', ';', ':', ' ']))
}

/// Inline Markdown as plain text for short texts: `[text](url)` → `text`,
/// emphasis (`*`, `**`, `_`-free) and code characters (`` ` ``) removed.
pub fn plain_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if c == '[' {
            if let Some((label, after)) = link_label(rest) {
                out.push_str(label);
                rest = after;
                continue;
            }
        }
        if c != '*' && c != '`' {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// `[label](url)` at the start of `s`: label and the rest after it.
fn link_label(s: &str) -> Option<(&str, &str)> {
    let close = s.find("](")?;
    let label = &s[1..close];
    let after = &s[close + 2..];
    let end = after.find(')')?;
    if label.contains('[') || after[..end].contains(char::is_whitespace) {
        return None;
    }
    Some((label, &after[end + 1..]))
}

fn block(b: KnownBlock) -> OpenTagged<KnownBlock> {
    OpenTagged::Known(b)
}

fn flush_para(out: &mut Blocks, para: &mut Vec<String>) {
    if !para.is_empty() {
        out.push(block(KnownBlock::Paragraph {
            text: LocalizedText::Plain(para.join(" ")),
        }));
        para.clear();
    }
}

fn flush(out: &mut Blocks, para: &mut Vec<String>, list: &mut Option<(bool, Vec<String>)>) {
    flush_para(out, para);
    if let Some((ordered, items)) = list.take() {
        out.push(block(KnownBlock::List {
            ordered: Some(ordered),
            items: items.into_iter().map(LocalizedText::Plain).collect(),
        }));
    }
}

fn heading(t: &str) -> Option<(u8, &str)> {
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) {
        let rest = t.get(hashes..)?;
        if rest.starts_with(' ') {
            return Some((u8::try_from(hashes).ok()?, rest.trim()));
        }
    }
    None
}

fn list_item(t: &str) -> Option<(bool, &str)> {
    if let Some(r) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return Some((false, r.trim()));
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 {
        if let Some(r) = t.get(digits..).and_then(|r| r.strip_prefix(". ")) {
            return Some((true, r.trim()));
        }
    }
    None
}

fn image(t: &str) -> Option<ImageRef> {
    let rest = t.strip_prefix("![")?;
    let (alt, rest) = rest.split_once("](")?;
    let path = rest.strip_suffix(')')?;
    Some(ImageRef {
        path: path.trim().to_owned(),
        alt: alt.trim().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_common_markdown() {
        let md = "# Title\n\nFirst paragraph\nsecond line.\n\n- a\n- b\n\n1. x\n\n```sh\necho hi\n```\n> Caution\n![Logo](logo.png)\n<https://example.org>\n";
        let blocks: Blocks = to_blocks(md, |_| Ok::<_, ()>(Sha256Hash::of(b"img"))).unwrap();
        let json = serde_json::to_value(&blocks).unwrap();
        let types: Vec<&str> = json
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["type"].as_str().unwrap())
            .collect();
        assert_eq!(
            types,
            [
                "heading",
                "paragraph",
                "list",
                "list",
                "code",
                "notice",
                "image",
                "link"
            ]
        );
        assert_eq!(json[1]["text"], "First paragraph second line.");
        assert_eq!(json[4]["code"], "echo hi");
        assert_eq!(
            first_paragraph(md, 100).as_deref(),
            Some("First paragraph second line.")
        );
    }
}

#[cfg(test)]
mod plain_tests {
    use super::*;

    #[test]
    fn summary_without_markdown() {
        assert_eq!(
            plain_inline("Is **checked**, *fast* with `fsip` – [Spec](https://x.org/a)."),
            "Is checked, fast with fsip – Spec."
        );
        assert_eq!(plain_inline("[no link"), "[no link");
        assert_eq!(shorten("alpha beta gamma delta", 12), "alpha beta…");
        assert_eq!(shorten("short", 12), "short");
        assert_eq!(plain_inline("[a b](c d)"), "[a b](c d)");
    }
}
