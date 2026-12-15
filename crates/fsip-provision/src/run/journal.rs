//! Rollback journal: a step reports what it changed as a line
//! `@undo<TAB>kind<TAB>value…`. This becomes a typed [`UndoAction`]; rollback
//! runs in reverse order with our own checked commands, never
//! with text supplied by the server.

use serde::Serialize;

use crate::error::{ProvisionError, Result};
use crate::shell::{check_path, quote};

/// Undo one change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum UndoAction {
    /// Delete a folder created in this session.
    RemoveDir {
        /// Path.
        path: String,
    },
    /// Delete a file created in this session.
    RemoveFile {
        /// Path.
        path: String,
    },
    /// Copy back the backed-up version (the backup stays).
    RestoreFile {
        /// Path.
        path: String,
        /// Backup.
        backup: String,
    },
    /// Restore a file set aside.
    Rename {
        /// Current name.
        from: String,
        /// Original name.
        to: String,
    },
    /// Recreate a removed link.
    Symlink {
        /// Target.
        target: String,
        /// Link.
        link: String,
    },
    /// Delete a user created in this session.
    RemoveUser {
        /// Name.
        name: String,
    },
    /// Stop and disable a service.
    DisableService {
        /// Service.
        name: String,
    },
    /// Enable and start a service.
    EnableService {
        /// Service.
        name: String,
    },
    /// Restart a service if it is running.
    RestartIfActive {
        /// Service.
        name: String,
    },
    /// Reload a service (web server).
    Reload {
        /// Service.
        name: String,
    },
    /// Reload sshd (`ssh` or `sshd`).
    ReloadSsh,
    /// `systemctl daemon-reload`.
    DaemonReload,
    /// Delete a ufw rule.
    UfwDelete {
        /// Rule (`443/tcp`).
        rule: String,
    },
    /// Disable ufw.
    UfwDisable,
    /// Close a firewalld port.
    FirewalldRemove {
        /// Port (`443/tcp`).
        port: String,
    },
    /// Disable an Apache module.
    ApacheDismod {
        /// Module.
        module: String,
    },
    /// Remove the admin key again.
    AdminRemove {
        /// Program.
        bin: String,
        /// Configuration.
        config: String,
        /// Service user.
        user: String,
        /// Key ID.
        key_id: String,
    },
    /// Delete a certbot certificate.
    CertbotDelete {
        /// Domain.
        domain: String,
    },
}

fn word(field: &'static str, s: &str) -> Result<String> {
    let ok = !s.is_empty()
        && s.len() <= 255
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | '/' | '+' | '=')
        });
    if ok {
        Ok(s.to_owned())
    } else {
        Err(crate::error::invalid(
            field,
            format!("unexpected value {s:?}"),
        ))
    }
}

fn path(field: &'static str, s: &str) -> Result<String> {
    check_path(field, s)?;
    Ok(s.to_owned())
}

impl UndoAction {
    /// From the fields of an `@undo` line (without `@undo`).
    pub fn parse(fields: &[&str]) -> Result<Self> {
        let a = |i: usize| fields.get(i).copied().unwrap_or_default();
        Ok(match a(0) {
            "remove_dir" => Self::RemoveDir {
                path: path("path", a(1))?,
            },
            "remove_file" => Self::RemoveFile {
                path: path("path", a(1))?,
            },
            "restore_file" => Self::RestoreFile {
                path: path("path", a(1))?,
                backup: path("backup", a(2))?,
            },
            "rename" => Self::Rename {
                from: path("from", a(1))?,
                to: path("to", a(2))?,
            },
            "symlink" => Self::Symlink {
                target: path("target", a(1)).or_else(|_| word("target", a(1)))?,
                link: path("link", a(2))?,
            },
            "remove_user" => Self::RemoveUser {
                name: word("user", a(1))?,
            },
            "disable_service" => Self::DisableService {
                name: word("service", a(1))?,
            },
            "enable_service" => Self::EnableService {
                name: word("service", a(1))?,
            },
            "restart_if_active" => Self::RestartIfActive {
                name: word("service", a(1))?,
            },
            "reload" => Self::Reload {
                name: word("service", a(1))?,
            },
            "reload_ssh" => Self::ReloadSsh,
            "daemon_reload" => Self::DaemonReload,
            "ufw_delete" => Self::UfwDelete {
                rule: word("rule", a(1))?,
            },
            "ufw_disable" => Self::UfwDisable,
            "firewalld_remove" => Self::FirewalldRemove {
                port: word("port", a(1))?,
            },
            "apache_dismod" => Self::ApacheDismod {
                module: word("module", a(1))?,
            },
            "admin_remove" => Self::AdminRemove {
                bin: path("bin", a(1))?,
                config: path("config", a(2))?,
                user: word("user", a(3))?,
                key_id: word("key_id", a(4))?,
            },
            "certbot_delete" => Self::CertbotDelete {
                domain: word("domain", a(1))?,
            },
            other => {
                return Err(ProvisionError::Survey(format!(
                    "unknown undo action {other:?}"
                )));
            }
        })
    }

    /// Command for undoing (with administrator rights).
    pub fn script(&self) -> String {
        match self {
            Self::RemoveDir { path } => format!("rm -rf -- {}", quote(path)),
            Self::RemoveFile { path } => format!("rm -f -- {}", quote(path)),
            Self::RestoreFile { path, backup } => {
                format!("cp -p -- {} {}", quote(backup), quote(path))
            }
            Self::Rename { from, to } => format!("mv -f -- {} {}", quote(from), quote(to)),
            Self::Symlink { target, link } => {
                format!("ln -sfn -- {} {}", quote(target), quote(link))
            }
            Self::RemoveUser { name } => format!("userdel {}", quote(name)),
            Self::DisableService { name } => {
                format!(
                    "systemctl disable --now {} 2>/dev/null || true",
                    quote(name)
                )
            }
            Self::EnableService { name } => format!("systemctl enable --now {}", quote(name)),
            Self::RestartIfActive { name } => format!(
                "if systemctl is-active --quiet {n}; then systemctl restart {n}; fi",
                n = quote(name)
            ),
            Self::Reload { name } => format!(
                "if systemctl is-active --quiet {n}; then systemctl reload {n}; fi",
                n = quote(name)
            ),
            Self::ReloadSsh => {
                "systemctl reload ssh 2>/dev/null || systemctl reload sshd".to_owned()
            }
            Self::DaemonReload => "systemctl daemon-reload".to_owned(),
            Self::UfwDelete { rule } => format!("ufw delete allow {} >/dev/null", quote(rule)),
            Self::UfwDisable => "ufw --force disable >/dev/null".to_owned(),
            Self::FirewalldRemove { port } => format!(
                "firewall-cmd --permanent --remove-port={p} >/dev/null; firewall-cmd --remove-port={p} >/dev/null",
                p = quote(port)
            ),
            Self::ApacheDismod { module } => format!("a2dismod -q -f {} >/dev/null", quote(module)),
            Self::AdminRemove {
                bin,
                config,
                user,
                key_id,
            } => format!(
                "runuser -u {u} -- {b} admin remove --config {c} --key-id {k}",
                u = quote(user),
                b = quote(bin),
                c = quote(config),
                k = quote(key_id)
            ),
            Self::CertbotDelete { domain } => {
                format!(
                    "certbot delete --non-interactive --cert-name {} >/dev/null 2>&1 || true",
                    quote(domain)
                )
            }
        }
    }
}

/// What the output of a step reports.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    /// Rollback actions in order of appearance.
    pub undo: Vec<UndoAction>,
    /// Nothing changed.
    pub noop: bool,
    /// Notices (`@note`).
    pub notes: Vec<String>,
    /// SHA-256 computed by the server (`@sha256`).
    pub sha256: Option<String>,
}

/// Reads the `@` lines of an output. Unreadable `@undo` lines are an error
/// (the rollback would otherwise be incomplete).
pub fn marks(stdout: &str) -> Result<Marks> {
    let mut m = Marks::default();
    for line in stdout.lines() {
        let mut f = line.split('\t');
        match f.next() {
            Some("@undo") => {
                let rest: Vec<&str> = f.collect();
                m.undo.push(UndoAction::parse(&rest)?);
            }
            Some("@noop") => m.noop = true,
            Some("@note") => m.notes.push(f.collect::<Vec<_>>().join(" ")),
            Some("@sha256") => m.sha256 = f.next().map(str::to_owned),
            _ => {}
        }
    }
    Ok(m)
}

/// Journal of a session: rollback actions per step.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Journal {
    /// (Step number, action) in order.
    pub entries: Vec<(usize, UndoAction)>,
}

impl Journal {
    /// Appends the actions of a step.
    pub fn add(&mut self, step: usize, actions: &[UndoAction]) {
        self.entries
            .extend(actions.iter().cloned().map(|a| (step, a)));
    }

    /// In reverse order.
    pub fn reversed(&self) -> impl Iterator<Item = &(usize, UndoAction)> {
        self.entries.iter().rev()
    }

    /// Empty?
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_marks() {
        let out = "fsip-serverd 0.1.0\n@sha256\tabc\n@undo\tremove_file\t/usr/local/bin/fsip-serverd\n@undo\trestore_file\t/etc/caddy/Caddyfile\t/etc/caddy/Caddyfile.fsip-backup-1\n@note\tbackup /x\n@noop\n";
        let m = marks(out).unwrap();
        assert!(m.noop);
        assert_eq!(m.sha256.as_deref(), Some("abc"));
        assert_eq!(m.notes, vec!["backup /x"]);
        assert_eq!(
            m.undo,
            vec![
                UndoAction::RemoveFile {
                    path: "/usr/local/bin/fsip-serverd".into()
                },
                UndoAction::RestoreFile {
                    path: "/etc/caddy/Caddyfile".into(),
                    backup: "/etc/caddy/Caddyfile.fsip-backup-1".into()
                },
            ]
        );
    }

    #[test]
    fn nonsense_is_rejected() {
        assert!(marks("@undo\tremove_dir\trelative\n").is_err());
        assert!(marks("@undo\tremove_dir\t/a/../b\n").is_err());
        assert!(marks("@undo\treload\tcaddy; rm -rf /\n").is_err());
        assert!(marks("@undo\trm_everything\t/\n").is_err());
    }

    #[test]
    fn rollback_in_reverse_order() {
        let mut j = Journal::default();
        j.add(
            1,
            &[UndoAction::RemoveUser {
                name: "fsip".into(),
            }],
        );
        j.add(
            2,
            &[
                UndoAction::RemoveDir {
                    path: "/etc/fsip".into(),
                },
                UndoAction::RemoveDir {
                    path: "/var/lib/fsip".into(),
                },
            ],
        );
        let order: Vec<String> = j.reversed().map(|(_, a)| a.script()).collect();
        assert_eq!(
            order,
            vec![
                "rm -rf -- '/var/lib/fsip'",
                "rm -rf -- '/etc/fsip'",
                "userdel 'fsip'"
            ]
        );
    }
}
