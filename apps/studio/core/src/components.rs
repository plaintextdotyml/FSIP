//! Releases → "Components…" (change 2027-01-J1): rules from folders and patterns,
//! stored as `items/<id>/components.toml` (same IDs per platform), with a
//! size preview from the newest packed release.

use fsip_cli::components::{ComponentRule, ComponentsFile, DefaultRule, GroupRule, LaunchRule};
use fsip_cli::project::parse_item_id;
use fsip_protocol::{KnownEntry, OpenTagged, ReleaseList};
use serde::{Deserialize, Serialize};

use crate::Studio;
use crate::error::{Result, StudioError};

/// A component in the form.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComponentRow {
    /// ID (`hd`, `voice-de`).
    pub id: String,
    /// Name ("HD textures").
    pub label: String,
    /// Preselection: `on`, `off`, `language`.
    pub default: String,
    /// Languages (with `language`).
    pub languages: Vec<String>,
    /// "Needs": other components.
    pub requires: Vec<String>,
    /// Group.
    pub group: String,
    /// Hidden.
    pub hidden: bool,
    /// Folders and patterns (`data/hd/**`).
    pub paths: Vec<String>,
}

/// Group in the form.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupRow {
    /// ID.
    pub id: String,
    /// Name.
    pub label: String,
    /// Exactly one.
    pub one: bool,
}

/// Additional launch entry (e.g. "Start server").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchRow {
    /// ID.
    pub id: String,
    /// Name.
    pub label: String,
    /// Program.
    pub exec: String,
    /// Required components.
    pub components: Vec<String>,
}

/// Preview of a component.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PreviewRow {
    /// ID (`base` = base part).
    pub id: String,
    /// Files.
    pub files: usize,
    /// Size.
    pub size: u64,
}

/// "Components" form.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComponentsForm {
    /// Content.
    pub item: String,
    /// Components.
    pub components: Vec<ComponentRow>,
    /// Groups.
    pub groups: Vec<GroupRow>,
    /// Additional launch entries.
    pub launch: Vec<LaunchRow>,
    /// Preview (output only): base part and each component.
    #[serde(skip_deserializing)]
    pub preview: Vec<PreviewRow>,
    /// Platform and version of the preview (output only).
    #[serde(skip_deserializing)]
    pub preview_of: Option<String>,
    /// Components whose rules match no file (output only).
    #[serde(skip_deserializing)]
    pub unmatched: Vec<String>,
}

fn to_form(item: &str, f: &ComponentsFile) -> ComponentsForm {
    ComponentsForm {
        item: item.to_owned(),
        components: f
            .components
            .iter()
            .map(|c| ComponentRow {
                id: c.id.clone(),
                label: c.label.clone().unwrap_or_default(),
                default: match &c.default {
                    Some(DefaultRule::Flag(true)) => "on".into(),
                    Some(DefaultRule::Mode(m)) => m.clone(),
                    _ => "off".into(),
                },
                languages: c.languages.clone(),
                requires: c.requires.clone(),
                group: c.group.clone().unwrap_or_default(),
                hidden: c.hidden,
                paths: c.paths.clone(),
            })
            .collect(),
        groups: f
            .groups
            .iter()
            .map(|g| GroupRow {
                id: g.id.clone(),
                label: g.label.clone().unwrap_or_default(),
                one: g.select.as_deref() == Some("one"),
            })
            .collect(),
        launch: f
            .launch
            .iter()
            .map(|l| LaunchRow {
                id: l.id.clone(),
                label: l.label.clone().unwrap_or_default(),
                exec: l.exec.clone(),
                components: l.components.clone(),
            })
            .collect(),
        ..Default::default()
    }
}

fn trimmed(v: &[String]) -> Vec<String> {
    v.iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

fn to_file(f: &ComponentsForm) -> ComponentsFile {
    let opt = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_owned());
    ComponentsFile {
        components: f
            .components
            .iter()
            .map(|c| ComponentRule {
                id: c.id.trim().to_owned(),
                label: opt(&c.label),
                default: match c.default.as_str() {
                    "on" => Some(DefaultRule::Flag(true)),
                    "language" => Some(DefaultRule::Mode("language".into())),
                    _ => Some(DefaultRule::Flag(false)),
                },
                languages: trimmed(&c.languages),
                requires: trimmed(&c.requires),
                group: opt(&c.group),
                hidden: c.hidden,
                paths: trimmed(&c.paths),
            })
            .collect(),
        groups: f
            .groups
            .iter()
            .map(|g| GroupRule {
                id: g.id.trim().to_owned(),
                label: opt(&g.label),
                select: g.one.then(|| "one".into()),
            })
            .collect(),
        launch: f
            .launch
            .iter()
            .map(|l| LaunchRule {
                id: l.id.trim().to_owned(),
                label: opt(&l.label),
                exec: l.exec.trim().to_owned(),
                args: Vec::new(),
                components: trimmed(&l.components),
            })
            .collect(),
    }
}

/// Checks the rules as when packing (IDs, groups, `requires`, launch entries).
fn check(file: &ComponentsFile) -> Result<()> {
    let (components, component_groups) = file.to_manifest(&Default::default());
    let head = fsip_protocol::ReleaseManifest {
        item: "x.check".into(),
        seq: 1,
        target: fsip_protocol::PlatformTarget {
            os: fsip_protocol::Os::Any,
            arch: fsip_protocol::Arch::Any,
            min_os: None,
        },
        size: 0,
        parts: vec![],
        launch: Some(file.launch_entries()),
        save_paths: None,
        install_steps: None,
        target_dir: None,
        license_wrapped_keys: None,
        chunking: None,
        components,
        component_groups,
        keys: None,
    };
    fsip_protocol::components::validate_components(&head)
        .map_err(|e| StudioError::new("invalid", e.to_string()).with("field", "components"))
}

/// Reads the form plus preview from the newest packed release.
pub fn load(p: &fsip_cli::project::Project, item: &str) -> Result<ComponentsForm> {
    let id = parse_item_id(item)?;
    let file = ComponentsFile::load(&p.components_path(&id))?;
    let mut form = to_form(item, &file);
    let list: Option<ReleaseList> = fsip_cli::fsutil::read_json_opt(&p.releases_path(&id))?;
    let latest = list.as_ref().and_then(|l| {
        l.releases
            .iter()
            .filter(|r| !l.is_revoked(r.seq))
            .max_by_key(|r| r.seq)
            .and_then(|r| r.targets.first().map(|t| (r, t)))
    });
    if let Some((r, t)) = latest {
        if let Some((_, parts)) = fsip_cli::publish::refs::read_manifest(p, &t.manifest) {
            let files: Vec<(String, u64)> = parts
                .iter()
                .flat_map(|p| p.files.iter())
                .filter_map(OpenTagged::known)
                .filter_map(|k| match k {
                    KnownEntry::File { path, size, .. } => Some((path.clone(), *size)),
                    KnownEntry::Symlink { .. } => None,
                })
                .collect();
            let a = file.assign(files.iter().map(|(p, _)| p.as_str()));
            let mut rows: Vec<PreviewRow> = std::iter::once("base".to_owned())
                .chain(file.components.iter().map(|c| c.id.clone()))
                .map(|id| PreviewRow {
                    id,
                    ..Default::default()
                })
                .collect();
            for (path, size) in &files {
                let c = a.by_path.get(path).map_or("base", String::as_str);
                if let Some(row) = rows.iter_mut().find(|r| r.id == c) {
                    row.files += 1;
                    row.size += size;
                }
            }
            form.preview = rows;
            form.unmatched = a.unmatched;
            form.preview_of = Some(format!("{} {}/{}", r.version, t.os, t.arch));
        }
    }
    Ok(form)
}

/// Saves the rules (empty = remove the file). Applies from the next pack.
pub fn save(p: &fsip_cli::project::Project, f: &ComponentsForm) -> Result<ComponentsForm> {
    let id = parse_item_id(&f.item)?;
    let file = to_file(f);
    check(&file)?;
    let path = p.components_path(&id);
    if file.is_empty() {
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
    } else {
        std::fs::create_dir_all(p.item_dir(&id))?;
        file.save(&path)?;
    }
    load(p, &f.item)
}

impl Studio {
    /// Releases → "Components…".
    pub async fn components(&self, item: &str) -> Result<ComponentsForm> {
        self.with(|o| load(&o.p, item)).await
    }

    /// Saves the rules.
    pub async fn set_components(&self, f: ComponentsForm) -> Result<ComponentsForm> {
        self.with(|o| save(&o.p, &f)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_roundtrip_and_check() {
        let f = ComponentsForm {
            item: "de.x.game".into(),
            components: vec![
                ComponentRow {
                    id: "voice-de".into(),
                    label: "German voices".into(),
                    default: "language".into(),
                    languages: vec!["de".into()],
                    group: "voice".into(),
                    paths: vec!["audio/de/**".into()],
                    ..Default::default()
                },
                ComponentRow {
                    id: "server".into(),
                    label: "Dedicated server".into(),
                    default: "off".into(),
                    paths: vec!["bin/server*".into()],
                    ..Default::default()
                },
            ],
            groups: vec![GroupRow {
                id: "voice".into(),
                label: "Voices".into(),
                one: false,
            }],
            launch: vec![LaunchRow {
                id: "server".into(),
                label: "Start server".into(),
                exec: "bin/server".into(),
                components: vec!["server".into()],
            }],
            ..Default::default()
        };
        let file = to_file(&f);
        check(&file).unwrap();
        let back = to_form("de.x.game", &file);
        assert_eq!(back.components, f.components);
        assert_eq!(back.launch, f.launch);
        let mut bad = f.clone();
        bad.components[1].id = "base".into();
        assert!(check(&to_file(&bad)).is_err());
    }
}
