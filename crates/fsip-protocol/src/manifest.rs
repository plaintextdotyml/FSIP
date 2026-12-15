//! Release manifest: signed head and hash-bound parts (spec §7, §8).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;
use sha2::{Digest, Sha256};

use crate::common::{ItemId, PlatformTarget};
use crate::enums::{ChunkEncoding, SaveBase};
use crate::error::ProtocolError;
use crate::hash::{ServerId, Sha256Hash};
use crate::tagged::{KnownTags, OpenTagged};
use crate::text::LocalizedText;

/// Head `{pub}/manifests/{hash}.json` (role `targets`, with a delegation also the publisher).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseManifest {
    /// Item.
    pub item: ItemId,
    /// Release number.
    pub seq: u64,
    /// Platform.
    pub target: PlatformTarget,
    /// Total size unpacked.
    pub size: u64,
    /// Parts, at most one per bucket.
    pub parts: Vec<PartRef>,
    /// Launch entries.
    pub launch: Option<Vec<LaunchEntry>>,
    /// Save game paths.
    pub save_paths: Option<Vec<SavePath>>,
    /// Install steps.
    pub install_steps: Option<Vec<InstallStep>>,
    /// Target relative to the base app with `relations.extends`.
    pub target_dir: Option<String>,
    /// Wrapped content keys (selling without a backend, spec §8).
    pub license_wrapped_keys: Option<Vec<LicenseWrappedKey>>,
    /// Content keys in the sealed manifest of an access area (`spaces@1` spec §6.9,
    /// only with `access: free`). A manifest with `keys` MUST NEVER be in the public tree.
    pub keys: Option<Vec<crate::entitlements::ContentKeyEntry>>,
    /// Chunking hint (e.g. `fastcdc`).
    pub chunking: Option<String>,
    /// Selectable parts of the files (spec §7 "Components", change 2027-01-J1).
    pub components: Option<Vec<crate::components::Component>>,
    /// Groups of components.
    pub component_groups: Option<Vec<crate::components::ComponentGroup>>,
}

impl ReleaseManifest {
    /// Launch entry by ID.
    pub fn launch_by_id(&self, id: &str) -> Option<&LaunchEntry> {
        self.launch.as_ref()?.iter().find(|l| l.id == id)
    }

    /// Structural rules (spec §7): at most 256 parts, each bucket once, `env` only with
    /// the item ID prefix, every `launch` reference exists, `url_handler.scheme`
    /// equals the item ID, `env_var` with prefix and not `PATH`/`LD_*`/`DYLD_*`.
    pub fn validate_structure(&self) -> Result<(), ProtocolError> {
        let inv = |m: String| Err(ProtocolError::Invalid(m));
        if self.parts.len() > 256 {
            return inv("more than 256 parts".into());
        }
        let mut buckets = BTreeSet::new();
        for p in &self.parts {
            if !buckets.insert(p.bucket) {
                return inv(format!("bucket {} more than once in parts", p.bucket));
            }
        }
        let prefix = self.item.env_prefix();
        for l in self.launch.iter().flatten() {
            for k in l.env.iter().flat_map(BTreeMap::keys) {
                if !k.starts_with(&prefix) {
                    return inv(format!("launch.env {k} without prefix {prefix}"));
                }
            }
        }
        for step in self.install_steps.iter().flatten() {
            let OpenTagged::Known(step) = step else {
                continue;
            };
            if let Some(l) = step.launch_ref() {
                if self.launch_by_id(l).is_none() {
                    return inv(format!("install step refers to unknown launch {l}"));
                }
            }
            match step {
                KnownStep::UrlHandler { scheme, .. } if scheme != self.item.as_str() => {
                    return inv(format!("url_handler.scheme {scheme} is not the item ID"));
                }
                KnownStep::UrlHandler { scheme, .. } if is_reserved_scheme(scheme) => {
                    return inv(format!("url_handler.scheme {scheme} is reserved"));
                }
                KnownStep::EnvVar { name, .. } => {
                    if !name.starts_with(&prefix) || is_forbidden_env(name) {
                        return inv(format!("env_var {name} not allowed"));
                    }
                }
                KnownStep::FileAssociation { extension, .. } if is_blocked_extension(extension) => {
                    return inv(format!("file extension {extension} blocked"));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// URL schemes no item may claim (spec §7 `url_handler`, K31): the client's own
/// scheme and common schemes already taken by the operating system.
pub const RESERVED_SCHEMES: &[&str] = &[
    "fsip",
    "fsip-studio",
    "http",
    "https",
    "file",
    "mailto",
    "ftp",
    "ftps",
    "sftp",
    "ssh",
    "data",
    "blob",
    "javascript",
    "vbscript",
    "about",
    "ws",
    "wss",
    "tel",
    "sms",
    "news",
    "nntp",
    "irc",
    "ldap",
    "smb",
    "nfs",
    "telnet",
    "jar",
    "chrome",
    "edge",
    "resource",
    "steam",
    "itms",
    "itms-apps",
    "macappstore",
    "ms-settings",
    "ms-windows-store",
    "ms-appinstaller",
    "search-ms",
    "shell",
    "x-apple",
    "x-callback-url",
    "applewebdata",
    "content",
    "intent",
    "market",
];

/// Is `scheme` reserved (case-insensitive comparison)? All
/// schemes with the prefix `fsip` (`fsip-…`, `fsip+…`, `fsip.…`) are reserved too,
/// so that no item can intercept or imitate the client's links.
pub fn is_reserved_scheme(scheme: &str) -> bool {
    let s = scheme.to_ascii_lowercase();
    s.starts_with("fsip") || RESERVED_SCHEMES.contains(&s.as_str())
}

fn is_forbidden_env(name: &str) -> bool {
    name == "PATH" || name.starts_with("LD_") || name.starts_with("DYLD_")
}

/// Block list for `file_association` (spec §7), case-insensitive comparison.
pub const BLOCKED_EXTENSIONS: &[&str] = &[
    ".exe",
    ".com",
    ".bat",
    ".cmd",
    ".ps1",
    ".psm1",
    ".vbs",
    ".vbe",
    ".js",
    ".jse",
    ".wsf",
    ".wsh",
    ".hta",
    ".msi",
    ".msp",
    ".msc",
    ".lnk",
    ".url",
    ".scr",
    ".pif",
    ".reg",
    ".inf",
    ".cpl",
    ".dll",
    ".sys",
    ".jar",
    ".appx",
    ".msix",
    ".appinstaller",
    ".application",
    ".sh",
    ".bash",
    ".zsh",
    ".run",
    ".command",
    ".app",
    ".pkg",
    ".dmg",
    ".so",
    ".dylib",
    ".desktop",
    ".appimage",
];

/// Additional extensions the reference client blocks beyond the specification:
/// package formats and scripts whose default program would run or install
/// them. Applies to `file_association` (spec §7) and to "Open with default program".
pub const CLIENT_BLOCKED_EXTENSIONS: &[&str] = &[
    ".deb",
    ".rpm",
    ".snap",
    ".flatpak",
    ".flatpakref",
    ".flatpakrepo",
    ".apk",
    ".mpkg",
    ".xpi",
    ".ksh",
    ".csh",
    ".fish",
    ".py",
    ".pyw",
    ".pyc",
    ".pl",
    ".rb",
    ".php",
    ".scpt",
    ".applescript",
    ".workflow",
    ".terminal",
    ".action",
    ".gadget",
    ".sct",
    ".wsc",
    ".xbap",
    ".settingcontent-ms",
];

/// Is the extension on a fixed block list (specification or client)?
/// One source for `fsip-install` and for opening files in the client. The
/// additional check against `PATHEXT` is up to the operating system part.
pub fn is_blocked_extension(ext: &str) -> bool {
    BLOCKED_EXTENSIONS
        .iter()
        .chain(CLIENT_BLOCKED_EXTENSIONS)
        .any(|b| b.eq_ignore_ascii_case(ext))
}

/// Extension of a file name with a dot (`.pdf`), regardless of path components.
/// Names without a dot or with only a leading dot (`.profile`) have no extension.
pub fn file_extension(name: &str) -> Option<&str> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let i = base.rfind('.')?;
    (i > 0).then(|| &base[i..])
}

/// Bucket of a file in the manifest: first byte of SHA-256(path) (spec §7).
pub fn file_bucket(path: &str) -> u8 {
    Sha256::digest(path.as_bytes())[0]
}

/// Reference to a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartRef {
    /// Hash of the part.
    pub hash: Sha256Hash,
    /// Bucket 0–255.
    pub bucket: u8,
}

/// Launch entry.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchEntry {
    /// ID.
    pub id: String,
    /// Display name.
    pub label: Option<LocalizedText>,
    /// Program relative to the install folder.
    pub exec: String,
    /// Arguments.
    pub args: Option<Vec<String>>,
    /// Working folder.
    pub workdir: Option<String>,
    /// Environment (only with the item ID prefix).
    pub env: Option<BTreeMap<String, String>>,
    /// Only applies if these components are installed (change 2027-01-J1).
    pub components: Option<Vec<String>>,
}

/// Save game path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavePath {
    /// Base.
    pub base: SaveBase,
    /// Relative path.
    pub path: String,
}

/// Wrapped content key (spec §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicenseWrappedKey {
    /// Key ID as in the chunks.
    pub key_id: String,
    /// 12 Bytes, Base64.
    pub nonce: String,
    /// Ciphertext + tag, 48 bytes, Base64.
    pub wrapped: String,
}

/// Port or range `from-to`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PortSpec {
    /// Single port.
    Single(u16),
    /// Range as text.
    Range(String),
}

/// Reference to a runtime (spec §7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeRef {
    /// Server-ID.
    pub server: ServerId,
    /// HTTPS origin.
    pub origin: String,
    /// Item.
    pub item: ItemId,
    /// Minimum `seq`.
    pub min_seq: u64,
}

/// Known install step (spec §7).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum KnownStep {
    /// Shortcut.
    Shortcut {
        /// Start-ID.
        launch: String,
        /// Display name.
        label: Option<LocalizedText>,
        /// Also on the desktop.
        desktop: Option<bool>,
        /// Only applies with this component (change 2027-01-J1).
        component: Option<String>,
    },
    /// File type.
    FileAssociation {
        /// Extension with a dot.
        extension: String,
        /// Start-ID.
        launch: String,
        /// MIME-Typ.
        mime_type: Option<String>,
        /// Display name.
        label: Option<LocalizedText>,
        /// Only applies with this component (change 2027-01-J1).
        component: Option<String>,
    },
    /// Link-Schema (= Item-ID).
    UrlHandler {
        /// Schema.
        scheme: String,
        /// Start-ID.
        launch: String,
        /// Only applies with this component (change 2027-01-J1).
        component: Option<String>,
    },
    /// Environment variable.
    EnvVar {
        /// Name with prefix.
        name: String,
        /// Value.
        value: String,
        /// Only applies with this component (change 2027-01-J1).
        component: Option<String>,
    },
    /// Registry entry.
    Registry {
        /// `HKCU` or `HKLM`.
        hive: String,
        /// Key below `Software\<Publisher>\<App>`.
        key: String,
        /// Value name (missing = default value).
        name: Option<String>,
        /// Type.
        value_type: String,
        /// Value.
        value: serde_json::Value,
        /// Only applies with this component (change 2027-01-J1).
        component: Option<String>,
    },
    /// Runtime.
    Runtime {
        /// Reference.
        #[serde(rename = "ref")]
        reference: RuntimeRef,
        /// Only applies with this component (change 2027-01-J1).
        component: Option<String>,
    },
    /// Firewall rule (inbound only, this program only).
    FirewallRule {
        /// Program in the install folder.
        program: String,
        /// `tcp` or `udp`.
        protocol: String,
        /// Ports.
        ports: Vec<PortSpec>,
        /// Only applies with this component (change 2027-01-J1).
        component: Option<String>,
    },
    /// Background service (own restricted account).
    Service {
        /// Program.
        program: String,
        /// `auto`, `delayed`, `manual`.
        start: String,
        /// Arguments.
        args: Option<Vec<String>>,
        /// Display name.
        label: Option<LocalizedText>,
        /// Only applies with this component (change 2027-01-J1).
        component: Option<String>,
    },
    /// Driver (the client always warns).
    KernelDriver {
        /// Driver file.
        driver: String,
        /// Only applies with this component (change 2027-01-J1).
        component: Option<String>,
    },
}

impl KnownStep {
    /// Component the step is bound to (`None` = base part).
    pub fn component(&self) -> Option<&str> {
        match self {
            Self::Shortcut { component, .. }
            | Self::FileAssociation { component, .. }
            | Self::UrlHandler { component, .. }
            | Self::EnvVar { component, .. }
            | Self::Registry { component, .. }
            | Self::Runtime { component, .. }
            | Self::FirewallRule { component, .. }
            | Self::Service { component, .. }
            | Self::KernelDriver { component, .. } => component.as_deref(),
        }
    }

    /// Program or driver file the step points to.
    pub fn program_path(&self) -> Option<&str> {
        match self {
            Self::FirewallRule { program, .. } | Self::Service { program, .. } => Some(program),
            Self::KernelDriver { driver, .. } => Some(driver),
            _ => None,
        }
    }

    /// Name of the step as in the JSON.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Shortcut { .. } => "shortcut",
            Self::FileAssociation { .. } => "file_association",
            Self::UrlHandler { .. } => "url_handler",
            Self::EnvVar { .. } => "env_var",
            Self::Registry { .. } => "registry",
            Self::Runtime { .. } => "runtime",
            Self::FirewallRule { .. } => "firewall_rule",
            Self::Service { .. } => "service",
            Self::KernelDriver { .. } => "kernel_driver",
        }
    }

    /// Reference to a launch ID, if the step has one.
    pub fn launch_ref(&self) -> Option<&str> {
        match self {
            Self::Shortcut { launch, .. }
            | Self::FileAssociation { launch, .. }
            | Self::UrlHandler { launch, .. } => Some(launch),
            _ => None,
        }
    }

    /// Does the step need admin rights (spec §7, column "Rights")?
    pub fn needs_admin(&self) -> bool {
        match self {
            Self::Registry { hive, .. } => hive == "HKLM",
            Self::Runtime { .. }
            | Self::FirewallRule { .. }
            | Self::Service { .. }
            | Self::KernelDriver { .. } => true,
            _ => false,
        }
    }
}

impl KnownTags for KnownStep {
    fn is_known_tag(tag: &str) -> bool {
        matches!(
            tag,
            "shortcut"
                | "file_association"
                | "url_handler"
                | "env_var"
                | "registry"
                | "runtime"
                | "firewall_rule"
                | "service"
                | "kernel_driver"
        )
    }
}

/// Install step; the client MUST reject unknown steps (spec §7).
pub type InstallStep = OpenTagged<KnownStep>;

/// Unsigned part, bound only via its hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManifestPart {
    /// Files (all in the same bucket).
    pub files: Vec<ManifestEntry>,
}

impl ManifestPart {
    /// All files are in bucket `bucket` (first byte of SHA-256(path)).
    pub fn validate_bucket(&self, bucket: u8) -> Result<(), ProtocolError> {
        for e in &self.files {
            if let OpenTagged::Known(k) = e {
                if file_bucket(k.path()) != bucket {
                    return Err(ProtocolError::Invalid(format!(
                        "{} is not in bucket {bucket}",
                        k.path()
                    )));
                }
            }
        }
        Ok(())
    }
}

/// Entry in a part.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum KnownEntry {
    /// Regular file.
    File {
        /// Relative path, with `/`.
        path: String,
        /// Size.
        size: u64,
        /// Executable.
        exec: Option<bool>,
        /// Chunks in order.
        chunks: Vec<Chunk>,
        /// Component (missing = base part; change 2027-01-J1).
        component: Option<String>,
    },
    /// Symbolic link (relative target inside the install folder).
    Symlink {
        /// Path.
        path: String,
        /// Target.
        target: String,
        /// Component (missing = base part).
        component: Option<String>,
    },
}

impl KnownEntry {
    /// Path of the entry.
    pub fn path(&self) -> &str {
        match self {
            Self::File { path, .. } | Self::Symlink { path, .. } => path,
        }
    }

    /// Component of the entry (`None` = base part).
    pub fn component(&self) -> Option<&str> {
        match self {
            Self::File { component, .. } | Self::Symlink { component, .. } => component.as_deref(),
        }
    }
}

impl KnownTags for KnownEntry {
    fn is_known_tag(tag: &str) -> bool {
        matches!(tag, "file" | "symlink")
    }
}

/// Entry; the client does not silently drop unknown types but rejects them.
pub type ManifestEntry = OpenTagged<KnownEntry>;

/// Chunk (spec §7).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    /// SHA-256 of the transferred bytes.
    pub hash: Sha256Hash,
    /// SHA-256 of the unpacked bytes.
    pub plain_hash: Sha256Hash,
    /// Size unpacked (≤ 16 MiB).
    pub size: u64,
    /// Size as transferred.
    pub stored_size: Option<u64>,
    /// Encoding.
    pub encoding: ChunkEncoding,
    /// Key ID when encrypted.
    pub key_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocklist_and_extension() {
        assert_eq!(file_extension("doc/Manual.PDF"), Some(".PDF"));
        assert_eq!(file_extension("a.tar.gz"), Some(".gz"));
        assert_eq!(file_extension(".profile"), None);
        assert_eq!(file_extension("README"), None);
        assert_eq!(file_extension("x.d\\setup.EXE"), Some(".EXE"));
        for e in [
            ".EXE",
            ".AppImage",
            ".deb",
            ".rpm",
            ".desktop",
            ".lnk",
            ".py",
        ] {
            assert!(is_blocked_extension(e), "{e}");
        }
        for e in [".pdf", ".txt", ".md", ".png", ".html"] {
            assert!(!is_blocked_extension(e), "{e}");
        }
    }
}
