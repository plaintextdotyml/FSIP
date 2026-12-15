//! Relations between items (spec §6 "Relations", spec §7 `extends`, change
//! 2027-01-J1): limits per item, mutuality of `extends` and `addons`, and
//! the rule "an add-on never overwrites files of the base or of another
//! add-on". Shared by client, CLI, Studio and server.

use std::collections::{BTreeMap, BTreeSet};

use crate::common::ItemId;
use crate::error::ProtocolError;
use crate::item::Item;

/// Maximum number of entries in `addons`.
pub const MAX_ADDONS: usize = 500;
/// Maximum number of entries in `companion_of`.
pub const MAX_COMPANION_OF: usize = 8;
/// Maximum number of entries in `related`.
pub const MAX_RELATED: usize = 12;
/// Maximum number of entries in `contains`.
pub const MAX_CONTAINS: usize = 200;
/// Suffixes of the sibling folders of an install folder (staging, previous version).
pub const DIR_SIBLINGS: &[&str] = &["", ".fsip-staging", ".fsip-previous", ".fsip-failed"];

/// Checks the limits of an item's relations (spec §6 "Relations" items 1–5).
pub fn validate_relations(item: &Item) -> Result<(), ProtocolError> {
    let inv = |m: String| Err(ProtocolError::Invalid(m));
    let id = &item.entry.id;
    let r = item.relations.clone().unwrap_or_default();
    let n = |v: &Option<Vec<ItemId>>| v.as_ref().map_or(0, Vec::len);
    if n(&r.extends) > 1 {
        return inv(format!("{id}: extends names more than one item"));
    }
    if n(&r.addons) > MAX_ADDONS {
        return inv(format!("{id}: more than {MAX_ADDONS} addons"));
    }
    if n(&r.companion_of) > MAX_COMPANION_OF {
        return inv(format!("{id}: more than {MAX_COMPANION_OF} companion_of"));
    }
    if n(&r.related) > MAX_RELATED {
        return inv(format!("{id}: more than {MAX_RELATED} related"));
    }
    if n(&item.contains) > MAX_CONTAINS {
        return inv(format!("{id}: more than {MAX_CONTAINS} contains"));
    }
    if item.contains.is_some() && item.entry.kind.to_string() != "collection" {
        return inv(format!("{id}: contains only for kind collection"));
    }
    if r.extends.as_ref().is_some_and(|e| !e.is_empty())
        && r.companion_of.as_ref().is_some_and(|e| !e.is_empty())
    {
        return inv(format!("{id}: add-on and extra at the same time"));
    }
    let all = r
        .extends
        .iter()
        .chain(&r.addons)
        .chain(&r.companion_of)
        .chain(&r.related)
        .flatten()
        .chain(item.contains.iter().flatten());
    for x in all {
        if x == id {
            return inv(format!("{id}: relation to itself"));
        }
    }
    if item.entry.extends != r.extends && item.entry.extends.is_some() {
        return inv(format!(
            "{id}: extends differs between catalog and product page"
        ));
    }
    Ok(())
}

/// A finding of the check across all items of a state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationProblem {
    /// Affected item.
    pub item: String,
    /// Code (`addon_not_extending`, `unknown_item`, `addon_unlisted`, `chain`).
    pub code: &'static str,
    /// The other item.
    pub other: String,
}

/// Checks the relations of all items of a state against each other (spec §6.2 and 6.6):
/// every entry in `addons` carries `extends` to the base; named items
/// exist; an add-on does not extend an add-on. `addon_unlisted` (an add-on the
/// base does not list) is only a notice: Studio and CLI add it themselves.
pub fn check_relation_graph(items: &[&Item]) -> Vec<RelationProblem> {
    let by_id: BTreeMap<&str, &Item> = items.iter().map(|i| (i.entry.id.as_str(), *i)).collect();
    let rel = |i: &Item| i.relations.clone().unwrap_or_default();
    let mut out = Vec::new();
    let mut push = |item: &ItemId, code, other: &ItemId| {
        out.push(RelationProblem {
            item: item.to_string(),
            code,
            other: other.to_string(),
        });
    };
    for i in items {
        let r = rel(i);
        let id = &i.entry.id;
        for a in r.addons.iter().flatten() {
            match by_id.get(a.as_str()) {
                None => push(id, "unknown_item", a),
                Some(x) => {
                    if rel(x).extends.as_ref().and_then(|e| e.first()) != Some(id) {
                        push(id, "addon_not_extending", a);
                    }
                }
            }
        }
        if let Some(base) = r.extends.as_ref().and_then(|e| e.first()) {
            match by_id.get(base.as_str()) {
                None => push(id, "unknown_item", base),
                Some(b) => {
                    let rb = rel(b);
                    if rb.extends.as_ref().is_some_and(|e| !e.is_empty()) {
                        push(id, "chain", base);
                    }
                    if !rb.addons.iter().flatten().any(|x| x == id) {
                        push(id, "addon_unlisted", base);
                    }
                }
            }
        }
        for x in r
            .companion_of
            .iter()
            .chain(&i.contains)
            .flatten()
            .chain(i.entry.demo_of.iter())
        {
            if !by_id.contains_key(x.as_str()) {
                push(id, "unknown_item", x);
            }
        }
    }
    out
}

/// Paths per (item, `os/arch`) of the newest release: (`seq`, paths of all components).
pub type ReleasePaths = BTreeMap<(ItemId, String), (u64, Vec<String>)>;

/// Add-ons whose folder (`target_dir`, otherwise the item ID) coincides with files of their base
/// (any platform, all components) or with the folder of another add-on of the same
/// base (spec §7 `extends` (c)). Code `addon_overwrites`; `other` names the
/// affected paths.
pub fn addon_overwrites(items: &[&Item], release_paths: &ReleasePaths) -> Vec<RelationProblem> {
    let base_of = |it: &Item| -> Option<ItemId> {
        it.relations
            .as_ref()
            .and_then(|r| r.extends.as_ref())
            .and_then(|e| e.first())
            .cloned()
    };
    let dir_of = |it: &Item| {
        it.target_dir
            .clone()
            .unwrap_or_else(|| it.entry.id.to_string())
    };
    let mut out = Vec::new();
    for addon in items {
        let Some(base) = base_of(addon) else { continue };
        let dir = dir_of(addon);
        let others: Vec<String> = items
            .iter()
            .filter(|o| o.entry.id != addon.entry.id && base_of(o).as_ref() == Some(&base))
            .map(|o| dir_of(o))
            .collect();
        let mut hits: BTreeSet<String> =
            addon_collisions(std::iter::empty(), &dir, others.iter().map(String::as_str))
                .into_iter()
                .collect();
        for ((id, _), (_, paths)) in release_paths {
            if *id == base {
                hits.extend(addon_collisions(
                    paths.iter().map(String::as_str),
                    &dir,
                    std::iter::empty(),
                ));
            }
        }
        if !hits.is_empty() {
            out.push(RelationProblem {
                item: addon.entry.id.to_string(),
                code: "addon_overwrites",
                other: hits.into_iter().collect::<Vec<_>>().join(", "),
            });
        }
    }
    out
}

fn norm(p: &str) -> String {
    p.trim_matches('/').to_owned()
}

fn under(path: &str, dir: &str) -> bool {
    path == dir
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Paths at which an add-on with `target_dir` coincides with files of the base (all
/// components) or of other add-ons (their `target_dir`) (spec §7
/// `extends` (c)). An add-on gets its own folder, which together with its
/// siblings (staging, previous version) MUST be free; paths of the base inside it or
/// a file of the base in place of a folder on the way there are collisions.
/// Empty list = no collision.
pub fn addon_collisions<'a>(
    base_paths: impl IntoIterator<Item = &'a str>,
    target_dir: &str,
    other_addon_dirs: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    let dir = norm(target_dir);
    let mut out = BTreeSet::new();
    if dir.is_empty() || dir == "." {
        out.insert(String::from("."));
        return out.into_iter().collect();
    }
    let dirs: Vec<String> = DIR_SIBLINGS.iter().map(|s| format!("{dir}{s}")).collect();
    for p in base_paths {
        let p = norm(p);
        if dirs.iter().any(|d| under(&p, d)) || under(&dir, &p) {
            out.insert(p);
        }
    }
    for o in other_addon_dirs {
        let o = norm(o);
        let osibs: Vec<String> = DIR_SIBLINGS.iter().map(|s| format!("{o}{s}")).collect();
        if dirs
            .iter()
            .any(|d| osibs.iter().any(|x| under(x, d) || under(d, x)))
        {
            out.insert(o);
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collisions() {
        let base = ["bin/snake.exe", "data/levels/1.lvl", "dlc"];
        assert!(addon_collisions(base, "addons/pack1", []).is_empty());
        assert_eq!(addon_collisions(base, "bin", []), vec!["bin/snake.exe"]);
        assert_eq!(
            addon_collisions(base, "data", []),
            vec!["data/levels/1.lvl"]
        );
        assert_eq!(addon_collisions(base, "dlc/x", []), vec!["dlc"]);
        assert_eq!(addon_collisions(base, "", []), vec!["."]);
        assert_eq!(addon_collisions(base, "/", []), vec!["."]);
        assert_eq!(
            addon_collisions(base, "addons/a", ["addons"]),
            vec!["addons"]
        );
        assert_eq!(
            addon_collisions(base, "addons/a", ["addons/a"]),
            vec!["addons/a"]
        );
        assert!(addon_collisions(base, "addons/a", ["addons/ab"]).is_empty());
        assert_eq!(
            addon_collisions(["x.fsip-staging/f"], "x", []),
            vec!["x.fsip-staging/f"]
        );
    }
}
