//! Detects builds dropped into a release's platform matrix:
//! Windows (`.exe`, `.msi`, PE with architecture), macOS (`.app`, Mach-O also as
//! universal/fat, `.dmg` only with a clear notice), Linux (ELF with architecture,
//! `.AppImage`). Archives (`.zip`, `.tar.gz`, `.tgz`, `.tar`) are extracted safely:
//! no absolute paths, no `..`, links only inside, size and
//! file count limits. Plus a suggested launch file per platform.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::error::{Result, StudioError};

/// Largest total extracted size of an archive.
pub const MAX_UNPACKED: u64 = 8 * 1024 * 1024 * 1024;
/// Largest number of entries in an archive.
pub const MAX_ENTRIES: usize = 200_000;

/// A detected build.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct DetectedBuild {
    /// What was dropped.
    pub source: String,
    /// What gets packed (folder or file; for archives the extracted folder).
    pub path: String,
    /// Display name.
    pub name: String,
    /// `windows`, `macos`, `linux`, `any`.
    pub os: String,
    /// `x64`, `arm64`, `x86`, `universal`, `any`.
    pub arch: String,
    /// `exe`, `msi`, `app`, `macho`, `elf`, `appimage`, `folder`, `file`.
    pub kind: String,
    /// Extracted from an archive.
    pub unpacked: bool,
    /// Launch files (relative to the packed folder), most likely first.
    pub launch: Vec<String>,
    /// Files.
    pub files: usize,
    /// Bytes.
    pub bytes: u64,
    /// Notice (text `rel.warn.<code>`): `arch_guess`, `mixed`.
    pub warning: Option<String>,
}

/// Program kind from the first bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exe {
    /// Windows PE with `Machine`.
    Pe(u16),
    /// ELF with `e_machine`.
    Elf(u16),
    /// Mach-O with CPU type.
    MachO(u32),
    /// Mach-O universal (fat) with CPU types.
    Fat(Vec<u32>),
}

const CPU_X86_64: u32 = 0x0100_0007;
const CPU_ARM64: u32 = 0x0100_000c;
const CPU_X86: u32 = 7;

/// Detects PE, ELF, Mach-O and Mach-O universal.
pub fn exe_kind(head: &[u8]) -> Option<Exe> {
    if head.starts_with(b"MZ") && head.len() >= 0x40 {
        let off = u32::from_le_bytes(head.get(0x3c..0x40)?.try_into().ok()?) as usize;
        if head.get(off..off + 4) == Some(b"PE\0\0") {
            let m = head.get(off + 4..off + 6)?;
            return Some(Exe::Pe(u16::from_le_bytes([m[0], m[1]])));
        }
        return Some(Exe::Pe(0));
    }
    if head.starts_with(b"\x7fELF") && head.len() > 20 {
        // e_ident[EI_DATA]: 1 = little endian.
        let m = if head[5] == 2 {
            u16::from_be_bytes([head[18], head[19]])
        } else {
            u16::from_le_bytes([head[18], head[19]])
        };
        return Some(Exe::Elf(m));
    }
    if head.len() >= 8 {
        let le = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let be = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        if le == 0xfeed_facf || le == 0xfeed_face {
            return Some(Exe::MachO(u32::from_le_bytes([
                head[4], head[5], head[6], head[7],
            ])));
        }
        // 0xcafebabe is also the magic of Java classes: there the version (≥ 45) sits
        // in place of the count; real fat files have only a few entries.
        if be == 0xcafe_babe || be == 0xcafe_babf {
            let n = u32::from_be_bytes([head[4], head[5], head[6], head[7]]);
            if (1..=16).contains(&n) {
                let step = if be == 0xcafe_babf { 32 } else { 20 };
                let cpus = (0..n as usize)
                    .filter_map(|i| {
                        let o = 8 + i * step;
                        head.get(o..o + 4)
                            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
                    })
                    .collect();
                return Some(Exe::Fat(cpus));
            }
        }
    }
    None
}

/// Operating system and architecture of a program.
pub fn target_of(e: &Exe) -> (&'static str, &'static str) {
    match e {
        Exe::Pe(m) => (
            "windows",
            match *m {
                0xaa64 => "arm64",
                0x014c => "x86",
                _ => "x64",
            },
        ),
        Exe::Elf(m) => (
            "linux",
            match *m {
                0xb7 => "arm64",
                0x03 => "x86",
                _ => "x64",
            },
        ),
        Exe::MachO(cpu) => (
            "macos",
            match *cpu {
                CPU_ARM64 => "arm64",
                _ => "x64",
            },
        ),
        Exe::Fat(cpus) => {
            let arm = cpus.contains(&CPU_ARM64);
            let intel = cpus.contains(&CPU_X86_64) || cpus.contains(&CPU_X86);
            (
                "macos",
                match (arm, intel) {
                    (true, true) => "universal",
                    (true, false) => "arm64",
                    _ => "x64",
                },
            )
        }
    }
}

fn head(p: &Path) -> Vec<u8> {
    let mut b = vec![0u8; 4096];
    match std::fs::File::open(p).and_then(|mut f| f.read(&mut b)) {
        Ok(n) => {
            b.truncate(n);
            b
        }
        Err(_) => Vec::new(),
    }
}

fn rel_of(p: &Path, root: &Path) -> String {
    p.strip_prefix(root)
        .map(|r| {
            r.components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default()
}

/// All files under `dir` (links are not followed).
fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, PathBuf, u64)>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let ft = e.file_type()?;
        let p = e.path();
        if ft.is_dir() {
            walk(&p, root, out)?;
        } else if ft.is_file() {
            out.push((rel_of(&p, root), p.clone(), e.metadata()?.len()));
        }
    }
    Ok(())
}

fn lower_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn is_archive(name: &str) -> bool {
    [".zip", ".tar.gz", ".tgz", ".tar"]
        .iter()
        .any(|e| name.ends_with(e))
}

fn is_lib(rel: &str) -> bool {
    let l = rel.to_ascii_lowercase();
    l.contains("/lib/")
        || l.starts_with("lib/")
        || l.ends_with(".dll")
        || l.ends_with(".so")
        || l.contains(".so.")
        || l.ends_with(".dylib")
        || l.contains(".framework/")
        || l.contains("/plugins/")
        || l.contains("/helpers/")
}

#[cfg(unix)]
fn executable_bit(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable_bit(_: &Path) -> bool {
    true
}

/// Inspects a folder (or a file, `rel` = file name).
fn analyse(path: &Path, source: &Path, unpacked: bool) -> Result<DetectedBuild> {
    let md = std::fs::metadata(path)?;
    let mut files = Vec::new();
    if md.is_dir() {
        walk(path, path, &mut files)?;
    } else {
        files.push((
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path.to_path_buf(),
            md.len(),
        ));
    }
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // A dropped `.app` is packed as a whole (with the bundle folder).
    let prefix = if md.is_dir() && lower_name(path).ends_with(".app") {
        format!(
            "{}/",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        )
    } else {
        String::new()
    };
    let mut found: Vec<(String, Exe, u64)> = Vec::new();
    for (rel, p, size) in &files {
        if let Some(k) = exe_kind(&head(p)) {
            found.push((format!("{prefix}{rel}"), k, *size));
        }
    }
    // macOS bundles: the launch file is under X.app/Contents/MacOS/.
    let bundle_exes: Vec<&(String, Exe, u64)> = found
        .iter()
        .filter(|(rel, _, _)| rel.contains(".app/Contents/MacOS/"))
        .collect();
    let lname = name.to_lowercase();
    let mut kind = if md.is_dir() { "folder" } else { "file" };
    let mut warning = None;
    let (os, arch) = if let Some(first) = bundle_exes.first() {
        kind = "app";
        target_of(&first.1)
    } else if lname.ends_with(".msi") {
        kind = "msi";
        warning = Some("arch_guess".to_owned());
        ("windows", "x64")
    } else {
        // Most common target among the programs (excluding libraries).
        let mut counts: Vec<((&str, &str), usize, u64)> = Vec::new();
        for (rel, e, size) in &found {
            if is_lib(rel) || rel.to_ascii_lowercase().contains("unins") {
                continue;
            }
            let t = target_of(e);
            match counts.iter_mut().find(|(k, _, _)| *k == t) {
                Some((_, n, b)) => {
                    *n += 1;
                    *b += size;
                }
                None => counts.push((t, 1, *size)),
            }
        }
        if counts.len() > 1 {
            warning = Some("mixed".to_owned());
        }
        counts.sort_by_key(|(_, n, b)| (std::cmp::Reverse(*n), std::cmp::Reverse(*b)));
        match counts.first() {
            Some((t, _, _)) => {
                kind = match t.0 {
                    "windows" => "exe",
                    "linux" if lname.ends_with(".appimage") => "appimage",
                    "linux" => "elf",
                    _ => "macho",
                };
                *t
            }
            None => ("any", "any"),
        }
    };
    if md.is_dir() && kind != "app" && os != "any" {
        kind = "folder";
    }
    // Launch file: Windows .exe, macOS X.app/Contents/MacOS/X, Linux executable.
    let mut launch: Vec<(String, u64)> = found
        .iter()
        .filter(|(rel, e, _)| {
            let (o, _) = target_of(e);
            o == os
                && !is_lib(rel)
                && match o {
                    "windows" => rel.to_ascii_lowercase().ends_with(".exe"),
                    "macos" => kind != "app" || rel.contains(".app/Contents/MacOS/"),
                    _ => true,
                }
        })
        .map(|(rel, _, size)| (rel.clone(), *size))
        .collect();
    if os == "linux" {
        let root = if md.is_dir() {
            path.to_path_buf()
        } else {
            path.parent().map(Path::to_path_buf).unwrap_or_default()
        };
        launch.retain(|(rel, _)| executable_bit(&root.join(rel)) || !md.is_dir());
    }
    let app_name = |rel: &str| -> bool {
        // X.app/Contents/MacOS/X: program name = bundle name.
        let mut parts = rel.split('/');
        let bundle = parts
            .find(|p| p.ends_with(".app"))
            .map(|b| b.trim_end_matches(".app").to_owned());
        bundle.is_some_and(|b| rel.ends_with(&format!("/{b}")))
    };
    launch.sort_by_key(|(rel, size)| {
        let depth = rel.matches('/').count();
        let uninstall = rel.to_ascii_lowercase().contains("unins");
        (!app_name(rel), uninstall, depth, std::cmp::Reverse(*size))
    });
    Ok(DetectedBuild {
        source: source.display().to_string(),
        path: path.display().to_string(),
        name,
        os: os.to_owned(),
        arch: arch.to_owned(),
        kind: kind.to_owned(),
        unpacked,
        launch: launch.into_iter().map(|l| l.0).take(12).collect(),
        files: files.len(),
        bytes: files.iter().map(|f| f.2).sum(),
        warning,
    })
}

fn unsupported(code: &'static str, path: &Path) -> StudioError {
    StudioError::new(code, format!("{}: {code}", path.display()))
        .with("path", path.display().to_string())
        .with(
            "name",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        )
}

/// Checks a path from an archive: relative, no `..`, no drive.
fn safe_rel(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Link target in the archive: must stay inside the folder.
fn link_inside(entry: &Path, target: &Path) -> bool {
    if target.is_absolute() {
        return false;
    }
    let mut depth: i64 = entry.components().count() as i64 - 1;
    for c in target.components() {
        match c {
            Component::ParentDir => depth -= 1,
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            _ => return false,
        }
        if depth < 0 {
            return false;
        }
    }
    true
}

struct Budget {
    bytes: u64,
    entries: usize,
}

impl Budget {
    fn take(&mut self, n: u64) -> Result<()> {
        self.entries += 1;
        self.bytes = self.bytes.saturating_add(n);
        if self.entries > MAX_ENTRIES || self.bytes > MAX_UNPACKED {
            return Err(
                StudioError::new("build_archive_too_large", "archive larger than allowed")
                    .with("limit", format!("{} GB", MAX_UNPACKED / 1_000_000_000)),
            );
        }
        Ok(())
    }
}

#[cfg(unix)]
fn set_exec(p: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    if mode & 0o111 != 0 {
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755));
    }
}

#[cfg(not(unix))]
fn set_exec(_: &Path, _: u32) {}

#[cfg(unix)]
fn make_link(target: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(not(unix))]
fn make_link(_: &Path, _: &Path) -> std::io::Result<()> {
    Ok(())
}

fn bad_archive(e: impl std::fmt::Display) -> StudioError {
    StudioError::new("build_archive", e.to_string())
}

fn unzip(file: &Path, dest: &Path) -> Result<()> {
    let f = std::fs::File::open(file)?;
    let mut z = zip::ZipArchive::new(f).map_err(bad_archive)?;
    let mut budget = Budget {
        bytes: 0,
        entries: 0,
    };
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(bad_archive)?;
        let raw = e.name().map_err(bad_archive)?.into_owned();
        let rel = safe_rel(&raw).ok_or_else(|| {
            StudioError::new("build_archive_unsafe", format!("unsafe path {raw}"))
        })?;
        budget.take(e.size())?;
        let out = dest.join(&rel);
        if e.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mode = e.unix_mode().unwrap_or(0o644);
        if mode & 0o170_000 == 0o120_000 {
            let mut t = String::new();
            e.read_to_string(&mut t)?;
            if !link_inside(&rel, Path::new(&t)) {
                return Err(StudioError::new(
                    "build_archive_unsafe",
                    format!("link {} points outside", rel.display()),
                ));
            }
            make_link(Path::new(&t), &out)?;
            continue;
        }
        let mut w = std::fs::File::create(&out)?;
        // Never write more than declared (forged size in the header).
        let declared = e.size();
        let n = std::io::copy(&mut (&mut e).take(declared.saturating_add(1)), &mut w)?;
        if n > declared {
            return Err(bad_archive("entry larger than declared"));
        }
        set_exec(&out, mode);
    }
    Ok(())
}

fn untar(file: &Path, dest: &Path, gz: bool) -> Result<()> {
    let f = std::fs::File::open(file)?;
    let r: Box<dyn Read> = if gz {
        Box::new(flate2::read::GzDecoder::new(f))
    } else {
        Box::new(f)
    };
    let mut a = tar::Archive::new(r);
    let mut budget = Budget {
        bytes: 0,
        entries: 0,
    };
    for e in a.entries().map_err(bad_archive)? {
        let mut e = e.map_err(bad_archive)?;
        let name = e.path().map_err(bad_archive)?.into_owned();
        let Some(rel) = safe_rel(&name.to_string_lossy()) else {
            if name.components().all(|c| matches!(c, Component::CurDir)) {
                continue;
            }
            return Err(StudioError::new(
                "build_archive_unsafe",
                format!("unsafe path {}", name.display()),
            ));
        };
        let size = e.header().size().map_err(bad_archive)?;
        budget.take(size)?;
        let out = dest.join(&rel);
        let ty = e.header().entry_type();
        if ty.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else if ty.is_symlink() {
            let t = e
                .link_name()
                .map_err(bad_archive)?
                .map(|t| t.into_owned())
                .unwrap_or_default();
            if !link_inside(&rel, &t) {
                return Err(StudioError::new(
                    "build_archive_unsafe",
                    format!("link {} points outside", rel.display()),
                ));
            }
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            make_link(&t, &out)?;
        } else if ty.is_file() {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut w = std::fs::File::create(&out)?;
            std::io::copy(&mut (&mut e).take(size), &mut w)?;
            set_exec(&out, e.header().mode().unwrap_or(0o644));
        }
        // Hard links, devices, FIFOs: skipped.
    }
    Ok(())
}

/// Extracts an archive to `dest` (emptied first) and returns the useful folder:
/// a single top-level folder is used, unless it is an `.app`.
pub fn unpack(file: &Path, dest: &Path) -> Result<PathBuf> {
    if dest.exists() {
        std::fs::remove_dir_all(dest)?;
    }
    std::fs::create_dir_all(dest)?;
    let name = lower_name(file);
    let r = if name.ends_with(".zip") {
        unzip(file, dest)
    } else {
        untar(file, dest, !name.ends_with(".tar"))
    };
    if let Err(e) = r {
        let _ = std::fs::remove_dir_all(dest);
        return Err(e);
    }
    // macOS archives often contain __MACOSX/ with metadata.
    let _ = std::fs::remove_dir_all(dest.join("__MACOSX"));
    let entries: Vec<PathBuf> = std::fs::read_dir(dest)?
        .filter_map(std::result::Result::ok)
        .map(|e| e.path())
        .collect();
    if let [only] = entries.as_slice() {
        if only.is_dir() && !lower_name(only).ends_with(".app") {
            return Ok(only.clone());
        }
    }
    Ok(dest.to_path_buf())
}

fn scratch_name(p: &Path) -> String {
    let md = std::fs::metadata(p).ok();
    let stamp = md
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let key = format!("{}|{}|{stamp}", p.display(), md.map_or(0, |m| m.len()));
    fsip_protocol::Sha256Hash::of(key.as_bytes()).to_hex()[..16].to_owned()
}

/// Detects a dropped path. Archives are extracted under `scratch`.
pub fn detect(path: &Path, scratch: &Path) -> Result<DetectedBuild> {
    let md = std::fs::metadata(path).map_err(|_| {
        StudioError::new("not_found", "build not found").with("path", path.display().to_string())
    })?;
    let name = lower_name(path);
    if md.is_file() && name.ends_with(".dmg") {
        return Err(unsupported("build_dmg", path));
    }
    if md.is_file() && (name.ends_with(".pkg") || name.ends_with(".deb") || name.ends_with(".rpm"))
    {
        return Err(unsupported("build_installer", path));
    }
    if md.is_file() && is_archive(&name) {
        let dest = scratch.join(scratch_name(path));
        let dir = unpack(path, &dest)?;
        return analyse(&dir, path, true);
    }
    analyse(path, path, false)
}

/// Copies a folder including links (for `.app` bundles that belong in the
/// release as a whole).
pub fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let ft = e.file_type()?;
        let dst = to.join(e.file_name());
        if ft.is_symlink() {
            let t = std::fs::read_link(e.path())?;
            make_link(&t, &dst)?;
        } else if ft.is_dir() {
            copy_tree(&e.path(), &dst)?;
        } else if ft.is_file() {
            std::fs::copy(e.path(), &dst)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pe(machine: u16) -> Vec<u8> {
        let mut pe = vec![0u8; 0x100];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c] = 0x80;
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        pe
    }

    fn elf(machine: u16) -> Vec<u8> {
        let mut e = vec![0u8; 64];
        e[..4].copy_from_slice(b"\x7fELF");
        e[5] = 1;
        e[18..20].copy_from_slice(&machine.to_le_bytes());
        e
    }

    fn fat(cpus: &[u32]) -> Vec<u8> {
        let mut f = vec![0u8; 8 + 20 * cpus.len()];
        f[..4].copy_from_slice(&0xcafe_babeu32.to_be_bytes());
        f[4..8].copy_from_slice(&(cpus.len() as u32).to_be_bytes());
        for (i, c) in cpus.iter().enumerate() {
            f[8 + i * 20..12 + i * 20].copy_from_slice(&c.to_be_bytes());
        }
        f
    }

    #[test]
    fn program_headers() {
        assert_eq!(
            target_of(&exe_kind(&pe(0x8664)).unwrap()),
            ("windows", "x64")
        );
        assert_eq!(
            target_of(&exe_kind(&pe(0xaa64)).unwrap()),
            ("windows", "arm64")
        );
        assert_eq!(
            target_of(&exe_kind(&elf(0xb7)).unwrap()),
            ("linux", "arm64")
        );
        assert_eq!(target_of(&exe_kind(&elf(0x3e)).unwrap()), ("linux", "x64"));
        assert_eq!(
            target_of(&exe_kind(&fat(&[CPU_X86_64, CPU_ARM64])).unwrap()),
            ("macos", "universal")
        );
        assert_eq!(
            target_of(&exe_kind(&fat(&[CPU_ARM64])).unwrap()),
            ("macos", "arm64")
        );
        // Java class (0xcafebabe, version 52): not a program.
        let mut class = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52];
        class.extend([0u8; 32]);
        assert_eq!(exe_kind(&class), None);
    }

    #[test]
    fn app_bundle_and_launch_file() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path().join("Game.app/Contents/MacOS");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("Game"), fat(&[CPU_X86_64, CPU_ARM64])).unwrap();
        std::fs::write(app.join("helper"), fat(&[CPU_X86_64, CPU_ARM64])).unwrap();
        let b = detect(&d.path().join("Game.app"), d.path()).unwrap();
        assert_eq!(
            (b.os.as_str(), b.arch.as_str(), b.kind.as_str()),
            ("macos", "universal", "app")
        );
        assert_eq!(b.launch[0], "Game.app/Contents/MacOS/Game");
        assert!(detect(&d.path().join("x.dmg"), d.path()).is_err());
        std::fs::write(d.path().join("Game.dmg"), b"koly").unwrap();
        assert_eq!(
            detect(&d.path().join("Game.dmg"), d.path())
                .unwrap_err()
                .code,
            "build_dmg"
        );
    }

    #[test]
    fn extract_zip_safely() {
        use std::io::Write;
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("game-win.zip");
        {
            let mut w = zip::ZipWriter::new(std::fs::File::create(&z).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            w.add_directory("Game/", o).unwrap();
            w.start_file("Game/Game.exe", o).unwrap();
            w.write_all(&pe(0x8664)).unwrap();
            w.start_file("Game/unins000.exe", o).unwrap();
            w.write_all(&pe(0x14c)).unwrap();
            w.start_file("Game/data/level.bin", o).unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap();
        }
        let b = detect(&z, &d.path().join("scratch")).unwrap();
        assert!(b.unpacked);
        assert_eq!((b.os.as_str(), b.arch.as_str()), ("windows", "x64"));
        assert_eq!(b.launch[0], "Game.exe");
        assert!(b.path.ends_with("/Game"));
        // Path escape.
        let bad = d.path().join("bad.zip");
        {
            let mut w = zip::ZipWriter::new(std::fs::File::create(&bad).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            w.start_file("../../evil.txt", o).unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap();
        }
        let e = detect(&bad, &d.path().join("scratch")).unwrap_err();
        assert_eq!(e.code, "build_archive_unsafe");
        assert!(!d.path().join("evil.txt").exists());
    }

    #[test]
    fn tar_gz_with_links() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("tool-linux-arm64.tar.gz");
        {
            let gz = flate2::write::GzEncoder::new(
                std::fs::File::create(&t).unwrap(),
                flate2::Compression::fast(),
            );
            let mut b = tar::Builder::new(gz);
            let data = elf(0xb7);
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o755);
            h.set_cksum();
            b.append_data(&mut h, "tool/bin/tool", data.as_slice())
                .unwrap();
            let mut l = tar::Header::new_gnu();
            l.set_entry_type(tar::EntryType::Symlink);
            l.set_size(0);
            l.set_cksum();
            b.append_link(&mut l, "tool/tool", "bin/tool").unwrap();
            b.into_inner().unwrap().finish().unwrap();
        }
        let b = detect(&t, &d.path().join("s")).unwrap();
        assert_eq!((b.os.as_str(), b.arch.as_str()), ("linux", "arm64"));
        assert_eq!(b.launch, ["bin/tool"]);
        // Link pointing outside.
        let evil = d.path().join("evil.tar");
        {
            let mut b = tar::Builder::new(std::fs::File::create(&evil).unwrap());
            let mut l = tar::Header::new_gnu();
            l.set_entry_type(tar::EntryType::Symlink);
            l.set_size(0);
            l.set_cksum();
            b.append_link(&mut l, "x/passwd", "../../../etc/passwd")
                .unwrap();
            b.into_inner().unwrap();
        }
        assert_eq!(
            detect(&evil, &d.path().join("s")).unwrap_err().code,
            "build_archive_unsafe"
        );
    }
}
