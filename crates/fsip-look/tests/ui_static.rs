//! A-11 (static check): the UIs (client, Studio, shared modules)
//! build the DOM only via DOM APIs. No HTML free text, no CSS free text, no
//! dynamically loaded code; the look@1 translator sets styles only via CSSOM with
//! fixed properties or `--lk-*` variables, and attributes only from a list.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::path::{Path, PathBuf};

fn apps() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps")
}

fn js_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            js_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "js") {
            out.push(p);
        }
    }
}

/// Code without comment lines (line number, text).
fn code(p: &Path) -> Vec<(usize, String)> {
    std::fs::read_to_string(p)
        .unwrap()
        .lines()
        .enumerate()
        .filter(|(_, l)| {
            let t = l.trim_start();
            !(t.starts_with("//") || t.starts_with('*') || t.starts_with("/*"))
        })
        .map(|(i, l)| (i + 1, l.to_string()))
        .collect()
}

const FORBIDDEN: &[&str] = &[
    "innerHTML",
    "outerHTML",
    "insertAdjacentHTML",
    "document.write",
    "cssText",
    "setAttribute(\"style\"",
    "setAttribute('style'",
    "new Function",
    "eval(",
    "insertRule",
    "adoptedStyleSheets",
    "CSSStyleSheet",
    "createElement(\"style\"",
    "createElement(\"script\"",
    "javascript:",
    "srcdoc",
    "DOMParser",
    "createContextualFragment",
];

#[test]
fn no_markup_or_style_text_in_any_ui() {
    let mut files = Vec::new();
    for d in ["client/ui", "studio/ui", "shared-ui/shared"] {
        js_files(&apps().join(d), &mut files);
    }
    assert!(files.len() > 50, "UI files not found");
    let mut bad = Vec::new();
    for f in &files {
        for (n, l) in code(f) {
            for t in FORBIDDEN {
                if l.contains(t) {
                    bad.push(format!("{}:{n}: {t}", f.display()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Attributes the translator may set (everything else via `data-lk-*` from lists).
const ATTRS: &[&str] = &[
    "id",
    "class",
    "aria-hidden",
    "aria-label",
    "aria-pressed",
    "role",
    "width",
    "height",
    "viewBox",
    "clipPathUnits",
    "d",
    "fill",
    "fill-rule",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "preserveAspectRatio",
];

#[test]
fn look_translator_uses_cssom_and_fixed_attributes() {
    let mut files = Vec::new();
    js_files(&apps().join("shared-ui/shared/look"), &mut files);
    files.push(apps().join("shared-ui/shared/store-view.js"));
    files.push(apps().join("shared-ui/shared/product-view.js"));
    files.push(apps().join("client/ui/frame.js"));
    let mut bad = Vec::new();
    for f in &files {
        let setters = f.ends_with("setters.js");
        for (n, l) in code(f) {
            let at = |what: &str| format!("{}:{n}: {what}: {}", f.display(), l.trim());
            // Attributes only with a fixed name from the list.
            for (i, _) in l.match_indices("setAttribute(") {
                let rest = &l[i + "setAttribute(".len()..];
                let name = rest
                    .strip_prefix('"')
                    .and_then(|r| r.split('"').next())
                    .filter(|n| ATTRS.contains(n));
                if name.is_none() {
                    bad.push(at("Attribut"));
                }
            }
            // Styles only via setProperty; outside setters.js only `--lk-*`.
            for (i, _) in l.match_indices(".style") {
                let rest = &l[i + ".style".len()..];
                let t = rest.trim_start();
                let write = rest.starts_with('.')
                    || rest.starts_with('[')
                    || (t.starts_with('=') && !t.starts_with("=="));
                if !write {
                    continue;
                }
                let ok = if setters {
                    rest.starts_with(".setProperty(")
                } else {
                    rest.starts_with(".setProperty(`--lk-") || rest.starts_with(".setProperty(\"--")
                };
                if !ok {
                    bad.push(at("Style"));
                }
            }
            // Media URLs only after `dataUrl()`/`blobUrl()`, never directly from data;
            // no references (href) from the translator.
            let direct =
                l.contains(".src = x") || l.contains(".src = a.") || l.contains(".src = l.");
            if direct || l.contains(".href =") || l.contains("setAttribute(\"href\"") {
                bad.push(at("URL"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
