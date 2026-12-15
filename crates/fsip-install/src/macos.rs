//! macOS: shortcuts in `~/Applications`, environment via LaunchAgents,
//! services as LaunchDaemons, firewall via `socketfilterfw` (per program).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::command::{Cmd, CommandRunner};
use crate::dirs::UserDirs;
use crate::error::{InstallError, Result};
use crate::journal::Undo;
use crate::naming::{self, xml_escape};
use crate::plan::{Action, PlannedStep, ServiceStart, StepContext, TargetOs};
use crate::platform::{Platform, remove_file_if_exists, unsupported, write_new_file};

const SOCKETFILTERFW: &str = "/usr/libexec/ApplicationFirewall/socketfilterfw";

/// Executor for macOS.
pub struct MacPlatform {
    dirs: UserDirs,
    runner: Arc<dyn CommandRunner>,
    system_root: PathBuf,
}

impl std::fmt::Debug for MacPlatform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MacPlatform")
            .field("dirs", &self.dirs)
            .finish_non_exhaustive()
    }
}

fn path_str(p: &Path) -> Result<&str> {
    p.to_str()
        .ok_or_else(|| InstallError::Journal(format!("path not UTF-8: {}", p.display())))
}

/// Plist with label and program arguments.
fn plist(label: &str, args: &[&str], extra: &str) -> String {
    let args: String = args
        .iter()
        .map(|a| format!("    <string>{}</string>\n", xml_escape(a)))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>{}</string>\n  <key>ProgramArguments</key>\n  <array>\n{args}  </array>\n{extra}</dict>\n</plist>\n",
        xml_escape(label)
    )
}

/// Bundle folder (`…/X.app`) if the program is inside one.
fn app_bundle(exec: &Path) -> Option<&Path> {
    exec.ancestors()
        .find(|a| a.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")))
}

impl MacPlatform {
    /// New executor.
    pub fn new(dirs: UserDirs, runner: Arc<dyn CommandRunner>) -> Self {
        Self {
            dirs,
            runner,
            system_root: PathBuf::from("/"),
        }
    }

    /// System files below a different root folder (tests).
    pub fn with_system_root(mut self, root: PathBuf) -> Self {
        self.system_root = root;
        self
    }

    fn link(&self, target: &Path, link: &Path, undo: &mut Vec<Undo>) -> Result<()> {
        if let Some(p) = link.parent() {
            std::fs::create_dir_all(p).map_err(|e| InstallError::io("create folder", e))?;
        }
        symlink(target, link)?;
        undo.push(Undo::RemoveFile {
            path: link.to_owned(),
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
                let target = app_bundle(&launch.exec).unwrap_or(&launch.exec);
                let name = naming::file_name(label);
                self.link(
                    target,
                    &self.dirs.home.join("Applications").join(&name),
                    undo,
                )?;
                if *desktop {
                    if let Some(d) = &self.dirs.desktop {
                        self.link(target, &d.join(&name), undo)?;
                    }
                }
                Ok(())
            }
            Action::EnvVar { name, value } => {
                let label = format!("org.fsip.{base}.env.{}", naming::slug(name));
                let p = self
                    .dirs
                    .home
                    .join(format!("Library/LaunchAgents/{label}.plist"));
                let content = plist(
                    &label,
                    &["/bin/launchctl", "setenv", name, value],
                    "  <key>RunAtLoad</key><true/>\n",
                );
                write_new_file(&p, content.as_bytes())?;
                undo.push(Undo::RemoveFile { path: p });
                undo.push(Undo::UnsetLaunchEnv { name: name.clone() });
                self.runner.run(&Cmd::new("launchctl").args([
                    "setenv",
                    name.as_str(),
                    value.as_str(),
                ]))?;
                Ok(())
            }
            Action::Service {
                program,
                start,
                args,
                ..
            } => {
                let name = format!("{base}-svc{}", step.index);
                let p = self
                    .system_root
                    .join(format!("Library/LaunchDaemons/org.fsip.{name}.plist"));
                let mut argv = vec![path_str(program)?];
                argv.extend(args.iter().map(String::as_str));
                let run_at_load = if *start == ServiceStart::Manual {
                    "false"
                } else {
                    "true"
                };
                let extra = format!(
                    "  <key>UserName</key><string>nobody</string>\n  <key>GroupName</key><string>nobody</string>\n  <key>WorkingDirectory</key><string>{}</string>\n  <key>RunAtLoad</key><{run_at_load}/>\n",
                    xml_escape(path_str(&ctx.install_dir)?)
                );
                undo.push(Undo::RemoveService { name: name.clone() });
                write_new_file(
                    &p,
                    plist(&format!("org.fsip.{name}"), &argv, &extra).as_bytes(),
                )?;
                self.runner.run(&Cmd::new("launchctl").args([
                    "bootstrap",
                    "system",
                    path_str(&p)?,
                ]))?;
                Ok(())
            }
            Action::FirewallRule { program, .. } => {
                let prog = path_str(program)?;
                undo.push(Undo::RemoveFirewallRule {
                    name: format!("{base}-fw{}", step.index),
                    program: Some(program.clone()),
                });
                self.runner
                    .run(&Cmd::new(SOCKETFILTERFW).args(["--add", prog]))?;
                self.runner
                    .run(&Cmd::new(SOCKETFILTERFW).args(["--unblockapp", prog]))?;
                Ok(())
            }
            other => Err(unsupported(TargetOs::Macos, other, "not supported")),
        }
    }
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, link)
        .map_err(|e| InstallError::io(format!("shortcut {}", link.display()), e))
}

#[cfg(not(unix))]
fn symlink(_target: &Path, link: &Path) -> Result<()> {
    Err(InstallError::io(
        format!("shortcut {}", link.display()),
        std::io::Error::new(std::io::ErrorKind::Unsupported, "macOS only"),
    ))
}

impl Platform for MacPlatform {
    fn os(&self) -> TargetOs {
        TargetOs::Macos
    }

    fn supports(&self, action: &Action) -> Result<()> {
        let no = |why: &str| Err(unsupported(TargetOs::Macos, action, why));
        match action {
            Action::Shortcut { .. }
            | Action::EnvVar { .. }
            | Action::Service { .. }
            | Action::FirewallRule { .. } => Ok(()),
            Action::FileAssociation { .. } | Action::UrlHandler { .. } => no(
                "on macOS, file types and URL schemes are defined only by the app bundle's Info.plist",
            ),
            Action::Registry { .. } => no("the registry exists only on Windows"),
            Action::KernelDriver { .. } => no("the client never installs kernel extensions"),
            Action::Runtime { .. } => no("the client installs runtimes as separate items"),
        }
    }

    fn apply(&self, step: &PlannedStep, ctx: &StepContext, undo: &mut Vec<Undo>) -> Result<()> {
        self.supports(&step.action)?;
        self.apply_step(step, ctx, undo)
    }

    fn undo(&self, u: &Undo) -> Result<()> {
        match u {
            Undo::RemoveFile { path } => remove_file_if_exists(path),
            Undo::UnsetLaunchEnv { name } => {
                let _ = self
                    .runner
                    .run(&Cmd::new("launchctl").args(["unsetenv", name.as_str()]));
                Ok(())
            }
            Undo::RemoveService { name } if naming::is_own_name(name) => {
                let label = format!("org.fsip.{name}");
                let _ = self
                    .runner
                    .run(&Cmd::new("launchctl").args(["bootout", &format!("system/{label}")]));
                remove_file_if_exists(
                    &self
                        .system_root
                        .join(format!("Library/LaunchDaemons/{label}.plist")),
                )
            }
            Undo::RemoveFirewallRule {
                program: Some(p), ..
            } => {
                let _ = self
                    .runner
                    .run(&Cmd::new(SOCKETFILTERFW).args(["--remove", path_str(p)?]));
                Ok(())
            }
            other => Err(InstallError::Journal(format!(
                "undo action {other:?} not allowed on macOS"
            ))),
        }
    }
}
