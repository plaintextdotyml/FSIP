//! Repair check (client guide §3): installed files against `plain_hash` per chunk.

use std::fs;
use std::io::{self, Read};
use std::path::Path;

use fsip_protocol::Chunk;
use sha2::{Digest, Sha256};

use crate::error::Result;
use crate::parts::InstallPlan;

/// State of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileCheck {
    /// Complete and correct.
    Ok,
    /// Missing.
    Missing,
    /// Wrong size.
    WrongSize {
        /// Actual size.
        actual: u64,
    },
    /// These chunks (index) do not match.
    BadChunks(Vec<usize>),
}

/// Checks a file chunk by chunk. Never reads more than `size` bytes.
pub fn check_file(path: &Path, size: u64, chunks: &[Chunk]) -> Result<FileCheck> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(FileCheck::Missing),
        Err(e) => return Err(e.into()),
    };
    if !meta.is_file() {
        return Ok(FileCheck::Missing);
    }
    if meta.len() != size {
        return Ok(FileCheck::WrongSize { actual: meta.len() });
    }
    let mut f = fs::File::open(path)?;
    let mut bad = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    for (i, c) in chunks.iter().enumerate() {
        let mut h = Sha256::new();
        let mut left = c.size;
        while left > 0 {
            let want = usize::try_from(left.min(buf.len() as u64)).unwrap_or(buf.len());
            let slice = buf.get_mut(..want).unwrap_or_default();
            f.read_exact(slice)?;
            h.update(&*slice);
            left -= want as u64;
        }
        let digest: [u8; 32] = h.finalize().into();
        if &digest != c.plain_hash.as_bytes() {
            bad.push(i);
        }
    }
    Ok(if bad.is_empty() {
        FileCheck::Ok
    } else {
        FileCheck::BadChunks(bad)
    })
}

/// Findings for an installation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepairReport {
    /// Damaged files with findings.
    pub damaged: Vec<(String, FileCheck)>,
    /// Links that are missing or point to a different target.
    pub bad_symlinks: Vec<String>,
}

impl RepairReport {
    /// Everything fine?
    pub fn is_clean(&self) -> bool {
        self.damaged.is_empty() && self.bad_symlinks.is_empty()
    }
}

/// Checks an install folder against a release's plan.
pub fn verify_install(root: &Path, plan: &InstallPlan) -> Result<RepairReport> {
    let mut rep = RepairReport::default();
    for f in &plan.files {
        let check = check_file(&f.path.join_to(root), f.size, &f.chunks)?;
        if check != FileCheck::Ok {
            rep.damaged.push((f.path.to_string(), check));
        }
    }
    for l in &plan.symlinks {
        let ok = fs::read_link(l.path.join_to(root))
            .map(|t| t.to_string_lossy() == l.target.as_str())
            .unwrap_or(false);
        if !ok {
            rep.bad_symlinks.push(l.path.to_string());
        }
    }
    Ok(rep)
}
