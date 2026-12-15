//! Survey of the server, **read-only**. A script ([`SCRIPT`]) prints the output of
//! simple commands in sections (`@@name`); the parsers here turn it into
//! a [`Survey`]: system, architecture, space, systemd, ports in use, web servers
//! with their domains, firewall, SELinux, an already installed FSIP.

pub mod apache;
pub mod caddy;
pub mod firewall;
pub mod nginx;
pub mod os_release;
pub mod ss;

use std::collections::BTreeMap;
use std::net::IpAddr;

use serde::Serialize;

use crate::error::{ProvisionError, Result};
use crate::plan::layout::Layout;
use crate::remote::{Privilege, Remote, as_root};
use crate::shell::quote;
pub use firewall::Firewall;
pub use os_release::OsRelease;
pub use ss::Listener;

/// The survey script (read-only commands).
pub const SCRIPT: &str = include_str!("script.sh");

/// Kind of web server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WebKind {
    /// Caddy.
    Caddy,
    /// nginx.
    Nginx,
    /// Apache (`apache2` or `httpd`).
    Apache,
    /// Traefik.
    Traefik,
    /// A Docker container holds the ports (`docker-proxy`).
    Docker,
}

impl WebKind {
    /// Name as in the UI.
    pub fn label(self) -> &'static str {
        match self {
            Self::Caddy => "Caddy",
            Self::Nginx => "nginx",
            Self::Apache => "Apache",
            Self::Traefik => "Traefik",
            Self::Docker => "Docker",
        }
    }

    fn from_process(p: &str) -> Option<Self> {
        match p {
            "caddy" => Some(Self::Caddy),
            "nginx" => Some(Self::Nginx),
            "apache2" | "httpd" => Some(Self::Apache),
            "traefik" => Some(Self::Traefik),
            "docker-proxy" | "dockerd" | "rootlesskit" => Some(Self::Docker),
            _ => None,
        }
    }
}

/// A running web server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebServer {
    /// Kind.
    pub kind: WebKind,
    /// Service active (systemd).
    pub active: bool,
    /// Ports 80/443 it holds.
    pub ports: Vec<u16>,
    /// Domains it serves.
    pub sites: Vec<String>,
    /// Main configuration (Caddyfile, nginx.conf, ServerRoot).
    pub config: String,
}

/// Memory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Memory {
    /// Total (KiB).
    pub total_kb: u64,
    /// Available (KiB).
    pub available_kb: u64,
}

/// Free space of a file system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Disk {
    /// Mount point.
    pub mount: String,
    /// Free (KiB).
    pub avail_kb: u64,
}

/// An already installed FSIP.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Installed {
    /// Program present.
    pub program: bool,
    /// Version (`fsip-serverd 0.1.0`).
    pub version: String,
    /// Configuration present.
    pub config: bool,
    /// `public_url` from the configuration.
    pub public_url: String,
    /// `listen` from the configuration.
    pub listen: String,
    /// Service active.
    pub active: bool,
}

/// SSH settings (`sshd -T`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Sshd {
    /// Port.
    pub port: Option<u16>,
    /// Password authentication allowed.
    pub password_auth: Option<bool>,
    /// `PermitRootLogin`.
    pub root_login: String,
    /// `sshd_config` includes `sshd_config.d/*.conf`.
    pub include_dir: bool,
}

/// Result of the survey.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Survey {
    /// Operating system.
    pub os: OsRelease,
    /// `uname -s` (Linux).
    pub kernel_name: String,
    /// Kernel-Version.
    pub kernel: String,
    /// Architecture (`x86_64`, `aarch64` …).
    pub arch: String,
    /// Host name.
    pub hostname: String,
    /// glibc version (`2.39`), if present.
    pub glibc: Option<String>,
    /// systemd is running.
    pub systemd: bool,
    /// Memory.
    pub memory: Memory,
    /// Free space.
    pub disks: Vec<Disk>,
    /// Public addresses of the network interfaces.
    pub addresses: Vec<IpAddr>,
    /// Listening ports.
    pub listeners: Vec<Listener>,
    /// State of services (`systemctl is-active`).
    pub services: BTreeMap<String, String>,
    /// Available commands and their path.
    pub commands: BTreeMap<String, String>,
    /// Web servers.
    pub web: Vec<WebServer>,
    /// Path of the Caddyfile (if Caddy is present).
    pub caddyfile: String,
    /// Caddyfile already has an `import` for FSIP.
    #[serde(skip)]
    pub caddy: caddy::Caddyfile,
    /// nginx layout.
    #[serde(skip)]
    pub nginx: nginx::Nginx,
    /// Apache layout.
    #[serde(skip)]
    pub apache: apache::Apache,
    /// Firewall.
    pub firewall: Firewall,
    /// SELinux (`Enforcing`, `Permissive`, `Disabled`).
    pub selinux: Option<String>,
    /// Existing FSIP.
    pub fsip: Option<Installed>,
    /// Members of the sudo/wheel/admin groups.
    pub sudo_users: Vec<String>,
    /// SSH-Server.
    pub sshd: Sshd,
    /// Number of keys in the logged-in user's `authorized_keys`.
    pub authorized_keys: usize,
    /// unattended-upgrades installed.
    pub auto_updates_installed: bool,
    /// Automatic updates enabled.
    pub auto_updates_enabled: bool,
    /// Logged-in user.
    pub login_user: String,
}

impl Survey {
    /// Command available?
    pub fn has(&self, cmd: &str) -> bool {
        self.commands.contains_key(cmd)
    }

    /// Service active?
    pub fn active(&self, unit: &str) -> bool {
        self.services.get(unit).is_some_and(|s| s == "active")
    }

    /// Web server of the kind.
    pub fn web(&self, kind: WebKind) -> Option<&WebServer> {
        self.web.iter().find(|w| w.kind == kind)
    }

    /// Package manager.
    pub fn package_manager(&self) -> Option<&'static str> {
        if self.has("apt-get") {
            Some("apt")
        } else if self.has("dnf") {
            Some("dnf")
        } else if self.has("yum") {
            Some("yum")
        } else {
            None
        }
    }

    /// Free space (KiB) of the file system `path` is on (longest prefix).
    pub fn free_kb(&self, path: &str) -> Option<u64> {
        self.disks
            .iter()
            .filter(|d| path.starts_with(&d.mount))
            .max_by_key(|d| d.mount.len())
            .map(|d| d.avail_kb)
    }
}

/// Splits the output into sections.
pub fn sections(text: &str) -> BTreeMap<String, String> {
    let mut m: BTreeMap<String, String> = BTreeMap::new();
    let mut cur: Option<String> = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("@@") {
            cur = Some(name.trim().to_owned());
            m.entry(name.trim().to_owned()).or_default();
            continue;
        }
        if let Some(c) = &cur {
            let e = m.entry(c.clone()).or_default();
            e.push_str(line);
            e.push('\n');
        }
    }
    m
}

fn kv_pairs(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect()
}

fn mem(text: &str) -> Memory {
    let mut m = Memory::default();
    for l in text.lines() {
        let n = l
            .split_whitespace()
            .nth(1)
            .and_then(|x| x.parse().ok())
            .unwrap_or(0);
        if l.starts_with("MemTotal:") {
            m.total_kb = n;
        } else if l.starts_with("MemAvailable:") {
            m.available_kb = n;
        }
    }
    m
}

fn disks(text: &str) -> Vec<Disk> {
    let mut v: Vec<Disk> = Vec::new();
    for l in text.lines().skip(1) {
        let c: Vec<&str> = l.split_whitespace().collect();
        if c.len() >= 6 {
            if let Ok(avail) = c[3].parse() {
                let mount = c[5].to_owned();
                if !v.iter().any(|d| d.mount == mount) {
                    v.push(Disk {
                        mount,
                        avail_kb: avail,
                    });
                }
            }
        }
    }
    v
}

fn addresses(text: &str) -> Vec<IpAddr> {
    // `2: eth0    inet 203.0.113.7/24 brd … scope global eth0`
    let mut v = Vec::new();
    for l in text.lines() {
        let mut it = l.split_whitespace();
        while let Some(w) = it.next() {
            if w == "inet" || w == "inet6" {
                if let Some(a) = it.next().and_then(|a| a.split('/').next()) {
                    if let Ok(ip) = a.parse::<IpAddr>() {
                        if !v.contains(&ip) {
                            v.push(ip);
                        }
                    }
                }
            }
        }
    }
    v
}

fn sshd(text: &str, include: &str) -> Sshd {
    let kv = kv_pairs(text);
    Sshd {
        port: kv.get("port").and_then(|p| p.parse().ok()),
        password_auth: kv.get("passwordauthentication").map(|v| v == "yes"),
        root_login: kv.get("permitrootlogin").cloned().unwrap_or_default(),
        include_dir: include.lines().any(|l| l.contains("sshd_config.d")),
    }
}

fn sudo_users(text: &str) -> Vec<String> {
    // `sudo:x:27:anna,ben`
    let mut v: Vec<String> = Vec::new();
    for l in text.lines() {
        if let Some(members) = l.rsplit(':').next() {
            for m in members.split(',').map(str::trim).filter(|m| !m.is_empty()) {
                if !v.iter().any(|x| x == m) {
                    v.push(m.to_owned());
                }
            }
        }
    }
    v
}

fn installed(text: &str) -> Option<Installed> {
    let mut i = Installed::default();
    for l in text.lines() {
        if let Some(v) = l.strip_prefix("version ") {
            i.version = v.trim().to_owned();
        } else if l.starts_with("bin ") {
            i.program = true;
        } else if l.starts_with("config ") {
            i.config = true;
        } else if let Some(v) = l.strip_prefix("active ") {
            i.active = v.trim() == "active";
        } else if let Some((k, v)) = l.split_once('=') {
            let v = v.trim().trim_matches('"').to_owned();
            match k.trim() {
                "public_url" => i.public_url = v,
                "listen" => i.listen = v,
                _ => {}
            }
        }
    }
    (i.program || i.config || i.active).then_some(i)
}

/// Caddyfile with the included files (`#file <path>` separates them).
fn caddy_files(main: &str, imports: &str) -> (String, caddy::Caddyfile) {
    let mut c = caddy::Caddyfile::default();
    let mut path = String::new();
    let mut body = String::new();
    for l in main.lines() {
        if let Some(p) = l.strip_prefix("#path ") {
            path = p.trim().to_owned();
        } else {
            body.push_str(l);
            body.push('\n');
        }
    }
    caddy::parse(&body, &path, &mut c);
    let main_imports = c.imports.clone();
    let mut file = String::new();
    let mut buf = String::new();
    let flush = |file: &str, buf: &mut String, c: &mut caddy::Caddyfile| {
        if !file.is_empty() {
            caddy::parse(buf, file, c);
        }
        buf.clear();
    };
    for l in imports.lines() {
        if let Some(f) = l.strip_prefix("#file ") {
            flush(&file, &mut buf, &mut c);
            file = f.trim().to_owned();
        } else {
            buf.push_str(l);
            buf.push('\n');
        }
    }
    flush(&file, &mut buf, &mut c);
    // Only the `import` lines of the main file count for "already included".
    c.imports = main_imports;
    (path, c)
}

/// Builds the [`Survey`] from the script output.
pub fn parse(output: &str, login_user: &str) -> Result<Survey> {
    let s = sections(output);
    if !s.contains_key("end") {
        return Err(ProvisionError::Survey(
            "the survey script did not finish".into(),
        ));
    }
    let get = |k: &str| s.get(k).map(String::as_str).unwrap_or_default();
    let mut uname = get("uname").lines();
    let mut v = Survey {
        os: os_release::parse(get("os")),
        kernel_name: uname.next().unwrap_or_default().trim().to_owned(),
        kernel: uname.next().unwrap_or_default().trim().to_owned(),
        arch: uname.next().unwrap_or_default().trim().to_owned(),
        hostname: get("hostname").trim().to_owned(),
        glibc: get("glibc")
            .split_whitespace()
            .nth(1)
            .map(str::to_owned)
            .filter(|x| !x.is_empty()),
        systemd: get("init").contains("systemd-running"),
        memory: mem(get("mem")),
        disks: disks(get("disk")),
        addresses: addresses(get("ip")),
        listeners: ss::parse(get("listen")),
        services: kv_pairs(get("services")),
        commands: kv_pairs(get("commands")),
        firewall: firewall::parse(get("ufw"), get("firewalld"), get("nft")),
        selinux: Some(get("selinux").trim().to_owned()).filter(|x| !x.is_empty()),
        fsip: installed(get("fsip")),
        sudo_users: sudo_users(get("sudoers")),
        sshd: sshd(get("sshd"), get("sshd_include")),
        authorized_keys: get("authkeys").trim().parse().unwrap_or(0),
        auto_updates_installed: get("auto_updates").contains("install ok installed"),
        auto_updates_enabled: get("auto_updates").contains("Unattended-Upgrade \"1\""),
        login_user: login_user.to_owned(),
        ..Survey::default()
    };
    if v.has("caddy") {
        let (path, c) = caddy_files(get("caddyfile"), get("caddy_imports"));
        v.caddyfile = path;
        v.caddy = c;
    }
    if v.has("nginx") {
        v.nginx = nginx::parse(get("nginx"));
    }
    if v.has("apachectl") || v.has("apache2ctl") || v.has("httpd") {
        v.apache = apache::parse(get("apache"));
    }
    v.web = web_servers(&v);
    Ok(v)
}

fn web_servers(v: &Survey) -> Vec<WebServer> {
    let mut out: Vec<WebServer> = Vec::new();
    for port in [80u16, 443] {
        for p in ss::owners(&v.listeners, port) {
            let Some(kind) = WebKind::from_process(&p) else {
                continue;
            };
            match out.iter_mut().find(|w| w.kind == kind) {
                Some(w) => {
                    if !w.ports.contains(&port) {
                        w.ports.push(port);
                    }
                }
                None => out.push(WebServer {
                    kind,
                    active: true,
                    ports: vec![port],
                    sites: Vec::new(),
                    config: String::new(),
                }),
            }
        }
    }
    // Active services without a port (e.g. currently without sites) count too.
    for (unit, kind) in [
        ("caddy", WebKind::Caddy),
        ("nginx", WebKind::Nginx),
        ("apache2", WebKind::Apache),
        ("httpd", WebKind::Apache),
        ("traefik", WebKind::Traefik),
    ] {
        if v.active(unit) && !out.iter().any(|w| w.kind == kind) {
            out.push(WebServer {
                kind,
                active: true,
                ports: Vec::new(),
                sites: Vec::new(),
                config: String::new(),
            });
        }
    }
    for w in &mut out {
        match w.kind {
            WebKind::Caddy => {
                w.sites = caddy::hosts(&v.caddy);
                w.config = v.caddyfile.clone();
            }
            WebKind::Nginx => {
                w.sites = nginx::hosts(&v.nginx);
                w.config = v.nginx.main.clone();
            }
            WebKind::Apache => {
                w.sites = v.apache.names.clone();
                w.config = v.apache.server_root.clone();
            }
            WebKind::Traefik | WebKind::Docker => {}
        }
    }
    out
}

/// Runs the survey (with administrator rights so that `ss` shows the programs and
/// `nginx -T` the configuration; only read-only commands are run).
pub async fn collect<R: Remote>(
    r: &mut R,
    p: &Privilege,
    layout: &Layout,
    login_user: &str,
) -> Result<Survey> {
    let script = format!(
        "FSIP_BIN={}\nFSIP_CONFIG={}\nFSIP_SERVICE={}\nLOGIN_USER={}\n{SCRIPT}",
        quote(&layout.bin),
        quote(&layout.config),
        quote(&layout.service),
        quote(login_user),
    );
    let out = as_root(r, p, &script).await?;
    parse(&out.stdout, login_user)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Ubuntu with Caddy serving two sites (as in the original report).
    pub(crate) const UBUNTU_CADDY: &str = r#"
@@os
PRETTY_NAME="Ubuntu 24.04.1 LTS"
ID=ubuntu
ID_LIKE=debian
VERSION_ID="24.04"
@@uname
Linux
6.8.0-45-generic
x86_64
@@hostname
vps-1234
@@glibc
glibc 2.39
@@init
systemd
systemd-running
@@mem
MemTotal:        2014532 kB
MemAvailable:    1203300 kB
@@disk
Filesystem     1024-blocks    Used Available Capacity Mounted on
/dev/sda1         40470732 9123456  29234567      24% /
@@ip
2: eth0    inet 203.0.113.7/24 brd 203.0.113.255 scope global eth0\       valid_lft forever preferred_lft forever
2: eth0    inet6 2001:db8::7/64 scope global \       valid_lft forever preferred_lft forever
@@listen
LISTEN 0      4096         0.0.0.0:22       0.0.0.0:*    users:(("sshd",pid=900,fd=3))
LISTEN 0      4096               *:443            *:*    users:(("caddy",pid=812,fd=8))
LISTEN 0      4096               *:80             *:*    users:(("caddy",pid=812,fd=7))
LISTEN 0      4096       127.0.0.1:2019     0.0.0.0:*    users:(("caddy",pid=812,fd=3))
LISTEN 0      4096       127.0.0.1:5232     0.0.0.0:*    users:(("radicale",pid=300,fd=3))
@@services
caddy active
nginx inactive
apache2 inactive
httpd inactive
traefik inactive
docker inactive
fsip-serverd inactive
@@commands
caddy /usr/bin/caddy
ufw /usr/sbin/ufw
sshd /usr/sbin/sshd
apt-get /usr/bin/apt-get
runuser /usr/sbin/runuser
useradd /usr/sbin/useradd
userdel /usr/sbin/userdel
systemctl /usr/bin/systemctl
sha256sum /usr/bin/sha256sum
install /usr/bin/install
@@caddyfile
#path /etc/caddy/Caddyfile
cal.example.de {
	reverse_proxy 127.0.0.1:5232
}
gallery.example.de {
	root * /srv/gallery
	file_server
}
import sites/*.caddy
@@caddy_imports
#file /etc/caddy/sites/blog.caddy
blog.example.de {
	file_server
}
@@caddy_version
v2.6.2
@@nginx
@@apache
@@docker
@@ufw
Status: active

To                         Action      From
--                         ------      ----
OpenSSH                    ALLOW       Anywhere
80,443/tcp                 ALLOW       Anywhere
@@firewalld
@@nft
@@selinux
@@fsip
active inactive
@@sudoers
sudo:x:27:anna
@@sshd
port 22
passwordauthentication yes
permitrootlogin without-password
pubkeyauthentication yes
@@sshd_include
Include /etc/ssh/sshd_config.d/*.conf
@@authkeys
2
@@auto_updates
install ok installed
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
@@end
"#;

    #[test]
    fn ubuntu_with_caddy() {
        let s = parse(UBUNTU_CADDY, "root").unwrap();
        assert_eq!(s.os.pretty_name, "Ubuntu 24.04.1 LTS");
        assert_eq!(s.arch, "x86_64");
        assert_eq!(s.kernel_name, "Linux");
        assert_eq!(s.glibc.as_deref(), Some("2.39"));
        assert!(s.systemd);
        assert_eq!(s.memory.available_kb, 1_203_300);
        assert_eq!(s.free_kb("/usr/local/bin"), Some(29_234_567));
        assert_eq!(s.addresses.len(), 2);
        assert_eq!(s.web.len(), 1);
        let c = &s.web[0];
        assert_eq!(c.kind, WebKind::Caddy);
        assert_eq!(c.ports, vec![80, 443]);
        assert_eq!(
            c.sites,
            vec!["cal.example.de", "gallery.example.de", "blog.example.de"]
        );
        assert_eq!(s.caddyfile, "/etc/caddy/Caddyfile");
        assert!(s.firewall.active());
        assert!(s.firewall.allows(443));
        assert!(s.fsip.is_none());
        assert_eq!(s.sudo_users, vec!["anna"]);
        assert_eq!(s.sshd.port, Some(22));
        assert_eq!(s.sshd.password_auth, Some(true));
        assert!(s.sshd.include_dir);
        assert_eq!(s.authorized_keys, 2);
        assert!(s.auto_updates_enabled);
        assert_eq!(s.package_manager(), Some("apt"));
    }

    #[test]
    fn aborted_is_error() {
        assert!(parse("@@os\nID=x\n", "root").is_err());
    }

    #[test]
    fn existing_fsip() {
        let i = installed(
            "bin /usr/local/bin/fsip-serverd\nversion fsip-serverd 0.1.0\nconfig /etc/fsip/fsip-serverd.toml\npublic_url = \"https://store.example.de\"\nlisten = \"127.0.0.1:8480\"\nactive active\n",
        )
        .unwrap();
        assert_eq!(i.version, "fsip-serverd 0.1.0");
        assert_eq!(i.public_url, "https://store.example.de");
        assert!(i.active);
        assert!(installed("active inactive\n").is_none());
    }
}
