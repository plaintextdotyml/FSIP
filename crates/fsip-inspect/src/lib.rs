//! # fsip-inspect
//!
//! Inspector (server guide §3): checks a server the way a client does: root chain,
//! server manifest with origin, timestamp, snapshot tree and deltas, all
//! `targets` files, release manifests with parts and (optionally) chunks.
//!
//! One implementation for `fsip verify`, the C ABI (`fsip_inspect_run`) and the
//! conformance checks. Network access is the caller's [`Fetcher`]
//! ([`dir::DirFetcher`] for published folders).
#![forbid(unsafe_code)]

pub mod dir;
mod error;

pub use error::{InspectError, Result};

use std::collections::BTreeSet;
use std::fmt::Write as _;

use fsip_delivery::fetch::dirs;
use fsip_delivery::tree::{collect_all, verify_delta};
use fsip_delivery::{FetchError, Fetcher, InstallPlan, ServerLocations, load_parts};
use fsip_protocol::limits::{DEFAULT_METADATA_LIMIT, EXPIRY_WARNING_DAYS, MAX_MANIFEST_BYTES};
use fsip_protocol::{
    CatalogPart, Envelope, FileRef, Item, Layout, PayloadKind, ReleaseList, SearchIndex, ServerId,
    ServerManifest, Sha256Hash, Strings, UtcTime,
};
use fsip_trust::{Clock, ReleaseBinding, ServerTrustState, ServerVerifier, TrustedRoot};

use crate::error::json_err;

/// `https://host[:port]` → (`host`, port). Only `http(s)://` without user info.
pub fn host_port_of_url(url: &str) -> Result<(String, Option<u16>)> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| InspectError::Usage(format!("{url}: expected http(s)://…")))?;
    let hp = rest
        .split('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let (host, port) = match hp.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (
            h.to_owned(),
            Some(
                p.parse::<u16>()
                    .map_err(|_| InspectError::Usage(format!("{url}: Port")))?,
            ),
        ),
        _ => (hp, None),
    };
    let ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if !ok {
        return Err(InspectError::Usage(format!("{url}: invalid host")));
    }
    Ok((host, port))
}

/// Check options.
#[derive(Debug, Clone, Default)]
pub struct VerifyOptions {
    /// Expected server ID (independent source, spec §4); otherwise a TOFU notice.
    pub expected_server_id: Option<ServerId>,
    /// Fetch every chunk and check its hash.
    pub check_chunks: bool,
    /// Offline bundle: missing `targets` files outside the release lists are allowed.
    pub partial: bool,
    /// Chunks that are already checked (e.g. by the server on upload): not
    /// fetched again with `check_chunks`.
    pub known_chunks: Option<std::sync::Arc<BTreeSet<Sha256Hash>>>,
}

/// Report.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Report {
    /// Server-ID.
    pub server_id: Option<ServerId>,
    /// Name.
    pub name: Option<String>,
    /// Root version and expiry.
    pub root: Option<(u64, UtcTime)>,
    /// Timestamp version and expiry.
    pub timestamp: Option<(u64, UtcTime)>,
    /// Snapshot version, expiry, number of files, deltas.
    pub snapshot: Option<(u64, UtcTime, usize, usize)>,
    /// Items in the catalog.
    pub items: usize,
    /// Checked release manifests.
    pub manifests: usize,
    /// Checked chunks.
    pub chunks: usize,
    /// Information.
    pub info: Vec<String>,
    /// Warnings.
    pub warnings: Vec<String>,
    /// Errors.
    pub errors: Vec<String>,
    /// All chunks of the checked manifests (not in the JSON output).
    #[serde(skip)]
    pub chunk_hashes: BTreeSet<Sha256Hash>,
}

impl Report {
    fn err(&mut self, m: impl Into<String>) {
        self.errors.push(m.into());
    }

    /// Human-readable report.
    pub fn render(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "Server: {}  ID {}",
            self.name.as_deref().unwrap_or("?"),
            self.server_id.map_or_else(|| "?".into(), |i| i.to_string())
        );
        if let Some((v, e)) = self.root {
            let _ = writeln!(s, "Root v{v}, valid until {e}");
        }
        if let Some((v, e)) = self.timestamp {
            let _ = writeln!(s, "Timestamp v{v}, valid until {e}");
        }
        if let Some((v, e, n, d)) = self.snapshot {
            let _ = writeln!(s, "Snapshot v{v}, valid until {e}, {n} files, {d} deltas");
        }
        let _ = writeln!(
            s,
            "{} items, {} release manifests, {} chunks checked",
            self.items, self.manifests, self.chunks
        );
        for i in &self.info {
            let _ = writeln!(s, "  info: {i}");
        }
        for w in &self.warnings {
            let _ = writeln!(s, "  WARNING: {w}");
        }
        for e in &self.errors {
            let _ = writeln!(s, "  ERROR: {e}");
        }
        let _ = writeln!(
            s,
            "{}",
            if self.errors.is_empty() {
                "Result: OK"
            } else {
                "Result: ERROR"
            }
        );
        s
    }
}

fn payload_of<T: serde::de::DeserializeOwned>(file: &[u8], what: &str) -> Result<T> {
    let env = Envelope::from_slice(file)?;
    serde_json::from_slice(&env.payload_bytes()?).map_err(json_err(what))
}

/// Folder and file kind for a logical name.
pub fn dir_and_kind(name: &str) -> Option<(&'static str, PayloadKind)> {
    let prefix = name.split('/').next().unwrap_or(name);
    Some(match prefix {
        "catalog" => (dirs::CATALOG, PayloadKind::Catalog),
        "items" => (dirs::ITEMS, PayloadKind::Item),
        "releases" => (dirs::RELEASES, PayloadKind::Releases),
        "layout" => (dirs::LAYOUT, PayloadKind::Layout),
        "look" => (dirs::LOOK, PayloadKind::Look),
        "strings" => (dirs::STRINGS, PayloadKind::Strings),
        "search-index" => (dirs::SEARCH_INDEX, PayloadKind::SearchIndex),
        "news" => (dirs::NEWS, PayloadKind::News),
        "posts" => (dirs::POSTS, PayloadKind::Post),
        _ => return None,
    })
}

/// Checks the server at `origin` (e.g. `https://store.example`) via `fetcher`.
/// Hard errors in the trust chain abort; everything else goes into the report.
pub async fn run<F: Fetcher, C: Clock>(
    fetcher: &F,
    origin: &str,
    clock: C,
    opts: &VerifyOptions,
) -> Result<Report> {
    let mut rep = Report::default();
    match chain(fetcher, origin, clock, opts, &mut rep).await {
        Ok(()) => {}
        Err(e) => rep.err(e.to_string()),
    }
    Ok(rep)
}

async fn chain<F: Fetcher, C: Clock>(
    fetcher: &F,
    origin: &str,
    clock: C,
    opts: &VerifyOptions,
    rep: &mut Report,
) -> Result<()> {
    let (host, port) = host_port_of_url(origin)?;
    let base = ServerLocations::new(origin, &Default::default());
    let manifest_file = fetcher
        .fetch(&base.server_manifest(), DEFAULT_METADATA_LIMIT)
        .await?;
    // Read unverified only to learn id and endpoints; verified below.
    let unverified: ServerManifest = payload_of(&manifest_file, "fsip.json")?;
    let loc = ServerLocations::new(origin, &unverified.endpoints_or_default());

    // Root chain (spec §4 "First contact" + step 1).
    let root1 = fetcher.fetch(&loc.root(1), DEFAULT_METADATA_LIMIT).await?;
    let mut root = TrustedRoot::bootstrap(&root1, &unverified.id)?;
    rep.server_id = Some(unverified.id);
    match &opts.expected_server_id {
        Some(exp) if *exp != unverified.id => {
            return Err(InspectError::Trust(
                fsip_trust::TrustError::ServerIdMismatch {
                    expected: *exp,
                    actual: unverified.id,
                },
            ));
        }
        Some(_) => rep
            .info
            .push("server ID confirmed (independent source)".into()),
        None => rep.warnings.push(
            "server ID unconfirmed (TOFU): check against an independent source with --server-id"
                .into(),
        ),
    }
    let mut n = 1;
    loop {
        match fetcher
            .fetch(&loc.root(n + 1), DEFAULT_METADATA_LIMIT)
            .await
        {
            Ok(next) => {
                root = root.update(&next)?;
                n += 1;
            }
            // Only 404 ends the chain; 403/401/5xx would mean "not checkable" (security review H4).
            Err(FetchError::NotFound(_)) => break,
            Err(e) => return Err(e.into()),
        }
    }
    let mut v = ServerVerifier::new(root, ServerTrustState::default(), clock);

    // Server manifest with origin check.
    let m = v.verify_server_manifest(&manifest_file, &host, port)?;
    rep.name = m.server.name.resolve(&["de", "en"]).map(str::to_owned);

    // Timestamp → Snapshot.
    let ts_file = fetcher
        .fetch(&loc.timestamp(), DEFAULT_METADATA_LIMIT)
        .await?;
    let ts = v.verify_timestamp(&ts_file)?.timestamp;
    let snap_file = fetcher
        .fetch(
            &loc.content(dirs::SNAPSHOT, &ts.snapshot.hash),
            DEFAULT_METADATA_LIMIT,
        )
        .await?;
    let snap = v.verify_snapshot(&snap_file, &ts)?;
    v.downloads_allowed(&ts, &snap)?;
    let now = v.now().now;
    let root_exp = v.root().root().expires;
    rep.root = Some((v.root().version(), root_exp));
    rep.timestamp = Some((ts.version, ts.expires));
    if root_exp.unix() - now.unix() < i64::from(EXPIRY_WARNING_DAYS) * 86_400 {
        rep.warnings.push(format!("root expires soon ({root_exp})"));
    }
    if ts.expires.unix() - now.unix() < 86_400 {
        rep.warnings.push(format!(
            "timestamp expires in less than 1 day ({})",
            ts.expires
        ));
    }

    let files = collect_all(fetcher, &loc, &snap).await?;
    rep.snapshot = Some((snap.version, snap.expires, files.len(), snap.deltas.len()));
    for d in snap.delta_refs() {
        match fetcher
            .fetch(
                &loc.content(dirs::SNAPSHOT_DELTA, &d.hash),
                DEFAULT_METADATA_LIMIT,
            )
            .await
        {
            Ok(b) => match verify_delta(&b, &d.hash) {
                Ok(delta) if delta.from == d.from && delta.to == d.to => {}
                Ok(_) => rep.err(format!(
                    "delta {}→{} does not match the entry",
                    d.from, d.to
                )),
                Err(e) => rep.err(format!("Delta {}→{}: {e}", d.from, d.to)),
            },
            Err(FetchError::NotFound(_)) if opts.partial => {}
            Err(e) => rep.err(format!("Delta {}→{}: {e}", d.from, d.to)),
        }
    }

    targets(fetcher, &loc, &mut v, &files, opts, rep).await
}

async fn targets<F: Fetcher, C: Clock>(
    fetcher: &F,
    loc: &ServerLocations,
    v: &mut ServerVerifier<C>,
    files: &fsip_protocol::FileMap,
    opts: &VerifyOptions,
    rep: &mut Report,
) -> Result<()> {
    let mut item_ids = BTreeSet::new();
    let mut icons = BTreeSet::new();
    let mut lists = Vec::new();
    let mut look: Option<serde_json::Value> = None;
    let mut pages: Vec<Item> = Vec::new();
    let mut layout: Option<Layout> = None;
    for (name, fref) in files {
        let Some((dir, kind)) = dir_and_kind(name) else {
            rep.warnings.push(format!("unknown logical name {name}"));
            continue;
        };
        let bytes = match fetcher
            .fetch(&loc.content(dir, &fref.hash), DEFAULT_METADATA_LIMIT)
            .await
        {
            Ok(b) => b,
            Err(FetchError::NotFound(_)) if opts.partial => {
                continue;
            }
            Err(e) => {
                rep.err(format!("{name}: {e}"));
                continue;
            }
        };
        if let Err(e) = check_target(
            v,
            name,
            &bytes,
            kind,
            fref,
            rep,
            &mut item_ids,
            &mut icons,
            &mut lists,
            &mut look,
            &mut pages,
            &mut layout,
        ) {
            rep.err(format!("{name}: {e}"));
        }
    }
    if let Some(doc) = &look {
        look_check(fetcher, loc, doc, opts, rep).await;
    }
    rep.items = item_ids.len();
    for h in &icons {
        let url = format!("{}/assets/{}", loc.public, h.to_hex());
        match fetcher.fetch(&url, DEFAULT_METADATA_LIMIT).await {
            Ok(b) if h.matches(&b) => {}
            Ok(_) => rep.err(format!("image {h}: wrong hash")),
            Err(FetchError::NotFound(_)) if opts.partial => {}
            Err(e) => rep.err(format!("image {h}: {e}")),
        }
    }
    let mut paths = fsip_protocol::relations::ReleasePaths::new();
    for list in lists {
        releases(fetcher, loc, v, &list, opts, rep, &mut paths).await;
    }
    relations_check(&pages, layout.as_ref(), &paths, rep);
    Ok(())
}

/// Relations and start view (spec §6 "Relations", "Layout", spec §7 `extends`; change
/// 2027-01-J1): an add-on that would overwrite files of its base, an
/// `addons` entry without `extends`, unknown items and a start view without
/// an item are errors (server: `422 inconsistent`); an add-on that does not name
/// its base is a warning (transition).
fn relations_check(
    pages: &[Item],
    layout: Option<&Layout>,
    paths: &fsip_protocol::relations::ReleasePaths,
    rep: &mut Report,
) {
    let refs: Vec<&Item> = pages.iter().collect();
    for it in pages {
        if let Err(e) = fsip_protocol::relations::validate_relations(it) {
            rep.err(format!("items/{}: {e}", it.entry.id));
        }
    }
    for p in fsip_protocol::relations::check_relation_graph(&refs)
        .into_iter()
        .chain(fsip_protocol::relations::addon_overwrites(&refs, paths))
    {
        let m = format!("items/{}: {} {}", p.item, p.code, p.other);
        if p.code == "addon_unlisted" {
            rep.warnings.push(m);
        } else {
            rep.err(m);
        }
    }
    if let Some(s) = layout.and_then(|l| l.start.as_ref()) {
        let ok = match s.to.as_str() {
            "item" => pages.iter().any(|p| p.entry.id.as_str() == s.id),
            "tab" => layout.is_some_and(|l| l.tabs.iter().any(|t| t.id == s.id)),
            _ => false,
        };
        if !ok {
            rep.err(format!("layout: start {} {} missing", s.to, s.id));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_target<C: Clock>(
    v: &mut ServerVerifier<C>,
    name: &str,
    bytes: &[u8],
    kind: PayloadKind,
    fref: &FileRef,
    rep: &mut Report,
    item_ids: &mut BTreeSet<String>,
    icons: &mut BTreeSet<Sha256Hash>,
    lists: &mut Vec<ReleaseList>,
    look: &mut Option<serde_json::Value>,
    pages: &mut Vec<Item>,
    layout: &mut Option<Layout>,
) -> Result<()> {
    match kind {
        PayloadKind::News => {
            let n: fsip_protocol::news::NewsPart = v.verify_target(name, bytes, kind, fref)?;
            n.validate()?;
            if name != fsip_protocol::news::news_name(n.feed.as_str(), n.part) {
                rep.err(format!("{name} contains news/{}/{}", n.feed, n.part));
            }
        }
        PayloadKind::Post => {
            if bytes.len() > fsip_protocol::news::MAX_POST_BYTES * 2 {
                rep.err(format!("{name}: post too large"));
            }
            let x: fsip_protocol::news::Post = v.verify_target(name, bytes, kind, fref)?;
            x.validate()?;
            if name != fsip_protocol::news::post_name(x.feed.as_str(), &x.head.id) {
                rep.err(format!("{name} contains posts/{}/{}", x.feed, x.head.id));
            }
        }
        PayloadKind::Look => {
            let doc: fsip_look::json::StrictJson = v.verify_target(name, bytes, kind, fref)?;
            *look = Some(doc.0);
        }
        PayloadKind::Item => {
            let it: Item = v.verify_target(name, bytes, kind, fref)?;
            if name != format!("items/{}", it.entry.id) {
                rep.err(format!("{name} contains {}", it.entry.id));
            }
            icons.insert(it.entry.icon);
            item_ids.insert(it.entry.id.to_string());
            pages.push(it);
        }
        PayloadKind::Catalog => {
            let c: CatalogPart = v.verify_target(name, bytes, kind, fref)?;
            c.validate_structure()?;
            for e in c.entries.iter().flatten() {
                icons.insert(e.icon);
            }
        }
        PayloadKind::Releases => {
            let l: ReleaseList = v.verify_target(name, bytes, kind, fref)?;
            l.validate_structure()?;
            lists.push(l);
        }
        PayloadKind::Layout => *layout = Some(v.verify_target::<Layout>(name, bytes, kind, fref)?),
        PayloadKind::Strings => drop(v.verify_target::<Strings>(name, bytes, kind, fref)?),
        PayloadKind::SearchIndex => {
            drop(v.verify_target::<SearchIndex>(name, bytes, kind, fref)?);
        }
        _ => drop(v.verify_target::<serde_json::Value>(name, bytes, kind, fref)?),
    }
    Ok(())
}

/// Design (`look@1`, spec §7.7): checks the document and every file "like a client"
/// with `fsip-look`: schema, budgets, hash, kind, limits, rebuild, flashes, every
/// variant. Errors go into the report (server: `422 inconsistent`).
async fn look_check<F: Fetcher>(
    fetcher: &F,
    loc: &ServerLocations,
    doc: &serde_json::Value,
    opts: &VerifyOptions,
    rep: &mut Report,
) {
    let name = fsip_protocol::snapshot::names::LOOK;
    let Ok(bytes) = serde_json::to_vec(doc) else {
        rep.err(format!("{name}: not JSON"));
        return;
    };
    let d = fsip_look::check_document(&bytes);
    if d.rejected() {
        for m in d.messages.iter().filter(|m| m.is_error()) {
            rep.err(format!("{name}: {}", m.line()));
        }
        return;
    }
    // Fetch all files in a fixed order (base look and variants).
    let mut decls: std::collections::BTreeMap<String, fsip_look::AssetDecl> =
        std::collections::BTreeMap::new();
    for l in d.base.iter().chain(d.variants.iter().map(|(_, l)| l)) {
        for (k, a) in &l.assets {
            decls.entry(k.clone()).or_insert_with(|| a.clone());
        }
    }
    let mut files: std::collections::BTreeMap<String, Vec<u8>> = std::collections::BTreeMap::new();
    for a in decls.values() {
        let wanted: Vec<(String, u64)> = if a.kind == "video" {
            a.renditions
                .iter()
                .map(|r| (r.hash.clone(), r.bytes))
                .collect()
        } else {
            vec![(a.hash.clone(), a.bytes)]
        };
        for (h, n) in wanted {
            let hex = h.trim_start_matches("sha256:");
            let url = format!("{}/assets/{hex}", loc.public);
            match fetcher
                .fetch(
                    &url,
                    usize::try_from(n).unwrap_or(usize::MAX).saturating_add(1),
                )
                .await
            {
                Ok(b) => {
                    files.insert(h, b);
                }
                Err(FetchError::NotFound(_)) if opts.partial => {}
                Err(_) => {}
            }
        }
    }
    let b = fsip_look::check_bundle(
        &bytes,
        &mut |_, a, r| {
            let h = if a.kind == "video" {
                a.renditions.get(r)?.hash.clone()
            } else {
                a.hash.clone()
            };
            files.get(&h).cloned()
        },
        &fsip_look::BundleOptions {
            all_renditions: true,
            ..Default::default()
        },
    );
    for m in &b.messages {
        match m.severity {
            fsip_look::Severity::Error => rep.err(format!("{name}: {}", m.line())),
            fsip_look::Severity::Warning => rep.warnings.push(format!("{name}: {}", m.line())),
            fsip_look::Severity::Note => rep.info.push(format!("{name}: {}", m.line())),
        }
    }
}

async fn releases<F: Fetcher, C: Clock>(
    fetcher: &F,
    loc: &ServerLocations,
    v: &mut ServerVerifier<C>,
    list: &ReleaseList,
    opts: &VerifyOptions,
    rep: &mut Report,
    paths: &mut fsip_protocol::relations::ReleasePaths,
) {
    let mut sorted: Vec<_> = list.releases.iter().collect();
    sorted.sort_by_key(|r| r.seq);
    for r in sorted {
        if list.is_revoked(r.seq) {
            rep.info
                .push(format!("{} seq {} blocked (revoked)", list.item, r.seq));
            continue;
        }
        let channel = list.channel_of(r).unwrap_or("stable").to_owned();
        for t in &r.targets {
            let ctx = format!("{} seq {} {}/{}", list.item, r.seq, t.os, t.arch);
            let bytes = match fetcher
                .fetch(
                    &loc.content(dirs::MANIFESTS, &t.manifest),
                    MAX_MANIFEST_BYTES,
                )
                .await
            {
                Ok(b) => b,
                Err(FetchError::NotFound(_)) if opts.partial => continue,
                Err(e) => {
                    rep.err(format!("{ctx}: {e}"));
                    continue;
                }
            };
            let binding = ReleaseBinding {
                item: list.item.clone(),
                seq: r.seq,
                os: t.os.clone(),
                arch: t.arch.clone(),
                manifest_hash: t.manifest,
            };
            let head = match v.verify_release_manifest(&bytes, &binding, &channel) {
                Ok(m) => m.manifest,
                Err(e) => {
                    rep.err(format!("{ctx}: {e}"));
                    continue;
                }
            };
            let plan = match load_parts(fetcher, loc, &head).await {
                Ok(parts) => {
                    if let Err(e) =
                        fsip_protocol::components::validate_components(&head).and_then(|()| {
                            fsip_protocol::components::validate_component_files(&head, &parts)
                        })
                    {
                        rep.err(format!("{ctx}: components: {e}"));
                    }
                    InstallPlan::from_parts(&head, &parts)
                }
                Err(e) => Err(e),
            };
            let plan = match plan {
                Ok(p) => p,
                Err(e) => {
                    rep.err(format!("{ctx}: {e}"));
                    continue;
                }
            };
            rep.manifests += 1;
            let key = (list.item.clone(), format!("{}/{}", t.os, t.arch));
            if paths.get(&key).is_none_or(|(s, _)| *s < r.seq) {
                paths.insert(
                    key,
                    (r.seq, plan.paths().map(ToString::to_string).collect()),
                );
            }
            rep.chunk_hashes.extend(
                plan.files
                    .iter()
                    .flat_map(|f| f.chunks.iter().map(|c| c.hash)),
            );
            if opts.check_chunks {
                for c in plan.files.iter().flat_map(|f| f.chunks.iter()) {
                    if opts
                        .known_chunks
                        .as_ref()
                        .is_some_and(|k| k.contains(&c.hash))
                    {
                        rep.chunks += 1;
                        continue;
                    }
                    let url = loc.chunk_urls(&c.hash, None).into_iter().next();
                    let res = match url {
                        Some(u) => fetcher
                            .fetch(&u, fsip_delivery::chunk::max_stored_size(c))
                            .await
                            .map_err(|e| e.to_string()),
                        None => Err("no chunk address".into()),
                    };
                    match res {
                        Ok(b) if c.hash.matches(&b) => rep.chunks += 1,
                        Ok(_) => rep.err(format!("{ctx}: chunk {} wrong hash", c.hash)),
                        Err(e) => rep.err(format!("{ctx}: chunk {}: {e}", c.hash)),
                    }
                }
            }
        }
    }
}

/// Published state of a server, checked like a client does (for "Get from
/// server" in FSIP Studio): root versions, server manifest, timestamp, snapshot and
/// all `targets` files with version and content.
#[derive(Debug, Clone)]
pub struct Published {
    /// Server-ID.
    pub server_id: ServerId,
    /// Root versions from 1 (file bytes).
    pub roots: Vec<Vec<u8>>,
    /// Server manifest (file bytes and content).
    pub manifest: (Vec<u8>, ServerManifest),
    /// Timestamp-Version.
    pub timestamp_version: u64,
    /// Snapshot root (content) and the hash of its file.
    pub snapshot: (fsip_protocol::Snapshot, Sha256Hash),
    /// Complete file list.
    pub files: fsip_protocol::FileMap,
    /// Content of every `targets` file (checked) by logical name.
    pub docs: std::collections::BTreeMap<String, serde_json::Value>,
}

/// Fetches and checks the published state at `origin` (like [`run`], but with
/// content instead of a report). Expects the server ID `expected`.
pub async fn fetch_published<F: Fetcher, C: Clock>(
    fetcher: &F,
    origin: &str,
    clock: C,
    expected: &ServerId,
) -> Result<Published> {
    let (host, port) = host_port_of_url(origin)?;
    let base = ServerLocations::new(origin, &Default::default());
    let manifest_file = fetcher
        .fetch(&base.server_manifest(), DEFAULT_METADATA_LIMIT)
        .await?;
    let unverified: ServerManifest = payload_of(&manifest_file, "fsip.json")?;
    if unverified.id != *expected {
        return Err(InspectError::Trust(
            fsip_trust::TrustError::ServerIdMismatch {
                expected: *expected,
                actual: unverified.id,
            },
        ));
    }
    let loc = ServerLocations::new(origin, &unverified.endpoints_or_default());
    let root1 = fetcher.fetch(&loc.root(1), DEFAULT_METADATA_LIMIT).await?;
    let mut root = TrustedRoot::bootstrap(&root1, expected)?;
    let mut roots = vec![root1];
    let mut n = 1;
    loop {
        match fetcher
            .fetch(&loc.root(n + 1), DEFAULT_METADATA_LIMIT)
            .await
        {
            Ok(next) => {
                root = root.update(&next)?;
                roots.push(next);
                n += 1;
            }
            Err(FetchError::NotFound(_)) => break,
            Err(e) => return Err(e.into()),
        }
    }
    let mut v = ServerVerifier::new(root, ServerTrustState::default(), clock);
    let manifest = v.verify_server_manifest(&manifest_file, &host, port)?;
    let ts_file = fetcher
        .fetch(&loc.timestamp(), DEFAULT_METADATA_LIMIT)
        .await?;
    let ts = v.verify_timestamp(&ts_file)?.timestamp;
    let snap_file = fetcher
        .fetch(
            &loc.content(dirs::SNAPSHOT, &ts.snapshot.hash),
            DEFAULT_METADATA_LIMIT,
        )
        .await?;
    let snap = v.verify_snapshot(&snap_file, &ts)?;
    let files = collect_all(fetcher, &loc, &snap).await?;
    let mut docs = std::collections::BTreeMap::new();
    for (name, fref) in &files {
        let Some((dir, kind)) = dir_and_kind(name) else {
            continue;
        };
        let bytes = fetcher
            .fetch(&loc.content(dir, &fref.hash), DEFAULT_METADATA_LIMIT)
            .await?;
        let value: serde_json::Value = v.verify_target(name, &bytes, kind, fref)?;
        docs.insert(name.clone(), value);
    }
    Ok(Published {
        server_id: *expected,
        roots,
        manifest: (manifest_file, manifest),
        timestamp_version: ts.version,
        snapshot: (snap, ts.snapshot.hash),
        files,
        docs,
    })
}

/// Fetches a content-addressed file under `{pub}/<dir>/` and checks its hash.
pub async fn fetch_content<F: Fetcher>(
    fetcher: &F,
    origin: &str,
    manifest: &ServerManifest,
    dir: &str,
    hash: &Sha256Hash,
    json: bool,
) -> Result<Vec<u8>> {
    let loc = ServerLocations::new(origin, &manifest.endpoints_or_default());
    let url = if json {
        loc.content(dir, hash)
    } else {
        format!("{}/{dir}/{}", loc.public, hash.to_hex())
    };
    let bytes = fetcher.fetch(&url, MAX_MANIFEST_BYTES).await?;
    if !hash.matches(&bytes) {
        return Err(InspectError::Trust(fsip_trust::TrustError::Binding(
            format!("{dir}/{hash}: hash mismatch"),
        )));
    }
    Ok(bytes)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn page(id: &str, extra: serde_json::Value) -> Item {
        let mut v = serde_json::json!({"id": id, "kind": "app", "name": id, "summary": id,
            "icon": Sha256Hash::of(b"i").to_string(), "access": "free",
            "publisher": "P", "developer": "D", "description": []});
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        serde_json::from_value(v).unwrap()
    }

    /// Server and `fsip verify` check relations like a client does (422 on errors).
    #[test]
    fn relations_and_start_are_checked() {
        let base = page(
            "de.x.game",
            serde_json::json!({"relations": {"addons": ["de.x.dlc"]}}),
        );
        let dlc = page(
            "de.x.dlc",
            serde_json::json!({"relations": {"extends": ["de.x.game"]}, "target_dir": "bin"}),
        );
        let unlisted = page(
            "de.x.two",
            serde_json::json!({"relations": {"extends": ["de.x.game"]}, "target_dir": "dlc/two"}),
        );
        let mut paths = fsip_protocol::relations::ReleasePaths::new();
        paths.insert(
            (fsip_protocol::ItemId::new("de.x.game"), "linux/x64".into()),
            (1, vec!["bin/game".into()]),
        );
        let layout: Layout = serde_json::from_value(
            serde_json::json!({"tabs": [], "start": {"to": "item", "id": "de.x.none"}}),
        )
        .unwrap();
        let mut rep = Report::default();
        relations_check(&[base, dlc, unlisted], Some(&layout), &paths, &mut rep);
        assert!(
            rep.errors
                .iter()
                .any(|e| e.contains("addon_overwrites bin/game")),
            "{:?}",
            rep.errors
        );
        assert!(
            rep.errors
                .iter()
                .any(|e| e.contains("start item de.x.none"))
        );
        assert!(
            rep.warnings
                .iter()
                .any(|w| w.contains("de.x.two: addon_unlisted"))
        );
        assert_eq!(rep.errors.len(), 2, "{:?}", rep.errors);
    }
}
