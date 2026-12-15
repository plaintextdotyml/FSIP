//! Components of a release manifest (spec §7 "Components", change 2027-01-J1):
//! selectable parts of the files of the same release (language packs, HD textures,
//! server program …). Validation rules and selection live here so that client, CLI,
//! Studio and server apply the same rules.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::error::ProtocolError;
use crate::manifest::{LaunchEntry, ManifestPart, ReleaseManifest};
use crate::tagged::OpenTagged;
use crate::text::{LocalizedText, fallback_chain};

/// Maximum number of components per manifest.
pub const MAX_COMPONENTS: usize = 64;
/// Maximum depth of `requires` chains.
pub const MAX_REQUIRES_DEPTH: usize = 4;
/// Longest label (characters per language).
pub const MAX_LABEL_CHARS: usize = 60;
/// Reserved ID of the base part.
pub const BASE: &str = "base";

/// Preselection of a component: `true`, `false` or `"language"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ComponentDefault {
    /// Fixed on or off.
    Flag(bool),
    /// Kind of preselection (`language`).
    Mode(String),
}

impl ComponentDefault {
    /// Preselection by language?
    pub fn is_language(&self) -> bool {
        matches!(self, Self::Mode(m) if m == "language")
    }
}

/// A component (manifest head).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Component {
    /// ID (`^[a-z][a-z0-9_-]{0,31}$`, not `base`).
    pub id: String,
    /// Label (required except with `hidden`).
    pub label: Option<LocalizedText>,
    /// Preselection.
    pub default: Option<ComponentDefault>,
    /// Languages (BCP 47), required with `default: "language"`.
    pub languages: Option<Vec<String>>,
    /// Required components.
    pub requires: Option<Vec<String>>,
    /// Group.
    pub group: Option<String>,
    /// Only selectable via `requires`, never shown.
    pub hidden: Option<bool>,
    /// Installed size (bytes; shown before the parts are fetched).
    pub size: Option<u64>,
    /// Download size (sum of `stored_size`).
    pub download_size: Option<u64>,
}

impl Component {
    /// Hidden?
    pub fn is_hidden(&self) -> bool {
        self.hidden == Some(true)
    }

    /// Fixed preselected?
    pub fn is_default_on(&self) -> bool {
        self.default == Some(ComponentDefault::Flag(true))
    }
}

/// Group of components.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentGroup {
    /// ID.
    pub id: String,
    /// Label.
    pub label: Option<LocalizedText>,
    /// `any` (default) or `one`.
    pub select: Option<String>,
}

impl ComponentGroup {
    /// Exactly one component of the group?
    pub fn is_one(&self) -> bool {
        self.select.as_deref() == Some("one")
    }
}

/// Selected components (without the always-installed base part).
pub type Selection = BTreeSet<String>;

fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

fn label_too_long(l: &LocalizedText) -> bool {
    match l {
        LocalizedText::Plain(s) => s.chars().count() > MAX_LABEL_CHARS,
        LocalizedText::Map(m) => m.values().any(|s| s.chars().count() > MAX_LABEL_CHARS),
    }
}

fn components(head: &ReleaseManifest) -> &[Component] {
    head.components.as_deref().unwrap_or(&[])
}

fn by_id(head: &ReleaseManifest) -> BTreeMap<&str, &Component> {
    components(head)
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect()
}

/// Checks the components in the head (spec §7 "Components" items 1, 3, 4): IDs,
/// labels, preselection, `requires` (known, acyclic, depth ≤ 4),
/// groups and the references from `launch` and `install_steps`.
pub fn validate_components(head: &ReleaseManifest) -> Result<(), ProtocolError> {
    let inv = |m: String| Err(ProtocolError::Invalid(m));
    let list = components(head);
    if list.len() > MAX_COMPONENTS {
        return inv(format!("more than {MAX_COMPONENTS} components"));
    }
    let groups: BTreeMap<&str, &ComponentGroup> = head
        .component_groups
        .iter()
        .flatten()
        .map(|g| (g.id.as_str(), g))
        .collect();
    if groups.len() != head.component_groups.as_ref().map_or(0, Vec::len) {
        return inv("duplicate group".into());
    }
    let ids = by_id(head);
    if ids.len() != list.len() {
        return inv("duplicate component".into());
    }
    for c in list {
        if c.id == BASE || !valid_id(&c.id) {
            return inv(format!("component ID {:?} invalid", c.id));
        }
        match &c.label {
            None if !c.is_hidden() => return inv(format!("component {} without label", c.id)),
            Some(l) if label_too_long(l) => {
                return inv(format!("label of {} longer than {MAX_LABEL_CHARS}", c.id));
            }
            _ => {}
        }
        match &c.default {
            Some(ComponentDefault::Mode(m)) if m != "language" => {
                return inv(format!("default {m:?} of {} unknown", c.id));
            }
            Some(d) if d.is_language() && c.languages.as_ref().is_none_or(Vec::is_empty) => {
                return inv(format!("{}: default language without languages", c.id));
            }
            _ => {}
        }
        for r in c.requires.iter().flatten() {
            if !ids.contains_key(r.as_str()) {
                return inv(format!("{} requires unknown component {r}", c.id));
            }
        }
        if let Some(g) = &c.group {
            if !groups.contains_key(g.as_str()) {
                return inv(format!("{} in unknown group {g}", c.id));
            }
        }
    }
    // Cycles and depth.
    fn depth<'a>(
        id: &'a str,
        ids: &BTreeMap<&'a str, &'a Component>,
        path: &mut Vec<&'a str>,
    ) -> Result<usize, ProtocolError> {
        if path.contains(&id) {
            return Err(ProtocolError::Invalid(format!(
                "cycle in requires: {} → {id}",
                path.join(" → ")
            )));
        }
        path.push(id);
        let mut d = 0;
        if let Some(c) = ids.get(id) {
            for r in c.requires.iter().flatten() {
                d = d.max(1 + depth(r, ids, path)?);
            }
        }
        path.pop();
        Ok(d)
    }
    for c in list {
        if depth(&c.id, &ids, &mut Vec::new())? > MAX_REQUIRES_DEPTH {
            return inv(format!(
                "requires of {} deeper than {MAX_REQUIRES_DEPTH}",
                c.id
            ));
        }
    }
    for g in groups.values() {
        if g.is_one() {
            let defaults = list
                .iter()
                .filter(|c| c.group.as_deref() == Some(g.id.as_str()) && c.is_default_on())
                .count();
            if defaults != 1 {
                return inv(format!(
                    "group {} (select one) needs exactly one component with default true",
                    g.id
                ));
            }
        } else if g.select.as_deref().is_some_and(|s| s != "any") {
            return inv(format!("select {:?} of group {} unknown", g.select, g.id));
        }
    }
    for l in head.launch.iter().flatten() {
        for c in l.components.iter().flatten() {
            if !ids.contains_key(c.as_str()) {
                return inv(format!("launch {} names unknown component {c}", l.id));
            }
        }
    }
    for s in head.install_steps.iter().flatten() {
        if let OpenTagged::Known(k) = s {
            if let Some(c) = k.component() {
                if !ids.contains_key(c) {
                    return inv(format!(
                        "step {} names unknown component {c}",
                        k.type_name()
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Component per path from the parts (`None` = base part).
pub fn path_components(parts: &[ManifestPart]) -> BTreeMap<String, Option<String>> {
    parts
        .iter()
        .flat_map(|p| p.files.iter())
        .filter_map(OpenTagged::known)
        .map(|k| (k.path().to_owned(), k.component().map(str::to_owned)))
        .collect()
}

/// Checks the files against the components (spec §7 "Components" items 2 and 4): every
/// named component exists; `exec` of a launch entry and `program`/`driver`
/// of a step are in the base part or in one of the named components.
pub fn validate_component_files(
    head: &ReleaseManifest,
    parts: &[ManifestPart],
) -> Result<(), ProtocolError> {
    let inv = |m: String| Err(ProtocolError::Invalid(m));
    let ids = by_id(head);
    let paths = path_components(parts);
    for (p, c) in &paths {
        if let Some(c) = c {
            if !ids.contains_key(c.as_str()) {
                return inv(format!("{p} belongs to unknown component {c}"));
            }
        }
    }
    let allowed = |path: &str, comps: &[&str]| match paths.get(path) {
        Some(None) | None => true,
        Some(Some(c)) => comps.contains(&c.as_str()),
    };
    for l in head.launch.iter().flatten() {
        let comps: Vec<&str> = l.components.iter().flatten().map(String::as_str).collect();
        if !allowed(&l.exec, &comps) {
            return inv(format!(
                "launch {}: {} is in a component that is not named",
                l.id, l.exec
            ));
        }
    }
    for s in head.install_steps.iter().flatten() {
        if let OpenTagged::Known(k) = s {
            if let Some(p) = k.program_path() {
                let comps: Vec<&str> = k.component().into_iter().collect();
                if !allowed(p, &comps) {
                    return inv(format!(
                        "step {}: {p} is in a component that is not named",
                        k.type_name()
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Does one of the component's languages match the user's languages
/// (fallback chain spec §13.10: `de-AT` matches `de`)?
fn language_match(c: &Component, user: &[&str]) -> Option<usize> {
    let chain = fallback_chain(user);
    let langs = c.languages.as_deref().unwrap_or(&[]);
    chain.iter().position(|u| {
        langs.iter().any(|l| {
            l.eq_ignore_ascii_case(u)
                || l.split('-')
                    .next()
                    .is_some_and(|p| p.eq_ignore_ascii_case(u))
        })
    })
}

/// Preselection per spec §7 "Components" item 6: `default: true`, with `"language"` the
/// matching languages; in `one` groups the best-matching language, otherwise the default.
/// The result includes all components needed via `requires`.
pub fn default_selection(head: &ReleaseManifest, languages: &[&str]) -> Selection {
    let mut sel = Selection::new();
    for c in components(head) {
        let on = match &c.default {
            Some(ComponentDefault::Flag(b)) => *b,
            Some(d) if d.is_language() => language_match(c, languages).is_some(),
            _ => false,
        };
        if on && !c.is_hidden() {
            sel.insert(c.id.clone());
        }
    }
    for g in head
        .component_groups
        .iter()
        .flatten()
        .filter(|g| g.is_one())
    {
        let members: Vec<&Component> = components(head)
            .iter()
            .filter(|c| c.group.as_deref() == Some(g.id.as_str()))
            .collect();
        let best = members
            .iter()
            .filter(|c| {
                c.default
                    .as_ref()
                    .is_some_and(ComponentDefault::is_language)
            })
            .filter_map(|c| language_match(c, languages).map(|r| (r, *c)))
            .min_by_key(|(r, _)| *r)
            .map(|(_, c)| c)
            .or_else(|| members.iter().copied().find(|c| c.is_default_on()));
        for m in &members {
            sel.remove(&m.id);
        }
        if let Some(b) = best {
            sel.insert(b.id.clone());
        }
    }
    close_requires(head, sel)
}

fn close_requires(head: &ReleaseManifest, mut sel: Selection) -> Selection {
    let ids = by_id(head);
    let mut todo: Vec<String> = sel.iter().cloned().collect();
    while let Some(id) = todo.pop() {
        if let Some(c) = ids.get(id.as_str()) {
            for r in c.requires.iter().flatten() {
                if sel.insert(r.clone()) {
                    todo.push(r.clone());
                }
            }
        }
    }
    sel
}

/// Turns a desired selection into a valid one: unknown and hidden
/// IDs are dropped, `requires` is resolved, `one` groups have exactly
/// one component (the default if none, the first in manifest
/// order if several).
pub fn resolve_selection(head: &ReleaseManifest, wanted: &Selection) -> Selection {
    let ids = by_id(head);
    let mut sel: Selection = wanted
        .iter()
        .filter(|w| ids.get(w.as_str()).is_some_and(|c| !c.is_hidden()))
        .cloned()
        .collect();
    for g in head
        .component_groups
        .iter()
        .flatten()
        .filter(|g| g.is_one())
    {
        let members: Vec<&Component> = components(head)
            .iter()
            .filter(|c| c.group.as_deref() == Some(g.id.as_str()))
            .collect();
        let keep = members
            .iter()
            .find(|c| sel.contains(&c.id))
            .or_else(|| members.iter().find(|c| c.is_default_on()))
            .map(|c| c.id.clone());
        for m in &members {
            sel.remove(&m.id);
        }
        if let Some(k) = keep {
            sel.insert(k);
        }
    }
    close_requires(head, sel)
}

/// Is an entry with this component in the selection? The base part always is.
pub fn selected(component: Option<&str>, sel: &Selection) -> bool {
    component.is_none_or(|c| sel.contains(c))
}

/// Is a launch entry available with this selection?
pub fn launch_available(l: &LaunchEntry, sel: &Selection) -> bool {
    l.components.iter().flatten().all(|c| sel.contains(c))
}

/// Size (installed, to download) of a selection from the parts.
pub fn selection_size(parts: &[ManifestPart], sel: &Selection) -> (u64, u64) {
    let mut size = 0;
    let mut download = 0;
    for k in parts
        .iter()
        .flat_map(|p| p.files.iter())
        .filter_map(OpenTagged::known)
    {
        if let crate::manifest::KnownEntry::File {
            size: s,
            chunks,
            component,
            ..
        } = k
        {
            if selected(component.as_deref(), sel) {
                size += s;
                download += chunks
                    .iter()
                    .map(|c| c.stored_size.unwrap_or(c.size))
                    .sum::<u64>();
            }
        }
    }
    (size, download)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn head(v: serde_json::Value) -> ReleaseManifest {
        let mut base = json!({"item": "de.x.snake", "seq": 1,
            "target": {"os": "linux", "arch": "x64"}, "size": 0, "parts": []});
        for (k, val) in v.as_object().unwrap() {
            base[k] = val.clone();
        }
        serde_json::from_value(base).unwrap()
    }

    fn sample() -> ReleaseManifest {
        head(json!({
            "components": [
                {"id": "hd", "label": {"en": "HD textures"}, "default": false},
                {"id": "voice-common", "hidden": true},
                {"id": "voice-de", "group": "voice", "label": "German voices", "default": "language",
                 "languages": ["de"], "requires": ["voice-common"]},
                {"id": "voice-en", "group": "voice", "label": "English voices", "default": "language",
                 "languages": ["en"], "requires": ["voice-common"]},
                {"id": "server", "label": "Dedicated server", "default": false}],
            "component_groups": [{"id": "voice", "label": "Voices"}],
            "launch": [{"id": "default", "exec": "bin/snake"},
                       {"id": "server", "exec": "bin/snaked", "components": ["server"]}]
        }))
    }

    #[test]
    fn valid_and_defaults() {
        let h = sample();
        validate_components(&h).unwrap();
        let sel = default_selection(&h, &["de-AT"]);
        assert_eq!(
            sel.iter().map(String::as_str).collect::<Vec<_>>(),
            ["voice-common", "voice-de"]
        );
        let sel = resolve_selection(&h, &["server".into(), "voice-common".into()].into());
        assert_eq!(
            sel.iter().map(String::as_str).collect::<Vec<_>>(),
            ["server"]
        );
        assert!(launch_available(&h.launch.as_ref().unwrap()[1], &sel));
    }

    #[test]
    fn rejects() {
        let bad = [
            json!({"components": [{"id": "a", "label": "A", "requires": ["b"]},
                                  {"id": "b", "label": "B", "requires": ["a"]}]}),
            json!({"components": [{"id": "base", "label": "B"}]}),
            json!({"components": [{"id": "Hd", "label": "B"}]}),
            json!({"components": [{"id": "../x", "label": "B"}]}),
            json!({"components": [{"id": "a"}]}),
            json!({"components": [{"id": "a", "label": "A", "default": "language"}]}),
            json!({"components": [{"id": "a", "label": "A", "group": "g"}],
                   "component_groups": [{"id": "g", "select": "one"}]}),
            json!({"components": [{"id": "a", "label": "A"}],
                   "launch": [{"id": "x", "exec": "a", "components": ["zz"]}]}),
            json!({"components": [{"id": "a", "label": "x".repeat(61)}]}),
            json!({"components": [{"id": "a", "label": "A", "requires": ["b"]},
                                  {"id": "b", "label": "B", "requires": ["c"]},
                                  {"id": "c", "label": "C", "requires": ["d"]},
                                  {"id": "d", "label": "D", "requires": ["e"]},
                                  {"id": "e", "label": "E", "requires": ["f"]},
                                  {"id": "f", "label": "F"}]}),
            json!({"components": (0..65).map(|i| json!({"id": format!("c{i}"), "label": "C"})).collect::<Vec<_>>()}),
        ];
        for b in bad {
            assert!(validate_components(&head(b.clone())).is_err(), "{b}");
        }
    }

    #[test]
    fn files_and_exec() {
        let h = sample();
        let part: ManifestPart = serde_json::from_value(json!({"files": [
            {"type": "file", "path": "bin/snaked", "size": 0, "chunks": [], "component": "hd"}]}))
        .unwrap();
        assert!(validate_component_files(&h, &[part]).is_err());
        let part: ManifestPart = serde_json::from_value(json!({"files": [
            {"type": "file", "path": "x", "size": 0, "chunks": [], "component": "nope"}]}))
        .unwrap();
        assert!(validate_component_files(&h, &[part]).is_err());
    }
}
