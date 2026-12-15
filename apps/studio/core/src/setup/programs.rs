//! Finds bundled `fsip-serverd` programs: in Studio's bundle
//! (`server-bundle/manifest.json`), via `FSIP_STUDIO_SERVER_BUNDLE` or – debug
//! builds only – the self-built program under `target/`.

use std::path::{Path, PathBuf};

use fsip_provision::artifact::{self, Artifact};

/// Environment variable for an additional bundle folder.
pub const ENV_BUNDLE: &str = "FSIP_STUDIO_SERVER_BUNDLE";

fn dev_binary() -> Option<PathBuf> {
    if !cfg!(debug_assertions) || !cfg!(target_os = "linux") {
        return None;
    }
    let mut targets = Vec::new();
    if let Some(t) = std::env::var_os("CARGO_TARGET_DIR") {
        targets.push(PathBuf::from(t));
    }
    if let Some(m) = option_env!("CARGO_MANIFEST_DIR") {
        targets.push(Path::new(m).join("../../../target"));
    }
    targets
        .iter()
        .flat_map(|t| ["release", "debug"].map(|p| t.join(p).join("fsip-serverd")))
        .find(|p| p.is_file())
}

/// All available programs; duplicates (same architecture and libc) only once.
pub fn discover(dirs: &[PathBuf]) -> Vec<Artifact> {
    let mut all: Vec<Artifact> = Vec::new();
    let add = |all: &mut Vec<Artifact>, list: Vec<Artifact>| {
        for a in list {
            if !all.iter().any(|x| x.arch == a.arch && x.libc == a.libc) {
                all.push(a);
            }
        }
    };
    let mut search: Vec<PathBuf> = dirs.to_vec();
    if let Some(d) = std::env::var_os(ENV_BUNDLE) {
        search.insert(0, PathBuf::from(d));
    }
    for d in &search {
        if d.join("manifest.json").is_file() {
            if let Ok(list) = artifact::load(d) {
                add(&mut all, list);
            }
        }
    }
    if all.is_empty() {
        if let Some(bin) = dev_binary() {
            let arch = artifact::normalize_arch(std::env::consts::ARCH).unwrap_or("x86_64");
            if let Ok(a) = artifact::from_binary(&bin, arch, "gnu", env!("CARGO_PKG_VERSION")) {
                add(&mut all, vec![a]);
            }
        }
    }
    all
}
