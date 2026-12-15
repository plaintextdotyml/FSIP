//! Layout of an fsip project folder and access to its files.
//!
//! ```text
//! fsip.toml                     configuration
//! legal.json                    `legal` block of the server manifest (spec §10)
//! keys/<role>.key.json          encrypted role keys (root-<n>.key.json)
//! keys/retired/                 replaced keys
//! roots/<n>.json                signed root versions
//! items/<id>/item.json          product page (template, signed on publishing)
//! items/<id>/releases.json      release list (template)
//! items/<id>/chunks.json        index of known chunks (reuse)
//! assets/<hex>                  images, content-addressed
//! objects/chunks/<hex>          chunks
//! objects/manifests/<hex>.json  manifest heads (signed) and parts
//! secrets/<id>.*.json           encrypted content and license keys
//! state/publish.json            state of the last publication
//! ```

use std::path::{Path, PathBuf};

use fsip_protocol::{Envelope, ItemId, Root, ServerId, Sha256Hash};
use fsip_trust::KeyPair;

use crate::config::ProjectConfig;
use crate::error::{CliError, IoContext, Result, json_err};
use crate::fsutil;
use crate::keystore::{KeyFile, Passphrases};

/// Signing roles with their own key files.
pub const ONLINE_ROLES: [&str; 4] = ["targets", "snapshot", "timestamp", "entitlements"];

/// An opened project.
#[derive(Debug, Clone)]
pub struct Project {
    /// Project folder.
    pub dir: PathBuf,
    /// Configuration.
    pub config: ProjectConfig,
}

/// Checks an item ID for file names and protocol: `[a-z0-9._-]`, starts
/// alphanumeric, no `..`.
pub fn parse_item_id(s: &str) -> Result<ItemId> {
    let ok = !s.is_empty()
        && s.len() <= 200
        && s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
        && !s.contains("..");
    if !ok {
        return Err(CliError::Usage(format!(
            "invalid item ID {s:?}: allowed are a-z, 0-9, '.', '-', '_' (e.g. com.studio.game)"
        )));
    }
    Ok(ItemId::new(s))
}

/// Checks the ID of a **new** item: in addition to [`parse_item_id`] it must not
/// be a reserved URL scheme (`fsip`, `http` …; K31), because
/// `url_handler.scheme` is always the item ID.
pub fn check_new_item_id(id: &ItemId) -> Result<()> {
    if fsip_protocol::manifest::is_reserved_scheme(id.as_str()) {
        return Err(CliError::Usage(format!(
            "item ID {id:?} is reserved as a URL scheme (fsip, http, file …); please use a reverse DNS ID like com.studio.game"
        )));
    }
    Ok(())
}

impl Project {
    /// Name of the configuration file.
    pub const CONFIG: &'static str = "fsip.toml";

    /// Opens an existing project.
    pub fn open(dir: &Path) -> Result<Self> {
        let cfg_path = dir.join(Self::CONFIG);
        if !cfg_path.exists() {
            return Err(CliError::NotAProject(dir.to_path_buf()));
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            config: ProjectConfig::load(&cfg_path)?,
        })
    }

    /// Path relative to the project.
    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    /// `legal.json`.
    pub fn legal_path(&self) -> PathBuf {
        self.path("legal.json")
    }

    /// `markets.json`: market rules and unlocked high-risk countries (change
    /// 2027-01-I), goes into the server manifest as the `markets` block.
    pub fn markets_path(&self) -> PathBuf {
        self.path("markets.json")
    }

    /// Key file of an online role.
    pub fn key_path(&self, role: &str) -> PathBuf {
        self.dir.join("keys").join(format!("{role}.key.json"))
    }

    /// Key file of the `n`th root key.
    pub fn root_key_path(&self, n: usize) -> PathBuf {
        self.dir.join("keys").join(format!("root-{n}.key.json"))
    }

    /// Folder for replaced keys.
    pub fn retired_dir(&self) -> PathBuf {
        self.dir.join("keys").join("retired")
    }

    /// Signed root version `n`.
    pub fn root_path(&self, n: u64) -> PathBuf {
        self.dir.join("roots").join(format!("{n}.json"))
    }

    /// Folder of an item.
    pub fn item_dir(&self, id: &ItemId) -> PathBuf {
        self.dir.join("items").join(id.as_str())
    }

    /// Product page template.
    pub fn item_path(&self, id: &ItemId) -> PathBuf {
        self.item_dir(id).join("item.json")
    }

    /// Component rules of an item (spec §7 "Components").
    pub fn components_path(&self, id: &ItemId) -> PathBuf {
        self.item_dir(id).join("components.toml")
    }

    /// Release list of an item.
    pub fn releases_path(&self, id: &ItemId) -> PathBuf {
        self.item_dir(id).join("releases.json")
    }

    /// Index of known chunks.
    pub fn chunk_index_path(&self, id: &ItemId) -> PathBuf {
        self.item_dir(id).join("chunks.json")
    }

    /// Content-addressed image.
    pub fn asset_path(&self, h: &Sha256Hash) -> PathBuf {
        self.dir.join("assets").join(h.to_hex())
    }

    /// Chunk.
    pub fn chunk_path(&self, h: &Sha256Hash) -> PathBuf {
        self.dir.join("objects").join("chunks").join(h.to_hex())
    }

    /// Manifest head or part.
    pub fn manifest_path(&self, h: &Sha256Hash) -> PathBuf {
        self.dir
            .join("objects")
            .join("manifests")
            .join(format!("{}.json", h.to_hex()))
    }

    /// Encrypted secrets of an item (`kind` = `content-keys`, `licenses`).
    pub fn secret_path(&self, id: &ItemId, kind: &str) -> PathBuf {
        self.dir.join("secrets").join(format!("{id}.{kind}.json"))
    }

    /// State of the last publication.
    pub fn state_path(&self) -> PathBuf {
        self.path("state/publish.json")
    }

    /// All items (folder names under `items/`), sorted.
    pub fn item_ids(&self) -> Result<Vec<ItemId>> {
        let dir = self.path("items");
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for e in std::fs::read_dir(&dir).at(&dir)? {
            let e = e.at(&dir)?;
            if e.path().join("item.json").exists() {
                out.push(parse_item_id(&e.file_name().to_string_lossy())?);
            }
        }
        out.sort();
        Ok(out)
    }

    /// Server ID = SHA-256 of the payload of `root/1.json` (spec §4).
    pub fn server_id(&self) -> Result<ServerId> {
        let bytes = fsutil::read(&self.root_path(1))?;
        let env = Envelope::from_slice(&bytes)?;
        Ok(ServerId::from_root1_payload(&env.payload_bytes()?))
    }

    /// Highest root version: number, file bytes, content.
    pub fn latest_root(&self) -> Result<(u64, Vec<u8>, Root)> {
        let mut n = 1;
        while self.root_path(n + 1).exists() {
            n += 1;
        }
        let bytes = fsutil::read(&self.root_path(n))?;
        let root = root_of(&bytes)?;
        Ok((n, bytes, root))
    }

    /// All root versions from 1 (file bytes).
    pub fn all_roots(&self) -> Result<Vec<Vec<u8>>> {
        let (n, _, _) = self.latest_root()?;
        (1..=n).map(|i| fsutil::read(&self.root_path(i))).collect()
    }

    /// Opens the key of an online role.
    pub fn role_key(&self, role: &str, pw: &mut Passphrases) -> Result<KeyPair> {
        let path = self.key_path(role);
        let f: KeyFile = fsutil::read_json(&path).map_err(|e| match e {
            CliError::Io { .. } => CliError::Key(format!(
                "key file {} missing (moved offline? copy it back for this step)",
                path.display()
            )),
            other => other,
        })?;
        Ok(f.open(&pw.get(role, false)?)?)
    }

    /// Opens all available root keys (missing ones, e.g. moved offline, are skipped).
    pub fn root_keys(&self, pw: &mut Passphrases) -> Result<Vec<KeyPair>> {
        let mut out = Vec::new();
        for n in 1..=64 {
            let p = self.root_key_path(n);
            if p.exists() {
                let f: KeyFile = fsutil::read_json(&p)?;
                out.push(f.open(&pw.get("root", false)?)?);
            }
        }
        if out.is_empty() {
            return Err(CliError::Key(
                "no root key under keys/root-*.key.json (moved offline? copy it back)".into(),
            ));
        }
        Ok(out)
    }
}

/// Reads the content of a signed root file (without verification).
pub fn root_of(bytes: &[u8]) -> Result<Root> {
    let env = Envelope::from_slice(bytes)?;
    serde_json::from_slice(&env.payload_bytes()?).map_err(json_err("root"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_ids() {
        assert!(parse_item_id("de.studio.spiel").is_ok());
        assert!(parse_item_id("hello-fsip").is_ok());
        for bad in ["", "../x", "De.x", ".x", "a/b", "a..b"] {
            assert!(parse_item_id(bad).is_err(), "{bad}");
        }
    }
}
