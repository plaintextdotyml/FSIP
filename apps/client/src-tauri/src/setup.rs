//! Startup: folders, language, country, policy and operating system parts.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fsip_client_core::core::OsBackends;
use fsip_client_core::db::Db;
use fsip_client_core::install::SaveDirs;
use fsip_client_core::net::http::HttpTransport;
use fsip_client_core::platform::HostPlatform;
use fsip_client_core::{ClientConfig, ClientCore};
use fsip_install::command::SystemRunner;
use fsip_install::helper::ElevatedHelper;
use fsip_install::plan::TargetOs;
use fsip_install::{AdminBridge, NoAdmin};

/// Location of the admin policy per system (writable only by admins).
pub fn policy_path() -> PathBuf {
    match TargetOs::current() {
        TargetOs::Windows => PathBuf::from("C:\\ProgramData\\FSIP\\policy.json"),
        TargetOs::Macos => PathBuf::from("/Library/Application Support/FSIP/policy.json"),
        TargetOs::Linux => PathBuf::from("/etc/fsip/policy.json"),
    }
}

/// Environment variable for a development policy (e.g. HTTP to the local demo server).
/// Only effective in debug builds; release builds read only the admin file.
pub const DEV_POLICY_ENV: &str = "FSIP_DEV_POLICY";

fn effective_policy_path() -> PathBuf {
    if cfg!(debug_assertions) {
        if let Some(p) = std::env::var_os(DEV_POLICY_ENV) {
            eprintln!(
                "FSIP client (debug): development policy {}",
                Path::new(&p).display()
            );
            return PathBuf::from(p);
        }
    }
    policy_path()
}

/// Loads the policy; if the file is missing, safe defaults apply. A broken
/// file is an error (never ignore it silently).
pub fn load_policy() -> Result<fsip_policy::Policy, String> {
    match std::fs::read(effective_policy_path()) {
        Ok(b) => fsip_policy::Policy::from_json(&b).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(fsip_policy::Policy::default()),
        Err(e) => Err(e.to_string()),
    }
}

/// Languages and country from the system settings (macOS/Windows via the
/// system APIs, Linux via `LC_ALL`/`LANG`); without a value English.
pub fn locale() -> (Vec<String>, String) {
    let mut tags: Vec<String> = Vec::new();
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(var) {
            if !v.is_empty() {
                tags.push(v);
                break;
            }
        }
    }
    if cfg!(any(target_os = "macos", windows)) || tags.is_empty() {
        tags.splice(0..0, sys_locale::get_locales());
    }
    fsip_client_core::locale::from_tags(&tags, "DE")
}

fn admin_bridge(data_dir: &Path) -> Box<dyn AdminBridge> {
    let helper = std::env::current_exe().ok().and_then(|p| {
        p.parent().map(|d| {
            d.join(if cfg!(windows) {
                "fsip-helper.exe"
            } else {
                "fsip-helper"
            })
        })
    });
    match (helper, fsip_install::platform::native()) {
        (Some(h), Some(caps)) if h.is_file() => Box::new(ElevatedHelper {
            helper: h,
            work_dir: data_dir.join("helper"),
            runner: Arc::new(SystemRunner),
            capabilities: caps,
        }),
        _ => Box::new(NoAdmin),
    }
}

/// Builds the core service.
pub fn build_core(
    data_dir: PathBuf,
    install_root: PathBuf,
) -> Result<ClientCore<HttpTransport>, String> {
    let policy = load_policy()?;
    let (languages, country) = locale();
    let cfg = ClientConfig {
        data_dir: data_dir.clone(),
        install_root,
        languages,
        country,
        client_name: format!("fsip-client/{}", env!("CARGO_PKG_VERSION")),
        host: HostPlatform::current(),
        save_dirs: SaveDirs::from_env().ok_or("home folder unknown")?,
    };
    let platform = fsip_install::platform::native().ok_or("user folders unknown")?;
    let os = OsBackends {
        secrets: fsip_auth::store::os_store_or_memory("org.fsip.client"),
        platform,
        admin: admin_bridge(&data_dir),
        browser: Box::new(fsip_auth::browser::SystemBrowser),
        files: Box::new(fsip_client_core::files::SystemFiles),
    };
    let db = Db::open(&data_dir.join("client.db")).map_err(|e| e.to_string())?;
    let transport = HttpTransport::new(Arc::new(policy.clone()), &cfg.client_name)
        .map_err(|e| e.to_string())?;
    Ok(ClientCore::new(
        cfg,
        db,
        policy,
        transport,
        fsip_client_core::clock::CoreClock::System,
        os,
    ))
}
