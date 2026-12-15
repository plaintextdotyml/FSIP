//! Static output folder in the default layout (spec §3).
//!
//! ```text
//! .well-known/fsip.json
//! <pub>/root/<n>.json  <pub>/timestamp.json
//! <pub>/{snapshot,snapshot-node,snapshot-delta,catalog,items,releases,manifests,layout,strings,search-index}/<hex>.json
//! <pub>/assets/<hex>   <chunks>/<hex>
//! ```

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use fsip_protocol::Sha256Hash;

use crate::config::EndpointsSection;
use crate::error::Result;
use crate::fsutil;

/// Folders of content-addressed files under `{pub}` (with `.json`).
pub const CONTENT_DIRS: [&str; 11] = [
    "snapshot",
    "snapshot-node",
    "snapshot-delta",
    "catalog",
    "items",
    "releases",
    "manifests",
    "layout",
    "look",
    "strings",
    "search-index",
];

/// Writes into the output folder and remembers all paths of this state.
#[derive(Debug)]
pub struct Output {
    root: PathBuf,
    pub_dir: String,
    chunk_dir: String,
    /// Newly written files.
    pub new_files: usize,
    /// Of which chunks.
    pub new_chunks: usize,
    /// All paths the current state needs (relative, with `/`).
    pub paths: BTreeSet<String>,
}

impl Output {
    /// New writer for `root`.
    pub fn new(root: &Path, endpoints: &EndpointsSection) -> Result<Self> {
        Ok(Self {
            root: root.to_path_buf(),
            pub_dir: endpoints.pub_dir()?,
            chunk_dir: endpoints.chunk_dir()?,
            new_files: 0,
            new_chunks: 0,
            paths: BTreeSet::new(),
        })
    }

    /// Relative path of a content-addressed JSON file.
    pub fn content_rel(&self, dir: &str, h: &Sha256Hash) -> String {
        format!("{}/{dir}/{}.json", self.pub_dir, h.to_hex())
    }

    /// Relative path of an image.
    pub fn asset_rel(&self, h: &Sha256Hash) -> String {
        format!("{}/assets/{}", self.pub_dir, h.to_hex())
    }

    /// Relative path of a chunk.
    pub fn chunk_rel(&self, h: &Sha256Hash) -> String {
        format!("{}/{}", self.chunk_dir, h.to_hex())
    }

    /// Relative path under `{pub}`.
    pub fn pub_rel(&self, sub: &str) -> String {
        format!("{}/{sub}", self.pub_dir)
    }

    /// Absolute path.
    pub fn abs(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn put(&mut self, rel: String, bytes: &[u8]) -> Result<bool> {
        let new = fsutil::write_if_missing(&self.abs(&rel), bytes)?;
        if new {
            self.new_files += 1;
        }
        self.paths.insert(rel);
        Ok(new)
    }

    /// Content-addressed JSON file.
    pub fn content(&mut self, dir: &str, bytes: &[u8]) -> Result<Sha256Hash> {
        let h = Sha256Hash::of(bytes);
        self.put(self.content_rel(dir, &h), bytes)?;
        Ok(h)
    }

    /// Content-addressed file without extension (sealed pieces `{pub}/sealed/<hex>`).
    pub fn content_raw(&mut self, dir: &str, bytes: &[u8]) -> Result<Sha256Hash> {
        let h = Sha256Hash::of(bytes);
        self.put(format!("{}/{dir}/{}", self.pub_dir, h.to_hex()), bytes)?;
        Ok(h)
    }

    /// Writer with its own folder for `{pub}` (`members` area, working folder).
    pub fn with_dirs(root: &Path, pub_dir: &str, chunk_dir: &str) -> Self {
        Self {
            root: root.to_path_buf(),
            pub_dir: pub_dir.to_owned(),
            chunk_dir: chunk_dir.to_owned(),
            new_files: 0,
            new_chunks: 0,
            paths: BTreeSet::new(),
        }
    }

    /// Image.
    pub fn asset(&mut self, h: &Sha256Hash, src: &Path) -> Result<()> {
        let rel = self.asset_rel(h);
        if !self.abs(&rel).exists() {
            self.put(rel, &fsutil::read(src)?)?;
        } else {
            self.paths.insert(rel);
        }
        Ok(())
    }

    /// Chunk.
    pub fn chunk(&mut self, h: &Sha256Hash, src: &Path) -> Result<()> {
        let rel = self.chunk_rel(h);
        if !self.abs(&rel).exists() {
            if self.put(rel, &fsutil::read(src)?)? {
                self.new_chunks += 1;
            }
        } else {
            self.paths.insert(rel);
        }
        Ok(())
    }

    /// Mutable file (timestamp, server manifest); gets overwritten.
    pub fn mutable(&mut self, rel: &str, bytes: &[u8]) -> Result<()> {
        fsutil::write_atomic(&self.abs(rel), bytes)
    }

    /// Root versions never change; write if missing.
    pub fn root_file(&mut self, n: u64, bytes: &[u8]) -> Result<()> {
        let rel = self.pub_rel(&format!("root/{n}.json"));
        self.put(rel, bytes).map(|_| ())
    }

    /// Output folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `{pub}` folder, relative.
    pub fn pub_dir(&self) -> &str {
        &self.pub_dir
    }

    /// Chunk folder, relative.
    pub fn chunk_dir(&self) -> &str {
        &self.chunk_dir
    }
}
