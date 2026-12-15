//! Shared helpers of the integration tests: create a store, simulate a client.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fsip_cli::commands::{add, init, release};
use fsip_cli::config::ChunkSection;
use fsip_cli::inspect::dir::DirFetcher;
use fsip_cli::keystore::{KdfParams, Passphrases};
use fsip_cli::project::Project;
use fsip_cli::publish::{self, PublishOptions, PublishReport};
use fsip_delivery::ChunkSource;
use fsip_delivery::fetch::dirs;
use fsip_delivery::tree::{SyncOutcome, collect_all, lookup, sync_via_deltas};
use fsip_delivery::{
    ContentKeyring, Fetcher, InstallPlan, ServerLocations, Staging, assemble_release, load_parts,
};
use fsip_protocol::limits::DEFAULT_METADATA_LIMIT;
use fsip_protocol::{
    Arch, Envelope, FileMap, ItemId, Os, PayloadKind, ReleaseList, ReleaseManifest, ServerId,
    ServerManifest, Snapshot, Timestamp,
};
use fsip_trust::{Clock, ReleaseBinding, ServerTrustState, ServerVerifier, TrustedRoot};

pub const ORIGIN: &str = "https://store.example";

pub fn pw() -> Passphrases {
    Passphrases::fixed("test-passphrase")
}

pub fn fast_kdf() -> KdfParams {
    KdfParams {
        m_cost_kib: 64,
        t_cost: 1,
        p_cost: 1,
    }
}

/// New project with small chunks (so that files consist of several chunks).
pub fn new_store(dir: &Path, origin: &str, fanout: Vec<u32>) -> Project {
    let opts = init::InitOptions {
        name: "Test-Store".into(),
        origins: vec![origin.into()],
        publisher: Some("Test GmbH".into()),
        homepage: None,
        root_keys: 1,
        root_threshold: 1,
        kdf: fast_kdf(),
        fanout,
    };
    let proj = dir.join("proj");
    init::run(&proj, &opts, &mut pw()).unwrap();
    let mut p = Project::open(&proj).unwrap();
    p.config.chunks = ChunkSection {
        min_size: 16 * 1024,
        avg_size: 64 * 1024,
        max_size: 256 * 1024,
        zstd_level: 3,
    };
    p.config.save(&proj.join(Project::CONFIG)).unwrap();
    Project::open(&proj).unwrap()
}

/// Deterministic, poorly compressible bytes.
pub fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed ^ 0x9E37_79B9_7F4A_7C15;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x & 0xff) as u8
        })
        .collect()
}

pub fn write(dir: &Path, rel: &str, data: &[u8]) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, data).unwrap();
}

pub fn add_item(p: &Project, id: &str, kind: &str, access: Option<&str>) {
    add::run(
        p,
        &add::AddOptions {
            item: ItemId::new(id),
            kind: Some(kind.into()),
            name: Some(format!("Name {id}")),
            summary: None,
            description: None,
            icon: None,
            access: access.map(Into::into),
            publisher: None,
            developer: None,
            categories: vec!["tools".into()],
            tags: vec![],
            external_purchase_url: access.map(|_| "https://shop.example/buy".into()),
            age_ratings: None,
            rating_badges: vec![],
            rating_badge_alts: vec![],
            markets: None,
            media: None,
            age_ratings_value: None,
            price_gross: None,
            offers: None,
            relations: Default::default(),
        },
    )
    .unwrap();
}

pub fn release_opts(
    id: &str,
    version: &str,
    os: &str,
    arch: &str,
    build: &Path,
) -> release::ReleaseOptions {
    release::ReleaseOptions {
        item: ItemId::new(id),
        channel: "stable".into(),
        version: version.into(),
        os: os.into(),
        arch: arch.into(),
        min_os: None,
        build_dir: build.to_path_buf(),
        changelog: None,
        changelog_category: None,
        update_policy: None,
        protected: false,
        rollout: None,
        launch: None,
        launch_args: vec![],
        shortcut: false,
        publisher_keys: vec![],
        components: None,
    }
}

pub fn publish(p: &Project, out: &Path) -> PublishReport {
    publish::run(
        p,
        out,
        PublishOptions {
            prune: false,
            force_snapshot: false,
            look: true,
        },
        &mut pw(),
    )
    .unwrap()
}

fn payload<T: serde::de::DeserializeOwned>(b: &[u8]) -> T {
    serde_json::from_slice(&Envelope::from_slice(b).unwrap().payload_bytes().unwrap()).unwrap()
}

/// Simulated client: only fsip-trust and fsip-delivery, fixed order (spec §4).
pub struct Client<C: Clock> {
    pub fetcher: DirFetcher,
    pub loc: ServerLocations,
    pub v: ServerVerifier<C>,
    pub files: FileMap,
    pub snapshot_version: Option<u64>,
    pub root_version: u64,
}

impl<C: Clock> Client<C> {
    /// First contact with a known server ID (independent source).
    pub async fn connect(out: &Path, server_id: ServerId, clock: C) -> Self {
        let fetcher = DirFetcher::new(ORIGIN, out);
        let base = ServerLocations::new(ORIGIN, &Default::default());
        let mb = fetcher
            .fetch(&base.server_manifest(), DEFAULT_METADATA_LIMIT)
            .await
            .unwrap();
        let m: ServerManifest = payload(&mb);
        let loc = ServerLocations::new(ORIGIN, &m.endpoints_or_default());
        let root1 = fetcher
            .fetch(&loc.root(1), DEFAULT_METADATA_LIMIT)
            .await
            .unwrap();
        let root = TrustedRoot::bootstrap(&root1, &server_id).unwrap();
        let mut c = Self {
            fetcher,
            loc,
            v: ServerVerifier::new(root, ServerTrustState::default(), clock),
            files: FileMap::new(),
            snapshot_version: None,
            root_version: 1,
        };
        c.update_roots().await;
        c.v.verify_server_manifest(&mb, "store.example", None)
            .unwrap();
        c
    }

    pub async fn update_roots(&mut self) {
        while let Ok(next) = self
            .fetcher
            .fetch(
                &self.loc.root(self.root_version + 1),
                DEFAULT_METADATA_LIMIT,
            )
            .await
        {
            self.v.update_root(&next).unwrap();
            self.root_version += 1;
        }
    }

    /// Timestamp → snapshot → file list (via deltas, otherwise the tree).
    pub async fn refresh(&mut self) -> Result<SyncOutcome, String> {
        self.update_roots().await;
        let tsb = self
            .fetcher
            .fetch(&self.loc.timestamp(), DEFAULT_METADATA_LIMIT)
            .await
            .map_err(|e| e.to_string())?;
        let ts: Timestamp = self
            .v
            .verify_timestamp(&tsb)
            .map_err(|e| e.to_string())?
            .timestamp;
        let sb = self
            .fetcher
            .fetch(
                &self.loc.content(dirs::SNAPSHOT, &ts.snapshot.hash),
                DEFAULT_METADATA_LIMIT,
            )
            .await
            .map_err(|e| e.to_string())?;
        let snap: Snapshot = self
            .v
            .verify_snapshot(&sb, &ts)
            .map_err(|e| e.to_string())?;
        let outcome = match self.snapshot_version {
            None => SyncOutcome::NeedsTreeWalk,
            Some(old) => sync_via_deltas(&self.fetcher, &self.loc, &mut self.files, old, &snap)
                .await
                .map_err(|e| e.to_string())?,
        };
        if outcome == SyncOutcome::NeedsTreeWalk {
            self.files = collect_all(&self.fetcher, &self.loc, &snap)
                .await
                .map_err(|e| e.to_string())?;
        }
        // Cross-check: delta result = complete tree.
        assert_eq!(
            self.files,
            collect_all(&self.fetcher, &self.loc, &snap).await.unwrap()
        );
        // Targeted descent finds the same as the list.
        if let Some((name, r)) = self.files.iter().next() {
            assert_eq!(
                lookup(&self.fetcher, &self.loc, &snap, name).await.unwrap(),
                Some(*r)
            );
        }
        self.snapshot_version = Some(snap.version);
        Ok(outcome)
    }

    pub async fn target<T: serde::de::DeserializeOwned>(
        &mut self,
        name: &str,
        kind: PayloadKind,
        dir: &str,
    ) -> Result<T, String> {
        let fref = *self.files.get(name).ok_or("missing in snapshot")?;
        let b = self
            .fetcher
            .fetch(&self.loc.content(dir, &fref.hash), DEFAULT_METADATA_LIMIT)
            .await
            .map_err(|e| e.to_string())?;
        self.v
            .verify_target(name, &b, kind, &fref)
            .map_err(|e| e.to_string())
    }

    pub async fn releases(&mut self, id: &str) -> ReleaseList {
        self.target(
            &format!("releases/{id}"),
            PayloadKind::Releases,
            dirs::RELEASES,
        )
        .await
        .unwrap()
    }

    /// Newest release in channel stable for os/arch: verified manifest head.
    pub async fn manifest(&mut self, id: &str, os: Os, arch: Arch) -> ReleaseManifest {
        let list = self.releases(id).await;
        let r = list.latest_for("stable", 0).expect("Release").clone();
        let t = r.target_for(&os, &arch).expect("target").clone();
        let b = self
            .fetcher
            .fetch(
                &self.loc.content(dirs::MANIFESTS, &t.manifest),
                DEFAULT_METADATA_LIMIT,
            )
            .await
            .unwrap();
        let binding = ReleaseBinding {
            item: list.item.clone(),
            seq: r.seq,
            os: t.os.clone(),
            arch: t.arch.clone(),
            manifest_hash: t.manifest,
        };
        self.v
            .verify_release_manifest(&b, &binding, "stable")
            .unwrap()
            .manifest
    }

    pub async fn plan(&self, head: &ReleaseManifest) -> InstallPlan {
        let parts = load_parts(&self.fetcher, &self.loc, head).await.unwrap();
        InstallPlan::from_parts(head, &parts).unwrap()
    }

    /// Installs (or updates) to `install`; unchanged files are taken from
    /// the existing installation. Returns the number of fetches.
    pub async fn install(
        &self,
        head: &ReleaseManifest,
        install: &Path,
        keys: &ContentKeyring,
        previous: Option<&InstallPlan>,
    ) -> Result<usize, fsip_delivery::DeliveryError> {
        let plan = self.plan(head).await;
        let staging = Staging::new(install);
        staging.prepare()?;
        if let Some(prev) = previous {
            for f in &plan.files {
                if prev
                    .files
                    .iter()
                    .any(|o| o.path == f.path && o.chunks == f.chunks)
                {
                    staging.reuse_from_install(&f.path)?;
                }
            }
        }
        let before = self.fetcher.request_count();
        let src = ChunkSource::new(&self.fetcher, &self.loc, keys, &head.item);
        assemble_release(&src, &staging, &plan).await?;
        staging.commit()?;
        Ok(self.fetcher.request_count() - before)
    }
}

/// All files of a folder (relative path → content).
pub fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, d: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

pub fn out_dir(base: &Path) -> PathBuf {
    base.join("out")
}
