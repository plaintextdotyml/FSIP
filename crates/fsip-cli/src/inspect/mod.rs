//! `fsip verify` (inspector, server guide §3): the check itself lives in `fsip-inspect`
//! (shared with the C ABI); offline bundles and folders are added here.

pub mod bundle;
pub mod dir;

pub use fsip_inspect::{
    Published, Report, VerifyOptions, dir_and_kind, fetch_content, fetch_published,
    host_port_of_url,
};

/// Checks the server at `origin` via `fetcher` (see [`fsip_inspect::run`]).
pub async fn run<F: fsip_delivery::Fetcher, C: fsip_trust::Clock>(
    fetcher: &F,
    origin: &str,
    clock: C,
    opts: &VerifyOptions,
) -> crate::error::Result<Report> {
    Ok(fsip_inspect::run(fetcher, origin, clock, opts).await?)
}
