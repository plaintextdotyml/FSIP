//! Content: chunks, release manifests with parts, license keys.

use std::collections::BTreeMap;
use std::ffi::c_char;

use fsip_delivery::InstallPlan;
use fsip_delivery::chunk::EncryptWith;
use fsip_delivery::keys::ContentKey;
use fsip_protocol::manifest::{ManifestEntry, file_bucket};
use fsip_protocol::{
    ChunkEncoding, ItemId, KnownEntry, ManifestPart, OpenTagged, PartRef, ReleaseManifest,
    Sha256Hash,
};

use crate::common::{from_json, parse_server_id};
use crate::handle::{self, impl_handle};
use crate::mem::{self, FsipBuffer};
use crate::status::{self, FfiError, FsipStatus};

/// Encodes a chunk (≤ 16 MiB): `encoding` = `identity`, `zstd` or
/// `zstd+aes256gcm` (then `item_id`, `key_id` and a 32-byte `key` are required; AAD
/// `fsip chunk v1|<item>|<key_id>`). Writes the chunk object for the manifest
/// (JSON) and the bytes to store (`{chunks}/<hex>`). Thread-safe.
///
/// # Safety
/// Pointers as documented (`item_id`, `key_id`, `key` NULL without encryption);
/// free the outputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_chunk_encode(
    plain: *const u8,
    len: usize,
    encoding: *const c_char,
    item_id: *const c_char,
    key_id: *const c_char,
    key: *const u8,
    key_len: usize,
    out_chunk_json: *mut *mut c_char,
    out_stored: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe {
        mem::reset_string(out_chunk_json);
        mem::reset_buffer(out_stored);
    }
    status::run(|| {
        // SAFETY: see function docs.
        let (p, enc, item, kid) = unsafe {
            (
                mem::bytes(plain, len, "plain")?,
                mem::string(encoding, "encoding")?,
                mem::opt_string(item_id, "item_id")?,
                mem::opt_string(key_id, "key_id")?,
            )
        };
        let encoding: ChunkEncoding = serde_json::from_value(serde_json::json!(enc))?;
        let (chunk, stored) = match &encoding {
            ChunkEncoding::ZstdAes256Gcm => {
                let (item, kid) = item
                    .zip(kid)
                    .ok_or_else(|| FfiError::new(FsipStatus::ErrNull, "item_id/key_id missing"))?;
                // SAFETY: see function docs.
                let k = ContentKey::from_bytes(unsafe { mem::key32(key, key_len, "key") }?);
                let item = ItemId::new(item);
                fsip_delivery::encode_chunk(
                    p,
                    encoding.clone(),
                    Some(EncryptWith {
                        item: &item,
                        key_id: kid,
                        key: &k,
                    }),
                    3,
                )?
            }
            ChunkEncoding::Identity | ChunkEncoding::Zstd => {
                if !key.is_null() || key_len != 0 {
                    return Err(FfiError::arg("key only with zstd+aes256gcm"));
                }
                fsip_delivery::encode_chunk(p, encoding.clone(), None, 3)?
            }
            other => {
                return Err(FfiError::new(
                    FsipStatus::ErrUnsupported,
                    format!("encoding {other}"),
                ));
            }
        };
        // SAFETY: see function docs.
        unsafe {
            mem::write_json(out_chunk_json, &chunk)?;
            mem::write_buffer(out_stored, stored)
        }
    })
}

pub(crate) struct BuiltRelease {
    head: Vec<u8>,
    parts: Vec<(PartRef, Vec<u8>)>,
}

/// Built release manifest with parts (opaque, immutable, thread-safe).
pub struct FsipReleaseBuild {
    magic: u64,
    pub(crate) inner: BuiltRelease,
}

impl_handle!(FsipReleaseBuild, BuiltRelease, 0x4653_4950_5242_4c44);

/// Builds a release manifest head and its parts. `head_json`: head without
/// `parts`/`size` (`item`, `seq`, `target`, optional `launch`, `install_steps`,
/// `license_wrapped_keys` …). `entries_json`: list of entries
/// (`{"type": "file", "path", "size", "exec", "chunks": [...]}` with chunks from
/// `fsip_chunk_encode`, `{"type": "symlink", "path", "target"}`). The library
/// distributes the entries into buckets, computes `size` and checks the result like a
/// client (paths, sizes, structure rules). Sign with `fsip_sign("manifest", …)`.
///
/// # Safety
/// Pointers as documented; free `out` with `fsip_release_build_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_release_build(
    head_json: *const c_char,
    entries_json: *const c_char,
    out: *mut *mut FsipReleaseBuild,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let (hj, ej) = unsafe {
            (
                mem::string(head_json, "head_json")?,
                mem::string(entries_json, "entries_json")?,
            )
        };
        let mut v: serde_json::Value = from_json(hj, "head_json")?;
        let obj = v
            .as_object_mut()
            .ok_or_else(|| FfiError::parse("head_json: expected an object"))?;
        obj.insert("parts".into(), serde_json::json!([]));
        obj.insert("size".into(), serde_json::json!(0));
        let mut head: ReleaseManifest = serde_json::from_value(v)?;
        let entries: Vec<ManifestEntry> = from_json(ej, "entries_json")?;
        let mut buckets: BTreeMap<u8, Vec<ManifestEntry>> = BTreeMap::new();
        let mut size = 0u64;
        for e in entries {
            let OpenTagged::Known(k) = &e else {
                return Err(FfiError::new(
                    FsipStatus::ErrUnsupported,
                    "unknown entry type",
                ));
            };
            if let KnownEntry::File { size: s, .. } = k {
                size = size
                    .checked_add(*s)
                    .ok_or_else(|| FfiError::arg("total size too large"))?;
            }
            buckets.entry(file_bucket(k.path())).or_default().push(e);
        }
        let mut parts = Vec::with_capacity(buckets.len());
        let mut part_values = Vec::with_capacity(buckets.len());
        for (bucket, files) in buckets {
            let part = ManifestPart { files };
            let bytes = serde_json::to_vec(&part)?;
            let r = PartRef {
                hash: Sha256Hash::of(&bytes),
                bucket,
            };
            head.parts.push(r);
            part_values.push(part);
            parts.push((r, bytes));
        }
        head.size = size;
        head.validate_structure()?;
        // Like a client: path rules, duplicate paths, sizes vs. chunks.
        InstallPlan::from_parts(&head, &part_values)?;
        let h = FsipReleaseBuild::new_handle(BuiltRelease {
            head: serde_json::to_vec(&head)?,
            parts,
        });
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

/// Frees a built release and sets `*b` to NULL.
///
/// # Safety
/// `b` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_release_build_free(b: *mut *mut FsipReleaseBuild) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(b) });
}

/// Head payload (for signing) and number of parts.
///
/// # Safety
/// Pointers as documented; free `out_head`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_release_build_head(
    b: *const FsipReleaseBuild,
    out_head: *mut FsipBuffer,
    out_part_count: *mut usize,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_head) };
    status::run(|| {
        // SAFETY: see function docs.
        let r = unsafe { handle::get(b) }?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_out(out_part_count, r.inner.parts.len(), "out_part_count")?;
            mem::write_buffer(out_head, r.inner.head.clone())
        }
    })
}

/// Part `i`: hash (file name `{pub}/manifests/<hex>.json`) and bytes.
///
/// # Safety
/// Pointers as documented; free the outputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_release_build_part(
    b: *const FsipReleaseBuild,
    i: usize,
    out_hash: *mut *mut c_char,
    out_bytes: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe {
        mem::reset_string(out_hash);
        mem::reset_buffer(out_bytes);
    }
    status::run(|| {
        // SAFETY: see function docs.
        let r = unsafe { handle::get(b) }?;
        let (p, bytes) = r
            .inner
            .parts
            .get(i)
            .ok_or_else(|| FfiError::arg(format!("part {i} does not exist")))?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_string(out_hash, p.hash.to_string())?;
            mem::write_buffer(out_bytes, bytes.clone())
        }
    })
}

/// Wraps a content key for a license key (selling without a backend,
/// spec §8): KEK = HKDF(license key, server ID, item), AES-256-GCM with a random nonce.
/// Writes an entry for `license_wrapped_keys` (JSON). Thread-safe.
///
/// # Safety
/// Pointers as documented; free `out_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_license_wrap(
    license_key: *const c_char,
    server_id: *const c_char,
    item_id: *const c_char,
    key_id: *const c_char,
    content_key: *const u8,
    content_key_len: usize,
    out_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let (lk, sid, item, kid, ck) = unsafe {
            (
                mem::string(license_key, "license_key")?,
                mem::string(server_id, "server_id")?,
                mem::string(item_id, "item_id")?,
                mem::string(key_id, "key_id")?,
                mem::key32(content_key, content_key_len, "content_key")?,
            )
        };
        if fsip_delivery::license::normalize_license_key(lk).len() < 16 {
            return Err(FfiError::new(
                FsipStatus::ErrKey,
                "license key too short (at least 16 characters without separators)",
            ));
        }
        let kek = fsip_delivery::license::derive_license_kek(
            lk,
            &parse_server_id(sid)?,
            &ItemId::new(item),
        )?;
        let w = fsip_delivery::license::wrap_content_key_random(
            &kek,
            kid,
            &ContentKey::from_bytes(ck),
        )?;
        // SAFETY: see function docs.
        unsafe { mem::write_json(out_json, &w) }
    })
}
