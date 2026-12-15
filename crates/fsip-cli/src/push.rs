//! `fsip push`: upload a state to a server via `admin@1` (spec §14), for CI and
//! FSIP Studio. Flow: match the server ID, take over the server's versions
//! (renewals by online keys), publish locally (sign), upload only
//! missing files, let the server check and make them visible atomically.
//!
//! Signing happens only here; the server gets no keys.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fsip_admin::client::{AdminClient, Progress, PushOptions as WireOptions, PushReport};
use fsip_admin::proto::Info;
use fsip_protocol::{Envelope, KeyId, Snapshot};
use fsip_trust::KeyPair;

use crate::config::OnlineSigner;
use crate::error::{CliError, Result};
use crate::keystore::{KeyFile, Passphrases, SaveKeyFile};
use crate::project::Project;
use crate::publish::{self, PublishOptions, PublishReport};
use crate::{fsutil, keystore};

/// Passphrase scope for admin keys (`FSIP_PASSPHRASE_ADMIN`).
pub const ADMIN_SCOPE: &str = "admin";

/// Creates an admin key and stores it sealed (never overwrites).
pub fn keygen(path: &Path, pw: &mut Passphrases, kdf: keystore::KdfParams) -> Result<KeyPair> {
    if path.exists() {
        return Err(CliError::Usage(format!(
            "{} already exists",
            path.display()
        )));
    }
    let k = KeyPair::generate();
    let pass = pw.get(ADMIN_SCOPE, true)?;
    KeyFile::seal(ADMIN_SCOPE, &k, &pass, kdf)?.save(path)?;
    Ok(k)
}

/// Opens an admin key.
pub fn open_key(path: &Path, pw: &mut Passphrases) -> Result<KeyPair> {
    let f: KeyFile = fsutil::read_json(path)?;
    f.expect_role(ADMIN_SCOPE)?;
    Ok(f.open(&pw.get(ADMIN_SCOPE, false)?)?)
}

/// Result.
#[derive(Debug, Clone)]
pub struct PushOutcome {
    /// Local publication.
    pub local: PublishReport,
    /// Upload and check at the server.
    pub remote: PushReport,
}

/// Options.
#[derive(Default)]
pub struct PushOptions {
    /// Output folder (default `<project>/out`).
    pub out: Option<PathBuf>,
    /// Check only.
    pub dry_run: bool,
    /// Progress.
    pub progress: Option<Box<dyn Fn(Progress) + Send + Sync>>,
}

impl std::fmt::Debug for PushOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushOptions")
            .field("out", &self.out)
            .field("dry_run", &self.dry_run)
            .finish_non_exhaustive()
    }
}

/// Default output folder.
pub fn default_out(p: &Project) -> PathBuf {
    p.path("out")
}

/// Checks that server and project match.
pub fn check_server(p: &Project, info: &Info) -> Result<()> {
    let ours = p.server_id()?.to_string();
    if let Some(theirs) = &info.server_id {
        if *theirs != ours {
            return Err(CliError::Usage(format!(
                "the server has server ID {theirs}, this project {ours}: wrong server or wrong project"
            )));
        }
    }
    let server_signs = info
        .online
        .iter()
        .any(|k| k.role == "timestamp" && k.in_root);
    if p.config.online.timestamp == OnlineSigner::Server
        && !server_signs
        && info.server_id.is_some()
    {
        let in_local_root = info.online.iter().any(|k| {
            k.role == "timestamp"
                && p.latest_root().is_ok_and(|(_, _, r)| {
                    r.roles
                        .timestamp
                        .keyids
                        .iter()
                        .any(|id| id.to_string() == k.key_id)
                })
        });
        if !in_local_root {
            return Err(CliError::Usage(
                "[online] timestamp = \"server\", but the server has no timestamp key in the root (`fsip keys trust-server`)"
                    .into(),
            ));
        }
    }
    Ok(())
}

/// Takes over the server's renewals (timestamp version, newer snapshot root with
/// the same file list) so that the next state counts on top of them.
pub async fn sync_from_server(p: &Project, client: &AdminClient, info: &Info) -> Result<bool> {
    let mut state = publish::load_state(p)?;
    let mut changed = false;
    if info.versions.timestamp > state.timestamp_version {
        state.timestamp_version = info.versions.timestamp;
        changed = true;
    }
    let local_v = state.snapshot.as_ref().map_or(0, |s| s.root.version);
    if info.versions.snapshot > local_v {
        let Some(hash) = &info.versions.snapshot_hash else {
            return Err(CliError::Usage("server names no snapshot".into()));
        };
        let h: fsip_protocol::Sha256Hash = hash
            .parse()
            .map_err(|_| CliError::Usage(format!("Snapshot-Hash {hash}")))?;
        let bytes = client
            .fetch_public(
                &info.public_url,
                &format!("{}/snapshot/{}.json", info.pub_dir, h.to_hex()),
            )
            .await?;
        if !h.matches(&bytes) {
            return Err(CliError::Usage(
                "snapshot from the server: wrong hash".into(),
            ));
        }
        let env = Envelope::from_slice(&bytes)?;
        let remote: Snapshot = serde_json::from_slice(&env.payload_bytes()?)
            .map_err(crate::error::json_err("snapshot"))?;
        match state.snapshot.as_mut() {
            Some(s)
                if s.root.nodes == remote.nodes
                    && s.root.files == remote.files
                    && s.root.fanout == remote.fanout =>
            {
                s.root = remote;
                s.file_hash = h;
                // Never reuse: the next state gets a new version.
                s.signed_by = KeyId::from_public_key(&[0u8; 32]);
                changed = true;
            }
            _ => {
                return Err(CliError::Usage(format!(
                    "the server has snapshot v{} with different content than this project (v{local_v}); \
                     was it published from another machine? Take over the project from there first",
                    info.versions.snapshot
                )));
            }
        }
    }
    if changed {
        fsutil::write_json_pretty(&p.state_path(), &state)?;
    }
    Ok(changed)
}

/// Publishes locally and uploads.
pub async fn push(
    p: &Project,
    client: Arc<AdminClient>,
    opts: PushOptions,
    pw: &mut Passphrases,
) -> Result<PushOutcome> {
    push_with(p, client, opts, pw, &publish::SourceOverrides::default()).await
}

/// Like [`push`], with replaced templates (selective publishing).
pub async fn push_with(
    p: &Project,
    client: Arc<AdminClient>,
    opts: PushOptions,
    pw: &mut Passphrases,
    ov: &publish::SourceOverrides,
) -> Result<PushOutcome> {
    let info = client.info().await?;
    check_server(p, &info)?;
    sync_from_server(p, &client, &info).await?;
    let out = opts.out.clone().unwrap_or_else(|| default_out(p));
    let local = publish::run_with(p, &out, PublishOptions::DEFAULT, pw, ov)?;
    let state = publish::load_state(p)?;
    let snapshot = state.snapshot.as_ref().map(|s| s.file_hash);
    let remote = fsip_admin::client::push_dir(
        client.clone(),
        &out,
        WireOptions {
            dry_run: opts.dry_run,
            snapshot,
            parallel: 4,
            progress: opts.progress,
        },
    )
    .await?;
    // Level "server": area keys go to the server (it hands them out only with an active
    // entitlement). Never into logs.
    if !opts.dry_run {
        let access = crate::access::AccessFile::load(p)?;
        for sp in access
            .spaces
            .iter()
            .filter(|s| s.tier == crate::access::Tier::Server)
        {
            let sec = crate::access::load_secrets(p, &sp.id, pw)?;
            let keys = sec
                .keys
                .iter()
                .map(|(e, k)| fsip_protocol::spaces::EpochKey {
                    epoch: *e,
                    key: k.clone(),
                })
                .collect();
            client
                .put_space_keys(&sp.id, &fsip_admin::proto::SpaceKeysPut { keys })
                .await?;
        }
    }
    Ok(PushOutcome { local, remote })
}

/// Adds the server's online keys to the root (new root version) and
/// switches `[online]` in `fsip.toml`. Needs the root keys.
pub fn trust_server_keys(
    p: &mut Project,
    info: &Info,
    pw: &mut Passphrases,
) -> Result<Vec<String>> {
    let mut done = Vec::new();
    for k in &info.online {
        let entry = fsip_protocol::PublicKeyEntry {
            alg: "ed25519".into(),
            public: k.public.clone(),
        };
        if let Some(v) = crate::commands::keys::add_role_key(p, &k.role, &entry, pw)? {
            done.push(format!("{} → root v{v}", k.role));
        }
        match k.role.as_str() {
            "timestamp" => p.config.online.timestamp = OnlineSigner::Server,
            "snapshot" => p.config.online.snapshot = OnlineSigner::Server,
            _ => {}
        }
    }
    p.config.save(&p.path(Project::CONFIG))?;
    Ok(done)
}
