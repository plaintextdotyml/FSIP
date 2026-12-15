//! Create a project (like `fsip init`), open it, overview, legal notice, store settings
//! and backup of the root keys.

use std::path::{Path, PathBuf};

use fsip_cli::commands::init;
use fsip_cli::config::{LOOK_FILTERS, LOOK_SECTIONS_ALL, OnlineSigner};
use fsip_cli::keystore::{KdfParams, KeyFile, Passphrases};
use fsip_cli::project::Project;
use fsip_protocol::Legal;
use fsip_protocol::server_manifest::{ContactPoint, Operator};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{Result, StudioError, invalid};
use crate::paths::IoContext as _;
use crate::{Open, ProjectMeta, Studio};

/// Legal notice (block `legal`, spec §10) as a form.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LegalForm {
    /// Commercial or business-like.
    pub business: bool,
    /// Name (person or company).
    pub name: String,
    /// Legal form.
    pub form: String,
    /// Address.
    pub address: String,
    /// E-Mail.
    pub email: String,
    /// Phone.
    pub phone: String,
    /// Register entry.
    pub register: String,
    /// VAT ID.
    pub vat_id: String,
    /// Country of establishment (ISO 3166-1).
    pub country: String,
    /// Contact for users (email).
    pub support_email: String,
    /// Terms of use.
    pub terms_url: String,
    /// Privacy.
    pub privacy_url: String,
}

fn opt(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

impl LegalForm {
    /// Als Block `legal`.
    pub fn to_legal(&self) -> Result<Legal> {
        self.to_legal_over(&Legal::default())
    }

    /// As block `legal` over an existing one: replace the form's fields; all
    /// others (country profiles, links, tax numbers from "Markets & legal") stay.
    pub fn to_legal_over(&self, base: &Legal) -> Result<Legal> {
        for (u, what) in [
            (&self.terms_url, "terms_url"),
            (&self.privacy_url, "privacy_url"),
        ] {
            if !u.trim().is_empty() && !u.trim().starts_with("https://") {
                return Err(invalid(format!("{what} must start with https://")).with("field", what));
            }
        }
        for (e, what) in [
            (&self.email, "email"),
            (&self.support_email, "support_email"),
        ] {
            if !e.trim().is_empty() && !e.contains('@') {
                return Err(invalid(format!("{what} is not an email address")).with("field", what));
            }
        }
        let country = opt(&self.country).map(|c| c.to_ascii_uppercase());
        if country
            .as_deref()
            .is_some_and(|c| !fsip_protocol::markets::is_country(c))
        {
            return Err(invalid("country: two letters, e.g. DE").with("field", "country"));
        }
        let prev_op = base.operator.clone().unwrap_or_default();
        let mut contacts: Vec<ContactPoint> = base
            .contact_points
            .iter()
            .flatten()
            .filter(|c| c.audience.as_deref() != Some("users"))
            .cloned()
            .collect();
        if let Some(e) = opt(&self.support_email) {
            contacts.push(ContactPoint {
                audience: Some("users".into()),
                email: Some(e),
                url: None,
                phone: None,
                languages: None,
            });
        }
        Ok(Legal {
            operator: opt(&self.name).map(|name| Operator {
                name,
                form: opt(&self.form),
                address: opt(&self.address),
                email: opt(&self.email),
                phone: opt(&self.phone),
                register: opt(&self.register),
                vat_id: opt(&self.vat_id),
                ..prev_op
            }),
            country,
            contact_points: (!contacts.is_empty()).then_some(contacts),
            terms_url: opt(&self.terms_url),
            privacy_url: opt(&self.privacy_url),
            ..base.clone()
        })
    }

    /// Aus Block `legal`.
    pub fn from_legal(l: &Legal, business: bool) -> Self {
        let o = l.operator.clone().unwrap_or_default();
        Self {
            business,
            name: o.name,
            form: o.form.unwrap_or_default(),
            address: o.address.unwrap_or_default(),
            email: o.email.unwrap_or_default(),
            phone: o.phone.unwrap_or_default(),
            register: o.register.unwrap_or_default(),
            vat_id: o.vat_id.unwrap_or_default(),
            country: l.country.clone().unwrap_or_default(),
            support_email: l
                .contact_points
                .iter()
                .flatten()
                .find(|c| c.audience.as_deref() == Some("users"))
                .and_then(|c| c.email.clone())
                .unwrap_or_default(),
            terms_url: l.terms_url.clone().unwrap_or_default(),
            privacy_url: l.privacy_url.clone().unwrap_or_default(),
        }
    }

    /// Required details (profile DE: name, address, email) complete?
    pub fn complete(&self) -> bool {
        !self.name.trim().is_empty()
            && !self.address.trim().is_empty()
            && !self.email.trim().is_empty()
    }
}

/// New store.
#[derive(Debug, Clone, Deserialize)]
pub struct CreateRequest {
    /// Project folder (created).
    pub dir: String,
    /// Store name.
    pub name: String,
    /// Domain (e.g. `store.example.de`, with port for tests).
    pub origin: String,
    /// Publisher.
    #[serde(default)]
    pub publisher: String,
    /// Number of root keys (1–9).
    pub root_keys: usize,
    /// Threshold.
    pub root_threshold: u32,
    /// Passphrase for all key files (at least 12 characters).
    pub passphrase: String,
    /// Remember in the keychain.
    #[serde(default)]
    pub remember: bool,
    /// Impressum.
    #[serde(default)]
    pub legal: LegalForm,
    /// Faster key derivation (tests only).
    #[serde(default)]
    pub fast_kdf: bool,
}

/// Overview for the UI.
#[derive(Debug, Clone, Serialize)]
pub struct ProjectSummary {
    /// Folder.
    pub dir: String,
    /// Name.
    pub name: String,
    /// Server-ID.
    pub server_id: String,
    /// Domains.
    pub origins: Vec<String>,
    /// Publisher.
    pub publisher: String,
    /// Number of content items.
    pub items: usize,
    /// Root version.
    pub root_version: u64,
    /// Root expiry.
    pub root_expires: String,
    /// Root keys on this computer.
    pub root_keys_local: usize,
    /// Root keys in total.
    pub root_keys_total: usize,
    /// Root threshold.
    pub root_threshold: u32,
    /// The server signs the timestamp.
    pub timestamp_by_server: bool,
    /// Paired server.
    pub server: Option<crate::ServerLink>,
    /// Legal notice complete.
    pub legal_complete: bool,
    /// Commercial.
    pub business: bool,
    /// Accent color.
    pub accent: Option<String>,
    /// Last published (snapshot version, 0 = never).
    pub published_snapshot: u64,
}

fn check_passphrase(p: &str) -> Result<()> {
    if p.chars().count() < 12 {
        return Err(StudioError::new(
            "passphrase",
            "passphrase too short (at least 12 characters)",
        )
        .with("min", "12"));
    }
    Ok(())
}

/// Checks the passphrase against the `targets` key file.
pub fn verify_passphrase(p: &Project, pass: &str) -> Result<()> {
    let f: KeyFile = fsip_cli::fsutil::read_json(&p.key_path("targets"))?;
    f.open(pass)
        .map_err(|_| StudioError::new("passphrase", "wrong passphrase"))?;
    Ok(())
}

/// Reads the project's legal notice.
pub fn legal_of(p: &Project) -> Legal {
    fsip_cli::fsutil::read_json_opt(&p.legal_path())
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// Overview of an open project.
pub fn summary(o: &Open) -> Result<ProjectSummary> {
    let p = &o.p;
    let (n, _, root) = p.latest_root()?;
    let local = (1..=64).filter(|i| p.root_key_path(*i).exists()).count();
    let state = fsip_cli::publish::load_state(p)?;
    Ok(ProjectSummary {
        dir: p.dir.display().to_string(),
        name: p
            .config
            .server
            .name
            .resolve(&["en", "de"])
            .unwrap_or_default()
            .to_owned(),
        server_id: p.server_id()?.to_string(),
        origins: root.origins.clone(),
        publisher: p.config.server.publisher.clone().unwrap_or_default(),
        items: p.item_ids()?.len(),
        root_version: n,
        root_expires: root.expires.to_string(),
        root_keys_local: local,
        root_keys_total: root.roles.root.keyids.len(),
        root_threshold: root.roles.root.threshold,
        timestamp_by_server: p.config.online.timestamp == OnlineSigner::Server,
        server: o.meta.server.clone(),
        legal_complete: LegalForm::from_legal(&legal_of(p), o.meta.business).complete(),
        business: o.meta.business,
        accent: p.config.look.accent.clone(),
        published_snapshot: state.snapshot.map_or(0, |s| s.root.version),
    })
}

impl Studio {
    /// Creates a new store (like `fsip init`) and opens it.
    pub async fn create(&self, req: CreateRequest) -> Result<ProjectSummary> {
        check_passphrase(&req.passphrase)?;
        if req.name.trim().is_empty() {
            return Err(invalid("name missing").with("field", "name"));
        }
        if !(1..=9).contains(&req.root_keys)
            || req.root_threshold == 0
            || req.root_threshold as usize > req.root_keys
        {
            return Err(invalid("root keys: 1–9, threshold 1..keys").with("field", "root_keys"));
        }
        let legal = req.legal.to_legal()?;
        if req.dir.trim().is_empty() {
            return Err(invalid("folder missing").with("field", "dir"));
        }
        let dir = crate::paths::expand(&req.dir, crate::paths::home().as_deref());
        if dir.join(Project::CONFIG).exists() {
            return Err(
                StudioError::new("exists", "this folder already holds a store")
                    .with("path", dir.display().to_string()),
            );
        }
        let opts = init::InitOptions {
            name: req.name.trim().to_owned(),
            origins: vec![req.origin.trim().to_owned()],
            publisher: opt(&req.publisher),
            homepage: None,
            root_keys: req.root_keys,
            root_threshold: req.root_threshold,
            kdf: if req.fast_kdf {
                KdfParams::TESTING
            } else {
                KdfParams::default()
            },
            fanout: vec![16],
        };
        let pass = Zeroizing::new(req.passphrase.clone());
        let d2 = dir.clone();
        let p2 = pass.clone();
        tokio::task::spawn_blocking(move || init::run(&d2, &opts, &mut Passphrases::fixed(&p2)))
            .await
            .map_err(|e| StudioError::new("io", e.to_string()))??;
        let p = Project::open(&dir)?;
        // High-risk and embargoed countries excluded in new stores (spec §4.7.3).
        let mut legal = legal;
        legal.markets_exclude = Some(
            fsip_protocol::markets::HIGH_RISK
                .iter()
                .map(|c| (*c).to_owned())
                .collect(),
        );
        fsip_cli::fsutil::write_json_pretty(&p.legal_path(), &legal)?;
        let meta = ProjectMeta {
            business: req.legal.business,
            ..ProjectMeta::default()
        };
        let o = Open {
            p,
            pass,
            meta,
            client: None,
        };
        o.save_meta()?;
        let sid = o.p.server_id()?.to_string();
        if req.remember {
            self.store_passphrase(&sid, Some(&req.passphrase))?;
        }
        let s = summary(&o)?;
        self.set_open(o).await;
        Ok(s)
    }

    /// Opens an existing project (also one from `fsip init`). Without a passphrase
    /// the keychain is asked.
    pub async fn open(
        &self,
        dir: &str,
        passphrase: Option<String>,
        remember: bool,
    ) -> Result<ProjectSummary> {
        let dir = crate::paths::expand(dir, crate::paths::home().as_deref());
        let p = Project::open(&dir)?;
        let sid = p.server_id()?.to_string();
        let typed = passphrase.filter(|s| !s.is_empty());
        let from_keychain = typed.is_none();
        let pass = match typed {
            Some(s) => Zeroizing::new(s),
            None => self.stored_passphrase(&sid).ok_or_else(|| {
                StudioError::new("locked", "passphrase needed").with("stored", "none")
            })?,
        };
        let p2 = p.clone();
        let pass2 = pass.clone();
        let checked = tokio::task::spawn_blocking(move || verify_passphrase(&p2, &pass2))
            .await
            .map_err(|e| StudioError::new("io", e.to_string()))?;
        match checked {
            // The stored passphrase no longer matches (e.g. changed): ask, with a
            // notice; the entry is replaced on the next "Remember".
            Err(e) if from_keychain && e.code == "passphrase" => {
                return Err(StudioError::new(
                    "locked",
                    "the saved passphrase does not open this store",
                )
                .with("stored", "wrong"));
            }
            other => other?,
        }
        if remember {
            self.store_passphrase(&sid, Some(&pass))?;
        }
        let meta: ProjectMeta =
            fsip_cli::fsutil::read_json_opt(&p.path("studio.json"))?.unwrap_or_default();
        let mut o = Open {
            p,
            pass,
            meta,
            client: None,
        };
        if o.meta.server.is_some() {
            // Connect in the background of the UI; the server page shows errors.
            let _ = crate::server::reconnect(&mut o).await;
        }
        let s = summary(&o)?;
        self.set_open(o).await;
        Ok(s)
    }

    /// Overview.
    pub async fn summary(&self) -> Result<ProjectSummary> {
        self.with(|o| summary(o)).await
    }

    /// Read the legal notice.
    pub async fn legal(&self) -> Result<LegalForm> {
        self.with(|o| Ok(LegalForm::from_legal(&legal_of(&o.p), o.meta.business)))
            .await
    }

    /// Save the legal notice.
    pub async fn set_legal(&self, f: LegalForm) -> Result<LegalForm> {
        self.with(|o| {
            let legal = f.to_legal_over(&legal_of(&o.p))?;
            fsip_cli::fsutil::write_json_pretty(&o.p.legal_path(), &legal)?;
            o.meta.business = f.business;
            o.save_meta()?;
            Ok(LegalForm::from_legal(&legal, f.business))
        })
        .await
    }

    /// Read the store settings.
    pub async fn store_settings(&self) -> Result<StoreSettings> {
        self.with(|o| Ok(StoreSettings::of(o))).await
    }

    /// Save the store settings.
    pub async fn set_store_settings(&self, s: StoreSettings) -> Result<StoreSettings> {
        self.with(|o| {
            let mut c = o.p.config.clone();
            if s.name.trim().is_empty() {
                return Err(invalid("name missing").with("field", "name"));
            }
            c.server.name = s.name.trim().into();
            c.server.publisher = opt(&s.publisher);
            c.server.homepage = opt(&s.homepage);
            if c.server
                .homepage
                .as_deref()
                .is_some_and(|h| !h.starts_with("https://"))
            {
                return Err(invalid("homepage must start with https://").with("field", "homepage"));
            }
            c.look.accent = opt(&s.accent).map(|a| a.to_ascii_lowercase());
            c.look.sections = LOOK_SECTIONS_ALL
                .iter()
                .filter(|x| s.sections.iter().any(|y| y == *x))
                .map(|x| (*x).to_owned())
                .collect();
            c.look.filters = LOOK_FILTERS
                .iter()
                .filter(|x| s.filters.iter().any(|y| y == *x))
                .map(|x| (*x).to_owned())
                .collect();
            if !(1..=32).contains(&s.max_parallel) {
                return Err(invalid("max_parallel 1–32").with("field", "max_parallel"));
            }
            c.delivery = Some(fsip_cli::config::DeliverySection {
                max_parallel: Some(s.max_parallel),
                range: s.range,
            });
            let markets: Vec<String> = s
                .markets
                .iter()
                .map(|m| m.trim().to_ascii_uppercase())
                .filter(|m| !m.is_empty())
                .collect();
            if let Some(bad) = markets
                .iter()
                .find(|m| !fsip_protocol::markets::is_valid_entry(m))
            {
                return Err(invalid(format!("unknown market {bad}")).with("field", "markets"));
            }
            let start = s.start_item.trim();
            c.look.start_item = if start.is_empty() {
                None
            } else {
                let id = fsip_cli::project::parse_item_id(start)
                    .map_err(|e| crate::error::StudioError::from(e).with("field", "start_item"))?;
                if !o.p.item_path(&id).exists() {
                    return Err(invalid("start page: unknown item").with("field", "start_item"));
                }
                Some(id.to_string())
            };
            c.validate()?;
            c.save(&o.p.path(Project::CONFIG))?;
            o.reload()?;
            o.meta.default_markets = markets;
            o.save_meta()?;
            Ok(StoreSettings::of(o))
        })
        .await
    }

    /// Copies the root keys to a folder (USB stick) and verifies the copy;
    /// optionally they are then deleted from this computer. The folder may be given with
    /// `~` or relative to the home folder; if missing, Studio creates it
    /// only with `create` (after confirmation in the UI).
    pub async fn backup_root_keys(
        &self,
        target: &str,
        remove_local: bool,
        create: bool,
    ) -> Result<RootBackup> {
        let home = crate::paths::home();
        self.with(|o| {
            let target = resolve_folder(target, home.as_deref(), create)?;
            let sid = o.p.server_id()?.0.to_hex();
            let short = sid.get(..12).unwrap_or(&sid).to_owned();
            let mut copied = Vec::new();
            let mut sources = Vec::new();
            for i in 1..=64 {
                let src = o.p.root_key_path(i);
                if !src.exists() {
                    continue;
                }
                let bytes = std::fs::read(&src).at(&src)?;
                let dst = target.join(format!("fsip-{short}-root-{i}.key.json"));
                if dst.exists() && std::fs::read(&dst).at(&dst)? != bytes {
                    return Err(StudioError::new(
                        "exists",
                        "a different key file is already there",
                    )
                    .with("path", dst.display().to_string()));
                }
                std::fs::write(&dst, &bytes).at(&dst)?;
                if std::fs::read(&dst).at(&dst)? != bytes {
                    return Err(StudioError::new("io", "copy could not be verified")
                        .with("path", dst.display().to_string()));
                }
                copied.push(dst.display().to_string());
                sources.push(src);
            }
            if copied.is_empty() {
                return Err(StudioError::new(
                    "root_keys_missing",
                    "no root key on this computer",
                ));
            }
            if remove_local {
                for s in &sources {
                    std::fs::remove_file(s).at(s)?;
                }
            }
            Ok(RootBackup {
                folder: target.display().to_string(),
                copied,
                removed: remove_local,
            })
        })
        .await
    }

    /// Restores root keys from a folder (for key rotation, delegation).
    pub async fn restore_root_keys(&self, source: &str) -> Result<usize> {
        let home = crate::paths::home();
        self.with(|o| {
            let source = resolve_folder(source, home.as_deref(), false)?;
            let (_, _, root) = o.p.latest_root()?;
            let mut n = 0;
            for e in std::fs::read_dir(&source).at(&source)? {
                let path = e.at(&source)?.path();
                let Ok(f) = fsip_cli::fsutil::read_json::<KeyFile>(&path) else {
                    continue;
                };
                if f.role != "root" || !root.roles.root.keyids.contains(&f.key_id) {
                    continue;
                }
                let slot = (1..=64)
                    .find(|i| {
                        let p = o.p.root_key_path(*i);
                        !p.exists()
                            || fsip_cli::fsutil::read_json::<KeyFile>(&p)
                                .is_ok_and(|x| x.key_id == f.key_id)
                    })
                    .ok_or_else(|| invalid("too many key files"))?;
                let dst = o.p.root_key_path(slot);
                std::fs::copy(&path, &dst).at(&dst)?;
                fsip_cli::fsutil::restrict_permissions(&dst)?;
                n += 1;
            }
            Ok(n)
        })
        .await
    }
}

/// Folder from an input field: understands `~` and relative paths; if missing,
/// creates it with `create`, otherwise "Folder not found" (with a suggestion).
pub fn resolve_folder(input: &str, home: Option<&Path>, create: bool) -> Result<PathBuf> {
    if input.trim().is_empty() {
        return Err(invalid("folder missing").with("field", "folder"));
    }
    let p = crate::paths::expand(input, home);
    if p.is_dir() {
        return Ok(p);
    }
    if p.exists() {
        return Err(invalid(format!("not a folder: {}", p.display()))
            .with("field", "folder")
            .with("path", p.display().to_string()));
    }
    let e = crate::paths::folder_not_found(&p, home);
    if create && e.params.get("can_create").is_some_and(|v| v == "true") {
        std::fs::create_dir_all(&p).at(&p)?;
        return Ok(p);
    }
    Err(e)
}

/// Result of the backup.
#[derive(Debug, Clone, Serialize)]
pub struct RootBackup {
    /// Target folder (resolved, e.g. `~` replaced).
    pub folder: String,
    /// Files written.
    pub copied: Vec<String>,
    /// Deleted locally.
    pub removed: bool,
}

/// Store settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoreSettings {
    /// Name.
    pub name: String,
    /// Publisher.
    pub publisher: String,
    /// Website.
    pub homepage: String,
    /// Accent color (`#rrggbb` or empty).
    pub accent: String,
    /// Sections of the start page (`search`, `new`, `kinds`, `categories`, `all`).
    pub sections: Vec<String>,
    /// Filters as tiles (`kind`, `platform`, `tag`).
    #[serde(default)]
    pub filters: Vec<String>,
    /// Concurrent fetches per client.
    pub max_parallel: u8,
    /// Range requests.
    pub range: bool,
    /// Domains (display only; changed via a new root version).
    pub origins: Vec<String>,
    /// Default markets for new content (empty = everywhere; `studio.json`).
    #[serde(default)]
    pub markets: Vec<String>,
    /// "Start page": empty = store start page, otherwise this content's product page
    /// (layout `start`, single-title store).
    #[serde(default)]
    pub start_item: String,
    /// Suggestion (output only): exactly one main content item, no start view yet.
    #[serde(default, skip_deserializing)]
    pub start_suggestion: Option<String>,
}

impl StoreSettings {
    fn of(o: &crate::Open) -> Self {
        let c = &o.p.config;
        Self {
            name: c
                .server
                .name
                .resolve(&["en", "de"])
                .unwrap_or_default()
                .to_owned(),
            publisher: c.server.publisher.clone().unwrap_or_default(),
            homepage: c.server.homepage.clone().unwrap_or_default(),
            accent: c.look.accent.clone().unwrap_or_default(),
            sections: c.look.sections.clone(),
            filters: c.look.filters.clone(),
            max_parallel: c.delivery.and_then(|d| d.max_parallel).unwrap_or(8),
            range: c.delivery.is_none_or(|d| d.range),
            origins: c.server.origins.clone(),
            markets: o.meta.default_markets.clone(),
            start_item: c.look.start_item.clone().unwrap_or_default(),
            start_suggestion: if c.look.start_item.is_some() {
                None
            } else {
                single_main_item(&o.p)
            },
        }
    }
}

/// Exactly one main content item (no add-on, no extra, no demo)? Then Studio
/// suggests opening the store directly on it.
fn single_main_item(p: &Project) -> Option<String> {
    let ids = p.item_ids().ok()?;
    let mains: Vec<String> = ids
        .iter()
        .filter_map(|id| {
            let it: fsip_protocol::Item = fsip_cli::fsutil::read_json(&p.item_path(id)).ok()?;
            let r = it.relations.clone().unwrap_or_default();
            let main = r.extends.as_ref().is_none_or(Vec::is_empty)
                && r.companion_of.as_ref().is_none_or(Vec::is_empty)
                && !it.entry.is_demo();
            main.then(|| id.to_string())
        })
        .collect();
    (mains.len() == 1).then(|| mains[0].clone())
}
