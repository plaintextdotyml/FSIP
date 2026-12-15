//! Updates in a fixed order, accepting new state only on success (spec §4, client guide §2).

use fsip_protocol::{
    EntitlementsHead, FileRef, PayloadKind, ServerManifest, Snapshot, Timestamp, UtcTime,
};
use serde::de::DeserializeOwned;

use crate::error::{Result, TrustError};
use crate::root::TrustedRoot;
use crate::secure_time::{Clock, SecureNow, ServerTimeReport};
use crate::state::ServerTrustState;
use crate::verify::{
    EntitlementBinding, ReleaseBinding, VerifiedManifest, verify_entitlements_head,
    verify_release_manifest, verify_server_manifest, verify_snapshot, verify_target,
    verify_timestamp_unchecked_expiry,
};

/// Result of the timestamp check.
#[derive(Debug, Clone)]
pub struct VerifiedTimestamp {
    /// Content.
    pub timestamp: Timestamp,
    /// Clock notices (if `server_time` is present).
    pub time_report: Option<ServerTimeReport>,
}

/// Verifier for one server: holds the verified root and the stored state.
///
/// Every method verifies completely and accepts new values **only on success**.
/// If a step fails, the last verified state is kept (spec §4).
///
/// Order per spec §4: [`update_root`](Self::update_root) →
/// [`verify_timestamp`](Self::verify_timestamp) → [`verify_snapshot`](Self::verify_snapshot)
/// → [`verify_target`](Self::verify_target) / [`verify_release_manifest`](Self::verify_release_manifest)
/// → chunks (`fsip-delivery`).
#[derive(Debug, Clone)]
pub struct ServerVerifier<C: Clock> {
    root: TrustedRoot,
    state: ServerTrustState,
    clock: C,
}

impl<C: Clock> ServerVerifier<C> {
    /// New verifier from a verified root and stored state.
    pub fn new(root: TrustedRoot, state: ServerTrustState, clock: C) -> Self {
        Self { root, state, clock }
    }

    /// Verified root.
    pub fn root(&self) -> &TrustedRoot {
        &self.root
    }

    /// Stored state (persist after every change).
    pub fn state(&self) -> &ServerTrustState {
        &self.state
    }

    /// Secured time now (records the local time, spec §4).
    pub fn now(&mut self) -> SecureNow {
        let local = self.clock.now_unix();
        self.state.time.observe(local)
    }

    /// Step 1: apply a new root version.
    pub fn update_root(&mut self, next_file: &[u8]) -> Result<()> {
        self.root = self.root.update(next_file)?;
        Ok(())
    }

    /// Verifies the server manifest at address `host[:port]`.
    pub fn verify_server_manifest(
        &mut self,
        file: &[u8],
        host: &str,
        port: Option<u16>,
    ) -> Result<ServerManifest> {
        let now = self.now().now;
        let m = verify_server_manifest(
            &self.root,
            file,
            host,
            port,
            self.state.server_manifest_version,
            now,
        )?;
        self.state.server_manifest_version = Some(m.version);
        Ok(m)
    }

    /// Step 2: timestamp. Takes `server_time` for the secured time.
    pub fn verify_timestamp(&mut self, file: &[u8]) -> Result<VerifiedTimestamp> {
        let ts = verify_timestamp_unchecked_expiry(&self.root, file, self.state.timestamp_version)?;
        let local = self.clock.now_unix();
        let mut time = self.state.time;
        let report = ts.server_time.map(|st| time.accept_server_time(st, local));
        let now = time.observe(local).now;
        if now >= ts.expires {
            return Err(TrustError::Expired {
                what: "timestamp",
                expires: ts.expires,
                now,
            });
        }
        self.root.ensure_not_expired(now)?;
        self.state.time = time;
        self.state.timestamp_version = Some(ts.version);
        Ok(VerifiedTimestamp {
            timestamp: ts,
            time_report: report,
        })
    }

    /// Step 3: snapshot root, bound to the verified timestamp.
    pub fn verify_snapshot(&mut self, file: &[u8], timestamp: &Timestamp) -> Result<Snapshot> {
        let now = self.now().now;
        let snap = verify_snapshot(
            &self.root,
            file,
            &timestamp.snapshot,
            self.state.snapshot_version,
            now,
        )?;
        self.state.snapshot_version = Some(snap.version);
        Ok(snap)
    }

    /// Step 4: a `targets` file with a logical name and a reference from the snapshot.
    pub fn verify_target<T: DeserializeOwned>(
        &mut self,
        name: &str,
        file: &[u8],
        kind: PayloadKind,
        from_snapshot: &FileRef,
    ) -> Result<T> {
        let prev = self.state.file_versions.get(name).copied();
        let v = verify_target(&self.root, file, kind, from_snapshot, prev)?;
        self.state
            .record_file_version(name, from_snapshot.version)?;
        Ok(v)
    }

    /// Release manifest head incl. delegation and `seq` monotonicity per channel (spec §7).
    pub fn verify_release_manifest(
        &mut self,
        file: &[u8],
        binding: &ReleaseBinding,
        channel: &str,
    ) -> Result<VerifiedManifest> {
        self.state
            .check_seq(binding.item.as_str(), channel, binding.seq)?;
        let m = verify_release_manifest(&self.root, file, binding)?;
        self.state
            .record_seq(binding.item.as_str(), channel, binding.seq)?;
        Ok(m)
    }

    /// Entitlements head with `revision` monotonicity (spec §8).
    pub fn verify_entitlements(
        &mut self,
        file: &[u8],
        binding: &EntitlementBinding,
    ) -> Result<EntitlementsHead> {
        let head =
            verify_entitlements_head(&self.root, file, binding, self.state.entitlements_revision)?;
        self.state.entitlements_revision = Some(head.revision);
        Ok(head)
    }

    /// May new downloads start? Only with a valid timestamp, snapshot and root (spec §4).
    pub fn downloads_allowed(&mut self, ts: &Timestamp, snap: &Snapshot) -> Result<()> {
        let now: UtcTime = self.now().now;
        self.root.ensure_not_expired(now)?;
        if now >= ts.expires {
            return Err(TrustError::Expired {
                what: "timestamp",
                expires: ts.expires,
                now,
            });
        }
        if now >= snap.expires {
            return Err(TrustError::Expired {
                what: "snapshot",
                expires: snap.expires,
                now,
            });
        }
        Ok(())
    }
}
