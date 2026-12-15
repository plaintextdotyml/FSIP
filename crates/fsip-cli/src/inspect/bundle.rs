//! Offline bundle `.fsipbundle` (spec §7): create from a published folder and verify.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use fsip_delivery::fetch::dirs;
use fsip_delivery::{Fetcher, MemoryFetcher, ServerLocations, load_parts};
use fsip_protocol::limits::{
    DEFAULT_BUNDLE_MAX_AGE_DAYS, DEFAULT_METADATA_LIMIT, MAX_MANIFEST_BYTES,
};
use fsip_protocol::version::SPEC_VERSION;
use fsip_protocol::{
    BundleIndex, Envelope, ItemId, KnownEntry, ManifestPart, OpenTagged, ReleaseList,
    ReleaseManifest, Root, ServerManifest, Sha256Hash, Snapshot, SnapshotNode, Timestamp, UtcTime,
};
use fsip_trust::FixedClock;

use crate::error::{CliError, IoContext, Result, json_err};
use crate::fsutil;
use crate::inspect::dir::DirFetcher;
use crate::inspect::{Report, VerifyOptions, run as inspect};
use crate::zip::{ZipWriter, read_stored};

/// Options for `fsip bundle`.
#[derive(Debug, Clone, Default)]
pub struct BundleOptions {
    /// Only these items (empty = all with releases).
    pub items: Vec<ItemId>,
    /// All non-blocked releases instead of only the newest per channel.
    pub all_releases: bool,
}

/// Result.
#[derive(Debug, Clone)]
pub struct BundleReport {
    /// Number of files in the bundle.
    pub files: usize,
    /// Bytes.
    pub bytes: u64,
    /// Items.
    pub items: Vec<String>,
}

fn payload<T: serde::de::DeserializeOwned>(b: &[u8], what: &str) -> Result<T> {
    serde_json::from_slice(&Envelope::from_slice(b)?.payload_bytes()?).map_err(json_err(what))
}

/// Origin (`https://host[:port]`) from the highest root of a folder or bundle.
fn origin_of(root_file: &[u8]) -> Result<String> {
    let root: Root = payload(root_file, "root")?;
    let first = root
        .origins
        .first()
        .ok_or_else(|| CliError::Bundle("root without origins".into()))?;
    Ok(format!("https://{first}"))
}

async fn get<F: Fetcher>(f: &F, url: &str) -> Result<Vec<u8>> {
    Ok(f.fetch(url, MAX_MANIFEST_BYTES).await?)
}

/// Creates an offline bundle from the static folder `dir`.
pub async fn create(dir: &Path, out: &Path, opts: &BundleOptions) -> Result<BundleReport> {
    // Find the highest root and take the origin from it.
    let probe = DirFetcher::new("https://probe.invalid", dir);
    let manifest_bytes = get(&probe, "https://probe.invalid/.well-known/fsip.json").await?;
    let manifest: ServerManifest = payload(&manifest_bytes, "fsip.json")?;
    let ploc = ServerLocations::new("https://probe.invalid", &manifest.endpoints_or_default());
    let mut roots = Vec::new();
    while let Ok(b) = probe
        .fetch(&ploc.root(roots.len() as u64 + 1), DEFAULT_METADATA_LIMIT)
        .await
    {
        roots.push(b);
    }
    let last = roots
        .last()
        .ok_or_else(|| CliError::Bundle("root/1.json missing".into()))?;
    let origin = origin_of(last)?;
    let f = DirFetcher::new(&origin, dir);
    let loc = ServerLocations::new(&origin, &manifest.endpoints_or_default());

    // First verify like a client: no bundle from a broken state.
    let rep = inspect(
        &f,
        &origin,
        fsip_trust::SystemClock,
        &VerifyOptions::default(),
    )
    .await?;
    if !rep.errors.is_empty() {
        return Err(CliError::Bundle(format!(
            "state is not valid:\n{}",
            rep.render()
        )));
    }

    let mut zip = ZipWriter::new(std::io::BufWriter::new(std::fs::File::create(out).at(out)?));
    let mut count = 0usize;
    let mut bytes_total = 0u64;
    let mut add = |zip: &mut ZipWriter<_>, name: &str, data: &[u8]| -> Result<()> {
        count += 1;
        bytes_total += data.len() as u64;
        zip.add(name, data)
    };
    let mut root_names = Vec::new();
    for (i, r) in roots.iter().enumerate() {
        let name = format!("root/{}.json", i + 1);
        add(&mut zip, &name, r)?;
        root_names.push(name);
    }
    add(&mut zip, "fsip.json", &manifest_bytes)?;
    let ts_bytes = get(&f, &loc.timestamp()).await?;
    add(&mut zip, "timestamp.json", &ts_bytes)?;
    let ts: Timestamp = payload(&ts_bytes, "timestamp")?;
    let snap_bytes = get(&f, &loc.content(dirs::SNAPSHOT, &ts.snapshot.hash)).await?;
    let snap_name = format!("snapshot/{}.json", ts.snapshot.hash.to_hex());
    add(&mut zip, &snap_name, &snap_bytes)?;
    let snap: Snapshot = payload(&snap_bytes, "snapshot")?;

    // All snapshot nodes (the client needs the path to every release list).
    let mut nodes = Vec::new();
    let mut frontier: Vec<Sha256Hash> = snap.nodes.clone().unwrap_or_default();
    let mut files = snap.files.clone().unwrap_or_default();
    while let Some(h) = frontier.pop() {
        let b = get(&f, &loc.content(dirs::SNAPSHOT_NODE, &h)).await?;
        add(&mut zip, &format!("snapshot-node/{}.json", h.to_hex()), &b)?;
        nodes.push(h);
        match serde_json::from_slice::<SnapshotNode>(&b).map_err(json_err("snapshot-node"))? {
            SnapshotNode::Inner { nodes } => frontier.extend(nodes),
            SnapshotNode::Leaf { files: fl } => files.extend(fl),
        }
    }

    let mut releases = BTreeMap::new();
    let mut manifests = Vec::new();
    let mut parts_seen = BTreeSet::new();
    let mut chunks_seen = BTreeSet::new();
    let mut items = Vec::new();
    for (name, fref) in &files {
        let Some(id) = name.strip_prefix("releases/") else {
            continue;
        };
        if !opts.items.is_empty() && !opts.items.iter().any(|i| i.as_str() == id) {
            continue;
        }
        let b = get(&f, &loc.content(dirs::RELEASES, &fref.hash)).await?;
        let rel_name = format!("releases/{}.json", fref.hash.to_hex());
        add(&mut zip, &rel_name, &b)?;
        releases.insert(id.to_owned(), rel_name);
        items.push(id.to_owned());
        let list: ReleaseList = payload(&b, "releases")?;
        for r in select_releases(&list, opts.all_releases) {
            for t in &r.targets {
                let hb = get(&f, &loc.content(dirs::MANIFESTS, &t.manifest)).await?;
                add(
                    &mut zip,
                    &format!("manifests/{}.json", t.manifest.to_hex()),
                    &hb,
                )?;
                manifests.push(t.manifest);
                let head: ReleaseManifest = payload(&hb, "manifest")?;
                for p in load_parts(&f, &loc, &head)
                    .await
                    .map_err(CliError::from)?
                    .iter()
                    .zip(&head.parts)
                {
                    let (part, pref): (&ManifestPart, _) = p;
                    if parts_seen.insert(pref.hash) {
                        let pb = get(&f, &loc.content(dirs::MANIFESTS, &pref.hash)).await?;
                        add(
                            &mut zip,
                            &format!("manifests/{}.json", pref.hash.to_hex()),
                            &pb,
                        )?;
                    }
                    for e in &part.files {
                        if let OpenTagged::Known(KnownEntry::File { chunks, .. }) = e {
                            for c in chunks {
                                if chunks_seen.insert(c.hash) {
                                    let url = loc
                                        .chunk_urls(&c.hash, None)
                                        .into_iter()
                                        .next()
                                        .unwrap_or_default();
                                    let cb = get(&f, &url).await?;
                                    add(&mut zip, &format!("chunks/{}", c.hash.to_hex()), &cb)?;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if releases.is_empty() {
        return Err(CliError::Bundle("no release lists for the bundle".into()));
    }
    let index = BundleIndex {
        format: "fsipbundle".into(),
        fsip: SPEC_VERSION.into(),
        server_id: manifest.id,
        created: UtcTime::now_system(),
        roots: root_names,
        server_manifest: "fsip.json".into(),
        timestamp: "timestamp.json".into(),
        snapshot: snap_name,
        snapshot_nodes: Some(nodes),
        releases,
        manifests,
        manifest_parts: Some(parts_seen.into_iter().collect()),
        chunks: Some(chunks_seen.into_iter().collect()),
        offline_entitlement: None,
    };
    let index_bytes = fsutil::to_json("index.json", &index)?;
    add(&mut zip, "index.json", &index_bytes)?;
    zip.finish()?;
    Ok(BundleReport {
        files: count,
        bytes: bytes_total,
        items,
    })
}

fn select_releases(list: &ReleaseList, all: bool) -> Vec<&fsip_protocol::Release> {
    let live: Vec<_> = list
        .releases
        .iter()
        .filter(|r| !list.is_revoked(r.seq))
        .collect();
    if all {
        return live;
    }
    let mut best: BTreeMap<&str, &fsip_protocol::Release> = BTreeMap::new();
    for r in live {
        let ch = list.channel_of(r).unwrap_or("stable");
        if best.get(ch).is_none_or(|b| b.seq < r.seq) {
            best.insert(ch, r);
        }
    }
    best.into_values().collect()
}

/// Verifies an offline bundle like a client: root chain, signatures and hashes,
/// timestamp/snapshot at creation time, age at most `max_age_days`.
pub async fn verify(path: &Path, max_age_days: Option<u32>, now: UtcTime) -> Result<Report> {
    let entries = read_stored(&fsutil::read(path)?)?;
    let index: BundleIndex = serde_json::from_slice(
        entries
            .get("index.json")
            .ok_or_else(|| CliError::Bundle("index.json missing".into()))?,
    )
    .map_err(json_err("index.json"))?;
    if index.format != "fsipbundle"
        || index.roots.first().map(String::as_str) != Some("root/1.json")
    {
        return Err(CliError::Bundle(
            "index.json: format or roots invalid".into(),
        ));
    }
    let max_age = i64::from(max_age_days.unwrap_or(DEFAULT_BUNDLE_MAX_AGE_DAYS)) * 86_400;
    let get = |name: &str| -> Result<&Vec<u8>> {
        entries
            .get(name)
            .ok_or_else(|| CliError::Bundle(format!("{name} missing in the bundle")))
    };
    let last_root = get(index.roots.last().map_or("root/1.json", String::as_str))?;
    let origin = origin_of(last_root)?;
    let manifest: ServerManifest = payload(get(&index.server_manifest)?, "fsip.json")?;
    let loc = ServerLocations::new(&origin, &manifest.endpoints_or_default());

    let mut mf = MemoryFetcher::new();
    mf.insert(loc.server_manifest(), get(&index.server_manifest)?.clone());
    for (i, r) in index.roots.iter().enumerate() {
        mf.insert(loc.root(i as u64 + 1), get(r)?.clone());
    }
    mf.insert(loc.timestamp(), get(&index.timestamp)?.clone());
    for (name, data) in &entries {
        if let Some(hex) = name.strip_prefix("chunks/") {
            for base in &loc.chunks {
                mf.insert(format!("{base}/{hex}"), data.clone());
            }
        } else if name.contains('/') && !name.starts_with("root/") {
            mf.insert(format!("{}/{name}", loc.public), data.clone());
        }
    }
    let opts = VerifyOptions {
        expected_server_id: Some(index.server_id),
        check_chunks: true,
        partial: true,
        known_chunks: None,
    };
    let mut rep = inspect(&mf, &origin, FixedClock(index.created.unix()), &opts).await?;
    let age = now.unix() - index.created.unix();
    if age > max_age {
        rep.errors.push(format!(
            "bundle is {} days old (at most {} allowed, bundle_max_age_days)",
            age / 86_400,
            max_age / 86_400
        ));
    } else {
        rep.info.push(format!(
            "bundle from {} (timestamp/snapshot checked at creation time)",
            index.created
        ));
    }
    for (id, p) in &index.releases {
        if !entries.contains_key(p) {
            rep.errors.push(format!("release list of {id} missing"));
        }
    }
    if rep.manifests < index.manifests.len() {
        rep.errors.push(format!(
            "only {} of {} manifests checked",
            rep.manifests,
            index.manifests.len()
        ));
    }
    Ok(rep)
}
