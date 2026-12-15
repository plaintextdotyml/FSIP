//! Signing (DSSE) with a structure check before signing.

use std::ffi::c_char;

use fsip_protocol::{
    CatalogPart, EntitlementsHead, Envelope, Item, KeysFile, Layout, PayloadKind, ReleaseList,
    ReleaseManifest, Root, SearchIndex, ServerId, ServerManifest, Snapshot, Strings, Timestamp,
};
use fsip_trust::sign::sign_bytes;

use super::keys::{FsipKeyPair, keypairs};
use crate::handle;
use crate::mem::{self, FsipBuffer};
use crate::status::{self, FfiError, FfiResult, FsipStatus};

/// File kind from its short name.
pub(crate) fn kind_of(name: &str) -> FfiResult<PayloadKind> {
    Ok(match name {
        "server" => PayloadKind::Server,
        "root" => PayloadKind::Root,
        "timestamp" => PayloadKind::Timestamp,
        "snapshot" => PayloadKind::Snapshot,
        "catalog" => PayloadKind::Catalog,
        "item" => PayloadKind::Item,
        "releases" => PayloadKind::Releases,
        "manifest" => PayloadKind::Manifest,
        "layout" => PayloadKind::Layout,
        "look" => PayloadKind::Look,
        "strings" => PayloadKind::Strings,
        "search-index" => PayloadKind::SearchIndex,
        "news" => PayloadKind::News,
        "post" => PayloadKind::Post,
        "entitlements" => PayloadKind::Entitlements,
        "keys" => PayloadKind::Keys,
        other => {
            return Err(FfiError::new(
                FsipStatus::ErrUnsupported,
                format!("unknown file kind {other}"),
            ));
        }
    })
}

fn parse<T: serde::de::DeserializeOwned>(p: &[u8], what: &str) -> FfiResult<T> {
    serde_json::from_slice(p).map_err(|e| FfiError::parse(format!("{what}: {e}")))
}

/// Checks a payload like a client before it is signed.
pub(crate) fn validate(kind: PayloadKind, p: &[u8]) -> FfiResult<()> {
    match kind {
        PayloadKind::Server => drop(parse::<ServerManifest>(p, "server")?),
        PayloadKind::Root => parse::<Root>(p, "root")?.validate_structure()?,
        PayloadKind::Timestamp => drop(parse::<Timestamp>(p, "timestamp")?),
        PayloadKind::Snapshot => parse::<Snapshot>(p, "snapshot")?.validate_structure()?,
        PayloadKind::Catalog => parse::<CatalogPart>(p, "catalog")?.validate_structure()?,
        PayloadKind::Item => drop(parse::<Item>(p, "item")?),
        PayloadKind::Releases => parse::<ReleaseList>(p, "releases")?.validate_structure()?,
        PayloadKind::Manifest => parse::<ReleaseManifest>(p, "manifest")?.validate_structure()?,
        PayloadKind::Layout => drop(parse::<Layout>(p, "layout")?),
        PayloadKind::Look => {
            let d = fsip_look::check_document(p);
            if d.rejected() {
                let first = d
                    .messages
                    .iter()
                    .find(|m| m.is_error())
                    .map(fsip_look::Message::line);
                return Err(FfiError::parse(format!(
                    "look: {}",
                    first.unwrap_or_default()
                )));
            }
        }
        PayloadKind::Strings => drop(parse::<Strings>(p, "strings")?),
        PayloadKind::SearchIndex => drop(parse::<SearchIndex>(p, "search-index")?),
        PayloadKind::Entitlements => drop(parse::<EntitlementsHead>(p, "entitlements")?),
        PayloadKind::Keys => drop(parse::<KeysFile>(p, "keys")?),
        _ => {
            return Err(FfiError::new(
                FsipStatus::ErrUnsupported,
                "file kind is not signed here",
            ));
        }
    }
    Ok(())
}

/// Signs a payload as a DSSE file. `kind`: `server`, `root`, `timestamp`,
/// `snapshot`, `catalog`, `item`, `releases`, `manifest`, `layout`, `strings`,
/// `search-index`, `entitlements`, `keys`. The payload is first checked as on the
/// client (type and structure rules); the bytes are signed unchanged.
/// The root defines which keys the role needs – the caller chooses them.
///
/// # Safety
/// `signers` points to `n` valid handles; free `out_file`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_sign(
    kind: *const c_char,
    payload: *const u8,
    len: usize,
    signers: *const *const FsipKeyPair,
    n: usize,
    out_file: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_file) };
    status::run(|| {
        // SAFETY: see function docs.
        let (k, p, keys) = unsafe {
            (
                kind_of(mem::string(kind, "kind")?)?,
                mem::bytes(payload, len, "payload")?,
                keypairs(signers, n)?,
            )
        };
        validate(k, p)?;
        let f = sign_bytes(k, p.to_vec(), &keys)?;
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_file, f.file) }
    })
}

/// Adds another signature to a signed file (e.g. root threshold with
/// keys in different places). The payload is checked again.
///
/// # Safety
/// Pointers as documented; free `out_file`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_sign_add(
    file: *const u8,
    len: usize,
    signer: *const FsipKeyPair,
    out_file: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_file) };
    status::run(|| {
        // SAFETY: see function docs.
        let (f, kp) = unsafe { (mem::bytes(file, len, "file")?, handle::get(signer)?) };
        let mut env = Envelope::from_slice(f)?;
        let kind = PayloadKind::ALL
            .iter()
            .copied()
            .find(|k| k.media_type() == env.payload_type)
            .ok_or_else(|| FfiError::new(FsipStatus::ErrPayloadType, "unknown payloadType"))?;
        validate(kind, &env.payload_bytes()?)?;
        let id = kp.inner.key_id().to_string();
        if env.signatures.iter().any(|s| s.keyid == id) {
            return Err(FfiError::arg("key has already signed"));
        }
        fsip_trust::add_signature(&mut env, &kp.inner)?;
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_file, env.to_vec()?) }
    })
}

/// Server ID (`sha256:<hex>` of the payload) of a signed `root/1.json`.
///
/// # Safety
/// Pointers as documented; free `out`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_root_server_id(
    root1_file: *const u8,
    len: usize,
    out: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out) };
    status::run(|| {
        // SAFETY: see function docs.
        let f = unsafe { mem::bytes(root1_file, len, "root1_file") }?;
        let env = Envelope::from_slice(f)?;
        if env.payload_type != PayloadKind::Root.media_type() {
            return Err(FfiError::new(FsipStatus::ErrPayloadType, "not a root file"));
        }
        let p = env.payload_bytes()?;
        let root: Root = parse(&p, "root")?;
        if root.version != 1 {
            return Err(FfiError::arg("server ID only from root/1.json"));
        }
        // SAFETY: see function docs.
        unsafe { mem::write_string(out, ServerId::from_root1_payload(&p).to_string()) }
    })
}
