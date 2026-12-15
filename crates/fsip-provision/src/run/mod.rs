//! Execution: create the session folder, upload files, run the steps one by one with
//! administrator rights, report progress. If a step fails,
//! everything **this session** changed is rolled back via the [`journal`] in reverse
//! order. Existing services and files stay untouched
//! (changed files are restored from their backup).
//!
//! The log ([`Report::log`]) contains command output, never passwords: the
//! session's secrets are redacted before writing.

pub mod journal;

use serde::Serialize;

use crate::error::{ProvisionError, Result};
use crate::plan::{Plan, StepKind, UploadData};
use crate::remote::{Output, Privilege, Remote, as_root, upload};
use crate::secret::{Secret, redact};
use crate::shell::quote;
pub use journal::{Journal, UndoAction};

/// State of a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// Not run yet.
    Pending,
    /// Running.
    Running,
    /// Executed, something changed.
    Done,
    /// Was already right.
    Unchanged,
    /// Failed.
    Failed,
    /// Rolled back.
    Undone,
    /// Rollback incomplete.
    UndoFailed,
    /// No longer executed (after an error).
    Skipped,
}

/// Progress message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// Uploading (total bytes).
    Upload {
        /// Name.
        name: String,
        /// Size.
        bytes: u64,
    },
    /// A step changes its state.
    Step {
        /// Number.
        n: usize,
        /// State.
        state: StepState,
        /// Last lines of the error output or a notice.
        detail: String,
    },
    /// Rollback starts.
    RollbackStart,
    /// Rollback finished.
    RollbackDone {
        /// Complete.
        ok: bool,
    },
}

/// Result of a step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepResult {
    /// Number.
    pub n: usize,
    /// State.
    pub state: StepState,
    /// Error output (truncated) or notices.
    pub detail: String,
    /// Notices of the script (e.g. backups).
    pub notes: Vec<String>,
}

/// Result of a rollback command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UndoResult {
    /// Step.
    pub n: usize,
    /// Action.
    pub action: UndoAction,
    /// Succeeded.
    pub ok: bool,
    /// Error output.
    pub detail: String,
}

/// Result of an execution.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// All steps succeeded.
    pub ok: bool,
    /// Results per step.
    pub steps: Vec<StepResult>,
    /// Rollback (if needed).
    pub undo: Vec<UndoResult>,
    /// Journal (for a later rollback, e.g. if the check via `admin@1`
    /// fails).
    pub journal: Journal,
    /// Checksum of the program computed by the server.
    pub remote_sha256: Option<String>,
    /// Error (code) of the failed step.
    pub error: Option<String>,
    /// Log (without secrets).
    #[serde(skip)]
    pub log: String,
}

/// Everything a run needs.
pub struct Runner<'a, R: Remote> {
    /// Connection.
    pub remote: &'a mut R,
    /// Privileges.
    pub privilege: &'a Privilege,
    /// Timestamp for backups (`20261213-101500`).
    pub stamp: String,
    /// Secrets to redact (in addition to the sudo password).
    pub secrets: Vec<Secret>,
}

impl<R: Remote> std::fmt::Debug for Runner<'_, R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runner")
            .field("stamp", &self.stamp)
            .finish_non_exhaustive()
    }
}

fn now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

/// Timestamp for backup copies.
pub fn stamp() -> String {
    let t = time::OffsetDateTime::now_utc();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second()
    )
}

impl<R: Remote> Runner<'_, R> {
    fn redact(&self, s: &str) -> String {
        let mut list: Vec<&Secret> = self.secrets.iter().collect();
        if let Some(p) = self.privilege.secret() {
            list.push(p);
        }
        redact(s, &list)
    }

    fn log_output(&self, log: &mut String, title: &str, out: &Output) {
        use std::fmt::Write as _;
        let _ = writeln!(log, "[{}] {title} → exit {}", now(), out.status);
        for (name, text) in [("out", &out.stdout), ("err", &out.stderr)] {
            for l in text.lines().take(200) {
                let _ = writeln!(log, "  {name}| {}", self.redact(l));
            }
        }
    }

    /// Creates the session folder (as the logged-in user).
    pub async fn session_dir(&mut self) -> Result<String> {
        let out = self
            .remote
            .exec(
                &format!("mktemp -d {}", quote(crate::plan::session_dir_template())),
                b"",
            )
            .await?;
        let dir = out.stdout.trim().to_owned();
        if !out.ok() || crate::shell::check_path("tmp", &dir).is_err() {
            return Err(ProvisionError::Step {
                step: "mktemp".into(),
                code: out.status,
                detail: out.tail(3),
            });
        }
        Ok(dir)
    }

    /// Deletes the session folder.
    pub async fn remove_session_dir(&mut self, dir: &str) {
        if crate::shell::check_path("tmp", dir).is_ok() && dir.starts_with("/tmp/fsip-setup.") {
            let _ = self
                .remote
                .exec(&format!("rm -rf -- {}", quote(dir)), b"")
                .await;
        }
    }

    /// Executes the plan. On an error it rolls back immediately.
    pub async fn run(&mut self, plan: &Plan, on: &mut (dyn FnMut(Event) + Send)) -> Report {
        let mut log = format!(
            "FSIP Studio – {} – {}\nPublic address: {}\n",
            serde_json::to_value(plan.purpose)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default(),
            now(),
            plan.public_url
        );
        let mut report = Report {
            ok: false,
            steps: plan
                .steps
                .iter()
                .map(|s| StepResult {
                    n: s.n,
                    state: StepState::Pending,
                    detail: String::new(),
                    notes: Vec::new(),
                })
                .collect(),
            undo: Vec::new(),
            journal: Journal::default(),
            remote_sha256: None,
            error: None,
            log: String::new(),
        };
        let tmp = match self.session_dir().await {
            Ok(t) => t,
            Err(e) => {
                report.error = Some(e.code().to_owned());
                report.log = format!("{log}session folder: {e}\n");
                return report;
            }
        };
        log.push_str(&format!("Session folder: {tmp}\n"));
        for u in &plan.uploads {
            let res = match &u.data {
                UploadData::File(p) => match std::fs::read(p) {
                    Ok(b) => {
                        on(Event::Upload {
                            name: u.name.clone(),
                            bytes: b.len() as u64,
                        });
                        upload(self.remote, &format!("{tmp}/{}", u.name), &b).await
                    }
                    Err(e) => Err(ProvisionError::Io {
                        path: p.display().to_string(),
                        detail: e.to_string(),
                    }),
                },
                UploadData::Bytes(b) => {
                    on(Event::Upload {
                        name: u.name.clone(),
                        bytes: b.len() as u64,
                    });
                    upload(self.remote, &format!("{tmp}/{}", u.name), b).await
                }
            };
            log.push_str(&format!(
                "[{}] upload {} → {}\n",
                now(),
                u.name,
                if res.is_ok() { "ok" } else { "failed" }
            ));
            if let Err(e) = res {
                report.error = Some(e.code().to_owned());
                report.log = format!("{log}{}\n", self.redact(&e.to_string()));
                self.remove_session_dir(&tmp).await;
                return report;
            }
        }
        let prelude = crate::plan::scripts::prelude(&tmp, &self.stamp);
        let mut failed = None;
        for (i, step) in plan.steps.iter().enumerate() {
            report.steps[i].state = StepState::Running;
            on(Event::Step {
                n: step.n,
                state: StepState::Running,
                detail: String::new(),
            });
            let title = serde_json::to_value(&step.kind)
                .ok()
                .and_then(|v| v.get("kind").and_then(|k| k.as_str().map(str::to_owned)))
                .unwrap_or_default();
            let out = as_root(
                self.remote,
                self.privilege,
                &format!("{prelude}{}", step.script),
            )
            .await;
            let out = match out {
                Ok(o) => o,
                Err(e) => Output {
                    status: -1,
                    stdout: String::new(),
                    stderr: e.to_string(),
                },
            };
            self.log_output(&mut log, &format!("step {} {title}", step.n), &out);
            let marks = match journal::marks(&out.stdout) {
                Ok(m) => m,
                Err(e) => {
                    failed = Some((i, format!("{e}"), "step".to_owned()));
                    break;
                }
            };
            report.journal.add(step.n, &marks.undo);
            if let Some(sha) = &marks.sha256 {
                report.remote_sha256 = Some(sha.clone());
            }
            report.steps[i].notes = marks.notes.clone();
            let integrity = match (&step.kind, &marks.sha256) {
                (StepKind::InstallProgram { sha256, .. }, Some(got)) if got != sha256 => {
                    Some(ProvisionError::Integrity {
                        expected: sha256.clone(),
                        got: got.clone(),
                    })
                }
                (StepKind::InstallProgram { sha256, .. }, None) if out.ok() => {
                    Some(ProvisionError::Integrity {
                        expected: sha256.clone(),
                        got: "?".into(),
                    })
                }
                _ => None,
            };
            if !out.ok() || integrity.is_some() {
                let detail = self.redact(&match &integrity {
                    Some(e) => e.to_string(),
                    None => out.tail(8),
                });
                let code = if integrity.is_some() || out.status == 3 {
                    "integrity"
                } else {
                    "step"
                };
                failed = Some((i, detail, code.to_owned()));
                break;
            }
            let state = if marks.noop && marks.undo.is_empty() {
                StepState::Unchanged
            } else {
                StepState::Done
            };
            report.steps[i].state = state;
            report.steps[i].detail = marks.notes.join("\n");
            on(Event::Step {
                n: step.n,
                state,
                detail: report.steps[i].detail.clone(),
            });
        }
        if let Some((i, detail, code)) = failed {
            report.steps[i].state = StepState::Failed;
            report.steps[i].detail = detail.clone();
            report.error = Some(code);
            on(Event::Step {
                n: plan.steps[i].n,
                state: StepState::Failed,
                detail,
            });
            for r in report.steps.iter_mut().skip(i + 1) {
                r.state = StepState::Skipped;
            }
            let journal = report.journal.clone();
            let undo = self
                .rollback(&journal, &mut report.steps, &mut log, on)
                .await;
            report.undo = undo;
            report.journal = Journal::default();
        } else {
            report.ok = true;
        }
        self.remove_session_dir(&tmp).await;
        log.push_str(&format!(
            "[{}] {}\n",
            now(),
            if report.ok { "finished" } else { "stopped" }
        ));
        report.log = log;
        report
    }

    /// Rolls back the journal's changes in reverse order.
    pub async fn rollback(
        &mut self,
        journal: &Journal,
        steps: &mut [StepResult],
        log: &mut String,
        on: &mut (dyn FnMut(Event) + Send),
    ) -> Vec<UndoResult> {
        on(Event::RollbackStart);
        log.push_str(&format!(
            "[{}] rolling back {} change(s)\n",
            now(),
            journal.entries.len()
        ));
        let mut results = Vec::new();
        for (n, action) in journal.reversed() {
            let out = as_root(self.remote, self.privilege, &action.script()).await;
            let (ok, detail) = match out {
                Ok(o) => {
                    self.log_output(log, &format!("undo step {n}: {}", action.script()), &o);
                    (o.ok(), o.tail(4))
                }
                Err(e) => (false, e.to_string()),
            };
            results.push(UndoResult {
                n: *n,
                action: action.clone(),
                ok,
                detail: self.redact(&detail),
            });
        }
        let mut all = true;
        for s in steps.iter_mut() {
            let mine: Vec<&UndoResult> = results.iter().filter(|r| r.n == s.n).collect();
            if mine.is_empty() {
                if matches!(s.state, StepState::Done | StepState::Unchanged) {
                    s.state = StepState::Undone;
                }
            } else if mine.iter().all(|r| r.ok) {
                if s.state != StepState::Failed {
                    s.state = StepState::Undone;
                }
            } else {
                all = false;
                s.state = StepState::UndoFailed;
            }
            if matches!(s.state, StepState::Undone | StepState::UndoFailed) {
                on(Event::Step {
                    n: s.n,
                    state: s.state,
                    detail: String::new(),
                });
            }
        }
        on(Event::RollbackDone { ok: all });
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{AdminKey, Choices, LoginInfo, Purpose, Request, build, layout::Layout};
    use crate::remote::fake::FakeRemote;
    use crate::survey::{parse, tests::UBUNTU_CADDY};

    fn plan() -> Plan {
        let s = parse(UBUNTU_CADDY, "root").unwrap();
        let c = Choices {
            domain: "store.example.de".into(),
            ..Choices::default()
        };
        let a = crate::artifact::Artifact {
            arch: "x86_64".into(),
            libc: "musl".into(),
            glibc_min: None,
            version: "0.1.0".into(),
            sha256: "ab".repeat(32),
            file: "x".into(),
            size: 1,
            path: "/nonexistent".into(),
        };
        let k = AdminKey {
            public_b64: "AAAA".into(),
            key_id: "k1".into(),
            name: "Studio".into(),
        };
        let li = LoginInfo {
            user: "anna".into(),
            key_login: false,
            ssh_port: 22,
        };
        let mut p = build(Request {
            purpose: Purpose::Install,
            choices: &c,
            survey: &s,
            layout: &Layout::standard(),
            artifact: Some(&a),
            admin: Some(&k),
            login: &li,
            entitlements_key: None,
        })
        .unwrap();
        // Without uploading (the file does not exist here).
        p.uploads.clear();
        p
    }

    fn remote() -> FakeRemote {
        let mut r = FakeRemote::default();
        r.on("mktemp -d", 0, "/tmp/fsip-setup.abc123\n");
        r
    }

    #[tokio::test]
    async fn rollback_on_error_and_no_password_in_log() {
        let p = plan();
        let mut r = remote();
        // Step 1 creates the user, step 2 folders, step 3 reports a
        // wrong checksum; the sudo password is deliberately in the output.
        r.on("useradd", 0, "@undo\tremove_user\tfsip\n")
            .on(
                "mk() {",
                0,
                "@undo\tremove_dir\t/etc/fsip\n@undo\tremove_dir\t/var/lib/fsip\n",
            )
            .on("@sha256", 3, "@sha256\tdeadbeef\nsudo-pw-123 leaked\n");
        let pw = Secret::new("sudo-pw-123");
        let privilege = Privilege::Sudo(pw.clone());
        let mut events = Vec::new();
        let mut runner = Runner {
            remote: &mut r,
            privilege: &privilege,
            stamp: "20261213-120000".into(),
            secrets: vec![],
        };
        let rep = runner.run(&p, &mut |e| events.push(e)).await;
        assert!(!rep.ok);
        assert_eq!(rep.error.as_deref(), Some("integrity"));
        assert_eq!(rep.steps[0].state, StepState::Undone);
        assert_eq!(rep.steps[1].state, StepState::Undone);
        assert_eq!(rep.steps[2].state, StepState::Failed);
        assert!(rep.steps[3..].iter().all(|s| s.state == StepState::Skipped));
        let undo: Vec<String> = rep.undo.iter().map(|u| u.action.script()).collect();
        assert_eq!(
            undo,
            vec![
                "rm -rf -- '/var/lib/fsip'",
                "rm -rf -- '/etc/fsip'",
                "userdel 'fsip'"
            ]
        );
        assert!(events.contains(&Event::RollbackDone { ok: true }));
        // No password in the log, in command lines or in the report.
        assert!(!rep.log.contains("sudo-pw-123"), "{}", rep.log);
        assert!(rep.log.contains("*** leaked"));
        assert!(!serde_json::to_string(&rep).unwrap().contains("sudo-pw-123"));
        assert!(r.log.iter().all(|(cmd, _)| !cmd.contains("sudo-pw-123")));
        // The session folder is cleaned up.
        assert!(
            r.log
                .iter()
                .any(|(cmd, _)| cmd == "rm -rf -- '/tmp/fsip-setup.abc123'")
        );
    }

    #[tokio::test]
    async fn all_good_and_idempotent() {
        let p = plan();
        let sha = "ab".repeat(32);
        let mut r = remote();
        r.on("useradd", 0, "@noop\n").on(
            "@sha256",
            0,
            &format!("@sha256\t{sha}\n@noop\nfsip-serverd 0.1.0\n"),
        );
        let mut runner = Runner {
            remote: &mut r,
            privilege: &Privilege::Root,
            stamp: stamp(),
            secrets: vec![],
        };
        let rep = runner.run(&p, &mut |_| {}).await;
        assert!(rep.ok, "{rep:?}");
        assert_eq!(rep.steps[0].state, StepState::Unchanged);
        assert_eq!(rep.steps[2].state, StepState::Unchanged);
        assert_eq!(rep.remote_sha256.as_deref(), Some(sha.as_str()));
        assert!(rep.journal.is_empty());
    }

    #[tokio::test]
    async fn checksum_must_be_reported() {
        let p = plan();
        let mut r = remote();
        let mut runner = Runner {
            remote: &mut r,
            privilege: &Privilege::Root,
            stamp: stamp(),
            secrets: vec![],
        };
        // The program step reports no checksum: no success without proof.
        let rep = runner.run(&p, &mut |_| {}).await;
        assert!(!rep.ok);
        assert_eq!(rep.error.as_deref(), Some("integrity"));
    }
}
