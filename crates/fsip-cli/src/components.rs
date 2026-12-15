//! Components of an item (spec §7 "Components", change 2027-01-J1) from
//! `items/<id>/components.toml`: rules made of folders and patterns assign every file of the
//! build folder to exactly one component; without a match it belongs to the base part.
//!
//! ```toml
//! [[component]]
//! id = "hd"
//! label = "HD textures"
//! default = false          # true, false or "language"
//! paths = ["data/hd/**"]
//!
//! [[component]]
//! id = "voice-de"
//! label = "German voices"
//! default = "language"
//! languages = ["de"]
//! group = "voice"
//! paths = ["audio/de/**"]
//!
//! [[group]]
//! id = "voice"
//! label = "Voices"
//!
//! [[launch]]
//! id = "server"
//! label = "Start server"
//! exec = "bin/snaked"
//! components = ["server"]
//! ```
//!
//! The IDs are the same on every platform; a rule without a match is a notice,
//! not a block (a platform may for example have no server).

use std::collections::BTreeMap;
use std::path::Path;

use fsip_protocol::components::{Component, ComponentDefault, ComponentGroup};
use fsip_protocol::{LaunchEntry, LocalizedText};
use serde::{Deserialize, Serialize};

use crate::error::{CliError, Result};

/// Preselection in the file: `true`, `false` or `"language"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DefaultRule {
    /// On/off.
    Flag(bool),
    /// `language`.
    Mode(String),
}

/// A component with its path rules.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentRule {
    /// ID.
    pub id: String,
    /// Label (English or a language object).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Preselection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<DefaultRule>,
    /// Languages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// Requires.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// Group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Hidden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Patterns relative to the build folder (`data/hd/**`, `bin/server*`, `docs/`).
    #[serde(default)]
    pub paths: Vec<String>,
}

/// Group.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupRule {
    /// ID.
    pub id: String,
    /// Label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// `any` or `one`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub select: Option<String>,
}

/// Additional launch entry (e.g. server), bound to components.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchRule {
    /// ID.
    pub id: String,
    /// Label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Program relative to the build folder.
    pub exec: String,
    /// Arguments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Only applies with these components.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<String>,
}

/// Content of `components.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentsFile {
    /// Components in order.
    #[serde(default, rename = "component", skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<ComponentRule>,
    /// Groups.
    #[serde(default, rename = "group", skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupRule>,
    /// Further launch entries.
    #[serde(default, rename = "launch", skip_serializing_if = "Vec::is_empty")]
    pub launch: Vec<LaunchRule>,
}

/// Assignment of the files of a build folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Assignment {
    /// Path → component (missing = base part).
    pub by_path: BTreeMap<String, String>,
    /// Components whose rules match no file.
    pub unmatched: Vec<String>,
}

/// Does `path` match the pattern? `**` = any number of folders, `*` and `?` within
/// a name; a pattern ending in `/` or without wildcards also matches everything
/// below it.
pub fn glob_match(pattern: &str, path: &str) -> bool {
    let pat = pattern
        .trim()
        .trim_start_matches("./")
        .trim_start_matches('/');
    if pat.is_empty() {
        return false;
    }
    if let Some(dir) = pat.strip_suffix('/') {
        return path == dir || path.starts_with(&format!("{dir}/"));
    }
    if !pat.contains(['*', '?']) {
        return path == pat || path.starts_with(&format!("{pat}/"));
    }
    let p: Vec<&str> = pat.split('/').collect();
    let s: Vec<&str> = path.split('/').collect();
    fn seg(p: &[u8], s: &[u8]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(b'*'), _) => seg(&p[1..], s) || (!s.is_empty() && seg(p, &s[1..])),
            (Some(b'?'), Some(_)) => seg(&p[1..], &s[1..]),
            (Some(a), Some(b)) if a == b => seg(&p[1..], &s[1..]),
            _ => false,
        }
    }
    fn walk(p: &[&str], s: &[&str]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(&"**"), _) => walk(&p[1..], s) || (!s.is_empty() && walk(p, &s[1..])),
            (Some(a), Some(b)) => seg(a.as_bytes(), b.as_bytes()) && walk(&p[1..], &s[1..]),
            _ => false,
        }
    }
    walk(&p, &s)
}

impl ComponentsFile {
    /// Reads `components.toml` (if the file is missing: no components).
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(s) => {
                toml::from_str(&s).map_err(|e| CliError::Usage(format!("{}: {e}", path.display())))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(CliError::Io {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    /// Writes the file.
    pub fn save(&self, path: &Path) -> Result<()> {
        let s = toml::to_string_pretty(self)
            .map_err(|e| CliError::Usage(format!("components.toml: {e}")))?;
        crate::fsutil::write_atomic(path, s.as_bytes())
    }

    /// Empty?
    pub fn is_empty(&self) -> bool {
        self.components.is_empty() && self.launch.is_empty()
    }

    /// Assigns every path to the first component whose rule matches.
    pub fn assign<'a>(&self, paths: impl IntoIterator<Item = &'a str>) -> Assignment {
        let mut a = Assignment::default();
        let mut hits: BTreeMap<&str, usize> = BTreeMap::new();
        for path in paths {
            if let Some(c) = self
                .components
                .iter()
                .find(|c| c.paths.iter().any(|g| glob_match(g, path)))
            {
                *hits.entry(&c.id).or_default() += 1;
                a.by_path.insert(path.to_owned(), c.id.clone());
            }
        }
        a.unmatched = self
            .components
            .iter()
            .filter(|c| !c.paths.is_empty() && !hits.contains_key(c.id.as_str()))
            .map(|c| c.id.clone())
            .collect();
        a
    }

    /// Components for the manifest head with sizes (`sizes`: id → (installed, to download)).
    pub fn to_manifest(
        &self,
        sizes: &BTreeMap<String, (u64, u64)>,
    ) -> (Option<Vec<Component>>, Option<Vec<ComponentGroup>>) {
        let comps: Vec<Component> = self
            .components
            .iter()
            .map(|c| Component {
                id: c.id.clone(),
                label: c.label.as_deref().map(LocalizedText::from),
                default: c.default.as_ref().map(|d| match d {
                    DefaultRule::Flag(b) => ComponentDefault::Flag(*b),
                    DefaultRule::Mode(m) => ComponentDefault::Mode(m.clone()),
                }),
                languages: (!c.languages.is_empty()).then(|| c.languages.clone()),
                requires: (!c.requires.is_empty()).then(|| c.requires.clone()),
                group: c.group.clone(),
                hidden: c.hidden.then_some(true),
                size: sizes.get(&c.id).map(|s| s.0),
                download_size: sizes.get(&c.id).map(|s| s.1),
            })
            .collect();
        let groups: Vec<ComponentGroup> = self
            .groups
            .iter()
            .map(|g| ComponentGroup {
                id: g.id.clone(),
                label: g.label.as_deref().map(LocalizedText::from),
                select: g.select.clone(),
            })
            .collect();
        (
            (!comps.is_empty()).then_some(comps),
            (!groups.is_empty()).then_some(groups),
        )
    }

    /// Further launch entries for the manifest head.
    pub fn launch_entries(&self) -> Vec<LaunchEntry> {
        self.launch
            .iter()
            .map(|l| LaunchEntry {
                id: l.id.clone(),
                label: l.label.as_deref().map(LocalizedText::from),
                exec: l.exec.clone(),
                args: (!l.args.is_empty()).then(|| l.args.clone()),
                workdir: Some(".".into()),
                env: None,
                components: (!l.components.is_empty()).then(|| l.components.clone()),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob_match("data/hd/**", "data/hd/a/b.pak"));
        assert!(glob_match("data/hd/", "data/hd/a.pak"));
        assert!(glob_match("data/hd", "data/hd/a.pak"));
        assert!(!glob_match("data/hd", "data/hdx/a.pak"));
        assert!(glob_match("bin/server*", "bin/server.exe"));
        assert!(!glob_match("bin/server*", "bin/x/server"));
        assert!(glob_match("**/*.de.ogg", "audio/x/line.de.ogg"));
        assert!(!glob_match("", "x"));
    }

    #[test]
    fn assign_and_unmatched() {
        let f: ComponentsFile = toml::from_str(
            r#"
[[component]]
id = "hd"
label = "HD textures"
paths = ["data/hd/**"]
[[component]]
id = "server"
label = "Dedicated server"
paths = ["bin/snaked"]
"#,
        )
        .unwrap();
        let a = f.assign(["data/hd/x.pak", "bin/snake", "data/lo.pak"]);
        assert_eq!(
            a.by_path.get("data/hd/x.pak").map(String::as_str),
            Some("hd")
        );
        assert!(!a.by_path.contains_key("bin/snake"));
        assert_eq!(a.unmatched, vec!["server".to_string()]);
    }
}
