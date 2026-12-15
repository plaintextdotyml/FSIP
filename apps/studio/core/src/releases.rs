//! Releases: pack a folder or file (like `fsip release`), list, revoke.

use std::path::PathBuf;

use fsip_cli::commands::{release, revoke};
use fsip_cli::project::parse_item_id;
use fsip_protocol::ReleaseList;
use serde::{Deserialize, Serialize};

use crate::Studio;
use crate::error::{Result, StudioError, invalid};

/// Form for a new release.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ReleaseForm {
    /// Content.
    pub item: String,
    /// Folder or file.
    pub path: String,
    /// Version.
    pub version: String,
    /// Operating system.
    pub os: String,
    /// Architecture.
    pub arch: String,
    /// Launch file (relative).
    pub launch: String,
    /// Create a shortcut.
    pub shortcut: bool,
    /// Changes (Markdown).
    pub changelog: String,
    /// Channel (default `stable`).
    pub channel: String,
    /// Update rule.
    pub update_policy: String,
    /// Encrypted (for access ≠ free).
    pub protected: bool,
    /// Minimum operating system version (e.g. `10.15`, `10.0.19041`).
    pub min_os: String,
}

/// Result.
#[derive(Debug, Clone, Serialize)]
pub struct ReleaseResult {
    /// `seq`.
    pub seq: u64,
    /// New chunks.
    pub new_chunks: usize,
    /// Reused ones.
    pub reused_chunks: usize,
    /// Neue Bytes.
    pub new_bytes: u64,
    /// Size.
    pub size: u64,
}

/// A release in the list.
#[derive(Debug, Clone, Serialize)]
pub struct ReleaseRow {
    /// `seq`.
    pub seq: u64,
    /// Version.
    pub version: String,
    /// Channel.
    pub channel: String,
    /// Platforms.
    pub targets: Vec<String>,
    /// Revoked.
    pub revoked: bool,
    /// `published` (online), `uploaded` (on the server, not published) or
    /// `local` (only on this computer).
    pub state: &'static str,
    /// Manifests are in the project (otherwise "published, no local build").
    pub local_build: bool,
    /// Update rule.
    pub policy: String,
    /// Components (names) of this release's packed manifests, all platforms.
    pub components: Vec<String>,
}

/// Component names of a release from the manifests in the project.
fn component_labels(p: &fsip_cli::project::Project, r: &fsip_protocol::Release) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in &r.targets {
        if let Some((head, _)) = fsip_cli::publish::refs::read_manifest(p, &t.manifest) {
            for c in head.components.iter().flatten().filter(|c| !c.is_hidden()) {
                let label = c
                    .label
                    .as_ref()
                    .and_then(|l| l.resolve(&["en"]))
                    .map_or_else(|| c.id.clone(), str::to_owned);
                if !out.contains(&label) {
                    out.push(label);
                }
            }
        }
    }
    out
}

/// A row of the platform matrix.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PlatformRow {
    /// Operating system.
    pub os: String,
    /// Architecture.
    pub arch: String,
    /// Folder or file (from detection, extracted for archives).
    pub path: String,
    /// Launch file.
    pub launch: String,
    /// Shortcut.
    pub shortcut: bool,
    /// Minimum operating system version.
    pub min_os: String,
}

/// A version with several platforms: shared fields once.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PlatformRelease {
    /// Content.
    pub item: String,
    /// Version.
    pub version: String,
    /// Channel.
    pub channel: String,
    /// Update rule.
    pub update_policy: String,
    /// Changes (Markdown).
    pub changelog: String,
    /// Platforms.
    pub rows: Vec<PlatformRow>,
}

/// Share of chunks shared with another platform of the same version.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Share {
    /// Other platform: operating system.
    pub os: String,
    /// Other platform: architecture.
    pub arch: String,
    /// Percent of this platform's chunks that already exist there.
    pub percent: u32,
}

/// Result per platform.
#[derive(Debug, Clone, Serialize)]
pub struct PlatformResult {
    /// Operating system.
    pub os: String,
    /// Architecture.
    pub arch: String,
    /// Packed (otherwise `error`).
    pub packed: Option<ReleaseResult>,
    /// Chunks shared with other platforms of the same version.
    pub shares: Vec<Share>,
    /// Error (the following rows are then not packed).
    pub error: Option<StudioError>,
}

/// Chunks of a release manifest in the project.
fn chunks_of(
    p: &fsip_cli::project::Project,
    manifest: &fsip_protocol::Sha256Hash,
) -> std::collections::HashSet<String> {
    use fsip_protocol::{Envelope, KnownEntry, ManifestPart, OpenTagged, ReleaseManifest};
    let mut out = std::collections::HashSet::new();
    let Ok(bytes) = std::fs::read(p.manifest_path(manifest)) else {
        return out;
    };
    let Some(head) = Envelope::from_slice(&bytes)
        .ok()
        .and_then(|e| e.payload_bytes().ok())
        .and_then(|b| serde_json::from_slice::<ReleaseManifest>(&b).ok())
    else {
        return out;
    };
    for part in &head.parts {
        let Ok(pb) = std::fs::read(p.manifest_path(&part.hash)) else {
            continue;
        };
        let Ok(mp) = serde_json::from_slice::<ManifestPart>(&pb) else {
            continue;
        };
        for e in &mp.files {
            if let OpenTagged::Known(KnownEntry::File { chunks, .. }) = e {
                out.extend(chunks.iter().map(|c| c.hash.to_string()));
            }
        }
    }
    out
}

/// Shared chunks of platform `os/arch` with the other targets of `seq`.
pub fn shares(
    p: &fsip_cli::project::Project,
    item: &fsip_protocol::ItemId,
    seq: u64,
    os: &str,
    arch: &str,
) -> Vec<Share> {
    let Ok(Some(list)) = fsip_cli::fsutil::read_json_opt::<ReleaseList>(&p.releases_path(item))
    else {
        return Vec::new();
    };
    let Some(r) = list.releases.iter().find(|r| r.seq == seq) else {
        return Vec::new();
    };
    let Some(me) = r
        .targets
        .iter()
        .find(|t| t.os.to_string() == os && t.arch.to_string() == arch)
    else {
        return Vec::new();
    };
    let mine = chunks_of(p, &me.manifest);
    if mine.is_empty() {
        return Vec::new();
    }
    r.targets
        .iter()
        .filter(|t| !(t.os.to_string() == os && t.arch.to_string() == arch))
        .filter_map(|t| {
            let other = chunks_of(p, &t.manifest);
            let common = mine.intersection(&other).count();
            (common > 0).then(|| Share {
                os: t.os.to_string(),
                arch: t.arch.to_string(),
                percent: u32::try_from(common * 100 / mine.len()).unwrap_or(100),
            })
        })
        .collect()
}

impl Studio {
    /// Packs all platforms of a version one after another (same `seq`: further
    /// targets of the same, newest version extend the release). Shared fields
    /// (changes, channel, update rule) apply to the whole version.
    pub async fn pack_platforms(&self, r: PlatformRelease) -> Result<Vec<PlatformResult>> {
        let item = parse_item_id(r.item.trim())?;
        let version = r.version.trim().to_owned();
        if version.is_empty() {
            return Err(invalid("version missing").with("field", "version"));
        }
        if r.rows.is_empty() {
            return Err(invalid("no platform").with("field", "rows"));
        }
        let channel = if r.channel.trim().is_empty() {
            "stable".to_owned()
        } else {
            r.channel.trim().to_owned()
        };
        // Only the newest version can be extended with platforms.
        let rows = self.releases(item.as_str()).await?;
        if let Some(older) = rows
            .iter()
            .skip(1)
            .find(|x| x.version == version && !x.revoked)
        {
            return Err(StudioError::new(
                "invalid",
                "only the newest version can get more platforms",
            )
            .with("field", "version")
            .with("check", "version_not_newest")
            .with("seq", older.seq.to_string()));
        }
        let mut out = Vec::new();
        let mut failed = false;
        for row in &r.rows {
            if failed {
                break;
            }
            let res = self
                .create_release(ReleaseForm {
                    item: item.to_string(),
                    path: row.path.clone(),
                    version: version.clone(),
                    os: row.os.clone(),
                    arch: row.arch.clone(),
                    launch: row.launch.clone(),
                    shortcut: row.shortcut,
                    changelog: r.changelog.clone(),
                    channel: channel.clone(),
                    update_policy: r.update_policy.clone(),
                    protected: false,
                    min_os: row.min_os.clone(),
                })
                .await;
            match res {
                Ok(p) => out.push(PlatformResult {
                    os: row.os.clone(),
                    arch: row.arch.clone(),
                    packed: Some(p),
                    shares: Vec::new(),
                    error: None,
                }),
                Err(e) => {
                    failed = true;
                    out.push(PlatformResult {
                        os: row.os.clone(),
                        arch: row.arch.clone(),
                        packed: None,
                        shares: Vec::new(),
                        error: Some(e),
                    });
                }
            }
        }
        // Shared chunks only at the end, once all platforms are packed.
        self.with(|o| {
            for x in &mut out {
                if let Some(p) = &x.packed {
                    x.shares = shares(&o.p, &item, p.seq, &x.os, &x.arch);
                }
            }
            Ok(())
        })
        .await?;
        Ok(out)
    }

    /// Detects dropped builds (archives are extracted in the project under
    /// `.studio/unpacked`).
    pub async fn scan_builds(
        &self,
        paths: Vec<String>,
    ) -> Result<Vec<std::result::Result<crate::builds::DetectedBuild, StudioError>>> {
        let scratch = self
            .with(|o| Ok(o.p.path(".studio").join("unpacked")))
            .await?;
        tokio::task::spawn_blocking(move || {
            paths
                .iter()
                .map(|p| {
                    let pb = crate::paths::expand(p.trim(), crate::paths::home().as_deref());
                    crate::builds::detect(&pb, &scratch)
                })
                .collect()
        })
        .await
        .map_err(|e| StudioError::new("io", e.to_string()))
    }

    /// Packs a release (blocking, in the background).
    pub async fn create_release(&self, f: ReleaseForm) -> Result<ReleaseResult> {
        let (p, pass, _, _) = self.snapshot().await?;
        let item = parse_item_id(f.item.trim())?;
        if f.version.trim().is_empty() {
            return Err(invalid("version missing").with("field", "version"));
        }
        let src = PathBuf::from(f.path.trim());
        if !src.exists() {
            return Err(StudioError::new("not_found", "build not found")
                .with("path", src.display().to_string()));
        }
        let protected = f.protected || {
            let it: fsip_protocol::Item = fsip_cli::fsutil::read_json(&p.item_path(&item))?;
            it.entry.access.to_string() != "free"
        };
        tokio::task::spawn_blocking(move || {
            // Single file or `.app` bundle: put it in its own folder (the
            // bundle stays whole, the launch file starts with `X.app/`).
            let is_app = src.is_dir()
                && src
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("app"));
            let (build, tmp) = if is_app {
                let tmp = p.path(".studio").join(format!(
                    "build-{}-{}",
                    std::process::id(),
                    fsip_provision::run::stamp()
                ));
                if tmp.exists() {
                    std::fs::remove_dir_all(&tmp)?;
                }
                let name = src.file_name().ok_or_else(|| invalid("file name"))?;
                crate::builds::copy_tree(&src, &tmp.join(name))?;
                (tmp.clone(), Some(tmp))
            } else if src.is_file() {
                let tmp = p
                    .path(".studio")
                    .join(format!("build-{}", std::process::id()));
                if tmp.exists() {
                    std::fs::remove_dir_all(&tmp)?;
                }
                std::fs::create_dir_all(&tmp)?;
                let name = src.file_name().ok_or_else(|| invalid("file name"))?;
                std::fs::copy(&src, tmp.join(name))?;
                (tmp.clone(), Some(tmp))
            } else {
                (src.clone(), None)
            };
            let changelog = if f.changelog.trim().is_empty() {
                None
            } else {
                let path = p.item_dir(&item).join(format!(
                    "changelog-{}.md",
                    f.version.trim().replace(['/', '\\'], "_")
                ));
                fsip_cli::fsutil::write_atomic(&path, f.changelog.as_bytes())?;
                Some(path)
            };
            let o = release::ReleaseOptions {
                item: item.clone(),
                channel: if f.channel.trim().is_empty() {
                    "stable".into()
                } else {
                    f.channel.trim().to_owned()
                },
                version: f.version.trim().to_owned(),
                os: if f.os.is_empty() {
                    "any".into()
                } else {
                    f.os.clone()
                },
                arch: if f.arch.is_empty() {
                    "any".into()
                } else {
                    f.arch.clone()
                },
                min_os: (!f.min_os.trim().is_empty()).then(|| f.min_os.trim().to_owned()),
                build_dir: build,
                changelog,
                changelog_category: None,
                update_policy: (!f.update_policy.trim().is_empty())
                    .then(|| f.update_policy.trim().to_owned()),
                protected,
                rollout: None,
                launch: (!f.launch.trim().is_empty()).then(|| f.launch.trim().to_owned()),
                launch_args: Vec::new(),
                shortcut: f.shortcut && !f.launch.trim().is_empty(),
                publisher_keys: Vec::new(),
                components: None,
            };
            let r = release::run(&p, &o, &mut fsip_cli::keystore::Passphrases::fixed(&pass));
            if let Some(t) = tmp {
                let _ = std::fs::remove_dir_all(t);
            }
            let r = r?;
            Ok(ReleaseResult {
                seq: r.seq,
                new_chunks: r.new_chunks,
                reused_chunks: r.reused_chunks,
                new_bytes: r.new_bytes,
                size: r.size,
            })
        })
        .await
        .map_err(|e| StudioError::new("io", e.to_string()))?
    }

    /// Releases of a content item, newest first.
    pub async fn releases(&self, item: &str) -> Result<Vec<ReleaseRow>> {
        self.with(|o| {
            let id = parse_item_id(item)?;
            let published: Vec<u64> = crate::drafts::load(&o.p)?
                .items
                .get(item)
                .and_then(|x| x.releases.as_ref())
                .map(|l| l.releases.iter().map(|r| r.seq).collect())
                .unwrap_or_default();
            let uploaded = crate::upload::load(&o.p)?
                .items
                .remove(item)
                .unwrap_or_default();
            let Some(list) =
                fsip_cli::fsutil::read_json_opt::<ReleaseList>(&o.p.releases_path(&id))?
            else {
                return Ok(Vec::new());
            };
            let mut rows: Vec<ReleaseRow> = list
                .releases
                .iter()
                .map(|r| ReleaseRow {
                    seq: r.seq,
                    version: r.version.clone(),
                    channel: list.channel_of(r).unwrap_or("stable").to_owned(),
                    targets: r
                        .targets
                        .iter()
                        .map(|t| format!("{}/{}", t.os, t.arch))
                        .collect(),
                    revoked: list.is_revoked(r.seq),
                    state: if published.contains(&r.seq) {
                        "published"
                    } else if uploaded.contains_key(&r.seq) {
                        "uploaded"
                    } else {
                        "local"
                    },
                    local_build: crate::upload::has_local_build(&o.p, item, r.seq),
                    policy: r
                        .update_policy
                        .as_ref()
                        .map(|p| p.policy_type.to_string())
                        .unwrap_or_else(|| "optional".into()),
                    components: component_labels(&o.p, r),
                })
                .collect();
            rows.sort_by_key(|r| std::cmp::Reverse(r.seq));
            Ok(rows)
        })
        .await
    }

    /// Revokes a release (`revoked`; effective with the next publish).
    pub async fn revoke_release(&self, item: &str, seq: u64) -> Result<()> {
        self.with(|o| {
            revoke::run(&o.p, &parse_item_id(item)?, seq)?;
            Ok(())
        })
        .await
    }
}
