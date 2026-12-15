//! `fsip init`: create a server project, generate keys, sign `root/1.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fsip_protocol::server_manifest::{ContactPoint, Legal, Operator};
use fsip_protocol::{LocalizedText, PayloadKind, RoleKeys, Roles, Root, ServerId, UtcTime};
use fsip_trust::KeyPair;
use fsip_trust::sign::{server_id_of_root1, sign_json};

use crate::config::{
    ChunkSection, EndpointsSection, ExpirySection, KeysSection, ProjectConfig, RootSection,
    ServerSection, SnapshotSection,
};
use crate::error::{CliError, Result};
use crate::fsutil;
use crate::keystore::{KdfParams, KeyFile, Passphrases, SaveKeyFile};
use crate::origin::normalize_origin;
use crate::project::{ONLINE_ROLES, Project};

/// Inputs for `fsip init`.
#[derive(Debug, Clone)]
pub struct InitOptions {
    /// Display name.
    pub name: String,
    /// Origins (hostname[:port] or URL).
    pub origins: Vec<String>,
    /// Publisher.
    pub publisher: Option<String>,
    /// Website.
    pub homepage: Option<String>,
    /// Number of root keys.
    pub root_keys: usize,
    /// Root threshold.
    pub root_threshold: u32,
    /// Argon2id-Parameter.
    pub kdf: KdfParams,
    /// Snapshot buckets.
    pub fanout: Vec<u32>,
}

/// Result of `fsip init`.
#[derive(Debug, Clone)]
pub struct InitReport {
    /// Project folder.
    pub dir: PathBuf,
    /// Server-ID.
    pub server_id: ServerId,
    /// Key IDs per role.
    pub key_ids: BTreeMap<String, Vec<String>>,
}

/// Creates the project.
pub fn run(dir: &Path, opts: &InitOptions, pw: &mut Passphrases) -> Result<InitReport> {
    if dir.join(Project::CONFIG).exists() {
        return Err(CliError::Usage(format!(
            "{} already contains an fsip project",
            dir.display()
        )));
    }
    if opts.root_keys == 0
        || opts.root_threshold == 0
        || opts.root_threshold as usize > opts.root_keys
    {
        return Err(CliError::Usage(
            "root: 1 ≤ threshold ≤ number of keys".into(),
        ));
    }
    let origins = opts
        .origins
        .iter()
        .map(|o| normalize_origin(o))
        .collect::<Result<Vec<_>>>()?;
    let config = ProjectConfig {
        server: ServerSection {
            name: LocalizedText::Plain(opts.name.clone()),
            publisher: opts.publisher.clone(),
            homepage: opts.homepage.clone(),
            origins: origins.clone(),
            access: "public".into(),
            languages: vec!["en".into()],
        },
        endpoints: EndpointsSection::default(),
        root: RootSection::default(),
        expiry: ExpirySection::default(),
        snapshot: SnapshotSection {
            fanout: opts.fanout.clone(),
            ..SnapshotSection::default()
        },
        chunks: ChunkSection::default(),
        keys: KeysSection { kdf: opts.kdf },
        dynamic: None,
        delivery: None,
        poll: crate::config::PollSection::default(),
        online: crate::config::OnlineSection::default(),
        look: crate::config::LookSection::default(),
    };
    config.validate()?;
    let project = Project {
        dir: dir.to_path_buf(),
        config,
    };

    // Generate keys and store them encrypted.
    let root_pass = pw.get("root", true)?;
    let mut key_ids: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let root_keys: Vec<KeyPair> = (0..opts.root_keys).map(|_| KeyPair::generate()).collect();
    for (i, k) in root_keys.iter().enumerate() {
        KeyFile::seal("root", k, &root_pass, opts.kdf)?.save(&project.root_key_path(i + 1))?;
        key_ids
            .entry("root".into())
            .or_default()
            .push(k.key_id().to_string());
    }
    let mut online: BTreeMap<&str, KeyPair> = BTreeMap::new();
    for role in ONLINE_ROLES {
        let k = KeyPair::generate();
        KeyFile::seal(role, &k, &pw.get(role, true)?, opts.kdf)?.save(&project.key_path(role))?;
        key_ids
            .entry(role.into())
            .or_default()
            .push(k.key_id().to_string());
        online.insert(role, k);
    }

    let root = build_root(
        &root_keys,
        opts.root_threshold,
        &online,
        &origins,
        project.config.root.expires_days,
        1,
    )?;
    let refs: Vec<&KeyPair> = root_keys.iter().collect();
    let root1 = sign_json(PayloadKind::Root, &root, &refs)?;
    fsutil::write_atomic(&project.root_path(1), &root1.file)?;
    let server_id = server_id_of_root1(&root1);

    project.config.save(&dir.join(Project::CONFIG))?;
    write_legal_template(&project, opts)?;
    fsutil::write_atomic(
        &dir.join(".gitignore"),
        b"# Never commit secrets\nkeys/\nsecrets/\n",
    )?;
    for sub in [
        "items",
        "assets",
        "objects/chunks",
        "objects/manifests",
        "state",
    ] {
        fsutil::ensure_dir(&dir.join(sub))?;
    }
    Ok(InitReport {
        dir: dir.to_path_buf(),
        server_id,
        key_ids,
    })
}

/// Builds a root version from root and online keys.
pub fn build_root(
    root_keys: &[KeyPair],
    threshold: u32,
    online: &BTreeMap<&str, KeyPair>,
    origins: &[String],
    expires_days: u32,
    version: u64,
) -> Result<Root> {
    let mut keys = BTreeMap::new();
    for k in root_keys.iter().chain(online.values()) {
        keys.insert(k.key_id(), k.public_entry());
    }
    let role = |name: &str| -> Result<RoleKeys> {
        let k = online
            .get(name)
            .ok_or_else(|| CliError::Key(format!("key for {name} missing")))?;
        Ok(RoleKeys {
            keyids: vec![k.key_id()],
            threshold: 1,
        })
    };
    Ok(Root {
        version,
        expires: UtcTime::now_system().plus_seconds(i64::from(expires_days) * 86_400),
        keys,
        roles: Roles {
            root: RoleKeys {
                keyids: root_keys.iter().map(KeyPair::key_id).collect(),
                threshold,
            },
            targets: role("targets")?,
            snapshot: role("snapshot")?,
            timestamp: role("timestamp")?,
            entitlements: Some(role("entitlements")?),
        },
        delegations: vec![],
        origins: origins.to_vec(),
    })
}

fn write_legal_template(p: &Project, opts: &InitOptions) -> Result<()> {
    let legal = Legal {
        operator: Some(Operator {
            name: opts.publisher.clone().unwrap_or_else(|| opts.name.clone()),
            ..Operator::default()
        }),
        // No country by default: the operator states the seat of the business
        // (spec §10); the publish check reports it as missing until then.
        country: None,
        contact_points: Some(vec![ContactPoint {
            audience: Some("users".into()),
            languages: Some(vec!["en".into()]),
            ..ContactPoint::default()
        }]),
        ..Legal::default()
    };
    fsutil::write_json_pretty(&p.legal_path(), &legal)
}

/// Text for the output after `fsip init`.
pub fn describe(r: &InitReport) -> String {
    let mut s = format!(
        "Project created: {}\nServer ID: {}\n",
        r.dir.display(),
        r.server_id
    );
    for (role, ids) in &r.key_ids {
        for id in ids {
            s.push_str(&format!("  {role:<13} {id}\n"));
        }
    }
    s.push_str(
        "\nIMPORTANT: the root keys (keys/root-*.key.json) are only needed for key rotation.\n\
         Copy them to a USB stick or print them as a paper backup and then\n\
         remove them from this machine (server guide §1, §2). Publish the server ID above via an\n\
         independent channel (website, DNS `_fsip.<domain>`).\n\
         Next: fill in legal.json (spec §10), then `fsip add`.\n",
    );
    s
}
