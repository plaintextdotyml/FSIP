//! Linux (freedesktop): `.desktop` files, `xdg-mime`, `environment.d`, systemd.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::command::{Cmd, CommandRunner};
use crate::dirs::UserDirs;
use crate::error::{InstallError, Result};
use crate::journal::Undo;
use crate::naming;
use crate::plan::{Action, PlannedStep, ResolvedLaunch, ServiceStart, StepContext, TargetOs};
use crate::platform::{Platform, remove_file_if_exists, unsupported, write_new_file};

/// Executor for Linux.
pub struct LinuxPlatform {
    dirs: UserDirs,
    runner: Arc<dyn CommandRunner>,
    system_root: PathBuf,
}

impl std::fmt::Debug for LinuxPlatform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinuxPlatform")
            .field("dirs", &self.dirs)
            .field("system_root", &self.system_root)
            .finish_non_exhaustive()
    }
}

/// Characters that must never appear in `.desktop` values and unit files.
fn check_text(s: &str) -> Result<&str> {
    if s.chars().any(char::is_control) {
        return Err(InstallError::Journal(format!(
            "control characters in {s:?}: step rejected"
        )));
    }
    Ok(s)
}

/// An argument for `Exec=` (Desktop Entry Spec: quotes, `\"`, `` \` ``,
/// `\$`, `\\`; then `%` → `%%` and string escaping of `\`).
pub fn desktop_quote(arg: &str) -> Result<String> {
    check_text(arg)?;
    let mut q = String::from("\"");
    for c in arg.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            q.push('\\');
        }
        q.push(c);
    }
    q.push('"');
    Ok(q.replace('%', "%%").replace('\\', "\\\\"))
}

/// An argument for `ExecStart=` in systemd units.
pub fn systemd_quote(arg: &str) -> Result<String> {
    check_text(arg)?;
    let mut q = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '\\' => {
                q.push('\\');
                q.push(c);
            }
            '%' => q.push_str("%%"),
            '$' => q.push_str("$$"),
            _ => q.push(c),
        }
    }
    q.push('"');
    Ok(q)
}

fn path_str(p: &Path) -> Result<&str> {
    p.to_str()
        .ok_or_else(|| InstallError::Journal(format!("path not UTF-8: {}", p.display())))
}

fn exec_line(l: &ResolvedLaunch, field_code: Option<&str>) -> Result<String> {
    let mut parts = Vec::new();
    if !l.env.is_empty() {
        parts.push("env".to_owned());
        for (k, v) in &l.env {
            parts.push(desktop_quote(&format!("{k}={v}"))?);
        }
    }
    parts.push(desktop_quote(path_str(&l.exec)?)?);
    for a in &l.args {
        parts.push(desktop_quote(a)?);
    }
    if let Some(fc) = field_code {
        parts.push(fc.to_owned());
    }
    Ok(parts.join(" "))
}

fn desktop_entry(
    name: &str,
    l: &ResolvedLaunch,
    field_code: Option<&str>,
    mime: Option<&str>,
    hidden: bool,
) -> Result<String> {
    let mut s = String::from("[Desktop Entry]\nType=Application\nVersion=1.5\n");
    s.push_str(&format!("Name={}\n", check_text(name)?));
    s.push_str(&format!("Exec={}\n", exec_line(l, field_code)?));
    s.push_str(&format!("Path={}\n", check_text(path_str(&l.workdir)?)?));
    if let Some(m) = mime {
        s.push_str(&format!("MimeType={};\n", check_text(m)?));
    }
    if hidden {
        s.push_str("NoDisplay=true\n");
    }
    s.push_str("X-FSIP-Managed=true\n");
    Ok(s)
}

impl LinuxPlatform {
    /// New executor; system files under `/`.
    pub fn new(dirs: UserDirs, runner: Arc<dyn CommandRunner>) -> Self {
        Self {
            dirs,
            runner,
            system_root: PathBuf::from("/"),
        }
    }

    /// System files (admin) below a different root folder (tests).
    pub fn with_system_root(mut self, root: PathBuf) -> Self {
        self.system_root = root;
        self
    }

    fn applications(&self) -> PathBuf {
        self.dirs.data_home.join("applications")
    }

    fn unit_dir(&self) -> PathBuf {
        self.system_root.join("etc/systemd/system")
    }

    fn optional(&self, cmd: Cmd) {
        // Helpers like update-desktop-database are not installed everywhere;
        // their absence does not change the effect of the files.
        if self.runner.exists(&cmd.program) {
            let _ = self.runner.run(&cmd);
        }
    }

    fn refresh_desktop_db(&self, dir: &Path) -> Result<()> {
        self.optional(Cmd::new("update-desktop-database").arg(path_str(dir)?));
        Ok(())
    }

    fn refresh_mime_db(&self, dir: &Path) -> Result<()> {
        self.optional(Cmd::new("update-mime-database").arg(path_str(dir)?));
        Ok(())
    }

    fn set_default(&self, desktop_name: &str, mime: &str, undo: &mut Vec<Undo>) {
        if !self.runner.exists("xdg-mime") {
            return;
        }
        let previous = self
            .runner
            .run(&Cmd::new("xdg-mime").args(["query", "default", mime]))
            .ok()
            .map(|o| o.stdout.trim().to_owned())
            // Remember only foreign predecessors (not our own file that is about to be removed).
            .filter(|s| !s.is_empty() && !s.starts_with(naming::PREFIX));
        if self
            .runner
            .run(&Cmd::new("xdg-mime").args(["default", desktop_name, mime]))
            .is_ok()
        {
            undo.push(Undo::RestoreMimeDefault {
                mime: mime.to_owned(),
                previous,
            });
        }
    }

    fn write_desktop(&self, path: &Path, contents: &str, undo: &mut Vec<Undo>) -> Result<()> {
        write_new_file(path, contents.as_bytes())?;
        undo.push(Undo::RemoveFile {
            path: path.to_owned(),
        });
        Ok(())
    }

    fn apply_user(
        &self,
        step: &PlannedStep,
        ctx: &StepContext,
        undo: &mut Vec<Undo>,
    ) -> Result<()> {
        let base = naming::base_name(&ctx.server_id, &ctx.item);
        let apps = self.applications();
        match &step.action {
            Action::Shortcut {
                launch,
                label,
                desktop,
            } => {
                undo.push(Undo::RefreshDesktopDb { dir: apps.clone() });
                let name = format!("{base}-{}.desktop", naming::slug(&launch.id));
                let entry = desktop_entry(label, launch, None, None, false)?;
                self.write_desktop(&apps.join(&name), &entry, undo)?;
                if *desktop {
                    if let Some(d) = &self.dirs.desktop {
                        let p = d.join(&name);
                        self.write_desktop(&p, &entry, undo)?;
                        set_mode(&p, 0o755)?;
                    }
                }
                self.refresh_desktop_db(&apps)
            }
            Action::FileAssociation {
                extension,
                mime_type,
                label,
                launch,
            } => {
                let mime_root = self.dirs.data_home.join("mime");
                undo.push(Undo::RefreshMimeDb {
                    dir: mime_root.clone(),
                });
                undo.push(Undo::RefreshDesktopDb { dir: apps.clone() });
                let ext_slug = naming::slug(extension);
                let xml = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\">\n  <mime-type type=\"{}\">\n    <comment>{}</comment>\n    <glob pattern=\"*{}\"/>\n  </mime-type>\n</mime-info>\n",
                    naming::xml_escape(mime_type),
                    naming::xml_escape(check_text(label)?),
                    naming::xml_escape(extension)
                );
                let xml_path = mime_root.join(format!("packages/{base}-{ext_slug}.xml"));
                write_new_file(&xml_path, xml.as_bytes())?;
                undo.push(Undo::RemoveFile { path: xml_path });
                let name = format!("{base}-open-{ext_slug}.desktop");
                let entry = desktop_entry(label, launch, Some("%f"), Some(mime_type), true)?;
                self.write_desktop(&apps.join(&name), &entry, undo)?;
                self.refresh_mime_db(&mime_root)?;
                self.refresh_desktop_db(&apps)?;
                self.set_default(&name, mime_type, undo);
                Ok(())
            }
            Action::UrlHandler { scheme, launch } => {
                undo.push(Undo::RefreshDesktopDb { dir: apps.clone() });
                let mime = format!("x-scheme-handler/{scheme}");
                let name = format!("{base}-url.desktop");
                let entry = desktop_entry(&ctx.app_name, launch, Some("%u"), Some(&mime), true)?;
                self.write_desktop(&apps.join(&name), &entry, undo)?;
                self.refresh_desktop_db(&apps)?;
                self.set_default(&name, &mime, undo);
                Ok(())
            }
            Action::EnvVar { name, value } => {
                let escaped = check_text(value)?.replace('\\', "\\\\").replace('$', "\\$");
                let p = self
                    .dirs
                    .config_home
                    .join(format!("environment.d/{base}-{}.conf", naming::slug(name)));
                write_new_file(&p, format!("{name}={escaped}\n").as_bytes())?;
                undo.push(Undo::RemoveFile { path: p });
                Ok(())
            }
            other => Err(unsupported(TargetOs::Linux, other, "not a user step")),
        }
    }

    fn apply_admin(
        &self,
        step: &PlannedStep,
        ctx: &StepContext,
        undo: &mut Vec<Undo>,
    ) -> Result<()> {
        let Action::Service {
            program,
            start,
            args,
            label,
        } = &step.action
        else {
            return Err(unsupported(
                TargetOs::Linux,
                &step.action,
                "not as an admin step",
            ));
        };
        let name = format!(
            "{}-svc{}",
            naming::base_name(&ctx.server_id, &ctx.item),
            step.index
        );
        let mut exec = vec![systemd_quote(path_str(program)?)?];
        for a in args {
            exec.push(systemd_quote(a)?);
        }
        let unit = format!(
            "[Unit]\nDescription={} (FSIP)\nAfter=network-online.target\n\n[Service]\nExecStart={}\nWorkingDirectory={}\n\
DynamicUser=yes\nNoNewPrivileges=yes\nProtectSystem=strict\nProtectHome=read-only\nPrivateTmp=yes\n\
PrivateDevices=yes\nCapabilityBoundingSet=\nRestrictSUIDSGID=yes\nStateDirectory={name}\n\n[Install]\nWantedBy=multi-user.target\n",
            check_text(label)?,
            exec.join(" "),
            systemd_quote(path_str(&ctx.install_dir)?)?,
        );
        undo.push(Undo::RemoveService { name: name.clone() });
        let dir = self.unit_dir();
        write_new_file(&dir.join(format!("{name}.service")), unit.as_bytes())?;
        if *start == ServiceStart::Delayed {
            let timer = format!(
                "[Unit]\nDescription={} delayed (FSIP)\n\n[Timer]\nOnBootSec=2min\nUnit={name}.service\n\n[Install]\nWantedBy=timers.target\n",
                check_text(label)?
            );
            write_new_file(&dir.join(format!("{name}.timer")), timer.as_bytes())?;
        }
        self.runner
            .run(&Cmd::new("systemctl").arg("daemon-reload"))?;
        match start {
            ServiceStart::Auto => {
                self.runner.run(&Cmd::new("systemctl").args([
                    "enable",
                    "--now",
                    &format!("{name}.service"),
                ]))?;
            }
            ServiceStart::Delayed => {
                self.runner.run(&Cmd::new("systemctl").args([
                    "enable",
                    "--now",
                    &format!("{name}.timer"),
                ]))?;
            }
            ServiceStart::Manual => {}
        }
        Ok(())
    }
}

#[cfg(unix)]
fn set_mode(p: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode))
        .map_err(|e| InstallError::io(format!("permissions for {}", p.display()), e))
}

#[cfg(not(unix))]
fn set_mode(_p: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

impl Platform for LinuxPlatform {
    fn os(&self) -> TargetOs {
        TargetOs::Linux
    }

    fn supports(&self, action: &Action) -> Result<()> {
        match action {
            Action::Shortcut { .. }
            | Action::FileAssociation { .. }
            | Action::UrlHandler { .. }
            | Action::EnvVar { .. }
            | Action::Service { .. } => Ok(()),
            Action::Registry { .. } => Err(unsupported(
                TargetOs::Linux,
                action,
                "the registry exists only on Windows",
            )),
            Action::FirewallRule { .. } => Err(unsupported(
                TargetOs::Linux,
                action,
                "Linux firewalls (nftables, firewalld, ufw) have no per-program rules",
            )),
            Action::KernelDriver { .. } => Err(unsupported(
                TargetOs::Linux,
                action,
                "the client never installs kernel modules",
            )),
            Action::Runtime { .. } => Err(unsupported(
                TargetOs::Linux,
                action,
                "the client installs runtimes as separate items",
            )),
        }
    }

    fn apply(&self, step: &PlannedStep, ctx: &StepContext, undo: &mut Vec<Undo>) -> Result<()> {
        self.supports(&step.action)?;
        if step.admin {
            self.apply_admin(step, ctx, undo)
        } else {
            self.apply_user(step, ctx, undo)
        }
    }

    fn undo(&self, u: &Undo) -> Result<()> {
        match u {
            Undo::RemoveFile { path } => remove_file_if_exists(path),
            Undo::RefreshDesktopDb { dir } => self.refresh_desktop_db(dir),
            Undo::RefreshMimeDb { dir } => self.refresh_mime_db(dir),
            Undo::RestoreMimeDefault { mime, previous } => {
                if let Some(p) = previous {
                    self.optional(Cmd::new("xdg-mime").args([
                        "default",
                        p.as_str(),
                        mime.as_str(),
                    ]));
                }
                Ok(())
            }
            Undo::RemoveService { name } => {
                if !naming::is_own_name(name) {
                    return Err(InstallError::Journal(format!("foreign service {name}")));
                }
                for unit in [format!("{name}.timer"), format!("{name}.service")] {
                    let _ = self.runner.run(&Cmd::new("systemctl").args([
                        "disable",
                        "--now",
                        unit.as_str(),
                    ]));
                    remove_file_if_exists(&self.unit_dir().join(&unit))?;
                }
                let _ = self.runner.run(&Cmd::new("systemctl").arg("daemon-reload"));
                Ok(())
            }
            other => Err(InstallError::Journal(format!(
                "undo action {other:?} does not belong to Linux"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(desktop_quote("/a b/x").unwrap(), "\"/a b/x\"");
        assert_eq!(desktop_quote("a\"$`").unwrap(), "\"a\\\\\"\\\\$\\\\`\"");
        assert_eq!(desktop_quote("50%").unwrap(), "\"50%%\"");
        assert!(desktop_quote("a\nb").is_err());
        assert_eq!(systemd_quote("a$b%").unwrap(), "\"a$$b%%\"");
    }
}
