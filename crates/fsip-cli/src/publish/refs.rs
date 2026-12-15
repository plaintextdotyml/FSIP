//! Collecting and checking references (spec §6 "Consistency"): images, manifests, parts and
//! chunks are copied into the output folder; if something is missing, publishing
//! aborts before a snapshot is created.

use std::collections::{BTreeMap, BTreeSet};

use fsip_protocol::{
    Blocks, Envelope, Item, ItemId, KnownBlock, KnownEntry, KnownLayoutBlock, Layout, ManifestPart,
    OpenTagged, ReleaseList, ReleaseManifest, Sha256Hash,
};

use crate::error::{Result, json_err};
use crate::fsutil;
use crate::project::Project;
use crate::publish::output::Output;

/// Collects errors instead of aborting at the first one.
#[derive(Debug, Default)]
pub struct Checker {
    /// Problems found.
    pub errors: Vec<String>,
    /// Chunks that are already on the server but not in this project
    /// (published from another device, `state/remote-objects.json`).
    pub remote: BTreeSet<Sha256Hash>,
    /// Paths (all components) of the newest release per item and platform
    /// (`os/arch` → (`seq`, paths)), for the add-on collision check.
    pub release_paths: BTreeMap<(ItemId, String), (u64, Vec<String>)>,
}

/// Chunks that are only on the server (see [`Checker::remote`]).
pub fn remote_path(p: &Project) -> std::path::PathBuf {
    p.path("state/remote-objects.json")
}

/// Reads [`remote_path`] (if the file is missing: empty).
pub fn load_remote(p: &Project) -> Result<BTreeSet<Sha256Hash>> {
    Ok(fsutil::read_json_opt(&remote_path(p))?.unwrap_or_default())
}

impl Checker {
    fn asset(&mut self, p: &Project, out: &mut Output, h: &Sha256Hash, ctx: &str) -> Result<()> {
        let src = p.asset_path(h);
        if src.exists() {
            out.asset(h, &src)
        } else {
            self.errors
                .push(format!("{ctx}: image {h} missing under assets/"));
            Ok(())
        }
    }

    fn blocks(&mut self, p: &Project, out: &mut Output, b: &Blocks, ctx: &str) -> Result<()> {
        for block in b {
            match block {
                OpenTagged::Known(KnownBlock::Image { asset, .. }) => {
                    self.asset(p, out, asset, ctx)?;
                }
                OpenTagged::Known(KnownBlock::Video { asset, poster, .. }) => {
                    self.asset(p, out, asset, ctx)?;
                    if let Some(pst) = poster {
                        self.asset(p, out, pst, ctx)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Images of a product page.
    pub fn item(&mut self, p: &Project, out: &mut Output, it: &Item) -> Result<()> {
        let ctx = format!("items/{}", it.entry.id);
        self.asset(p, out, &it.entry.icon, &ctx)?;
        for m in it.media.iter().flatten() {
            self.asset(p, out, &m.asset, &ctx)?;
            if let Some(pst) = &m.poster {
                self.asset(p, out, pst, &ctx)?;
            }
        }
        self.blocks(p, out, &it.description, &ctx)
    }

    /// Images of the posts of a news feed; named items must exist.
    pub fn news(
        &mut self,
        p: &Project,
        out: &mut Output,
        feed: &ItemId,
        posts: &[fsip_protocol::news::Post],
        ids: &BTreeSet<ItemId>,
    ) -> Result<()> {
        for x in posts {
            let ctx = format!("posts/{feed}/{}", x.head.id);
            if let Some(c) = &x.head.cover {
                self.asset(p, out, &c.asset, &ctx)?;
            }
            self.blocks(p, out, &x.blocks, &ctx)?;
            if let Some(i) = &x.head.item {
                if !ids.contains(i) {
                    self.errors.push(format!("{ctx}: item {i} does not exist"));
                }
            }
            if let Err(e) = x.validate() {
                self.errors.push(format!("{ctx}: {e}"));
            }
        }
        Ok(())
    }

    /// Release list: changelog images, manifests, parts, chunks, binding.
    pub fn releases(&mut self, p: &Project, out: &mut Output, list: &ReleaseList) -> Result<()> {
        let ctx = format!("releases/{}", list.item);
        for r in &list.releases {
            for c in r.changelog.iter().flatten() {
                self.blocks(p, out, &c.blocks, &ctx)?;
            }
            for t in &r.targets {
                let Some(head) = self.manifest(p, out, &t.manifest, &ctx)? else {
                    continue;
                };
                if head.item != list.item
                    || head.seq != r.seq
                    || head.target.os != t.os
                    || head.target.arch != t.arch
                {
                    self.errors.push(format!(
                        "{ctx}: manifest {} does not match seq {} {}/{}",
                        t.manifest, r.seq, t.os, t.arch
                    ));
                }
            }
        }
        Ok(())
    }

    fn manifest(
        &mut self,
        p: &Project,
        out: &mut Output,
        h: &Sha256Hash,
        ctx: &str,
    ) -> Result<Option<ReleaseManifest>> {
        let src = p.manifest_path(h);
        if !src.exists() {
            self.errors.push(format!(
                "{ctx}: manifest {h} missing under objects/manifests/"
            ));
            return Ok(None);
        }
        let bytes = fsutil::read(&src)?;
        if !h.matches(&bytes) {
            self.errors.push(format!("{ctx}: manifest {h} damaged"));
            return Ok(None);
        }
        out.content("manifests", &bytes)?;
        let payload = Envelope::from_slice(&bytes)?.payload_bytes()?;
        let head: ReleaseManifest =
            serde_json::from_slice(&payload).map_err(json_err(format!("Manifest {h}")))?;
        if let Err(e) = fsip_protocol::components::validate_components(&head) {
            self.errors.push(format!("{ctx}: components: {e}"));
        }
        let mut parts = Vec::new();
        for part in &head.parts {
            let ppath = p.manifest_path(&part.hash);
            if !ppath.exists() {
                self.errors
                    .push(format!("{ctx}: manifest part {} missing", part.hash));
                continue;
            }
            let pbytes = fsutil::read(&ppath)?;
            out.content("manifests", &pbytes)?;
            let mp: ManifestPart =
                serde_json::from_slice(&pbytes).map_err(json_err(format!("part {}", part.hash)))?;
            for e in &mp.files {
                if let OpenTagged::Known(KnownEntry::File { chunks, path, .. }) = e {
                    for c in chunks {
                        let cpath = p.chunk_path(&c.hash);
                        if cpath.exists() {
                            out.chunk(&c.hash, &cpath)?;
                        } else if self.remote.contains(&c.hash) {
                            // Already at the server; it checks on publishing.
                        } else {
                            self.errors
                                .push(format!("{ctx}: chunk {} of {path} missing", c.hash));
                        }
                    }
                }
            }
            parts.push(mp);
        }
        if let Err(e) = fsip_protocol::components::validate_component_files(&head, &parts) {
            self.errors.push(format!("{ctx}: components: {e}"));
        }
        let key = (
            head.item.clone(),
            format!("{}/{}", head.target.os, head.target.arch),
        );
        if self
            .release_paths
            .get(&key)
            .is_none_or(|(s, _)| *s < head.seq)
        {
            let paths = parts
                .iter()
                .flat_map(|p| p.files.iter())
                .filter_map(OpenTagged::known)
                .map(|k| k.path().to_owned())
                .collect();
            self.release_paths.insert(key, (head.seq, paths));
        }
        Ok(Some(head))
    }

    /// Relations (spec §6 "Relations", spec §7 `extends`), see [`relation_findings`].
    pub fn relations(&mut self, items: &[Item]) {
        for f in relation_findings(items, &self.release_paths) {
            self.errors.push(format!("items/{}: {}", f.item, f.detail));
        }
    }

    /// Layout: all fixed IDs must be in the catalog, including the start view.
    pub fn layout(&mut self, layout: &Layout, ids: &BTreeSet<ItemId>) {
        if let Some(s) = &layout.start {
            let ok = match s.to.as_str() {
                "item" => ids.contains(&ItemId::new(&s.id)),
                "tab" => layout.tabs.iter().any(|t| t.id == s.id),
                _ => false,
            };
            if !ok {
                self.errors.push(format!(
                    "layout: start view {} {} does not exist",
                    s.to, s.id
                ));
            }
        }
        for tab in &layout.tabs {
            for b in &tab.blocks {
                let OpenTagged::Known(kb) = b else { continue };
                let source = match kb {
                    KnownLayoutBlock::Hero(c)
                    | KnownLayoutBlock::Featured(c)
                    | KnownLayoutBlock::Row(c)
                    | KnownLayoutBlock::Grid(c)
                    | KnownLayoutBlock::List(c)
                    | KnownLayoutBlock::CategoryTiles(c)
                    | KnownLayoutBlock::Search(c)
                    | KnownLayoutBlock::Text(c)
                    | KnownLayoutBlock::Notice(c) => c.source.as_ref(),
                    KnownLayoutBlock::Repeat(_) => None,
                    KnownLayoutBlock::News(n) => {
                        if !ids.contains(&n.feed) {
                            self.errors
                                .push(format!("layout: news feed {} does not exist", n.feed));
                        }
                        None
                    }
                    // New blocks (change 2027-01-K1): see `layout_k1`.
                    _ => None,
                };
                for id in source.and_then(|s| s.ids.as_ref()).into_iter().flatten() {
                    if !ids.contains(id) {
                        self.errors
                            .push(format!("layout/{}: item {id} not in the catalog", tab.id));
                    }
                }
            }
        }
    }
}

impl Checker {
    /// Designed pages (change 2027-01-K1): layout and `page_blocks` per the
    /// protocol's rules; content-addressed images are copied.
    /// `look_keys`: keys of the images in the look (`None`: without a look, in which case
    /// images from the look are an error).
    pub fn pages(
        &mut self,
        p: &Project,
        out: &mut Output,
        layout: Option<&Layout>,
        items: &[Item],
        all_ids: &BTreeSet<ItemId>,
        look_keys: Option<&BTreeSet<String>>,
    ) -> Result<()> {
        use fsip_protocol::page;
        let ids: BTreeSet<String> = all_ids.iter().map(ToString::to_string).collect();
        let none = BTreeSet::new();
        let known = page::Known {
            items: Some(&ids),
            tabs: None,
            look_assets: Some(look_keys.unwrap_or(&none)),
        };
        if let Some(l) = layout {
            for i in page::validate_layout(l, &known) {
                self.errors.push(format!("layout{i}"));
            }
            for h in page::layout_assets(l) {
                self.asset(p, out, &h, "layout")?;
            }
        }
        for it in items {
            let Some(blocks) = &it.page_blocks else {
                continue;
            };
            let ctx = format!("items/{}", it.entry.id);
            for i in page::validate_page_blocks(blocks, &known) {
                self.errors.push(format!("{ctx}{i}"));
            }
            for h in page::page_assets(blocks) {
                self.asset(p, out, &h, &ctx)?;
            }
        }
        Ok(())
    }
}

/// Keys of the images (`kind` `image`) of a look document.
pub fn look_image_keys(look: &serde_json::Value) -> BTreeSet<String> {
    look.get("assets")
        .and_then(serde_json::Value::as_object)
        .map(|m| {
            m.iter()
                .filter(|(_, v)| v.get("kind").and_then(serde_json::Value::as_str) == Some("image"))
                .map(|(k, _)| k.clone())
                .collect()
        })
        .unwrap_or_default()
}

pub use fsip_protocol::relations::ReleasePaths;

/// A finding of the relation check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationFinding {
    /// Affected item.
    pub item: String,
    /// Code: `addon_overwrites`, `addon_not_extending`, `addon_chain`, `unknown_item`,
    /// `relations_invalid`.
    pub code: &'static str,
    /// Text (for the command line).
    pub detail: String,
    /// The other item or the affected paths (without text, for UIs).
    pub other: String,
}

/// Checks the relations of all items (spec §6 "Relations", spec §7 `extends`):
/// mutuality, known items, no chains of add-ons and no collision
/// of an add-on with the files of its base (any platform, all components)
/// or of other add-ons. Missing entries in `addons` are not a finding: publishing
/// adds them itself.
pub fn relation_findings(items: &[Item], release_paths: &ReleasePaths) -> Vec<RelationFinding> {
    let mut out = Vec::new();
    let refs: Vec<&Item> = items.iter().collect();
    for pr in fsip_protocol::relations::check_relation_graph(&refs) {
        let (code, detail) = match pr.code {
            "addon_unlisted" => continue,
            "addon_not_extending" => (
                "addon_not_extending",
                format!("add-on {} does not carry extends to this item", pr.other),
            ),
            "chain" => (
                "addon_chain",
                format!("extends {}, which is itself an add-on", pr.other),
            ),
            _ => ("unknown_item", format!("unknown item {}", pr.other)),
        };
        out.push(RelationFinding {
            item: pr.item,
            code,
            detail,
            other: pr.other,
        });
    }
    for it in items {
        if let Err(e) = fsip_protocol::relations::validate_relations(it) {
            out.push(RelationFinding {
                item: it.entry.id.to_string(),
                code: "relations_invalid",
                detail: e.to_string(),
                other: String::new(),
            });
        }
    }
    for pr in fsip_protocol::relations::addon_overwrites(&refs, release_paths) {
        out.push(RelationFinding {
            item: pr.item,
            code: "addon_overwrites",
            detail: format!("add-on would overwrite files of its base ({})", pr.other),
            other: pr.other,
        });
    }
    out
}

/// Reads the paths of the newest releases from the project (without output), for
/// [`relation_findings`] outside publishing (FSIP Studio).
pub fn project_release_paths(p: &Project, lists: &[ReleaseList]) -> ReleasePaths {
    let mut out = ReleasePaths::new();
    for list in lists {
        for r in list.releases.iter().filter(|r| !list.is_revoked(r.seq)) {
            for t in &r.targets {
                let Some((head, parts)) = read_manifest(p, &t.manifest) else {
                    continue;
                };
                let key = (list.item.clone(), format!("{}/{}", t.os, t.arch));
                if out.get(&key).is_none_or(|(s, _)| *s < head.seq) {
                    let paths = parts
                        .iter()
                        .flat_map(|p| p.files.iter())
                        .filter_map(OpenTagged::known)
                        .map(|k| k.path().to_owned())
                        .collect();
                    out.insert(key, (head.seq, paths));
                }
            }
        }
    }
    out
}

/// Head and parts of a manifest from the project (without signature verification).
pub fn read_manifest(p: &Project, h: &Sha256Hash) -> Option<(ReleaseManifest, Vec<ManifestPart>)> {
    let bytes = std::fs::read(p.manifest_path(h)).ok()?;
    let payload = Envelope::from_slice(&bytes).ok()?.payload_bytes().ok()?;
    let head: ReleaseManifest = serde_json::from_slice(&payload).ok()?;
    let parts = head
        .parts
        .iter()
        .map(|part| {
            std::fs::read(p.manifest_path(&part.hash))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
        })
        .collect::<Option<Vec<ManifestPart>>>()?;
    Some((head, parts))
}
