//! Publishing non-public trees: `members` (`realms@1`) under
//! `{realms}/members/` and access areas (`spaces@1`) sealed under `{pub}/sealed/`,
//! each with a leak check of the public files.

use std::collections::{BTreeMap, BTreeSet};

use fsip_protocol::snapshot::names;
use fsip_protocol::spaces::{MEMBERS, SealedRef};
use fsip_protocol::{FileMap, FileRef, ItemId, PayloadKind, Sha256Hash, UtcTime};
use fsip_trust::KeyPair;
use fsip_trust::sign::sign_json;

use crate::access::{AccessFile, SpaceRecord, Tier};
use crate::error::{CliError, Result};
use crate::fsutil;
use crate::keystore::Passphrases;
use crate::project::Project;
use crate::publish::PublishReport;
use crate::publish::content::{self, Doc, Sources};
use crate::publish::output::Output;
use crate::publish::refs::{self, Checker};
use crate::publish::signing;
use crate::publish::state::{PublishState, ScopeState};

/// Path of `{realms}` in the output folder.
pub const REALMS_DIR: &str = "fsip/realms";

/// Templates of the non-public trees.
#[derive(Debug, Default)]
pub struct Hidden {
    /// The `members` area.
    pub members: Option<Sources>,
    /// Access areas by ID.
    pub spaces: BTreeMap<String, Sources>,
}

/// Empty templates: areas have no layout and no look of their own (spec §6).
fn empty_like(_s: &Sources) -> Sources {
    Sources {
        items: Vec::new(),
        releases: BTreeMap::new(),
        layout: None,
        look: None,
        news: BTreeMap::new(),
    }
}

fn take(all: &mut Sources, ids: &BTreeSet<ItemId>) -> Sources {
    let mut out = empty_like(all);
    let (taken, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut all.items)
        .into_iter()
        .partition(|i| ids.contains(&i.entry.id));
    all.items = kept;
    for it in taken {
        let id = it.entry.id.clone();
        if let Some(r) = all.releases.remove(&id) {
            out.releases.insert(id.clone(), r);
        }
        if let Some(n) = all.news.remove(&id) {
            out.news.insert(id.clone(), n);
        }
        out.items.push(it);
    }
    out
}

/// Splits the templates into the public tree and the areas.
pub fn split(mut all: Sources, access: &AccessFile) -> (Sources, Hidden) {
    let mut hidden = Hidden::default();
    if !access.members.is_empty() {
        hidden.members = Some(take(&mut all, &access.members));
    }
    for s in &access.spaces {
        hidden.spaces.insert(s.id.clone(), take(&mut all, &s.items));
    }
    (all, hidden)
}

fn manifest_has_inline_keys(p: &Project, h: &Sha256Hash) -> bool {
    let Ok(b) = fsutil::read(&p.manifest_path(h)) else {
        return false;
    };
    fsip_protocol::Envelope::from_slice(&b)
        .ok()
        .and_then(|e| e.payload_bytes().ok())
        .and_then(|pl| serde_json::from_slice::<serde_json::Value>(&pl).ok())
        .is_some_and(|v| v.get("keys").is_some_and(|k| !k.is_null()))
}

/// Checks and writes items, images, manifests and chunks of an area; returns
/// the `targets` documents without layout and look.
fn build(
    p: &Project,
    src: &Sources,
    out: &mut Output,
    all_ids: &BTreeSet<ItemId>,
    title: Option<&str>,
) -> Result<Vec<Doc>> {
    let mut check = Checker {
        remote: refs::load_remote(p)?,
        ..Checker::default()
    };
    for it in &src.items {
        check.item(p, out, it)?;
    }
    for list in src.releases.values() {
        check.releases(p, out, list)?;
    }
    for (feed, posts) in &src.news {
        check.news(p, out, feed, posts, all_ids)?;
    }
    // Custom sections of the product pages (change 2027-01-K1); images from the
    // public look.
    let look_keys = crate::look::source(p)?.as_ref().map(refs::look_image_keys);
    check.pages(p, out, None, &src.items, all_ids, look_keys.as_ref())?;
    if !check.errors.is_empty() {
        return Err(CliError::Consistency(check.errors));
    }
    let mut docs: Vec<Doc> = content::build_docs(p, src)?
        .into_iter()
        .filter(|d| d.name != names::LAYOUT && d.name != names::LOOK)
        .collect();
    if let Some(t) = title.filter(|t| !t.is_empty()) {
        for d in &mut docs {
            if d.name == names::catalog(0) {
                if let Some(o) = d.value.as_object_mut() {
                    o.insert("title".into(), serde_json::Value::String(t.to_owned()));
                }
            }
        }
    }
    Ok(docs)
}

/// Expiry of an area root: `area_days` (at least `snapshot_days`). Freshness is
/// ensured by the short-lived pointer (role `timestamp`), which the server can renew.
fn root_expires(p: &Project, now: UtcTime) -> UtcTime {
    let e = &p.config.expiry;
    now.plus_seconds(i64::from(e.area_days.max(e.snapshot_days)) * 86_400)
}

fn pointer_expires(p: &Project, now: UtcTime) -> UtcTime {
    now.plus_seconds(i64::from(p.config.expiry.snapshot_days) * 86_400)
}

/// Stores a file under `.fsip-scoped/`: pointers without signature (the server signs
/// them with its online key) or `{}` for withdrawn links.
fn scoped_put(out: &Output, rel: &str, bytes: &[u8]) -> Result<()> {
    let abs = out.root().join(fsip_admin::client::SCOPED_DIR).join(rel);
    if let Some(d) = abs.parent() {
        std::fs::create_dir_all(d).map_err(|e| CliError::Io {
            path: d.to_path_buf(),
            source: e,
        })?;
    }
    fsutil::write_atomic(&abs, bytes)
}

fn json_bytes<T: serde::Serialize>(v: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(v).map_err(crate::error::json_err("pointer"))
}

/// Publishes `members` and all access areas; checks for leaks first.
#[allow(clippy::too_many_arguments)]
pub fn publish_scopes(
    p: &Project,
    access: &AccessFile,
    hidden: &Hidden,
    public: &Sources,
    state: &mut PublishState,
    out: &mut Output,
    snapshot_key: &KeyPair,
    targets_key: &KeyPair,
    timestamp_key: Option<&KeyPair>,
    pw: &mut Passphrases,
    now: UtcTime,
    report: &mut PublishReport,
) -> Result<()> {
    // Public manifests must never carry content keys.
    for list in public.releases.values() {
        for r in &list.releases {
            for t in &r.targets {
                if manifest_has_inline_keys(p, &t.manifest) {
                    return Err(CliError::Consistency(vec![format!(
                        "releases/{}: manifest {} carries content keys and must not be public",
                        list.item, t.manifest
                    )]));
                }
            }
        }
    }
    let mut all_ids: BTreeSet<ItemId> = public.items.iter().map(|i| i.entry.id.clone()).collect();
    if let Some(m) = &hidden.members {
        all_ids.extend(m.items.iter().map(|i| i.entry.id.clone()));
    }
    for s in hidden.spaces.values() {
        all_ids.extend(s.items.iter().map(|i| i.entry.id.clone()));
    }
    // Images that a public item uses too (e.g. a shared symbol) reveal
    // nothing.
    let shared: BTreeSet<String> = public
        .items
        .iter()
        .flat_map(crate::access::traces)
        .filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()))
        .collect();
    leak_check(p, access, hidden, out, &shared, report)?;
    let _ = std::fs::remove_dir_all(out.root().join(fsip_admin::client::SCOPED_DIR));
    if let Some(m) = &hidden.members {
        publish_members(
            p,
            m,
            &all_ids,
            state,
            out,
            snapshot_key,
            targets_key,
            timestamp_key,
            now,
        )?;
        report.warnings.push(format!(
            "members: {} items only for signed-in accounts",
            m.items.len()
        ));
    } else {
        state.members = None;
    }
    for space in &access.spaces {
        let src = hidden
            .spaces
            .get(&space.id)
            .cloned()
            .unwrap_or_else(|| empty_like(public));
        publish_space(
            p,
            space,
            &src,
            &all_ids,
            state,
            out,
            snapshot_key,
            targets_key,
            timestamp_key,
            pw,
            now,
        )?;
    }
    Ok(())
}

/// Leak check: no ID, no name, no image of a non-public item in a
/// public file (catalog, product pages, layout, translations, search data, news,
/// release lists), and in root delegations only with a non-descriptive ID.
pub fn leak_check(
    p: &Project,
    access: &AccessFile,
    hidden: &Hidden,
    out: &Output,
    shared: &BTreeSet<String>,
    report: &mut PublishReport,
) -> Result<()> {
    let mut needles: Vec<(String, Vec<String>)> = Vec::new();
    let mut space_needles: Vec<(String, Vec<String>)> = Vec::new();
    let traces = |it: &fsip_protocol::Item| -> Vec<String> {
        crate::access::traces(it)
            .into_iter()
            .filter(|t| !shared.contains(t))
            .collect()
    };
    for it in hidden.members.iter().flat_map(|m| m.items.iter()) {
        needles.push((it.entry.id.to_string(), traces(it)));
    }
    for s in hidden.spaces.values() {
        for it in &s.items {
            let t = traces(it);
            needles.push((it.entry.id.to_string(), t.clone()));
            space_needles.push((it.entry.id.to_string(), t));
        }
    }
    if needles.is_empty() {
        return Ok(());
    }
    let public_files: BTreeSet<String> = out
        .paths
        .iter()
        .filter(|f| f.starts_with(out.pub_dir()) && !f.contains("/assets/"))
        .cloned()
        .collect();
    let mut leaks = crate::access::leak_scan(out.root(), &public_files, &needles);
    // Images: an image of an area item must not be under `{pub}/assets/`.
    for (item, t) in &needles {
        for h in t
            .iter()
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            let rel = out.pub_rel(&format!("assets/{h}"));
            if out.paths.contains(&rel) {
                leaks.push(crate::access::Leak {
                    file: rel,
                    what: "image".into(),
                    item: item.clone(),
                });
            }
        }
    }
    // Items of an access area must not be in the `members` tree either.
    let members_files: BTreeSet<String> = out
        .paths
        .iter()
        .filter(|f| f.starts_with(REALMS_DIR))
        .cloned()
        .collect();
    leaks.extend(crate::access::leak_scan(
        out.root(),
        &members_files,
        &space_needles,
    ));
    if !leaks.is_empty() {
        return Err(CliError::Consistency(
            leaks
                .iter()
                .map(|l| format!("leak: {} names {} ({})", l.file, l.what, l.item))
                .collect(),
        ));
    }
    // Delegations with a descriptive ID: warning (security review H3).
    if let Ok((_, _, root)) = p.latest_root() {
        for d in &root.delegations {
            for (item, _) in &needles {
                let leaky =
                    d.name.contains(item.as_str()) || d.items.iter().any(|i| i.as_str() == item);
                if leaky {
                    report.warnings.push(format!(
                        "delegation {} names the non-public item {item} in the public root",
                        d.name
                    ));
                }
            }
        }
    }
    let _ = access;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn publish_members(
    p: &Project,
    src: &Sources,
    all_ids: &BTreeSet<ItemId>,
    state: &mut PublishState,
    out: &mut Output,
    snapshot_key: &KeyPair,
    targets_key: &KeyPair,
    timestamp_key: Option<&KeyPair>,
    now: UtcTime,
) -> Result<()> {
    let dir = format!("{REALMS_DIR}/{MEMBERS}");
    let mut mout = Output::with_dirs(out.root(), &dir, out.chunk_dir());
    let docs = build(p, src, &mut mout, all_ids, None)?;
    let prev = state.members.clone().unwrap_or_default();
    let mut st = ScopeState {
        version: prev.version,
        ..ScopeState::default()
    };
    let mut files = FileMap::new();
    for d in &docs {
        let (signed, s) =
            signing::sign_versioned(d.kind, &d.value, prev.targets.get(&d.name), targets_key)?;
        mout.content(d.dir, &signed.file)?;
        files.insert(
            d.name.clone(),
            FileRef {
                hash: s.file_hash,
                version: s.version,
            },
        );
        st.targets.insert(d.name.clone(), s);
    }
    if files != prev.files || prev.pointer.is_none() {
        st.version += 1;
    }
    let root = crate::access::scoped_root(
        st.version,
        root_expires(p, now),
        files.clone(),
        Some(MEMBERS),
        None,
        None,
    );
    root.validate_structure()?;
    let signed = sign_json(PayloadKind::Snapshot, &root, &[snapshot_key])?;
    let h = mout.content("snapshot", &signed.file)?;
    st.pointer = Some(FileRef {
        hash: h,
        version: st.version,
    });
    st.files = files;
    if let Some(ptr) = st.pointer {
        let rel = format!("{dir}/pointer.json");
        match timestamp_key {
            Some(k) => {
                let file =
                    crate::access::realm_pointer(ptr, now, p.config.expiry.snapshot_days, k)?;
                mout.mutable(&rel, &file)?;
            }
            None => {
                let pl =
                    crate::access::realm_pointer_payload(ptr, now, p.config.expiry.snapshot_days);
                scoped_put(out, &rel, &json_bytes(&pl)?)?;
            }
        }
    }
    st.pointer_expires = Some(pointer_expires(p, now));
    st.root_expires = Some(root.expires);
    out.paths.extend(mout.paths.iter().cloned());
    out.new_files += mout.new_files;
    out.new_chunks += mout.new_chunks;
    state.members = Some(st);
    Ok(())
}

fn sealed_epoch_for(prev: &ScopeState, key: &str, plain_hash: &Sha256Hash, current: u32) -> u32 {
    // Unchanged files keep their epoch (and therefore their name).
    match prev.targets.get(&format!("sealed:{key}")) {
        Some(s) if s.file_hash == *plain_hash => u32::try_from(s.version).unwrap_or(current),
        _ => current,
    }
}

#[allow(clippy::too_many_arguments)]
fn publish_space(
    p: &Project,
    space: &SpaceRecord,
    src: &Sources,
    all_ids: &BTreeSet<ItemId>,
    state: &mut PublishState,
    out: &mut Output,
    snapshot_key: &KeyPair,
    targets_key: &KeyPair,
    timestamp_key: Option<&KeyPair>,
    pw: &mut Passphrases,
    now: UtcTime,
) -> Result<()> {
    let sec = crate::access::load_secrets(p, &space.id, pw)?;
    let server_id = p.server_id()?;
    let work = format!(".space-work/{}", space.id);
    let work_abs = out.root().join(&work);
    let _ = std::fs::remove_dir_all(&work_abs);
    let mut wout = Output::with_dirs(out.root(), &work, out.chunk_dir());
    let docs = build(p, src, &mut wout, all_ids, Some(&space.title))?;
    let prev = state.spaces.get(&space.id).cloned().unwrap_or_default();
    let mut st = ScopeState {
        version: prev.version,
        ..ScopeState::default()
    };
    let mut files = FileMap::new();
    let mut sealed: BTreeMap<String, Sha256Hash> = BTreeMap::new();
    let seal =
        |st: &mut ScopeState, out: &mut Output, key: &str, plain: &[u8]| -> Result<Sha256Hash> {
            let ph = Sha256Hash::of(plain);
            let epoch = sealed_epoch_for(&prev, key, &ph, space.epoch);
            let k = crate::access::key_of(&sec, epoch)?;
            let h = crate::access::seal_into(out, &k, &server_id, &space.id, epoch, plain)?;
            st.targets.insert(
                format!("sealed:{key}"),
                crate::publish::state::SignedState {
                    version: u64::from(epoch),
                    file_hash: ph,
                },
            );
            Ok(h)
        };
    for d in &docs {
        let (signed, s) =
            signing::sign_versioned(d.kind, &d.value, prev.targets.get(&d.name), targets_key)?;
        let h = seal(&mut st, out, &d.name, &signed.file)?;
        files.insert(
            d.name.clone(),
            FileRef {
                hash: s.file_hash,
                version: s.version,
            },
        );
        sealed.insert(d.name.clone(), h);
        st.targets.insert(d.name.clone(), s);
    }
    // Seal images and manifests from the working folder.
    for rel in wout.paths.iter().filter(|r| r.starts_with(&work)) {
        let sub = rel.trim_start_matches(&work).trim_start_matches('/');
        let Some((dir, file)) = sub.split_once('/') else {
            continue;
        };
        if !matches!(dir, "assets" | "manifests") {
            continue;
        }
        let key = format!("{dir}/{}", file.trim_end_matches(".json"));
        let bytes = fsutil::read(&out.root().join(rel))?;
        let h = seal(&mut st, out, &key, &bytes)?;
        sealed.insert(key, h);
    }
    let _ = std::fs::remove_dir_all(&work_abs);
    // Chunks belong in the real folder (content-addressed, encrypted).
    let chunk_dir = out.chunk_dir().to_owned();
    for rel in wout.paths.iter().filter(|r| r.starts_with(&chunk_dir)) {
        out.paths.insert(rel.clone());
    }
    out.new_chunks += wout.new_chunks;
    if files != prev.files || prev.pointer.is_none() {
        st.version += 1;
    }
    let root = crate::access::scoped_root(
        st.version,
        root_expires(p, now),
        files.clone(),
        None,
        Some(&space.id),
        Some(sealed),
    );
    root.validate_structure()?;
    let signed = sign_json(PayloadKind::Snapshot, &root, &[snapshot_key])?;
    // The root always with the newest epoch.
    let key = crate::access::key_of(&sec, space.epoch)?;
    let root_sealed =
        crate::access::seal_into(out, &key, &server_id, &space.id, space.epoch, &signed.file)?;
    let ptr = SealedRef {
        sealed: root_sealed,
        hash: signed.file_hash(),
        version: st.version,
    };
    let prel = out.pub_rel(&format!("spaces/{}/pointer.json", space.id));
    let days = p.config.expiry.snapshot_days;
    match timestamp_key {
        Some(k) => {
            let pointer = crate::access::pointer(&space.id, ptr, space.epoch, now, days, k)?;
            out.mutable(&prel, &pointer)?;
        }
        // The server signs the timestamp, and therefore the pointer too.
        None => {
            let pl = crate::access::pointer_payload(&space.id, ptr, space.epoch, now, days);
            scoped_put(out, &prel, &json_bytes(&pl)?)?;
        }
    }
    st.pointer = Some(ptr.plain());
    st.pointer_expires = Some(pointer_expires(p, now));
    st.root_expires = Some(root.expires);
    st.files = files;
    // Link files (level "static"): reseal active ones, remove withdrawn and expired
    // ones.
    if space.tier == Tier::Static {
        for l in &space.links {
            let rel = out.pub_rel(&format!("links/{}.json", l.locator));
            let ended = l.revoked || l.not_after.is_some_and(|t| t <= now);
            if ended {
                let _ = std::fs::remove_file(out.abs(&rel));
                // At the server `{}` replaces the file (the client reports the link as invalid).
                scoped_put(out, &rel, b"{}")?;
                continue;
            }
            let (_, bytes) = crate::access::link_file(p, space, l, &sec)?;
            out.mutable(&rel, &bytes)?;
        }
    }
    state.spaces.insert(space.id.clone(), st);
    Ok(())
}
