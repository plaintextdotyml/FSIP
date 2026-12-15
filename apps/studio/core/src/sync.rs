//! Project ↔ server sync: is the published state on the server the one this
//! project last published? If another device (a second
//! admin) has published in the meantime, the server is "ahead"; "Get from server"
//! then pulls the published metadata into the project (with a backup).
//!
//! States: `in_sync`, `local_changes` (unsaved local changes are not online),
//! `server_ahead` (the server has a state this project does not know),
//! `diverged` (both). With `server_ahead` and `diverged`, Studio blocks
//! publishing: it would overwrite the other device's state.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use fsip_cli::project::{Project, parse_item_id};
use fsip_cli::publish::StoreSources;
use fsip_cli::publish::state::{PublishState, SignedState, SnapshotState};
use fsip_protocol::{Envelope, Item, KeyId, ReleaseList, ReleaseManifest, Sha256Hash};
use serde::Serialize;
use serde_json::Value;

use crate::Studio;
use crate::drafts::{self, DraftState, KnownSnapshot, PublishedItem};
use crate::error::{Result, StudioError};

/// Sync state.
#[derive(Debug, Clone, Serialize)]
pub struct SyncView {
    /// `in_sync`, `local_changes`, `server_ahead` or `diverged`.
    pub state: &'static str,
    /// Local: last published snapshot version (0 = never), root version.
    pub local_snapshot: u64,
    /// Root version in the project.
    pub local_root: u64,
    /// Server: snapshot, timestamp and root version.
    pub server_snapshot: u64,
    /// The server's timestamp version.
    pub server_timestamp: u64,
    /// The server's root version.
    pub server_root: u64,
    /// Locally changed content (and whether the store details changed).
    pub pending_items: usize,
    /// Store details changed locally.
    pub pending_store: bool,
}

impl SyncView {
    /// Publishing would overwrite someone else's state.
    pub fn blocks_publish(&self) -> bool {
        matches!(self.state, "server_ahead" | "diverged")
    }
}

/// A change that "Get from server" brings into the project.
#[derive(Debug, Clone, Serialize)]
pub struct PullChange {
    /// Item-ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// `added`, `changed` or `removed`.
    pub change: &'static str,
    /// Newest published version.
    pub version: Option<String>,
}

/// Preview of "Get from server".
#[derive(Debug, Clone, Serialize)]
pub struct PullPreview {
    /// The server's snapshot version.
    pub server_snapshot: u64,
    /// Changes per content item.
    pub items: Vec<PullChange>,
    /// Store details (name, look, legal notice, delivery) change.
    pub store_changed: bool,
    /// New root versions from the server.
    pub new_roots: usize,
    /// Local drafts that stay (never published).
    pub kept_drafts: Vec<String>,
    /// Locally changed content whose changes are replaced (the backup remains).
    pub overwritten: Vec<String>,
}

/// Result of "Get from server".
#[derive(Debug, Clone, Serialize)]
pub struct PullOutcome {
    /// Folder with the backup of the old project state.
    pub backup: String,
    /// Applied changes.
    pub preview: PullPreview,
    /// Releases without local chunks ("published, no local build").
    pub remote_only_releases: usize,
}

fn io(e: impl std::fmt::Display) -> StudioError {
    StudioError::new("io", e.to_string())
}

/// Server state against the project (no network for the root content if the
/// hash matches).
async fn compare(
    p: &Project,
    client: &fsip_admin::client::AdminClient,
) -> Result<(SyncView, fsip_admin::proto::Info)> {
    let info = client.info().await.map_err(StudioError::from)?;
    let rec = drafts::load(p)?;
    let known: Option<KnownSnapshot> = rec.last_snapshot.clone();
    let (local_root, _, _) = p.latest_root()?;
    let server_hash: Option<Sha256Hash> = info
        .versions
        .snapshot_hash
        .as_deref()
        .and_then(|h| h.parse().ok());
    let mut matches = match (&server_hash, &known) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(h), Some(k)) if *h == k.hash => true,
        (Some(h), Some(k)) => {
            let bytes = client
                .fetch_public(
                    &info.public_url,
                    &format!("{}/snapshot/{}.json", info.pub_dir, h.to_hex()),
                )
                .await
                .map_err(StudioError::from)?;
            if !h.matches(&bytes) {
                return Err(StudioError::new("server", "snapshot hash mismatch"));
            }
            let env = Envelope::from_slice(&bytes).map_err(io)?;
            let remote: fsip_protocol::Snapshot =
                serde_json::from_slice(&env.payload_bytes().map_err(io)?).map_err(io)?;
            // Only renewed (same content, higher version): not someone else's state.
            drafts::snapshot_content(&remote) == k.content && remote.version >= k.version
        }
    };
    if info.versions.root > local_root {
        matches = false;
    }
    let plan = drafts::plan(p)?;
    let pending_store = plan.store == DraftState::Changed;
    let pending = !plan.items.is_empty() || pending_store;
    let state = match (matches, pending) {
        (true, false) => "in_sync",
        (true, true) => "local_changes",
        (false, false) => "server_ahead",
        (false, true) => "diverged",
    };
    Ok((
        SyncView {
            state,
            local_snapshot: known.map_or(0, |k| k.version),
            local_root,
            server_snapshot: info.versions.snapshot,
            server_timestamp: info.versions.timestamp,
            server_root: info.versions.root,
            pending_items: plan.items.len(),
            pending_store,
        },
        info,
    ))
}

fn template(mut v: Value) -> Value {
    if let Value::Object(m) = &mut v {
        if m.contains_key("version") {
            m.insert("version".into(), Value::from(0));
        }
    }
    v
}

fn name_of(i: &Item) -> String {
    i.entry
        .name
        .resolve(&["en", "de"])
        .unwrap_or_default()
        .to_owned()
}

fn latest(l: Option<&ReleaseList>) -> Option<String> {
    let l = l?;
    l.releases
        .iter()
        .filter(|r| !l.is_revoked(r.seq))
        .max_by_key(|r| r.seq)
        .map(|r| r.version.clone())
}

/// The server's content as templates.
fn server_items(pb: &fsip_cli::inspect::Published) -> Result<BTreeMap<String, PublishedItem>> {
    let mut out = BTreeMap::new();
    for (name, v) in &pb.docs {
        let Some(id) = name.strip_prefix("items/") else {
            continue;
        };
        // Product page templates carry no version (set only when signing).
        let mut v = v.clone();
        if let Value::Object(m) = &mut v {
            m.remove("version");
        }
        let item: Item = serde_json::from_value(v).map_err(io)?;
        let releases: Option<ReleaseList> = pb
            .docs
            .get(&format!("releases/{id}"))
            .map(|r| serde_json::from_value(template(r.clone())))
            .transpose()
            .map_err(io)?;
        out.insert(id.to_owned(), PublishedItem { item, releases });
    }
    Ok(out)
}

/// The server's store details: from the server manifest and layout.
fn server_store(p: &Project, pb: &fsip_cli::inspect::Published) -> Result<StoreSources> {
    let m = &pb.manifest.1;
    let mut s = StoreSources::of(p)?;
    s.server.name = m.server.name.clone();
    s.server.publisher = m.server.publisher.clone();
    s.server.homepage = m.server.homepage.clone();
    s.delivery = m
        .delivery
        .as_ref()
        .map(|d| fsip_cli::config::DeliverySection {
            max_parallel: d.max_parallel,
            range: d.range,
        });
    s.legal = m.legal.clone();
    s.markets = m.markets.clone();
    s.feedback = m.feedback.clone();
    let layout: Option<fsip_protocol::Layout> = pb
        .docs
        .get(fsip_protocol::snapshot::names::LAYOUT)
        .map(|v| serde_json::from_value(template(v.clone())))
        .transpose()
        .map_err(io)?;
    s.layout = None;
    if let Some(l) = layout {
        // Recognize the default layout: sections and color back to [look];
        // otherwise it is an own layout (layout.json).
        let mut look = fsip_cli::config::LookSection {
            accent: l.style.as_ref().and_then(|st| st.accent.clone()),
            ..s.look.clone()
        };
        let text = serde_json::to_string(&l).map_err(io)?;
        look.sections = fsip_cli::config::LOOK_SECTIONS
            .iter()
            .filter(|sec| match **sec {
                "new" => text.contains("t:layout.new"),
                "kinds" => text.contains("\"t:kind."),
                "categories" => text.contains("t:layout.categories"),
                _ => text.contains("t:layout.all"),
            })
            .map(|x| (*x).to_owned())
            .collect();
        let entries: Vec<_> = server_items(pb)?
            .values()
            .map(|x| fsip_cli::publish::content::effective_item(&x.item, x.releases.as_ref()).entry)
            .collect();
        let mut rebuilt = serde_json::to_value(fsip_cli::publish::content::default_layout_with(
            &entries, &look,
        ))
        .map_err(io)?;
        let mut got = serde_json::to_value(&l).map_err(io)?;
        for v in [&mut rebuilt, &mut got] {
            if let Value::Object(m) = v {
                m.remove("version");
            }
        }
        let mut local_default = serde_json::to_value(
            fsip_cli::publish::content::default_layout_with(&entries, &s.look),
        )
        .map_err(io)?;
        if let Value::Object(m) = &mut local_default {
            m.remove("version");
        }
        if local_default == got {
            // As set locally: change nothing.
        } else if rebuilt == got {
            s.look = look;
        } else {
            s.layout = Some(l);
        }
    }
    Ok(s)
}

fn preview_of(
    p: &Project,
    pb: &fsip_cli::inspect::Published,
) -> Result<(PullPreview, BTreeMap<String, PublishedItem>, StoreSources)> {
    let remote = server_items(pb)?;
    let rec = drafts::load(p)?;
    let states = drafts::item_states(p, &rec)?;
    let mut items = Vec::new();
    let mut kept = Vec::new();
    let mut overwritten = Vec::new();
    let local_ids: BTreeSet<String> = p.item_ids()?.iter().map(ToString::to_string).collect();
    for (id, r) in &remote {
        let local = if local_ids.contains(id) {
            Some(PublishedItem {
                item: fsip_cli::fsutil::read_json(&p.item_path(&parse_item_id(id)?))?,
                releases: fsip_cli::fsutil::read_json_opt(&p.releases_path(&parse_item_id(id)?))?,
            })
        } else {
            None
        };
        let change = match &local {
            None => "added",
            Some(l) if same(l, r)? => continue,
            Some(_) => "changed",
        };
        if states.get(id).is_some_and(|s| *s == DraftState::Changed) {
            overwritten.push(id.clone());
        }
        items.push(PullChange {
            id: id.clone(),
            name: name_of(&r.item),
            change,
            version: latest(r.releases.as_ref()),
        });
    }
    for id in &local_ids {
        if remote.contains_key(id) {
            continue;
        }
        if rec.items.contains_key(id) {
            items.push(PullChange {
                id: id.clone(),
                name: id.clone(),
                change: "removed",
                version: None,
            });
        } else {
            kept.push(id.clone());
        }
    }
    let store = server_store(p, pb)?;
    let store_changed = serde_json::to_value(&store).map_err(io)?
        != serde_json::to_value(StoreSources::of(p)?).map_err(io)?;
    let (local_root, _, _) = p.latest_root()?;
    Ok((
        PullPreview {
            server_snapshot: pb.snapshot.0.version,
            items,
            store_changed,
            new_roots: pb.roots.len().saturating_sub(local_root as usize),
            kept_drafts: kept,
            overwritten,
        },
        remote,
        store,
    ))
}

fn same(a: &PublishedItem, b: &PublishedItem) -> Result<bool> {
    let ea = fsip_cli::publish::content::effective_item(&a.item, a.releases.as_ref());
    let eb = fsip_cli::publish::content::effective_item(&b.item, b.releases.as_ref());
    let strip = |x: Value| template(x);
    Ok(strip(serde_json::to_value(&ea).map_err(io)?)
        == strip(serde_json::to_value(&eb).map_err(io)?)
        && strip(serde_json::to_value(&a.releases).map_err(io)?)
            == strip(serde_json::to_value(&b.releases).map_err(io)?))
}

fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for e in std::fs::read_dir(src)? {
            let e = e?;
            copy_tree(&e.path(), &dst.join(e.file_name()))?;
        }
    } else if src.is_file() {
        if let Some(d) = dst.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::copy(src, dst)?;
    }
    Ok(())
}

/// Backs up what "Get from server" changes (without keys and chunks).
fn backup(p: &Project) -> Result<PathBuf> {
    let stamp = fsip_protocol::UtcTime::now_system()
        .to_string()
        .replace([':', '.'], "-");
    let dir = p.path(&format!("backups/before-get-from-server-{stamp}"));
    for rel in [
        "items",
        "layout.json",
        "legal.json",
        "markets.json",
        "fsip.toml",
        "state",
        "roots",
    ] {
        copy_tree(&p.path(rel), &dir.join(rel))?;
    }
    Ok(dir)
}

impl Studio {
    async fn fetch_published(&self) -> Result<fsip_cli::inspect::Published> {
        let (p, _, _, _) = self.snapshot().await?;
        let client = self.client().await?;
        let info = client.info().await.map_err(StudioError::from)?;
        let f = fsip_delivery::http::ReqwestFetcher::with_client(self.public_http()?);
        fsip_cli::inspect::fetch_published(
            &f,
            &info.public_url,
            fsip_trust::SystemClock,
            &p.server_id()?,
        )
        .await
        .map_err(|e| StudioError::new("server", e.to_string()))
    }

    /// Compares project and server (on open and before publishing).
    pub async fn sync_status(&self) -> Result<SyncView> {
        let (p, _, _, _) = self.snapshot().await?;
        let client = self.client().await?;
        Ok(compare(&p, &client).await?.0)
    }

    /// What "Get from server" would change.
    pub async fn pull_preview(&self) -> Result<PullPreview> {
        let pb = self.fetch_published().await?;
        let (p, _, _, _) = self.snapshot().await?;
        Ok(preview_of(&p, &pb)?.0)
    }

    /// Pulls the server's published state into the project: product pages,
    /// release lists, manifests, images, store details, layout, new root versions
    /// and the state for the next publish. No keys, no builds:
    /// releases without local chunks stay "published, no local build". The old
    /// project state is backed up under `backups/` first. Never published
    /// drafts stay.
    pub async fn pull_from_server(&self) -> Result<PullOutcome> {
        let pb = self.fetch_published().await?;
        let (p, _, _, client) = self.snapshot().await?;
        let client = match client {
            Some(c) => c,
            None => self.client().await?,
        };
        let info = client.info().await.map_err(StudioError::from)?;
        let (preview, remote, store) = preview_of(&p, &pb)?;
        let backup = backup(&p)?;
        let fetcher = fsip_delivery::http::ReqwestFetcher::with_client(self.public_http()?);
        let origin = info.public_url.clone();
        let m = &pb.manifest.1;

        // Root versions.
        let (local_root, _, _) = p.latest_root()?;
        for (i, bytes) in pb.roots.iter().enumerate() {
            let n = i as u64 + 1;
            if n > local_root {
                std::fs::write(p.root_path(n), bytes)?;
            }
        }
        // Content: from the server; published items the server no longer has are removed;
        // never published drafts stay.
        let rec = drafts::load(&p)?;
        for id in p.item_ids()? {
            if !remote.contains_key(id.as_str()) && rec.items.contains_key(id.as_str()) {
                std::fs::remove_dir_all(p.item_dir(&id))?;
            }
        }
        let mut remote_chunks: BTreeSet<Sha256Hash> = fsip_cli::publish::refs::load_remote(&p)?;
        let mut remote_only = 0;
        let mut assets: BTreeSet<Sha256Hash> = BTreeSet::new();
        for (id, x) in &remote {
            let iid = parse_item_id(id)?;
            std::fs::create_dir_all(p.item_dir(&iid))?;
            fsip_cli::fsutil::write_json_pretty(&p.item_path(&iid), &x.item)?;
            let _ = std::fs::remove_file(p.item_dir(&iid).join("description.md"));
            assets.insert(x.item.entry.icon);
            for media in x.item.media.iter().flatten() {
                assets.insert(media.asset);
            }
            match &x.releases {
                Some(l) => {
                    fsip_cli::fsutil::write_json_pretty(&p.releases_path(&iid), l)?;
                    for r in &l.releases {
                        let mut all_local = true;
                        for t in &r.targets {
                            let missing = self
                                .pull_manifest(
                                    &p,
                                    &fetcher,
                                    &origin,
                                    m,
                                    &t.manifest,
                                    &mut remote_chunks,
                                )
                                .await?;
                            all_local &= !missing;
                        }
                        if !all_local {
                            remote_only += 1;
                        }
                    }
                }
                None => {
                    let _ = std::fs::remove_file(p.releases_path(&iid));
                }
            }
        }
        for h in assets {
            let path = p.asset_path(&h);
            if path.exists() {
                continue;
            }
            match fsip_cli::inspect::fetch_content(&fetcher, &origin, m, "assets", &h, false).await
            {
                Ok(b) => {
                    if let Some(d) = path.parent() {
                        std::fs::create_dir_all(d)?;
                    }
                    std::fs::write(&path, b)?;
                }
                Err(e) => return Err(StudioError::new("server", e.to_string())),
            }
        }
        fsip_cli::fsutil::write_json_pretty(
            &fsip_cli::publish::refs::remote_path(&p),
            &remote_chunks,
        )?;

        // Store details.
        let mut cfg = p.config.clone();
        cfg.server.name = store.server.name.clone();
        cfg.server.publisher = store.server.publisher.clone();
        cfg.server.homepage = store.server.homepage.clone();
        cfg.look = store.look.clone();
        cfg.delivery = store.delivery;
        cfg.save(&p.path(Project::CONFIG))?;
        match &store.legal {
            Some(l) => fsip_cli::fsutil::write_json_pretty(&p.legal_path(), l)?,
            None => {
                let _ = std::fs::remove_file(p.legal_path());
            }
        }
        fsip_cli::feedback::save(&p, store.feedback.as_ref())?;
        match &store.markets {
            Some(m) => fsip_cli::fsutil::write_json_pretty(&p.markets_path(), m)?,
            None => {
                let _ = std::fs::remove_file(p.markets_path());
            }
        }
        match &store.layout {
            Some(l) => fsip_cli::fsutil::write_json_pretty(&p.path("layout.json"), l)?,
            None => {
                let _ = std::fs::remove_file(p.path("layout.json"));
            }
        }

        // State for the next publish: versions and file list of the server.
        let mut state: PublishState = fsip_cli::publish::load_state(&p)?;
        state.targets = pb
            .files
            .iter()
            .filter(|(name, _)| fsip_cli::inspect::dir_and_kind(name).is_some())
            .map(|(name, f)| {
                (
                    name.clone(),
                    SignedState {
                        version: f.version,
                        file_hash: f.hash,
                    },
                )
            })
            .collect();
        state.server_manifest = Some(SignedState {
            version: m.version,
            file_hash: Sha256Hash::of(&pb.manifest.0),
        });
        state.snapshot = Some(SnapshotState {
            root: pb.snapshot.0.clone(),
            files: pb.files.clone(),
            file_hash: pb.snapshot.1,
            // Never reuse: the next state gets a new version.
            signed_by: KeyId::from_public_key(&[0u8; 32]),
        });
        state.timestamp_version = state.timestamp_version.max(pb.timestamp_version);
        fsip_cli::fsutil::write_json_pretty(&p.state_path(), &state)?;

        // Re-read (fsip.toml) and set the remembered state.
        let p2 = self
            .with(|o| {
                o.reload()?;
                Ok(o.p.clone())
            })
            .await?;
        let mut rec = drafts::load(&p2)?;
        rec.items = remote;
        rec.store = Some(StoreSources::of(&p2)?);
        rec.assumed.clear();
        rec.last_snapshot = Some(KnownSnapshot {
            version: pb.snapshot.0.version,
            hash: pb.snapshot.1,
            content: drafts::snapshot_content(&pb.snapshot.0),
        });
        drafts::save(&p2, &rec)?;
        Ok(PullOutcome {
            backup: backup.display().to_string(),
            preview,
            remote_only_releases: remote_only,
        })
    }

    /// Loads the manifest head and parts if missing. Chunks that are not
    /// here go into the "server only" list. `true` if chunks
    /// are missing.
    async fn pull_manifest(
        &self,
        p: &Project,
        fetcher: &fsip_delivery::http::ReqwestFetcher,
        origin: &str,
        m: &fsip_protocol::ServerManifest,
        head: &Sha256Hash,
        remote: &mut BTreeSet<Sha256Hash>,
    ) -> Result<bool> {
        let fetch = |h: Sha256Hash| async move {
            let path = p.manifest_path(&h);
            if let Ok(b) = std::fs::read(&path) {
                if h.matches(&b) {
                    return Ok(b);
                }
            }
            let b = fsip_cli::inspect::fetch_content(fetcher, origin, m, "manifests", &h, true)
                .await
                .map_err(|e| StudioError::new("server", e.to_string()))?;
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::write(&path, &b)?;
            Ok::<_, StudioError>(b)
        };
        let bytes = fetch(*head).await?;
        let env = Envelope::from_slice(&bytes).map_err(io)?;
        let rm: ReleaseManifest =
            serde_json::from_slice(&env.payload_bytes().map_err(io)?).map_err(io)?;
        let mut missing = false;
        for part in &rm.parts {
            let pb = fetch(part.hash).await?;
            let v: Value = serde_json::from_slice(&pb).map_err(io)?;
            for f in v["files"].as_array().into_iter().flatten() {
                for c in f["chunks"].as_array().into_iter().flatten() {
                    if let Some(h) = c["hash"]
                        .as_str()
                        .and_then(|s| s.parse::<Sha256Hash>().ok())
                    {
                        if !p.chunk_path(&h).exists() {
                            remote.insert(h);
                            missing = true;
                        }
                    }
                }
            }
        }
        Ok(missing)
    }
}
