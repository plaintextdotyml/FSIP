//! Fetching and verifying manifest parts (spec §7) and preparing a release's content
//! as a verified file list.

use fsip_protocol::limits::MAX_MANIFEST_BYTES;
use fsip_protocol::{Chunk, KnownEntry, ManifestPart, OpenTagged, PartRef, ReleaseManifest};

use crate::error::{DeliveryError, Result, check_hash};
use crate::fetch::{Fetcher, ServerLocations, dirs};
use crate::paths::{PathError, SafeRelPath, check_symlink_target};

/// Verifies a part: ≤ 16 MiB, hash, all files in the given bucket.
pub fn verify_part(bytes: &[u8], part: &PartRef) -> Result<ManifestPart> {
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(DeliveryError::Size {
            what: "manifest part",
            detail: format!("{} Bytes", bytes.len()),
        });
    }
    check_hash("manifest part", bytes, &part.hash)?;
    let p: ManifestPart =
        serde_json::from_slice(bytes).map_err(fsip_protocol::ProtocolError::from)?;
    p.validate_bucket(part.bucket)?;
    Ok(p)
}

/// Fetches and verifies all parts of a verified head from `{pub}/manifests/{hash}.json`.
pub async fn load_parts<F: Fetcher>(
    fetcher: &F,
    loc: &ServerLocations,
    head: &ReleaseManifest,
) -> Result<Vec<ManifestPart>> {
    let mut out = Vec::with_capacity(head.parts.len());
    for p in &head.parts {
        let bytes = fetcher
            .fetch(&loc.content(dirs::MANIFESTS, &p.hash), MAX_MANIFEST_BYTES)
            .await?;
        out.push(verify_part(&bytes, p)?);
    }
    Ok(out)
}

/// A verified regular file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePlan {
    /// Path.
    pub path: SafeRelPath,
    /// Size.
    pub size: u64,
    /// Executable.
    pub exec: bool,
    /// Chunks in order.
    pub chunks: Vec<Chunk>,
    /// Component (`None` = base part; spec §7 "Components").
    pub component: Option<String>,
}

/// A verified symbolic link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymlinkPlan {
    /// Path of the link.
    pub path: SafeRelPath,
    /// Target as in the manifest (relative to the link).
    pub target: String,
    /// Resolved target relative to the install folder.
    pub resolved: SafeRelPath,
    /// Component (`None` = base part).
    pub component: Option<String>,
}

/// Verified content of a release: all path rules satisfied, sizes consistent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstallPlan {
    /// Files.
    pub files: Vec<FilePlan>,
    /// Links.
    pub symlinks: Vec<SymlinkPlan>,
}

impl InstallPlan {
    /// Builds the plan from the parts. All or nothing: an unknown
    /// entry type, a forbidden path, duplicate paths, an entry below a
    /// link, or sizes that do not match the chunks or the head's `size`
    /// reject the whole release.
    pub fn from_parts(head: &ReleaseManifest, parts: &[ManifestPart]) -> Result<Self> {
        let mut plan = Self::default();
        let mut seen = std::collections::BTreeSet::new();
        for part in parts {
            for e in &part.files {
                let OpenTagged::Known(k) = e else {
                    return Err(DeliveryError::Unsupported(format!(
                        "entry type {}",
                        e.unknown_tag().unwrap_or("?")
                    )));
                };
                let path = SafeRelPath::parse(k.path())?;
                if !seen.insert(path.clone()) {
                    return Err(DeliveryError::Snapshot(format!("duplicate path: {path}")));
                }
                match k {
                    KnownEntry::File {
                        size,
                        exec,
                        chunks,
                        component,
                        ..
                    } => {
                        let sum: u64 = chunks.iter().map(|c| c.size).sum();
                        if sum != *size {
                            return Err(DeliveryError::Size {
                                what: "file",
                                detail: format!("{path}: chunks {sum} ≠ size {size}"),
                            });
                        }
                        plan.files.push(FilePlan {
                            path,
                            size: *size,
                            exec: exec.unwrap_or(false),
                            chunks: chunks.clone(),
                            component: component.clone(),
                        });
                    }
                    KnownEntry::Symlink {
                        target, component, ..
                    } => {
                        let resolved = check_symlink_target(&path, target)?;
                        plan.symlinks.push(SymlinkPlan {
                            path,
                            target: target.clone(),
                            resolved,
                            component: component.clone(),
                        });
                    }
                }
            }
        }
        for any in plan
            .files
            .iter()
            .map(|f| &f.path)
            .chain(plan.symlinks.iter().map(|s| &s.path))
        {
            if let Some(l) = plan
                .symlinks
                .iter()
                .find(|l| l.path.is_proper_prefix_of(any))
            {
                return Err(PathError::ThroughSymlink(format!("{any} below {}", l.path)).into());
            }
        }
        let total: u64 = plan.files.iter().map(|f| f.size).sum();
        if total != head.size {
            return Err(DeliveryError::Size {
                what: "Release",
                detail: format!("sum {total} ≠ size {}", head.size),
            });
        }
        Ok(plan)
    }

    /// Only the files of the selection (base part always; spec §7 "Components" item 6). A
    /// link whose target is outside the selection is kept anyway: it
    /// then points nowhere, but never out of the folder.
    pub fn select(mut self, sel: Option<&fsip_protocol::components::Selection>) -> Self {
        if let Some(sel) = sel {
            let keep = |c: &Option<String>| fsip_protocol::components::selected(c.as_deref(), sel);
            self.files.retain(|f| keep(&f.component));
            self.symlinks.retain(|l| keep(&l.component));
        }
        self
    }

    /// All paths (files and links).
    pub fn paths(&self) -> impl Iterator<Item = &SafeRelPath> {
        self.files
            .iter()
            .map(|f| &f.path)
            .chain(self.symlinks.iter().map(|l| &l.path))
    }
}
