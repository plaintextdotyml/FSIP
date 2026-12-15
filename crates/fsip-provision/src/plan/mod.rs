//! The plan: a numbered list of **all** changes, shown and only executed after
//! explicit confirmation. Every step has a typed kind
//! ([`StepKind`], for the text in the UI) and an idempotent script
//! ([`scripts`]).
//!
//! Purposes ([`Purpose`]): set up, repair (FSIP is already there), update the
//! program, remove.

pub mod layout;
pub mod scripts;
pub mod web;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::artifact::Artifact;
use crate::assess::{WebChoice, web_choice};
use crate::error::{ProvisionError, Result, invalid};
use crate::shell::check_domain;
use crate::survey::{Survey, ss};
use layout::Layout;

/// What the plan is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Fresh setup.
    Install,
    /// FSIP is already there: add missing parts, keep the configuration.
    Repair,
    /// Update the program only.
    Update,
    /// Remove FSIP.
    Remove,
}

/// Sign-in to the store.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AuthChoice {
    /// No accounts: public store.
    #[default]
    None,
    /// Existing OpenID Connect provider.
    Oidc {
        /// Issuer (exactly as in the token).
        issuer: String,
    },
}

/// Optional hardening (everything off by default).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hardening {
    /// Firewall (ufw): only SSH, HTTP, HTTPS.
    #[serde(default)]
    pub firewall: bool,
    /// Automatic security updates.
    #[serde(default)]
    pub auto_updates: bool,
    /// Disable SSH password authentication.
    #[serde(default)]
    pub no_password_login: bool,
    /// Disable SSH login as root.
    #[serde(default)]
    pub no_root_login: bool,
}

/// Inputs from the UI.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices {
    /// Domain of the store.
    #[serde(default)]
    pub domain: String,
    /// Sign-in.
    #[serde(default)]
    pub auth: AuthChoice,
    /// Commercial operator.
    #[serde(default)]
    pub business: bool,
    /// E-mail for Let's Encrypt (optional).
    #[serde(default)]
    pub acme_email: String,
    /// Install certbot if missing (nginx, Apache).
    #[serde(default)]
    pub install_certbot: bool,
    /// Hardening.
    #[serde(default)]
    pub harden: Hardening,
    /// On removal: keep data (database, store files).
    #[serde(default)]
    pub keep_data: bool,
}

/// Studio's public admin key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminKey {
    /// Base64 of the 32 bytes.
    pub public_b64: String,
    /// Key ID.
    pub key_id: String,
    /// Display name on the server.
    pub name: String,
}

/// Details of the SSH session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginInfo {
    /// User.
    pub user: String,
    /// Authenticated with a key.
    pub key_login: bool,
    /// SSH-Port.
    pub ssh_port: u16,
}

/// Kind of a step (with the details for the text).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepKind {
    /// Create a system user.
    CreateUser {
        /// Name.
        user: String,
    },
    /// Create folders.
    CreateDirs {
        /// Paths.
        dirs: Vec<String>,
    },
    /// Install the program.
    InstallProgram {
        /// Target.
        path: String,
        /// Version.
        version: String,
        /// SHA-256.
        sha256: String,
    },
    /// Write the configuration.
    WriteConfig {
        /// File.
        path: String,
        /// Public URL.
        public_url: String,
        /// Keep the existing file.
        keep: bool,
    },
    /// Add keys of newer versions to the existing configuration
    /// (`fsip-serverd config-upgrade`, backup, existing values stay).
    UpgradeConfig {
        /// File.
        path: String,
    },
    /// Store the key for accounts.
    InstallKey {
        /// File.
        path: String,
    },
    /// Write the (hardened) systemd unit.
    ServiceUnit {
        /// File.
        path: String,
    },
    /// Register Studio's admin key.
    RegisterAdmin {
        /// Display name.
        name: String,
    },
    /// Start the service.
    StartService {
        /// Service.
        name: String,
        /// Restart (the program was replaced).
        restart: bool,
    },
    /// Entry in the existing Caddy.
    WebCaddy {
        /// New file.
        file: String,
        /// Caddyfile (gets an `import` line).
        caddyfile: String,
    },
    /// Entry in the existing nginx.
    WebNginx {
        /// New file.
        file: String,
    },
    /// Entry in the existing Apache.
    WebApache {
        /// New file.
        file: String,
    },
    /// Install certbot.
    InstallCertbot {
        /// Package manager.
        pm: String,
    },
    /// Certificate via certbot.
    Certificate {
        /// Domain.
        domain: String,
    },
    /// Open ports in the firewall.
    OpenFirewall {
        /// ufw or firewalld.
        tool: String,
        /// Ports.
        ports: Vec<u16>,
    },
    /// Hardening: firewall only for SSH, HTTP, HTTPS.
    HardenFirewall {
        /// Ports.
        ports: Vec<u16>,
    },
    /// Hardening: automatic security updates.
    AutoUpdates,
    /// Hardening: SSH.
    HardenSsh {
        /// Password authentication off.
        password: bool,
        /// Root login off.
        root: bool,
        /// File.
        file: String,
    },
    /// Removal: withdraw the web server entry.
    RemoveWeb {
        /// Web server.
        server: String,
        /// Files.
        files: Vec<String>,
    },
    /// Removal: stop the service.
    StopService {
        /// Service.
        name: String,
    },
    /// Removal: program, unit and configuration.
    RemoveFiles {
        /// Paths.
        paths: Vec<String>,
    },
    /// Removal: data.
    RemoveData {
        /// Path.
        path: String,
    },
    /// Removal: user.
    RemoveUser {
        /// Name.
        user: String,
    },
    /// Removal: delete copies set aside.
    CleanUp,
}

/// A step.
#[derive(Debug, Clone, Serialize)]
pub struct Step {
    /// Number (from 1).
    pub n: usize,
    /// Kind and details.
    #[serde(flatten)]
    pub kind: StepKind,
    /// Optional (hardening).
    pub optional: bool,
    /// Script (not passed to the UI).
    #[serde(skip)]
    pub script: String,
}

/// Content of a file to upload.
#[derive(Clone)]
pub enum UploadData {
    /// File on this machine.
    File(PathBuf),
    /// Bytes (e.g. generated configuration, keys; overwritten on drop).
    Bytes(Zeroizing<Vec<u8>>),
}

impl std::fmt::Debug for UploadData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(p) => write!(f, "File({})", p.display()),
            Self::Bytes(b) => write!(f, "Bytes({} bytes)", b.len()),
        }
    }
}

/// A file uploaded to the session folder before the steps.
#[derive(Debug, Clone)]
pub struct Upload {
    /// Name in the session folder.
    pub name: String,
    /// Content.
    pub data: UploadData,
}

/// Der Plan.
#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    /// Purpose.
    pub purpose: Purpose,
    /// Path to HTTPS.
    pub web: Option<WebChoice>,
    /// Domain.
    pub domain: String,
    /// Public URL of the store.
    pub public_url: String,
    /// URL of the administration (`admin@1`).
    pub admin_url: String,
    /// Local address of fsip-serverd (behind the web server).
    pub backend: String,
    /// Steps.
    pub steps: Vec<Step>,
    /// Where the configuration lives (for the summary).
    pub locations: Vec<String>,
    /// Files to upload.
    #[serde(skip)]
    pub uploads: Vec<Upload>,
}

/// Inputs for [`build`].
#[derive(Debug)]
pub struct Request<'a> {
    /// Purpose.
    pub purpose: Purpose,
    /// Inputs from the UI.
    pub choices: &'a Choices,
    /// Survey.
    pub survey: &'a Survey,
    /// Paths.
    pub layout: &'a Layout,
    /// Program (set up, repair, update).
    pub artifact: Option<&'a Artifact>,
    /// Studio's admin key (set up, repair).
    pub admin: Option<&'a AdminKey>,
    /// SSH session.
    pub login: &'a LoginInfo,
    /// Key of the `entitlements` role (only with sign-in).
    pub entitlements_key: Option<Zeroizing<Vec<u8>>>,
}

/// Port for fsip-serverd behind the web server: the previous one, otherwise the first free one
/// from 8480.
pub fn backend_port(s: &Survey) -> u16 {
    if let Some(p) = s
        .fsip
        .as_ref()
        .and_then(|i| i.listen.rsplit_once(':'))
        .and_then(|(_, p)| p.parse::<u16>().ok())
        .filter(|p| *p >= 1024)
    {
        return p;
    }
    (8480..8600)
        .find(|p| !ss::in_use(&s.listeners, *p))
        .unwrap_or(8480)
}

struct Builder {
    steps: Vec<Step>,
}

impl Builder {
    fn push(&mut self, kind: StepKind, script: String) {
        self.push_opt(kind, script, false);
    }

    fn push_opt(&mut self, kind: StepKind, script: String, optional: bool) {
        let n = self.steps.len() + 1;
        self.steps.push(Step {
            n,
            kind,
            optional,
            script,
        });
    }
}

fn dir_of(path: &str) -> String {
    path.rsplit_once('/')
        .map(|(d, _)| {
            if d.is_empty() {
                "/".to_owned()
            } else {
                d.to_owned()
            }
        })
        .unwrap_or_default()
}

/// Builds the plan.
pub fn build(r: Request<'_>) -> Result<Plan> {
    r.layout.check()?;
    match r.purpose {
        Purpose::Install | Purpose::Repair => install(r),
        Purpose::Update => update(r),
        Purpose::Remove => remove(r),
    }
}

fn setup_args(r: &Request<'_>, web: WebChoice, port: u16) -> Vec<String> {
    setup_args_for(r.layout, r.choices, web == WebChoice::Own, port)
}

/// Arguments for `fsip-serverd setup` as the plan uses them: `own_tls` = the
/// server obtains the certificate itself (port 443), otherwise behind an existing
/// web server on local port `port`.
pub fn setup_args_for(l: &Layout, c: &Choices, own_tls: bool, port: u16) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "--mode".into(),
        "single".into(),
        "--domain".into(),
        c.domain.clone(),
        "--admin-path".into(),
        l.admin_path.clone(),
        "--data-dir".into(),
        l.data.clone(),
        "--store-dir".into(),
        l.store.clone(),
        "--operator".into(),
        if c.business { "business" } else { "private" }.into(),
    ];
    if own_tls {
        a.extend(["--tls".into(), "acme".into(), "--port".into(), "443".into()]);
        if !c.acme_email.trim().is_empty() {
            a.extend(["--acme-email".into(), c.acme_email.trim().to_owned()]);
        }
    } else {
        a.extend([
            "--tls".into(),
            "proxy".into(),
            "--trusted-proxy".into(),
            "127.0.0.1".into(),
            "--trusted-proxy".into(),
            "::1".into(),
            "--bind".into(),
            "127.0.0.1".into(),
            "--port".into(),
            port.to_string(),
        ]);
    }
    match &c.auth {
        AuthChoice::None => a.extend(["--auth".into(), "none".into()]),
        AuthChoice::Oidc { issuer } => a.extend([
            "--auth".into(),
            "oidc".into(),
            "--issuer".into(),
            issuer.trim().to_owned(),
            "--entitlements-key".into(),
            format!("{}/{ENTITLEMENTS_FILE}", l.etc),
        ]),
    }
    a
}

/// File name of the `entitlements` role key in the configuration folder.
pub const ENTITLEMENTS_FILE: &str = "entitlements.key";

/// Does another web server entry already serve this domain (not
/// FSIP Studio's own)?
pub fn served_elsewhere(s: &Survey, domain: &str) -> Option<&'static str> {
    let caddy = s.caddy.sites.iter().any(|site| {
        !site.file.ends_with("/fsip.caddy")
            && site
                .addresses
                .iter()
                .any(|a| crate::survey::caddy::host_of(a).as_deref() == Some(domain))
    });
    if caddy {
        return Some("Caddy");
    }
    let nginx = s
        .nginx
        .servers
        .iter()
        .any(|v| !v.file.contains("/fsip-") && v.names.iter().any(|n| n == domain));
    if nginx {
        return Some("nginx");
    }
    None
}

fn check_choices(r: &Request<'_>) -> Result<()> {
    let c = r.choices;
    check_domain(&c.domain)?;
    if let Some(server) = served_elsewhere(r.survey, &c.domain) {
        return Err(invalid(
            "domain",
            format!("{server} already serves {} for another site", c.domain),
        ));
    }
    if let AuthChoice::Oidc { issuer } = &c.auth {
        let i = issuer.trim();
        if !i.starts_with("https://") || i.contains(char::is_whitespace) {
            return Err(invalid("issuer", "the issuer must be an https:// address"));
        }
        if r.entitlements_key.is_none() {
            return Err(invalid("issuer", "the entitlements key is missing"));
        }
    }
    let e = c.acme_email.trim();
    if !e.is_empty() && (!e.contains('@') || e.contains(char::is_whitespace) || e.len() > 254) {
        return Err(invalid("acme_email", "not an e-mail address"));
    }
    if c.harden.no_password_login && !r.login.key_login {
        return Err(invalid(
            "no_password_login",
            "password sign-in can only be turned off when this session uses a key",
        ));
    }
    if c.harden.no_root_login {
        let others = r.survey.sudo_users.iter().any(|u| u != "root");
        if !others {
            return Err(invalid(
                "no_root_login",
                "root sign-in can only be turned off when another user with sudo exists",
            ));
        }
    }
    if (c.harden.no_password_login || c.harden.no_root_login) && !r.survey.sshd.include_dir {
        return Err(invalid(
            "no_password_login",
            "this server's sshd_config does not read sshd_config.d",
        ));
    }
    if c.harden.firewall && !r.survey.has("ufw") {
        return Err(invalid("firewall", "ufw is not installed"));
    }
    if c.harden.auto_updates && r.survey.package_manager() != Some("apt") {
        return Err(invalid(
            "auto_updates",
            "automatic updates are offered for apt only",
        ));
    }
    Ok(())
}

fn install(r: Request<'_>) -> Result<Plan> {
    check_choices(&r)?;
    let s = r.survey;
    let l = r.layout;
    let c = r.choices;
    let art = r.artifact.ok_or_else(|| ProvisionError::NoArtifact {
        arch: s.arch.clone(),
    })?;
    let admin = r
        .admin
        .ok_or_else(|| invalid("admin", "the Studio's admin key is missing"))?;
    let web = web_choice(s).ok_or_else(|| {
        ProvisionError::Blocked("ports 80 and 443 are used by an unknown program".into())
    })?;
    let existed = s.fsip.as_ref().is_some_and(|i| i.config);
    let port = backend_port(s);
    let backend = format!("127.0.0.1:{port}");
    let public_url = format!("https://{}", c.domain);
    let admin_url = format!("{public_url}{}", l.admin_path);
    let mut b = Builder { steps: Vec::new() };
    let mut uploads = vec![Upload {
        name: "fsip-serverd".into(),
        data: UploadData::File(art.path.clone()),
    }];
    let mut locations = vec![
        l.config.clone(),
        l.data.clone(),
        l.unit.clone(),
        l.bin.clone(),
    ];

    b.push(
        StepKind::CreateUser {
            user: l.user.clone(),
        },
        scripts::create_user(l),
    );
    b.push(
        StepKind::CreateDirs {
            dirs: vec![l.etc.clone(), l.data.clone(), l.store.clone()],
        },
        scripts::create_dirs(l),
    );
    b.push(
        StepKind::InstallProgram {
            path: l.bin.clone(),
            version: art.version.clone(),
            sha256: art.sha256.clone(),
        },
        scripts::install_program(l, &art.sha256),
    );
    if let (AuthChoice::Oidc { .. }, Some(key)) = (&c.auth, &r.entitlements_key) {
        uploads.push(Upload {
            name: ENTITLEMENTS_FILE.into(),
            data: UploadData::Bytes(key.clone()),
        });
        b.push(
            StepKind::InstallKey {
                path: format!("{}/{ENTITLEMENTS_FILE}", l.etc),
            },
            scripts::install_key(l, ENTITLEMENTS_FILE),
        );
    }
    // Keep the existing configuration as long as it matches the chosen domain.
    let keep = existed
        && s.fsip
            .as_ref()
            .is_some_and(|i| i.public_url.trim_end_matches('/') == public_url);
    b.push(
        StepKind::WriteConfig {
            path: l.config.clone(),
            public_url: public_url.clone(),
            keep,
        },
        scripts::write_config(l, &setup_args(&r, web, port), keep),
    );
    if keep {
        // Setting up again on an older server: add new keys.
        b.push(
            StepKind::UpgradeConfig {
                path: l.config.clone(),
            },
            scripts::upgrade_config(l),
        );
    }
    b.push(
        StepKind::ServiceUnit {
            path: l.unit.clone(),
        },
        scripts::service_unit(l),
    );
    b.push(
        StepKind::RegisterAdmin {
            name: admin.name.clone(),
        },
        scripts::register_admin(l, &admin.public_b64, &admin.key_id, &admin.name, existed),
    );
    // Firewall before the start: Let's Encrypt (own TLS) needs port 443 from outside.
    let mut need: Vec<u16> = Vec::new();
    for p in [80u16, 443] {
        if !s.firewall.allows(p) {
            need.push(p);
        }
    }
    let tool = match s.firewall {
        crate::survey::Firewall::Ufw { active: true, .. } => Some("ufw"),
        crate::survey::Firewall::Firewalld { active: true, .. } => Some("firewalld"),
        _ => None,
    };
    if let (Some(tool), false) = (tool, need.is_empty()) {
        b.push(
            StepKind::OpenFirewall {
                tool: tool.into(),
                ports: need.clone(),
            },
            scripts::open_firewall(tool, &need),
        );
    }
    b.push(
        StepKind::StartService {
            name: l.service.clone(),
            restart: s.fsip.as_ref().is_some_and(|i| i.active),
        },
        scripts::start_service(l, (web == WebChoice::Own).then_some(443)),
    );
    match web {
        WebChoice::Caddy => {
            let dir = dir_of(&s.caddyfile);
            let file = format!("{dir}/fsip.caddy");
            crate::shell::check_path("caddyfile", &s.caddyfile)?;
            uploads.push(Upload {
                name: "fsip.caddy".into(),
                data: UploadData::Bytes(Zeroizing::new(
                    web::caddy(&c.domain, &backend).into_bytes(),
                )),
            });
            locations.push(file.clone());
            b.push(
                StepKind::WebCaddy {
                    file: file.clone(),
                    caddyfile: s.caddyfile.clone(),
                },
                scripts::caddy(&s.caddyfile, &file, "fsip.caddy"),
            );
        }
        WebChoice::Nginx | WebChoice::Apache => {
            let nginx = web == WebChoice::Nginx;
            let plugin = if nginx { "nginx" } else { "apache" };
            if !s.has("certbot") {
                let pm = s.package_manager().ok_or_else(|| {
                    ProvisionError::Blocked(
                        "certbot is missing and there is no package manager".into(),
                    )
                })?;
                if !c.install_certbot {
                    return Err(invalid(
                        "install_certbot",
                        "HTTPS needs certbot; allow installing it or add HTTPS yourself",
                    ));
                }
                b.push(
                    StepKind::InstallCertbot { pm: pm.into() },
                    scripts::install_certbot(pm, plugin),
                );
            }
            let name = format!("fsip-{}.conf", c.domain);
            let (file, link, unit) = if nginx {
                if s.nginx.sites_enabled || !s.nginx.conf_d {
                    (
                        format!("/etc/nginx/sites-available/{name}"),
                        Some(format!("/etc/nginx/sites-enabled/{name}")),
                        "nginx",
                    )
                } else {
                    (format!("/etc/nginx/conf.d/{name}"), None, "nginx")
                }
            } else if s.has("a2ensite") || s.apache.server_root.contains("apache2") {
                (
                    format!("/etc/apache2/sites-available/{name}"),
                    Some(format!("/etc/apache2/sites-enabled/{name}")),
                    "apache2",
                )
            } else {
                (format!("/etc/httpd/conf.d/{name}"), None, "httpd")
            };
            let body = if nginx {
                web::nginx(&c.domain, &backend)
            } else {
                web::apache(&c.domain, &backend)
            };
            uploads.push(Upload {
                name: "site.conf".into(),
                data: UploadData::Bytes(Zeroizing::new(body.into_bytes())),
            });
            locations.push(file.clone());
            if nginx {
                b.push(
                    StepKind::WebNginx { file: file.clone() },
                    scripts::nginx(&file, link.as_deref(), "site.conf"),
                );
            } else {
                b.push(
                    StepKind::WebApache { file: file.clone() },
                    scripts::apache(&file, link.as_deref(), unit, "site.conf"),
                );
            }
            b.push(
                StepKind::Certificate {
                    domain: c.domain.clone(),
                },
                scripts::certificate(&c.domain, plugin, c.acme_email.trim()),
            );
        }
        WebChoice::Own => {}
    }
    harden(&r, &mut b);
    Ok(Plan {
        purpose: if existed { Purpose::Repair } else { r.purpose },
        web: Some(web),
        domain: c.domain.clone(),
        public_url,
        admin_url,
        backend,
        steps: b.steps,
        locations,
        uploads,
    })
}

fn harden(r: &Request<'_>, b: &mut Builder) {
    let h = r.choices.harden;
    let l = r.layout;
    if h.firewall {
        let ssh = r.survey.sshd.port.unwrap_or(r.login.ssh_port);
        b.push_opt(
            StepKind::HardenFirewall {
                ports: vec![ssh, 80, 443],
            },
            scripts::harden_firewall(ssh),
            true,
        );
    }
    if h.auto_updates {
        b.push_opt(StepKind::AutoUpdates, scripts::auto_updates(l), true);
    }
    if h.no_password_login || h.no_root_login {
        b.push_opt(
            StepKind::HardenSsh {
                password: h.no_password_login,
                root: h.no_root_login,
                file: l.sshd_dropin.clone(),
            },
            scripts::harden_ssh(l, &r.login.user, h.no_password_login, h.no_root_login),
            true,
        );
    }
}

fn existing_url(s: &Survey) -> (String, String) {
    let url = s
        .fsip
        .as_ref()
        .map(|i| i.public_url.clone())
        .unwrap_or_default();
    let domain = url
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split(['/', ':'])
        .next()
        .unwrap_or_default()
        .to_owned();
    (url, domain)
}

fn update(r: Request<'_>) -> Result<Plan> {
    let s = r.survey;
    let l = r.layout;
    let art = r.artifact.ok_or_else(|| ProvisionError::NoArtifact {
        arch: s.arch.clone(),
    })?;
    if !s.fsip.as_ref().is_some_and(|i| i.program && i.config) {
        return Err(ProvisionError::Blocked(
            "FSIP is not installed on this server".into(),
        ));
    }
    let (public_url, domain) = existing_url(s);
    let mut b = Builder { steps: Vec::new() };
    b.push(
        StepKind::InstallProgram {
            path: l.bin.clone(),
            version: art.version.clone(),
            sha256: art.sha256.clone(),
        },
        scripts::install_program(l, &art.sha256),
    );
    // Add new keys to the configuration (with backup, rollback on error). The server
    // adds to the database itself on start (CREATE … IF NOT EXISTS, lossless).
    b.push(
        StepKind::UpgradeConfig {
            path: l.config.clone(),
        },
        scripts::upgrade_config(l),
    );
    b.push(
        StepKind::ServiceUnit {
            path: l.unit.clone(),
        },
        scripts::service_unit(l),
    );
    let own_tls = web_choice(s) == Some(WebChoice::Own);
    b.push(
        StepKind::StartService {
            name: l.service.clone(),
            restart: true,
        },
        scripts::start_service(l, own_tls.then_some(443)),
    );
    Ok(Plan {
        purpose: Purpose::Update,
        web: web_choice(s),
        admin_url: format!("{public_url}{}", l.admin_path),
        domain,
        public_url,
        backend: s
            .fsip
            .as_ref()
            .map(|i| i.listen.clone())
            .unwrap_or_default(),
        steps: b.steps,
        locations: vec![l.bin.clone()],
        uploads: vec![Upload {
            name: "fsip-serverd".into(),
            data: UploadData::File(art.path.clone()),
        }],
    })
}

fn remove(r: Request<'_>) -> Result<Plan> {
    let s = r.survey;
    let l = r.layout;
    if s.fsip.is_none() {
        return Err(ProvisionError::Blocked(
            "FSIP is not installed on this server".into(),
        ));
    }
    let (public_url, domain) = existing_url(s);
    let mut b = Builder { steps: Vec::new() };
    let web = web_choice(s);
    match web {
        Some(WebChoice::Caddy) if !s.caddyfile.is_empty() => {
            let file = format!("{}/fsip.caddy", dir_of(&s.caddyfile));
            b.push(
                StepKind::RemoveWeb {
                    server: "Caddy".into(),
                    files: vec![file.clone()],
                },
                scripts::remove_web("caddy", &[file], Some(&s.caddyfile)),
            );
        }
        Some(WebChoice::Nginx) if !domain.is_empty() => {
            let name = format!("fsip-{domain}.conf");
            let files = vec![
                format!("/etc/nginx/sites-enabled/{name}"),
                format!("/etc/nginx/sites-available/{name}"),
                format!("/etc/nginx/conf.d/{name}"),
            ];
            b.push(
                StepKind::RemoveWeb {
                    server: "nginx".into(),
                    files: files.clone(),
                },
                scripts::remove_web("nginx", &files, None),
            );
        }
        Some(WebChoice::Apache) if !domain.is_empty() => {
            let name = format!("fsip-{domain}.conf");
            let debian = s.has("a2ensite") || s.apache.server_root.contains("apache2");
            let files = if debian {
                vec![
                    format!("/etc/apache2/sites-enabled/{name}"),
                    format!("/etc/apache2/sites-available/{name}"),
                ]
            } else {
                vec![format!("/etc/httpd/conf.d/{name}")]
            };
            b.push(
                StepKind::RemoveWeb {
                    server: "Apache".into(),
                    files: files.clone(),
                },
                scripts::remove_web(if debian { "apache2" } else { "httpd" }, &files, None),
            );
        }
        _ => {}
    }
    b.push(
        StepKind::StopService {
            name: l.service.clone(),
        },
        scripts::stop_service(l),
    );
    let mut paths = vec![l.unit.clone(), l.bin.clone(), l.etc.clone()];
    b.push(
        StepKind::RemoveFiles {
            paths: paths.clone(),
        },
        scripts::move_aside(&paths),
    );
    if !r.choices.keep_data {
        b.push(
            StepKind::RemoveData {
                path: l.data.clone(),
            },
            scripts::move_aside(std::slice::from_ref(&l.data)),
        );
        paths.push(l.data.clone());
        b.push(
            StepKind::RemoveUser {
                user: l.user.clone(),
            },
            scripts::remove_user(l),
        );
    }
    b.push(StepKind::CleanUp, scripts::clean_up(&paths));
    Ok(Plan {
        purpose: Purpose::Remove,
        web,
        admin_url: format!("{public_url}{}", l.admin_path),
        domain,
        public_url,
        backend: String::new(),
        steps: b.steps,
        locations: Vec::new(),
        uploads: Vec::new(),
    })
}

/// Name of the session folder on the server (under `/tmp`, only for the user).
pub fn session_dir_template() -> &'static str {
    "/tmp/fsip-setup.XXXXXXXX"
}

impl Plan {
    /// Does the plan contain a step of this kind?
    pub fn has(&self, f: impl Fn(&StepKind) -> bool) -> bool {
        self.steps.iter().any(|s| f(&s.kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::survey::tests::UBUNTU_CADDY;
    use crate::survey::{Installed, Listener, parse};

    fn art() -> Artifact {
        Artifact {
            arch: "x86_64".into(),
            libc: "musl".into(),
            glibc_min: None,
            version: "0.1.0".into(),
            sha256: "ab".repeat(32),
            file: "fsip-serverd".into(),
            size: 10,
            path: "/tmp/fsip-serverd".into(),
        }
    }

    fn admin() -> AdminKey {
        AdminKey {
            public_b64: "AAAA".into(),
            key_id: "k1".into(),
            name: "FSIP Studio (laptop)".into(),
        }
    }

    fn login(key: bool) -> LoginInfo {
        LoginInfo {
            user: "root".into(),
            key_login: key,
            ssh_port: 22,
        }
    }

    fn kinds(p: &Plan) -> Vec<String> {
        p.steps
            .iter()
            .map(|s| {
                serde_json::to_value(&s.kind).unwrap()["kind"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    }

    fn req<'a>(
        purpose: Purpose,
        c: &'a Choices,
        s: &'a Survey,
        l: &'a Layout,
        a: &'a Artifact,
        k: &'a AdminKey,
        li: &'a LoginInfo,
    ) -> Request<'a> {
        Request {
            purpose,
            choices: c,
            survey: s,
            layout: l,
            artifact: Some(a),
            admin: Some(k),
            login: li,
            entitlements_key: None,
        }
    }

    #[test]
    fn plan_for_caddy() {
        let s = parse(UBUNTU_CADDY, "root").unwrap();
        let c = Choices {
            domain: "store.example.de".into(),
            ..Choices::default()
        };
        let (l, a, k, li) = (Layout::standard(), art(), admin(), login(true));
        let p = build(req(Purpose::Install, &c, &s, &l, &a, &k, &li)).unwrap();
        assert_eq!(
            kinds(&p),
            vec![
                "create_user",
                "create_dirs",
                "install_program",
                "write_config",
                "service_unit",
                "register_admin",
                "start_service",
                "web_caddy"
            ]
        );
        assert_eq!(p.web, Some(WebChoice::Caddy));
        assert_eq!(p.backend, "127.0.0.1:8480");
        assert_eq!(p.admin_url, "https://store.example.de/fsip-admin");
        assert!(p.steps.iter().enumerate().all(|(i, s)| s.n == i + 1));
        let cfg = &p.steps[3].script;
        for a in [
            "'--tls' 'proxy'",
            "'--bind' '127.0.0.1'",
            "'--trusted-proxy' '127.0.0.1'",
            "'--admin-path' '/fsip-admin'",
            "'--port' '8480'",
        ] {
            assert!(cfg.contains(a), "{a} missing:\n{cfg}");
        }
        assert!(p.steps[7].script.contains("caddy validate"));
        assert!(p.uploads.iter().any(|u| u.name == "fsip.caddy"));
        // The firewall already allows 80/443: no step for it.
        assert!(!p.has(|k| matches!(k, StepKind::OpenFirewall { .. })));
        // None of this goes to the UI as a script.
        let json = serde_json::to_string(&p).unwrap();
        assert!(!json.contains("caddy validate"));
        assert!(json.contains("\"kind\":\"web_caddy\""));
    }

    #[test]
    fn plan_without_web_server_with_firewall_and_hardening() {
        let mut s = parse(UBUNTU_CADDY, "anna").unwrap();
        s.listeners.retain(|x| x.port != 80 && x.port != 443);
        s.services.insert("caddy".into(), "inactive".into());
        s.firewall = crate::survey::Firewall::Ufw {
            active: true,
            allowed: vec!["OpenSSH".into()],
        };
        let c = Choices {
            domain: "store.example.de".into(),
            acme_email: "ops@example.de".into(),
            harden: Hardening {
                firewall: true,
                auto_updates: true,
                no_password_login: true,
                no_root_login: true,
            },
            ..Choices::default()
        };
        let li = LoginInfo {
            user: "anna".into(),
            key_login: true,
            ssh_port: 22,
        };
        let (l, a, k) = (Layout::standard(), art(), admin());
        let p = build(req(Purpose::Install, &c, &s, &l, &a, &k, &li)).unwrap();
        let ks = kinds(&p);
        assert!(ks.contains(&"open_firewall".to_owned()));
        assert!(!ks.contains(&"web_caddy".to_owned()));
        let fw = ks.iter().position(|k| k == "open_firewall").unwrap();
        let start = ks.iter().position(|k| k == "start_service").unwrap();
        assert!(fw < start, "firewall before the start (ACME)");
        assert_eq!(
            &ks[ks.len() - 3..],
            ["harden_firewall", "auto_updates", "harden_ssh"]
        );
        assert!(p.steps.iter().filter(|s| s.optional).count() == 3);
        let cfg = &p
            .steps
            .iter()
            .find(|s| matches!(s.kind, StepKind::WriteConfig { .. }))
            .unwrap()
            .script;
        assert!(
            cfg.contains("'--tls' 'acme'")
                && cfg.contains("'--port' '443'")
                && cfg.contains("'ops@example.de'")
        );
    }

    #[test]
    fn hardening_only_when_safe() {
        let s = parse(UBUNTU_CADDY, "root").unwrap();
        let (l, a, k) = (Layout::standard(), art(), admin());
        let mut c = Choices {
            domain: "store.example.de".into(),
            ..Choices::default()
        };
        c.harden.no_password_login = true;
        let li = login(false);
        assert!(matches!(
            build(req(Purpose::Install, &c, &s, &l, &a, &k, &li)),
            Err(ProvisionError::Invalid {
                field: "no_password_login",
                ..
            })
        ));
        let mut c = Choices {
            domain: "store.example.de".into(),
            ..Choices::default()
        };
        c.harden.no_root_login = true;
        let mut s2 = s.clone();
        s2.sudo_users.clear();
        let li = login(true);
        assert!(build(req(Purpose::Install, &c, &s2, &l, &a, &k, &li)).is_err());
        // With "anna" in sudo it works.
        assert!(build(req(Purpose::Install, &c, &s, &l, &a, &k, &li)).is_ok());
        let bad = Choices {
            domain: "not a domain".into(),
            ..Choices::default()
        };
        assert!(build(req(Purpose::Install, &bad, &s, &l, &a, &k, &li)).is_err());
    }

    #[test]
    fn nginx_with_certbot_install() {
        let mut s = parse(UBUNTU_CADDY, "root").unwrap();
        s.listeners.retain(|x| x.port != 80 && x.port != 443);
        s.services.insert("caddy".into(), "inactive".into());
        s.listeners.push(Listener {
            ip: "0.0.0.0".into(),
            port: 80,
            processes: vec!["nginx".into()],
        });
        s.nginx.sites_enabled = true;
        let (l, a, k, li) = (Layout::standard(), art(), admin(), login(true));
        let c = Choices {
            domain: "store.example.de".into(),
            ..Choices::default()
        };
        assert!(matches!(
            build(req(Purpose::Install, &c, &s, &l, &a, &k, &li)),
            Err(ProvisionError::Invalid {
                field: "install_certbot",
                ..
            })
        ));
        let c = Choices {
            domain: "store.example.de".into(),
            install_certbot: true,
            ..Choices::default()
        };
        let p = build(req(Purpose::Install, &c, &s, &l, &a, &k, &li)).unwrap();
        let ks = kinds(&p);
        assert!(ks.ends_with(&[
            "install_certbot".to_owned(),
            "web_nginx".to_owned(),
            "certificate".to_owned()
        ]));
        assert!(
            p.locations
                .contains(&"/etc/nginx/sites-available/fsip-store.example.de.conf".to_owned())
        );
    }

    #[test]
    fn update_and_remove() {
        let mut s = parse(UBUNTU_CADDY, "root").unwrap();
        let (l, a, k, li) = (Layout::standard(), art(), admin(), login(true));
        let c = Choices::default();
        assert!(build(req(Purpose::Update, &c, &s, &l, &a, &k, &li)).is_err());
        s.fsip = Some(Installed {
            program: true,
            version: "fsip-serverd 0.0.9".into(),
            config: true,
            public_url: "https://store.example.de".into(),
            listen: "127.0.0.1:8481".into(),
            active: true,
        });
        assert_eq!(backend_port(&s), 8481);
        let u = build(req(Purpose::Update, &c, &s, &l, &a, &k, &li)).unwrap();
        assert_eq!(
            kinds(&u),
            vec![
                "install_program",
                "upgrade_config",
                "service_unit",
                "start_service"
            ]
        );
        // Add only after the program (the new program knows the new keys), with
        // a backup and without `--force`.
        let script = &u.steps[1].script;
        assert!(
            script.contains("config-upgrade --check")
                && script.contains("backup")
                && !script.contains("--force")
        );
        assert_eq!(u.domain, "store.example.de");
        let r = build(req(Purpose::Remove, &c, &s, &l, &a, &k, &li)).unwrap();
        assert_eq!(
            kinds(&r),
            vec![
                "remove_web",
                "stop_service",
                "remove_files",
                "remove_data",
                "remove_user",
                "clean_up"
            ]
        );
        let keep = Choices {
            keep_data: true,
            ..Choices::default()
        };
        let r = build(req(Purpose::Remove, &keep, &s, &l, &a, &k, &li)).unwrap();
        assert_eq!(
            kinds(&r),
            vec!["remove_web", "stop_service", "remove_files", "clean_up"]
        );
        // Repair keeps the configuration.
        let c = Choices {
            domain: "store.example.de".into(),
            ..Choices::default()
        };
        let p = build(req(Purpose::Repair, &c, &s, &l, &a, &k, &li)).unwrap();
        assert_eq!(p.purpose, Purpose::Repair);
        assert!(p.has(|k| matches!(k, StepKind::WriteConfig { keep: true, .. })));
        assert!(
            p.steps
                .iter()
                .any(|s| s.script.contains("undo admin_remove"))
        );
    }
}
