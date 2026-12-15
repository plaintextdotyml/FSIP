//! Sanitizing texts from other users (spec §16 "Duties of the server" item 1 and
//! "Duties of the client" item 2). One source for client, server and Studio.
//!
//! * NFC, line endings to `\n`.
//! * Control characters (except line breaks, and for multi-line texts tab → space),
//!   bidi and invisible format characters (U+200B–200F, U+202A–202E,
//!   U+2060–2064, U+2066–2069, U+FEFF, U+E0000–E007F, U+061C, U+180E) are removed.
//! * At most 4 consecutive combining characters, at most 1 empty line.
//! * Truncation to a character count (Unicode scalar values) without splitting a character.
//!
//! Sanitizing interprets nothing: URLs, markup and abbreviations stay text.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Maximum number of consecutive combining characters.
pub const MAX_COMBINING: usize = 4;

/// Invisible or direction-changing format characters (spec §16 duties of the client item 2).
pub fn is_invisible_format(c: char) -> bool {
    matches!(c,
        '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{2069}'
        | '\u{FEFF}'
        | '\u{061C}'
        | '\u{180E}'
        | '\u{00AD}'
        | '\u{E0000}'..='\u{E007F}'
        | '\u{FFF9}'..='\u{FFFB}')
}

/// Sanitizes a user text. `multiline: false` turns line breaks into spaces
/// (names, titles). `max_chars` truncates afterwards.
pub fn sanitize_user_text(input: &str, multiline: bool, max_chars: usize) -> String {
    let normalized: String = input
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .nfc()
        .collect();
    let mut out = String::with_capacity(normalized.len().min(max_chars * 4));
    let mut combining = 0usize;
    let mut newlines = 0usize;
    let mut chars = 0usize;
    for c in normalized.chars() {
        if chars >= max_chars {
            break;
        }
        if is_invisible_format(c) {
            continue;
        }
        let c = match c {
            '\n' if !multiline => ' ',
            '\t' => ' ',
            '\n' => '\n',
            c if c.is_control() => continue,
            // Treat line and paragraph separators like line breaks.
            '\u{2028}' | '\u{2029}' => {
                if multiline {
                    '\n'
                } else {
                    ' '
                }
            }
            c => c,
        };
        if c == '\n' {
            newlines += 1;
            combining = 0;
            // At most one empty line (= two line breaks in a row).
            if newlines > 2 {
                continue;
            }
            // Remove whitespace before the line break.
            while out.ends_with(' ') {
                out.pop();
                chars = chars.saturating_sub(1);
            }
            out.push('\n');
            chars += 1;
            continue;
        }
        if is_combining_mark(c) {
            combining += 1;
            if combining > MAX_COMBINING {
                continue;
            }
        } else {
            combining = 0;
        }
        if c == ' ' && (out.is_empty() || out.ends_with('\n')) {
            // No indentation at the start of a line (prevents fake indentation).
            continue;
        }
        if c != ' ' {
            newlines = 0;
        }
        out.push(c);
        chars += 1;
    }
    let trimmed = out.trim_end_matches([' ', '\n']);
    trimmed.trim_start_matches(['\n']).to_owned()
}

/// Single-line name (author, title): like [`sanitize_user_text`] without line breaks, multiple
/// spaces collapsed.
pub fn sanitize_line(input: &str, max_chars: usize) -> String {
    let s = sanitize_user_text(input, false, max_chars.saturating_mul(2).max(1));
    let mut out = String::new();
    let mut space = false;
    let mut n = 0usize;
    for c in s.chars() {
        if n >= max_chars {
            break;
        }
        if c == ' ' {
            if space {
                continue;
            }
            space = true;
        } else {
            space = false;
        }
        out.push(c);
        n += 1;
    }
    out.trim().to_owned()
}

/// Does the text contain characters [`sanitize_user_text`] would remove? (Server: rejecting
/// instead of silently changing is an option; the reference sanitizes and stores.)
pub fn needs_cleaning(input: &str, multiline: bool) -> bool {
    input
        .chars()
        .any(|c| is_invisible_format(c) || (c.is_control() && !(multiline && c == '\n')))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test vectors (also published in `schemas/vectors/user-text.json`).
    #[test]
    fn vectors() {
        let cases: &[(&str, bool, usize, &str)] = &[
            ("plain", true, 100, "plain"),
            // Direction override (Trojan Source / RLO file names).
            ("abc\u{202E}gpj.exe", false, 100, "abcgpj.exe"),
            ("\u{2066}admin\u{2069}", false, 100, "admin"),
            // Zero width and BOM.
            ("F\u{200B}S\u{200D}I\u{FEFF}P", false, 100, "FSIP"),
            // Tag characters (invisible ASCII copy).
            ("hi\u{E0041}\u{E0042}", false, 100, "hi"),
            // Control characters and escape sequences.
            ("a\u{0007}b\u{001B}[31mc", true, 100, "ab[31mc"),
            // 50 empty lines → one.
            (&format!("a{}b", "\n".repeat(50)), true, 100, "a\n\nb"),
            ("a\n\n\nb\n", true, 100, "a\n\nb"),
            // Single line: line breaks become spaces.
            ("a\nb", false, 100, "a b"),
            // CRLF.
            ("a\r\nb", true, 100, "a\nb"),
            // Truncation without splitting characters.
            ("äöüß", false, 2, "äö"),
            // NFC.
            ("e\u{0301}", false, 10, "é"),
            // Indentation at the start of a line.
            ("   a\n   b", true, 100, "a\nb"),
        ];
        for (input, multi, max, want) in cases {
            assert_eq!(&sanitize_user_text(input, *multi, *max), want, "{input:?}");
        }
    }

    #[test]
    fn zalgo_is_limited() {
        let z = format!("a{}", "\u{0301}\u{0302}".repeat(100));
        let out = sanitize_user_text(&z, false, 4000);
        assert_eq!(out.chars().count(), 1 + MAX_COMBINING);
    }

    #[test]
    fn very_long_texts() {
        let long = "x".repeat(1_000_000);
        assert_eq!(sanitize_user_text(&long, true, 4000).len(), 4000);
        assert_eq!(sanitize_line("  Anna    B.  ", 32), "Anna B.");
    }

    #[test]
    fn detects_need_for_cleanup() {
        assert!(needs_cleaning("a\u{202E}", true));
        assert!(!needs_cleaning("a\nb", true));
        assert!(needs_cleaning("a\nb", false));
    }
}
