//! "Set up a server" wizard: set up a Linux server via SSH for this store,
//! update it or remove FSIP again (via [`fsip_provision`]).
//!
//! Flow: [`Studio::setup_connect`] (connection, host key) →
//! [`Studio::setup_trust`] (sign-in only now, read-only survey) →
//! [`Studio::setup_dns`] → [`Studio::setup_plan`] (numbered list of all
//! changes) → [`Studio::setup_run`] (execute, roll back on error; then
//! connection test via `admin@1`, close SSH, discard credentials).
//!
//! **Security:** passwords and passphrases live only in [`Session`] (as
//! [`Secret`], overwritten on drop) and only until the wizard ends.
//! They never end up in a file, the log or a response to the
//! UI. Pairing needs no code: the admin key is created here and
//! only its public part goes to the server via SSH.

mod errors;
pub mod programs;
mod views;

use std::path::PathBuf;
use std::time::Duration;

use fsip_admin::client::AdminClient;
use fsip_provision::artifact::{self, Artifact};
use fsip_provision::assess;
use fsip_provision::dns;
use fsip_provision::plan::{self, AdminKey, AuthChoice, LoginInfo, Plan, Purpose, layout::Layout};
use fsip_provision::remote::{Privilege, detect_privilege};
use fsip_provision::run::{Event, Runner, stamp};
use fsip_provision::secret::Secret;
use fsip_provision::ssh::{self, HostKey, HostKeyStatus, Login, Pending, Target, hostkey};
use fsip_provision::survey::{self, Survey};
use fsip_trust::KeyPair;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub use errors::SETUP_CODES;
use errors::no_session;
pub use views::*;

use crate::Studio;
use crate::error::{Result, StudioError};

/// SSH access from the wizard (no secrets), remembered in the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshMemo {
    /// Address.
    pub host: String,
    /// Port.
    pub port: u16,
    /// User.
    pub user: String,
    /// Host key (OpenSSH format).
    pub host_key: String,
    /// Fingerprint.
    pub fingerprint: String,
    /// Admin API address Studio was paired with after setup.
    #[serde(default)]
    pub admin_url: String,
}

/// Running wizard. Holds the SSH connection and the credentials – only here and
/// only until [`Studio::setup_cancel`] or the end of [`Studio::setup_run`].
pub struct Session {
    purpose: Purpose,
    target: Target,
    login: Login,
    sudo: Option<Secret>,
    host_key: HostKey,
    status: HostKeyStatus,
    peer: std::net::IpAddr,
    pending: Option<Pending>,
    ssh: Option<ssh::Session>,
    privilege: Option<Privilege>,
    survey: Option<Survey>,
    layout: Layout,
    admin: Option<KeyPair>,
    device: String,
    plan: Option<Plan>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("target", &self.target)
            .field("purpose", &self.purpose)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Discards credentials immediately (in addition to overwriting on drop).
    fn wipe(&mut self) {
        if let Some(s) = self.sudo.as_mut() {
            s.wipe();
        }
        match &mut self.login {
            Login::Password(p) => p.wipe(),
            Login::KeyFile {
                passphrase: Some(p),
                ..
            } => p.wipe(),
            _ => {}
        }
        if let Some(Privilege::Sudo(p)) = self.privilege.as_mut() {
            p.wipe();
        }
    }

    async fn close(mut self) {
        self.wipe();
        if let Some(p) = self.pending.take() {
            p.close().await;
        }
        if let Some(s) = self.ssh.take() {
            s.close().await;
        }
    }

    fn login_info(&self) -> LoginInfo {
        LoginInfo {
            user: self.target.user.clone(),
            key_login: self.login.is_key(),
            ssh_port: self.target.port,
        }
    }
}

/// Event for the UI (progress).
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Progress {
    /// From the execution.
    Run(Event),
    /// Connection test via `admin@1`.
    Verify {
        /// `verify`.
        event: &'static str,
        /// `running`, `done`, `failed`.
        state: &'static str,
    },
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn login_from(req: &ConnectRequest) -> Result<Login> {
    Ok(match req.auth {
        AuthKind::Agent => Login::Agent,
        AuthKind::Key => {
            let p = req.key_path.trim();
            if p.is_empty() {
                return Err(StudioError::new("setup_invalid", "choose a key file")
                    .with("field", "key_path"));
            }
            let path = match (p.strip_prefix("~/"), home()) {
                (Some(rest), Some(h)) => h.join(rest),
                _ => PathBuf::from(p),
            };
            Login::KeyFile {
                path,
                passphrase: req.key_passphrase.clone().filter(|s| !s.is_empty()),
            }
        }
        AuthKind::Password => match req.password.clone().filter(|s| !s.is_empty()) {
            Some(pw) => Login::Password(pw),
            None => {
                return Err(StudioError::new("setup_invalid", "type the password")
                    .with("field", "password"));
            }
        },
    })
}

/// Ports that a "SSH, HTTP, HTTPS only" firewall would block from outside.
fn blocked_by_firewall(s: &Survey, ssh_port: u16) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for l in s.listeners.iter().filter(|l| !l.local_only()) {
        if [ssh_port, 80, 443].contains(&l.port) {
            continue;
        }
        let name = if l.processes.is_empty() {
            l.port.to_string()
        } else {
            format!("{} ({})", l.port, l.processes.join(", "))
        };
        if !v.contains(&name) {
            v.push(name);
        }
    }
    v
}

impl Studio {
    /// Sets the folders with bundled server programs (Tauri: resources).
    pub fn set_server_bundles(&self, dirs: Vec<PathBuf>) {
        if let Ok(mut b) = self.bundles.lock() {
            *b = dirs;
        }
    }

    /// Only effective in debug builds (demo under Xvfb, tests without a public
    /// certificate): check `admin@1` at `url` after setup.
    pub fn set_setup_verify_url(&self, url: Option<String>) {
        if let Ok(mut u) = self.verify_url.lock() {
            *u = url;
        }
    }

    /// Paths on the server (default: [`Layout::standard`]; tests put everything under
    /// one folder).
    pub fn set_setup_layout(&self, layout: Layout) {
        if let Ok(mut l) = self.layout.lock() {
            *l = layout;
        }
    }

    fn layout(&self) -> Layout {
        self.layout.lock().map(|l| l.clone()).unwrap_or_default()
    }

    fn programs(&self) -> Vec<Artifact> {
        let dirs = self.bundles.lock().map(|b| b.clone()).unwrap_or_default();
        programs::discover(&dirs)
    }

    fn known_hosts_path(&self) -> PathBuf {
        self.data_dir.join("known_hosts")
    }

    /// SSH keys and ssh-agent of this computer (to offer).
    pub async fn setup_local_auth(&self) -> fsip_provision::ssh::keys::LocalAuth {
        match home() {
            Some(h) => fsip_provision::ssh::keys::local_auth(&h).await,
            None => fsip_provision::ssh::keys::LocalAuth::default(),
        }
    }

    /// Remembered SSH access of the project.
    pub async fn setup_memo(&self) -> Result<Option<SshMemo>> {
        self.with(|o| Ok(o.meta.ssh.clone())).await
    }

    /// Step 1: connect and check the host key. On a mismatch with a
    /// known entry: hard stop. Credentials are not sent yet.
    pub async fn setup_connect(&self, req: ConnectRequest) -> Result<HostKeyView> {
        self.with(|_| Ok(())).await?;
        if let Some(old) = self.setup.lock().await.take() {
            old.close().await;
        }
        let target = Target {
            host: req.host.trim().to_owned(),
            port: req.port,
            user: req.user.trim().to_owned(),
        };
        target.check().map_err(StudioError::from)?;
        let login = login_from(&req)?;
        let pending = ssh::open(&target, Duration::from_secs(15)).await?;
        let names = target.known_names(Some(pending.peer));
        let mut files = home()
            .map(|h| hostkey::default_files(&h))
            .unwrap_or_default();
        files.push(self.known_hosts_path());
        let mut status = hostkey::check(&names, &pending.host_key, &hostkey::read_files(&files));
        // The key remembered in the project counts like a known_hosts entry.
        if let (HostKeyStatus::Unknown, Ok(Some(m))) = (&status, self.setup_memo().await) {
            if m.host == target.host && m.port == target.port {
                status = if m.host_key == pending.host_key.openssh {
                    HostKeyStatus::Known {
                        file: "FSIP Studio project".into(),
                        line: 0,
                    }
                } else {
                    HostKeyStatus::Changed {
                        file: "FSIP Studio project".into(),
                        line: 0,
                        known: m.fingerprint.clone(),
                    }
                };
            }
        }
        let view = HostKeyView {
            host: target.host.clone(),
            port: target.port,
            user: target.user.clone(),
            algorithm: pending.host_key.algorithm.clone(),
            fingerprint: pending.host_key.fingerprint.clone(),
            status: status.clone(),
            peer: pending.peer.ip().to_string(),
        };
        if let HostKeyStatus::Changed { file, line, known } = &status {
            let presented = pending.host_key.fingerprint.clone();
            pending.close().await;
            return Err(fsip_provision::ProvisionError::HostKeyChanged {
                host: target.host.clone(),
                file: file.clone(),
                line: *line,
                known: known.clone(),
                presented,
            }
            .into());
        }
        let session = Session {
            purpose: req.purpose,
            peer: pending.peer.ip(),
            host_key: pending.host_key.clone(),
            target,
            login,
            sudo: req.sudo_password.clone().filter(|s| !s.is_empty()),
            status,
            pending: Some(pending),
            ssh: None,
            privilege: None,
            survey: None,
            layout: self.layout(),
            admin: None,
            device: String::new(),
            plan: None,
        };
        *self.setup.lock().await = Some(session);
        Ok(view)
    }

    /// Step 2: fingerprint confirmed (or known) → sign in, check permissions,
    /// survey the server (read-only).
    pub async fn setup_trust(&self, confirmed: bool) -> Result<SurveyView> {
        let mut g = self.setup.lock().await;
        let s = g.as_mut().ok_or_else(no_session)?;
        if let Some(p) = s.pending.take() {
            if matches!(s.status, HostKeyStatus::Unknown) && !confirmed {
                p.close().await;
                return Err(fsip_provision::ProvisionError::HostKeyNotConfirmed.into());
            }
            let mut conn = p.login(&s.login).await?;
            let privilege = detect_privilege(&mut conn, &s.target.user, s.sudo.as_ref()).await?;
            s.ssh = Some(conn);
            s.privilege = Some(privilege);
            if matches!(s.status, HostKeyStatus::Unknown) {
                self.remember_host(&s.target, &s.host_key);
            }
        }
        let (Some(conn), Some(pr)) = (s.ssh.as_mut(), s.privilege.as_ref()) else {
            return Err(no_session());
        };
        let sv = survey::collect(conn, pr, &s.layout, &s.target.user).await?;
        s.survey = Some(sv.clone());
        let privilege = match pr {
            Privilege::Root => "root",
            _ => "sudo",
        };
        let info = s.login_info();
        let purpose = s.purpose;
        let peer = s.peer;
        drop(g);
        let programs = self.programs();
        let issues = assess::assess(&sv, &programs, &self.layout(), purpose != Purpose::Install);
        let program = artifact::normalize_arch(&sv.arch)
            .and_then(|a| artifact::pick(&programs, a))
            .map(|a| ProgramView {
                version: a.version.clone(),
                arch: a.arch.clone(),
                libc: a.libc.clone(),
                size: a.size,
                sha256: a.sha256.clone(),
            });
        let suggested = self
            .with(|o| {
                let url = o
                    .meta
                    .server
                    .as_ref()
                    .map(|l| l.url.clone())
                    .unwrap_or_default();
                let from_link = url
                    .trim_start_matches("https://")
                    .split(['/', ':'])
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                let origin =
                    o.p.latest_root()
                        .ok()
                        .and_then(|(_, _, r)| r.origins.first().cloned())
                        .unwrap_or_default();
                Ok(sv
                    .fsip
                    .as_ref()
                    .map(|i| {
                        i.public_url
                            .trim_start_matches("https://")
                            .trim_end_matches('/')
                            .to_owned()
                    })
                    .filter(|d| !d.is_empty())
                    .or_else(|| (!from_link.is_empty()).then_some(from_link))
                    .unwrap_or(origin))
            })
            .await
            .unwrap_or_default();
        let ssh_port = sv.sshd.port.unwrap_or(info.ssh_port);
        let other_sudo = sv.sudo_users.iter().any(|u| u != "root");
        Ok(SurveyView {
            os: sv.os.pretty_name.clone(),
            arch: sv.arch.clone(),
            hostname: sv.hostname.clone(),
            memory_mb: sv.memory.total_kb / 1024,
            memory_free_mb: sv.memory.available_kb / 1024,
            disk_free_mb: sv.free_kb("/var/lib").map(|k| k / 1024),
            systemd: sv.systemd,
            web: assess::web_summary(&sv),
            web_choice: assess::web_choice(&sv),
            firewall: sv.firewall.clone(),
            selinux: sv.selinux.clone(),
            installed: sv.fsip.clone(),
            blocked: assess::blocked(&issues),
            issues,
            suggested_domain: suggested,
            program,
            harden: HardenOptions {
                firewall: sv.has("ufw"),
                firewall_blocks: blocked_by_firewall(&sv, ssh_port),
                ssh_port,
                auto_updates: sv.package_manager() == Some("apt"),
                auto_updates_on: sv.auto_updates_enabled,
                no_password_login: info.key_login && sv.sshd.include_dir,
                password_login_on: sv.sshd.password_auth.unwrap_or(true),
                no_root_login: other_sudo && sv.sshd.include_dir,
                sudo_users: sv.sudo_users.clone(),
            },
            user: info.user,
            privilege: privilege.into(),
            addresses: dns::expected(peer, &sv.addresses),
            certbot_missing: matches!(
                assess::web_choice(&sv),
                Some(assess::WebChoice::Nginx | assess::WebChoice::Apache)
            ) && !sv.has("certbot"),
            purpose,
        })
    }

    fn remember_host(&self, t: &Target, k: &HostKey) {
        let name = hostkey::host_name(&t.host, t.port);
        let line = format!("{}\n", hostkey::line_for(&name, k));
        let path = self.known_hosts_path();
        let _ = std::fs::create_dir_all(&self.data_dir);
        let mut text = std::fs::read_to_string(&path).unwrap_or_default();
        if !text.contains(line.trim()) {
            text.push_str(&line);
            let _ = std::fs::write(&path, text);
        }
    }

    /// Check DNS: does the domain point to this server?
    pub async fn setup_dns(&self, domain: &str) -> Result<DnsView> {
        let domain = domain.trim().trim_end_matches('.').to_lowercase();
        fsip_provision::shell::check_domain(&domain)?;
        let expected = {
            let g = self.setup.lock().await;
            let s = g.as_ref().ok_or_else(no_session)?;
            let nics = s
                .survey
                .as_ref()
                .map(|v| v.addresses.clone())
                .unwrap_or_default();
            dns::expected(s.peer, &nics)
        };
        Ok(dns::check(&domain, &expected).await)
    }

    /// Step 3: create the plan (nothing is changed).
    pub async fn setup_plan(&self, req: PlanRequest) -> Result<PlanView> {
        let (p, pass, _, _) = self.snapshot().await?;
        let mut g = self.setup.lock().await;
        let s = g.as_mut().ok_or_else(no_session)?;
        let sv = s.survey.clone().ok_or_else(no_session)?;
        let programs = self.programs();
        let mut choices = req.choices.clone();
        choices.domain = choices.domain.trim().trim_end_matches('.').to_lowercase();
        let device = if req.device.trim().is_empty() {
            "FSIP Studio".to_owned()
        } else {
            req.device.trim().chars().take(60).collect()
        };
        if s.admin.is_none() {
            s.admin = Some(KeyPair::generate());
        }
        let kp = s.admin.as_ref().ok_or_else(no_session)?;
        let admin = AdminKey {
            public_b64: fsip_admin::sig::public_b64(kp),
            key_id: kp.key_id().to_string(),
            name: if device == "FSIP Studio" {
                device.clone()
            } else {
                format!("FSIP Studio ({device})")
            },
        };
        let entitlements_key = match (&choices.auth, s.purpose) {
            (AuthChoice::Oidc { .. }, Purpose::Install | Purpose::Repair) => {
                Some(export_entitlements(&p, &pass, &self.data_dir)?)
            }
            _ => None,
        };
        // Before disabling password or root login: another
        // login with the same method must succeed.
        if choices.harden.no_password_login || choices.harden.no_root_login {
            ssh::probe_login(&s.target, &s.host_key, &s.login).await?;
        }
        let arch = artifact::normalize_arch(&sv.arch).unwrap_or_default();
        let login = s.login_info();
        let plan = plan::build(plan::Request {
            purpose: s.purpose,
            choices: &choices,
            survey: &sv,
            layout: &s.layout,
            artifact: artifact::pick(&programs, arch),
            admin: Some(&admin),
            login: &login,
            entitlements_key,
        })?;
        s.device = device;
        s.plan = Some(plan.clone());
        Ok(plan)
    }

    /// Step 4: execute. Roll back on error. Then (setup) connection test
    /// via `admin@1` with server ID check, save the pairing, close SSH and
    /// discard credentials – also on errors.
    pub async fn setup_run(&self, mut on: Box<dyn FnMut(Progress) + Send>) -> Result<Outcome> {
        let mut session = self.setup.lock().await.take().ok_or_else(no_session)?;
        let out = self.run_session(&mut session, &mut on).await;
        session.close().await;
        out
    }

    async fn run_session(
        &self,
        s: &mut Session,
        on: &mut Box<dyn FnMut(Progress) + Send>,
    ) -> Result<Outcome> {
        let plan = s.plan.clone().ok_or_else(no_session)?;
        let (p, _, meta, _) = self.snapshot().await?;
        let server_id = p.server_id().map(|i| i.to_string()).unwrap_or_default();
        let (Some(conn), Some(privilege)) = (s.ssh.as_mut(), s.privilege.as_ref()) else {
            return Err(no_session());
        };
        let mut secrets: Vec<Secret> = Vec::new();
        if let Some(x) = s.login.secret() {
            secrets.push(x.clone());
        }
        let mut runner = Runner {
            remote: conn,
            privilege,
            stamp: stamp(),
            secrets,
        };
        let mut report = runner.run(&plan, &mut |e| on(Progress::Run(e))).await;
        let mut error = report.error.as_deref().map(|c| {
            let failed = report
                .steps
                .iter()
                .find(|r| r.state == fsip_provision::run::StepState::Failed);
            let mut e = StudioError::new(
                if c == "integrity" {
                    "setup_integrity"
                } else {
                    "setup_step"
                },
                failed.map(|f| f.detail.clone()).unwrap_or_default(),
            );
            if let Some(f) = failed {
                e = e.with("step", f.n.to_string());
            }
            e
        });
        let mut server = None;
        let mut rolled_back = !report.ok && !report.undo.is_empty();
        if report.ok && matches!(plan.purpose, Purpose::Install | Purpose::Repair) {
            on(Progress::Verify {
                event: "verify",
                state: "running",
            });
            let kp = s
                .admin
                .as_ref()
                .map(|k| KeyPair::from_secret_bytes(&k.secret_bytes()))
                .ok_or_else(no_session)?;
            match self.verify(&plan, kp, &s.device).await {
                Ok(v) => {
                    on(Progress::Verify {
                        event: "verify",
                        state: "done",
                    });
                    server = Some(v);
                }
                Err(e) => {
                    on(Progress::Verify {
                        event: "verify",
                        state: "failed",
                    });
                    let journal = report.journal.clone();
                    let mut log = std::mem::take(&mut report.log);
                    log.push_str(&format!("admin@1 check failed: {}\n", e.message));
                    report.undo = runner
                        .rollback(&journal, &mut report.steps, &mut log, &mut |ev| {
                            on(Progress::Run(ev))
                        })
                        .await;
                    report.log = log;
                    report.ok = false;
                    rolled_back = true;
                    error = Some(
                        StudioError::new("setup_verify", e.message.clone())
                            .with("url", plan.admin_url.clone())
                            .with("cause", e.code),
                    );
                }
            }
        }
        if report.ok && plan.purpose == Purpose::Remove {
            let linked_here = meta
                .ssh
                .as_ref()
                .map(|m| m.admin_url.clone())
                .unwrap_or_default();
            let same = meta.server.as_ref().is_some_and(|l| {
                l.url == linked_here
                    || l.url
                        .trim_start_matches("https://")
                        .split(['/', ':'])
                        .next()
                        == Some(plan.domain.as_str())
            });
            if same {
                let _ = self.disconnect().await;
            }
        }
        let memo = SshMemo {
            host: s.target.host.clone(),
            port: s.target.port,
            user: s.target.user.clone(),
            host_key: s.host_key.openssh.clone(),
            fingerprint: s.host_key.fingerprint.clone(),
            admin_url: server
                .as_ref()
                .and_then(|v| v.link.as_ref().map(|l| l.url.clone()))
                .or_else(|| meta.ssh.as_ref().map(|m| m.admin_url.clone()))
                .unwrap_or_default(),
        };
        let keep_memo = report.ok && plan.purpose != Purpose::Remove;
        let log_path = self
            .with(|o| {
                o.meta.ssh = if keep_memo {
                    Some(memo.clone())
                } else if plan.purpose == Purpose::Remove && report.ok {
                    None
                } else {
                    o.meta.ssh.clone()
                };
                o.save_meta()?;
                let dir = o.p.dir.join("logs");
                std::fs::create_dir_all(&dir)?;
                let host: String = memo
                    .host
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                let path = dir.join(format!("server-setup-{}-{host}.log", stamp()));
                std::fs::write(&path, &report.log)?;
                Ok(path.display().to_string())
            })
            .await
            .unwrap_or_default();
        let republish = if report.ok && plan.purpose == Purpose::Update {
            let (p, _, _, _) = self.snapshot().await?;
            republish_reasons(&p)
        } else {
            Vec::new()
        };
        Ok(Outcome {
            republish,
            ok: report.ok,
            purpose: plan.purpose,
            steps: report.steps,
            undo: report.undo,
            rolled_back,
            error,
            public_url: plan.public_url.clone(),
            admin_url: plan.admin_url.clone(),
            server_id,
            log_path,
            locations: plan.locations.clone(),
            server,
            domain: plan.domain.clone(),
            web: plan.web,
        })
    }

    /// Connection test via `admin@1` (waits for the certificate, at most 2 minutes)
    /// and adoption as this project's pairing.
    async fn verify(
        &self,
        plan: &Plan,
        kp: KeyPair,
        device: &str,
    ) -> Result<crate::server::ServerView> {
        let over = self.verify_url.lock().ok().and_then(|u| u.clone());
        let url = match over {
            Some(u) if cfg!(debug_assertions) && !u.is_empty() => u,
            _ => plan.admin_url.clone(),
        };
        let mut last = StudioError::new("server", "no answer");
        for _ in 0..40 {
            match AdminClient::connect(&url, KeyPair::from_secret_bytes(&kp.secret_bytes())).await {
                Ok(c) => match c.info().await {
                    Ok(_) => return self.adopt_client(c, kp, device).await,
                    Err(e) => last = e.into(),
                },
                Err(e) => last = e.into(),
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
        Err(last)
    }

    /// Read-only commands for "Check over SSH…" in the signed-in session.
    pub(crate) async fn setup_diagnose_script(&self) -> Result<crate::diagnose::SshReport> {
        let mut g = self.setup.lock().await;
        let s = g.as_mut().ok_or_else(no_session)?;
        let (Some(conn), Some(pr)) = (s.ssh.as_mut(), s.privilege.as_ref()) else {
            return Err(no_session());
        };
        let script = fsip_provision::plan::scripts::diagnose(&s.layout);
        let out = fsip_provision::remote::as_root(conn, pr, &script).await?;
        let mut text = out.stdout;
        if let Some(secret) = pr.secret() {
            // Never return the sudo password, not even by accident.
            text = text.replace(secret.expose(), "••••");
        }
        Ok(crate::diagnose::SshReport {
            host: s.target.host.clone(),
            sections: fsip_provision::plan::scripts::diagnose_sections(&text)
                .into_iter()
                .map(|(name, text)| crate::diagnose::SshSection { name, text })
                .collect(),
        })
    }

    /// Cancels the wizard (close SSH, discard credentials).
    pub async fn setup_cancel(&self) {
        if let Some(s) = self.setup.lock().await.take() {
            s.close().await;
        }
    }

    /// Is a wizard running?
    pub async fn setup_active(&self) -> bool {
        self.setup.lock().await.is_some()
    }

    /// "Server status" via `admin@1`: version, uptime, storage, recent errors.
    pub async fn server_status(&self) -> Result<StatusView> {
        let c = self.client().await?;
        let info = c.info().await?;
        let status = c.status().await?;
        let bundled_version = self.programs().first().map(|a| a.version.clone());
        Ok(StatusView {
            url: c.base().to_owned(),
            status,
            info,
            bundled_version,
        })
    }
}

/// Key of the `entitlements` role for the server (sign-in only), briefly via
/// a file with tight permissions that is deleted right away.
fn export_entitlements(
    p: &fsip_cli::project::Project,
    pass: &Zeroizing<String>,
    data_dir: &std::path::Path,
) -> Result<Zeroizing<Vec<u8>>> {
    let tmp = data_dir.join(format!("entitlements-{}.tmp", stamp()));
    let _ = std::fs::create_dir_all(data_dir);
    let mut pw = fsip_cli::keystore::Passphrases::fixed(pass);
    let r = fsip_cli::commands::export::role_key(
        p,
        "entitlements",
        &tmp,
        fsip_cli::commands::export::ExportForm::Plain,
        &mut pw,
    );
    let bytes = std::fs::read(&tmp).map(Zeroizing::new);
    let _ = std::fs::remove_file(&tmp);
    r.map_err(|e| StudioError::from(e).with("field", "issuer"))?;
    Ok(bytes?)
}

/// Reasons to publish again after a server program update: store
/// settings that only the new server serves or checks.
pub fn republish_reasons(p: &fsip_cli::project::Project) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(a) = fsip_cli::access::AccessFile::load(p) {
        if !a.members.is_empty() || !a.spaces.is_empty() {
            out.push("access".to_owned());
        }
    }
    if let Ok(Some(f)) = fsip_cli::feedback::load(p) {
        if f.has_user_text() {
            out.push("feedback".to_owned());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_codes_are_registered() {
        for c in SETUP_CODES {
            assert!(crate::error::CODES.contains(&c), "{c}");
        }
    }

    #[test]
    fn passwords_are_not_output() {
        let req: ConnectRequest = serde_json::from_str(
            r#"{"host":"203.0.113.7","user":"anna","auth":"password","password":"pw-123456","sudo_password":"sudo-987654","purpose":"install"}"#,
        )
        .unwrap();
        assert_eq!(req.port, 22);
        let dbg = format!("{req:?}");
        assert!(!dbg.contains("pw-123456") && !dbg.contains("sudo-987654"));
        let login = login_from(&req).unwrap();
        assert!(!format!("{login:?}").contains("pw-123456"));
        assert!(!login.is_key());
        let mut bad = req.clone();
        bad.auth = AuthKind::Key;
        assert_eq!(login_from(&bad).unwrap_err().params["field"], "key_path");
    }
}
