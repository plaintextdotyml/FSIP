//! Bundled, signed profiles. The client's publisher signs an index
//! (DSSE, `payloadType` [`INDEX_PAYLOAD_TYPE`]) that binds every profile with its version and
//! SHA-256. The profiles themselves stay readable JSON files under
//! `apps/client/core/profiles/`. Store servers do not distribute profiles (appendix B4).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use fsip_protocol::{Envelope, Sha256Hash};
use fsip_trust::KeyPair;
use fsip_trust::dsse::{KeySet, sign_envelope, verify_envelope};
use fsip_trust::keys::PublicKey;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{Profile, merge};
use crate::validate::validate_profile;

/// `payloadType` of the signed index.
pub const INDEX_PAYLOAD_TYPE: &str = "application/vnd.fsip.country-profile-index+json";

/// Public keys of the reference client's publisher (hex, 32 bytes).
/// Development key; replace with the publisher's key before shipping
/// (`fsip profile sign`).
pub const PUBLISHER_KEYS: [&str; 1] =
    ["9b65d0fd459021ce15b2e34df18d2bc6f107fa899e63ea3685e5413a4bbfe65f"];

macro_rules! bundled_files {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_bytes!(concat!("../../../apps/client/core/profiles/", $name)) as &[u8])),*]
    };
}

/// Bundled profile files (file name, bytes).
pub const FILES: [(&str, &[u8]); 11] = bundled_files!(
    "CA.json", "DE.json", "ES.json", "EU.json", "FR.json", "GB.json", "IT.json", "JP.json",
    "MX.json", "RU.json", "US.json",
);

/// Signed index of the bundled profiles.
pub const INDEX: &[u8] = include_bytes!("../../../apps/client/core/profiles/index.dsse.json");

/// Error while loading the profiles.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfileError {
    /// Index signature invalid or from an unknown key.
    #[error("country profiles: signature invalid ({0})")]
    Signature(String),
    /// Index unreadable.
    #[error("country profiles: index invalid ({0})")]
    Index(String),
    /// File missing or hash mismatch.
    #[error("country profile {0}: {1}")]
    File(String, String),
    /// Profile violates the schema.
    #[error("country profile {0} invalid: {1}")]
    Invalid(String, String),
}

/// Index entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexEntry {
    /// Country code.
    pub code: String,
    /// File.
    pub file: String,
    /// Profile version.
    pub version: String,
    /// SHA-256 of the file.
    pub sha256: Sha256Hash,
}

/// Signed index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    /// Format ID `index@1`.
    pub fsip_profiles: String,
    /// Bundle version.
    pub bundle: String,
    /// Issued (`YYYY-MM-DD`).
    pub issued: String,
    /// Publisher.
    pub publisher: String,
    /// Profile.
    pub profiles: Vec<IndexEntry>,
    /// Hosts that may count as official sources (appendix B4, change 2027-01-J).
    #[serde(default)]
    pub official_hosts: Vec<String>,
}

/// Hosts of official sources (law gazettes, official collections, authorities) that
/// `fsip profile sign` writes into the index.
pub const OFFICIAL_HOSTS: [&str; 39] = [
    "capitol.texas.gov",
    "cyber.gouv.fr",
    "dof.gob.mx",
    "elaws.e-gov.go.jp",
    "eur-lex.europa.eu",
    "finance.ec.europa.eu",
    "ico.org.uk",
    "laws-lois.justice.gc.ca",
    "leginfo.legislature.ca.gov",
    "legislation.gov.uk",
    "oag.ca.gov",
    "pravo.gov.ru",
    "publication.pravo.gov.ru",
    "www.agid.gov.it",
    "www.bis.gov",
    "www.boe.es",
    "www.canada.ca",
    "www.cnil.fr",
    "www.copyright.gov",
    "www.die-medienanstalten.de",
    "www.diputados.gob.mx",
    "www.dsca.gob.es",
    "www.ecfr.gov",
    "www.federalregister.gov",
    "www.garanteprivacy.it",
    "www.gesetze-im-internet.de",
    "www.gov.uk",
    "www.govinfo.gov",
    "www.legifrance.gouv.fr",
    "www.legislation.gov.uk",
    "www.legisquebec.gouv.qc.ca",
    "www.no-trouble.caa.go.jp",
    "www.normattiva.it",
    "www.nta.go.jp",
    "www.ontario.ca",
    "www.ppc.go.jp",
    "www.revenuquebec.ca",
    "www.revosax.sachsen.de",
    "www.supremecourt.gov",
];

/// Verified profiles (inheritance not yet applied).
#[derive(Debug, Clone)]
pub struct ProfileSet {
    index: Index,
    key_id: String,
    raw: BTreeMap<String, Value>,
}

impl ProfileSet {
    /// Verifies the index (signature by one of `keys`), hashes and structure of every profile.
    pub fn load(
        index_envelope: &[u8],
        file: &dyn Fn(&str) -> Option<Vec<u8>>,
        keys: &[&str],
    ) -> Result<Self, ProfileError> {
        let env =
            Envelope::from_slice(index_envelope).map_err(|e| ProfileError::Index(e.to_string()))?;
        let pubs: Vec<PublicKey> = keys
            .iter()
            .filter_map(|k| {
                let raw: [u8; 32] = hex::decode(k).ok()?.try_into().ok()?;
                PublicKey::from_bytes(&raw).ok()
            })
            .collect();
        let key_id = pubs.first().map(|p| p.id().to_string()).unwrap_or_default();
        let set = KeySet::new("country-profiles", pubs, 1)
            .map_err(|e| ProfileError::Signature(e.to_string()))?;
        let payload = verify_envelope(&env, INDEX_PAYLOAD_TYPE, &set)
            .map_err(|e| ProfileError::Signature(e.to_string()))?;
        let index: Index =
            serde_json::from_slice(&payload).map_err(|e| ProfileError::Index(e.to_string()))?;
        if index.fsip_profiles != "index@1" {
            return Err(ProfileError::Index("unknown format".into()));
        }
        let mut raw = BTreeMap::new();
        for e in &index.profiles {
            let bytes = file(&e.file)
                .ok_or_else(|| ProfileError::File(e.code.clone(), "missing".into()))?;
            if !e.sha256.matches(&bytes) {
                return Err(ProfileError::File(e.code.clone(), "hash mismatch".into()));
            }
            let v: Value = serde_json::from_slice(&bytes)
                .map_err(|x| ProfileError::Invalid(e.code.clone(), x.to_string()))?;
            let problems = validate_profile(&v);
            if !problems.is_empty() {
                return Err(ProfileError::Invalid(e.code.clone(), problems.join("; ")));
            }
            if v.get("code").and_then(Value::as_str) != Some(e.code.as_str())
                || v.get("version").and_then(Value::as_str) != Some(e.version.as_str())
            {
                return Err(ProfileError::Invalid(
                    e.code.clone(),
                    "code or version differs from the index".into(),
                ));
            }
            raw.insert(e.code.clone(), v);
        }
        Ok(Self { index, key_id, raw })
    }

    /// The verified index.
    pub fn index(&self) -> &Index {
        &self.index
    }

    /// Key ID of the publisher.
    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    /// Codes of all profiles.
    pub fn codes(&self) -> Vec<String> {
        self.raw.keys().cloned().collect()
    }

    /// Unresolved profile.
    pub fn raw(&self, code: &str) -> Option<&Value> {
        self.raw.get(code)
    }

    /// Profile code for a country: the country itself, otherwise `EU` for member states.
    pub fn profile_code_for(&self, country: &str) -> Option<String> {
        let c = country.to_ascii_uppercase();
        let base = c.split('-').next().unwrap_or("").to_owned();
        if self.raw.contains_key(&c) {
            Some(c)
        } else if self.raw.contains_key(&base) {
            Some(base)
        } else if fsip_protocol::markets::EU.contains(&base.as_str()) && self.raw.contains_key("EU")
        {
            Some("EU".into())
        } else {
            None
        }
    }

    fn resolve_value(&self, code: &str, depth: u8) -> Option<Value> {
        let own = self.raw.get(code)?;
        if depth > 4 {
            return Some(own.clone());
        }
        let mut acc = Value::Object(serde_json::Map::new());
        for base in own
            .get("inherits")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if let Some(b) = self.resolve_value(base, depth + 1) {
                acc = merge(&acc, &b);
            }
        }
        let mut out = merge(&acc, own);
        // The head always comes from the country itself (not inherited).
        for k in [
            "code",
            "name",
            "version",
            "as_of",
            "review_by",
            "status",
            "risk_level",
            "inherits",
        ] {
            if let (Some(o), Some(v)) = (out.as_object_mut(), own.get(k)) {
                o.insert(k.to_owned(), v.clone());
            }
        }
        Some(out)
    }

    /// Resolved profile for a country or profile code (with inheritance).
    pub fn resolve(&self, country: &str) -> Option<Profile> {
        let code = self.profile_code_for(country)?;
        self.resolve_value(&code, 0).map(Profile::from_value)
    }
}

/// The bundled profiles, verified once. Errors (e.g. a modified file) apply
/// for the whole runtime: the client then applies no profile and reports that.
pub fn bundled() -> Result<&'static ProfileSet, ProfileError> {
    static SET: OnceLock<Result<ProfileSet, ProfileError>> = OnceLock::new();
    SET.get_or_init(|| {
        ProfileSet::load(
            INDEX,
            &|name| {
                FILES
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, b)| b.to_vec())
            },
            &PUBLISHER_KEYS,
        )
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Re-signs the profiles of a folder (`fsip profile sign`): writes
/// `index.dsse.json`. Every `*.json` file except the index is a profile.
pub fn sign_dir(
    dir: &Path,
    key: &KeyPair,
    bundle: &str,
    issued: &str,
    publisher: &str,
) -> Result<Vec<u8>, ProfileError> {
    let io = |e: std::io::Error| ProfileError::Index(e.to_string());
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map_err(io)?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".json") && !n.starts_with("index"))
        .collect();
    names.sort();
    let mut profiles = Vec::new();
    for n in names {
        let bytes = std::fs::read(dir.join(&n)).map_err(io)?;
        let v: Value = serde_json::from_slice(&bytes)
            .map_err(|e| ProfileError::Invalid(n.clone(), e.to_string()))?;
        let problems = validate_profile(&v);
        if !problems.is_empty() {
            return Err(ProfileError::Invalid(n, problems.join("; ")));
        }
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        profiles.push(IndexEntry {
            code: s("code"),
            file: n,
            version: s("version"),
            sha256: Sha256Hash::of(&bytes),
        });
    }
    let index = Index {
        fsip_profiles: "index@1".into(),
        bundle: bundle.into(),
        issued: issued.into(),
        publisher: publisher.into(),
        profiles,
        official_hosts: OFFICIAL_HOSTS.iter().map(|h| (*h).to_owned()).collect(),
    };
    let payload =
        serde_json::to_vec_pretty(&index).map_err(|e| ProfileError::Index(e.to_string()))?;
    let env = sign_envelope(INDEX_PAYLOAD_TYPE, &payload, &[key]);
    let mut out = env
        .to_vec()
        .map_err(|e| ProfileError::Index(e.to_string()))?;
    out.push(b'\n');
    Ok(out)
}
