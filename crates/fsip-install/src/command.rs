//! External programs: always without a shell, with an argument list.

use std::sync::Mutex;

use crate::error::{InstallError, Result};

/// A program call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    /// Program (name in `PATH` or absolute path).
    pub program: String,
    /// Arguments.
    pub args: Vec<String>,
    /// Additional environment variables (for values that never belong on a command line).
    pub env: Vec<(String, String)>,
}

impl Cmd {
    /// New invocation.
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
        }
    }

    /// Appends an argument.
    pub fn arg(mut self, a: impl Into<String>) -> Self {
        self.args.push(a.into());
        self
    }

    /// Appends several arguments.
    pub fn args<I, S>(mut self, a: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(a.into_iter().map(Into::into));
        self
    }

    /// Sets an environment variable.
    pub fn env(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        self.env.push((k.into(), v.into()));
        self
    }
}

/// Output of an invocation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CmdOutput {
    /// Standard output.
    pub stdout: String,
}

/// Runs programs. Replaceable for tests.
pub trait CommandRunner: Send + Sync {
    /// Runs; an exit status other than 0 is an error.
    fn run(&self, cmd: &Cmd) -> Result<CmdOutput>;
    /// Is the program available?
    fn exists(&self, program: &str) -> bool;
}

/// Real execution via `std::process::Command`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, cmd: &Cmd) -> Result<CmdOutput> {
        let out = std::process::Command::new(&cmd.program)
            .args(&cmd.args)
            .envs(cmd.env.iter().map(|(k, v)| (k, v)))
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| InstallError::io(format!("start {}", cmd.program), e))?;
        if !out.status.success() {
            let mut stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            stderr.truncate(400);
            return Err(InstallError::Command {
                program: cmd.program.clone(),
                status: out.status.to_string(),
                stderr,
            });
        }
        Ok(CmdOutput {
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        })
    }

    fn exists(&self, program: &str) -> bool {
        if program.contains('/') || program.contains('\\') {
            return std::path::Path::new(program).is_file();
        }
        std::env::var_os("PATH").is_some_and(|paths| {
            std::env::split_paths(&paths)
                .any(|d| d.join(program).is_file() || d.join(format!("{program}.exe")).is_file())
        })
    }
}

/// Records invocations instead of running them (tests, dry run).
#[derive(Debug, Default)]
pub struct RecordingRunner {
    calls: Mutex<Vec<Cmd>>,
    /// Programs that count as available (empty = all).
    pub available: Vec<String>,
    /// Fixed outputs per program.
    pub outputs: Vec<(String, String)>,
}

impl RecordingRunner {
    /// All invocations so far.
    pub fn calls(&self) -> Vec<Cmd> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }
}

impl CommandRunner for RecordingRunner {
    fn run(&self, cmd: &Cmd) -> Result<CmdOutput> {
        if let Ok(mut c) = self.calls.lock() {
            c.push(cmd.clone());
        }
        let stdout = self
            .outputs
            .iter()
            .find(|(p, _)| *p == cmd.program)
            .map(|(_, o)| o.clone())
            .unwrap_or_default();
        Ok(CmdOutput { stdout })
    }

    fn exists(&self, program: &str) -> bool {
        self.available.is_empty() || self.available.iter().any(|p| p == program)
    }
}
