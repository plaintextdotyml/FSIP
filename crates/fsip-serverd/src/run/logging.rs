//! Logs to stdout: text or JSON (`[log] format`), level from `[log] level`
//! or `FSIP_LOG`. Optionally also OpenTelemetry (feature `otel`).

use fsip_server::daemon::DaemonConfig;
use fsip_server::daemon::ops::LogFormat;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{Layer, fmt};

/// Level from text.
pub fn level(s: &str) -> LevelFilter {
    match s.to_ascii_lowercase().as_str() {
        "error" => LevelFilter::ERROR,
        "warn" | "warning" => LevelFilter::WARN,
        "debug" => LevelFilter::DEBUG,
        "trace" => LevelFilter::TRACE,
        "off" => LevelFilter::OFF,
        _ => LevelFilter::INFO,
    }
}

/// Sets up logging. Holds what must live until the end (trace export).
pub fn init(cfg: &DaemonConfig) -> Guard {
    let lvl = std::env::var("FSIP_LOG")
        .ok()
        .map_or_else(|| level(&cfg.log.level), |l| level(&l));
    let fmt_layer = match cfg.log.format {
        LogFormat::Json => fmt::layer()
            .json()
            .flatten_event(true)
            .with_current_span(false)
            .with_span_list(false)
            .with_writer(std::io::stdout)
            .boxed(),
        LogFormat::Text => fmt::layer().with_writer(std::io::stdout).boxed(),
    };
    let registry = tracing_subscriber::registry()
        .with(fmt_layer.with_filter(lvl))
        .with(super::recent::layer());
    #[cfg(feature = "otel")]
    {
        let (layer, guard) = super::otel::layer(cfg);
        let _ = registry.with(layer).try_init();
        guard
    }
    #[cfg(not(feature = "otel"))]
    {
        let _ = registry.try_init();
        Guard
    }
}

/// Keep until the end.
#[cfg(not(feature = "otel"))]
#[derive(Debug)]
pub struct Guard;

#[cfg(feature = "otel")]
pub use super::otel::Guard;

/// For subcommands without a configuration: warnings only, text.
pub fn init_simple() {
    let _ = tracing_subscriber::registry()
        .with(
            fmt::layer()
                .with_writer(std::io::stderr)
                .with_filter(LevelFilter::WARN),
        )
        .try_init();
}
