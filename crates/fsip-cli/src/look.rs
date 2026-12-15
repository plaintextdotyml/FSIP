//! Design `look@1` in the project: `look.json` or a template from `[look]`
//! (`template`, `accent`, `second`), files under `assets/` (by hash), checked with
//! `fsip-look` before every publication (7.7).

use std::path::Path;

use fsip_look::{Bundle, BundleOptions, Options};
use fsip_protocol::Sha256Hash;
use serde_json::Value;

use crate::error::{CliError, Result, json_err};
use crate::fsutil;
use crate::project::Project;

/// File of the project's own look.
pub const FILE: &str = "look.json";

/// Design of the project: its own `look.json`, otherwise the template from `[look]`;
/// `None` without either (then only `[look] accent` applies as before). Files of a
/// template are created under `assets/`.
pub fn source(p: &Project) -> Result<Option<Value>> {
    let path = p.path(FILE);
    if path.exists() {
        let bytes = std::fs::read(&path).map_err(|e| CliError::Io {
            path: path.clone(),
            source: e,
        })?;
        return serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(json_err(FILE.to_owned()));
    }
    let Some(name) = &p.config.look.template else {
        return Ok(None);
    };
    template(p, name).map(Some)
}

/// Document of a template with the colors from `[look]`; creates its files.
pub fn template(p: &Project, name: &str) -> Result<Value> {
    let knobs = fsip_look::templates::Knobs {
        accent: p
            .config
            .look
            .accent
            .as_deref()
            .and_then(fsip_look::color::Rgb::parse),
        second: p
            .config
            .look
            .second
            .as_deref()
            .and_then(fsip_look::color::Rgb::parse),
    };
    let (doc, files) = fsip_look::templates::template(name, &knobs).ok_or_else(|| {
        CliError::Usage(format!(
            "[look] template = \"{name}\" is unknown (known: {})",
            fsip_look::templates::names().join(", ")
        ))
    })?;
    for f in files {
        store_asset(p, &f.bytes)?;
    }
    Ok(doc)
}

/// Stores a file under `assets/<hash>` (if it is still missing).
pub fn store_asset(p: &Project, bytes: &[u8]) -> Result<Sha256Hash> {
    let h = Sha256Hash::of(bytes);
    let path = p.asset_path(&h);
    if !path.exists() {
        fsutil::write_atomic(&path, bytes)?;
    }
    Ok(h)
}

/// Bytes of a file of the look from `assets/` (video: the rendition).
pub fn asset_bytes(p: &Project, decl: &fsip_look::AssetDecl, rendition: usize) -> Option<Vec<u8>> {
    let h = if decl.kind == "video" {
        decl.renditions.get(rendition)?.hash.clone()
    } else {
        decl.hash.clone()
    };
    let h: Sha256Hash = h.parse().ok()?;
    std::fs::read(p.asset_path(&h)).ok()
}

/// Hashes of all files of a document (base look and variants).
pub fn asset_hashes(doc: &Value) -> Vec<Sha256Hash> {
    let mut out = Vec::new();
    let mut add = |a: &Value| {
        if let Some(h) = a
            .get("hash")
            .and_then(Value::as_str)
            .and_then(|h| h.parse().ok())
        {
            out.push(h);
        }
        for r in a
            .get("renditions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(h) = r
                .get("hash")
                .and_then(Value::as_str)
                .and_then(|h| h.parse().ok())
            {
                out.push(h);
            }
        }
    };
    for a in doc
        .get("assets")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|m| m.values())
    {
        add(a);
    }
    for v in doc
        .get("variants")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        for a in v
            .pointer("/patch/assets")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|m| m.values())
        {
            add(a);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Checks a document with the project's files (all video renditions, all
/// variants) at time `now` (Unix seconds).
pub fn check(p: &Project, doc: &Value, now: Option<i64>) -> Bundle {
    let bytes = serde_json::to_vec(doc).unwrap_or_default();
    check_bytes(&p.dir, &bytes, now)
}

/// Like [`check`], with project folder and bytes.
pub fn check_bytes(dir: &Path, bytes: &[u8], now: Option<i64>) -> Bundle {
    let assets = dir.join("assets");
    fsip_look::check_bundle(
        bytes,
        &mut |_, d, r| {
            let h = if d.kind == "video" {
                d.renditions.get(r)?.hash.clone()
            } else {
                d.hash.clone()
            };
            let hex = h.strip_prefix("sha256:")?;
            std::fs::read(assets.join(hex)).ok()
        },
        &BundleOptions {
            resolve: Options {
                now,
                local_offset: 0,
            },
            all_renditions: true,
            video_codecs: Vec::new(),
            resolve_variants: true,
        },
    )
}

/// Look errors as consistency errors of the publication.
pub fn errors(b: &Bundle) -> Vec<String> {
    b.messages
        .iter()
        .filter(|m| m.is_error())
        .map(|m| format!("look.json: {}", m.line()))
        .collect()
}
