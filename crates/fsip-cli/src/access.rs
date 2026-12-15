//! Access to non-public items in the project: members area
//! (`realms@1`, `members`) and access areas (`spaces@1`, level "static" or
//! "server") with links and epochs.
//!
//! * `access.json` (in the project, without secrets): which items are where, areas,
//!   links with their state.
//! * `secrets/<area>.space.json` (sealed with the `secrets` passphrase):
//!   area keys per epoch and, per link, the link secret (for resealing
//!   after an epoch change) as well as the key derived from the passphrase.
//! * On publishing: `members` as its own tree under `{realms}/members/`, every
//!   access area sealed under `{pub}/sealed/`, pointers under
//!   `{pub}/spaces/<id>/pointer.json`, link files under `{pub}/links/`. Before that the
//!   leak check scans all public files.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use fsip_protocol::spaces::{
    LinkKdf, LinkOpen, LinkPayload, MEMBERS, RealmPointer, SealedRef, SpacePointer, is_space_id,
};
use fsip_protocol::{FileMap, FileRef, Item, ItemId, PayloadKind, Sha256Hash, Snapshot, UtcTime};
use fsip_trust::KeyPair;
use fsip_trust::sign::sign_json;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{CliError, Result};
use crate::fsutil;
use crate::keystore::Passphrases;
use crate::project::Project;

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// Level of an access area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// Web space only; the link secret opens the area. No per-person revocation.
    Static,
    /// Access via codes at the server (limits, expiry, revocation).
    Server,
}

/// State of a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRecord {
    /// Locator (name of the link file).
    pub locator: String,
    /// Label.
    #[serde(default)]
    pub label: String,
    /// Created.
    pub created: UtcTime,
    /// Hint to honest clients.
    pub not_after: Option<UtcTime>,
    /// Mit Passphrase.
    pub passphrase: bool,
    /// Withdrawn (the file is removed; no access from the next epoch on).
    #[serde(default)]
    pub revoked: bool,
    /// Target after unlocking.
    pub open: Option<ItemId>,
}

/// An access area in the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceRecord {
    /// Short name in the project (never published).
    pub name: String,
    /// Area ID (`s-` + 128 random bits).
    pub id: String,
    /// Title for display in the client (`catalog/0.title`, sealed).
    #[serde(default)]
    pub title: String,
    /// Level.
    pub tier: Tier,
    /// Newest epoch.
    pub epoch: u32,
    /// Items.
    #[serde(default)]
    pub items: BTreeSet<ItemId>,
    /// Links (level "static").
    #[serde(default)]
    pub links: Vec<LinkRecord>,
    /// Accesses ended since the last epoch (notice in Studio).
    #[serde(default)]
    pub ended_since_epoch: u32,
}

/// Content of `access.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessFile {
    /// Items only for signed-in accounts (`realms@1`).
    #[serde(default)]
    pub members: BTreeSet<ItemId>,
    /// Access areas.
    #[serde(default)]
    pub spaces: Vec<SpaceRecord>,
}

/// Secrets of an area.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct SpaceSecrets {
    /// Epoch → key (Base64).
    pub keys: BTreeMap<u32, String>,
    /// Locator → link secret.
    #[serde(default)]
    pub links: BTreeMap<String, LinkSecret>,
}

/// Secret of a link.
#[derive(Clone, Serialize, Deserialize)]
pub struct LinkSecret {
    /// Link secret (Base64, 32 bytes).
    pub secret: String,
    /// Argon2id result of the passphrase (Base64) and parameters, if with a passphrase.
    pub pass_key: Option<String>,
    /// Parameter.
    pub kdf: Option<LinkKdf>,
}

impl AccessFile {
    /// Path in the project.
    pub fn path(p: &Project) -> std::path::PathBuf {
        p.path("access.json")
    }

    /// Load (empty if the file does not exist).
    pub fn load(p: &Project) -> Result<Self> {
        Ok(fsutil::read_json_opt(&Self::path(p))?.unwrap_or_default())
    }

    /// Save.
    pub fn save(&self, p: &Project) -> Result<()> {
        fsutil::write_json_pretty(&Self::path(p), self)
    }

    /// Area by short name or ID.
    pub fn space(&self, name: &str) -> Result<&SpaceRecord> {
        self.spaces
            .iter()
            .find(|s| s.name == name || s.id == name)
            .ok_or_else(|| CliError::Usage(format!("access area {name} does not exist")))
    }

    fn space_mut(&mut self, name: &str) -> Result<&mut SpaceRecord> {
        self.spaces
            .iter_mut()
            .find(|s| s.name == name || s.id == name)
            .ok_or_else(|| CliError::Usage(format!("access area {name} does not exist")))
    }

    /// Where is an item? `None` = public, `Some("members")` or the area ID.
    pub fn placement(&self, item: &ItemId) -> Option<&str> {
        if self.members.contains(item) {
            return Some(MEMBERS);
        }
        self.spaces
            .iter()
            .find(|s| s.items.contains(item))
            .map(|s| s.id.as_str())
    }

    /// All non-public items.
    pub fn hidden(&self) -> BTreeSet<ItemId> {
        let mut out = self.members.clone();
        for s in &self.spaces {
            out.extend(s.items.iter().cloned());
        }
        out
    }
}

fn secret_label(id: &str) -> ItemId {
    ItemId::new(id)
}

/// Loads the secrets of an area.
pub fn load_secrets(p: &Project, id: &str, pw: &mut Passphrases) -> Result<SpaceSecrets> {
    crate::secrets::load(p, &secret_label(id), "space", pw)
}

fn save_secrets(p: &Project, id: &str, s: &SpaceSecrets, pw: &mut Passphrases) -> Result<()> {
    crate::secrets::save(p, &secret_label(id), "space", s, pw)
}

fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 40
        && n.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `fsip space create <name>`: new area with a first epoch.
pub fn create(
    p: &Project,
    name: &str,
    title: &str,
    tier: Tier,
    pw: &mut Passphrases,
) -> Result<SpaceRecord> {
    if !valid_name(name) {
        return Err(CliError::Usage(
            "name: a–z, 0–9, - (at most 40 characters)".into(),
        ));
    }
    let mut f = AccessFile::load(p)?;
    if f.spaces.iter().any(|s| s.name == name) {
        return Err(CliError::Usage(format!(
            "access area {name} already exists"
        )));
    }
    let rec = SpaceRecord {
        name: name.into(),
        id: fsip_trust::spaces::new_space_id(),
        title: title.into(),
        tier,
        epoch: 1,
        items: BTreeSet::new(),
        links: Vec::new(),
        ended_since_epoch: 0,
    };
    let mut sec = SpaceSecrets::default();
    sec.keys
        .insert(1, B64.encode(fsip_trust::spaces::new_key().as_ref()));
    save_secrets(p, &rec.id, &sec, pw)?;
    f.spaces.push(rec.clone());
    f.save(p)?;
    Ok(rec)
}

/// Assigns an item to a location: `members`, area (name) or public (`None`).
pub fn place(p: &Project, item: &ItemId, to: Option<&str>) -> Result<()> {
    if is_space_id(item.as_str()) {
        return Err(CliError::Usage("item ID has the form of an area ID".into()));
    }
    let mut f = AccessFile::load(p)?;
    f.members.remove(item);
    for s in &mut f.spaces {
        s.items.remove(item);
    }
    match to {
        None => {}
        Some(MEMBERS) => {
            f.members.insert(item.clone());
        }
        Some(name) => {
            f.space_mut(name)?.items.insert(item.clone());
        }
    }
    f.save(p)
}

/// Result of `fsip space link`.
pub struct NewLink {
    /// The link (visible only now).
    pub link: Zeroizing<String>,
    /// Passphrase (visible only now), if generated.
    pub passphrase: Option<Zeroizing<String>>,
    /// Locator.
    pub locator: String,
}

/// Minimum length and strength for custom passphrases of static links.
pub fn check_passphrase(pass: &str) -> Result<()> {
    if !fsip_trust::spaces::passphrase_strong_enough(pass, &fsip_admin::words::WORDS) {
        return Err(CliError::Usage(format!(
            "passphrase too weak: at least {} characters and {} bits (e.g. --generate-passphrase). \
             Anyone with the link can guess offline as often as they like.",
            fsip_protocol::spaces::PASSPHRASE_MIN_CHARS,
            fsip_protocol::spaces::PASSPHRASE_MIN_BITS
        )));
    }
    Ok(())
}

/// Words of a generated passphrase for static links (8 × 8 bits = 64 bits).
pub const GENERATED_WORDS: usize = 8;

/// Generated passphrase from [`GENERATED_WORDS`] distinct words (64 bits).
pub fn generate_passphrase() -> Zeroizing<String> {
    loop {
        let p = fsip_admin::words::passphrase(GENERATED_WORDS);
        let mut w: Vec<&str> = p.split(' ').collect();
        w.sort_unstable();
        w.dedup();
        if w.len() == GENERATED_WORDS {
            return Zeroizing::new(p);
        }
    }
}

/// `fsip space link <name>`: creates a link secret; the link file is created when
/// publishing.
#[allow(clippy::too_many_arguments)]
pub fn new_link(
    p: &Project,
    name: &str,
    host: &str,
    label: &str,
    passphrase: Option<&str>,
    generate: bool,
    not_after: Option<UtcTime>,
    open: Option<ItemId>,
    pw: &mut Passphrases,
) -> Result<NewLink> {
    let mut f = AccessFile::load(p)?;
    let space = f.space(name)?.clone();
    if space.tier != Tier::Static {
        return Err(CliError::Usage(
            "links exist only at level \"static\"; for \"server\" use `fsip codes create --space`"
                .into(),
        ));
    }
    let pass: Option<Zeroizing<String>> = match (passphrase, generate) {
        (Some(_), true) => {
            return Err(CliError::Usage(
                "--passphrase and --generate-passphrase are mutually exclusive".into(),
            ));
        }
        (Some(p), false) => {
            check_passphrase(p)?;
            Some(Zeroizing::new(p.to_owned()))
        }
        (None, true) => Some(generate_passphrase()),
        (None, false) => None,
    };
    let server_id = p.server_id()?;
    let secret = fsip_trust::spaces::new_link_secret();
    let locator = fsip_trust::spaces::link_locator(&secret, &server_id);
    let mut sec = load_secrets(p, &space.id, pw)?;
    let (pass_key, kdf) = match &pass {
        Some(pp) => {
            let kdf = fsip_trust::spaces::new_kdf();
            let k = fsip_trust::spaces::passphrase_key(pp, &kdf)?;
            (Some(B64.encode(k.as_ref())), Some(kdf))
        }
        None => (None, None),
    };
    sec.links.insert(
        locator.clone(),
        LinkSecret {
            secret: B64.encode(secret.as_ref()),
            pass_key,
            kdf,
        },
    );
    save_secrets(p, &space.id, &sec, pw)?;
    f.space_mut(name)?.links.push(LinkRecord {
        locator: locator.clone(),
        label: label.to_owned(),
        created: UtcTime::now_system(),
        not_after,
        passphrase: pass.is_some(),
        revoked: false,
        open,
    });
    f.save(p)?;
    let sid = server_id.to_string();
    let link = Zeroizing::new(format!(
        "fsip://{host}/unlock?sid={}#{}",
        sid.trim_start_matches("sha256:"),
        fsip_trust::spaces::link_secret_text(&secret).as_str()
    ));
    fsip_protocol::link::FsipLink::parse(&link)
        .map_err(|e| CliError::Usage(format!("invalid link: {e}")))?;
    Ok(NewLink {
        link,
        passphrase: pass,
        locator,
    })
}

/// `fsip space unlink <locator>`: withdraws a link (the file is removed on the next
/// publish). With `rotate` a new epoch starts at the same time.
pub fn revoke_link(
    p: &Project,
    locator: &str,
    rotate_now: bool,
    pw: &mut Passphrases,
) -> Result<String> {
    let mut f = AccessFile::load(p)?;
    let space = f
        .spaces
        .iter_mut()
        .find(|s| s.links.iter().any(|l| l.locator == locator))
        .ok_or_else(|| CliError::Usage(format!("link {locator} does not exist")))?;
    for l in &mut space.links {
        if l.locator == locator {
            l.revoked = true;
        }
    }
    space.ended_since_epoch += 1;
    let name = space.name.clone();
    let id = space.id.clone();
    f.save(p)?;
    let mut sec = load_secrets(p, &id, pw)?;
    sec.links.remove(locator);
    save_secrets(p, &id, &sec, pw)?;
    if rotate_now {
        rotate(p, &name, pw)?;
    }
    Ok(name)
}

/// `fsip space rotate <name>`: new epoch. New and changed files (and always the
/// root) are sealed with the new key; withdrawn links never get it.
pub fn rotate(p: &Project, name: &str, pw: &mut Passphrases) -> Result<u32> {
    let mut f = AccessFile::load(p)?;
    let space = f.space_mut(name)?;
    space.epoch += 1;
    space.ended_since_epoch = 0;
    let (id, epoch) = (space.id.clone(), space.epoch);
    f.save(p)?;
    let mut sec = load_secrets(p, &id, pw)?;
    sec.keys
        .insert(epoch, B64.encode(fsip_trust::spaces::new_key().as_ref()));
    save_secrets(p, &id, &sec, pw)?;
    Ok(epoch)
}

/// Key of an epoch.
pub fn key_of(sec: &SpaceSecrets, epoch: u32) -> Result<Zeroizing<[u8; 32]>> {
    let raw = Zeroizing::new(
        B64.decode(
            sec.keys
                .get(&epoch)
                .ok_or_else(|| CliError::Usage(format!("key of epoch {epoch} missing")))?,
        )
        .map_err(|_| CliError::Usage("area key unreadable".into()))?,
    );
    let arr: [u8; 32] = raw
        .as_slice()
        .try_into()
        .map_err(|_| CliError::Usage("area key: 32 bytes".into()))?;
    Ok(Zeroizing::new(arr))
}

/// Link file for a link with all current epoch keys.
pub fn link_file(
    p: &Project,
    space: &SpaceRecord,
    rec: &LinkRecord,
    sec: &SpaceSecrets,
) -> Result<(String, Vec<u8>)> {
    let ls = sec
        .links
        .get(&rec.locator)
        .ok_or_else(|| CliError::Usage(format!("secret for link {} missing", rec.locator)))?;
    let raw = Zeroizing::new(
        B64.decode(&ls.secret)
            .map_err(|_| CliError::Usage("link secret unreadable".into()))?,
    );
    let secret: [u8; 32] = raw
        .as_slice()
        .try_into()
        .map_err(|_| CliError::Usage("link secret: 32 bytes".into()))?;
    let payload = LinkPayload {
        space: space.id.clone(),
        keys: sec
            .keys
            .iter()
            .map(|(e, k)| fsip_protocol::spaces::EpochKey {
                epoch: *e,
                key: k.clone(),
            })
            .collect(),
        open: rec.open.clone().map(|item| LinkOpen { item: Some(item) }),
        not_after: rec.not_after,
    };
    let server_id = p.server_id()?;
    let (locator, file) = match (&ls.pass_key, &ls.kdf) {
        (Some(pk), Some(kdf)) => {
            let pk = Zeroizing::new(
                B64.decode(pk)
                    .map_err(|_| CliError::Usage("passphrase key unreadable".into()))?,
            );
            let pk: [u8; 32] = pk
                .as_slice()
                .try_into()
                .map_err(|_| CliError::Usage("passphrase key: 32 bytes".into()))?;
            fsip_trust::spaces::seal_link_with_key(&secret, &server_id, &payload, kdf.clone(), &pk)?
        }
        _ => fsip_trust::spaces::seal_link(&secret, &server_id, &payload, None, None)?,
    };
    let bytes = serde_json::to_vec_pretty(&file).map_err(crate::error::json_err("link"))?;
    Ok((locator, bytes))
}

/// Seals a file of an area and writes it under `{pub}/sealed/`.
pub fn seal_into(
    out: &mut crate::publish::output::Output,
    key: &[u8; 32],
    server_id: &fsip_protocol::ServerId,
    space: &str,
    epoch: u32,
    plain: &[u8],
) -> Result<Sha256Hash> {
    let sealed = fsip_trust::spaces::seal(key, server_id, space, epoch, plain)?;
    out.content_raw("sealed", &sealed)
}

/// Payload of a pointer to an area snapshot.
pub fn pointer_payload(
    space: &str,
    snapshot: SealedRef,
    epoch: u32,
    now: UtcTime,
    days: u32,
) -> SpacePointer {
    SpacePointer {
        space: space.into(),
        snapshot,
        epoch,
        expires: now.plus_seconds(i64::from(days) * 86_400),
        server_time: Some(now),
    }
}

/// Pointer to an area snapshot (signed).
pub fn pointer(
    space: &str,
    snapshot: SealedRef,
    epoch: u32,
    now: UtcTime,
    days: u32,
    key: &KeyPair,
) -> Result<Vec<u8>> {
    let p = pointer_payload(space, snapshot, epoch, now, days);
    Ok(sign_json(PayloadKind::SpacePointer, &p, &[key])?.file)
}

/// Payload of the pointer to `members`.
pub fn realm_pointer_payload(snapshot: FileRef, now: UtcTime, days: u32) -> RealmPointer {
    RealmPointer {
        realm: MEMBERS.into(),
        snapshot,
        expires: now.plus_seconds(i64::from(days) * 86_400),
        server_time: Some(now),
    }
}

/// Pointer to `members` (for `{me}/realm-pointer`, signed).
pub fn realm_pointer(snapshot: FileRef, now: UtcTime, days: u32, key: &KeyPair) -> Result<Vec<u8>> {
    let p = realm_pointer_payload(snapshot, now, days);
    Ok(sign_json(PayloadKind::RealmPointer, &p, &[key])?.file)
}

/// Flat root of an area.
pub fn scoped_root(
    version: u64,
    expires: UtcTime,
    files: FileMap,
    realm: Option<&str>,
    space: Option<&str>,
    sealed: Option<BTreeMap<String, Sha256Hash>>,
) -> Snapshot {
    let mut s = Snapshot::public(version, expires, Vec::new());
    s.files = Some(files);
    s.realm = realm.map(str::to_owned);
    s.space = space.map(str::to_owned);
    s.sealed = sealed;
    s
}

// ---------------------------------------------------------------------------
// Leak check
// ---------------------------------------------------------------------------

/// A finding of the leak check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Leak {
    /// File (relative to the output folder).
    pub file: String,
    /// What was found (item ID, name, image).
    pub what: String,
    /// Item concerned.
    pub item: String,
}

/// Traces of an item to search for: ID, names (all languages, from 4 characters), images.
pub fn traces(it: &Item) -> Vec<String> {
    let mut v = vec![it.entry.id.to_string()];
    let mut names = Vec::new();
    match &it.entry.name {
        fsip_protocol::LocalizedText::Plain(s) => names.push(s.clone()),
        fsip_protocol::LocalizedText::Map(m) => names.extend(m.values().cloned()),
    }
    for n in names {
        if n.chars().count() >= 4 {
            v.push(n);
        }
    }
    v.push(it.entry.icon.to_hex());
    for m in it.media.iter().flatten() {
        v.push(m.asset.to_hex());
    }
    v
}

/// Searches files for traces of non-public items. JSON is additionally decoded as
/// text and searched (Unicode escapes), including translation keys.
pub fn leak_scan(
    root: &std::path::Path,
    files: &BTreeSet<String>,
    hidden: &[(String, Vec<String>)],
) -> Vec<Leak> {
    let mut out = Vec::new();
    for f in files {
        let Ok(bytes) = std::fs::read(root.join(f)) else {
            continue;
        };
        // DSSE envelopes carry the content Base64-encoded.
        let mut texts = vec![String::from_utf8_lossy(&bytes).into_owned()];
        if let Ok(env) = fsip_protocol::Envelope::from_slice(&bytes) {
            if let Ok(pl) = env.payload_bytes() {
                texts.push(String::from_utf8_lossy(&pl).into_owned());
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&pl) {
                    texts.push(v.to_string());
                }
            }
        }
        for (item, needles) in hidden {
            for n in needles {
                if texts.iter().any(|t| t.contains(n.as_str())) {
                    out.push(Leak {
                        file: f.clone(),
                        what: n.clone(),
                        item: item.clone(),
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_passphrases() {
        assert!(valid_name("patrons"));
        assert!(!valid_name("Patrons"));
        assert!(check_passphrase("short").is_err());
        assert!(check_passphrase(&generate_passphrase()).is_ok());
    }
}
