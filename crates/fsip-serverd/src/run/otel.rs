//! OpenTelemetry tracing via OTLP/HTTP (feature `otel`). Active when
//! `[otel] endpoint` is set; every request becomes a span (method, area,
//! status), without query, token or account.

use fsip_server::daemon::DaemonConfig;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_otlp::{WithExportConfig, WithHttpConfig};
use opentelemetry_sdk::trace::SdkTracerProvider;
use tracing_subscriber::Layer;
use tracing_subscriber::registry::LookupSpan;

/// Holds the exporter; open spans are sent on shutdown.
#[derive(Debug)]
pub struct Guard(Option<SdkTracerProvider>);

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = p.shutdown();
        }
    }
}

/// Layer for `tracing` (or none if no endpoint is configured).
pub fn layer<S>(cfg: &DaemonConfig) -> (Option<Box<dyn Layer<S> + Send + Sync>>, Guard)
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a> + Send + Sync,
{
    let Some(endpoint) = cfg.otel.endpoint.clone() else {
        return (None, Guard(None));
    };
    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .with_http_client(reqwest::Client::new())
        .with_endpoint(format!("{}/v1/traces", endpoint.trim_end_matches('/')))
        .build();
    let exporter = match exporter {
        Ok(e) => e,
        Err(e) => {
            eprintln!("OpenTelemetry: {e}; tracing off");
            return (None, Guard(None));
        }
    };
    let name = cfg
        .otel
        .service_name
        .clone()
        .unwrap_or_else(|| "fsip-serverd".into());
    let provider = SdkTracerProvider::builder()
        .with_batch_exporter(exporter)
        .with_resource(
            opentelemetry_sdk::Resource::builder()
                .with_service_name(name)
                .build(),
        )
        .build();
    let tracer = provider.tracer("fsip-serverd");
    let layer = tracing_opentelemetry::layer().with_tracer(tracer).boxed();
    (Some(layer), Guard(Some(provider)))
}
