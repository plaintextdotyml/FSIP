//! Windows: shortcuts (WScript.Shell), registry (`reg.exe`), firewall (`netsh`),
//! services and drivers (`sc.exe`).
//!
//! The executor calls programs only via [`CommandRunner`] and is therefore
//! compilable and testable on Linux too; values for PowerShell are passed via
//! environment variables, never in the script text.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::command::{Cmd, CommandRunner};
use crate::dirs::UserDirs;
use crate::error::{InstallError, Result};
use crate::journal::Undo;
use crate::naming;
use crate::plan::{
    Action, Hive, PlannedStep, Protocol, RegValue, ResolvedLaunch, ServiceStart, StepContext,
    TargetOs,
};
use crate::platform::{Platform, remove_file_if_exists, unsupported};

/// Fixed script; all values come from `FSIP_*` environment variables.
const SHORTCUT_PS: &str = "$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:FSIP_LNK);\
$s.TargetPath=$env:FSIP_TARGET;$s.Arguments=$env:FSIP_ARGS;$s.WorkingDirectory=$env:FSIP_WORKDIR;$s.Save()";

/// Executor for Windows.
pub struct WindowsPlatform {
    dirs: UserDirs,
    runner: Arc<dyn CommandRunner>,
}

impl std::fmt::Debug for WindowsPlatform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowsPlatform")
            .field("dirs", &self.dirs)
            .finish_non_exhaustive()
    }
}

/// Quoting per the rules of `CommandLineToArgvW`.
pub fn win_quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_owned();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

fn path_str(p: &Path) -> Result<String> {
    let s = p
        .to_str()
        .ok_or_else(|| InstallError::Journal(format!("path not UTF-8: {}", p.display())))?;
    Ok(s.replace('/', "\\"))
}

fn command_line(l: &ResolvedLaunch, extra: Option<&str>) -> Result<String> {
    let mut parts = vec![win_quote(&path_str(&l.exec)?)];
    parts.extend(l.args.iter().map(|a| win_quote(a)));
    if let Some(e) = extra {
        parts.push(e.to_owned());
    }
    Ok(parts.join(" "))
}

fn reg_type(v: &RegValue) -> (&'static str, String) {
    match v {
        RegValue::String(s) => ("REG_SZ", s.clone()),
        RegValue::ExpandString(s) => ("REG_EXPAND_SZ", s.clone()),
        RegValue::MultiString(v) => ("REG_MULTI_SZ", v.join("\\0")),
        RegValue::Dword(n) => ("REG_DWORD", n.to_string()),
        RegValue::Qword(n) => ("REG_QWORD", n.to_string()),
    }
}

impl WindowsPlatform {
    /// New executor.
    pub fn new(dirs: UserDirs, runner: Arc<dyn CommandRunner>) -> Self {
        Self { dirs, runner }
    }

    fn start_menu(&self) -> PathBuf {
        self.dirs
            .config_home
            .join("Microsoft/Windows/Start Menu/Programs")
    }

    fn reg_add(&self, key: &str, name: Option<&str>, ty: &str, data: &str) -> Result<()> {
        let mut c = Cmd::new("reg.exe").args(["add", key]);
        c = match name {
            Some(n) => c.args(["/v", n]),
            None => c.arg("/ve"),
        };
        self.runner.run(&c.args(["/t", ty, "/d", data, "/f"]))?;
        Ok(())
    }

    fn key_exists(&self, key: &str) -> bool {
        self.runner
            .run(&Cmd::new("reg.exe").args(["query", key]))
            .is_ok()
    }

    fn shortcut(&self, lnk: &Path, l: &ResolvedLaunch, undo: &mut Vec<Undo>) -> Result<()> {
        if lnk.exists() {
            return Err(InstallError::Journal(format!(
                "{} already exists",
                lnk.display()
            )));
        }
        if let Some(p) = lnk.parent() {
            std::fs::create_dir_all(p).map_err(|e| InstallError::io("Start menu folder", e))?;
        }
        let args: Vec<String> = l.args.iter().map(|a| win_quote(a)).collect();
        self.runner.run(
            &Cmd::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", SHORTCUT_PS])
                .env("FSIP_LNK", path_str(lnk)?)
                .env("FSIP_TARGET", path_str(&l.exec)?)
                .env("FSIP_ARGS", args.join(" "))
                .env("FSIP_WORKDIR", path_str(&l.workdir)?),
        )?;
        undo.push(Undo::RemoveFile {
            path: lnk.to_owned(),
        });
        Ok(())
    }

    fn apply_step(
        &self,
        step: &PlannedStep,
        ctx: &StepContext,
        undo: &mut Vec<Undo>,
    ) -> Result<()> {
        let base = naming::base_name(&ctx.server_id, &ctx.item);
        match &step.action {
            Action::Shortcut {
                launch,
                label,
                desktop,
            } => {
                let file = format!("{}.lnk", naming::file_name(label));
                self.shortcut(&self.start_menu().join(&file), launch, undo)?;
                if *desktop {
                    if let Some(d) = &self.dirs.desktop {
                        self.shortcut(&d.join(&file), launch, undo)?;
                    }
                }
                Ok(())
            }
            Action::FileAssociation {
                extension,
                label,
                launch,
                ..
            } => {
                let progid = format!("{base}.{}", naming::slug(extension));
                let classes = "HKCU\\Software\\Classes";
                let prog_key = format!("{classes}\\{progid}");
                undo.push(Undo::RegDeleteKey {
                    hive: "HKCU".into(),
                    key: format!("Software\\Classes\\{progid}"),
                });
                self.reg_add(&prog_key, None, "REG_SZ", label)?;
                self.reg_add(
                    &format!("{prog_key}\\shell\\open\\command"),
                    None,
                    "REG_SZ",
                    &command_line(launch, Some("\"%1\""))?,
                )?;
                let owp = format!("Software\\Classes\\{extension}\\OpenWithProgids");
                self.reg_add(&format!("HKCU\\{owp}"), Some(&progid), "REG_NONE", "")?;
                undo.push(Undo::RegDeleteValue {
                    hive: "HKCU".into(),
                    key: owp,
                    name: Some(progid),
                });
                Ok(())
            }
            Action::UrlHandler { scheme, launch } => {
                let rel = format!("Software\\Classes\\{scheme}");
                let key = format!("HKCU\\{rel}");
                if self.key_exists(&key) {
                    return Err(InstallError::Journal(format!(
                        "URL scheme {scheme} is already taken"
                    )));
                }
                undo.push(Undo::RegDeleteKey {
                    hive: "HKCU".into(),
                    key: rel,
                });
                self.reg_add(&key, None, "REG_SZ", &format!("URL:{}", ctx.app_name))?;
                self.reg_add(&key, Some("URL Protocol"), "REG_SZ", "")?;
                self.reg_add(
                    &format!("{key}\\shell\\open\\command"),
                    None,
                    "REG_SZ",
                    &command_line(launch, Some("\"%1\""))?,
                )?;
                Ok(())
            }
            Action::EnvVar { name, value } => {
                let ty = if value.contains('%') {
                    "REG_EXPAND_SZ"
                } else {
                    "REG_SZ"
                };
                self.reg_add("HKCU\\Environment", Some(name), ty, value)?;
                undo.push(Undo::RegDeleteValue {
                    hive: "HKCU".into(),
                    key: "Environment".into(),
                    name: Some(name.clone()),
                });
                Ok(())
            }
            Action::Registry {
                hive,
                key,
                name,
                value,
            } => {
                if step.admin != (*hive == Hive::Hklm) {
                    return Err(InstallError::Journal("HKLM only via the helper".into()));
                }
                let (ty, data) = reg_type(value);
                self.reg_add(
                    &format!("{}\\{key}", hive.as_str()),
                    name.as_deref(),
                    ty,
                    &data,
                )?;
                undo.push(Undo::RegDeleteValue {
                    hive: hive.as_str().into(),
                    key: key.clone(),
                    name: name.clone(),
                });
                Ok(())
            }
            Action::FirewallRule {
                program,
                protocol,
                ports,
            } => {
                let name = format!("{base}-fw{}", step.index);
                let ports: Vec<String> = ports
                    .iter()
                    .map(|(a, b)| {
                        if a == b {
                            a.to_string()
                        } else {
                            format!("{a}-{b}")
                        }
                    })
                    .collect();
                let proto = match protocol {
                    Protocol::Tcp => "TCP",
                    Protocol::Udp => "UDP",
                };
                undo.push(Undo::RemoveFirewallRule {
                    name: name.clone(),
                    program: None,
                });
                self.runner.run(&Cmd::new("netsh.exe").args([
                    "advfirewall".to_owned(),
                    "firewall".into(),
                    "add".into(),
                    "rule".into(),
                    format!("name={name}"),
                    "dir=in".into(),
                    "action=allow".into(),
                    format!("program={}", path_str(program)?),
                    format!("protocol={proto}"),
                    format!("localport={}", ports.join(",")),
                    "enable=yes".into(),
                ]))?;
                Ok(())
            }
            Action::Service {
                program,
                start,
                args,
                label,
            } => {
                let name = format!("{base}-svc{}", step.index);
                let mut bin = vec![win_quote(&path_str(program)?)];
                bin.extend(args.iter().map(|a| win_quote(a)));
                let start = match start {
                    ServiceStart::Auto => "auto",
                    ServiceStart::Delayed => "delayed-auto",
                    ServiceStart::Manual => "demand",
                };
                undo.push(Undo::RemoveService { name: name.clone() });
                // Virtual service account per service: never LocalSystem (spec §7).
                self.runner.run(&Cmd::new("sc.exe").args([
                    "create".to_owned(),
                    name.clone(),
                    "binPath=".into(),
                    bin.join(" "),
                    "start=".into(),
                    start.into(),
                    "obj=".into(),
                    format!("NT SERVICE\\{name}"),
                    "DisplayName=".into(),
                    label.clone(),
                ]))?;
                Ok(())
            }
            Action::KernelDriver { driver } => {
                let name = format!("{base}-drv{}", step.index);
                undo.push(Undo::RemoveDriver { name: name.clone() });
                self.runner.run(&Cmd::new("sc.exe").args([
                    "create".to_owned(),
                    name,
                    "type=".into(),
                    "kernel".into(),
                    "start=".into(),
                    "demand".into(),
                    "binPath=".into(),
                    path_str(driver)?,
                ]))?;
                Ok(())
            }
            Action::Runtime { .. } => Err(unsupported(
                TargetOs::Windows,
                &step.action,
                "the client installs runtimes as separate items",
            )),
        }
    }

    fn own_key(key: &str) -> bool {
        // Only locations this executor writes to: Environment, Classes, Software\<Publisher>\<App>.
        let k = key.to_ascii_lowercase();
        !k.contains("..")
            && (k == "environment" || (k.starts_with("software\\") && k.split('\\').count() >= 3))
    }
}

impl Platform for WindowsPlatform {
    fn os(&self) -> TargetOs {
        TargetOs::Windows
    }

    fn supports(&self, action: &Action) -> Result<()> {
        match action {
            Action::Runtime { .. } => Err(unsupported(
                TargetOs::Windows,
                action,
                "the client installs runtimes as separate items",
            )),
            _ => Ok(()),
        }
    }

    fn apply(&self, step: &PlannedStep, ctx: &StepContext, undo: &mut Vec<Undo>) -> Result<()> {
        self.supports(&step.action)?;
        self.apply_step(step, ctx, undo)
    }

    fn undo(&self, u: &Undo) -> Result<()> {
        let ignore = |r: Result<crate::command::CmdOutput>| {
            let _ = r;
            Ok(())
        };
        match u {
            Undo::RemoveFile { path } => remove_file_if_exists(path),
            Undo::RegDeleteValue { hive, key, name } if Self::own_key(key) => {
                let full = format!("{hive}\\{key}");
                let c = Cmd::new("reg.exe").args(["delete", full.as_str()]);
                let c = match name {
                    Some(n) => c.args(["/v", n.as_str()]),
                    None => c.arg("/ve"),
                };
                ignore(self.runner.run(&c.arg("/f")))
            }
            Undo::RegDeleteKey { hive, key }
                if Self::own_key(key) && key.split('\\').count() >= 3 =>
            {
                let full = format!("{hive}\\{key}");
                ignore(
                    self.runner
                        .run(&Cmd::new("reg.exe").args(["delete", full.as_str(), "/f"])),
                )
            }
            Undo::RemoveFirewallRule { name, .. } if naming::is_own_name(name) => {
                ignore(self.runner.run(&Cmd::new("netsh.exe").args([
                    "advfirewall".to_owned(),
                    "firewall".into(),
                    "delete".into(),
                    "rule".into(),
                    format!("name={name}"),
                ])))
            }
            Undo::RemoveService { name } | Undo::RemoveDriver { name }
                if naming::is_own_name(name) =>
            {
                let _ = self
                    .runner
                    .run(&Cmd::new("sc.exe").args(["stop", name.as_str()]));
                ignore(
                    self.runner
                        .run(&Cmd::new("sc.exe").args(["delete", name.as_str()])),
                )
            }
            other => Err(InstallError::Journal(format!(
                "undo action {other:?} not allowed on Windows"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(win_quote("abc"), "abc");
        assert_eq!(win_quote("a b"), "\"a b\"");
        assert_eq!(win_quote("a\"b"), "\"a\\\"b\"");
        assert_eq!(win_quote("C:\\x y\\"), "\"C:\\x y\\\\\"");
        assert_eq!(win_quote(""), "\"\"");
    }
}
