//! Fetching chunks and assembling files in staging (spec §7, client guide §3).

use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use fsip_protocol::{Chunk, ItemId};

use crate::chunk::{decode_chunk, max_stored_size};
use crate::error::{DeliveryError, Result};
use crate::fetch::{FetchError, Fetcher, ServerLocations};
use crate::keys::ContentKeyring;
use crate::local::LocalChunks;
use crate::parts::{FilePlan, InstallPlan};
use crate::paths::PathError;
use crate::repair::{FileCheck, check_file};
use crate::staging::Staging;

/// Counters of a [`ChunkSource`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChunkStats {
    /// Chunks taken from existing files.
    pub reused: u64,
    /// Of which bytes (unpacked).
    pub reused_bytes: u64,
    /// Fetched chunks.
    pub fetched: u64,
    /// Of which bytes (unpacked).
    pub fetched_bytes: u64,
}

#[derive(Debug, Default)]
struct Counters {
    reused: AtomicU64,
    reused_bytes: AtomicU64,
    fetched: AtomicU64,
    fetched_bytes: AtomicU64,
}

/// Source for chunks: existing pieces on disk, otherwise the fetcher with
/// mirrors, an optional chunk grant and keys.
#[derive(Debug)]
pub struct ChunkSource<'a, F: Fetcher> {
    fetcher: &'a F,
    locations: &'a ServerLocations,
    keys: &'a ContentKeyring,
    item: &'a ItemId,
    grant: Option<String>,
    local: Option<&'a LocalChunks>,
    counters: Counters,
}

impl<'a, F: Fetcher> ChunkSource<'a, F> {
    /// New source for the chunks of item `item` (AAD of the encryption, spec §13).
    pub fn new(
        fetcher: &'a F,
        locations: &'a ServerLocations,
        keys: &'a ContentKeyring,
        item: &'a ItemId,
    ) -> Self {
        Self {
            fetcher,
            locations,
            keys,
            item,
            grant: None,
            local: None,
            counters: Counters::default(),
        }
    }

    /// Uses existing chunks (checked by `plain_hash`) before the network.
    pub fn with_local(mut self, local: &'a LocalChunks) -> Self {
        self.local = Some(local);
        self
    }

    /// Counters so far.
    pub fn stats(&self) -> ChunkStats {
        let c = &self.counters;
        ChunkStats {
            reused: c.reused.load(Ordering::Relaxed),
            reused_bytes: c.reused_bytes.load(Ordering::Relaxed),
            fetched: c.fetched.load(Ordering::Relaxed),
            fetched_bytes: c.fetched_bytes.load(Ordering::Relaxed),
        }
    }

    /// Returns a chunk: first from existing files, otherwise from the network.
    pub async fn get_chunk(&self, chunk: &Chunk) -> Result<Vec<u8>> {
        if let Some(plain) = self.local.and_then(|l| l.read(chunk)) {
            self.counters.reused.fetch_add(1, Ordering::Relaxed);
            self.counters
                .reused_bytes
                .fetch_add(chunk.size, Ordering::Relaxed);
            return Ok(plain);
        }
        let plain = self.fetch_chunk(chunk).await?;
        self.counters.fetched.fetch_add(1, Ordering::Relaxed);
        self.counters
            .fetched_bytes
            .fetch_add(plain.len() as u64, Ordering::Relaxed);
        Ok(plain)
    }

    /// Appends a chunk access grant (`?fsip_grant=`, spec §7). Never log it.
    pub fn with_grant(mut self, grant: impl Into<String>) -> Self {
        self.grant = Some(grant.into());
        self
    }

    /// Fetches a chunk from the first reachable mirror and decodes it.
    ///
    /// A mirror with wrong content (hash) leads to the next mirror; only if
    /// none matches is the last error returned.
    pub async fn fetch_chunk(&self, chunk: &Chunk) -> Result<Vec<u8>> {
        let limit = max_stored_size(chunk);
        let mut last: Option<DeliveryError> = None;
        for url in self
            .locations
            .chunk_urls(&chunk.hash, self.grant.as_deref())
        {
            match self.fetcher.fetch(&url, limit).await {
                Ok(bytes) => match decode_chunk(chunk, &bytes, self.keys, self.item) {
                    Ok(plain) => return Ok(plain),
                    Err(e @ DeliveryError::HashMismatch { .. }) => last = Some(e),
                    Err(e) => return Err(e),
                },
                Err(e) => last = Some(e.into()),
            }
        }
        Err(last.unwrap_or_else(|| FetchError::NotFound(chunk.hash.to_string()).into()))
    }
}

/// Builds a file at the target path. Writes to `<target>.part` and renames only after
/// full verification. A file that already matches is skipped
/// (resume after abort). Returns `true` if something was written.
pub async fn assemble_file<F: Fetcher>(
    source: &ChunkSource<'_, F>,
    dest: &Path,
    file: &FilePlan,
) -> Result<bool> {
    if dest.exists() && check_file(dest, file.size, &file.chunks)? == FileCheck::Ok {
        return Ok(false);
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    reject_symlink(dest)?;
    let tmp = dest.with_extension(part_extension(dest));
    let mut out = fs::File::create(&tmp)?;
    let mut written = 0u64;
    for c in &file.chunks {
        let plain = source.get_chunk(c).await?;
        out.write_all(&plain)?;
        written += plain.len() as u64;
    }
    if written != file.size {
        let _ = fs::remove_file(&tmp);
        return Err(DeliveryError::Size {
            what: "file",
            detail: format!("{}: {written} ≠ {}", file.path, file.size),
        });
    }
    out.sync_all()?;
    drop(out);
    set_executable(&tmp, file.exec)?;
    fs::rename(&tmp, dest)?;
    Ok(true)
}

fn part_extension(dest: &Path) -> String {
    match dest.extension() {
        Some(e) => format!("{}.fsip-part", e.to_string_lossy()),
        None => "fsip-part".into(),
    }
}

fn reject_symlink(p: &Path) -> Result<()> {
    if let Ok(m) = fs::symlink_metadata(p) {
        if m.file_type().is_symlink() {
            return Err(PathError::ThroughSymlink(p.display().to_string()).into());
        }
    }
    Ok(())
}

#[cfg(unix)]
fn set_executable(p: &Path, exec: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if exec { 0o755 } else { 0o644 };
    fs::set_permissions(p, fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_executable(_p: &Path, _exec: bool) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn make_symlink(target: &str, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn make_symlink(target: &str, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

#[cfg(not(any(unix, windows)))]
fn make_symlink(_target: &str, _link: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "symlinks not supported",
    ))
}

/// Result of a build.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AssembleReport {
    /// Newly written files.
    pub written: usize,
    /// Skipped (already matching) files.
    pub skipped: usize,
    /// Created links.
    pub symlinks: usize,
}

/// Builds the whole release in staging: first all files, then the links (so
/// that nothing is ever written through a link). Switch over afterwards with [`Staging::commit`].
pub async fn assemble_release<F: Fetcher>(
    source: &ChunkSource<'_, F>,
    staging: &Staging,
    plan: &InstallPlan,
) -> Result<AssembleReport> {
    staging.prepare()?;
    let mut rep = AssembleReport::default();
    for f in &plan.files {
        if assemble_file(source, &staging.staged_path(&f.path), f).await? {
            rep.written += 1;
        } else {
            rep.skipped += 1;
        }
    }
    for l in &plan.symlinks {
        let link = staging.staged_path(&l.path);
        if let Some(parent) = link.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::symlink_metadata(&link).is_ok() {
            fs::remove_file(&link)?;
        }
        make_symlink(&l.target, &link)?;
        rep.symlinks += 1;
    }
    Ok(rep)
}

/// Repairs a file: refetches only the broken chunks and writes them at
/// their position (client guide §3 "Damaged"). On a wrong size the file is rebuilt.
pub async fn repair_file<F: Fetcher>(
    source: &ChunkSource<'_, F>,
    path: &Path,
    file: &FilePlan,
) -> Result<()> {
    match check_file(path, file.size, &file.chunks)? {
        FileCheck::Ok => Ok(()),
        FileCheck::Missing | FileCheck::WrongSize { .. } => {
            assemble_file(source, path, file).await.map(|_| ())
        }
        FileCheck::BadChunks(bad) => {
            reject_symlink(path)?;
            let mut f = fs::OpenOptions::new().write(true).open(path)?;
            let mut offsets = Vec::with_capacity(file.chunks.len());
            let mut pos = 0u64;
            for c in &file.chunks {
                offsets.push(pos);
                pos += c.size;
            }
            for i in bad {
                let (Some(c), Some(off)) = (file.chunks.get(i), offsets.get(i)) else {
                    continue;
                };
                let plain = source.get_chunk(c).await?;
                f.seek(SeekFrom::Start(*off))?;
                f.write_all(&plain)?;
            }
            f.sync_all()?;
            Ok(())
        }
    }
}
