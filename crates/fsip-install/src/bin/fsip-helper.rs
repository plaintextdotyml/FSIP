//! `fsip-helper --request <file> --response <file>`
//!
//! Install helper with admin rights (client guide §1). Accepts only steps from a
//! release manifest whose signature it verifies itself (see `fsip_install::helper`).
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use fsip_install::command::SystemRunner;
use fsip_install::dirs::UserDirs;
use fsip_install::helper::{HelperConfig, HelperRequest, HelperResponse, handle};
use fsip_install::plan::TargetOs;
use fsip_install::platform::Platform;

fn arg(args: &[String], name: &str) -> Option<PathBuf> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
}

fn admin_platform() -> Box<dyn Platform> {
    // Admin steps write only to system locations; user folders are not used.
    let dirs = UserDirs::under_home(PathBuf::from("/nonexistent"), None, None);
    let runner = Arc::new(SystemRunner);
    match TargetOs::current() {
        TargetOs::Linux => Box::new(fsip_install::linux::LinuxPlatform::new(dirs, runner)),
        TargetOs::Windows => Box::new(fsip_install::windows::WindowsPlatform::new(dirs, runner)),
        TargetOs::Macos => Box::new(fsip_install::macos::MacPlatform::new(dirs, runner)),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (Some(req), Some(resp)) = (arg(&args, "--request"), arg(&args, "--response")) else {
        eprintln!("Usage: fsip-helper --request <file> --response <file>");
        return ExitCode::from(2);
    };
    let response = match std::fs::read(&req)
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice::<HelperRequest>(&b).map_err(|e| e.to_string()))
    {
        Ok(request) => match HelperConfig::load(&HelperConfig::default_path()) {
            Ok(cfg) => handle(&request, admin_platform().as_ref(), &cfg),
            Err(e) => HelperResponse {
                error: Some(e.to_string()),
                ..HelperResponse::default()
            },
        },
        Err(e) => HelperResponse {
            error: Some(format!("request unreadable: {e}")),
            ..HelperResponse::default()
        },
    };
    let ok = response.ok;
    match serde_json::to_vec(&response).map(|b| std::fs::write(&resp, b)) {
        Ok(Ok(())) if ok => ExitCode::SUCCESS,
        Ok(Ok(())) => ExitCode::from(1),
        _ => ExitCode::from(3),
    }
}
