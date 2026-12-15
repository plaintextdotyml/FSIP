//! Simulated server for tests: a real OpenSSH server (own port, own
//! keys, own folder) with small scripts instead of `systemctl`, `useradd`,
//! `sudo`, `ss` … (`tests/sim/bin`). Also used by the FSIP Studio tests.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    missing_docs
)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

use fsip_provision::ssh::{Login, Target};

/// Tests that start fsip-serverd run one after another (same port).
pub static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub const SUDO_PW: &str = "correct horse sudo";

pub struct Sim {
    pub dir: tempfile::TempDir,
    pub port: u16,
    sshd: Child,
}

impl Drop for Sim {
    fn drop(&mut self) {
        let _ = self.sshd.kill();
        let _ = self.sshd.wait();
        let pid = self.dir.path().join("state/pid-fsip-serverd");
        if let Ok(p) = std::fs::read_to_string(pid) {
            let _ = Command::new("kill").arg(p.trim()).status();
        }
    }
}

pub fn which(cmd: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(cmd))
            .find(|p| p.is_file())
    })
}

pub fn serverd() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FSIP_SERVERD_BIN") {
        return Some(PathBuf::from(p));
    }
    let m = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut targets: Vec<PathBuf> = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    targets.push(m.join("../../target"));
    targets.push(m.join("../../../target"));
    targets
        .iter()
        .flat_map(|t| ["debug", "release"].map(|p| t.join(p).join("fsip-serverd")))
        .find(|p| p.is_file())
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

pub const CADDYFILE: &str = "{\n\tadmin off\n}\n\ncal.example.de {\n\treverse_proxy 127.0.0.1:5232\n}\n\ngallery.example.de {\n\trespond \"gallery\"\n}\n";

impl Sim {
    /// Starts sshd with the simulated system. `extra_caddy`: additional text
    /// in the Caddyfile.
    pub fn start(extra_caddy: &str) -> Option<Self> {
        let sshd = Path::new("/usr/sbin/sshd");
        if !sshd.is_file() || which("ssh-keygen").is_none() || which("caddy").is_none() {
            eprintln!("skipped: sshd, ssh-keygen or caddy missing");
            return None;
        }
        serverd().or_else(|| {
            eprintln!("skipped: fsip-serverd not built");
            None
        })?;
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let bin = d.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let m = Path::new(env!("CARGO_MANIFEST_DIR"));
        let src = [
            m.join("tests/sim/bin"),
            m.join("../../../crates/fsip-provision/tests/sim/bin"),
        ]
        .into_iter()
        .find(|p| p.is_dir())
        .unwrap();
        for e in std::fs::read_dir(src).unwrap() {
            let e = e.unwrap();
            let to = bin.join(e.file_name());
            std::fs::copy(e.path(), &to).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        for k in ["hostkey", "client"] {
            let ok = Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "", "-C", k, "-f"])
                .arg(d.join(k))
                .status()
                .unwrap();
            assert!(ok.success());
        }
        std::fs::copy(d.join("client.pub"), d.join("authorized_keys")).unwrap();
        let root = d.join("root");
        std::fs::create_dir_all(root.join("etc/caddy")).unwrap();
        std::fs::write(
            root.join("etc/caddy/Caddyfile"),
            format!("{CADDYFILE}{extra_caddy}"),
        )
        .unwrap();
        std::fs::create_dir_all(d.join("state")).unwrap();
        std::fs::write(d.join("state/active-caddy"), "").unwrap();
        std::fs::write(d.join("sudo-password"), SUDO_PW).unwrap();
        let port = free_port();
        let cfg = format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/hostkey\nAuthorizedKeysFile {d}/authorized_keys\n\
             PasswordAuthentication no\nKbdInteractiveAuthentication no\nUsePAM no\nStrictModes no\n\
             PidFile {d}/sshd.pid\n\
             SetEnv PATH={d}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin SIM={d} FAKE_UID=1000 \
             XDG_DATA_HOME={d}/xdg SIM_STORE_DOMAIN=store.example.test\n",
            d = d.display()
        );
        std::fs::write(d.join("sshd_config"), cfg).unwrap();
        let _ = std::fs::create_dir_all("/run/sshd");
        let child = Command::new(sshd)
            .arg("-D")
            .arg("-f")
            .arg(d.join("sshd_config"))
            .arg("-E")
            .arg(d.join("sshd.log"))
            .spawn()
            .unwrap();
        for _ in 0..50 {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Some(Self {
            dir,
            port,
            sshd: child,
        })
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    pub fn root(&self) -> String {
        self.path("root").display().to_string()
    }

    pub fn target(&self) -> Target {
        Target {
            host: "127.0.0.1".into(),
            port: self.port,
            user: String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout)
                .unwrap()
                .trim()
                .to_owned(),
        }
    }

    pub fn login(&self) -> Login {
        Login::KeyFile {
            path: self.path("client"),
            passphrase: None,
        }
    }

    pub fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.path(rel)).unwrap_or_default()
    }
}
