//! All-or-nothing execution of the steps and uninstallation (spec §7, client guide §3).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{InstallError, Result};
use crate::journal::{Journal, JournalEntry, Undo};
use crate::plan::{Action, StepContext, StepPlan};
use crate::platform::Platform;

/// Signed material from which the admin helper re-verifies the steps itself (client guide §1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRelease {
    /// Server ID (hash of `root/1.json`).
    pub server_id: fsip_protocol::ServerId,
    /// `root/1.json` … `root/n.json` (DSSE files).
    pub root_chain: Vec<Vec<u8>>,
    /// Manifest head (DSSE file).
    pub manifest: Vec<u8>,
    /// Manifest parts (raw bytes, hash-bound).
    pub parts: Vec<Vec<u8>>,
}

/// Path to admin rights.
pub trait AdminBridge: Send + Sync {
    /// Can the helper perform this effect?
    fn supports(&self, action: &Action) -> Result<()>;
    /// Executes the admin steps `indices`; the helper verifies `signed` itself.
    fn apply(
        &self,
        signed: &SignedRelease,
        ctx: &StepContext,
        indices: &[usize],
    ) -> Result<Vec<JournalEntry>>;
    /// Undoes admin entries.
    fn undo(&self, entries: &[JournalEntry]) -> Result<()>;
}

/// No helper: every admin step rejects the installation.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoAdmin;

impl AdminBridge for NoAdmin {
    fn supports(&self, action: &Action) -> Result<()> {
        Err(InstallError::Helper(format!(
            "{} needs admin rights, no install helper available",
            action.type_name()
        )))
    }
    fn apply(&self, _: &SignedRelease, _: &StepContext, _: &[usize]) -> Result<Vec<JournalEntry>> {
        Err(InstallError::Helper("no install helper".into()))
    }
    fn undo(&self, entries: &[JournalEntry]) -> Result<()> {
        if entries.is_empty() {
            Ok(())
        } else {
            Err(InstallError::Helper("no install helper".into()))
        }
    }
}

/// Executes a [`StepPlan`].
pub struct Installer<'a> {
    platform: &'a dyn Platform,
    admin: &'a dyn AdminBridge,
}

impl std::fmt::Debug for Installer<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Installer")
            .field("os", &self.platform.os())
            .finish_non_exhaustive()
    }
}

/// Result of an uninstallation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UninstallReport {
    /// Undone entries.
    pub undone: usize,
    /// Errors that did not stop the removal.
    pub warnings: Vec<String>,
}

impl<'a> Installer<'a> {
    /// New installer.
    pub fn new(platform: &'a dyn Platform, admin: &'a dyn AdminBridge) -> Self {
        Self { platform, admin }
    }

    /// Checks all steps before the first one (spec §7: rather reject than half-execute).
    pub fn check(&self, plan: &StepPlan) -> Result<()> {
        for s in &plan.steps {
            if s.admin {
                self.admin.supports(&s.action)?;
            } else {
                self.platform.supports(&s.action)?;
            }
        }
        Ok(())
    }

    fn undo_user(&self, undo: &[Undo], warnings: &mut Vec<String>) {
        for u in undo.iter().rev() {
            if let Err(e) = self.platform.undo(u) {
                warnings.push(e.to_string());
            }
        }
    }

    fn rollback(&self, journal: &Journal) -> Vec<String> {
        let mut warnings = Vec::new();
        let (admin, user): (Vec<_>, Vec<_>) = journal.entries.iter().partition(|e| e.admin);
        if !admin.is_empty() {
            let admin: Vec<JournalEntry> = admin.into_iter().cloned().collect();
            if let Err(e) = self.admin.undo(&admin) {
                warnings.push(e.to_string());
            }
        }
        for e in user.iter().rev() {
            self.undo_user(&e.undo, &mut warnings);
        }
        warnings
    }

    /// Executes all steps and writes the journal to `journal_path`
    /// (after every step). If a step fails, everything done so far is
    /// undone and the error is returned.
    pub fn install(
        &self,
        plan: &StepPlan,
        ctx: &StepContext,
        seq: u64,
        signed: Option<&SignedRelease>,
        journal_path: &Path,
    ) -> Result<Journal> {
        self.check(plan)?;
        let mut journal = Journal::new(ctx.item.as_str(), seq);
        journal.save(journal_path)?;
        let res = self.run_all(plan, ctx, signed, journal_path, &mut journal);
        if let Err(e) = res {
            let _warnings = self.rollback(&journal);
            Journal::delete(journal_path)?;
            return Err(e);
        }
        Ok(journal)
    }

    fn run_all(
        &self,
        plan: &StepPlan,
        ctx: &StepContext,
        signed: Option<&SignedRelease>,
        journal_path: &Path,
        journal: &mut Journal,
    ) -> Result<()> {
        for s in plan.user_steps() {
            let mut undo = Vec::new();
            let r = self.platform.apply(s, ctx, &mut undo);
            journal.entries.push(JournalEntry {
                index: s.index,
                step: s.action.type_name().into(),
                admin: false,
                undo,
            });
            journal.save(journal_path)?;
            r?;
        }
        let admin: Vec<usize> = plan.admin_steps().map(|s| s.index).collect();
        if !admin.is_empty() {
            let signed = signed.ok_or_else(|| {
                InstallError::Helper("admin steps need the signed manifest".into())
            })?;
            let entries = self.admin.apply(signed, ctx, &admin)?;
            journal.entries.extend(entries);
            journal.save(journal_path)?;
        }
        Ok(())
    }

    /// Undoes all steps of a journal and deletes it. Individual errors
    /// do not stop the uninstallation; they go into the report.
    pub fn uninstall(&self, journal_path: &Path) -> Result<UninstallReport> {
        let Some(journal) = Journal::load(journal_path)? else {
            return Ok(UninstallReport::default());
        };
        let warnings = self.rollback(&journal);
        Journal::delete(journal_path)?;
        Ok(UninstallReport {
            undone: journal.entries.len(),
            warnings,
        })
    }
}
