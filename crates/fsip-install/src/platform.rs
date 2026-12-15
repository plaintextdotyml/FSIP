//! Executor trait per operating system.

use crate::error::Result;
use crate::journal::Undo;
use crate::plan::{Action, PlannedStep, StepContext, TargetOs};

/// Executes verified steps on an operating system.
///
/// Implementations write only to their own, uniquely named objects
/// (`fsip-…`) and return typed [`Undo`]s for everything they create.
pub trait Platform: Send + Sync {
    /// System this executor applies to.
    fn os(&self) -> TargetOs;

    /// Does this executor support the effect? Checked for **all** steps before the
    /// first one runs (spec §7: rather reject than half-execute).
    fn supports(&self, action: &Action) -> Result<()>;

    /// Executes a step. On error, objects already created by this step MUST
    /// have been removed again or be listed in the undos;
    /// that is why the function also reports undos continuously via `undo_sink`.
    fn apply(&self, step: &PlannedStep, ctx: &StepContext, undo_sink: &mut Vec<Undo>)
    -> Result<()>;

    /// Undoes an action. Missing objects are not an error.
    fn undo(&self, undo: &Undo) -> Result<()>;
}

/// Helper: "not supported".
pub fn unsupported(os: TargetOs, action: &Action, reason: &str) -> crate::InstallError {
    crate::InstallError::Unsupported {
        step: action.type_name().into(),
        os: os.name(),
        reason: reason.into(),
    }
}

/// Executor for the running system with real program invocations.
pub fn native() -> Option<Box<dyn Platform>> {
    let runner = std::sync::Arc::new(crate::command::SystemRunner);
    let dirs = crate::dirs::UserDirs::from_env()?;
    Some(match TargetOs::current() {
        TargetOs::Linux => Box::new(crate::linux::LinuxPlatform::new(dirs, runner)),
        TargetOs::Windows => Box::new(crate::windows::WindowsPlatform::new(dirs, runner)),
        TargetOs::Macos => Box::new(crate::macos::MacPlatform::new(dirs, runner)),
    })
}

/// Removes a file; missing is not an error.
pub fn remove_file_if_exists(path: &std::path::Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(crate::InstallError::io(
            format!("delete {}", path.display()),
            e,
        )),
        _ => Ok(()),
    }
}

/// Writes a new file; an existing foreign file is never overwritten.
pub fn write_new_file(path: &std::path::Path, contents: &[u8]) -> Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| crate::InstallError::io(format!("create {}", parent.display()), e))?;
    }
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| crate::InstallError::io(format!("create {}", path.display()), e))?;
    f.write_all(contents)
        .map_err(|e| crate::InstallError::io(format!("write {}", path.display()), e))
}
