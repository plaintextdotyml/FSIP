//! Checking and preparing the install steps **before** the first step (spec §7).
//!
//! The result is a [`StepPlan`] with typed [`Action`]s: all paths are absolute
//! and inside the install folder; all rules from spec §7 are checked. An error in
//! any step rejects the whole installation (all or nothing).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fsip_delivery::SafeRelPath;
use fsip_protocol::manifest::{PortSpec, RuntimeRef, is_blocked_extension};
use fsip_protocol::{ItemId, KnownStep, LaunchEntry, OpenTagged, ReleaseManifest, ServerId};
use serde::{Deserialize, Serialize};

use crate::error::{InstallError, Result};

/// Operating system to plan for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetOs {
    /// Linux (freedesktop).
    Linux,
    /// Windows.
    Windows,
    /// macOS.
    Macos,
}

impl TargetOs {
    /// System this program runs on.
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Macos
        } else {
            Self::Linux
        }
    }

    /// Name for messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Linux => "Linux",
            Self::Windows => "Windows",
            Self::Macos => "macOS",
        }
    }
}

/// Details about the item that are not in the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepContext {
    /// Server ID (for unique names).
    pub server_id: ServerId,
    /// Item.
    pub item: ItemId,
    /// Display name of the item (already translated).
    pub app_name: String,
    /// Install folder (absolute).
    pub install_dir: PathBuf,
    /// Preferred languages for labels.
    pub languages: Vec<String>,
    /// Value of `PATHEXT` (Windows only), for the additional block list.
    pub pathext: Option<String>,
    /// Selected components (spec §7 "Components"). `None` = all (clients without
    /// support, manifests without components). Steps of an unselected
    /// component and steps whose launch entry needs a missing component
    /// are not planned; the helper plans with this selection too and therefore
    /// never executes them.
    #[serde(default)]
    pub components: Option<fsip_protocol::components::Selection>,
}

/// Launch entry with absolute paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedLaunch {
    /// ID from the manifest.
    pub id: String,
    /// Program (absolute, in the install folder).
    pub exec: PathBuf,
    /// Arguments.
    pub args: Vec<String>,
    /// Working folder (absolute, in the install folder).
    pub workdir: PathBuf,
    /// Environment (only with the item prefix, checked by `validate_structure`).
    pub env: BTreeMap<String, String>,
    /// Label.
    pub label: Option<String>,
}

/// Registry hive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hive {
    /// User.
    #[serde(rename = "HKCU")]
    Hkcu,
    /// Machine (admin).
    #[serde(rename = "HKLM")]
    Hklm,
}

impl Hive {
    /// Spelling for `reg.exe`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hkcu => "HKCU",
            Self::Hklm => "HKLM",
        }
    }
}

/// Registry value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum RegValue {
    /// REG_SZ.
    String(String),
    /// REG_EXPAND_SZ.
    ExpandString(String),
    /// REG_MULTI_SZ.
    MultiString(Vec<String>),
    /// REG_DWORD.
    Dword(u32),
    /// REG_QWORD.
    Qword(u64),
}

/// Network protocol of a firewall rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
}

/// Start type of a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceStart {
    /// With the system.
    Auto,
    /// Delayed.
    Delayed,
    /// Manual.
    Manual,
}

/// Verified effect of a step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// Shortcut.
    Shortcut {
        /// Start.
        launch: ResolvedLaunch,
        /// Label.
        label: String,
        /// Also on the desktop.
        desktop: bool,
    },
    /// File type.
    FileAssociation {
        /// Extension in lowercase, with a dot.
        extension: String,
        /// MIME type (checked) or derived.
        mime_type: String,
        /// Label.
        label: String,
        /// Start.
        launch: ResolvedLaunch,
    },
    /// Link-Schema (= Item-ID).
    UrlHandler {
        /// Schema.
        scheme: String,
        /// Start.
        launch: ResolvedLaunch,
    },
    /// User environment variable.
    EnvVar {
        /// Name (with prefix).
        name: String,
        /// Value.
        value: String,
    },
    /// Registry.
    Registry {
        /// Hive.
        hive: Hive,
        /// Key below `Software\<Publisher>\<App>`.
        key: String,
        /// Value name (`None` = default value).
        name: Option<String>,
        /// Value.
        value: RegValue,
    },
    /// Runtime (via the client, see docs).
    Runtime {
        /// Reference.
        reference: RuntimeRef,
    },
    /// Firewall (inbound, this program only).
    FirewallRule {
        /// Program (absolute).
        program: PathBuf,
        /// Protocol.
        protocol: Protocol,
        /// Ports as ranges (from, to).
        ports: Vec<(u16, u16)>,
    },
    /// Service (own restricted account).
    Service {
        /// Program (absolute).
        program: PathBuf,
        /// Start type.
        start: ServiceStart,
        /// Arguments.
        args: Vec<String>,
        /// Label.
        label: String,
    },
    /// Driver (the client always warns).
    KernelDriver {
        /// Driver file (absolute).
        driver: PathBuf,
    },
}

impl Action {
    /// Name of the step as in spec §7.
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

    /// Files in the install folder the step refers to (the helper checks their hash).
    pub fn referenced_files(&self) -> Vec<&Path> {
        match self {
            Self::FirewallRule { program, .. } | Self::Service { program, .. } => vec![program],
            Self::KernelDriver { driver } => vec![driver],
            Self::Shortcut { launch, .. }
            | Self::FileAssociation { launch, .. }
            | Self::UrlHandler { launch, .. } => vec![launch.exec.as_path()],
            _ => vec![],
        }
    }
}

/// A planned step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedStep {
    /// Position in `install_steps`.
    pub index: usize,
    /// Effect.
    pub action: Action,
    /// Needs admin rights (spec §7, column "Rights").
    pub admin: bool,
}

/// All steps of a release, checked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepPlan {
    /// Steps in manifest order.
    pub steps: Vec<PlannedStep>,
}

impl StepPlan {
    /// Steps with user rights.
    pub fn user_steps(&self) -> impl Iterator<Item = &PlannedStep> {
        self.steps.iter().filter(|s| !s.admin)
    }

    /// Steps with admin rights.
    pub fn admin_steps(&self) -> impl Iterator<Item = &PlannedStep> {
        self.steps.iter().filter(|s| s.admin)
    }

    /// Contains a driver (the UI MUST warn).
    pub fn has_kernel_driver(&self) -> bool {
        self.steps
            .iter()
            .any(|s| matches!(s.action, Action::KernelDriver { .. }))
    }
}

struct Ctx<'a> {
    manifest: &'a ReleaseManifest,
    ctx: &'a StepContext,
    index: usize,
    step: &'static str,
}

impl Ctx<'_> {
    fn invalid(&self, reason: impl Into<String>) -> InstallError {
        InstallError::Invalid {
            index: self.index,
            step: self.step.into(),
            reason: reason.into(),
        }
    }

    fn file_in_install(&self, rel: &str) -> Result<PathBuf> {
        let p = SafeRelPath::parse(rel)?;
        Ok(p.join_to(&self.ctx.install_dir))
    }

    fn launch(&self, id: &str) -> Result<ResolvedLaunch> {
        let l: &LaunchEntry = self
            .manifest
            .launch_by_id(id)
            .ok_or_else(|| self.invalid(format!("launch {id} missing")))?;
        resolve_launch(l, self.ctx)
    }

    fn text(&self, t: Option<&fsip_protocol::LocalizedText>) -> Option<String> {
        let langs: Vec<&str> = self.ctx.languages.iter().map(String::as_str).collect();
        t.and_then(|t| t.resolve(&langs)).map(str::to_owned)
    }
}

/// Maps a launch entry to absolute paths in the install folder.
pub fn resolve_launch(l: &LaunchEntry, ctx: &StepContext) -> Result<ResolvedLaunch> {
    let exec = SafeRelPath::parse(&l.exec)?.join_to(&ctx.install_dir);
    let workdir = match l.workdir.as_deref() {
        None | Some(".") | Some("") => ctx.install_dir.clone(),
        Some(w) => SafeRelPath::parse_dir(w)?.join_to(&ctx.install_dir),
    };
    let langs: Vec<&str> = ctx.languages.iter().map(String::as_str).collect();
    Ok(ResolvedLaunch {
        id: l.id.clone(),
        exec,
        args: l.args.clone().unwrap_or_default(),
        workdir,
        env: l.env.clone().unwrap_or_default(),
        label: l
            .label
            .as_ref()
            .and_then(|t| t.resolve(&langs))
            .map(str::to_owned),
    })
}

/// Is the extension also executable on Windows (`PATHEXT`)?
pub fn in_pathext(ext: &str, pathext: Option<&str>) -> bool {
    pathext.is_some_and(|p| {
        p.split(';')
            .filter(|e| !e.is_empty())
            .any(|e| e.trim().eq_ignore_ascii_case(ext))
    })
}

fn valid_extension(ext: &str) -> bool {
    ext.len() >= 2
        && ext.len() <= 32
        && ext.starts_with('.')
        && ext[1..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn valid_mime(m: &str) -> bool {
    let mut parts = m.split('/');
    let ok = |s: Option<&str>| {
        s.is_some_and(|s| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "!#$&-^_.+".contains(c))
        })
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

fn no_control(s: &str) -> bool {
    !s.chars().any(char::is_control)
}

fn parse_ports(c: &Ctx<'_>, ports: &[PortSpec]) -> Result<Vec<(u16, u16)>> {
    if ports.is_empty() {
        return Err(c.invalid("no ports"));
    }
    ports
        .iter()
        .map(|p| match p {
            PortSpec::Single(0) => Err(c.invalid("Port 0")),
            PortSpec::Single(n) => Ok((*n, *n)),
            PortSpec::Range(r) => {
                let (a, b) = r
                    .split_once('-')
                    .ok_or_else(|| c.invalid(format!("range {r}")))?;
                let a: u16 = a
                    .trim()
                    .parse()
                    .map_err(|_| c.invalid(format!("Port {a}")))?;
                let b: u16 = b
                    .trim()
                    .parse()
                    .map_err(|_| c.invalid(format!("Port {b}")))?;
                if a == 0 || b < a {
                    return Err(c.invalid(format!("range {r}")));
                }
                Ok((a, b))
            }
        })
        .collect()
}

fn registry_key(c: &Ctx<'_>, key: &str) -> Result<String> {
    let parts: Vec<&str> = key.split('\\').collect();
    let ok = parts.len() >= 3
        && parts
            .first()
            .is_some_and(|p| p.eq_ignore_ascii_case("Software"))
        && parts
            .iter()
            .all(|p| !p.is_empty() && *p != "." && *p != ".." && no_control(p) && !p.contains('/'));
    // Known system keys below Software are never "<Publisher>".
    let reserved = ["microsoft", "classes", "policies", "wow6432node", "clients"];
    let publisher_ok = parts
        .get(1)
        .is_some_and(|p| !reserved.contains(&p.to_ascii_lowercase().as_str()));
    if !ok || !publisher_ok {
        return Err(c.invalid(format!(
            "key {key} is not below Software\\<Publisher>\\<App>"
        )));
    }
    Ok(key.to_owned())
}

fn reg_value(c: &Ctx<'_>, value_type: &str, v: &serde_json::Value) -> Result<RegValue> {
    let s = || {
        v.as_str()
            .filter(|s| !s.contains('\0'))
            .map(str::to_owned)
            .ok_or_else(|| c.invalid("value must be text"))
    };
    Ok(match value_type {
        "string" => RegValue::String(s()?),
        "expand_string" => RegValue::ExpandString(s()?),
        "multi_string" => RegValue::MultiString(
            v.as_array()
                .ok_or_else(|| c.invalid("multi_string needs a list"))?
                .iter()
                .map(|x| {
                    x.as_str()
                        .filter(|s| !s.contains('\0'))
                        .map(str::to_owned)
                        .ok_or_else(|| c.invalid("multi_string: text only"))
                })
                .collect::<Result<_>>()?,
        ),
        "dword" => RegValue::Dword(
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| c.invalid("dword outside 0…2^32-1"))?,
        ),
        "qword" => RegValue::Qword(v.as_u64().ok_or_else(|| c.invalid("qword invalid"))?),
        other => return Err(c.invalid(format!("value_type {other} unknown"))),
    })
}

fn plan_one(c: &Ctx<'_>, step: &KnownStep) -> Result<Action> {
    Ok(match step {
        KnownStep::Shortcut {
            launch,
            label,
            desktop,
            ..
        } => {
            let launch = c.launch(launch)?;
            let label = c
                .text(label.as_ref())
                .or_else(|| launch.label.clone())
                .unwrap_or_else(|| c.ctx.app_name.clone());
            if !no_control(&label) {
                return Err(c.invalid("control characters in label"));
            }
            Action::Shortcut {
                launch,
                label,
                desktop: desktop.unwrap_or(false),
            }
        }
        KnownStep::FileAssociation {
            extension,
            launch,
            mime_type,
            label,
            ..
        } => {
            let ext = extension.to_ascii_lowercase();
            if !valid_extension(&ext) {
                return Err(c.invalid(format!("extension {extension}")));
            }
            if is_blocked_extension(&ext) || in_pathext(&ext, c.ctx.pathext.as_deref()) {
                return Err(c.invalid(format!("extension {extension} blocked")));
            }
            let mime_type = match mime_type {
                Some(m) if valid_mime(m) => m.to_ascii_lowercase(),
                Some(m) => return Err(c.invalid(format!("MIME-Typ {m}"))),
                None => format!(
                    "application/x-{}-{}",
                    crate::naming::slug(c.ctx.item.as_str()),
                    &ext[1..]
                ),
            };
            let label = c
                .text(label.as_ref())
                .unwrap_or_else(|| format!("{} ({ext})", c.ctx.app_name));
            if !no_control(&label) {
                return Err(c.invalid("control characters in label"));
            }
            Action::FileAssociation {
                extension: ext,
                mime_type,
                label,
                launch: c.launch(launch)?,
            }
        }
        KnownStep::UrlHandler { scheme, launch, .. } => {
            if scheme != c.ctx.item.as_str() || scheme != c.manifest.item.as_str() {
                return Err(c.invalid("scheme must be the item ID"));
            }
            if fsip_protocol::manifest::is_reserved_scheme(scheme) {
                return Err(c.invalid(format!("scheme {scheme} is reserved")));
            }
            Action::UrlHandler {
                scheme: scheme.clone(),
                launch: c.launch(launch)?,
            }
        }
        KnownStep::EnvVar { name, value, .. } => {
            let prefix = c.ctx.item.env_prefix();
            let forbidden = name == "PATH" || name.starts_with("LD_") || name.starts_with("DYLD_");
            let charset = name
                .chars()
                .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_');
            if !name.starts_with(&prefix) || name.len() == prefix.len() || forbidden || !charset {
                return Err(c.invalid(format!("name {name} (prefix {prefix})")));
            }
            if !no_control(value) {
                return Err(c.invalid("control characters in the value"));
            }
            Action::EnvVar {
                name: name.clone(),
                value: value.clone(),
            }
        }
        KnownStep::Registry {
            hive,
            key,
            name,
            value_type,
            value,
            ..
        } => {
            let hive = match hive.as_str() {
                "HKCU" => Hive::Hkcu,
                "HKLM" => Hive::Hklm,
                other => return Err(c.invalid(format!("hive {other}"))),
            };
            if name.as_deref().is_some_and(|n| !no_control(n)) {
                return Err(c.invalid("control characters in the value name"));
            }
            Action::Registry {
                hive,
                key: registry_key(c, key)?,
                name: name.clone(),
                value: reg_value(c, value_type, value)?,
            }
        }
        KnownStep::Runtime { reference, .. } => {
            if !reference.origin.starts_with("https://") {
                return Err(c.invalid("runtime.origin must be https"));
            }
            Action::Runtime {
                reference: reference.clone(),
            }
        }
        KnownStep::FirewallRule {
            program,
            protocol,
            ports,
            ..
        } => Action::FirewallRule {
            program: c.file_in_install(program)?,
            protocol: match protocol.as_str() {
                "tcp" => Protocol::Tcp,
                "udp" => Protocol::Udp,
                other => return Err(c.invalid(format!("protocol {other}"))),
            },
            ports: parse_ports(c, ports)?,
        },
        KnownStep::Service {
            program,
            start,
            args,
            label,
            ..
        } => {
            let args = args.clone().unwrap_or_default();
            if args.iter().any(|a| !no_control(a)) {
                return Err(c.invalid("control characters in args"));
            }
            Action::Service {
                program: c.file_in_install(program)?,
                start: match start.as_str() {
                    "auto" => ServiceStart::Auto,
                    "delayed" => ServiceStart::Delayed,
                    "manual" => ServiceStart::Manual,
                    other => return Err(c.invalid(format!("start {other}"))),
                },
                args,
                label: c
                    .text(label.as_ref())
                    .unwrap_or_else(|| c.ctx.app_name.clone()),
            }
        }
        KnownStep::KernelDriver { driver, .. } => Action::KernelDriver {
            driver: c.file_in_install(driver)?,
        },
    })
}

/// Plans all steps. First checks the manifest's structural rules and the policy,
/// then each step individually. Unknown steps reject the installation.
pub fn plan_steps(
    manifest: &ReleaseManifest,
    ctx: &StepContext,
    policy: &fsip_policy::Policy,
) -> Result<StepPlan> {
    if manifest.item != ctx.item {
        return Err(InstallError::Journal(format!(
            "manifest for {} instead of {}",
            manifest.item, ctx.item
        )));
    }
    manifest
        .validate_structure()
        .map_err(|e| InstallError::Invalid {
            index: 0,
            step: "manifest".into(),
            reason: e.to_string(),
        })?;
    fsip_protocol::components::validate_components(manifest).map_err(|e| {
        InstallError::Invalid {
            index: 0,
            step: "components".into(),
            reason: e.to_string(),
        }
    })?;
    let steps = manifest.install_steps.as_deref().unwrap_or_default();
    policy.check_install_steps(steps)?;
    let mut plan = StepPlan::default();
    for (index, s) in steps.iter().enumerate() {
        let OpenTagged::Known(k) = s else {
            return Err(InstallError::UnknownStep(
                s.unknown_tag().unwrap_or("?").to_owned(),
            ));
        };
        if let Some(sel) = &ctx.components {
            let launch_ok = k
                .launch_ref()
                .and_then(|l| manifest.launch_by_id(l))
                .is_none_or(|l| fsip_protocol::components::launch_available(l, sel));
            if !fsip_protocol::components::selected(k.component(), sel) || !launch_ok {
                continue;
            }
        }
        let c = Ctx {
            manifest,
            ctx,
            index,
            step: k.type_name(),
        };
        let action = plan_one(&c, k)?;
        let admin = k.needs_admin();
        plan.steps.push(PlannedStep {
            index,
            action,
            admin,
        });
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsip_protocol::Sha256Hash;

    fn ctx() -> StepContext {
        StepContext {
            server_id: ServerId(Sha256Hash::from_bytes([1; 32])),
            item: "de.firma.tool".into(),
            app_name: "Tool".into(),
            install_dir: PathBuf::from("/opt/apps/tool"),
            languages: vec!["de".into()],
            pathext: Some(".COM;.EXE;.BAT;.CMD;.VBS;.FOO".into()),
            components: None,
        }
    }

    fn manifest(steps: serde_json::Value) -> ReleaseManifest {
        serde_json::from_value(serde_json::json!({
            "item": "de.firma.tool", "seq": 1, "target": {"os": "linux", "arch": "x64"},
            "size": 0, "parts": [],
            "launch": [{"id": "default", "exec": "bin/tool", "args": ["--x"],
                        "env": {"DE_FIRMA_TOOL_MODE": "1"}}],
            "install_steps": steps
        }))
        .unwrap()
    }

    fn plan(steps: serde_json::Value) -> Result<StepPlan> {
        plan_steps(&manifest(steps), &ctx(), &fsip_policy::Policy::default())
    }

    #[test]
    fn spec_example_plans() {
        let p = plan(serde_json::json!([
          {"type": "shortcut", "launch": "default", "desktop": true},
          {"type": "file_association", "extension": ".FBericht", "launch": "default"},
          {"type": "url_handler", "scheme": "de.firma.tool", "launch": "default"},
          {"type": "env_var", "name": "DE_FIRMA_TOOL_HOME", "value": "%LOCALAPPDATA%\\Firma\\Tool"},
          {"type": "registry", "hive": "HKCU", "key": "Software\\Firma\\Tool",
           "name": "Mode", "value_type": "string", "value": "normal"},
          {"type": "firewall_rule", "program": "bin/server", "protocol": "udp",
           "ports": [27015, "27020-27030"]},
          {"type": "service", "program": "bin/toolsvc", "start": "delayed"},
          {"type": "kernel_driver", "driver": "drivers/anticheat.sys"}
        ]))
        .unwrap();
        assert_eq!(p.steps.len(), 8);
        assert_eq!(p.user_steps().count(), 5);
        assert_eq!(p.admin_steps().count(), 3);
        assert!(p.has_kernel_driver());
        let Action::FileAssociation {
            extension,
            mime_type,
            ..
        } = &p.steps[1].action
        else {
            panic!()
        };
        assert_eq!(extension, ".fbericht");
        assert_eq!(mime_type, "application/x-de-firma-tool-fbericht");
        let Action::FirewallRule { ports, program, .. } = &p.steps[5].action else {
            panic!()
        };
        assert_eq!(ports, &vec![(27015, 27015), (27020, 27030)]);
        assert_eq!(program, &PathBuf::from("/opt/apps/tool/bin/server"));
    }

    #[test]
    fn rejections() {
        let bad = [
            serde_json::json!([{"type": "file_association", "extension": ".EXE", "launch": "default"}]),
            serde_json::json!([{"type": "file_association", "extension": ".desktop", "launch": "default"}]),
            serde_json::json!([{"type": "file_association", "extension": ".foo", "launch": "default"}]),
            serde_json::json!([{"type": "url_handler", "scheme": "http", "launch": "default"}]),
            serde_json::json!([{"type": "env_var", "name": "PATH", "value": "x"}]),
            serde_json::json!([{"type": "env_var", "name": "DE_FIRMA_TOOL_", "value": "x"}]),
            serde_json::json!([{"type": "env_var", "name": "LD_PRELOAD", "value": "x"}]),
            serde_json::json!([{"type": "registry", "hive": "HKCU", "key": "Software\\Microsoft\\Windows",
                                "value_type": "string", "value": "x"}]),
            serde_json::json!([{"type": "registry", "hive": "HKCR", "key": "Software\\A\\B",
                                "value_type": "string", "value": "x"}]),
            serde_json::json!([{"type": "firewall_rule", "program": "../bin/sh", "protocol": "tcp", "ports": [1]}]),
            serde_json::json!([{"type": "firewall_rule", "program": "bin/x", "protocol": "tcp", "ports": ["9-3"]}]),
            serde_json::json!([{"type": "service", "program": "/usr/bin/bash", "start": "auto"}]),
            serde_json::json!([{"type": "shortcut", "launch": "missing"}]),
            serde_json::json!([{"type": "x-firma-script", "run": "rm -rf /"}]),
        ];
        for b in bad {
            assert!(plan(b.clone()).is_err(), "{b}");
        }
    }

    #[test]
    fn policy_blocks() {
        let mut p = fsip_policy::Policy::default();
        p.install.denied_steps = vec!["service".into()];
        let m =
            manifest(serde_json::json!([{"type": "service", "program": "bin/s", "start": "auto"}]));
        assert!(matches!(
            plan_steps(&m, &ctx(), &p),
            Err(InstallError::Policy(_))
        ));
    }

    #[test]
    fn reserved_scheme_is_refused() {
        let mut m = manifest(serde_json::json!([
            {"type": "url_handler", "scheme": "fsip", "launch": "default"}]));
        m.item = "fsip".into();
        let mut c = ctx();
        c.item = "fsip".into();
        assert!(plan_steps(&m, &c, &fsip_policy::Policy::default()).is_err());
        for s in [
            "FSIP",
            "fsip-studio",
            "https",
            "file",
            "mailto",
            "ms-settings",
        ] {
            assert!(fsip_protocol::manifest::is_reserved_scheme(s), "{s}");
        }
        assert!(!fsip_protocol::manifest::is_reserved_scheme(
            "de.firma.tool"
        ));
    }

    #[test]
    fn steps_of_unselected_components_are_not_planned() {
        let mut m = manifest(serde_json::json!([
            {"type": "shortcut", "launch": "default"},
            {"type": "firewall_rule", "program": "bin/toold", "protocol": "udp", "ports": [27015],
             "component": "server"},
            {"type": "shortcut", "launch": "server"}]));
        m.components = serde_json::from_value(serde_json::json!([
            {"id": "server", "label": "Dedicated server", "default": false}]))
        .unwrap();
        m.launch.as_mut().unwrap().push(
            serde_json::from_value(serde_json::json!(
                {"id": "server", "exec": "bin/toold", "components": ["server"]}))
            .unwrap(),
        );
        let mut c = ctx();
        c.components = Some(Default::default());
        let p = plan_steps(&m, &c, &fsip_policy::Policy::default()).unwrap();
        // Only the base part's shortcut; the firewall rule and server shortcut are missing,
        // the indices stay those of the manifest (the helper rejects index 1).
        assert_eq!(p.steps.iter().map(|s| s.index).collect::<Vec<_>>(), vec![0]);
        c.components = Some(["server".to_owned()].into());
        let p = plan_steps(&m, &c, &fsip_policy::Policy::default()).unwrap();
        assert_eq!(
            p.steps.iter().map(|s| s.index).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert!(p.steps[1].admin);
        // Without a selection (client without support): everything.
        c.components = None;
        assert_eq!(
            plan_steps(&m, &c, &fsip_policy::Policy::default())
                .unwrap()
                .steps
                .len(),
            3
        );
    }
}
