//! Fetcher over a local folder (from `fsip-inspect`) and the origin of a folder.

use std::path::{Path, PathBuf};

pub use fsip_inspect::dir::DirFetcher;

/// Origin (`https://<first origin>`) of a published folder from its
/// highest root version.
pub fn origin_of_dir(dir: &Path) -> crate::error::Result<String> {
    use crate::error::{CliError, json_err};
    use fsip_protocol::{Envelope, Root, ServerManifest};
    let read = |p: PathBuf| crate::fsutil::read(&p);
    let m: ServerManifest = serde_json::from_slice(
        &Envelope::from_slice(&read(dir.join(".well-known/fsip.json"))?)?.payload_bytes()?,
    )
    .map_err(json_err("fsip.json"))?;
    let public = m
        .endpoints_or_default()
        .public_base()
        .trim_matches('/')
        .to_owned();
    if public.contains("://") {
        return Err(CliError::Usage(
            "endpoints.pub is an absolute URL: pass --origin".into(),
        ));
    }
    let root_dir = dir.join(&public).join("root");
    let mut n = 1;
    while root_dir.join(format!("{}.json", n + 1)).exists() {
        n += 1;
    }
    let root: Root = serde_json::from_slice(
        &Envelope::from_slice(&read(root_dir.join(format!("{n}.json")))?)?.payload_bytes()?,
    )
    .map_err(json_err("root"))?;
    let first = root
        .origins
        .first()
        .ok_or_else(|| CliError::Usage("root without origins".into()))?;
    Ok(format!("https://{first}"))
}
