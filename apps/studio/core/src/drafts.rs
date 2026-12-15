//! Drafts and selective publishing.
//!
//! Everything Studio saves stays local until it is published. To show what
//! changed since the last publish, Studio remembers the last published state of
//! each content item (`state/studio-published.json`):
//! product page and release list exactly as published, plus the
//! store-wide settings (name, look, delivery, legal notice, layout).
//!
//! With selective publishing, unselected content gets its remembered
//! state ([`fsip_cli::publish::SourceOverrides`]); the new snapshot contains the
//! same signed files for it as before (same bytes, same version).
//!
//! **Migrating older projects:** if the file is missing, Studio reads the published
//! state from the output folder of the last publish (`out/`, signed
//! files per `state/publish.json`). If a file is missing there, the local state
//! counts as published (`assumed`), so published content never disappears.

use std::collections::{BTreeMap, BTreeSet};

use fsip_cli::project::{Project, parse_item_id};
use fsip_cli::publish::{SourceOverrides, StoreSources};
use fsip_protocol::{Envelope, Item, ItemId, ReleaseList};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Result, StudioError};

/// Last published state of a content item (templates).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublishedItem {
    /// Product page.
    pub item: Item,
    /// Release list.
    #[serde(default)]
    pub releases: Option<ReleaseList>,
}

/// Remembered published state (`state/studio-published.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PublishedRecord {
    /// Format.
    #[serde(default = "one")]
    pub format: u32,
    /// Content.
    #[serde(default)]
    pub items: BTreeMap<String, PublishedItem>,
    /// Store-wide settings (`None` = never published).
    #[serde(default)]
    pub store: Option<StoreSources>,
    /// Migrated from an older project without being able to read the old state.
    #[serde(default)]
    pub assumed: Vec<String>,
    /// Snapshot last published from here (or adopted from the server).
    #[serde(default)]
    pub last_snapshot: Option<KnownSnapshot>,
}

/// A known snapshot state of the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnownSnapshot {
    /// Version.
    pub version: u64,
    /// Hash of the root file.
    pub hash: fsip_protocol::Sha256Hash,
    /// Content without version and expiry (`fanout`, `nodes`, `files`): equal if the
    /// server only renewed.
    pub content: Value,
}

/// Comparison content of a snapshot root.
pub fn snapshot_content(s: &fsip_protocol::Snapshot) -> Value {
    serde_json::json!({"fanout": s.fanout, "nodes": s.nodes, "files": s.files})
}

/// The last locally signed snapshot (from `state/publish.json`).
pub fn local_snapshot(p: &Project) -> Result<Option<KnownSnapshot>> {
    Ok(fsip_cli::publish::load_state(p)?
        .snapshot
        .map(|s| KnownSnapshot {
            version: s.root.version,
            hash: s.file_hash,
            content: snapshot_content(&s.root),
        }))
}

fn one() -> u32 {
    1
}

/// State of a content item or of the store-wide settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftState {
    /// Never published.
    Draft,
    /// Published, unchanged locally.
    Published,
    /// Changed locally since the last publish.
    Changed,
    /// Deleted locally, still present on the server.
    Removed,
}

impl DraftState {
    /// Must be published so customers see the local state.
    pub fn pending(self) -> bool {
        self != Self::Published
    }
}

/// Row of the "Changes to publish" list.
#[derive(Debug, Clone, Serialize)]
pub struct PendingItem {
    /// Item-ID.
    pub id: String,
    /// Name (local, otherwise published).
    pub name: String,
    /// State.
    pub state: DraftState,
    /// Newest local version (if any).
    pub local_version: Option<String>,
    /// Newest published version.
    pub published_version: Option<String>,
}

/// What can be selected for the next publish.
#[derive(Debug, Clone, Serialize)]
pub struct PublishPlan {
    /// Changed content (draft, changed, deleted).
    pub items: Vec<PendingItem>,
    /// Store-wide settings (name, look, legal notice, settings, layout).
    pub store: DraftState,
    /// Never published: store-wide settings always go along.
    pub first_publish: bool,
    /// Unchanged, published content.
    pub unchanged: usize,
}

/// Selection when publishing. `None` in [`crate::Studio::publish`] = everything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishSelection {
    /// Selected content (item IDs).
    #[serde(default)]
    pub items: Vec<String>,
    /// Include store-wide settings.
    #[serde(default)]
    pub store: bool,
}

/// Path of the remembered state.
pub fn record_path(p: &Project) -> std::path::PathBuf {
    p.path("state/studio-published.json")
}

fn local_item(p: &Project, id: &ItemId) -> Result<Option<PublishedItem>> {
    let Some(item) = fsip_cli::fsutil::read_json_opt::<Item>(&p.item_path(id))? else {
        return Ok(None);
    };
    let releases = fsip_cli::fsutil::read_json_opt::<ReleaseList>(&p.releases_path(id))?;
    Ok(Some(PublishedItem { item, releases }))
}

/// Comparison form: product page with derived fields and release list without
/// file version (set only when signing).
fn canon(x: &PublishedItem) -> Result<(Value, Option<Value>)> {
    let eff = fsip_cli::publish::content::effective_item(&x.item, x.releases.as_ref());
    let mut item = serde_json::to_value(&eff).map_err(|e| StudioError::new("io", e.to_string()))?;
    strip_version(&mut item);
    let rel = match &x.releases {
        Some(l) => {
            let mut v =
                serde_json::to_value(l).map_err(|e| StudioError::new("io", e.to_string()))?;
            strip_version(&mut v);
            Some(v)
        }
        None => None,
    };
    Ok((item, rel))
}

fn strip_version(v: &mut Value) {
    if let Value::Object(m) = v {
        m.remove("version");
    }
}

fn store_canon(s: &StoreSources) -> Result<Value> {
    serde_json::to_value(s).map_err(|e| StudioError::new("io", e.to_string()))
}

/// Reads a signed file from the output folder and returns its content as a
/// template (`version: 0`).
fn read_published<T: serde::de::DeserializeOwned>(
    p: &Project,
    dir: &str,
    hash: &fsip_protocol::Sha256Hash,
) -> Option<T> {
    let out = fsip_cli::publish::output::Output::new(
        &fsip_cli::push::default_out(p),
        &p.config.endpoints,
    )
    .ok()?;
    let bytes = std::fs::read(out.abs(&out.content_rel(dir, hash))).ok()?;
    if !hash.matches(&bytes) {
        return None;
    }
    let env = Envelope::from_slice(&bytes).ok()?;
    let mut v: Value = serde_json::from_slice(&env.payload_bytes().ok()?).ok()?;
    // Templates carry `version: 0` (the file version is set only when signing).
    if let Value::Object(m) = &mut v {
        if m.contains_key("version") {
            m.insert("version".into(), Value::from(0));
        }
    }
    serde_json::from_value(v).ok()
}

/// Remembered state; if missing, it is adopted from the last publish
/// (and saved).
pub fn load(p: &Project) -> Result<PublishedRecord> {
    if let Some(r) = fsip_cli::fsutil::read_json_opt::<PublishedRecord>(&record_path(p))? {
        return Ok(r);
    }
    let r = bootstrap(p)?;
    save(p, &r)?;
    Ok(r)
}

/// Saves the remembered state.
pub fn save(p: &Project, r: &PublishedRecord) -> Result<()> {
    if let Some(dir) = record_path(p).parent() {
        std::fs::create_dir_all(dir)?;
    }
    fsip_cli::fsutil::write_json_pretty(&record_path(p), r)?;
    Ok(())
}

/// Migrating a project without a remembered state (see module docs).
pub fn bootstrap(p: &Project) -> Result<PublishedRecord> {
    let state = fsip_cli::publish::load_state(p)?;
    let mut r = PublishedRecord {
        format: 1,
        ..PublishedRecord::default()
    };
    if state.snapshot.is_none() {
        return Ok(r);
    }
    let prefix_item = "items/";
    for (name, st) in &state.targets {
        let Some(id) = name.strip_prefix(prefix_item) else {
            continue;
        };
        let Ok(iid) = parse_item_id(id) else { continue };
        let item: Option<Item> = read_published(p, "items", &st.file_hash);
        let rel_state = state.targets.get(&format!("releases/{id}"));
        let releases: Option<Option<ReleaseList>> = match rel_state {
            None => Some(None),
            Some(rs) => read_published(p, "releases", &rs.file_hash).map(Some),
        };
        match (item, releases) {
            (Some(item), Some(releases)) => {
                r.items
                    .insert(id.to_owned(), PublishedItem { item, releases });
            }
            _ => {
                if let Some(local) = local_item(p, &iid)? {
                    r.items.insert(id.to_owned(), local);
                    r.assumed.push(id.to_owned());
                }
            }
        }
    }
    r.store = Some(StoreSources::of(p)?);
    r.last_snapshot = local_snapshot(p)?;
    Ok(r)
}

fn latest_version(l: Option<&ReleaseList>) -> Option<String> {
    let l = l?;
    l.releases
        .iter()
        .filter(|r| !l.is_revoked(r.seq))
        .max_by_key(|r| r.seq)
        .map(|r| r.version.clone())
}

fn name_of(i: &Item) -> String {
    i.entry
        .name
        .resolve(&["en", "de"])
        .unwrap_or_default()
        .to_owned()
}

/// State per content item (local and published combined).
pub fn item_states(p: &Project, r: &PublishedRecord) -> Result<BTreeMap<String, DraftState>> {
    let mut ids: BTreeSet<String> = p.item_ids()?.iter().map(ToString::to_string).collect();
    ids.extend(r.items.keys().cloned());
    let mut out = BTreeMap::new();
    for id in ids {
        let local = local_item(p, &parse_item_id(&id)?)?;
        let state = match (local, r.items.get(&id)) {
            (None, None) => continue,
            (Some(_), None) => DraftState::Draft,
            (None, Some(_)) => DraftState::Removed,
            (Some(l), Some(pb)) => {
                if canon(&l)? == canon(pb)? {
                    DraftState::Published
                } else {
                    DraftState::Changed
                }
            }
        };
        out.insert(id, state);
    }
    Ok(out)
}

/// State of the store-wide settings.
pub fn store_state(p: &Project, r: &PublishedRecord) -> Result<DraftState> {
    Ok(match &r.store {
        None => DraftState::Draft,
        Some(s) if store_canon(s)? == store_canon(&StoreSources::of(p)?)? => DraftState::Published,
        Some(_) => DraftState::Changed,
    })
}

/// List for the "Publish" page.
pub fn plan(p: &Project) -> Result<PublishPlan> {
    let r = load(p)?;
    let states = item_states(p, &r)?;
    let mut items = Vec::new();
    let mut unchanged = 0;
    for (id, state) in states {
        if !state.pending() {
            unchanged += 1;
            continue;
        }
        let local = local_item(p, &parse_item_id(&id)?)?;
        let pb = r.items.get(&id);
        items.push(PendingItem {
            name: local
                .as_ref()
                .or(pb)
                .map(|x| name_of(&x.item))
                .unwrap_or_else(|| id.clone()),
            local_version: local
                .as_ref()
                .and_then(|l| latest_version(l.releases.as_ref())),
            published_version: pb.and_then(|x| latest_version(x.releases.as_ref())),
            state,
            id,
        });
    }
    Ok(PublishPlan {
        items,
        store: store_state(p, &r)?,
        first_publish: r.store.is_none(),
        unchanged,
    })
}

/// Overrides for the selection (`None` = publish everything local).
pub fn overrides(p: &Project, sel: Option<&PublishSelection>) -> Result<SourceOverrides> {
    let Some(sel) = sel else {
        return Ok(SourceOverrides::default());
    };
    let r = load(p)?;
    let chosen: BTreeSet<&str> = sel.items.iter().map(String::as_str).collect();
    let mut ov = SourceOverrides::default();
    for (id, state) in item_states(p, &r)? {
        if chosen.contains(id.as_str()) || state == DraftState::Published {
            continue;
        }
        let iid = parse_item_id(&id)?;
        let keep = r
            .items
            .get(&id)
            .map(|x| (x.item.clone(), x.releases.clone()));
        ov.items.insert(iid, keep);
    }
    // On the first publish, the store-wide settings always go along.
    if !sel.store {
        ov.store = r.store.clone();
    }
    Ok(ov)
}

/// After a successful publish: update the remembered state for the selection.
pub fn commit(p: &Project, sel: Option<&PublishSelection>) -> Result<()> {
    let mut r = load(p)?;
    let states = item_states(p, &r)?;
    for id in states.keys() {
        if sel.is_some_and(|s| !s.items.iter().any(|x| x == id)) {
            continue;
        }
        match local_item(p, &parse_item_id(id)?)? {
            Some(l) => {
                r.items.insert(id.clone(), l);
            }
            None => {
                r.items.remove(id);
            }
        }
        r.assumed.retain(|x| x != id);
    }
    if sel.is_none_or(|s| s.store) || r.store.is_none() {
        r.store = Some(StoreSources::of(p)?);
    }
    r.last_snapshot = local_snapshot(p)?;
    save(p, &r)
}
