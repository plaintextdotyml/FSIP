//! The bundled `fsip-serverd` for the server's architecture.
//!
//! FSIP Studio uploads the program itself; the server downloads nothing from the
//! internet. The programs ship with a `manifest.json` in the Studio bundle
//! (or under `target/` in development mode); the SHA-256 sum is recomputed when
//! loading and checked again on the server after uploading.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{ProvisionError, Result};

/// One program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    /// Architecture (`x86_64`, `aarch64`).
    pub arch: String,
    /// `musl` (static) or `gnu` (needs glibc from [`Self::glibc_min`]).
    pub libc: String,
    /// Minimum required glibc version (`gnu` only).
    #[serde(default)]
    pub glibc_min: Option<String>,
    /// Program version.
    pub version: String,
    /// SHA-256 (hex).
    pub sha256: String,
    /// File name next to `manifest.json`.
    pub file: String,
    /// Size in bytes.
    #[serde(default)]
    pub size: u64,
    /// Full path (set when loading).
    #[serde(skip)]
    pub path: PathBuf,
}

/// `manifest.json` of the bundle.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Manifest {
    /// Programs.
    pub artifacts: Vec<Artifact>,
}

/// SHA-256 of a file (hex).
pub fn sha256_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let io = |e: std::io::Error| ProvisionError::Io {
        path: path.display().to_string(),
        detail: e.to_string(),
    };
    let mut f = std::fs::File::open(path).map_err(io)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(io)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Reads a bundle and checks every file against its checksum.
pub fn load(dir: &Path) -> Result<Vec<Artifact>> {
    let mpath = dir.join("manifest.json");
    let text = std::fs::read_to_string(&mpath).map_err(|e| ProvisionError::Io {
        path: mpath.display().to_string(),
        detail: e.to_string(),
    })?;
    let m: Manifest = serde_json::from_str(&text).map_err(|e| ProvisionError::Io {
        path: mpath.display().to_string(),
        detail: e.to_string(),
    })?;
    let mut out = Vec::new();
    for mut a in m.artifacts {
        if a.file.contains(['/', '\\']) || a.file.starts_with('.') {
            continue;
        }
        a.path = dir.join(&a.file);
        let got = sha256_file(&a.path)?;
        if got != a.sha256 {
            return Err(ProvisionError::Integrity {
                expected: a.sha256.clone(),
                got,
            });
        }
        a.size = std::fs::metadata(&a.path)
            .map(|m| m.len())
            .unwrap_or(a.size);
        out.push(a);
    }
    Ok(out)
}

/// A single program (development mode: `target/…/fsip-serverd`).
pub fn from_binary(path: &Path, arch: &str, libc: &str, version: &str) -> Result<Artifact> {
    Ok(Artifact {
        arch: arch.to_owned(),
        libc: libc.to_owned(),
        glibc_min: None,
        version: version.to_owned(),
        sha256: sha256_file(path)?,
        file: path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default(),
        size: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        path: path.to_owned(),
    })
}

/// `uname -m` → architecture of the bundle.
pub fn normalize_arch(uname_m: &str) -> Option<&'static str> {
    match uname_m.trim() {
        "x86_64" | "amd64" => Some("x86_64"),
        "aarch64" | "arm64" | "armv8l" => Some("aarch64"),
        _ => None,
    }
}

/// Matching program: static (musl) preferred.
pub fn pick<'a>(all: &'a [Artifact], arch: &str) -> Option<&'a Artifact> {
    all.iter()
        .filter(|a| a.arch == arch)
        .min_by_key(|a| u8::from(a.libc != "musl"))
}

fn version_parts(v: &str) -> Vec<u64> {
    v.split(['.', '-'])
        .map(|p| {
            p.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

/// `have` ≥ `need` (versions like `2.36`)?
pub fn version_at_least(have: &str, need: &str) -> bool {
    let (h, n) = (version_parts(have), version_parts(need));
    for i in 0..h.len().max(n.len()) {
        let (a, b) = (
            h.get(i).copied().unwrap_or(0),
            n.get(i).copied().unwrap_or(0),
        );
        if a != b {
            return a > b;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_and_verify_bundle() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("fsip-serverd-x86_64"), b"ELF...").unwrap();
        let sha = sha256_file(&d.path().join("fsip-serverd-x86_64")).unwrap();
        let m = format!(
            r#"{{"artifacts":[{{"arch":"x86_64","libc":"gnu","glibc_min":"2.34","version":"0.1.0","sha256":"{sha}","file":"fsip-serverd-x86_64"}},
            {{"arch":"aarch64","libc":"musl","version":"0.1.0","sha256":"{sha}","file":"../evil"}}]}}"#
        );
        std::fs::write(d.path().join("manifest.json"), m).unwrap();
        let a = load(d.path()).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].size, 6);
        assert!(pick(&a, "x86_64").is_some());
        assert!(pick(&a, "aarch64").is_none());
        std::fs::write(d.path().join("fsip-serverd-x86_64"), b"changed").unwrap();
        assert!(matches!(
            load(d.path()),
            Err(ProvisionError::Integrity { .. })
        ));
    }

    #[test]
    fn architecture_and_versions() {
        assert_eq!(normalize_arch("x86_64\n"), Some("x86_64"));
        assert_eq!(normalize_arch("arm64"), Some("aarch64"));
        assert_eq!(normalize_arch("riscv64"), None);
        assert!(version_at_least("2.39", "2.34"));
        assert!(version_at_least("2.36", "2.36"));
        assert!(!version_at_least("2.31", "2.34"));
        assert!(version_at_least("2.10", "2.9"));
    }
}
