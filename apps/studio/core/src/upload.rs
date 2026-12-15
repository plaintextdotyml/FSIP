//! "Upload now": upload a release's chunks and manifests to the server without
//! publishing it. The files are content-addressed and stay invisible on the server
//! until a snapshot points to them (spec §14 "Uploading"): no catalog, no
//! release list and no snapshot names the manifest hash. "Publish" later
//! only switches over (nothing left to upload).

use std::collections::{BTreeMap, BTreeSet};

use fsip_cli::project::{Project, parse_item_id};
use fsip_protocol::{Envelope, ReleaseList, ReleaseManifest, Sha256Hash};
use serde::{Deserialize, Serialize};

use crate::Studio;
use crate::error::{Result, StudioError, invalid};

/// Uploaded, not yet published releases (`state/studio-uploaded.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadedRecord {
    /// Item ID → `seq` → time (RFC 3339).
    #[serde(default)]
    pub items: BTreeMap<String, BTreeMap<u64, String>>,
}

fn path(p: &Project) -> std::path::PathBuf {
    p.path("state/studio-uploaded.json")
}

/// Remembered uploads.
pub fn load(p: &Project) -> Result<UploadedRecord> {
    Ok(fsip_cli::fsutil::read_json_opt(&path(p))?.unwrap_or_default())
}

fn save(p: &Project, r: &UploadedRecord) -> Result<()> {
    if let Some(d) = path(p).parent() {
        std::fs::create_dir_all(d)?;
    }
    fsip_cli::fsutil::write_json_pretty(&path(p), r)?;
    Ok(())
}

/// Result of "Upload now".
#[derive(Debug, Clone, Serialize)]
pub struct UploadOutcome {
    /// Total files (manifests and chunks).
    pub files: usize,
    /// Of which newly uploaded.
    pub uploaded: usize,
    /// Uploaded bytes.
    pub bytes: u64,
    /// Manifest heads (hashes) – on the server, but named by nothing public.
    pub manifests: Vec<String>,
}

/// Path on the server and file in the project.
type FileRef = (String, std::path::PathBuf);

/// Files of a release in the project: (path on the server relative to `{pub}` or
/// `{chunks}`, file in the project).
pub(crate) fn release_files(
    p: &Project,
    item: &str,
    seq: u64,
    pub_dir: &str,
    chunks_dir: &str,
) -> Result<(Vec<FileRef>, Vec<Sha256Hash>)> {
    let id = parse_item_id(item)?;
    let list: ReleaseList = fsip_cli::fsutil::read_json_opt(&p.releases_path(&id))?
        .ok_or_else(|| StudioError::new("not_found", "no releases").with("item", item))?;
    let r = list
        .releases
        .iter()
        .find(|r| r.seq == seq)
        .ok_or_else(|| StudioError::new("not_found", "release not found").with("item", item))?;
    let mut files = Vec::new();
    let mut heads = Vec::new();
    let mut seen = BTreeSet::new();
    for t in &r.targets {
        let head_path = p.manifest_path(&t.manifest);
        let bytes = std::fs::read(&head_path).map_err(|_| {
            StudioError::new(
                "no_local_build",
                "the files of this release are not on this computer",
            )
            .with("item", item)
        })?;
        heads.push(t.manifest);
        files.push((
            format!("{pub_dir}/manifests/{}.json", t.manifest.to_hex()),
            head_path,
        ));
        let env = Envelope::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
        let m: ReleaseManifest =
            serde_json::from_slice(&env.payload_bytes().map_err(|e| invalid(e.to_string()))?)
                .map_err(|e| invalid(e.to_string()))?;
        for part in &m.parts {
            let pp = p.manifest_path(&part.hash);
            let v: serde_json::Value = fsip_cli::fsutil::read_json(&pp)?;
            files.push((
                format!("{pub_dir}/manifests/{}.json", part.hash.to_hex()),
                pp,
            ));
            for f in v["files"].as_array().into_iter().flatten() {
                for c in f["chunks"].as_array().into_iter().flatten() {
                    let Some(h) = c["hash"]
                        .as_str()
                        .and_then(|s| s.parse::<Sha256Hash>().ok())
                    else {
                        continue;
                    };
                    if seen.insert(h) {
                        files.push((format!("{chunks_dir}/{}", h.to_hex()), p.chunk_path(&h)));
                    }
                }
            }
        }
    }
    Ok((files, heads))
}

impl Studio {
    /// Uploads a release without publishing it.
    pub async fn upload_release(&self, item: &str, seq: u64) -> Result<UploadOutcome> {
        let (p, _, _, _) = self.snapshot().await?;
        let client = self.client().await?;
        let info = client.info().await.map_err(StudioError::from)?;
        let (files, heads) = release_files(&p, item, seq, &info.pub_dir, &info.chunks_dir)?;
        let mut missing = Vec::new();
        for part in files.chunks(info.limits.max_batch.clamp(1, 10_000)) {
            missing.extend(
                client
                    .missing(part.iter().map(|(rel, _)| rel.clone()).collect())
                    .await
                    .map_err(StudioError::from)?,
            );
        }
        let mut out = UploadOutcome {
            files: files.len(),
            uploaded: 0,
            bytes: 0,
            manifests: heads.iter().map(ToString::to_string).collect(),
        };
        // Chunks first, manifests last.
        let mut todo: Vec<&(String, std::path::PathBuf)> = files
            .iter()
            .filter(|(rel, _)| missing.contains(rel))
            .collect();
        todo.sort_by_key(|(rel, _)| rel.contains("/manifests/"));
        for (rel, file) in todo {
            let bytes = std::fs::read(file).map_err(|e| {
                StudioError::new("io", e.to_string()).with("path", file.display().to_string())
            })?;
            out.bytes += bytes.len() as u64;
            client
                .put_blob(rel, bytes)
                .await
                .map_err(StudioError::from)?;
            out.uploaded += 1;
        }
        let mut rec = load(&p)?;
        rec.items
            .entry(item.to_owned())
            .or_default()
            .insert(seq, fsip_protocol::UtcTime::now_system().to_string());
        save(&p, &rec)?;
        Ok(out)
    }

    /// Remembered uploaded releases.
    pub async fn uploaded(&self) -> Result<UploadedRecord> {
        self.with(|o| load(&o.p)).await
    }
}

/// Are all files of a release (manifests and chunks) in the project?
pub fn has_local_build(p: &Project, item: &str, seq: u64) -> bool {
    release_files(p, item, seq, "pub", "chunks")
        .map(|(files, _)| files.iter().all(|(_, f)| f.exists()))
        .unwrap_or(false)
}
