//! Which files may be uploaded via `admin@1` (spec §14 "Uploading"): only
//! content-addressed files under the fixed paths from spec §3. Everything else, including
//! `fsip.json`, `timestamp.json` and `root/`, only via `publish`.

use fsip_protocol::Sha256Hash;

/// Folders of content-addressed JSON files under `{pub}`.
pub const META_DIRS: [&str; 11] = [
    "snapshot",
    "snapshot-node",
    "snapshot-delta",
    "catalog",
    "items",
    "releases",
    "manifests",
    "layout",
    "look",
    "strings",
    "search-index",
];

/// Kind of an uploadable file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobKind {
    /// Metadata under `{pub}/<folder>/<hex>.json`.
    Meta(&'static str),
    /// Image under `{pub}/assets/<hex>`.
    Asset,
    /// Chunk under `{chunks}/<hex>`.
    Chunk,
    /// Sealed piece of an access area under `{pub}/sealed/<hex>` (change
    /// 2027-01-J2): hash over the sealed bytes.
    Sealed,
    /// Metadata or image of the `members` area under `{realms}/members/…` (`realms@1`).
    Members,
}

/// A checked, uploadable file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobRef {
    /// Kind.
    pub kind: BlobKind,
    /// Expected hash (from the name).
    pub hash: Sha256Hash,
    /// Relative path in normal form.
    pub path: String,
}

fn hex64(s: &str) -> Option<Sha256Hash> {
    (s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    .then(|| format!("sha256:{s}").parse().ok())
    .flatten()
}

/// Classifies a relative path. `pub_dir` and `chunks_dir` without leading and
/// trailing slash (e.g. `fsip/pub`, `fsip/chunks`). `None` means:
/// not allowed.
pub fn classify(path: &str, pub_dir: &str, chunks_dir: &str) -> Option<BlobRef> {
    if path.is_empty()
        || path.len() > 512
        || path.starts_with('/')
        || path.contains(['\\', '%', '\0', '?', '#'])
        || path
            .split('/')
            .any(|s| s.is_empty() || s == "." || s == ".." || s.starts_with('.'))
    {
        return None;
    }
    let pub_dir = pub_dir.trim_matches('/');
    let chunks_dir = chunks_dir.trim_matches('/');
    if let Some(rest) = path
        .strip_prefix(chunks_dir)
        .and_then(|r| r.strip_prefix('/'))
    {
        if let Some(hash) = hex64(rest) {
            return Some(BlobRef {
                kind: BlobKind::Chunk,
                hash,
                path: path.to_owned(),
            });
        }
    }
    let rest = path.strip_prefix(pub_dir)?.strip_prefix('/')?;
    let (dir, name) = rest.split_once('/')?;
    if dir == "assets" {
        return hex64(name).map(|hash| BlobRef {
            kind: BlobKind::Asset,
            hash,
            path: path.to_owned(),
        });
    }
    let dir = META_DIRS.iter().find(|d| **d == dir)?;
    let hash = hex64(name.strip_suffix(".json")?)?;
    Some(BlobRef {
        kind: BlobKind::Meta(dir),
        hash,
        path: path.to_owned(),
    })
}

/// Like [`classify`], plus sealed pieces and the `members` tree (only with `realms_dir`).
pub fn classify_scoped(
    path: &str,
    pub_dir: &str,
    chunks_dir: &str,
    realms_dir: Option<&str>,
) -> Option<BlobRef> {
    if let Some(r) = classify(path, pub_dir, chunks_dir) {
        return Some(r);
    }
    // Same basic rules as above (no dots, no special characters).
    if path.len() > 512
        || path.contains(['\\', '%', '\0', '?', '#'])
        || path
            .split('/')
            .any(|s| s.is_empty() || s == "." || s == ".." || s.starts_with('.'))
    {
        return None;
    }
    let pub_dir = pub_dir.trim_matches('/');
    if let Some(name) = path
        .strip_prefix(pub_dir)
        .and_then(|r| r.strip_prefix("/sealed/"))
    {
        return hex64(name).map(|hash| BlobRef {
            kind: BlobKind::Sealed,
            hash,
            path: path.to_owned(),
        });
    }
    let realms = realms_dir?.trim_matches('/');
    let rest = path
        .strip_prefix(realms)?
        .strip_prefix("/")?
        .strip_prefix(fsip_protocol::spaces::MEMBERS)?
        .strip_prefix('/')?;
    let (dir, name) = rest.split_once('/')?;
    let hash = if dir == "assets" {
        hex64(name)?
    } else if META_DIRS.contains(&dir) {
        hex64(name.strip_suffix(".json")?)?
    } else {
        return None;
    };
    Some(BlobRef {
        kind: BlobKind::Members,
        hash,
        path: path.to_owned(),
    })
}

/// Mutable files of access areas that only come via `publish`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopedFile {
    /// `{pub}/links/<locator>.json` (32 hex characters).
    Link(String),
    /// `{pub}/spaces/<space-id>/pointer.json`.
    SpacePointer(String),
    /// `{realms}/members/pointer.json`.
    RealmPointer,
}

/// Classifies a mutable file (`None`: not allowed).
pub fn scoped_file(path: &str, pub_dir: &str, realms_dir: Option<&str>) -> Option<ScopedFile> {
    if path.len() > 256 || path.split('/').any(|s| s.is_empty() || s.starts_with('.')) {
        return None;
    }
    let pub_dir = pub_dir.trim_matches('/');
    if let Some(rest) = path.strip_prefix(pub_dir).and_then(|r| r.strip_prefix('/')) {
        if let Some(loc) = rest
            .strip_prefix("links/")
            .and_then(|r| r.strip_suffix(".json"))
        {
            let ok = loc.len() == 32
                && loc
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            return ok.then(|| ScopedFile::Link(loc.to_owned()));
        }
        if let Some(id) = rest
            .strip_prefix("spaces/")
            .and_then(|r| r.strip_suffix("/pointer.json"))
        {
            return fsip_protocol::spaces::is_space_id(id)
                .then(|| ScopedFile::SpacePointer(id.to_owned()));
        }
        return None;
    }
    let realms = realms_dir?.trim_matches('/');
    (path == format!("{realms}/{}/pointer.json", fsip_protocol::spaces::MEMBERS))
        .then_some(ScopedFile::RealmPointer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_content_addressed_paths() {
        let h = "ab".repeat(32);
        let ok = |p: &str| classify(p, "fsip/pub", "fsip/chunks");
        assert_eq!(
            ok(&format!("fsip/chunks/{h}")).unwrap().kind,
            BlobKind::Chunk
        );
        assert_eq!(
            ok(&format!("fsip/pub/assets/{h}")).unwrap().kind,
            BlobKind::Asset
        );
        assert_eq!(
            ok(&format!("fsip/pub/manifests/{h}.json")).unwrap().kind,
            BlobKind::Meta("manifests")
        );
        for bad in [
            "fsip/pub/timestamp.json".to_owned(),
            ".well-known/fsip.json".to_owned(),
            "fsip/pub/root/2.json".to_owned(),
            format!("fsip/pub/../pub/assets/{h}"),
            format!("fsip/pub/assets/{}", "AB".repeat(32)),
            format!("fsip/pub/assets/{h}.png"),
            format!("fsip/pub/items/{h}"),
            format!("fsip/pub/x/{h}.json"),
            format!("/fsip/chunks/{h}"),
            format!("fsip/chunks/{h}/x"),
            format!("fsip/chunks/%2e%2e/{h}"),
            format!("fsip/chunks/.{h}"),
            format!("fsip//chunks/{h}"),
            format!("etc/{h}"),
        ] {
            assert!(ok(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn areas_and_members() {
        let h = "ab".repeat(32);
        let c = |p: &str| classify_scoped(p, "fsip/pub", "fsip/chunks", Some("fsip/realms"));
        assert_eq!(
            c(&format!("fsip/pub/sealed/{h}")).unwrap().kind,
            BlobKind::Sealed
        );
        assert_eq!(
            c(&format!("fsip/realms/members/catalog/{h}.json"))
                .unwrap()
                .kind,
            BlobKind::Members
        );
        assert_eq!(
            c(&format!("fsip/realms/members/assets/{h}")).unwrap().kind,
            BlobKind::Members
        );
        for bad in [
            "fsip/realms/members/pointer.json".to_owned(),
            format!("fsip/realms/other/catalog/{h}.json"),
            format!("fsip/realms/members/x/{h}.json"),
            format!("fsip/pub/sealed/{h}.json"),
            format!("fsip/pub/sealed/../{h}"),
            format!("fsip/realms/members/.catalog/{h}.json"),
        ] {
            assert!(c(&bad).is_none(), "{bad}");
        }
        assert!(
            classify_scoped(
                &format!("fsip/realms/members/catalog/{h}.json"),
                "fsip/pub",
                "fsip/chunks",
                None
            )
            .is_none()
        );
        let f = |p: &str| scoped_file(p, "fsip/pub", Some("fsip/realms"));
        assert_eq!(
            f(&format!("fsip/pub/links/{}.json", "0a".repeat(16))),
            Some(ScopedFile::Link("0a".repeat(16)))
        );
        let sid = format!("s-{}", "1f".repeat(16));
        assert_eq!(
            f(&format!("fsip/pub/spaces/{sid}/pointer.json")),
            Some(ScopedFile::SpacePointer(sid.clone()))
        );
        assert_eq!(
            f("fsip/realms/members/pointer.json"),
            Some(ScopedFile::RealmPointer)
        );
        for bad in [
            "fsip/pub/links/ZZ.json".to_owned(),
            "fsip/pub/spaces/x/pointer.json".to_owned(),
            "fsip/pub/timestamp.json".to_owned(),
            format!("fsip/pub/spaces/{sid}/../pointer.json"),
            "fsip/realms/other/pointer.json".to_owned(),
        ] {
            assert!(f(&bad).is_none(), "{bad}");
        }
    }
}
