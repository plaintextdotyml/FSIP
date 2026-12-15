//! Role checks of individual files (spec §4 "Updating", §7, §8).
//!
//! All functions are pure: they receive the stored maximums and the
//! secured time and change nothing. [`crate::ServerVerifier`] provides the fixed-order
//! flow that accepts new state only on success.

use fsip_protocol::{
    Arch, Attestation, Cnf, EntitlementsHead, Envelope, FileRef, ItemId, KeysFile, Os, PayloadKind,
    ReleaseManifest, ServerId, ServerManifest, Sha256Hash, Snapshot, Timestamp, UtcTime,
    limits::MAX_MANIFEST_BYTES, misc::IN_TOTO_STATEMENT_V1, payload_type,
};
use serde::de::DeserializeOwned;

use crate::dsse::{KeySet, check_payload_type, verify_envelope};
use crate::error::{Result, TrustError};
use crate::root::TrustedRoot;
use crate::state::check_not_lower;

/// Checks the hash of the served bytes.
pub fn check_hash(what: &'static str, bytes: &[u8], expected: &Sha256Hash) -> Result<()> {
    if !expected.matches(bytes) {
        return Err(TrustError::HashMismatch {
            what,
            expected: *expected,
            actual: Sha256Hash::of(bytes),
        });
    }
    Ok(())
}

fn parse<T: DeserializeOwned>(payload: &[u8]) -> Result<T> {
    Ok(serde_json::from_slice(payload).map_err(fsip_protocol::ProtocolError::from)?)
}

fn not_expired(what: &'static str, expires: UtcTime, now: UtcTime) -> Result<()> {
    if now >= expires {
        return Err(TrustError::Expired { what, expires, now });
    }
    Ok(())
}

/// Verifies a signed file against the role of its kind and reads the content.
pub fn verify_signed<T: DeserializeOwned>(
    root: &TrustedRoot,
    file: &[u8],
    kind: PayloadKind,
) -> Result<T> {
    let env = Envelope::from_slice(file)?;
    let keys = root.role_for(kind)?;
    let payload = verify_envelope(&env, kind.media_type(), &keys)?;
    parse(&payload)
}

/// Server manifest (spec §4): role `targets`, `id` = server ID of the root, address in
/// `origins`, `version` not lower than stored; `expires` is ignored (spec §13.6).
pub fn verify_server_manifest(
    root: &TrustedRoot,
    file: &[u8],
    host: &str,
    port: Option<u16>,
    prev_version: Option<u64>,
    now: UtcTime,
) -> Result<ServerManifest> {
    let m: ServerManifest = verify_signed(root, file, PayloadKind::Server)?;
    if m.id != root.server_id() {
        return Err(TrustError::ServerIdMismatch {
            expected: root.server_id(),
            actual: m.id,
        });
    }
    root.check_origin(host, port)?;
    check_not_lower("server-manifest", prev_version, m.version)?;
    // Spec §13.6: like all `targets` files the server manifest has no `expires`
    // of its own; if one is present it is ignored (the timestamp ensures freshness).
    let _ = now;
    Ok(m)
}

/// Timestamp (spec §4): role `timestamp`, `version` not lower, not expired.
pub fn verify_timestamp(
    root: &TrustedRoot,
    file: &[u8],
    prev_version: Option<u64>,
    now: UtcTime,
) -> Result<Timestamp> {
    let ts = verify_timestamp_unchecked_expiry(root, file, prev_version)?;
    not_expired("timestamp", ts.expires, now)?;
    Ok(ts)
}

/// Like [`verify_timestamp`], but without the expiry check (for the secured time,
/// which may only take `server_time` after the signature check).
pub fn verify_timestamp_unchecked_expiry(
    root: &TrustedRoot,
    file: &[u8],
    prev_version: Option<u64>,
) -> Result<Timestamp> {
    let ts: Timestamp = verify_signed(root, file, PayloadKind::Timestamp)?;
    check_not_lower("timestamp", prev_version, ts.version)?;
    Ok(ts)
}

/// Snapshot root (spec §4): hash as in the timestamp, role `snapshot`, `version` not
/// lower, not expired, structural rules; `version` equals `timestamp.snapshot.version` (spec §13).
pub fn verify_snapshot(
    root: &TrustedRoot,
    file: &[u8],
    from_timestamp: &FileRef,
    prev_version: Option<u64>,
    now: UtcTime,
) -> Result<Snapshot> {
    check_hash("snapshot", file, &from_timestamp.hash)?;
    let snap: Snapshot = verify_signed(root, file, PayloadKind::Snapshot)?;
    snap.validate_structure()?;
    // Spec §13: timestamp.snapshot.version MUST equal the root's version.
    if snap.version != from_timestamp.version {
        return Err(TrustError::Binding(format!(
            "timestamp names snapshot version {}, root has {}",
            from_timestamp.version, snap.version
        )));
    }
    check_not_lower("snapshot", prev_version, snap.version)?;
    not_expired("snapshot", snap.expires, now)?;
    // The public snapshot carries neither `realm` nor `space` (spec §6).
    check_scope(&snap, &SnapshotScope::Public)?;
    Ok(snap)
}

/// Tree a snapshot root must belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotScope {
    /// Public tree under `{pub}`.
    Public,
    /// Members area (`realms@1`, `members` only).
    Realm(String),
    /// Access area (`spaces@1`).
    Space(String),
}

impl SnapshotScope {
    fn describe(realm: Option<&str>, space: Option<&str>) -> String {
        match (realm, space) {
            (Some(r), _) => format!("realm {r}"),
            (None, Some(s)) => format!("space {s}"),
            (None, None) => "public".into(),
        }
    }
}

fn check_scope(snap: &Snapshot, want: &SnapshotScope) -> Result<()> {
    let ok = match want {
        SnapshotScope::Public => snap.realm.is_none() && snap.space.is_none(),
        SnapshotScope::Realm(r) => snap.realm.as_deref() == Some(r) && snap.space.is_none(),
        SnapshotScope::Space(s) => snap.space.as_deref() == Some(s) && snap.realm.is_none(),
    };
    if ok {
        return Ok(());
    }
    Err(TrustError::Scope {
        expected: match want {
            SnapshotScope::Public => "public".into(),
            SnapshotScope::Realm(r) => format!("realm {r}"),
            SnapshotScope::Space(s) => format!("space {s}"),
        },
        found: SnapshotScope::describe(snap.realm.as_deref(), snap.space.as_deref()),
    })
}

/// Snapshot root of an area (`realms@1` spec §4 step 5, `spaces@1` spec §6.3/4): hash
/// and version as in the pointer, role `snapshot`, `realm`/`space` equal to the expected
/// area, version not lower than stored for this area, not expired.
pub fn verify_scoped_snapshot(
    root: &TrustedRoot,
    file: &[u8],
    pointer: &FileRef,
    scope: &SnapshotScope,
    prev_version: Option<u64>,
    now: UtcTime,
) -> Result<Snapshot> {
    check_hash("snapshot", file, &pointer.hash)?;
    let snap: Snapshot = verify_signed(root, file, PayloadKind::Snapshot)?;
    snap.validate_structure()?;
    check_scope(&snap, scope)?;
    if snap.version != pointer.version {
        return Err(TrustError::Binding(format!(
            "pointer names snapshot version {}, root has {}",
            pointer.version, snap.version
        )));
    }
    check_not_lower("snapshot", prev_version, snap.version)?;
    not_expired("snapshot", snap.expires, now)?;
    Ok(snap)
}

/// Pointer to `members` from `GET {me}/realm-pointer` (role `timestamp`, not expired,
/// `realm` = `members`).
pub fn verify_realm_pointer(
    root: &TrustedRoot,
    file: &[u8],
    now: UtcTime,
) -> Result<fsip_protocol::spaces::RealmPointer> {
    let p: fsip_protocol::spaces::RealmPointer =
        verify_signed(root, file, PayloadKind::RealmPointer)?;
    if p.realm != fsip_protocol::spaces::MEMBERS {
        return Err(TrustError::Scope {
            expected: "realm members".into(),
            found: format!("realm {}", p.realm),
        });
    }
    not_expired("realm-pointer", p.expires, now)?;
    Ok(p)
}

/// Pointer to an access area (role `timestamp`, `space` as requested, not
/// expired, snapshot version not lower than stored).
pub fn verify_space_pointer(
    root: &TrustedRoot,
    file: &[u8],
    space: &str,
    prev_version: Option<u64>,
    now: UtcTime,
) -> Result<fsip_protocol::spaces::SpacePointer> {
    let p: fsip_protocol::spaces::SpacePointer =
        verify_signed(root, file, PayloadKind::SpacePointer)?;
    p.validate()?;
    if p.space != space {
        return Err(TrustError::Scope {
            expected: format!("space {space}"),
            found: format!("space {}", p.space),
        });
    }
    check_not_lower("space-pointer", prev_version, p.snapshot.version)?;
    not_expired("space-pointer", p.expires, now)?;
    Ok(p)
}

/// Area key from an entitlement (role `entitlements`, binding like content keys,
/// area as requested).
pub fn verify_space_keys(
    root: &TrustedRoot,
    file: &[u8],
    space: &str,
    binding: &EntitlementBinding,
) -> Result<fsip_protocol::spaces::SpaceKeysFile> {
    let k: fsip_protocol::spaces::SpaceKeysFile =
        verify_signed(root, file, PayloadKind::SpaceKeys)?;
    check_binding(&k.aud, &k.sub, k.cnf.as_ref(), binding)?;
    if k.space != space {
        return Err(TrustError::Binding(format!(
            "key for {} instead of {space}",
            k.space
        )));
    }
    Ok(k)
}

/// `targets` file (catalog, product page, release list, layout, translations,
/// search data): hash as in the snapshot AND signature by `targets`; version from the
/// snapshot not lower than stored.
pub fn verify_target<T: DeserializeOwned>(
    root: &TrustedRoot,
    file: &[u8],
    kind: PayloadKind,
    from_snapshot: &FileRef,
    prev_version: Option<u64>,
) -> Result<T> {
    if kind.role() != Some(fsip_protocol::RoleName::Targets) || kind == PayloadKind::Server {
        return Err(TrustError::PayloadType {
            expected: "targets file from the snapshot".into(),
            found: kind.media_type().into(),
        });
    }
    check_hash("targets file", file, &from_snapshot.hash)?;
    check_not_lower("targets file", prev_version, from_snapshot.version)?;
    verify_signed(root, file, kind)
}

/// Release list entry a manifest head must match (spec §7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseBinding {
    /// Content of the release list.
    pub item: ItemId,
    /// `seq` of the release.
    pub seq: u64,
    /// Operating system of the target.
    pub os: Os,
    /// Architecture of the target.
    pub arch: Arch,
    /// Hash from `targets[].manifest`.
    pub manifest_hash: Sha256Hash,
}

/// Result of the manifest check.
#[derive(Debug, Clone)]
pub struct VerifiedManifest {
    /// Head.
    pub manifest: ReleaseManifest,
    /// Name of the delegation, if the publisher co-signed.
    pub publisher: Option<String>,
}

/// Release manifest head (spec §4, §7): hash from the release list, ≤ 16 MiB,
/// role `targets`; with a delegation also the publisher's threshold.
/// `item`, `seq` and `target` MUST match the release list entry
/// (required by the spec for delegations; always checked here).
pub fn verify_release_manifest(
    root: &TrustedRoot,
    file: &[u8],
    binding: &ReleaseBinding,
) -> Result<VerifiedManifest> {
    if file.len() > MAX_MANIFEST_BYTES {
        return Err(fsip_protocol::ProtocolError::TooLarge {
            size: file.len(),
            limit: MAX_MANIFEST_BYTES,
        }
        .into());
    }
    check_hash("release-manifest", file, &binding.manifest_hash)?;
    let env = Envelope::from_slice(file)?;
    let targets = root.role_for(PayloadKind::Manifest)?;
    let payload = verify_envelope(&env, payload_type::MANIFEST, &targets)?;
    let manifest: ReleaseManifest = parse(&payload)?;
    manifest.validate_structure()?;

    if manifest.item != binding.item || manifest.seq != binding.seq {
        return Err(TrustError::Binding(format!(
            "manifest names {}@{}, release list {}@{}",
            manifest.item, manifest.seq, binding.item, binding.seq
        )));
    }
    if manifest.target.os != binding.os || manifest.target.arch != binding.arch {
        return Err(TrustError::Binding(format!(
            "manifest target {}/{} does not match {}/{}",
            manifest.target.os, manifest.target.arch, binding.os, binding.arch
        )));
    }
    let publisher = match root.delegation_for(&manifest.item)? {
        Some((d, keys)) => {
            keys.verify_threshold(&env)?;
            Some(d.name.clone())
        }
        None => None,
    };
    Ok(VerifiedManifest {
        manifest,
        publisher,
    })
}

/// Expected binding of an entitlements head or key file (spec §8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntitlementBinding {
    /// Server-ID (`aud`).
    pub server_id: ServerId,
    /// Expected `sub` (from the session), `None` = take it on the first fetch.
    pub sub: Option<String>,
    /// Expected device binding; `None` for `api_key`.
    pub cnf: Option<Cnf>,
}

fn check_binding(
    aud: &ServerId,
    sub: &str,
    cnf: Option<&Cnf>,
    b: &EntitlementBinding,
) -> Result<()> {
    if *aud != b.server_id {
        return Err(TrustError::Binding(format!("foreign aud {aud}")));
    }
    if let Some(expected) = &b.sub {
        if expected != sub {
            return Err(TrustError::Binding("foreign sub".into()));
        }
    }
    if let Some(expected) = &b.cnf {
        let got = cnf.ok_or_else(|| TrustError::Binding("cnf missing".into()))?;
        let jkt_ok = expected.jkt.is_none() || expected.jkt == got.jkt;
        let x5t_ok = expected.x5t_s256.is_none() || expected.x5t_s256 == got.x5t_s256;
        if !(jkt_ok && x5t_ok) {
            return Err(TrustError::Binding("foreign device key (cnf)".into()));
        }
    }
    Ok(())
}

/// Entitlements head (spec §8): role `entitlements`, binding to `aud`/`sub`/`cnf`,
/// `revision` not lower than stored. The caller checks expiry via
/// `expires` (refetch) or `offline_until` (see [`crate::secure_time::offline_valid`]).
pub fn verify_entitlements_head(
    root: &TrustedRoot,
    file: &[u8],
    binding: &EntitlementBinding,
    prev_revision: Option<u64>,
) -> Result<EntitlementsHead> {
    let head: EntitlementsHead = verify_signed(root, file, PayloadKind::Entitlements)?;
    check_binding(&head.aud, &head.sub, head.cnf.as_ref(), binding)?;
    check_not_lower("entitlements.revision", prev_revision, head.revision)?;
    Ok(head)
}

/// Key file `GET {me}/keys/{item}` (spec §8): role `entitlements`, same binding,
/// the item must match.
pub fn verify_keys_file(
    root: &TrustedRoot,
    file: &[u8],
    item: &ItemId,
    binding: &EntitlementBinding,
) -> Result<KeysFile> {
    let keys: KeysFile = verify_signed(root, file, PayloadKind::Keys)?;
    check_binding(&keys.aud, &keys.sub, keys.cnf.as_ref(), binding)?;
    if &keys.item != item {
        return Err(TrustError::Binding(format!(
            "key for {} instead of {item}",
            keys.item
        )));
    }
    Ok(keys)
}

/// Attestation (spec §11): in-toto envelope signed by an auditor that the client
/// trusts via its own list or the policy; not expired. The caller checks
/// the revocation list.
pub fn verify_attestation(file: &[u8], issuer: &KeySet, now: UtcTime) -> Result<Attestation> {
    let env = Envelope::from_slice(file)?;
    check_payload_type(&env, payload_type::IN_TOTO)?;
    let payload = issuer.verify_threshold(&env)?;
    let att: Attestation = parse(&payload)?;
    if att.statement_type != IN_TOTO_STATEMENT_V1 {
        return Err(
            fsip_protocol::ProtocolError::Invalid("not an in-toto Statement v1".into()).into(),
        );
    }
    not_expired("attestation", att.predicate.expires, now)?;
    Ok(att)
}
