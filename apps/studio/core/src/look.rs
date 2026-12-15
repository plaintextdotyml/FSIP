//! Store → Look (look@1, draft 6.3): templates, read and save `look.json`,
//! check and import media, checking with the same library as client, CLI and
//! server, resolved look for the live preview.

use std::collections::BTreeMap;
use std::path::Path;

use base64::Engine;
use fsip_look::{BundleOptions, Options};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Studio;
use crate::error::{Result, invalid};

/// Look of the project.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LookState {
    /// The project's `look.json` (or the template from `[look]`); `None` = default.
    pub doc: Option<Value>,
    /// Template from `[look] template`, if there is no own `look.json`.
    pub template: Option<String>,
    /// Accent color from `[look] accent` (default and templates).
    pub accent: Option<String>,
}

/// Look file for the preview.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewAsset {
    /// `data:` URL of the newly created file.
    pub url: String,
    /// Still image.
    pub still: Option<String>,
}

/// Result of the check in Studio (check bar and preview).
#[derive(Debug, Clone, Serialize)]
pub struct LookCheck {
    /// Rejected (error).
    pub rejected: bool,
    /// Messages (code, kind, path, text, values).
    pub messages: Vec<fsip_look::Message>,
    /// Budget usage.
    pub budgets: fsip_look::Budgets,
    /// View like the client's `store_look` (for the preview).
    pub view: Value,
    /// Files for the preview.
    pub assets: BTreeMap<String, PreviewAsset>,
    /// Variants: ID, start, end (Unix seconds).
    pub variants: Vec<(String, i64, i64, String)>,
}

/// Imported file.
#[derive(Debug, Clone, Serialize)]
pub struct Imported {
    /// Suggested key.
    pub key: String,
    /// Entry for `assets`.
    pub entry: Value,
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

/// Key from a file name (`^[a-z][a-z0-9_]{0,31}$`).
fn key_from(name: &str) -> String {
    let mut k: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    k = k.trim_matches('_').to_owned();
    while k.contains("__") {
        k = k.replace("__", "_");
    }
    if !k.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
        k = format!("m_{k}");
    }
    k.chars()
        .take(32)
        .collect::<String>()
        .trim_end_matches('_')
        .to_owned()
}

/// Checks a look with the project's files.
pub fn check_in(dir: &Path, doc: &Value, now: Option<i64>, tz_offset_min: i32) -> LookCheck {
    let bytes = serde_json::to_vec(doc).unwrap_or_default();
    let assets_dir = dir.join("assets");
    let b = fsip_look::check_bundle(
        &bytes,
        &mut |_, d, r| {
            let h = if d.kind == "video" {
                d.renditions.get(r)?.hash.clone()
            } else {
                d.hash.clone()
            };
            std::fs::read(assets_dir.join(h.strip_prefix("sha256:")?)).ok()
        },
        &BundleOptions {
            resolve: Options {
                now,
                local_offset: i64::from(tz_offset_min) * 60,
            },
            all_renditions: true,
            video_codecs: vec!["vp9".into(), "h264".into(), "av1".into()],
            resolve_variants: true,
        },
    );
    let mut assets = BTreeMap::new();
    for (k, p) in &b.prepared {
        if p.mime == "font/woff2" {
            continue;
        }
        let still = p
            .still
            .as_ref()
            .map(|s| format!("data:image/png;base64,{}", b64(s)));
        let url = if p.data.is_empty() {
            still.clone().unwrap_or_default()
        } else {
            format!("data:{};base64,{}", p.mime, b64(&p.data))
        };
        assets.insert(k.clone(), PreviewAsset { url, still });
    }
    let variants = fsip_look::check_document(&bytes)
        .variants
        .iter()
        .map(|(m, _)| (m.id.clone(), m.from, m.until, m.clock.clone()))
        .collect();
    let view = serde_json::json!({
        "state": if b.rejected { "off" } else { "full" },
        "reason": if b.rejected { Some("rejected") } else { None },
        "resolved": b.resolved,
        "motion": "full", "video": true, "fonts": true, "paused": false,
        "store_design": true, "user_can_change": true, "hash": null,
    });
    LookCheck {
        rejected: b.rejected,
        messages: b.messages,
        budgets: b.budgets,
        view,
        assets,
        variants,
    }
}

impl Studio {
    /// Look of the project.
    pub async fn look_get(&self) -> Result<LookState> {
        self.with(|o| {
            let has_file = o.p.path(fsip_cli::look::FILE).exists();
            Ok(LookState {
                doc: fsip_cli::look::source(&o.p)?,
                template: (!has_file)
                    .then(|| o.p.config.look.template.clone())
                    .flatten(),
                accent: o.p.config.look.accent.clone(),
            })
        })
        .await
    }

    /// Template document with accent color (files are created; saving
    /// happens only with [`Studio::look_save`]).
    pub async fn look_template(&self, name: &str, accent: Option<String>) -> Result<Value> {
        self.with(|o| {
            let knobs = fsip_look::templates::Knobs {
                accent: accent.as_deref().and_then(fsip_look::color::Rgb::parse),
                second: None,
            };
            let (doc, files) = fsip_look::templates::template(name, &knobs)
                .ok_or_else(|| invalid(format!("unknown template {name}")))?;
            for f in files {
                fsip_cli::look::store_asset(&o.p, &f.bytes)?;
            }
            Ok(doc)
        })
        .await
    }

    /// Saves `look.json` (only if the checker accepts it); `None` removes it
    /// (client default).
    pub async fn look_save(&self, doc: Option<Value>) -> Result<LookCheck> {
        self.with(|o| {
            let path = o.p.path(fsip_cli::look::FILE);
            match doc {
                None => {
                    if path.exists() {
                        std::fs::remove_file(&path)?;
                    }
                    Ok(check_in(
                        &o.p.dir,
                        &serde_json::json!({"look": 1, "schemes": ["light", "dark"]}),
                        None,
                        0,
                    ))
                }
                Some(d) => {
                    let c = check_in(&o.p.dir, &d, None, 0);
                    if c.rejected {
                        let first = c
                            .messages
                            .iter()
                            .find(|m| m.is_error())
                            .map(|m| m.text.clone())
                            .unwrap_or_default();
                        return Err(invalid(first));
                    }
                    fsip_cli::fsutil::write_json_pretty(&path, &d)?;
                    Ok(c)
                }
            }
        })
        .await
    }

    /// Checks an (unsaved) look for preview and check bar. `at`: time
    /// travel for variants (Unix seconds), otherwise now.
    pub async fn look_check(
        &self,
        doc: Value,
        at: Option<i64>,
        tz_offset_min: i32,
    ) -> Result<LookCheck> {
        let dir = self.with(|o| Ok(o.p.dir.clone())).await?;
        let now = at.or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|d| i64::try_from(d.as_secs()).ok())
        });
        tokio::task::spawn_blocking(move || check_in(&dir, &doc, now, tz_offset_min))
            .await
            .map_err(|e| invalid(e.to_string()))
    }

    /// Checks a file (drag and drop or "Choose file") and imports it
    /// under `assets/`. Errors carry the checker's message.
    pub async fn look_import(&self, path: &str) -> Result<Imported> {
        let p = Path::new(path);
        let meta = std::fs::metadata(p)?;
        if meta.len() > fsip_look::limits::VIDEO_BYTES {
            return Err(invalid("The file is larger than 8 MB."));
        }
        let bytes = std::fs::read(p)?;
        let probe = fsip_look::media::probe(&bytes).map_err(|m| invalid(m.text))?;
        let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("media");
        let key = key_from(name);
        let mut entry = serde_json::json!({
            "hash": probe.hash, "kind": probe.kind, "mime": probe.mime, "bytes": probe.bytes,
        });
        if let (Some(w), Some(h)) = (probe.w, probe.h) {
            entry["w"] = w.into();
            entry["h"] = h.into();
        }
        match probe.kind.as_str() {
            "image" => {
                entry["decorative"] = true.into();
                if entry["mime"] == "image/png"
                    && probe.w.is_some_and(|w| w <= 1024)
                    && probe.h.is_some_and(|h| h <= 1024)
                    && name.contains("pattern")
                {
                    entry["kind"] = "pattern".into();
                }
            }
            "anim" => {
                entry["frames"] = probe.frames.unwrap_or(0).into();
                entry["ms"] = probe.ms.unwrap_or(0).into();
                if probe.mime == "image/png" {
                    entry["mime"] = "image/apng".into();
                }
            }
            "video" => {
                let codec = probe.codec.clone().unwrap_or_default();
                entry = serde_json::json!({
                    "kind": "video", "w": probe.w, "h": probe.h, "ms": probe.ms,
                    "fps": probe.fps.map(|f| f.round()).unwrap_or(30.0),
                    "renditions": [{"hash": probe.hash, "mime": probe.mime, "codec": codec, "bytes": probe.bytes}],
                });
            }
            "font" => {
                entry["license"] = "OFL-1.1".into();
            }
            _ => {}
        }
        // Check individually (rebuild succeeds, flashes, containers).
        let decl: fsip_look::AssetDecl = {
            let doc = serde_json::json!({"look": 1, "schemes": ["light"], "assets": {key.clone(): entry.clone()}});
            let mut v = Vec::new();
            let look = fsip_look::check::look(&doc, &mut v);
            match look.and_then(|l| l.assets.get(&key).cloned()) {
                Some(d) => d,
                None => {
                    let why = v.iter().find(|m| m.is_error()).map(|m| m.text.clone());
                    // A video still needs a still image: the rest is checked.
                    if probe.kind == "video" {
                        return self.store_import(&bytes, key, entry).await;
                    }
                    return Err(invalid(
                        why.unwrap_or_else(|| "The file cannot be used.".into()),
                    ));
                }
            }
        };
        if let Err(m) = fsip_look::media::check_asset(&key, &decl, &bytes, 0) {
            return Err(invalid(
                m.first().map(|m| m.text.clone()).unwrap_or_default(),
            ));
        }
        self.store_import(&bytes, key, entry).await
    }

    async fn store_import(&self, bytes: &[u8], key: String, entry: Value) -> Result<Imported> {
        self.with(|o| {
            fsip_cli::look::store_asset(&o.p, bytes)?;
            Ok(Imported { key, entry })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn keys_from_names() {
        assert_eq!(key_from("Winter Sky"), "winter_sky");
        assert_eq!(key_from("2024-hero"), "m_2024_hero");
        assert_eq!(key_from("ÄÖÜ"), "m");
        assert!(fsip_look::check::is_name(&key_from(
            "a very long file name with many many words in it"
        )));
    }
}
