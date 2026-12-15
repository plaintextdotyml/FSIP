//! Inspect a build folder or file: size, operating system and architecture from the
//! program headers (PE, ELF, Mach-O) and suggestions for the launch file.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::Result;

/// Result.
#[derive(Debug, Clone, Default, Serialize)]
pub struct BuildScan {
    /// Folder (otherwise a single file).
    pub dir: bool,
    /// Files.
    pub files: usize,
    /// Bytes.
    pub bytes: u64,
    /// Suggested operating system (`windows`, `macos`, `linux`, `any`).
    pub os: String,
    /// Suggested architecture (`x64`, `arm64`, `x86`, `universal`, `any`).
    pub arch: String,
    /// Programs (relative), most likely first.
    pub launch: Vec<String>,
    /// Name of the folder or file.
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exe {
    Pe(u16),
    Elf(u16),
    MachO(u32),
    Universal,
}

fn exe_kind(head: &[u8]) -> Option<Exe> {
    if head.starts_with(b"MZ") && head.len() >= 0x40 {
        let off = u32::from_le_bytes(head.get(0x3c..0x40)?.try_into().ok()?) as usize;
        let m = head.get(off + 4..off + 6)?;
        if head.get(off..off + 4)? == b"PE\0\0" {
            return Some(Exe::Pe(u16::from_le_bytes([m[0], m[1]])));
        }
        return Some(Exe::Pe(0));
    }
    if head.starts_with(b"\x7fELF") && head.len() > 20 {
        return Some(Exe::Elf(u16::from_le_bytes([head[18], head[19]])));
    }
    if head.len() >= 8 {
        let le = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let be = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        if le == 0xfeed_facf || le == 0xfeed_face {
            return Some(Exe::MachO(u32::from_le_bytes([
                head[4], head[5], head[6], head[7],
            ])));
        }
        if be == 0xcafe_babe {
            return Some(Exe::Universal);
        }
    }
    None
}

fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, PathBuf, u64)>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let ft = e.file_type()?;
        let p = e.path();
        if ft.is_dir() {
            walk(&p, root, out)?;
        } else if ft.is_file() {
            let rel = p
                .strip_prefix(root)
                .map(|r| {
                    r.components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .unwrap_or_default();
            out.push((rel, p, e.metadata()?.len()));
        }
    }
    Ok(())
}

fn head(p: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut b = vec![0u8; 4096];
    match std::fs::File::open(p).and_then(|mut f| f.read(&mut b)) {
        Ok(n) => {
            b.truncate(n);
            b
        }
        Err(_) => Vec::new(),
    }
}

/// Inspects a folder or a file.
pub fn scan(path: &Path) -> Result<BuildScan> {
    let md = std::fs::metadata(path)?;
    let mut files = Vec::new();
    let root = if md.is_dir() {
        walk(path, path, &mut files)?;
        path.to_path_buf()
    } else {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        files.push((name, path.to_path_buf(), md.len()));
        path.parent().map(Path::to_path_buf).unwrap_or_default()
    };
    let _ = root;
    let mut exes: Vec<(String, Exe, u64)> = Vec::new();
    let mut app_bundle = false;
    for (rel, p, size) in &files {
        if rel.contains(".app/Contents/MacOS/") {
            app_bundle = true;
        }
        if let Some(k) = exe_kind(&head(p)) {
            exes.push((rel.clone(), k, *size));
        }
    }
    let (os, arch) = match exes.iter().map(|e| e.1).next() {
        Some(Exe::Pe(m)) => (
            "windows",
            match m {
                0xaa64 => "arm64",
                0x014c => "x86",
                _ => "x64",
            },
        ),
        Some(Exe::Elf(m)) => (
            "linux",
            match m {
                0xb7 => "arm64",
                0x03 => "x86",
                _ => "x64",
            },
        ),
        Some(Exe::MachO(cpu)) => ("macos", if cpu == 0x0100_000c { "arm64" } else { "x64" }),
        Some(Exe::Universal) => ("macos", "universal"),
        None if app_bundle => ("macos", "universal"),
        None => ("any", "any"),
    };
    // Most likely launch file: shallow, large, not in lib/ or plugins.
    exes.sort_by_key(|(rel, _, size)| {
        let depth = rel.matches('/').count();
        let lib = rel.contains("lib/")
            || rel.ends_with(".dll")
            || rel.ends_with(".so")
            || rel.contains(".dylib");
        (lib, depth, std::cmp::Reverse(*size))
    });
    Ok(BuildScan {
        dir: md.is_dir(),
        files: files.len(),
        bytes: files.iter().map(|f| f.2).sum(),
        os: os.into(),
        arch: arch.into(),
        launch: exes.into_iter().map(|e| e.0).take(12).collect(),
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_programs() {
        let d = tempfile::tempdir().unwrap();
        let mut pe = vec![0u8; 0x100];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c] = 0x80;
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        std::fs::write(d.path().join("Game.exe"), &pe).unwrap();
        std::fs::create_dir_all(d.path().join("data")).unwrap();
        std::fs::write(d.path().join("data/level.bin"), b"x").unwrap();
        let s = scan(d.path()).unwrap();
        assert_eq!((s.os.as_str(), s.arch.as_str()), ("windows", "x64"));
        assert_eq!(s.launch, ["Game.exe"]);
        assert_eq!(s.files, 2);
        let mut elf = vec![0u8; 64];
        elf[..4].copy_from_slice(b"\x7fELF");
        elf[18..20].copy_from_slice(&0xb7u16.to_le_bytes());
        let f = d.path().join("tool");
        std::fs::write(&f, &elf).unwrap();
        let s = scan(&f).unwrap();
        assert!(!s.dir);
        assert_eq!((s.os.as_str(), s.arch.as_str()), ("linux", "arm64"));
        let doc = tempfile::tempdir().unwrap();
        std::fs::write(doc.path().join("manual.pdf"), b"%PDF").unwrap();
        assert_eq!(scan(doc.path()).unwrap().os, "any");
    }
}
