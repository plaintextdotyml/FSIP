//! Install helper with admin rights (client guide §1).
//!
//! The helper is a separate program (`fsip-helper`) that is started with elevated
//! rights only when needed. It
//!
//! 1. builds the root chain itself from `root/1.json` (hash = server ID),
//! 2. verifies the manifest head itself (role `targets`, delegation, structural rules),
//! 3. re-plans the steps itself and executes **only** admin steps from this
//!    manifest (positions, no free-form commands or paths),
//! 4. first checks the hash of every file a step refers to (program,
//!    driver) against the hash-bound manifest parts,
//! 5. accepts only typed admin actions with its own name for undo.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use fsip_delivery::parts::{InstallPlan, verify_part};
use fsip_delivery::repair::{FileCheck, check_file};
use fsip_protocol::{Envelope, PayloadKind, ReleaseManifest, ServerId, Sha256Hash, payload_type};
use fsip_trust::{ReleaseBinding, TrustedRoot, verify_envelope, verify_release_manifest};
use serde::{Deserialize, Serialize};

use crate::command::{Cmd, CommandRunner};
use crate::error::{InstallError, Result};
use crate::installer::{AdminBridge, SignedRelease};
use crate::journal::{JournalEntry, Undo};
use crate::plan::{Action, PlannedStep, StepContext, TargetOs, plan_steps};
use crate::platform::Platform;

fn b64(v: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(v)
}

fn unb64(s: &str) -> Result<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|_| InstallError::Helper("invalid Base64".into()))
}

/// Request to the helper (JSON file).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum HelperRequest {
    /// Execute admin steps.
    Apply {
        /// Server-ID.
        server_id: ServerId,
        /// Root chain, Base64.
        root_chain: Vec<String>,
        /// Manifest head, Base64.
        manifest: String,
        /// Manifest parts, Base64.
        parts: Vec<String>,
        /// Context (install folder, names).
        ctx: Box<StepContext>,
        /// Positions in `install_steps`.
        indices: Vec<usize>,
    },
    /// Undo admin entries.
    Undo {
        /// Entries.
        entries: Vec<JournalEntry>,
    },
}

impl HelperRequest {
    /// Request to execute.
    pub fn apply(signed: &SignedRelease, ctx: &StepContext, indices: &[usize]) -> Self {
        Self::Apply {
            server_id: signed.server_id,
            root_chain: signed.root_chain.iter().map(|r| b64(r)).collect(),
            manifest: b64(&signed.manifest),
            parts: signed.parts.iter().map(|p| b64(p)).collect(),
            ctx: Box::new(ctx.clone()),
            indices: indices.to_vec(),
        }
    }
}

/// Helper response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperResponse {
    /// Success.
    pub ok: bool,
    /// Executed entries (also on partial success, so nothing is lost).
    pub entries: Vec<JournalEntry>,
    /// Error message.
    pub error: Option<String>,
}

/// Helper settings (only from an admin file, never from the caller).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HelperConfig {
    /// Install folders must be below one of these roots (empty = any).
    pub allowed_install_roots: Vec<PathBuf>,
    /// System-Policy (z. B. `denied_steps`).
    pub policy: fsip_policy::Policy,
}

impl HelperConfig {
    /// Default location of the configuration per system.
    pub fn default_path() -> PathBuf {
        match TargetOs::current() {
            TargetOs::Windows => PathBuf::from("C:\\ProgramData\\FSIP\\helper.json"),
            TargetOs::Macos => PathBuf::from("/Library/Application Support/FSIP/helper.json"),
            TargetOs::Linux => PathBuf::from("/etc/fsip/helper.json"),
        }
    }

    /// Loads the file; if it is missing, the defaults apply.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read(path) {
            Ok(b) => Ok(serde_json::from_slice(&b)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(InstallError::io(format!("read {}", path.display()), e)),
        }
    }
}

/// Verifies the signed material and returns the allowed admin steps.
pub fn verify_apply(
    server_id: &ServerId,
    root_chain: &[Vec<u8>],
    manifest_file: &[u8],
    parts: &[Vec<u8>],
    ctx: &StepContext,
    indices: &[usize],
    cfg: &HelperConfig,
) -> Result<Vec<PlannedStep>> {
    let (first, rest) = root_chain
        .split_first()
        .ok_or_else(|| InstallError::Helper("root/1.json missing".into()))?;
    let root =
        TrustedRoot::bootstrap(first, server_id)?.update_chain(rest.iter().map(Vec::as_slice))?;
    if ctx.server_id != *server_id {
        return Err(InstallError::Helper(
            "context names a different server ID".into(),
        ));
    }
    // Binding from the signed content itself; verify_release_manifest checks
    // signature, delegation and structural rules again.
    let env = Envelope::from_slice(manifest_file).map_err(fsip_trust::TrustError::from)?;
    let keys = root.role_for(PayloadKind::Manifest)?;
    let payload = verify_envelope(&env, payload_type::MANIFEST, &keys)?;
    let head: ReleaseManifest = serde_json::from_slice(&payload)?;
    let binding = ReleaseBinding {
        item: head.item.clone(),
        seq: head.seq,
        os: head.target.os.clone(),
        arch: head.target.arch.clone(),
        manifest_hash: Sha256Hash::of(manifest_file),
    };
    let manifest = verify_release_manifest(&root, manifest_file, &binding)?.manifest;
    check_install_dir(&ctx.install_dir, cfg)?;
    let plan = plan_steps(&manifest, ctx, &cfg.policy)?;
    let mut selected = Vec::new();
    for i in indices {
        let s = plan
            .steps
            .iter()
            .find(|s| s.index == *i && s.admin)
            .ok_or_else(|| InstallError::Helper(format!("step {i} is not an admin step")))?;
        selected.push(s.clone());
    }
    let mut verified_parts = Vec::new();
    for bytes in parts {
        let h = Sha256Hash::of(bytes);
        let r = manifest
            .parts
            .iter()
            .find(|p| p.hash == h)
            .ok_or_else(|| InstallError::Helper("foreign manifest part".into()))?;
        verified_parts.push(verify_part(bytes, r)?);
    }
    let files = InstallPlan::from_parts(&manifest, &verified_parts)?;
    for s in &selected {
        for f in s.action.referenced_files() {
            let fp = files
                .files
                .iter()
                .find(|fp| fp.path.join_to(&ctx.install_dir) == f)
                .ok_or_else(|| {
                    InstallError::Helper(format!("{} not in the manifest", f.display()))
                })?;
            if check_file(f, fp.size, &fp.chunks)? != FileCheck::Ok {
                return Err(InstallError::Helper(format!(
                    "{} does not match the signed manifest",
                    f.display()
                )));
            }
        }
    }
    Ok(selected)
}

fn check_install_dir(dir: &Path, cfg: &HelperConfig) -> Result<()> {
    if !dir.is_absolute() {
        return Err(InstallError::Helper("install folder not absolute".into()));
    }
    if cfg.allowed_install_roots.is_empty() {
        return Ok(());
    }
    let canon = dir
        .canonicalize()
        .map_err(|e| InstallError::io("install folder", e))?;
    let ok = cfg
        .allowed_install_roots
        .iter()
        .filter_map(|r| r.canonicalize().ok())
        .any(|r| canon.starts_with(r));
    if ok {
        Ok(())
    } else {
        Err(InstallError::Helper(
            "install folder is not below an allowed root".into(),
        ))
    }
}

/// Handles a request with the admin executor `platform`.
pub fn handle(req: &HelperRequest, platform: &dyn Platform, cfg: &HelperConfig) -> HelperResponse {
    match req {
        HelperRequest::Apply {
            server_id,
            root_chain,
            manifest,
            parts,
            ctx,
            indices,
        } => {
            let mut resp = HelperResponse::default();
            let decoded = (|| -> Result<_> {
                let chain = root_chain
                    .iter()
                    .map(|s| unb64(s))
                    .collect::<Result<Vec<_>>>()?;
                let parts = parts.iter().map(|s| unb64(s)).collect::<Result<Vec<_>>>()?;
                Ok((chain, unb64(manifest)?, parts))
            })();
            let steps = decoded.and_then(|(chain, m, parts)| {
                verify_apply(server_id, &chain, &m, &parts, ctx, indices, cfg)
            });
            let steps = match steps {
                Ok(s) => s,
                Err(e) => {
                    resp.error = Some(e.to_string());
                    return resp;
                }
            };
            for s in &steps {
                if let Err(e) = platform.supports(&s.action) {
                    resp.error = Some(e.to_string());
                    return resp;
                }
            }
            for s in &steps {
                let mut undo = Vec::new();
                let r = platform.apply(s, ctx, &mut undo);
                resp.entries.push(JournalEntry {
                    index: s.index,
                    step: s.action.type_name().into(),
                    admin: true,
                    undo,
                });
                if let Err(e) = r {
                    // Roll back what was done so far, then report.
                    for entry in resp.entries.iter().rev() {
                        for u in entry.undo.iter().rev() {
                            let _ = platform.undo(u);
                        }
                    }
                    resp.entries.clear();
                    resp.error = Some(e.to_string());
                    return resp;
                }
            }
            resp.ok = true;
            resp
        }
        HelperRequest::Undo { entries } => {
            let mut errors = Vec::new();
            for e in entries.iter().rev() {
                for u in e.undo.iter().rev() {
                    if !u.needs_admin() {
                        errors.push(format!("{u:?} is not an admin action"));
                        continue;
                    }
                    if let Err(err) = platform.undo(u) {
                        errors.push(err.to_string());
                    }
                }
            }
            HelperResponse {
                ok: errors.is_empty(),
                entries: vec![],
                error: (!errors.is_empty()).then(|| errors.join("; ")),
            }
        }
    }
}

/// Bridge without a privilege change: calls [`handle`] in the same process (tests,
/// installation as an admin user).
pub struct InProcessHelper<P: Platform> {
    /// Admin executor.
    pub platform: P,
    /// Configuration.
    pub config: HelperConfig,
}

impl<P: Platform> AdminBridge for InProcessHelper<P> {
    fn supports(&self, action: &Action) -> Result<()> {
        self.platform.supports(action)
    }
    fn apply(
        &self,
        signed: &SignedRelease,
        ctx: &StepContext,
        indices: &[usize],
    ) -> Result<Vec<JournalEntry>> {
        into_result(handle(
            &HelperRequest::apply(signed, ctx, indices),
            &self.platform,
            &self.config,
        ))
    }
    fn undo(&self, entries: &[JournalEntry]) -> Result<()> {
        into_result(handle(
            &HelperRequest::Undo {
                entries: entries.to_vec(),
            },
            &self.platform,
            &self.config,
        ))
        .map(|_| ())
    }
}

fn into_result(r: HelperResponse) -> Result<Vec<JournalEntry>> {
    if r.ok {
        Ok(r.entries)
    } else {
        Err(InstallError::Helper(r.error.unwrap_or_default()))
    }
}

/// Starts `fsip-helper` with elevated rights (`pkexec`, UAC via PowerShell,
/// `osascript … with administrator privileges`) and exchanges request/response via
/// files in a private temporary folder.
pub struct ElevatedHelper {
    /// Path to the helper program (signed, installed next to the client).
    pub helper: PathBuf,
    /// Folder for request/response files (readable only by this user).
    pub work_dir: PathBuf,
    /// Program calls.
    pub runner: std::sync::Arc<dyn CommandRunner>,
    /// The system's admin executor (only for `supports`).
    pub capabilities: Box<dyn Platform>,
}

impl ElevatedHelper {
    fn elevate(&self, req: &Path, resp: &Path) -> Result<()> {
        let helper = self.helper.display().to_string();
        let (r, s) = (req.display().to_string(), resp.display().to_string());
        let cmd = match TargetOs::current() {
            TargetOs::Linux => Cmd::new("pkexec").args([helper, "--request".into(), r, "--response".into(), s]),
            TargetOs::Windows => Cmd::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Start-Process -FilePath $env:FSIP_HELPER -ArgumentList @('--request',$env:FSIP_REQ,'--response',$env:FSIP_RESP) -Verb RunAs -Wait -WindowStyle Hidden",
                ])
                .env("FSIP_HELPER", helper)
                .env("FSIP_REQ", r)
                .env("FSIP_RESP", s),
            TargetOs::Macos => Cmd::new("osascript")
                .args([
                    "-e",
                    "do shell script (quoted form of (system attribute \"FSIP_HELPER\")) & \" --request \" & (quoted form of (system attribute \"FSIP_REQ\")) & \" --response \" & (quoted form of (system attribute \"FSIP_RESP\")) with administrator privileges",
                ])
                .env("FSIP_HELPER", helper)
                .env("FSIP_REQ", r)
                .env("FSIP_RESP", s),
        };
        self.runner.run(&cmd).map(|_| ())
    }

    fn call(&self, req: &HelperRequest) -> Result<HelperResponse> {
        std::fs::create_dir_all(&self.work_dir)
            .map_err(|e| InstallError::io("helper folder", e))?;
        let n = Sha256Hash::of(serde_json::to_vec(req)?.as_slice()).to_hex();
        let short = n.get(..16).unwrap_or(&n);
        let req_path = self.work_dir.join(format!("req-{short}.json"));
        let resp_path = self.work_dir.join(format!("resp-{short}.json"));
        std::fs::write(&req_path, serde_json::to_vec(req)?)
            .map_err(|e| InstallError::io("write helper request", e))?;
        let run = self.elevate(&req_path, &resp_path);
        let _ = std::fs::remove_file(&req_path);
        run?;
        let bytes =
            std::fs::read(&resp_path).map_err(|e| InstallError::io("helper response", e))?;
        let _ = std::fs::remove_file(&resp_path);
        Ok(serde_json::from_slice(&bytes)?)
    }
}

impl AdminBridge for ElevatedHelper {
    fn supports(&self, action: &Action) -> Result<()> {
        self.capabilities.supports(action)
    }
    fn apply(
        &self,
        signed: &SignedRelease,
        ctx: &StepContext,
        indices: &[usize],
    ) -> Result<Vec<JournalEntry>> {
        into_result(self.call(&HelperRequest::apply(signed, ctx, indices))?)
    }
    fn undo(&self, entries: &[JournalEntry]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        into_result(self.call(&HelperRequest::Undo {
            entries: entries.to_vec(),
        })?)
        .map(|_| ())
    }
}

/// Checks whether an undo action belongs to a foreign object (helper for tests).
pub fn is_admin_undo(u: &Undo) -> bool {
    u.needs_admin()
}
