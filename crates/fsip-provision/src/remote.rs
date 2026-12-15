//! Commands on the server: a small interface ([`Remote`]) for SSH and for
//! tests, plus execution with administrator rights ([`Privilege`]).
//!
//! With `sudo` the password goes exclusively via stdin (`sudo -S -p ''`), never on
//! the command line. `-k` forces sudo to read it every time; the actual
//! script then gets `/dev/null` as stdin and can therefore never read it.

use std::future::Future;

use crate::error::{ProvisionError, Result};
use crate::secret::Secret;
use crate::shell::quote;

/// Result of a command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    /// Exit code (`-1`: unknown, e.g. signal).
    pub status: i32,
    /// Standard output.
    pub stdout: String,
    /// Error output.
    pub stderr: String,
}

impl Output {
    /// Successful?
    pub fn ok(&self) -> bool {
        self.status == 0
    }

    /// Last lines of the error output (for messages).
    pub fn tail(&self, lines: usize) -> String {
        let src = if self.stderr.trim().is_empty() {
            &self.stdout
        } else {
            &self.stderr
        };
        let all: Vec<&str> = src.lines().filter(|l| !l.starts_with('@')).collect();
        let from = all.len().saturating_sub(lines);
        all[from..].join("\n")
    }
}

/// Runs commands on the server.
pub trait Remote: Send {
    /// Runs `command` (one line for the server's `sh -c`); `stdin` is
    /// written completely and then closed.
    fn exec(&mut self, command: &str, stdin: &[u8]) -> impl Future<Output = Result<Output>> + Send;
}

/// How commands run with administrator rights.
#[derive(Debug, Clone)]
pub enum Privilege {
    /// Logged in as root.
    Root,
    /// `sudo` without password (NOPASSWD).
    SudoNoPassword,
    /// `sudo` with password (only via stdin).
    Sudo(Secret),
}

impl Privilege {
    /// Command line and stdin for a script with administrator rights.
    pub fn wrap(&self, script: &str) -> (String, Vec<u8>) {
        let body = quote(&format!("exec </dev/null\n{script}"));
        match self {
            Self::Root => (format!("sh -c {body}"), Vec::new()),
            Self::SudoNoPassword => (format!("sudo -n -- sh -c {body}"), Vec::new()),
            Self::Sudo(pw) => {
                let mut input = Vec::with_capacity(pw.expose().len() + 1);
                input.extend_from_slice(pw.expose().as_bytes());
                input.push(b'\n');
                (format!("sudo -S -p '' -k -- sh -c {body}"), input)
            }
        }
    }

    /// The password (for redaction in the log).
    pub fn secret(&self) -> Option<&Secret> {
        match self {
            Self::Sudo(s) => Some(s),
            _ => None,
        }
    }
}

/// Runs a script with administrator rights.
pub async fn as_root<R: Remote>(r: &mut R, p: &Privilege, script: &str) -> Result<Output> {
    let (cmd, mut input) = p.wrap(script);
    let out = r.exec(&cmd, &input).await;
    zeroize::Zeroize::zeroize(&mut input);
    out
}

/// Determines how to obtain administrator rights (root, sudo with or without
/// password) and whether the given sudo password is correct.
pub async fn detect_privilege<R: Remote>(
    r: &mut R,
    user: &str,
    sudo_password: Option<&Secret>,
) -> Result<Privilege> {
    let id = r.exec("id -u", b"").await?;
    if id.stdout.trim() == "0" {
        return Ok(Privilege::Root);
    }
    let has_sudo = r.exec("command -v sudo", b"").await?;
    if !has_sudo.ok() {
        return Err(ProvisionError::SudoDenied {
            user: user.to_owned(),
            detail: "sudo is not installed".into(),
        });
    }
    let free = r.exec("sudo -n -- true", b"").await?;
    if free.ok() {
        return Ok(Privilege::SudoNoPassword);
    }
    let Some(pw) = sudo_password.filter(|p| !p.is_empty()) else {
        return Err(ProvisionError::SudoPassword);
    };
    let p = Privilege::Sudo(pw.clone());
    let out = as_root(r, &p, "true").await?;
    if out.ok() {
        return Ok(p);
    }
    let text = format!("{}{}", out.stdout, out.stderr).to_lowercase();
    if text.contains("not in the sudoers")
        || text.contains("may not run")
        || text.contains("not allowed")
    {
        return Err(ProvisionError::SudoDenied {
            user: user.to_owned(),
            detail: out.tail(3),
        });
    }
    Err(ProvisionError::SudoPassword)
}

/// Stores a file as the logged-in user (without administrator rights; permissions
/// 0600 via `umask 077`).
pub async fn upload<R: Remote>(r: &mut R, path: &str, bytes: &[u8]) -> Result<()> {
    crate::shell::check_path("upload", path)?;
    let out = r
        .exec(&format!("umask 077 && cat > {}", quote(path)), bytes)
        .await?;
    if out.ok() {
        Ok(())
    } else {
        Err(ProvisionError::Step {
            step: "upload".into(),
            code: out.status,
            detail: out.tail(5),
        })
    }
}

/// Test helper: a server that answers by patterns and records all
/// commands.
#[cfg(any(test, feature = "testkit"))]
pub mod fake {
    use super::*;

    /// Answer to a command containing `needle`.
    pub type Rule = (String, Output);

    /// Simulated server.
    #[derive(Debug, Default)]
    pub struct FakeRemote {
        /// Rules; the first match applies.
        pub rules: Vec<Rule>,
        /// Executed commands with stdin.
        pub log: Vec<(String, Vec<u8>)>,
    }

    impl FakeRemote {
        /// Adds a rule.
        pub fn on(&mut self, needle: &str, status: i32, stdout: &str) -> &mut Self {
            self.rules.push((
                needle.to_owned(),
                Output {
                    status,
                    stdout: stdout.to_owned(),
                    stderr: if status == 0 {
                        String::new()
                    } else {
                        "failed".into()
                    },
                },
            ));
            self
        }
    }

    impl Remote for FakeRemote {
        async fn exec(&mut self, command: &str, stdin: &[u8]) -> Result<Output> {
            self.log.push((command.to_owned(), stdin.to_vec()));
            for (needle, out) in &self.rules {
                if command.contains(needle.as_str()) {
                    return Ok(out.clone());
                }
            }
            Ok(Output::default())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeRemote;
    use super::*;

    #[test]
    fn password_only_via_stdin() {
        let p = Privilege::Sudo(Secret::new("s3cr3t-pw"));
        let (cmd, input) = p.wrap("echo hi");
        assert!(!cmd.contains("s3cr3t"));
        assert!(cmd.starts_with("sudo -S -p '' -k -- sh -c "));
        assert!(cmd.contains("exec </dev/null"));
        assert_eq!(input, b"s3cr3t-pw\n");
        let (cmd, input) = Privilege::Root.wrap("it's");
        assert_eq!(cmd, "sh -c 'exec </dev/null\nit'\\''s'");
        assert!(input.is_empty());
    }

    #[tokio::test]
    async fn detect_rights() {
        let mut r = FakeRemote::default();
        r.on("id -u", 0, "0\n");
        assert!(matches!(
            detect_privilege(&mut r, "root", None).await.unwrap(),
            Privilege::Root
        ));

        let mut r = FakeRemote::default();
        r.on("id -u", 0, "1000\n")
            .on("command -v sudo", 0, "/usr/bin/sudo")
            .on("sudo -n", 1, "")
            .on("sudo -S", 0, "");
        let pw = Secret::new("pw-of-anna");
        let p = detect_privilege(&mut r, "anna", Some(&pw)).await.unwrap();
        assert!(matches!(p, Privilege::Sudo(_)));
        assert!(r.log.iter().all(|(c, _)| !c.contains("pw-of-anna")));

        let mut r = FakeRemote::default();
        r.on("id -u", 0, "1000\n")
            .on("command -v sudo", 0, "/usr/bin/sudo")
            .on("sudo -n", 1, "");
        assert!(matches!(
            detect_privilege(&mut r, "anna", None).await,
            Err(ProvisionError::SudoPassword)
        ));
    }
}
