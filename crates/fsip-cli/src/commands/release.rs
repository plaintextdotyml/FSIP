//! `fsip release`: package a build folder, sign the manifest, extend the release list.

use std::path::PathBuf;

use fsip_protocol::releases::{ChangelogEntry, Rollout, UpdatePolicy};
use fsip_protocol::{
    Arch, Item, ItemAccess, ItemId, KnownStep, LaunchEntry, OpenTagged, Os, PayloadKind,
    PlatformTarget, Release, ReleaseList, ReleaseManifest, ReleaseTarget, Sha256Hash,
    UpdatePolicyType, UtcTime,
};
use fsip_trust::sign::sign_json;

use crate::chunker::CHUNKING_HINT;
use crate::error::{CliError, Result};
use crate::fsutil;
use crate::keystore::Passphrases;
use crate::markdown;
use crate::pack::chunk_index::ChunkIndex;
use crate::pack::encode::{Protection, pack};
use crate::pack::license::wrap_for_licenses;
use crate::pack::scan::scan;
use crate::project::Project;
use crate::secrets::{self, ContentKeys, Licenses};

/// Inputs for `fsip release`.
#[derive(Debug, Clone)]
pub struct ReleaseOptions {
    /// Item.
    pub item: ItemId,
    /// Channel.
    pub channel: String,
    /// Display version.
    pub version: String,
    /// Operating system.
    pub os: String,
    /// Architecture.
    pub arch: String,
    /// Minimum OS.
    pub min_os: Option<String>,
    /// Build folder.
    pub build_dir: PathBuf,
    /// Changelog (Markdown).
    pub changelog: Option<PathBuf>,
    /// Changelog category (e.g. `security`).
    pub changelog_category: Option<String>,
    /// Update rule (`optional`, `recommended`, `required`, `security`, `required_by:<RFC3339>`).
    pub update_policy: Option<String>,
    /// Protected (encrypted, license keys).
    pub protected: bool,
    /// Rollout in percent.
    pub rollout: Option<u32>,
    /// Launchable file (relative).
    pub launch: Option<String>,
    /// Launch arguments.
    pub launch_args: Vec<String>,
    /// Create a shortcut (needs `launch`).
    pub shortcut: bool,
    /// Publisher key (required for delegated items, spec §4).
    pub publisher_keys: Vec<PathBuf>,
    /// Component rules (`components.toml`); missing = `items/<id>/components.toml`,
    /// if present (spec §7 "Components").
    pub components: Option<PathBuf>,
}

/// Result of `fsip release`.
#[derive(Debug, Clone)]
pub struct ReleaseReport {
    /// Assigned `seq`.
    pub seq: u64,
    /// Hash of the manifest head.
    pub manifest: Sha256Hash,
    /// New chunks.
    pub new_chunks: usize,
    /// Reused chunks.
    pub reused_chunks: usize,
    /// Neue Bytes.
    pub new_bytes: u64,
    /// Total size.
    pub size: u64,
    /// New key epoch (protected).
    pub new_epoch: Option<String>,
    /// Components whose rules match no file (notice).
    pub unmatched_components: Vec<String>,
}

/// Runs `fsip release`.
pub fn run(p: &Project, o: &ReleaseOptions, pw: &mut Passphrases) -> Result<ReleaseReport> {
    let item: Item = fsutil::read_json(&p.item_path(&o.item))
        .map_err(|_| CliError::Usage(format!("{} unknown: run `fsip add` first", o.item)))?;
    // Free items in an access area: chunks encrypted, keys in the
    // sealed manifest (`spaces@1` spec §6.9).
    let access = crate::access::AccessFile::load(p)?;
    let inline_keys = item.entry.access == ItemAccess::Free
        && access
            .placement(&o.item)
            .is_some_and(fsip_protocol::spaces::is_space_id);
    if !inline_keys {
        check_protection(&item, o.protected)?;
    }
    let protected = o.protected || inline_keys;
    let os = known_or_ext(Os::parse(&o.os), "os")?;
    let arch = known_or_ext(Arch::parse(&o.arch), "arch")?;
    let policy = o.update_policy.as_deref().map(parse_policy).transpose()?;
    if o.rollout.is_some_and(|r| r == 0 || r > 100) {
        return Err(CliError::Usage("--rollout 1 to 100".into()));
    }

    let mut list: ReleaseList =
        fsutil::read_json_opt(&p.releases_path(&o.item))?.unwrap_or_else(|| ReleaseList {
            item: o.item.clone(),
            version: 0,
            default_channel: Some("stable".into()),
            releases: vec![],
            revoked: vec![],
        });
    let seq = choose_seq(&list, o, &os, &arch)?;

    let entries = scan(&o.build_dir)?;
    let comp_file = crate::components::ComponentsFile::load(
        o.components
            .as_deref()
            .unwrap_or(&p.components_path(&o.item)),
    )?;
    let assignment = comp_file.assign(entries.iter().map(|e| e.rel()));
    let extra_launch = comp_file.launch_entries();
    for l in o.launch.iter().chain(extra_launch.iter().map(|l| &l.exec)) {
        if !entries.iter().any(|e| e.rel() == l) {
            return Err(CliError::Usage(format!(
                "launch {l} missing in the build folder"
            )));
        }
    }
    let mut index: ChunkIndex =
        fsutil::read_json_opt(&p.chunk_index_path(&o.item))?.unwrap_or_default();
    let mut keys: ContentKeys = if protected {
        secrets::load(p, &o.item, "content-keys", pw)?
    } else {
        ContentKeys::default()
    };
    let licenses: Licenses = if protected {
        secrets::load(p, &o.item, "licenses", pw)?
    } else {
        Licenses::default()
    };
    // Without a backend (spec §8) a protected item needs license keys; with the
    // `entitlements` profile fsip-serverd hands out the content keys via `{me}/keys`.
    if protected && !inline_keys && licenses.keys.is_empty() && !p.config.has_entitlements() {
        return Err(CliError::Usage(format!(
            "{} has no license keys yet: first run `fsip license add --item {}` \
             (or [dynamic] with the entitlements profile for fsip-serverd)",
            o.item, o.item
        )));
    }

    let mut prot = protected.then_some(Protection {
        keys: &mut keys,
        new_epoch: None,
    });
    let packed = pack(
        p,
        &o.item,
        &entries,
        &assignment.by_path,
        &mut index,
        prot.as_mut(),
    )?;
    let (mut components, component_groups) = comp_file.to_manifest(&packed.component_sizes);
    // A component without a file on this platform (e.g. no server for macOS)
    // is dropped as long as nothing refers to it.
    if let Some(list) = components.as_mut() {
        let used: std::collections::BTreeSet<String> = list
            .iter()
            .flat_map(|c| c.requires.iter().flatten().cloned())
            .chain(
                extra_launch
                    .iter()
                    .flat_map(|l| l.components.iter().flatten().cloned()),
            )
            .collect();
        list.retain(|c| packed.component_sizes.contains_key(&c.id) || used.contains(&c.id));
    }
    let components = components.filter(|l| !l.is_empty());
    let new_epoch = prot.and_then(|x| x.new_epoch);

    let server_id = p.server_id()?;
    let head = ReleaseManifest {
        item: o.item.clone(),
        seq,
        target: PlatformTarget {
            os: os.clone(),
            arch: arch.clone(),
            min_os: o.min_os.clone(),
        },
        size: packed.size,
        parts: packed.parts.clone(),
        launch: {
            let mut l: Vec<LaunchEntry> = o
                .launch
                .iter()
                .map(|exec| LaunchEntry {
                    id: "default".into(),
                    label: None,
                    exec: exec.clone(),
                    args: (!o.launch_args.is_empty()).then(|| o.launch_args.clone()),
                    workdir: Some(".".into()),
                    env: None,
                    components: None,
                })
                .collect();
            l.extend(extra_launch);
            (!l.is_empty()).then_some(l)
        },
        save_paths: None,
        install_steps: (o.shortcut && o.launch.is_some()).then(|| {
            vec![OpenTagged::Known(KnownStep::Shortcut {
                launch: "default".into(),
                label: None,
                desktop: None,
                component: None,
            })]
        }),
        target_dir: None,
        license_wrapped_keys: if protected && !licenses.keys.is_empty() {
            Some(wrap_for_licenses(
                &server_id,
                &o.item,
                &licenses.keys,
                &packed.key_ids,
                &keys,
            )?)
        } else {
            None
        },
        chunking: Some(CHUNKING_HINT.into()),
        components,
        component_groups,
        keys: if inline_keys {
            Some(
                packed
                    .key_ids
                    .iter()
                    .map(|id| {
                        let b64 =
                            keys.epochs.get(id).cloned().ok_or_else(|| {
                                CliError::Key(format!("content key {id} missing"))
                            })?;
                        Ok(fsip_protocol::ContentKeyEntry {
                            key_id: id.clone(),
                            key: b64,
                        })
                    })
                    .collect::<Result<Vec<_>>>()?,
            )
        } else {
            None
        },
    };
    head.validate_structure()?;
    fsip_protocol::components::validate_components(&head)?;
    fsip_protocol::components::validate_component_files(&head, &packed.manifest_parts)?;
    let targets_key = p.role_key("targets", pw)?;
    let publisher = publisher_signers(p, &o.item, &o.publisher_keys, pw)?;
    let mut signers: Vec<&fsip_trust::KeyPair> = vec![&targets_key];
    signers.extend(publisher.iter());
    let signed = sign_json(PayloadKind::Manifest, &head, &signers)?;
    let manifest = signed.file_hash();
    fsutil::write_if_missing(&p.manifest_path(&manifest), &signed.file)?;

    let target = ReleaseTarget {
        os,
        arch,
        min_os: o.min_os.clone(),
        max_os: None,
        libc: None,
        requires_features: None,
        emulation_ok: None,
        system_dependencies: None,
        permissions: None,
        manifest,
    };
    let changelog = o
        .changelog
        .as_ref()
        .map(|path| changelog_blocks(p, path, o.changelog_category.clone()))
        .transpose()?;
    match list.releases.iter_mut().find(|r| r.seq == seq) {
        Some(r) => r.targets.push(target),
        None => list.releases.push(Release {
            seq,
            version: o.version.clone(),
            channel: Some(o.channel.clone()),
            released_at: Some(UtcTime::now_system()),
            release_at: None,
            update_policy: policy,
            rollout: o.rollout.map(|percent| Rollout { percent }),
            targets: vec![target],
            changelog,
        }),
    }
    list.validate_structure()?;

    fsutil::write_json_pretty(&p.chunk_index_path(&o.item), &index)?;
    if protected {
        secrets::save(p, &o.item, "content-keys", &keys, pw)?;
    }
    fsutil::write_json_pretty(&p.releases_path(&o.item), &list)?;
    Ok(ReleaseReport {
        seq,
        manifest,
        new_chunks: packed.new_chunks,
        reused_chunks: packed.reused_chunks,
        new_bytes: packed.new_bytes,
        size: packed.size,
        new_epoch,
        unmatched_components: assignment.unmatched,
    })
}

fn check_protection(item: &Item, protected: bool) -> Result<()> {
    let free = item.entry.access == ItemAccess::Free;
    match (free, protected) {
        (false, false) => Err(CliError::Usage(format!(
            "{} has access={}: chunks MUST be encrypted (spec §7); pass --protected",
            item.entry.id, item.entry.access
        ))),
        (true, true) => Err(CliError::Usage(format!(
            "{} is free (access=free); for protected releases first run `fsip add --item {} --access purchase`",
            item.entry.id, item.entry.id
        ))),
        _ => Ok(()),
    }
}

fn known_or_ext<T: std::fmt::Display + OpenEnumLike>(v: T, what: &str) -> Result<T> {
    if v.known_or_extension() {
        Ok(v)
    } else {
        Err(CliError::Usage(format!(
            "unknown {what} {v} (custom values start with x-)"
        )))
    }
}

/// Common view of the tolerant enumerations.
trait OpenEnumLike {
    fn known_or_extension(&self) -> bool;
}

impl OpenEnumLike for Os {
    fn known_or_extension(&self) -> bool {
        self.is_known() || self.is_extension()
    }
}

impl OpenEnumLike for Arch {
    fn known_or_extension(&self) -> bool {
        self.is_known() || self.is_extension()
    }
}

/// `optional`, `recommended`, `required`, `security` or `required_by:<RFC3339>`.
pub fn parse_policy(s: &str) -> Result<UpdatePolicy> {
    let (kind, deadline) = match s.split_once(':') {
        Some((k, d)) => (k, Some(d)),
        None => (s, None),
    };
    let policy_type = UpdatePolicyType::parse(kind);
    if !policy_type.is_known() {
        return Err(CliError::Usage(format!(
            "--update-policy {kind}: allowed {}",
            UpdatePolicyType::KNOWN.join(", ")
        )));
    }
    let deadline = deadline
        .map(|d| {
            d.parse::<UtcTime>()
                .map_err(|_| CliError::Usage(format!("deadline {d}: expected RFC 3339")))
        })
        .transpose()?;
    if (policy_type == UpdatePolicyType::RequiredBy) != deadline.is_some() {
        return Err(CliError::Usage(
            "required_by needs a deadline (required_by:2027-01-31T00:00:00Z), the others none"
                .into(),
        ));
    }
    Ok(UpdatePolicy {
        policy_type,
        deadline,
    })
}

/// `seq` rules (spec §7): unique per item, increasing across all channels. Another
/// target (os/arch) of the same version in the same channel extends the newest release.
fn choose_seq(list: &ReleaseList, o: &ReleaseOptions, os: &Os, arch: &Arch) -> Result<u64> {
    let latest = list.releases.iter().max_by_key(|r| r.seq);
    if let Some(r) = latest {
        let same = r.version == o.version
            && list.channel_of(r) == Some(o.channel.as_str())
            && !list.is_revoked(r.seq);
        if same {
            if r.targets.iter().any(|t| &t.os == os && &t.arch == arch) {
                return Err(CliError::Usage(format!(
                    "{} {} for {os}/{arch} already exists (seq {}); give a new version",
                    o.item, o.version, r.seq
                )));
            }
            return Ok(r.seq);
        }
    }
    Ok(list.releases.iter().map(|r| r.seq).max().unwrap_or(0) + 1)
}

fn changelog_blocks(
    p: &Project,
    path: &PathBuf,
    category: Option<String>,
) -> Result<Vec<ChangelogEntry>> {
    let md = std::fs::read_to_string(path).map_err(|source| CliError::Io {
        path: path.clone(),
        source,
    })?;
    let base = path.parent().map(PathBuf::from).unwrap_or_default();
    let blocks = markdown::to_blocks(&md, |img| {
        crate::commands::add::store_asset(p, &fsutil::read(&base.join(&img.path))?)
    })?;
    Ok(vec![ChangelogEntry { category, blocks }])
}

/// Publisher key for an item: required with a delegation (threshold),
/// forbidden without one (otherwise a false sense of security).
pub fn publisher_signers(
    p: &Project,
    item: &ItemId,
    paths: &[PathBuf],
    pw: &mut Passphrases,
) -> Result<Vec<fsip_trust::KeyPair>> {
    let keys = paths
        .iter()
        .map(|k| crate::commands::delegate::open_publisher_key(k, pw))
        .collect::<Result<Vec<_>>>()?;
    match crate::commands::delegate::delegation_for(p, item)? {
        Some(d) => crate::commands::delegate::check_publisher_keys(&d, &keys)?,
        None if !keys.is_empty() => {
            return Err(CliError::Usage(format!(
                "{item} is not delegated: first run `fsip delegate add --items {item} …`"
            )));
        }
        None => {}
    }
    Ok(keys)
}
