//! Turning files into chunks and manifest parts (buckets per spec §7).

use std::collections::{BTreeMap, BTreeSet};

use fsip_delivery::chunk::{EncryptWith, encode_chunk};
use fsip_protocol::manifest::file_bucket;
use fsip_protocol::{
    Chunk, ChunkEncoding, ItemId, KnownEntry, ManifestEntry, ManifestPart, PartRef, Sha256Hash,
};

use crate::chunker;
use crate::config::ChunkSection;
use crate::error::Result;
use crate::fsutil;
use crate::pack::chunk_index::ChunkIndex;
use crate::pack::scan::SourceEntry;
use crate::project::Project;
use crate::secrets::ContentKeys;

/// Encryption of protected releases: keys and a lazily created new epoch.
#[derive(Debug)]
pub struct Protection<'a> {
    /// All epochs of the item.
    pub keys: &'a mut ContentKeys,
    /// Epoch for new chunks of this release (created when needed).
    pub new_epoch: Option<String>,
}

/// Result of packaging.
#[derive(Debug, Clone, Default)]
pub struct PackResult {
    /// Parts per bucket.
    pub parts: Vec<PartRef>,
    /// Sum of the file sizes.
    pub size: u64,
    /// Newly created chunks.
    pub new_chunks: usize,
    /// Reused chunks.
    pub reused_chunks: usize,
    /// Bytes of new chunks (stored).
    pub new_bytes: u64,
    /// `key_id`s used (protected).
    pub key_ids: BTreeSet<String>,
    /// Sizes per component: (installed, to download).
    pub component_sizes: BTreeMap<String, (u64, u64)>,
    /// The written parts (for checking the components).
    pub manifest_parts: Vec<ManifestPart>,
}

/// Packages the entries of a build folder.
pub fn pack(
    p: &Project,
    item: &ItemId,
    entries: &[SourceEntry],
    components: &BTreeMap<String, String>,
    index: &mut ChunkIndex,
    mut protection: Option<&mut Protection<'_>>,
) -> Result<PackResult> {
    let cfg = p.config.chunks;
    let mut res = PackResult::default();
    let mut buckets: BTreeMap<u8, Vec<ManifestEntry>> = BTreeMap::new();
    for e in entries {
        let component = components.get(e.rel()).cloned();
        let entry = match e {
            SourceEntry::Symlink { rel, target } => KnownEntry::Symlink {
                path: rel.clone(),
                target: target.clone(),
                component,
            },
            SourceEntry::File { rel, abs, exec } => {
                let data = fsutil::read(abs)?;
                let mut chunks = Vec::new();
                for (a, b) in chunker::cut_points(&data, &cfg) {
                    let piece = data.get(a..b).unwrap_or_default();
                    chunks.push(chunk_for(
                        p,
                        item,
                        piece,
                        &cfg,
                        index,
                        protection.as_deref_mut(),
                        &mut res,
                    )?);
                }
                res.size += data.len() as u64;
                if let Some(c) = &component {
                    let s = res.component_sizes.entry(c.clone()).or_default();
                    s.0 += data.len() as u64;
                    s.1 += chunks
                        .iter()
                        .map(|c| c.stored_size.unwrap_or(c.size))
                        .sum::<u64>();
                }
                KnownEntry::File {
                    path: rel.clone(),
                    size: data.len() as u64,
                    exec: exec.then_some(true),
                    chunks,
                    component,
                }
            }
        };
        buckets
            .entry(file_bucket(e.rel()))
            .or_default()
            .push(entry.into());
    }
    for (bucket, files) in buckets {
        let part = ManifestPart { files };
        let bytes = fsutil::to_json("manifest part", &part)?;
        let hash = Sha256Hash::of(&bytes);
        fsutil::write_if_missing(&p.manifest_path(&hash), &bytes)?;
        res.parts.push(PartRef { hash, bucket });
        res.manifest_parts.push(part);
    }
    Ok(res)
}

fn chunk_for(
    p: &Project,
    item: &ItemId,
    piece: &[u8],
    cfg: &ChunkSection,
    index: &mut ChunkIndex,
    protection: Option<&mut Protection<'_>>,
    res: &mut PackResult,
) -> Result<Chunk> {
    let protected = protection.is_some();
    let plain_hash = Sha256Hash::of(piece);
    if let Some(c) = index.table(protected).get(&plain_hash) {
        if p.chunk_path(&c.hash).exists() {
            res.reused_chunks += 1;
            if let Some(k) = &c.key_id {
                res.key_ids.insert(k.clone());
            }
            return Ok(c.clone());
        }
    }
    let (chunk, stored) = match protection {
        Some(prot) => {
            let epoch = match &prot.new_epoch {
                Some(e) => e.clone(),
                None => {
                    let e = prot.keys.new_epoch();
                    prot.new_epoch = Some(e.clone());
                    e
                }
            };
            let key = prot.keys.get(&epoch)?;
            res.key_ids.insert(epoch.clone());
            encode_chunk(
                piece,
                ChunkEncoding::ZstdAes256Gcm,
                Some(EncryptWith {
                    item,
                    key_id: &epoch,
                    key: &key,
                }),
                cfg.zstd_level,
            )?
        }
        None => {
            let (c, s) = encode_chunk(piece, ChunkEncoding::Zstd, None, cfg.zstd_level)?;
            if s.len() >= piece.len() {
                encode_chunk(piece, ChunkEncoding::Identity, None, cfg.zstd_level)?
            } else {
                (c, s)
            }
        }
    };
    if fsutil::write_if_missing(&p.chunk_path(&chunk.hash), &stored)? {
        res.new_bytes += stored.len() as u64;
    }
    res.new_chunks += 1;
    index.table_mut(protected).insert(plain_hash, chunk.clone());
    Ok(chunk)
}
