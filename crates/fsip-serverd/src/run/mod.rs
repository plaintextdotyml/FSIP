//! `fsip-serverd run`: start the server.
//!
//! 1. Configuration (file + `FSIP_…`), logging.
//! 2. Build the server (SDK startup checks: HTTPS, root, keys …).
//! 3. Main port (HTTP/1.1 + HTTP/2, TLS per `[tls]`), optionally the ops port
//!    (`/metrics`, `/livez`, `/readyz`) and HTTP→HTTPS redirect.
//! 4. On SIGTERM/Ctrl-C: `/readyz` reports 503, after `drain_secs` no new
//!    connections, running requests until `grace_secs`.

#[cfg(feature = "acme")]
pub mod acme;
pub mod error;
pub mod listen;
pub mod logging;
pub mod metrics;
#[cfg(feature = "otel")]
pub mod otel;
pub mod probes;
pub mod recent;
pub mod redirect;
pub mod shutdown;
pub mod tls;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::middleware::from_fn_with_state;
use fsip_server::daemon::DaemonConfig;
use fsip_server::daemon::ops::TlsMode;
use tokio::sync::watch;

pub use error::RunError;
use metrics::{Bases, Metrics};
use probes::Readiness;
use tls::TlsSetup;

/// Picks the TLS kind per `[tls]`.
pub fn tls_setup(cfg: &DaemonConfig) -> Result<TlsSetup, RunError> {
    match cfg.tls.mode {
        TlsMode::Off => Ok(TlsSetup::Off),
        TlsMode::Files => {
            let (Some(c), Some(k)) = (&cfg.tls.cert_file, &cfg.tls.key_file) else {
                return Err(RunError::Tls(
                    "[tls] mode = \"files\" needs cert_file and key_file".into(),
                ));
            };
            tls::from_files(c, k)
        }
        #[cfg(feature = "acme")]
        TlsMode::Acme => acme::start(cfg),
        #[cfg(not(feature = "acme"))]
        TlsMode::Acme => Err(RunError::Tls(
            "[tls] mode = \"acme\": this program was built without feature acme".into(),
        )),
    }
}

/// Starts everything and runs until the signal.
pub async fn run(cfg: DaemonConfig, trigger: shutdown::Trigger) -> Result<(), RunError> {
    let pass = cfg.passphrase_from_env();
    let server = cfg
        .build_checked(pass.as_deref().map(String::as_str))
        .await?;
    let tls = tls_setup(&cfg)?;
    let metrics = Metrics::new(
        Bases {
            public: cfg.paths.public.clone(),
            me: cfg.paths.me.clone(),
            chunks: cfg.paths.chunks.clone(),
        },
        cfg.log.access,
    );
    let ready = Readiness::new(server.ctx.stores.clone(), metrics.clone());
    let mut app: Router = server.router();
    // Administration `admin@1` (spec §14): own port or path, never in the server manifest.
    let probe: Arc<dyn fsip_server::admin::RuntimeProbe> = recent::Probe::start();
    let admin = cfg
        .admin_state_with(&server, pass.as_deref().map(String::as_str), Some(probe))
        .map_err(|e| RunError::Admin(e.to_string()))?;
    let mut admin_port = None;
    if let Some(st) = &admin {
        // Market rules from the published manifest (change 2027-01-I).
        fsip_server::admin::publish::refresh_markets(st).await;
        if cfg.admin.renew && st.cfg.timestamp_key.is_some() {
            fsip_server::admin::renew::spawn(st.clone(), Duration::from_secs(300));
        }
        match cfg.admin.mount() {
            fsip_server::daemon::admin::AdminMount::Path(p) => {
                app = app.nest(&p, fsip_server::admin::router(st.clone()));
                tracing::info!(path = %p, "administration (admin@1) on the main port");
            }
            fsip_server::daemon::admin::AdminMount::Listen(addr) => {
                admin_port = Some((addr, fsip_server::admin::router(st.clone())));
            }
        }
    }
    if cfg.ops.probes_on_main {
        app = probes::probe_routes(ready.clone()).fallback_service(app);
    }
    let app = app.layer(from_fn_with_state(metrics.clone(), metrics::track));

    let main = error::bind(cfg.listen).await?;
    let (stop_tx, stop_rx) = watch::channel(false);
    let grace = Duration::from_secs(cfg.shutdown.grace_secs);
    let mut tasks = Vec::new();
    if let Some(addr) = cfg.ops.listen {
        let l = error::bind(addr).await?;
        let r = probes::ops_router(ready.clone(), cfg.ops.metrics);
        tasks.push(tokio::spawn(listen::serve(
            l,
            r,
            TlsSetup::Off,
            stopped(stop_rx.clone()),
            Duration::from_secs(1),
        )));
        tracing::info!(address = %addr, metrics = cfg.ops.metrics, "ops port");
    }
    if let Some((addr, router)) = admin_port {
        let l = error::bind(addr).await?;
        let admin_tls = match &cfg.admin.client_ca_file {
            Some(ca) => tls::with_client_ca(&cfg, ca)?,
            None => tls.clone(),
        };
        tasks.push(tokio::spawn(listen::serve(
            l,
            router,
            admin_tls,
            stopped(stop_rx.clone()),
            Duration::from_secs(5),
        )));
        tracing::info!(adresse = %addr, mtls = cfg.admin.client_ca_file.is_some(), "Verwaltung (admin@1)");
    }
    if let Some(addr) = cfg.tls.redirect_http {
        let l = error::bind(addr).await?;
        tasks.push(tokio::spawn(listen::serve(
            l,
            redirect::router(&cfg.public_url),
            TlsSetup::Off,
            stopped(stop_rx.clone()),
            Duration::from_secs(1),
        )));
        tracing::info!(address = %addr, "HTTP→HTTPS redirect");
    }
    tracing::info!(
        listen = %cfg.listen,
        public_url = %cfg.public_url,
        betriebsart = cfg.mode.as_str(),
        tls = ?cfg.tls.mode,
        server_id = %server.ctx.server_id.0,
        version = env!("CARGO_PKG_VERSION"),
        "fsip-serverd running"
    );
    if let Err(e) = ready.check().await {
        tracing::warn!(reason = %e, "not ready yet");
    }
    let main_task = tokio::spawn(listen::serve(
        main,
        app,
        tls,
        stopped(stop_rx.clone()),
        grace,
    ));

    let why = shutdown::signal(trigger).await;
    let drain = Duration::from_secs(cfg.shutdown.drain_secs);
    tracing::info!(reason = why, drain_s = drain.as_secs(), "shutting down");
    ready.drain();
    tokio::time::sleep(drain).await;
    let _ = stop_tx.send(true);
    let _ = main_task.await;
    for t in tasks {
        let _ = t.await;
    }
    tracing::info!("stopped");
    Ok(())
}

async fn stopped(mut rx: watch::Receiver<bool>) {
    while !*rx.borrow() {
        if rx.changed().await.is_err() {
            return;
        }
    }
}
