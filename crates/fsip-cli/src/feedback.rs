//! Ratings (`feedback@1`, level 1): the server manifest's `feedback` block from
//! `feedback.json` in the project (Studio "Community", `fsip feedback config`).

use fsip_protocol::feedback::FeedbackManifest;

use crate::error::Result;
use crate::fsutil;
use crate::project::Project;

/// Path of `feedback.json`.
pub fn path(p: &Project) -> std::path::PathBuf {
    p.path("feedback.json")
}

/// Load the block (`None`: no ratings).
pub fn load(p: &Project) -> Result<Option<FeedbackManifest>> {
    fsutil::read_json_opt(&path(p))
}

/// Save the block (`None` removes the file).
pub fn save(p: &Project, f: Option<&FeedbackManifest>) -> Result<()> {
    match f {
        Some(f) => fsutil::write_json_pretty(&path(p), f),
        None => {
            let file = path(p);
            if file.exists() {
                std::fs::remove_file(&file).map_err(|e| crate::error::CliError::Io {
                    path: file.clone(),
                    source: e,
                })?;
            }
            Ok(())
        }
    }
}
