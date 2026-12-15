//! Assessment of the survey: what prevents the setup (blocker), what needs
//! attention (warning), what is good to know (info), and which path to HTTPS
//! fits ([`WebChoice`]).
//!
//! Every message has a stable code; the UI shows "what is wrong" and
//! "what to do" for it (`setup.issue.<code>` and `.fix`).

use std::collections::BTreeMap;

use serde::Serialize;

use crate::artifact::{Artifact, normalize_arch, pick, version_at_least};
use crate::plan::layout::Layout;
use crate::survey::{Survey, WebKind, ss};

/// Severity of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Prevents the setup.
    Blocker,
    /// Important, but prevents nothing.
    Warning,
    /// Zur Information.
    Info,
}

/// A message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    /// Stable code.
    pub code: &'static str,
    /// Severity.
    pub severity: Severity,
    /// Values for the text.
    pub params: BTreeMap<String, String>,
}

impl Issue {
    fn new(code: &'static str, severity: Severity) -> Self {
        Self {
            code,
            severity,
            params: BTreeMap::new(),
        }
    }

    fn with(mut self, k: &str, v: impl Into<String>) -> Self {
        self.params.insert(k.to_owned(), v.into());
        self
    }
}

/// All codes (for checking the texts).
pub const CODES: [&str; 20] = [
    "not_linux",
    "unsupported_arch",
    "no_program",
    "glibc_too_old",
    "no_systemd",
    "missing_tool",
    "low_disk",
    "disk_tight",
    "low_memory",
    "port_busy",
    "traefik",
    "docker_proxy",
    "several_web",
    "selinux",
    "installed",
    "other_domain",
    "firewall_opens",
    "firewall_unmanaged",
    "needs_certbot",
    "own_tls",
];

/// How the FSIP domain gets HTTPS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WebChoice {
    /// Own site block in the existing Caddy.
    Caddy,
    /// Own server block in the existing nginx (HTTPS via certbot).
    Nginx,
    /// Own VirtualHost in the existing Apache (HTTPS via certbot).
    Apache,
    /// No web server: fsip-serverd itself on 443 with Let's Encrypt, redirect on 80.
    Own,
}

/// Picks the path based on the program on port 443 (otherwise 80).
pub fn web_choice(s: &Survey) -> Option<WebChoice> {
    for port in [443u16, 80] {
        let owners = ss::owners(&s.listeners, port);
        for o in &owners {
            match o.as_str() {
                "caddy" => return Some(WebChoice::Caddy),
                "nginx" => return Some(WebChoice::Nginx),
                "apache2" | "httpd" => return Some(WebChoice::Apache),
                "fsip-serverd" => return Some(WebChoice::Own),
                _ => {}
            }
        }
        if !owners.is_empty() {
            return None;
        }
    }
    // Ports free: a running web server without sites is used anyway.
    if s.active("caddy") {
        Some(WebChoice::Caddy)
    } else if s.active("nginx") {
        Some(WebChoice::Nginx)
    } else if s.active("apache2") || s.active("httpd") {
        Some(WebChoice::Apache)
    } else {
        Some(WebChoice::Own)
    }
}

/// Assesses the survey. `artifacts`: bundled programs.
pub fn assess(s: &Survey, artifacts: &[Artifact], layout: &Layout, update: bool) -> Vec<Issue> {
    use Severity::{Blocker, Info, Warning};
    let mut v = Vec::new();
    if s.kernel_name != "Linux" {
        v.push(Issue::new("not_linux", Blocker).with("system", s.kernel_name.clone()));
        return v;
    }
    match normalize_arch(&s.arch) {
        None => v.push(Issue::new("unsupported_arch", Blocker).with("arch", s.arch.clone())),
        Some(arch) => match pick(artifacts, arch) {
            None => v.push(Issue::new("no_program", Blocker).with("arch", arch)),
            Some(a) => {
                if let (Some(need), "gnu") = (&a.glibc_min, a.libc.as_str()) {
                    match &s.glibc {
                        Some(have) if version_at_least(have, need) => {}
                        Some(have) => v.push(
                            Issue::new("glibc_too_old", Blocker)
                                .with("have", have.clone())
                                .with("need", need.clone()),
                        ),
                        None => v.push(
                            Issue::new("glibc_too_old", Blocker)
                                .with("have", "none")
                                .with("need", need.clone()),
                        ),
                    }
                }
            }
        },
    }
    if !s.systemd {
        v.push(Issue::new("no_systemd", Blocker));
    }
    for tool in ["systemctl", "runuser", "useradd", "sha256sum", "install"] {
        if !s.has(tool) {
            v.push(Issue::new("missing_tool", Blocker).with("tool", tool));
        }
    }
    for path in [&layout.bin, &layout.data] {
        if let Some(kb) = s.free_kb(path) {
            let mb = kb / 1024;
            if mb < 200 {
                v.push(
                    Issue::new("low_disk", Blocker)
                        .with("free_mb", mb.to_string())
                        .with("path", path.clone()),
                );
            } else if mb < 1024 {
                v.push(
                    Issue::new("disk_tight", Warning)
                        .with("free_mb", mb.to_string())
                        .with("path", path.clone()),
                );
            }
        }
    }
    if s.memory.available_kb > 0 && s.memory.available_kb < 150 * 1024 {
        v.push(
            Issue::new("low_memory", Warning)
                .with("free_mb", (s.memory.available_kb / 1024).to_string()),
        );
    }
    if !update {
        web_issues(s, &mut v);
    }
    if let Some(mode) = s.selinux.as_deref().filter(|m| *m == "Enforcing") {
        v.push(Issue::new("selinux", Warning).with("mode", mode));
    }
    if let Some(i) = &s.fsip {
        v.push(
            Issue::new("installed", Info)
                .with("version", i.version.clone())
                .with("url", i.public_url.clone()),
        );
    }
    v.sort_by_key(|i| i.severity);
    v
}

fn web_issues(s: &Survey, v: &mut Vec<Issue>) {
    use Severity::{Blocker, Info, Warning};
    for port in [443u16, 80] {
        let owners = ss::owners(&s.listeners, port);
        let fsip_owned = owners.iter().all(|o| o == "fsip-serverd");
        if owners.is_empty() || fsip_owned {
            continue;
        }
        let known: Vec<WebKind> = owners
            .iter()
            .filter_map(|o| match o.as_str() {
                "caddy" => Some(WebKind::Caddy),
                "nginx" => Some(WebKind::Nginx),
                "apache2" | "httpd" => Some(WebKind::Apache),
                "traefik" => Some(WebKind::Traefik),
                "docker-proxy" | "dockerd" | "rootlesskit" => Some(WebKind::Docker),
                _ => None,
            })
            .collect();
        if known.contains(&WebKind::Traefik) {
            push_once(
                v,
                Issue::new("traefik", Blocker).with("port", port.to_string()),
            );
        } else if known.contains(&WebKind::Docker) {
            push_once(
                v,
                Issue::new("docker_proxy", Blocker).with("port", port.to_string()),
            );
        } else if known.is_empty() {
            push_once(
                v,
                Issue::new("port_busy", Blocker)
                    .with("port", port.to_string())
                    .with("process", owners.join(", ")),
            );
        }
    }
    let running: Vec<&str> = s
        .web
        .iter()
        .filter(|w| matches!(w.kind, WebKind::Caddy | WebKind::Nginx | WebKind::Apache))
        .map(|w| w.kind.label())
        .collect();
    if running.len() > 1 {
        v.push(Issue::new("several_web", Warning).with("names", running.join(", ")));
    }
    match web_choice(s) {
        Some(WebChoice::Nginx | WebChoice::Apache) if !s.has("certbot") => {
            let issue = Issue::new("needs_certbot", Info);
            v.push(match s.package_manager() {
                Some(pm) => issue.with("pm", pm),
                None => Issue {
                    severity: Blocker,
                    ..issue
                },
            });
        }
        Some(WebChoice::Own) => v.push(Issue::new("own_tls", Info)),
        _ => {}
    }
    if let crate::survey::Firewall::Nftables { .. } = s.firewall {
        if !s.firewall.allows(443) || !s.firewall.allows(80) {
            v.push(Issue::new("firewall_unmanaged", Warning));
        }
    } else if s.firewall.active() && (!s.firewall.allows(443) || !s.firewall.allows(80)) {
        v.push(Issue::new("firewall_opens", Info));
    }
}

fn push_once(v: &mut Vec<Issue>, i: Issue) {
    if !v.iter().any(|x| x.code == i.code) {
        v.push(i);
    }
}

/// Is there a message that prevents the setup?
pub fn blocked(issues: &[Issue]) -> bool {
    issues.iter().any(|i| i.severity == Severity::Blocker)
}

/// Summary of the web servers for display ("Caddy serves 3 sites").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebSummary {
    /// Name.
    pub name: String,
    /// Domains.
    pub sites: Vec<String>,
}

/// Web servers with their domains.
pub fn web_summary(s: &Survey) -> Vec<WebSummary> {
    s.web
        .iter()
        .map(|w| WebSummary {
            name: w.kind.label().to_owned(),
            sites: w.sites.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::survey::tests::UBUNTU_CADDY;
    use crate::survey::{Listener, parse};

    fn arts() -> Vec<Artifact> {
        vec![Artifact {
            arch: "x86_64".into(),
            libc: "gnu".into(),
            glibc_min: Some("2.34".into()),
            version: "0.1.0".into(),
            sha256: "00".into(),
            file: "f".into(),
            size: 1,
            path: "f".into(),
        }]
    }

    #[test]
    fn caddy_server_is_ready() {
        let s = parse(UBUNTU_CADDY, "root").unwrap();
        let i = assess(&s, &arts(), &Layout::standard(), false);
        assert!(!blocked(&i), "{i:?}");
        assert_eq!(web_choice(&s), Some(WebChoice::Caddy));
        assert_eq!(web_summary(&s)[0].sites.len(), 3);
    }

    #[test]
    fn blocker() {
        let mut s = parse(UBUNTU_CADDY, "root").unwrap();
        s.glibc = Some("2.31".into());
        s.systemd = false;
        s.disks[0].avail_kb = 100 * 1024;
        s.listeners.push(Listener {
            ip: "0.0.0.0".into(),
            port: 443,
            processes: vec!["java".into()],
        });
        s.listeners
            .retain(|l| !(l.port == 443 && l.processes == vec!["caddy".to_owned()]));
        let i = assess(&s, &arts(), &Layout::standard(), false);
        let codes: Vec<&str> = i.iter().map(|x| x.code).collect();
        for c in ["glibc_too_old", "no_systemd", "low_disk", "port_busy"] {
            assert!(codes.contains(&c), "{c} missing in {codes:?}");
        }
        assert!(blocked(&i));
        let p = i.iter().find(|x| x.code == "port_busy").unwrap();
        assert_eq!(p.params["process"], "java");
        s.arch = "riscv64".into();
        assert_eq!(
            assess(&s, &arts(), &Layout::standard(), false)[0].code,
            "unsupported_arch"
        );
        s.arch = "aarch64".into();
        assert!(
            assess(&s, &arts(), &Layout::standard(), false)
                .iter()
                .any(|x| x.code == "no_program")
        );
    }

    #[test]
    fn without_web_server_and_with_nginx_without_certbot() {
        let mut s = parse(UBUNTU_CADDY, "root").unwrap();
        s.listeners.retain(|l| l.port != 80 && l.port != 443);
        s.services.insert("caddy".into(), "inactive".into());
        assert_eq!(web_choice(&s), Some(WebChoice::Own));
        s.listeners.push(Listener {
            ip: "0.0.0.0".into(),
            port: 80,
            processes: vec!["nginx".into()],
        });
        assert_eq!(web_choice(&s), Some(WebChoice::Nginx));
        let i = assess(&s, &arts(), &Layout::standard(), false);
        let c = i.iter().find(|x| x.code == "needs_certbot").unwrap();
        assert_eq!(c.severity, Severity::Info);
        s.listeners.push(Listener {
            ip: "0.0.0.0".into(),
            port: 443,
            processes: vec!["docker-proxy".into()],
        });
        assert!(
            assess(&s, &arts(), &Layout::standard(), false)
                .iter()
                .any(|x| x.code == "docker_proxy")
        );
    }
}
