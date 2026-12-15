//! Test helpers (feature `testkit`): a signed store as a folder, as a
//! packing tool would create it, plus a core service with test runners.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fsip_delivery::chunk::EncryptWith;
use fsip_delivery::license::{derive_license_kek, wrap_content_key_random};
use fsip_delivery::{ContentKey, build_tree, encode_chunk};
use fsip_install::command::RecordingRunner;
use fsip_install::dirs::UserDirs;
use fsip_install::helper::{HelperConfig, InProcessHelper};
use fsip_install::linux::LinuxPlatform;
use fsip_protocol::manifest::file_bucket;
use fsip_protocol::snapshot::DeltaRef;
use fsip_protocol::{
    ChunkEncoding, FileMap, FileRef, ItemId, KnownEntry, ManifestEntry, ManifestPart, OpenTagged,
    PartRef, PayloadKind, ReleaseManifest, Sha256Hash, Snapshot, SnapshotDelta,
};
use fsip_trust::testkit::{DELEGATED_ITEM, NOW_UNIX, TestServer, at};
use serde_json::{Value, json};

use crate::clock::CoreClock;
use crate::core::{ClientConfig, ClientCore, OsBackends};
use crate::db::Db;
use crate::install::SaveDirs;
use crate::net::Transport;
use crate::net::dir::DirTransport;
use crate::platform::HostPlatform;

/// An item in the test store.
#[derive(Debug, Clone, Default)]
pub struct ItemSpec {
    /// Catalog entry (short form).
    pub entry: Value,
    /// Extra fields of the product page.
    pub page: Value,
    /// Releases.
    pub releases: Vec<Value>,
    /// Revoked `seq`.
    pub revoked: Vec<u64>,
}

/// Signed store in a folder (`<root>/<host>/…`).
#[derive(Debug)]
pub struct TestStore {
    /// Keys and root.
    pub server: TestServer,
    /// Root of the [`DirTransport`].
    pub root: PathBuf,
    /// Hostname.
    pub host: String,
    /// `fanout` of the snapshot (`[]` = flat).
    pub fanout: Vec<u32>,
    /// `endpoints.chunks` (missing = default).
    pub chunks_endpoint: Option<String>,
    /// Items.
    pub items: BTreeMap<String, ItemSpec>,
    /// Layout.
    pub layout: Option<Value>,
    /// Design (`look/v1`); files with [`TestStore::write`] under `fsip/pub/assets/`.
    pub look: Option<Value>,
    /// Extra head fields of the catalog (facets, categories).
    pub catalog_head: Value,
    /// Translations per language.
    pub strings: BTreeMap<String, BTreeMap<String, String>>,
    /// Extra fields of the server manifest.
    pub manifest_extra: Value,
    /// Validity of the timestamp (seconds from test time).
    pub timestamp_validity: i64,
    /// Further `targets` files (logical name → kind, content), e.g. news.
    pub extra: BTreeMap<String, (PayloadKind, Value)>,
    counter: u64,
    files: FileMap,
    last_snapshot: Option<u64>,
    snapshots: BTreeMap<u64, FileMap>,
}

fn obj_merge(a: &mut Value, b: &Value) {
    if let (Some(a), Some(b)) = (a.as_object_mut(), b.as_object()) {
        for (k, v) in b {
            a.insert(k.clone(), v.clone());
        }
    }
}

impl TestStore {
    /// New store under `root/host`.
    pub fn new(root: &Path, host: &str) -> Self {
        let mut s = Self {
            server: TestServer::new(),
            root: root.to_owned(),
            host: host.to_owned(),
            fanout: vec![],
            chunks_endpoint: None,
            items: BTreeMap::new(),
            layout: None,
            look: None,
            catalog_head: json!({}),
            strings: BTreeMap::new(),
            manifest_extra: json!({}),
            timestamp_validity: 86_400,
            extra: BTreeMap::new(),
            counter: 0,
            files: FileMap::new(),
            last_snapshot: None,
            snapshots: BTreeMap::new(),
        };
        if host != "store.example" {
            let root = fsip_trust::testkit::build_root(&s.server.keys, 1, &[host]);
            s.server.root1 = TestServer::sign_root_with(
                &root,
                &[&s.server.keys.root[0], &s.server.keys.root[1]],
            );
            s.server.server_id = fsip_trust::sign::server_id_of_root1(&s.server.root1);
        }
        let r1 = s.server.root1.file.clone();
        s.write("fsip/pub/root/1.json", &r1);
        s
    }

    /// Folder of the host.
    pub fn host_dir(&self) -> PathBuf {
        self.root.join(&self.host)
    }

    /// Writes a file relative to the host.
    pub fn write(&self, rel: &str, bytes: &[u8]) {
        let p = self.host_dir().join(rel);
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, bytes);
    }

    /// Creates an item.
    pub fn add_item(&mut self, id: &str, name: &str, platforms: &[(&str, &str)], page: Value) {
        let platforms: Vec<Value> = platforms
            .iter()
            .map(|(os, arch)| json!({"os": os, "arch": arch}))
            .collect();
        let mut entry = json!({
            "id": id, "kind": "app", "name": {"de": name, "en": name},
            "summary": {"de": format!("{name} – Kurzbeschreibung")},
            "icon": Sha256Hash::of(id.as_bytes()).to_string(),
            "access": "free", "platforms": platforms
        });
        if let Some(extra) = page.get("entry") {
            obj_merge(&mut entry, extra);
        }
        self.items.insert(
            id.to_owned(),
            ItemSpec {
                entry,
                page,
                releases: vec![],
                revoked: vec![],
            },
        );
    }

    /// Builds a release (chunks, parts, signed head) for linux/x64. The first
    /// file is the launch entry and the only executable one.
    #[allow(clippy::too_many_arguments)]
    pub fn add_release(
        &mut self,
        id: &str,
        seq: u64,
        version: &str,
        files: &[(&str, &[u8])],
        steps: Value,
        update_policy: Option<Value>,
        license: Option<&str>,
    ) {
        let files: Vec<(&str, &[u8], Option<&str>)> =
            files.iter().map(|(p, d)| (*p, *d, None)).collect();
        self.build_release(
            id,
            seq,
            version,
            &files,
            steps,
            update_policy,
            license,
            &Value::Null,
        );
    }

    /// Like [`Self::add_release`], with a component per file and further fields in the head
    /// (`components`, `component_groups`, `launch`, `target_dir` …; spec §7 "Components").
    pub fn add_release_ext(
        &mut self,
        id: &str,
        seq: u64,
        version: &str,
        files: &[(&str, &[u8], Option<&str>)],
        steps: Value,
        head_extra: Value,
    ) {
        self.build_release(id, seq, version, files, steps, None, None, &head_extra);
    }

    #[allow(clippy::too_many_arguments)]
    fn build_release(
        &mut self,
        id: &str,
        seq: u64,
        version: &str,
        files: &[(&str, &[u8], Option<&str>)],
        steps: Value,
        update_policy: Option<Value>,
        license: Option<&str>,
        head_extra: &Value,
    ) {
        let key = ContentKey::from_bytes([seq as u8; 32]);
        let key_id = format!("k{seq}");
        let item_id = ItemId::new(id);
        let mut buckets: BTreeMap<u8, Vec<ManifestEntry>> = BTreeMap::new();
        let mut size = 0;
        for (i, (path, data, component)) in files.iter().enumerate() {
            let mut chunks = Vec::new();
            for piece in data.chunks(64) {
                let (enc, with) = if license.is_some() {
                    (
                        ChunkEncoding::ZstdAes256Gcm,
                        Some(EncryptWith {
                            item: &item_id,
                            key_id: &key_id,
                            key: &key,
                        }),
                    )
                } else {
                    (ChunkEncoding::Zstd, None)
                };
                let Ok((c, stored)) = encode_chunk(piece, enc, with, 3) else {
                    continue;
                };
                self.write(&format!("fsip/chunks/{}", c.hash.to_hex()), &stored);
                chunks.push(c);
            }
            size += data.len() as u64;
            buckets
                .entry(file_bucket(path))
                .or_default()
                .push(OpenTagged::Known(KnownEntry::File {
                    path: (*path).into(),
                    size: data.len() as u64,
                    // Only the first file (launch entry) is executable.
                    exec: Some(i == 0),
                    chunks,
                    component: component.map(str::to_owned),
                }));
        }
        let mut refs = Vec::new();
        for (bucket, files) in buckets {
            let bytes = serde_json::to_vec(&ManifestPart { files }).unwrap_or_default();
            let h = Sha256Hash::of(&bytes);
            self.write(&format!("fsip/pub/manifests/{}.json", h.to_hex()), &bytes);
            refs.push(PartRef { hash: h, bucket });
        }
        let exec = files.first().map(|f| f.0).unwrap_or("bin/app");
        let mut head = json!({
            "item": id, "seq": seq, "target": {"os": "linux", "arch": "x64"},
            "size": size, "parts": refs,
            "launch": [{"id": "default", "exec": exec}],
            "save_paths": [{"base": "user_data", "path": format!("TestSaves/{id}")}],
            "install_steps": steps
        });
        obj_merge(&mut head, head_extra);
        if let Some(lic) = license {
            let item = ItemId::new(id);
            if let Ok(kek) = derive_license_kek(lic, &self.server.server_id, &item) {
                if let Ok(w) = wrap_content_key_random(&kek, &key_id, &key) {
                    head["license_wrapped_keys"] = json!([w]);
                }
            }
        }
        let Ok(m) = serde_json::from_value::<ReleaseManifest>(head) else {
            return;
        };
        let signed = self.server.manifest(&m, id == DELEGATED_ITEM);
        self.write(
            &format!("fsip/pub/manifests/{}.json", signed.file_hash().to_hex()),
            &signed.file,
        );
        let mut rel = json!({
            "seq": seq, "version": version, "channel": "stable",
            "released_at": at(0).to_string(),
            "targets": [{"os": "linux", "arch": "x64", "manifest": signed.file_hash().to_string()}],
            "changelog": [{"category": "features", "blocks": [{"type": "paragraph", "text": {"de": format!("Version {version}")}}]}]
        });
        if let Some(p) = update_policy {
            rel["update_policy"] = p;
        }
        if let Some(spec) = self.items.get_mut(id) {
            spec.releases.push(rel);
        }
    }

    fn target(&mut self, name: &str, kind: PayloadKind, value: &Value) {
        let signed = self.server.target(kind, value);
        let hash = signed.file_hash();
        let dir = crate::sync::dir_and_kind(name).map(|d| d.0).unwrap_or("x");
        self.write(
            &format!("fsip/pub/{dir}/{}.json", hash.to_hex()),
            &signed.file,
        );
        let version = match self.files.get(name) {
            Some(old) if old.hash == hash => old.version,
            _ => self.counter,
        };
        self.files
            .insert(name.to_owned(), FileRef { hash, version });
    }

    /// Rewrite the server manifest.
    pub fn write_server_manifest(&self) {
        let mut m = json!({
            "fsip": ["2027-01"], "version": self.counter.max(1),
            "server": {"name": {"de": "Test-Store", "en": "Test Store"}, "publisher": "Test GmbH"},
            "id": self.server.server_id.to_string(),
            "profiles": {"core": 1}, "requires": ["core@1"],
            "access": "public",
            "legal": {"operator": {"name": "Test GmbH", "address": "Weg 1, 12345 Ort, DE", "email": "a@b.example"},
                      "country": "DE",
                      "contact_points": [{"for": "users", "email": "support@b.example"}]}
        });
        if let Some(c) = &self.chunks_endpoint {
            m["endpoints"] = json!({"pub": "/fsip/pub", "me": "/fsip/me", "chunks": c});
        }
        obj_merge(&mut m, &self.manifest_extra);
        let signed = self.server.target(PayloadKind::Server, &m);
        self.write(".well-known/fsip.json", &signed.file);
    }

    /// Publishes: catalog, product pages, release lists, layout, translations,
    /// snapshot (flat or tree with delta) and timestamp.
    pub fn publish(&mut self) {
        self.counter += 1;
        self.write_server_manifest();
        let entries: Vec<Value> = self.items.values().map(|i| i.entry.clone()).collect();
        let mut head = json!({"part": 0, "version": self.counter, "entries": entries, "parts": 0});
        obj_merge(&mut head, &self.catalog_head.clone());
        self.target("catalog/0", PayloadKind::Catalog, &head);
        let items: Vec<(String, ItemSpec)> = self.items.clone().into_iter().collect();
        let names: Vec<String> = items.iter().map(|(id, _)| id.clone()).collect();
        for (id, spec) in items {
            let mut page = spec.entry.clone();
            obj_merge(
                &mut page,
                &json!({"version": self.counter, "publisher": "Test GmbH", "developer": "Test",
                        "description": [{"type": "heading", "text": {"de": "Über"}},
                                        {"type": "paragraph", "text": {"de": "<b>kein HTML</b>"}},
                                        {"type": "x-unbekannt"}]}),
            );
            let mut extra = spec.page.clone();
            if let Some(o) = extra.as_object_mut() {
                o.remove("entry");
            }
            obj_merge(&mut page, &extra);
            self.target(&format!("items/{id}"), PayloadKind::Item, &page);
            if !spec.releases.is_empty() {
                let list = json!({"item": id, "version": self.counter, "default_channel": "stable",
                                  "releases": spec.releases, "revoked": spec.revoked});
                self.target(&format!("releases/{id}"), PayloadKind::Releases, &list);
            }
        }
        // Removed items disappear from the snapshot.
        self.files.retain(|k, _| {
            !(k.starts_with("items/") || k.starts_with("releases/"))
                || names.iter().any(|n| k.ends_with(&format!("/{n}")))
        });
        if let Some(l) = self.layout.clone() {
            self.target("layout", PayloadKind::Layout, &l);
        }
        match self.look.clone() {
            Some(l) => self.target("look/v1", PayloadKind::Look, &l),
            None => drop(self.files.remove("look/v1")),
        }
        for (name, (kind, v)) in self.extra.clone() {
            self.target(&name, kind, &v);
        }
        for (lang, table) in self.strings.clone() {
            self.target(
                &format!("strings/{lang}"),
                PayloadKind::Strings,
                &json!({"version": self.counter, "language": lang, "strings": table}),
            );
        }
        self.write_snapshot_and_timestamp(self.timestamp_validity);
    }

    fn write_snapshot_and_timestamp(&mut self, ts_validity: i64) {
        let version = self.counter;
        let mut snap = Snapshot {
            version,
            expires: at(7 * 86_400),
            fanout: self.fanout.clone(),
            nodes: None,
            files: None,
            deltas: Vec::new(),
            realm: None,
            space: None,
            sealed: None,
        };
        if self.fanout.is_empty() {
            snap.files = Some(self.files.clone());
        } else if let Ok(tree) = build_tree(&self.files, &self.fanout) {
            for (h, b) in &tree.blobs {
                self.write(&format!("fsip/pub/snapshot-node/{}.json", h.to_hex()), b);
            }
            snap.nodes = Some(tree.nodes);
            if let Some(prev) = self.last_snapshot {
                let delta = SnapshotDelta {
                    from: prev,
                    to: version,
                    files: self.delta_since(prev),
                };
                let bytes = serde_json::to_vec(&delta).unwrap_or_default();
                let h = Sha256Hash::of(&bytes);
                self.write(
                    &format!("fsip/pub/snapshot-delta/{}.json", h.to_hex()),
                    &bytes,
                );
                snap.deltas = vec![DeltaRef {
                    from: prev,
                    to: version,
                    hash: h,
                }];
            }
        }
        self.snapshots.insert(version, self.files.clone());
        let signed = self.server.snapshot(&snap);
        self.write(
            &format!("fsip/pub/snapshot/{}.json", signed.file_hash().to_hex()),
            &signed.file,
        );
        let ts = self.server.timestamp(
            version,
            FileRef {
                hash: signed.file_hash(),
                version,
            },
            ts_validity,
        );
        self.write("fsip/pub/timestamp.json", &ts.file);
        self.last_snapshot = Some(version);
    }

    fn delta_since(&self, prev: u64) -> BTreeMap<String, Option<FileRef>> {
        let old = self.snapshots.get(&prev).cloned().unwrap_or_default();
        let mut out = BTreeMap::new();
        for (k, v) in &self.files {
            if old.get(k) != Some(v) {
                out.insert(k.clone(), Some(*v));
            }
        }
        for k in old.keys() {
            if !self.files.contains_key(k) {
                out.insert(k.clone(), None);
            }
        }
        out
    }

    /// Current `timestamp.json` file.
    pub fn timestamp_file(&self) -> Vec<u8> {
        std::fs::read(self.host_dir().join("fsip/pub/timestamp.json")).unwrap_or_default()
    }
}

/// Core service for tests: folder transport, in-memory key store, Linux runner
/// with recorded program calls, helpers in the same process, clock = test time.
pub fn test_core(
    base: &Path,
    store_root: &Path,
    policy: fsip_policy::Policy,
) -> crate::Result<(ClientCore<DirTransport>, Arc<RecordingRunner>)> {
    test_core_with(
        base,
        DirTransport::new(store_root),
        policy,
        CoreClock::manual(NOW_UNIX),
        Box::new(fsip_auth::browser::CapturingBrowser::default()),
    )
}

/// Like [`test_core`], but with any transport (e.g. HTTP against a local
/// server), its own clock and its own "browser" for sign-in.
pub fn test_core_with<T: Transport>(
    base: &Path,
    transport: T,
    policy: fsip_policy::Policy,
    clock: CoreClock,
    browser: Box<dyn fsip_auth::browser::BrowserOpener>,
) -> crate::Result<(ClientCore<T>, Arc<RecordingRunner>)> {
    test_core_with_secrets(
        base,
        transport,
        policy,
        clock,
        browser,
        Box::new(fsip_auth::MemoryStore::simulating_os_store()),
    )
}

/// Like [`test_core_with`], with its own key store (e.g. without persistent
/// storage, like Linux without Secret Service).
pub fn test_core_with_secrets<T: Transport>(
    base: &Path,
    transport: T,
    policy: fsip_policy::Policy,
    clock: CoreClock,
    browser: Box<dyn fsip_auth::browser::BrowserOpener>,
    secrets: Box<dyn fsip_auth::SecretStore>,
) -> crate::Result<(ClientCore<T>, Arc<RecordingRunner>)> {
    let home = base.join("home");
    let runner = Arc::new(RecordingRunner::default());
    let dirs = UserDirs::under_home(home.clone(), None, None);
    let cfg = ClientConfig {
        data_dir: base.join("data"),
        install_root: base.join("apps"),
        languages: vec!["de-DE".into(), "de".into()],
        country: "DE".into(),
        client_name: "fsip-client-test/0".into(),
        host: HostPlatform {
            os: fsip_protocol::Os::Linux,
            arch: fsip_protocol::Arch::X64,
        },
        save_dirs: SaveDirs {
            user_data: home.join(".local/share"),
            user_config: home.join(".config"),
            user_documents: home.join("Documents"),
        },
    };
    let os = OsBackends {
        secrets,
        platform: Box::new(LinuxPlatform::new(dirs.clone(), runner.clone())),
        admin: Box::new(InProcessHelper {
            platform: LinuxPlatform::new(dirs, runner.clone()).with_system_root(base.join("sys")),
            config: HelperConfig::default(),
        }),
        browser,
        files: Box::new(crate::files::CapturingFiles::default()),
    };
    let db = Db::open(&base.join("data/client.db"))?;
    Ok((
        ClientCore::new(cfg, db, policy, transport, clock, os),
        runner,
    ))
}
