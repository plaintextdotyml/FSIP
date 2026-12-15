//! Reusing existing chunks (delta update per chunk, spec §7 / client guide §3).
//!
//! An update usually changes only parts of a file. Thanks to content-defined
//! chunking, unchanged regions keep their chunk and therefore their
//! `plain_hash`. [`LocalChunks`] remembers where such pieces already are on
//! disk (installed version, previous version, aborted download)
//! and reads them there, verified against `plain_hash`, instead of fetching them again.
//! This also works for encrypted items: the plaintext is stored locally, so no
//! key is needed for reused pieces.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use fsip_protocol::{Chunk, Sha256Hash};
use sha2::{Digest, Sha256};

use crate::parts::InstallPlan;

/// Location of a chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Location {
    path: PathBuf,
    offset: u64,
    size: u64,
}

/// Index `plain_hash` → locations on disk.
#[derive(Debug, Clone, Default)]
pub struct LocalChunks {
    map: HashMap<Sha256Hash, Vec<Location>>,
}

impl LocalChunks {
    /// Empty index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a file with its chunks (order = file content).
    pub fn add_file(&mut self, path: &Path, chunks: &[Chunk]) {
        let mut offset = 0u64;
        for c in chunks {
            self.map.entry(c.plain_hash).or_default().push(Location {
                path: path.to_path_buf(),
                offset,
                size: c.size,
            });
            offset += c.size;
        }
    }

    /// Adds all files of an install plan under `dir`.
    pub fn add_plan(&mut self, dir: &Path, plan: &InstallPlan) {
        for f in &plan.files {
            self.add_file(&f.path.join_to(dir), &f.chunks);
        }
    }

    /// Number of known distinct chunks.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Empty?
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Is a piece with this `plain_hash` known (without verification)?
    pub fn contains(&self, plain_hash: &Sha256Hash) -> bool {
        self.map.contains_key(plain_hash)
    }

    /// Reads the chunk from the first location whose bytes match
    /// `plain_hash` and `size`. Missing or modified files are
    /// skipped (then the piece must be fetched).
    pub fn read(&self, chunk: &Chunk) -> Option<Vec<u8>> {
        self.map
            .get(&chunk.plain_hash)?
            .iter()
            .filter(|l| l.size == chunk.size)
            .find_map(|l| read_checked(l, &chunk.plain_hash))
    }
}

fn read_checked(l: &Location, expected: &Sha256Hash) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(&l.path).ok()?;
    if !meta.is_file() || meta.len() < l.offset.checked_add(l.size)? {
        return None;
    }
    let mut f = fs::File::open(&l.path).ok()?;
    f.seek(SeekFrom::Start(l.offset)).ok()?;
    let mut buf = vec![0u8; usize::try_from(l.size).ok()?];
    f.read_exact(&mut buf).ok()?;
    let digest: [u8; 32] = Sha256::digest(&buf).into();
    (&digest == expected.as_bytes()).then_some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsip_protocol::ChunkEncoding;

    fn chunk(data: &[u8]) -> Chunk {
        Chunk {
            hash: Sha256Hash::of(b"any"),
            plain_hash: Sha256Hash::of(data),
            size: data.len() as u64,
            stored_size: None,
            encoding: ChunkEncoding::Identity,
            key_id: None,
        }
    }

    #[test]
    fn finds_and_verifies_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        fs::write(&p, b"aaaabbbbcc").unwrap();
        let (a, b, c) = (chunk(b"aaaa"), chunk(b"bbbb"), chunk(b"cc"));
        let mut idx = LocalChunks::new();
        idx.add_file(&p, &[a.clone(), b.clone(), c.clone()]);
        assert_eq!(idx.len(), 3);
        assert_eq!(idx.read(&b).unwrap(), b"bbbb");
        assert_eq!(idx.read(&c).unwrap(), b"cc");
        assert!(idx.read(&chunk(b"zzzz")).is_none());
        // File modified → verification fails, piece is not used.
        fs::write(&p, b"aaaaXbbbcc").unwrap();
        assert!(idx.read(&b).is_none());
        assert_eq!(idx.read(&a).unwrap(), b"aaaa");
        fs::remove_file(&p).unwrap();
        assert!(idx.read(&a).is_none());
    }
}
