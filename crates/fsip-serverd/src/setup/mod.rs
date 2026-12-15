//! `fsip-serverd setup`: setup wizard.
//!
//! Asks for mode, domain, TLS, port, directories and sign-in (or takes
//! them from flags), writes a commented configuration file, puts the
//! Keycloak template next to it if needed and prepares the service (systemd,
//! launchd, Windows). The service is only installed with `--install-service`.

pub mod answers;
pub mod ask;
pub mod defaults;
pub mod keycloak;
pub mod template;

use std::path::{Path, PathBuf};

pub use answers::SetupArgs;
use answers::{Answers, Auth, Tls};
use fsip_server::daemon::ops::Mode;

use crate::lang::Lang;
use crate::service::{self, Kind, Spec};

/// Wizard errors.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    /// File already exists.
    #[error("{0} already exists; overwrite with --force")]
    Exists(PathBuf),
    /// Write.
    #[error("{path}: {err}")]
    Io {
        /// Path.
        path: PathBuf,
        /// Error.
        err: std::io::Error,
    },
    /// Aborted.
    #[error("aborted")]
    Aborted,
    /// Service.
    #[error(transparent)]
    Service(#[from] service::ServiceError),
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> SetupError + '_ {
    move |err| SetupError::Io {
        path: path.to_owned(),
        err,
    }
}

/// What was written.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Configuration file.
    pub config: PathBuf,
    /// Further files.
    pub files: Vec<PathBuf>,
    /// Executed service steps.
    pub service_steps: Vec<String>,
    /// Hints for the next steps.
    pub next: Vec<String>,
    /// Pairing code for FSIP Studio.
    pub pairing: Option<fsip_admin::proto::PairingCodeResponse>,
}

fn spec(a: &Answers, args: &SetupArgs) -> Spec {
    let mut read_paths = vec![a.store_dir.clone()];
    if let Some(dir) = a.config_path.parent() {
        read_paths.push(dir.to_path_buf());
    }
    let write_paths = if a.admin.is_some() && !a.store_dir.starts_with(&a.data_dir) {
        vec![a.store_dir.clone()]
    } else {
        Vec::new()
    };
    Spec {
        write_paths,
        binary: args
            .binary
            .clone()
            .unwrap_or_else(|| defaults::places().binary),
        config: a.config_path.clone(),
        data_dir: a.data_dir.clone(),
        read_paths,
        user: args.user.clone(),
        low_port: a.listen.port() < 1024,
        env_file: a.config_path.parent().map(|d| d.join("fsip-serverd.env")),
        stop_timeout_secs: 45,
    }
}

fn service_file_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Systemd => "fsip-serverd.service",
        Kind::Launchd => "org.fsip.serverd.plist",
        Kind::Windows => "install-service.ps1",
    }
}

/// Runs the wizard (no output except the questions).
pub fn run(
    args: &SetupArgs,
    ask: &mut dyn ask::Ask,
    lang: Lang,
    config: Option<PathBuf>,
) -> Result<Outcome, SetupError> {
    let places = defaults::places();
    let a = answers::gather(args, ask, lang, &places, config);
    if a.config_path.exists() && !args.force {
        return Err(SetupError::Exists(a.config_path.clone()));
    }
    if !args.non_interactive
        && !ask.yes(
            &format!(
                "{} {}?",
                lang.t("Konfiguration schreiben nach", "Write configuration to"),
                a.config_path.display()
            ),
            true,
        )
    {
        return Err(SetupError::Aborted);
    }
    let dir = a
        .config_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    if !dir.as_os_str().is_empty() {
        std::fs::create_dir_all(&dir).map_err(io(&dir))?;
    }
    std::fs::create_dir_all(&a.data_dir).map_err(io(&a.data_dir))?;
    let text = template::render(&a, lang);
    std::fs::write(&a.config_path, &text).map_err(io(&a.config_path))?;
    restrict(&a.config_path);
    let mut out = Outcome {
        config: a.config_path.clone(),
        ..Outcome::default()
    };
    if let Auth::Keycloak(issuer) = &a.auth {
        let d = keycloak::write(&dir, &a.public_url, issuer, lang).map_err(io(&dir))?;
        out.files.push(d);
    }
    if let Some(kind) = a.service {
        let spec = spec(&a, args);
        let file = dir.join(service_file_name(kind));
        std::fs::write(&file, service::render(kind, &spec)).map_err(io(&file))?;
        out.files.push(file);
        if args.install_service {
            out.service_steps = service::install(kind, &spec)?;
        }
    }
    if let Some(ad) = &a.admin {
        if !ad.timestamp_key.exists() {
            let kp = fsip_trust::KeyPair::generate();
            let bytes = match std::env::var(fsip_server::daemon::DEFAULT_PASSPHRASE_ENV)
                .ok()
                .filter(|p| !p.is_empty())
            {
                Some(pass) => fsip_keyfile::KeyFile::seal(
                    "timestamp",
                    &kp,
                    &pass,
                    fsip_keyfile::KdfParams::default(),
                )
                .and_then(|f| f.to_json())
                .map_err(|e| SetupError::Io {
                    path: ad.timestamp_key.clone(),
                    err: std::io::Error::other(e.to_string()),
                })?,
                None => hex::encode(*kp.secret_bytes()).into_bytes(),
            };
            crate::admincmd::write_private(&ad.timestamp_key, &bytes).map_err(|e| {
                SetupError::Io {
                    path: ad.timestamp_key.clone(),
                    err: std::io::Error::other(e),
                }
            })?;
            out.files.push(ad.timestamp_key.clone());
        }
        out.pairing = pairing_code(&a.config_path);
    }
    out.next = next_steps(&a, args, lang, out.pairing.as_ref());
    Ok(out)
}

/// Issues a pairing code if the state is already reachable (SQLite).
/// Not as root: the database would then belong to root and the service could not
/// write it (then later `fsip-serverd admin pair` as the service user).
fn pairing_code(config: &Path) -> Option<fsip_admin::proto::PairingCodeResponse> {
    let as_root = std::env::var_os("SUDO_USER").is_some()
        || ["USER", "LOGNAME"]
            .iter()
            .any(|k| std::env::var(k).is_ok_and(|v| v == "root"));
    if as_root && cfg!(unix) {
        return None;
    }
    let cfg = fsip_server::daemon::DaemonConfig::load(config).ok()?;
    let stores = cfg.state.build(&cfg.database).ok()?.stores;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    let code = fsip_server::admin::manage::issue_pairing_code(
        &stores,
        now,
        fsip_admin::Role::Owner,
        &[],
        15,
        "setup",
    )
    .ok()?;
    let _ = fsip_server::admin::manage::audit_local(
        &stores,
        now,
        "pairing.create",
        "",
        &format!("wizard, valid until {}", code.expires),
    );
    Some(code)
}

#[cfg(unix)]
fn restrict(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o640));
}

#[cfg(not(unix))]
fn restrict(_: &Path) {}

fn next_steps(
    a: &Answers,
    args: &SetupArgs,
    lang: Lang,
    pairing: Option<&fsip_admin::proto::PairingCodeResponse>,
) -> Vec<String> {
    let cfg = a.config_path.display();
    let mut n = Vec::new();
    if a.business {
        n.push(lang.t(
            "Gewerblich: Impressum ist Pflicht (§ 5 DDG) – Name, Anschrift und E-Mail in FSIP Studio unter Store → Impressum eintragen; ohne diese Angaben sperren Clients Käufe.",
            "Business: provider details are mandatory (§ 5 DDG in Germany) – enter name, address and email in FSIP Studio under Store → Legal; clients block purchases without them.",
        ).to_owned());
    } else {
        n.push(lang.t(
            "Privat: Ein Impressum kann trotzdem nötig sein, sobald das Angebot nicht rein persönlich ist (z. B. Werbung, Spenden, Verein). Im Zweifel in FSIP Studio ausfüllen.",
            "Private: provider details may still be required once the offer is not purely personal (e.g. ads, donations, club). If in doubt, fill them in in FSIP Studio.",
        ).to_owned());
    }
    if let Some(ad) = &a.admin {
        match pairing {
            Some(p) => n.push(format!(
                "{} {}  {}: {}  ({} {})",
                lang.t(
                    "FSIP Studio → Server verbinden: Adresse",
                    "FSIP Studio → Connect server: address"
                ),
                ad.url,
                lang.t("Kopplungscode", "pairing code"),
                p.code,
                lang.t("gültig bis", "valid until"),
                p.expires
            )),
            None => n.push(format!(
                "{} {}  ({})",
                lang.t(
                    "FSIP Studio → Server verbinden: Adresse",
                    "FSIP Studio → Connect server: address"
                ),
                ad.url,
                lang.t(
                    "Kopplungscode nach dem Start mit `fsip-serverd admin pair` ausgeben",
                    "issue a pairing code with `fsip-serverd admin pair` once running"
                )
            )),
        }
    }
    if a.admin.is_none() && !a.store_dir.join(".well-known/fsip.json").exists() {
        n.push(format!(
            "{} {}",
            lang.t(
                "Store veröffentlichen: fsip publish --out",
                "Publish the store: fsip publish --out"
            ),
            a.store_dir.display()
        ));
    }
    n.push(format!("fsip-serverd precompress --config {cfg}"));
    if let Some(k) = &a.entitlements_key {
        if !k.exists() {
            n.push(format!(
                "{} {}",
                lang.t(
                    "Schlüssel exportieren: fsip keys export --role entitlements --out",
                    "Export the key: fsip keys export --role entitlements --out"
                ),
                k.display()
            ));
        }
    }
    let missing_url = [&a.postgres_url_file, &a.redis_url_file]
        .iter()
        .any(|f| f.as_ref().is_some_and(|p| !p.exists()));
    if a.mode != Mode::Single && missing_url {
        n.push(lang.t(
            "Postgres-/Redis-Adressen in die genannten Dateien schreiben (postgres://…, redis://…)",
            "Write the Postgres/Redis URLs into the files named in the config",
        ).to_owned());
    }
    if matches!(a.tls, Tls::Proxy(_)) {
        n.push(lang.t(
            "Load Balancer einrichten: Beispiele in deploy/lb/ (nginx.conf, haproxy.cfg, Caddyfile)",
            "Configure the load balancer: examples in deploy/lb/",
        ).to_owned());
    }
    n.push(format!("fsip-serverd check --config {cfg}"));
    match (a.service, args.install_service) {
        (Some(_), true) => n.push("fsip-serverd status".into()),
        (Some(k), false) => n.push(format!(
            "{}: sudo fsip-serverd service install --config {cfg} ({k:?})",
            lang.t("Dienst einrichten", "Install the service")
        )),
        (None, _) => n.push(format!("fsip-serverd run --config {cfg}")),
    }
    if a.mode == Mode::Cloud {
        n.push(lang.t(
            "Kubernetes: Helm-Chart deploy/helm/fsip-server (Werte aus dieser Datei übernehmen)",
            "Kubernetes: Helm chart deploy/helm/fsip-server (copy values from this file)",
        ).to_owned());
    }
    n
}
