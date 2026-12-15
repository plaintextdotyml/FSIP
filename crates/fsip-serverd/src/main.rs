//! `fsip-serverd`: the FSIP server as a ready-made program.
//!
//! ```text
//! fsip-serverd setup                 # wizard: configuration + service
//! fsip-serverd check  -c file.toml   # check everything
//! fsip-serverd run    -c file.toml   # start (default)
//! fsip-serverd status -c file.toml   # is it running? ready?
//! ```
//!
//! The same program for all modes: single server (SQLite, ACME),
//! multiple instances behind a load balancer (Postgres, Redis) and Kubernetes
//! (object storage, CDN, metrics). See `docs/server-operations.md`.
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod admincmd;
mod certinfo;
mod check;
mod cli;
mod lang;
mod precompress;
mod run;
mod service;
mod setup;
mod status;
mod upgrade;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use cli::{Cli, Cmd, ServiceAction};
use fsip_server::daemon::DaemonConfig;
use lang::Lang;

fn load(path: Option<&Path>) -> Result<DaemonConfig, String> {
    DaemonConfig::load_layered(path, std::env::vars()).map_err(|e| {
        let hint = if path.is_none() {
            " (keine Konfigurationsdatei: --config <datei> oder FSIP_SERVERD_CONFIG; \
             Einrichtung mit `fsip-serverd setup`)"
        } else {
            ""
        };
        format!("configuration: {e}{hint}")
    })
}

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("fsip-serverd: {msg}");
    ExitCode::FAILURE
}

/// Starts the server with the command line options (Windows service).
#[cfg(windows)]
pub(crate) fn run_from_args(trigger: run::shutdown::Trigger) -> Result<(), String> {
    let cli = Cli::try_parse().map_err(|e| e.to_string())?;
    let cfg = load(cli.config.as_deref())?;
    serve(cfg, trigger)
}

fn serve(cfg: DaemonConfig, trigger: run::shutdown::Trigger) -> Result<(), String> {
    let _log = run::logging::init(&cfg);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("fsip-serverd")
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(run::run(cfg, trigger)).map_err(|e| {
        tracing::error!(error = %e, "start failed");
        e.to_string()
    })
}

fn block_on<F: std::future::Future>(f: F) -> Result<F::Output, String> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map(|rt| rt.block_on(f))
        .map_err(|e| e.to_string())
}

fn cmd_setup(args: &setup::SetupArgs, lang: Lang, config: Option<PathBuf>) -> ExitCode {
    let mut term = setup::ask::Terminal {
        german: lang == Lang::De,
    };
    let mut defaults = setup::ask::Defaults;
    let ask: &mut dyn setup::ask::Ask = if args.non_interactive {
        &mut defaults
    } else {
        println!(
            "{}\n",
            lang.t(
                "FSIP-Server einrichten – Enter übernimmt den Vorschlag in [Klammern].",
                "Set up the FSIP server – press Enter to accept the suggestion in [brackets]."
            )
        );
        &mut term
    };
    match setup::run(args, ask, lang, config) {
        Ok(o) => {
            println!(
                "\n{} {}",
                lang.t("Geschrieben:", "Written:"),
                o.config.display()
            );
            for f in &o.files {
                println!("             {}", f.display());
            }
            for s in &o.service_steps {
                println!("  ✓ {s}");
            }
            if let Some(p) = &o.pairing {
                println!(
                    "\n{}\n\n    {}\n\n{} {}",
                    lang.t(
                        "Kopplungscode für FSIP Studio (einmalig, nicht weitergeben):",
                        "Pairing code for FSIP Studio (single use, keep it private):"
                    ),
                    p.code,
                    lang.t("Gültig bis", "Valid until"),
                    p.expires
                );
            }
            println!("\n{}", lang.t("Nächste Schritte:", "Next steps:"));
            for (i, n) in o.next.iter().enumerate() {
                println!("  {}. {n}", i + 1);
            }
            ExitCode::SUCCESS
        }
        Err(e) => fail(e),
    }
}

fn cmd_service(action: &ServiceAction, config: Option<&Path>, lang: Lang) -> ExitCode {
    let Some(kind) = service::Kind::current() else {
        return fail(lang.t(
            "kein unterstütztes Dienstsystem",
            "no supported service manager",
        ));
    };
    if let ServiceAction::Uninstall = action {
        return match service::uninstall(kind) {
            Ok(steps) => {
                steps.iter().for_each(|s| println!("✓ {s}"));
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        };
    }
    let Some(path) = config else {
        return fail(lang.t("--config <datei> fehlt", "--config <file> missing"));
    };
    let cfg = match load(Some(path)) {
        Ok(c) => c,
        Err(e) => return fail(e),
    };
    let spec = service::spec_from_config(&cfg, path, "fsip");
    match action {
        ServiceAction::Show => {
            print!("{}", service::render(kind, &spec));
            ExitCode::SUCCESS
        }
        _ => match service::install(kind, &spec) {
            Ok(steps) => {
                steps.iter().for_each(|s| println!("✓ {s}"));
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let lang = cli.lang.unwrap_or_else(Lang::detect);
    let cfg_path = cli.config.clone();
    match cli.cmd {
        None | Some(Cmd::Run) => match load(cfg_path.as_deref()) {
            Ok(cfg) => match serve(cfg, run::shutdown::Trigger::default()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => fail(e),
            },
            Err(e) => fail(e),
        },
        Some(Cmd::Setup(args)) => cmd_setup(&args, lang, cfg_path),
        Some(Cmd::ConfigUpgrade { check }) => {
            let Some(path) = cfg_path.as_deref() else {
                return fail("--config missing");
            };
            match upgrade::upgrade_file(path, check) {
                Ok(u) if u.added.is_empty() => {
                    println!("@noop");
                    ExitCode::SUCCESS
                }
                Ok(u) => {
                    for k in &u.added {
                        println!("@added\t{k}");
                    }
                    if let Some(b) = &u.backup {
                        println!("@backup\t{}", b.display());
                    }
                    if check {
                        ExitCode::from(10)
                    } else {
                        ExitCode::SUCCESS
                    }
                }
                Err(e) => fail(e),
            }
        }
        Some(Cmd::Check) => {
            run::logging::init_simple();
            let cfg = match load(cfg_path.as_deref()) {
                Ok(c) => c,
                Err(e) => {
                    println!("[{}] config     {e}", lang.t("FEHLER", "ERROR "));
                    return ExitCode::FAILURE;
                }
            };
            match block_on(check::run(&cfg, lang)) {
                Ok(r) => {
                    print!("{}", r.render(lang));
                    if r.failed() {
                        ExitCode::FAILURE
                    } else {
                        ExitCode::SUCCESS
                    }
                }
                Err(e) => fail(e),
            }
        }
        Some(Cmd::Status { url }) => {
            let cfg = match load(cfg_path.as_deref()) {
                Ok(c) => c,
                Err(e) => return fail(e),
            };
            match block_on(status::run(&cfg, url, lang)) {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::from(3),
                Err(e) => fail(e),
            }
        }
        Some(Cmd::Precompress { dir }) => {
            let dir = match dir {
                Some(d) => d,
                None => match load(cfg_path.as_deref()).map(|c| c.static_dir) {
                    Ok(Some(d)) => d,
                    Ok(None) => return fail("static_dir missing: pass --dir"),
                    Err(e) => return fail(e),
                },
            };
            match precompress::run(&dir) {
                Ok(r) => {
                    println!(
                        "{}: {} {}, {} {}, {} {}; JSON {} → {} Bytes (br)",
                        dir.display(),
                        r.written,
                        lang.t("neu", "new"),
                        r.fresh,
                        lang.t("aktuell", "up to date"),
                        r.skipped,
                        lang.t("übersprungen", "skipped"),
                        r.bytes_in,
                        r.bytes_br
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => fail(format!("{}: {e}", dir.display())),
            }
        }
        #[cfg(feature = "s3")]
        Some(Cmd::Upload { dir }) => {
            let cfg = match load(cfg_path.as_deref()) {
                Ok(c) => c,
                Err(e) => return fail(e),
            };
            let Some(blobs) = &cfg.blobs else {
                return fail("[blobs] missing in the configuration");
            };
            let store = match blobs.build(&cfg.paths.chunks) {
                Ok(s) => s,
                Err(e) => return fail(e),
            };
            match block_on(fsip_server::blob::s3::upload_dir(store.client(), &dir)) {
                Ok(Ok(r)) => {
                    println!(
                        "{} {}, {} {}",
                        r.uploaded,
                        lang.t("hochgeladen", "uploaded"),
                        r.skipped,
                        lang.t("schon vorhanden", "already present")
                    );
                    ExitCode::SUCCESS
                }
                Ok(Err(e)) => fail(e),
                Err(e) => fail(e),
            }
        }
        Some(Cmd::Admin { action }) => {
            let cfg = match load(cfg_path.as_deref()) {
                Ok(c) => c,
                Err(e) => return fail(e),
            };
            match admincmd::run(&cfg, &action, lang) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => fail(e),
            }
        }
        Some(Cmd::Service { action }) => cmd_service(&action, cfg_path.as_deref(), lang),
        Some(Cmd::WindowsService) => windows_service(),
    }
}

#[cfg(windows)]
fn windows_service() -> ExitCode {
    match service::windows_runtime::dispatch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}

#[cfg(not(windows))]
fn windows_service() -> ExitCode {
    fail("windows-service exists only on Windows")
}
