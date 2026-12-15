//! `fsip revoke`: block a release (`revoked`, spec §7). Then run `fsip publish`.

use fsip_protocol::{ItemId, ReleaseList};

use crate::error::{CliError, Result};
use crate::fsutil;
use crate::project::Project;

/// Blocks `seq` of `item`.
pub fn run(p: &Project, item: &ItemId, seq: u64) -> Result<()> {
    let path = p.releases_path(item);
    let mut list: ReleaseList = fsutil::read_json_opt(&path)?
        .ok_or_else(|| CliError::Usage(format!("{item} has no releases")))?;
    if list.by_seq(seq).is_none() {
        return Err(CliError::Usage(format!("{item} has no release seq {seq}")));
    }
    if !list.revoked.contains(&seq) {
        list.revoked.push(seq);
        list.revoked.sort_unstable();
    }
    fsutil::write_json_pretty(&path, &list)
}
