//! The C ABI called from Rust: full client flow against a store published with the
//! ABI, attacks as in the Rust core (rollback, wrong signature,
//! mix-and-match, foreign binding, wrong license key, AAD), error paths,
//! panic freedom, DPoP/token verification and embedded server.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::{null, null_mut};

use fsip::*;

// ------------------------------------------------------------------ Helpers

fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}

#[track_caller]
fn ok(st: FsipStatus) {
    assert_eq!(st, FsipStatus::Ok, "error: {}", last_error());
}

fn last_error() -> String {
    let p = fsip_last_error();
    if p.is_null() {
        return "-".into();
    }
    // SAFETY: pointer from the library, valid until the next call.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

fn take_buf(mut b: FsipBuffer) -> Vec<u8> {
    let v = if b.data.is_null() {
        Vec::new()
    } else {
        // SAFETY: library buffer.
        unsafe { std::slice::from_raw_parts(b.data, b.len) }.to_vec()
    };
    // SAFETY: library buffer.
    unsafe { fsip_buffer_free(&raw mut b) };
    v
}

fn take_str(mut p: *mut c_char) -> String {
    assert!(!p.is_null(), "empty string: {}", last_error());
    // SAFETY: library string.
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    // SAFETY: library string.
    unsafe { fsip_string_free(&raw mut p) };
    s
}

fn keypair(seed: u8) -> *mut FsipKeyPair {
    let mut k = null_mut();
    // SAFETY: valid pointers.
    ok(unsafe { fsip_keypair_from_seed([seed; 32].as_ptr(), 32, &raw mut k) });
    k
}

fn public_b64(k: *const FsipKeyPair) -> String {
    let (mut id, mut p) = (null_mut(), null_mut());
    // SAFETY: valid pointers.
    ok(unsafe { fsip_keypair_public(k, &raw mut id, &raw mut p) });
    take_str(id);
    take_str(p)
}

fn sign(kind: &str, payload: &[u8], keys: &[*mut FsipKeyPair]) -> Result<Vec<u8>, FsipStatus> {
    let ks: Vec<*const FsipKeyPair> = keys.iter().map(|k| k.cast_const()).collect();
    let mut out = FsipBuffer::empty();
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_sign(
            c(kind).as_ptr(),
            payload.as_ptr(),
            payload.len(),
            ks.as_ptr(),
            ks.len(),
            &raw mut out,
        )
    };
    if st == FsipStatus::Ok {
        Ok(take_buf(out))
    } else {
        Err(st)
    }
}

fn sha(b: &[u8]) -> String {
    let mut p = null_mut();
    // SAFETY: valid pointers.
    ok(unsafe { fsip_sha256(b.as_ptr(), b.len(), &raw mut p) });
    take_str(p)
}

fn hex(h: &str) -> &str {
    h.trim_start_matches("sha256:")
}

const ITEM: &str = "de.example.hello";
const LICENSE: &str = "ABCD-EFGH-IJKL-MNOP-QRST";
const CONTENT_KEY: [u8; 32] = [42; 32];
const TEXT: &[u8] = b"Hallo FSIP, verschluesselt!";

/// Keys of a mini store (fixed seeds so the embedded server can load the
/// `entitlements` key).
struct Keys {
    root: [*mut FsipKeyPair; 2],
    targets: *mut FsipKeyPair,
    snapshot: *mut FsipKeyPair,
    timestamp: *mut FsipKeyPair,
    entitlements: *mut FsipKeyPair,
}

impl Keys {
    fn new() -> Self {
        Self {
            root: [keypair(1), keypair(2)],
            targets: keypair(3),
            snapshot: keypair(4),
            timestamp: keypair(5),
            entitlements: keypair(6),
        }
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        for mut k in [
            self.root[0],
            self.root[1],
            self.targets,
            self.snapshot,
            self.timestamp,
            self.entitlements,
        ] {
            // SAFETY: own handles.
            unsafe { fsip_keypair_free(&raw mut k) };
        }
    }
}

/// An in-memory mini store, published only through the C ABI.
struct Store {
    keys: Keys,
    files: HashMap<String, Vec<u8>>,
    server_id: String,
    head_hash: String,
    chunk_json: String,
    old_files: String,
}

impl Store {
    fn put_content(&mut self, dir: &str, bytes: Vec<u8>) -> String {
        let h = sha(&bytes);
        self.files
            .insert(format!("fsip/pub/{dir}/{}.json", hex(&h)), bytes);
        h
    }

    fn new() -> Self {
        let keys = Keys::new();
        let r: Vec<String> = keys.root.iter().map(|k| public_b64(*k)).collect();
        let spec = serde_json::json!({
            "version": 1, "expires_in_secs": 31_536_000, "origins": ["store.example"],
            "roles": {
                "root": {"keys": r, "threshold": 2},
                "targets": {"keys": [public_b64(keys.targets)], "threshold": 1},
                "snapshot": {"keys": [public_b64(keys.snapshot)], "threshold": 1},
                "timestamp": {"keys": [public_b64(keys.timestamp)], "threshold": 1},
                "entitlements": {"keys": [public_b64(keys.entitlements)], "threshold": 1},
            }
        })
        .to_string();
        let mut payload = FsipBuffer::empty();
        // SAFETY: valid pointers.
        ok(unsafe { fsip_root_build(c(&spec).as_ptr(), &raw mut payload) });
        let root1 = sign("root", &take_buf(payload), &keys.root).unwrap();
        let mut sid = null_mut();
        // SAFETY: valid pointers.
        ok(unsafe { fsip_root_server_id(root1.as_ptr(), root1.len(), &raw mut sid) });
        let server_id = take_str(sid);
        let mut s = Self {
            keys,
            files: HashMap::new(),
            server_id,
            head_hash: String::new(),
            chunk_json: String::new(),
            old_files: String::new(),
        };
        s.files.insert("fsip/pub/root/1.json".into(), root1);
        let m = serde_json::json!({"fsip": ["2027-01"], "version": 1, "server": {"name": {"en": "T"}},
            "id": s.server_id, "profiles": {"core": 1}, "requires": ["core@1"]});
        let mf = sign("server", m.to_string().as_bytes(), &[s.keys.targets]).unwrap();
        s.files.insert(".well-known/fsip.json".into(), mf);
        s.publish_release();
        s.publish_snapshot(1, None);
        s
    }

    /// Encrypted chunk, release with license wrap, list, product page.
    fn publish_release(&mut self) {
        let (mut cj, mut stored) = (null_mut(), FsipBuffer::empty());
        // SAFETY: valid pointers.
        ok(unsafe {
            fsip_chunk_encode(
                TEXT.as_ptr(),
                TEXT.len(),
                c("zstd+aes256gcm").as_ptr(),
                c(ITEM).as_ptr(),
                c("k1").as_ptr(),
                CONTENT_KEY.as_ptr(),
                32,
                &raw mut cj,
                &raw mut stored,
            )
        });
        self.chunk_json = take_str(cj);
        let stored = take_buf(stored);
        self.files
            .insert(format!("fsip/chunks/{}", hex(&sha(&stored))), stored);
        let mut w = null_mut();
        // SAFETY: valid pointers.
        ok(unsafe {
            fsip_license_wrap(
                c(LICENSE).as_ptr(),
                c(&self.server_id).as_ptr(),
                c(ITEM).as_ptr(),
                c("k1").as_ptr(),
                CONTENT_KEY.as_ptr(),
                32,
                &raw mut w,
            )
        });
        let wrapped: serde_json::Value = serde_json::from_str(&take_str(w)).unwrap();
        let head = serde_json::json!({"item": ITEM, "seq": 1, "target": {"os": "linux", "arch": "x64"},
            "license_wrapped_keys": [wrapped]});
        let entries = format!(
            r#"[{{"type":"file","path":"bin/hello.txt","size":{},"chunks":[{}]}}]"#,
            TEXT.len(),
            self.chunk_json
        );
        let mut rb = null_mut();
        // SAFETY: valid pointers.
        ok(unsafe {
            fsip_release_build(
                c(&head.to_string()).as_ptr(),
                c(&entries).as_ptr(),
                &raw mut rb,
            )
        });
        let (mut hb, mut n) = (FsipBuffer::empty(), 0usize);
        // SAFETY: valid pointers.
        ok(unsafe { fsip_release_build_head(rb, &raw mut hb, &raw mut n) });
        let head_file = sign("manifest", &take_buf(hb), &[self.keys.targets]).unwrap();
        self.head_hash = self.put_content("manifests", head_file);
        for i in 0..n {
            let (mut h, mut b) = (null_mut(), FsipBuffer::empty());
            // SAFETY: valid pointers.
            ok(unsafe { fsip_release_build_part(rb, i, &raw mut h, &raw mut b) });
            let h = take_str(h);
            self.files
                .insert(format!("fsip/pub/manifests/{}.json", hex(&h)), take_buf(b));
        }
        // SAFETY: own handle.
        unsafe { fsip_release_build_free(&raw mut rb) };
    }

    fn publish_snapshot(&mut self, version: u64, delta_from: Option<(u64, &str)>) {
        let rl = serde_json::json!({"item": ITEM, "version": version, "default_channel": "stable",
            "releases": [{"seq": 1, "version": "1.0.0",
            "targets": [{"os": "linux", "arch": "x64", "manifest": self.head_hash}]}]});
        let rl = sign("releases", rl.to_string().as_bytes(), &[self.keys.targets]).unwrap();
        let rl_hash = self.put_content("releases", rl);
        let icon = b"icon".to_vec();
        let icon_hash = sha(&icon);
        self.files
            .insert(format!("fsip/pub/assets/{}", hex(&icon_hash)), icon);
        let item = serde_json::json!({"id": ITEM, "kind": "app", "name": {"en": "Hello"},
            "summary": {"en": "x"}, "icon": icon_hash, "access": "license",
            "publisher": "P", "developer": "D", "description": []});
        let item = sign("item", item.to_string().as_bytes(), &[self.keys.targets]).unwrap();
        let item_hash = self.put_content("items", item);
        let files = serde_json::json!({
            format!("items/{ITEM}"): {"hash": item_hash, "version": 1},
            format!("releases/{ITEM}"): {"hash": rl_hash, "version": version},
        })
        .to_string();
        let deltas = delta_from.map(|(from, old)| {
            let (mut b, mut h) = (FsipBuffer::empty(), null_mut());
            // SAFETY: valid pointers.
            ok(unsafe {
                fsip_snapshot_delta_build(
                    from,
                    version,
                    c(old).as_ptr(),
                    c(&files).as_ptr(),
                    &raw mut b,
                    &raw mut h,
                )
            });
            let h = take_str(h);
            self.files.insert(
                format!("fsip/pub/snapshot-delta/{}.json", hex(&h)),
                take_buf(b),
            );
            serde_json::json!([{"from": from, "to": version, "hash": h}]).to_string()
        });
        let fanout = [2u32, 2];
        let mut sb = null_mut();
        let d = deltas.as_deref().map(c);
        // SAFETY: valid pointers.
        ok(unsafe {
            fsip_snapshot_build(
                version,
                86_400,
                c(&files).as_ptr(),
                fanout.as_ptr(),
                2,
                d.as_ref().map_or(null(), |d| d.as_ptr()),
                &raw mut sb,
            )
        });
        let (mut p, mut n) = (FsipBuffer::empty(), 0usize);
        // SAFETY: valid pointers.
        ok(unsafe { fsip_snapshot_build_payload(sb, &raw mut p, &raw mut n) });
        for i in 0..n {
            let (mut h, mut b) = (null_mut(), FsipBuffer::empty());
            // SAFETY: valid pointers.
            ok(unsafe { fsip_snapshot_build_node(sb, i, &raw mut h, &raw mut b) });
            let h = take_str(h);
            self.files.insert(
                format!("fsip/pub/snapshot-node/{}.json", hex(&h)),
                take_buf(b),
            );
        }
        // SAFETY: own handle.
        unsafe { fsip_snapshot_build_free(&raw mut sb) };
        let snap = sign("snapshot", &take_buf(p), &[self.keys.snapshot]).unwrap();
        self.put_content("snapshot", snap.clone());
        let mut ts = FsipBuffer::empty();
        // SAFETY: valid pointers.
        ok(unsafe {
            fsip_timestamp_build(version, 86_400, snap.as_ptr(), snap.len(), &raw mut ts)
        });
        let ts = sign("timestamp", &take_buf(ts), &[self.keys.timestamp]).unwrap();
        self.files.insert("fsip/pub/timestamp.json".into(), ts);
        self.old_files = files;
    }

    fn get(&self, path: &str) -> &[u8] {
        self.files.get(path).map(Vec::as_slice).unwrap()
    }
}

unsafe extern "C" fn fetch_map(
    user: *mut c_void,
    url: *const c_char,
    max: usize,
    result: *mut FsipFetchResult,
) -> FsipStatus {
    // SAFETY: `user` is the test's HashMap, `url` is valid.
    let (files, url) = unsafe {
        (
            &*(user as *const HashMap<String, Vec<u8>>),
            CStr::from_ptr(url).to_str().unwrap(),
        )
    };
    let path = url.trim_start_matches("https://store.example/");
    match files.get(path) {
        Some(d) if d.len() <= max => {
            // SAFETY: result from the running callback.
            unsafe { fsip_fetch_result_set(result, d.as_ptr(), d.len()) }
        }
        Some(_) => FsipStatus::ErrTooLarge,
        None => FsipStatus::ErrNotFound,
    }
}

struct Client {
    v: *mut FsipVerifier,
    fetcher: *mut FsipFetcher,
    loc: *mut FsipLocations,
}

impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: own handles.
        unsafe {
            fsip_verifier_free(&raw mut self.v);
            fsip_fetcher_free(&raw mut self.fetcher);
            fsip_locations_free(&raw mut self.loc);
        }
    }
}

fn client(s: &Store) -> Client {
    let mut cl = Client {
        v: null_mut(),
        fetcher: null_mut(),
        loc: null_mut(),
    };
    let r1 = s.get("fsip/pub/root/1.json");
    let mf = s.get(".well-known/fsip.json");
    // SAFETY: valid pointers; the HashMap outlives the fetcher.
    unsafe {
        ok(fsip_verifier_new(
            r1.as_ptr(),
            r1.len(),
            c(&s.server_id).as_ptr(),
            &raw mut cl.v,
        ));
        ok(fsip_fetcher_new(
            Some(fetch_map),
            (&raw const s.files).cast_mut().cast(),
            &raw mut cl.fetcher,
        ));
        ok(fsip_locations_new(
            c("https://store.example").as_ptr(),
            mf.as_ptr(),
            mf.len(),
            &raw mut cl.loc,
        ));
    }
    cl
}

fn verify(
    cl: &Client,
    f: unsafe extern "C" fn(*const FsipVerifier, *const u8, usize, *mut FsipBuffer) -> FsipStatus,
    file: &[u8],
) -> FsipStatus {
    let mut out = FsipBuffer::empty();
    // SAFETY: valid pointers.
    let st = unsafe { f(cl.v, file.as_ptr(), file.len(), &raw mut out) };
    take_buf(out);
    st
}

fn chain(s: &Store, cl: &Client) {
    let mf = s.get(".well-known/fsip.json");
    let mut out = FsipBuffer::empty();
    // SAFETY: valid pointers.
    ok(unsafe {
        fsip_verifier_verify_server_manifest(
            cl.v,
            mf.as_ptr(),
            mf.len(),
            c("store.example").as_ptr(),
            0,
            &raw mut out,
        )
    });
    take_buf(out);
    ok(verify(
        cl,
        fsip_verifier_verify_timestamp,
        s.get("fsip/pub/timestamp.json"),
    ));
    let snap = s
        .files
        .iter()
        .find(|(k, _)| k.starts_with("fsip/pub/snapshot/"))
        .map(|(_, v)| v.clone())
        .unwrap();
    let st = verify(cl, fsip_verifier_verify_snapshot, &snap);
    if st != FsipStatus::Ok {
        // several snapshot files: find the right one via the timestamp
        for (k, v) in &s.files {
            if k.starts_with("fsip/pub/snapshot/")
                && verify(cl, fsip_verifier_verify_snapshot, v) == FsipStatus::Ok
            {
                return;
            }
        }
        panic!("no snapshot matches: {}", last_error());
    }
}

fn verify_target(cl: &Client, s: &Store, name: &str) -> (FsipStatus, Vec<u8>) {
    let mut j = null_mut();
    // SAFETY: valid pointers.
    ok(unsafe { fsip_verifier_lookup(cl.v, cl.fetcher, cl.loc, c(name).as_ptr(), &raw mut j) });
    let r: serde_json::Value = serde_json::from_str(&take_str(j)).unwrap();
    let dir = name.split('/').next().unwrap();
    let file = s.get(&format!(
        "fsip/pub/{dir}/{}.json",
        hex(r["hash"].as_str().unwrap())
    ));
    let mut out = FsipBuffer::empty();
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_verifier_verify_target(
            cl.v,
            c(name).as_ptr(),
            file.as_ptr(),
            file.len(),
            &raw mut out,
        )
    };
    (st, take_buf(out))
}

fn release(cl: &Client, s: &Store, item: &str, seq: u64) -> (FsipStatus, *mut FsipRelease) {
    let head = s.get(&format!("fsip/pub/manifests/{}.json", hex(&s.head_hash)));
    let mut r = null_mut();
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_verifier_verify_release_manifest(
            cl.v,
            c(item).as_ptr(),
            seq,
            c("linux").as_ptr(),
            c("x64").as_ptr(),
            head.as_ptr(),
            head.len(),
            &raw mut r,
        )
    };
    (st, r)
}

// ------------------------------------------------------------------ Tests

#[test]
fn full_client_flow_through_the_abi() {
    let s = Store::new();
    let cl = client(&s);
    chain(&s, &cl);
    let (st, item) = verify_target(&cl, &s, &format!("items/{ITEM}"));
    ok(st);
    assert!(String::from_utf8_lossy(&item).contains(ITEM));
    ok(verify_target(&cl, &s, &format!("releases/{ITEM}")).0);
    let (st, mut rel) = release(&cl, &s, ITEM, 1);
    ok(st);

    // Parts in the head's order → install plan.
    let mut n = 0usize;
    // SAFETY: valid pointers.
    ok(unsafe { fsip_release_part_count(rel, &raw mut n) });
    let mut parts = Vec::new();
    for i in 0..n {
        let (mut h, mut b) = (null_mut(), 0u8);
        // SAFETY: valid pointers.
        ok(unsafe { fsip_release_part(rel, i, &raw mut h, &raw mut b) });
        parts.push(
            s.get(&format!("fsip/pub/manifests/{}.json", hex(&take_str(h))))
                .to_vec(),
        );
    }
    let ptrs: Vec<*const u8> = parts.iter().map(|p| p.as_ptr()).collect();
    let lens: Vec<usize> = parts.iter().map(Vec::len).collect();
    let mut plan = null_mut();
    // SAFETY: valid pointers.
    ok(unsafe { fsip_release_install_plan(rel, ptrs.as_ptr(), lens.as_ptr(), n, &raw mut plan) });
    let plan: serde_json::Value = serde_json::from_str(&take_str(plan)).unwrap();
    assert_eq!(plan["files"][0]["path"], "bin/hello.txt");
    let chunk = plan["files"][0]["chunks"][0].to_string();

    // License key → keyring → decrypt chunk.
    let mut ring = null_mut();
    // SAFETY: valid pointers.
    ok(unsafe { fsip_keyring_new(&raw mut ring) });
    // SAFETY: valid pointers.
    let st = unsafe { fsip_release_license_unwrap(rel, c("wrong-wrong-wrong-1").as_ptr(), ring) };
    assert_eq!(st, FsipStatus::ErrDecode, "wrong license key");
    // SAFETY: valid pointers.
    ok(unsafe { fsip_release_license_unwrap(rel, c("abcd efgh ijkl mnop qrst").as_ptr(), ring) });
    let ch: serde_json::Value = serde_json::from_str(&chunk).unwrap();
    let stored = s.get(&format!(
        "fsip/chunks/{}",
        hex(ch["hash"].as_str().unwrap())
    ));
    let mut plain = FsipBuffer::empty();
    // SAFETY: valid pointers.
    ok(unsafe {
        fsip_chunk_decode(
            ring,
            c(ITEM).as_ptr(),
            c(&chunk).as_ptr(),
            stored.as_ptr(),
            stored.len(),
            &raw mut plain,
        )
    });
    assert_eq!(take_buf(plain), TEXT);
    let mut plain = FsipBuffer::empty();
    // AAD binds the item: the same chunk under another item is unreadable.
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_chunk_decode(
            ring,
            c("de.other").as_ptr(),
            c(&chunk).as_ptr(),
            stored.as_ptr(),
            stored.len(),
            &raw mut plain,
        )
    };
    assert_eq!(st, FsipStatus::ErrDecode);
    // Without a keyring: key missing.
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_chunk_decode(
            null(),
            c(ITEM).as_ptr(),
            c(&chunk).as_ptr(),
            stored.as_ptr(),
            stored.len(),
            &raw mut plain,
        )
    };
    assert_eq!(st, FsipStatus::ErrKey);
    // SAFETY: own handles.
    unsafe {
        fsip_keyring_free(&raw mut ring);
        fsip_release_free(&raw mut rel);
        fsip_release_free(&raw mut rel);
    }
    assert!(rel.is_null());
}

#[test]
fn mix_and_match_and_order_are_rejected() {
    let s = Store::new();
    let cl = client(&s);
    // Release before the release list: no verified reference.
    assert_eq!(release(&cl, &s, ITEM, 1).0, FsipStatus::ErrState);
    chain(&s, &cl);
    ok(verify_target(&cl, &s, &format!("releases/{ITEM}")).0);
    // Wrong seq / wrong item.
    assert_eq!(release(&cl, &s, ITEM, 2).0, FsipStatus::ErrNotFound);
    assert_eq!(release(&cl, &s, "de.other", 1).0, FsipStatus::ErrState);
    // Product page under a foreign name: hash does not match the reference.
    let item_file = s
        .files
        .iter()
        .find(|(k, _)| k.starts_with("fsip/pub/items/"))
        .map(|(_, v)| v.clone())
        .unwrap();
    let mut j = null_mut();
    // SAFETY: valid pointers.
    ok(unsafe {
        fsip_verifier_lookup(
            cl.v,
            cl.fetcher,
            cl.loc,
            c(&format!("releases/{ITEM}")).as_ptr(),
            &raw mut j,
        )
    });
    take_str(j);
    let mut out = FsipBuffer::empty();
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_verifier_verify_target(
            cl.v,
            c(&format!("releases/{ITEM}")).as_ptr(),
            item_file.as_ptr(),
            item_file.len(),
            &raw mut out,
        )
    };
    assert_eq!(st, FsipStatus::ErrHash);
    // Unknown name.
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_verifier_lookup(
            cl.v,
            cl.fetcher,
            cl.loc,
            c("items/de.missing").as_ptr(),
            &raw mut j,
        )
    };
    assert_eq!(st, FsipStatus::ErrNotFound);
    assert!(j.is_null());
}

#[test]
fn wrong_signature_and_roles() {
    let s = Store::new();
    let cl = client(&s);
    chain(&s, &cl);
    // Timestamp signed with the snapshot key: wrong role.
    let ts = s.get("fsip/pub/timestamp.json");
    let env: serde_json::Value = serde_json::from_slice(ts).unwrap();
    let payload = base64_decode(env["payload"].as_str().unwrap());
    let forged = sign("timestamp", &payload, &[s.keys.snapshot]).unwrap();
    assert_eq!(
        verify(&cl, fsip_verifier_verify_timestamp, &forged),
        FsipStatus::ErrSignature
    );
    // Root 2 with only one root key: threshold not met.
    let spec = serde_json::json!({"version": 2, "expires_in_secs": 1000, "origins": ["store.example"],
        "roles": {"root": {"keys": [public_b64(s.keys.root[0])], "threshold": 1},
        "targets": {"keys": [public_b64(s.keys.targets)], "threshold": 1},
        "snapshot": {"keys": [public_b64(s.keys.snapshot)], "threshold": 1},
        "timestamp": {"keys": [public_b64(s.keys.timestamp)], "threshold": 1}}});
    let mut p = FsipBuffer::empty();
    // SAFETY: valid pointers.
    ok(unsafe { fsip_root_build(c(&spec.to_string()).as_ptr(), &raw mut p) });
    let p = take_buf(p);
    let one = sign("root", &p, &[s.keys.root[0]]).unwrap();
    // SAFETY: valid pointers.
    let st = unsafe { fsip_verifier_update_root(cl.v, one.as_ptr(), one.len()) };
    assert_eq!(st, FsipStatus::ErrSignature);
    // With both old keys: accepted; then version 2.
    let mut both = FsipBuffer::empty();
    // SAFETY: valid pointers.
    ok(unsafe { fsip_sign_add(one.as_ptr(), one.len(), s.keys.root[1], &raw mut both) });
    let both = take_buf(both);
    // SAFETY: valid pointers.
    ok(unsafe { fsip_verifier_update_root(cl.v, both.as_ptr(), both.len()) });
    let (mut sid, mut ver) = (null_mut(), 0u64);
    // SAFETY: valid pointers.
    ok(unsafe { fsip_verifier_info(cl.v, &raw mut sid, &raw mut ver) });
    assert_eq!((take_str(sid), ver), (s.server_id.clone(), 2));
    // The same version again: the version must increase by exactly 1.
    // SAFETY: valid pointers.
    let st = unsafe { fsip_verifier_update_root(cl.v, both.as_ptr(), both.len()) };
    assert_eq!(st, FsipStatus::ErrVersion);
}

fn base64_decode(s: &str) -> Vec<u8> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(s).unwrap()
}

#[test]
fn rollback_via_saved_state_and_delta_sync() {
    let mut s = Store::new();
    let (old_ts, old_files) = (
        s.get("fsip/pub/timestamp.json").to_vec(),
        s.old_files.clone(),
    );
    let cl = client(&s);
    chain(&s, &cl);
    // Version 2 with delta.
    s.publish_snapshot(2, Some((1, &old_files)));
    let cl2 = client(&s);
    chain(&s, &cl2);
    let mut j = null_mut();
    // SAFETY: valid pointers.
    ok(unsafe {
        fsip_verifier_sync(
            cl2.v,
            cl2.fetcher,
            cl2.loc,
            c(&old_files).as_ptr(),
            1,
            &raw mut j,
        )
    });
    let sync: serde_json::Value = serde_json::from_str(&take_str(j)).unwrap();
    assert_eq!(sync["via"], "delta");
    assert_eq!(sync["version"], 2);
    assert_eq!(sync["files"][format!("releases/{ITEM}")]["version"], 2);
    // Without a matching state: read the tree.
    // SAFETY: valid pointers.
    ok(unsafe { fsip_verifier_sync(cl2.v, cl2.fetcher, cl2.loc, c("{}").as_ptr(), 7, &raw mut j) });
    let sync: serde_json::Value = serde_json::from_str(&take_str(j)).unwrap();
    assert_eq!(sync["via"], "tree");

    // Save state, restore, replay an old timestamp: rollback.
    let (mut rp, mut state) = (FsipBuffer::empty(), null_mut());
    // SAFETY: valid pointers.
    ok(unsafe { fsip_verifier_export(cl2.v, &raw mut rp, &raw mut state) });
    let (rp, state) = (take_buf(rp), take_str(state));
    let mut v = null_mut();
    // SAFETY: valid pointers.
    ok(unsafe {
        fsip_verifier_restore(
            rp.as_ptr(),
            rp.len(),
            c(&s.server_id).as_ptr(),
            c(&state).as_ptr(),
            &raw mut v,
        )
    });
    let mut out = FsipBuffer::empty();
    // SAFETY: valid pointers.
    let st =
        unsafe { fsip_verifier_verify_timestamp(v, old_ts.as_ptr(), old_ts.len(), &raw mut out) };
    assert_eq!(st, FsipStatus::ErrRollback, "{}", last_error());
    // SAFETY: valid pointers.
    let name = unsafe { CStr::from_ptr(fsip_last_error_code()) };
    assert_eq!(name.to_str().unwrap(), "rollback");
    // SAFETY: own handle.
    unsafe { fsip_verifier_free(&raw mut v) };
    // A broken state is not loaded.
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_verifier_restore(
            rp.as_ptr(),
            rp.len(),
            c(&s.server_id).as_ptr(),
            c("{broken").as_ptr(),
            &raw mut v,
        )
    };
    assert_eq!(st, FsipStatus::ErrParse);
    assert!(v.is_null());
}

#[test]
fn issue_and_bind_entitlements() {
    let s = Store::new();
    let cl = client(&s);
    let items = r#"[{"item":"de.example.hello","grant":["download"],"source":"purchase"}]"#;
    let issue = |rev: u64, jkt: &str| {
        let (mut h, mut i) = (FsipBuffer::empty(), FsipBuffer::empty());
        // SAFETY: valid pointers.
        ok(unsafe {
            fsip_entitlements_issue(
                s.keys.entitlements,
                c(&s.server_id).as_ptr(),
                c("user-1").as_ptr(),
                c(jkt).as_ptr(),
                rev,
                c(items).as_ptr(),
                3600,
                86_400,
                null(),
                &raw mut h,
                &raw mut i,
            )
        });
        (take_buf(h), take_buf(i))
    };
    let (head, list) = issue(5, "jkt-device");
    let check = |file: &[u8], jkt: &str| {
        let mut out = FsipBuffer::empty();
        // SAFETY: valid pointers.
        let st = unsafe {
            fsip_verifier_verify_entitlements(
                cl.v,
                file.as_ptr(),
                file.len(),
                c("user-1").as_ptr(),
                c(jkt).as_ptr(),
                &raw mut out,
            )
        };
        take_buf(out);
        st
    };
    assert_eq!(check(&head, "other-device"), FsipStatus::ErrBinding);
    ok(check(&head, "jkt-device"));
    let mut out = FsipBuffer::empty();
    // SAFETY: valid pointers.
    ok(unsafe {
        fsip_verifier_verify_entitlement_items(cl.v, list.as_ptr(), list.len(), &raw mut out)
    });
    take_buf(out);
    let mut out = FsipBuffer::empty();
    let mut wrong = list.clone();
    wrong.push(b' ');
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_verifier_verify_entitlement_items(cl.v, wrong.as_ptr(), wrong.len(), &raw mut out)
    };
    assert_eq!(st, FsipStatus::ErrHash);
    // Older revision: rollback.
    let (old, _) = issue(4, "jkt-device");
    assert_eq!(check(&old, "jkt-device"), FsipStatus::ErrRollback);
    // Head signed with the wrong key (targets).
    let env: serde_json::Value = serde_json::from_slice(&head).unwrap();
    let forged = sign(
        "entitlements",
        &base64_decode(env["payload"].as_str().unwrap()),
        &[s.keys.targets],
    )
    .unwrap();
    assert_eq!(check(&forged, "jkt-device"), FsipStatus::ErrSignature);
}

#[test]
fn dpop_and_token_verification() {
    use fsip_server::jose::{JwkSet, JwsSigner};
    let issuer = JwsSigner::ed25519_from_seed(&[9; 32]).unwrap();
    let jwks = serde_json::to_string(&JwkSet {
        keys: vec![issuer.public_jwk().clone()],
    })
    .unwrap();
    let mut key = null_mut();
    // SAFETY: valid pointers.
    ok(unsafe { fsip_dpop_key_generate(&raw mut key) });
    let mut jkt = null_mut();
    // SAFETY: valid pointers.
    ok(unsafe { fsip_dpop_key_public(key, &raw mut jkt, null_mut()) });
    let jkt = take_str(jkt);
    let now = fsip_protocol::UtcTime::now_system().unix();
    let token = |aud: &str, cnf: Option<&str>| {
        let mut claims = serde_json::json!({"iss": "https://idp.example", "sub": "u1", "aud": aud,
            "iat": now, "exp": now + 300});
        if let Some(j) = cnf {
            claims["cnf"] = serde_json::json!({"jkt": j});
        }
        issuer.sign("at+jwt", &claims, false).unwrap()
    };
    let auds = [c("https://store.example")];
    let aud_ptrs: Vec<*const c_char> = auds.iter().map(|a| a.as_ptr()).collect();
    let mut a = null_mut();
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_authenticator_new(
            c("http://store.example").as_ptr(),
            c("https://idp.example").as_ptr(),
            aud_ptrs.as_ptr(),
            1,
            c(&jwks).as_ptr(),
            None,
            null_mut(),
            &raw mut a,
        )
    };
    assert_eq!(st, FsipStatus::ErrInvalidArgument, "http outside localhost");
    // SAFETY: valid pointers.
    ok(unsafe {
        fsip_authenticator_new(
            c("https://store.example").as_ptr(),
            c("https://idp.example").as_ptr(),
            aud_ptrs.as_ptr(),
            1,
            c(&jwks).as_ptr(),
            None,
            null_mut(),
            &raw mut a,
        )
    });
    let proof = |tok: &str| {
        let mut p = null_mut();
        // SAFETY: valid pointers.
        ok(unsafe {
            fsip_dpop_proof(
                key,
                c("GET").as_ptr(),
                c("https://store.example/fsip/me/session").as_ptr(),
                c(tok).as_ptr(),
                null(),
                &raw mut p,
            )
        });
        take_str(p)
    };
    let run = |authz: &str, dpop: Option<&str>| {
        let mut out = null_mut();
        let d = dpop.map(c);
        // SAFETY: valid pointers.
        let st = unsafe {
            fsip_authenticator_verify(
                a,
                c(authz).as_ptr(),
                d.as_ref().map_or(null(), |d| d.as_ptr()),
                c("GET").as_ptr(),
                c("/fsip/me/session").as_ptr(),
                null(),
                &raw mut out,
            )
        };
        let who = (!out.is_null()).then(|| take_str(out));
        (st, who)
    };
    let t = token("https://store.example", Some(&jkt));
    let p = proof(&t);
    let (st, who) = run(&format!("DPoP {t}"), Some(&p));
    ok(st);
    assert!(who.unwrap().contains("\"sub\":\"u1\""));
    assert_eq!(run(&format!("DPoP {t}"), Some(&p)).0, FsipStatus::ErrReplay);
    assert_eq!(
        run(&format!("Bearer {t}"), None).0,
        FsipStatus::ErrAuth,
        "DPoP token as Bearer"
    );
    let t2 = token("https://other.example", Some(&jkt));
    assert_eq!(
        run(&format!("DPoP {t2}"), Some(&proof(&t2))).0,
        FsipStatus::ErrAuth,
        "foreign aud"
    );
    let t3 = token("https://store.example", None);
    assert_eq!(
        run(&format!("DPoP {t3}"), Some(&proof(&t3))).0,
        FsipStatus::ErrAuth,
        "unbound"
    );
    assert_eq!(
        run(&format!("DPoP {t}"), None).0,
        FsipStatus::ErrAuth,
        "proof missing"
    );
    // SAFETY: own handles.
    unsafe {
        fsip_authenticator_free(&raw mut a);
        fsip_dpop_key_free(&raw mut key);
    }
}

#[test]
fn embedded_server() {
    let s = Store::new();
    let dir = tempfile::tempdir().unwrap();
    for (k, v) in &s.files {
        let p = dir.path().join("public").join(k);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, v).unwrap();
    }
    std::fs::write(dir.path().join("ent.key"), "06".repeat(32)).unwrap();
    std::fs::write(dir.path().join("jwks.json"), r#"{"keys":[]}"#).unwrap();
    let cfg = |dev: bool| {
        format!(
            "listen = \"127.0.0.1:0\"\npublic_url = \"http://127.0.0.1:8080\"\n{}static_dir = \"{d}/public\"\n\
             entitlements_key_file = \"{d}/ent.key\"\ndatabase = \":memory:\"\n[auth]\nissuer = \"https://idp\"\n\
             discovery = false\njwks_file = \"{d}/jwks.json\"\n",
            if dev { "development_mode = true\n" } else { "" },
            d = dir.path().display()
        )
    };
    let mut srv = null_mut();
    // SAFETY: valid pointers.
    let st = unsafe { fsip_server_new(c(&cfg(false)).as_ptr(), null(), &raw mut srv) };
    assert_eq!(st, FsipStatus::ErrInvalidArgument);
    assert!(last_error().contains("HTTPS"), "{}", last_error());
    // SAFETY: valid pointers.
    ok(unsafe { fsip_server_new(c(&cfg(true)).as_ptr(), null(), &raw mut srv) });
    let get = |path: &str| {
        let mut r = null_mut();
        // SAFETY: valid pointers.
        ok(unsafe {
            fsip_server_handle(
                srv,
                c("GET").as_ptr(),
                c(path).as_ptr(),
                null(),
                null(),
                0,
                null(),
                0,
                c("127.0.0.1").as_ptr(),
                &raw mut r,
            )
        });
        let (mut status, mut nh, mut body, mut len) = (0u16, 0usize, null(), 0usize);
        // SAFETY: valid pointers.
        ok(unsafe {
            fsip_response_get(r, &raw mut status, &raw mut nh, &raw mut body, &raw mut len)
        });
        let mut headers = Vec::new();
        for i in 0..nh {
            let (mut k, mut v) = (null(), null());
            // SAFETY: valid pointers.
            ok(unsafe { fsip_response_header(r, i, &raw mut k, &raw mut v) });
            // SAFETY: pointers into the response.
            headers.push(unsafe {
                (
                    CStr::from_ptr(k).to_string_lossy().into_owned(),
                    CStr::from_ptr(v).to_string_lossy().into_owned(),
                )
            });
        }
        // SAFETY: pointers into the response.
        let b = unsafe { std::slice::from_raw_parts(body, len) }.to_vec();
        // SAFETY: own handle.
        unsafe { fsip_response_free(&raw mut r) };
        (status, headers, b)
    };
    let (st, h, b) = get("/fsip/pub/root/1.json");
    assert_eq!(st, 200);
    assert_eq!(b, s.get("fsip/pub/root/1.json"));
    assert!(
        h.iter()
            .any(|(k, v)| k == "cache-control" && v.contains("max-age=60"))
    );
    let (st, h, b) = get("/fsip/me/session");
    assert_eq!(st, 401);
    assert!(
        h.iter()
            .any(|(k, v)| k == "content-type" && v == "application/problem+json")
    );
    assert!(String::from_utf8_lossy(&b).contains("auth_required"));
    assert_eq!(get("/fsip/pub/../.well-known/fsip.json").0, 404);
    // SAFETY: own handle.
    unsafe {
        fsip_server_free(&raw mut srv);
        fsip_server_free(&raw mut srv);
    }
}

#[test]
fn policy_and_error_paths() {
    let mut p = null_mut();
    // SAFETY: valid pointers.
    ok(unsafe { fsip_policy_new(b"{}".as_ptr(), 2, &raw mut p) });
    // SAFETY: valid pointers.
    let st = unsafe { fsip_policy_check_transport(p, c("http://store.example/x").as_ptr()) };
    assert_eq!(st, FsipStatus::ErrPolicy);
    // SAFETY: valid pointers.
    ok(unsafe { fsip_policy_check_transport(p, c("https://store.example/x").as_ptr()) });
    // SAFETY: valid pointers.
    let st =
        unsafe { fsip_policy_check_install_steps(p, c(r#"[{"type":"x-unbekannt"}]"#).as_ptr()) };
    assert_eq!(st, FsipStatus::ErrPolicy);
    // Wrong handle type.
    // SAFETY: intentionally wrong type; the tag is checked before anything is used.
    let st = unsafe {
        fsip_keyring_add(
            p.cast::<FsipKeyring>(),
            c("k").as_ptr(),
            [0u8; 32].as_ptr(),
            32,
        )
    };
    assert_eq!(st, FsipStatus::ErrHandle);
    // SAFETY: own handle.
    unsafe { fsip_policy_free(&raw mut p) };

    // Invalid UTF-8 and NULL.
    let bad = [b'a', 0xff, 0];
    let mut out = FsipBuffer::empty();
    // SAFETY: valid pointers.
    let st = unsafe { fsip_root_bootstrap(b"{}".as_ptr(), 2, bad.as_ptr().cast(), &raw mut out) };
    assert_eq!(st, FsipStatus::ErrUtf8);
    // SAFETY: NULL output is allowed and reported.
    let st = unsafe { fsip_root_bootstrap(b"{}".as_ptr(), 2, c("x").as_ptr(), null_mut()) };
    assert_ne!(st, FsipStatus::Ok);
    // Snapshot bucket path: too many levels.
    let mut path = [0u32; 9];
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_snapshot_bucket_path(c("a").as_ptr(), [2u32; 9].as_ptr(), 9, path.as_mut_ptr())
    };
    assert_eq!(st, FsipStatus::ErrInvalidArgument);
    // Locations: only https/http, root version ≥ 1.
    let mut loc = null_mut();
    // SAFETY: valid pointers.
    let st = unsafe { fsip_locations_new(c("ftp://x").as_ptr(), null(), 0, &raw mut loc) };
    assert_eq!(st, FsipStatus::ErrInvalidArgument);
    // SAFETY: valid pointers.
    ok(unsafe { fsip_locations_new(c("https://store.example").as_ptr(), null(), 0, &raw mut loc) });
    let mut u = null_mut();
    // SAFETY: valid pointers.
    let st = unsafe { fsip_locations_url(loc, FsipUrlKind::Root, 0, null(), null(), &raw mut u) };
    assert_eq!(st, FsipStatus::ErrInvalidArgument);
    // SAFETY: valid pointers.
    let st = unsafe {
        fsip_locations_url(
            loc,
            FsipUrlKind::Content,
            0,
            c("../etc").as_ptr(),
            c("sha256:00").as_ptr(),
            &raw mut u,
        )
    };
    assert_eq!(st, FsipStatus::ErrInvalidArgument);
    // SAFETY: valid pointers.
    ok(unsafe { fsip_locations_url(loc, FsipUrlKind::Root, 3, null(), null(), &raw mut u) });
    assert_eq!(take_str(u), "https://store.example/fsip/pub/root/3.json");
    // SAFETY: own handle.
    unsafe { fsip_locations_free(&raw mut loc) };
}

/// Random and broken inputs to all readers: never panic, never `ErrInternal`.
#[test]
fn no_panics_on_arbitrary_input() {
    let mut seed = 0x1234_5678_u64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut inputs: Vec<Vec<u8>> = vec![
        b"".to_vec(),
        b"{}".to_vec(),
        b"null".to_vec(),
        br#"{"payloadType":"application/vnd.fsip.root+json","payload":"!!","signatures":[]}"#
            .to_vec(),
        br#"{"payload":"e30=","payloadType":"x","signatures":[{"keyid":"","sig":""}]}"#.to_vec(),
    ];
    for _ in 0..200 {
        let n = (rnd() % 300) as usize;
        inputs.push((0..n).map(|_| (rnd() & 0xff) as u8).collect());
    }
    let sid = c("sha256:0000000000000000000000000000000000000000000000000000000000000000");
    for inp in &inputs {
        let mut out = FsipBuffer::empty();
        let mut s = [null_mut(); 3];
        let mut v = null_mut();
        // SAFETY: valid pointers; the inputs are arbitrary bytes with lengths.
        let sts = unsafe {
            [
                fsip_root_bootstrap(inp.as_ptr(), inp.len(), sid.as_ptr(), &raw mut out),
                fsip_server_manifest_inspect(inp.as_ptr(), inp.len(), &raw mut s[0]),
                fsip_verifier_new(inp.as_ptr(), inp.len(), sid.as_ptr(), &raw mut v),
                fsip_token_response_parse(inp.as_ptr(), inp.len(), &raw mut s[1]),
                fsip_policy_new(inp.as_ptr(), inp.len(), null_mut()),
                fsip_keypair_open(
                    inp.as_ptr(),
                    inp.len(),
                    c("pw").as_ptr(),
                    null(),
                    null_mut(),
                ),
                fsip_root_server_id(inp.as_ptr(), inp.len(), &raw mut s[2]),
            ]
        };
        for st in sts {
            assert_ne!(st, FsipStatus::ErrInternal, "{}", last_error());
        }
        take_buf(out);
        for p in s {
            if !p.is_null() {
                take_str(p);
            }
        }
        // SAFETY: own handle or NULL.
        unsafe { fsip_verifier_free(&raw mut v) };
    }
}
