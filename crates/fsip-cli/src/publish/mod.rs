//! `fsip publish`: sign all `targets` files, check consistency, issue the snapshot with
//! delta and the timestamp, and write them to a static folder.

pub mod content;
pub mod online;
pub mod output;
pub mod refs;
pub mod retention;
pub mod scopes;
pub mod server;
pub mod signing;
pub mod state;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use fsip_protocol::limits::EXPIRY_WARNING_DAYS;
use fsip_protocol::{FileMap, FileRef, Item, ItemId, PayloadKind, UtcTime};

use crate::error::{CliError, Result};
use crate::fsutil;
use crate::keystore::Passphrases;
use crate::project::Project;
use online::{SnapshotMode, record_history, snapshot_step, timestamp_step};
use output::Output;
use refs::Checker;
use state::PublishState;

/// Options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublishOptions {
    /// Delete expired files that are no longer needed.
    pub prune: bool,
    /// Always issue a new snapshot.
    pub force_snapshot: bool,
    /// Publish the design (`look@1`) too; `false` = `fsip publish --look off`.
    pub look: bool,
}

impl PublishOptions {
    /// Default: delete nothing, snapshot only when needed, design included.
    pub const DEFAULT: Self = Self {
        prune: false,
        force_snapshot: false,
        look: true,
    };
}

/// Result.
#[derive(Debug, Clone, Default)]
pub struct PublishReport {
    /// Snapshot-Version.
    pub snapshot_version: u64,
    /// New snapshot issued?
    pub new_snapshot: bool,
    /// Length of the delta list.
    pub deltas: usize,
    /// Timestamp version (0: the server signs, `[online] timestamp = "server"`).
    pub timestamp_version: u64,
    /// Changed `targets` files (name → new version).
    pub changed: BTreeMap<String, u64>,
    /// Removed `targets` files.
    pub removed: Vec<String>,
    /// Newly written files.
    pub new_files: usize,
    /// Of which new chunks.
    pub new_chunks: usize,
    /// Deleted old files (`--prune`).
    pub pruned: usize,
    /// Notices.
    pub warnings: Vec<String>,
}

/// Selective publishing (FSIP Studio): for unselected items their
/// last published state applies instead of the local template. `None` means: do not
/// publish (a draft that was never published, or deleted locally
/// with the deletion selected).
#[derive(Debug, Clone, Default)]
pub struct SourceOverrides {
    /// Items whose template is replaced.
    pub items: BTreeMap<ItemId, Option<(fsip_protocol::Item, Option<fsip_protocol::ReleaseList>)>>,
    /// Store-wide details (name, appearance, delivery, imprint, layout) of the
    /// last published state instead of the local ones.
    pub store: Option<StoreSources>,
}

/// Store-wide details that go along when publishing.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoreSources {
    /// `[server]` (name, publisher, website, languages).
    pub server: crate::config::ServerSection,
    /// `[look]`.
    #[serde(default)]
    pub look: crate::config::LookSection,
    /// `[delivery]`.
    #[serde(default)]
    pub delivery: Option<crate::config::DeliverySection>,
    /// `legal.json`.
    #[serde(default)]
    pub legal: Option<fsip_protocol::Legal>,
    /// `layout.json` (own layout).
    #[serde(default)]
    pub layout: Option<fsip_protocol::Layout>,
    /// `markets.json` (market rules, change 2027-01-I).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markets: Option<fsip_protocol::markets::MarketsBlock>,
    /// Design (`look.json` or template), `look@1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_doc: Option<serde_json::Value>,
    /// Ratings (`feedback.json`, `feedback@1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<fsip_protocol::feedback::FeedbackManifest>,
}

impl StoreSources {
    /// The local state of the project.
    pub fn of(p: &Project) -> Result<Self> {
        Ok(Self {
            server: p.config.server.clone(),
            look: p.config.look.clone(),
            delivery: p.config.delivery,
            legal: fsutil::read_json_opt(&p.legal_path())?,
            layout: fsutil::read_json_opt(&p.path("layout.json"))?,
            markets: fsutil::read_json_opt(&p.markets_path())?,
            look_doc: crate::look::source(p)?,
            feedback: crate::feedback::load(p)?,
        })
    }
}

/// Loads the state of the last publication.
pub fn load_state(p: &Project) -> Result<PublishState> {
    Ok(fsutil::read_json_opt(&p.state_path())?.unwrap_or_default())
}

/// Add-ons their base does not list (yet): (base, add-on).
fn missing_addons(items: &[Item]) -> Vec<(ItemId, ItemId)> {
    let refs: Vec<&Item> = items.iter().collect();
    fsip_protocol::relations::check_relation_graph(&refs)
        .into_iter()
        .filter(|p| p.code == "addon_unlisted")
        .map(|p| (ItemId::new(&p.other), ItemId::new(&p.item)))
        .collect()
}

/// Runs `fsip publish`.
pub fn run(
    p: &Project,
    out_dir: &Path,
    opts: PublishOptions,
    pw: &mut Passphrases,
) -> Result<PublishReport> {
    run_with(p, out_dir, opts, pw, &SourceOverrides::default())
}

/// Like [`run`], with replaced templates (selective publishing).
pub fn run_with(
    p: &Project,
    out_dir: &Path,
    opts: PublishOptions,
    pw: &mut Passphrases,
    ov: &SourceOverrides,
) -> Result<PublishReport> {
    let now = UtcTime::now_system();
    let mut state = load_state(p)?;
    let mut sources = content::load_sources(p)?;
    for (id, o) in &ov.items {
        sources.items.retain(|i| i.entry.id != *id);
        sources.releases.remove(id);
        if let Some((item, list)) = o {
            sources.items.push(item.clone());
            if let Some(l) = list {
                sources.releases.insert(id.clone(), l.clone());
            }
        }
    }
    sources.items.sort_by(|a, b| a.entry.id.cmp(&b.entry.id));
    // Remove non-public items (`members`, access areas) from the public tree;
    // they are created further below in their own trees.
    let access = crate::access::AccessFile::load(p)?;
    let (mut sources, hidden_sources) = crate::publish::scopes::split(sources, &access);
    // The base lists its add-ons (spec §6 "Relations" item 2, K15): publishing adds
    // missing entries itself.
    for (base, addon) in missing_addons(&sources.items) {
        if let Some(b) = sources.items.iter_mut().find(|i| i.entry.id == base) {
            let r = b.relations.get_or_insert_with(Default::default);
            r.addons.get_or_insert_with(Vec::new).push(addon.clone());
        }
        if !ov.items.contains_key(&base) {
            crate::commands::add::set_addon(p, &base, &addon, true)?;
        }
    }
    // Store-wide details: name, appearance, delivery from the old state; domains,
    // access and everything technical stay as local.
    let eff;
    let p = match &ov.store {
        Some(st) => {
            let mut c = p.config.clone();
            let origins = c.server.origins.clone();
            let access = c.server.access.clone();
            c.server = st.server.clone();
            c.server.origins = origins;
            c.server.access = access;
            c.look = st.look.clone();
            c.delivery = st.delivery;
            sources.layout = st.layout.clone();
            sources.look = st.look_doc.clone();
            eff = Project {
                dir: p.dir.clone(),
                config: c,
            };
            &eff
        }
        None => p,
    };
    let legal: Option<fsip_protocol::Legal> = match &ov.store {
        Some(st) => st.legal.clone(),
        None => fsutil::read_json_opt(&p.legal_path())?,
    };
    let markets: Option<fsip_protocol::markets::MarketsBlock> = match &ov.store {
        Some(st) => st.markets.clone(),
        None => fsutil::read_json_opt(&p.markets_path())?,
    };
    let feedback = match &ov.store {
        Some(st) => st.feedback.clone(),
        None => crate::feedback::load(p)?,
    };
    if !opts.look {
        sources.look = None;
    }
    let docs = content::build_docs(p, &sources)?;
    let targets_key = p.role_key("targets", pw)?;
    let snapshot_key = p.role_key("snapshot", pw)?;
    let server_timestamp = p.config.online.timestamp == crate::config::OnlineSigner::Server;
    let timestamp_key = if server_timestamp {
        None
    } else {
        Some(p.role_key("timestamp", pw)?)
    };
    let mut out = Output::new(out_dir, &p.config.endpoints)?;
    let mut report = PublishReport::default();

    // 1. Collect and check references.
    let mut check = Checker {
        remote: refs::load_remote(p)?,
        ..Checker::default()
    };
    for it in &sources.items {
        check.item(p, &mut out, it)?;
    }
    for list in sources.releases.values() {
        if !sources.items.iter().any(|i| i.entry.id == list.item) {
            check
                .errors
                .push(format!("releases/{}: item missing (items/)", list.item));
        }
        check.releases(p, &mut out, list)?;
    }
    check.relations(&sources.items);
    let ids: BTreeSet<ItemId> = sources.items.iter().map(|i| i.entry.id.clone()).collect();
    for (feed, posts) in &sources.news {
        check.news(p, &mut out, feed, posts, &ids)?;
    }
    if let Some(l) = &sources.layout {
        check.layout(l, &ids);
    } else if let Some(s) = &p.config.look.start_item {
        if !ids.contains(&ItemId::new(s)) {
            check
                .errors
                .push(format!("fsip.toml [look] start_item {s}: item missing"));
        }
    }
    // Designed pages (change 2027-01-K1).
    let look_keys = sources.look.as_ref().map(refs::look_image_keys);
    check.pages(
        p,
        &mut out,
        sources.layout.as_ref(),
        &sources.items,
        &ids,
        look_keys.as_ref(),
    )?;
    // Design: the same check as in the client; errors prevent publishing.
    if let Some(look) = &sources.look {
        let b = crate::look::check(p, look, Some(now.unix()));
        check.errors.extend(crate::look::errors(&b));
        report.warnings.extend(
            b.messages
                .iter()
                .filter(|m| m.severity == fsip_look::Severity::Warning)
                .map(|m| format!("look.json: {}", m.line())),
        );
        if !b.rejected {
            for h in crate::look::asset_hashes(look) {
                let src = p.asset_path(&h);
                if src.exists() {
                    out.asset(&h, &src)?;
                }
            }
        }
    }
    if !check.errors.is_empty() {
        return Err(CliError::Consistency(check.errors));
    }

    // 2. Sign the targets files.
    let mut files = FileMap::new();
    let mut targets_state = BTreeMap::new();
    for d in &docs {
        let prev = state.targets.get(&d.name);
        let (signed, st) = signing::sign_versioned(d.kind, &d.value, prev, &targets_key)?;
        if prev.is_none_or(|p| p.version != st.version) {
            report.changed.insert(d.name.clone(), st.version);
        }
        out.content(d.dir, &signed.file)?;
        files.insert(
            d.name.clone(),
            FileRef {
                hash: st.file_hash,
                version: st.version,
            },
        );
        targets_state.insert(d.name.clone(), st);
    }
    report.removed = state
        .targets
        .keys()
        .filter(|k| !targets_state.contains_key(*k))
        .cloned()
        .collect();
    state.targets = targets_state;

    // 2b. The `members` area and access areas (own trees, leak check).
    crate::publish::scopes::publish_scopes(
        p,
        &access,
        &hidden_sources,
        &sources,
        &mut state,
        &mut out,
        &snapshot_key,
        &targets_key,
        timestamp_key.as_ref(),
        pw,
        now,
        &mut report,
    )?;

    // 3. Snapshot and timestamp.
    let mode = if opts.force_snapshot {
        SnapshotMode::Always
    } else {
        SnapshotMode::IfNeeded
    };
    report.new_snapshot = snapshot_step(p, &mut state, files, &snapshot_key, &mut out, mode, now)?;

    // 4. Server manifest and root versions (before the timestamp, so that it
    //    names `manifest_version` and `root_version` of the new state).
    let server_id = p.server_id()?;
    let (mut manifest, warnings) =
        server::build_with_legal(p, server_id, &sources.items, legal, markets, feedback)?;
    if sources.look.is_some() {
        // Profile `look@1` (spec §2): never under `requires`; a store stays usable without a look.
        manifest.profiles.insert("look".into(), 1);
    }
    if state.members.is_some() {
        // `realms@1` only under `profiles` (an area next to a public catalog).
        manifest.profiles.insert("realms".into(), 1);
        let ep = manifest.endpoints.get_or_insert_with(Default::default);
        ep.realms
            .get_or_insert_with(|| fsip_protocol::server_manifest::DEFAULT_REALMS.into());
    }
    if !state.spaces.is_empty() {
        manifest.profiles.insert("spaces".into(), 1);
    }
    report.warnings.extend(warnings);
    let value = serde_json::to_value(&manifest).map_err(crate::error::json_err("fsip.json"))?;
    let (signed, st) = signing::sign_versioned(
        PayloadKind::Server,
        &value,
        state.server_manifest.as_ref(),
        &targets_key,
    )?;
    out.mutable(".well-known/fsip.json", &signed.file)?;
    state.server_manifest = Some(st);
    let roots = p.all_roots()?;
    for (i, r) in roots.iter().enumerate() {
        out.root_file(i as u64 + 1, r)?;
    }
    let ts = match &timestamp_key {
        Some(k) => Some(timestamp_step(p, &mut state, k, &mut out, now)?),
        None => None,
    };
    let (_, _, root) = p.latest_root()?;
    if root.expires.unix() - now.unix() < i64::from(EXPIRY_WARNING_DAYS) * 86_400 {
        report.warnings.push(format!(
            "root expires on {}: run `fsip keys rotate --role root` or issue a new root version",
            root.expires
        ));
    }

    // 5. Retention.
    record_history(&mut state, &out);
    let live = retention::live_paths(&mut state, now);
    if opts.prune {
        report.pruned = retention::prune(&out, &live)?;
    }
    fsutil::write_json_pretty(&p.state_path(), &state)?;

    if let Some(s) = &state.snapshot {
        report.snapshot_version = s.root.version;
        report.deltas = s.root.deltas.len();
    }
    report.timestamp_version = ts.map_or(0, |t| t.version);
    report.new_files = out.new_files;
    report.new_chunks = out.new_chunks;
    Ok(report)
}

/// Text for the output.
pub fn describe(r: &PublishReport) -> String {
    let mut s = format!(
        "Snapshot v{}{} ({} deltas), {}\n{} new files, {} of them chunks\n",
        r.snapshot_version,
        if r.new_snapshot {
            " (neu)"
        } else {
            " (unchanged)"
        },
        r.deltas,
        if r.timestamp_version == 0 {
            "timestamp signed by the server".to_owned()
        } else {
            format!("Timestamp v{}", r.timestamp_version)
        },
        r.new_files,
        r.new_chunks
    );
    for (name, v) in &r.changed {
        s.push_str(&format!("  changed: {name} → v{v}\n"));
    }
    for name in &r.removed {
        s.push_str(&format!("  removed: {name}\n"));
    }
    if r.pruned > 0 {
        s.push_str(&format!("{} expired files deleted\n", r.pruned));
    }
    for w in &r.warnings {
        s.push_str(&format!("Note: {w}\n"));
    }
    s
}
