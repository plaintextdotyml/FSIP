//! Prometheus metrics (text format 0.0.4), without a third-party library.
//!
//! * `fsip_http_requests_total{group,class}`: requests per area and status class
//! * `fsip_http_request_duration_seconds{group}`: time until the response headers
//! * `fsip_http_in_flight`: running requests
//! * `fsip_ready`: 1 if `/readyz` reports ready
//! * `fsip_uptime_seconds`, `fsip_build_info{version}`
//!
//! Areas (`group`): `manifest`, `pub`, `chunks`, `me`, `probe`, `other`. Paths
//! themselves are not labels (otherwise the number of series grows without bound).

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Instant;

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;

/// Areas.
pub const GROUPS: [&str; 6] = ["manifest", "pub", "chunks", "me", "probe", "other"];
const CLASSES: [&str; 5] = ["1xx", "2xx", "3xx", "4xx", "5xx"];
const BUCKETS: [f64; 12] = [
    0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

#[derive(Debug, Default)]
struct Histogram {
    buckets: [AtomicU64; BUCKETS.len()],
    count: AtomicU64,
    sum_micros: AtomicU64,
}

impl Histogram {
    fn observe(&self, secs: f64) {
        if let Some(i) = BUCKETS.iter().position(|b| secs <= *b) {
            if let Some(b) = self.buckets.get(i) {
                b.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.count.fetch_add(1, Ordering::Relaxed);
        self.sum_micros
            .fetch_add((secs * 1e6) as u64, Ordering::Relaxed);
    }
}

/// Base URLs for classification.
#[derive(Debug, Clone)]
pub struct Bases {
    /// `{pub}`.
    pub public: String,
    /// `{me}`.
    pub me: String,
    /// `{chunks}`.
    pub chunks: String,
}

/// Process counters.
#[derive(Debug)]
pub struct Metrics {
    start: Instant,
    bases: Bases,
    in_flight: AtomicI64,
    requests: [[AtomicU64; CLASSES.len()]; GROUPS.len()],
    latency: [Histogram; GROUPS.len()],
    ready: AtomicU64,
    access_log: bool,
}

impl Metrics {
    /// New counters.
    pub fn new(bases: Bases, access_log: bool) -> Arc<Self> {
        Arc::new(Self {
            start: Instant::now(),
            bases,
            in_flight: AtomicI64::new(0),
            requests: Default::default(),
            latency: Default::default(),
            ready: AtomicU64::new(0),
            access_log,
        })
    }

    /// Area of a path.
    pub fn group(&self, path: &str) -> usize {
        let starts = |base: &str| {
            let b = base.trim_end_matches('/');
            !b.is_empty() && (path == b || path.starts_with(&format!("{b}/")))
        };
        if path.starts_with("/.well-known/") {
            0
        } else if starts(&self.bases.chunks) {
            2
        } else if starts(&self.bases.me) {
            3
        } else if starts(&self.bases.public) {
            1
        } else if path == "/livez" || path == "/readyz" || path == "/metrics" {
            4
        } else {
            5
        }
    }

    /// Readiness for `fsip_ready`.
    pub fn set_ready(&self, ready: bool) {
        self.ready.store(u64::from(ready), Ordering::Relaxed);
    }

    fn record(&self, group: usize, status: u16, secs: f64) {
        let class = usize::from(status / 100).saturating_sub(1).min(4);
        if let Some(c) = self.requests.get(group).and_then(|g| g.get(class)) {
            c.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(h) = self.latency.get(group) {
            h.observe(secs);
        }
    }

    /// Text format for `/metrics`.
    pub fn render(&self) -> String {
        let mut o = String::with_capacity(4096);
        let _ = writeln!(
            o,
            "# HELP fsip_http_requests_total HTTP requests per area and status class."
        );
        let _ = writeln!(o, "# TYPE fsip_http_requests_total counter");
        for (g, name) in GROUPS.iter().enumerate() {
            for (c, class) in CLASSES.iter().enumerate() {
                let v = self.requests[g][c].load(Ordering::Relaxed);
                let _ = writeln!(
                    o,
                    "fsip_http_requests_total{{group=\"{name}\",class=\"{class}\"}} {v}"
                );
            }
        }
        let _ = writeln!(
            o,
            "# HELP fsip_http_request_duration_seconds Time until the response headers."
        );
        let _ = writeln!(o, "# TYPE fsip_http_request_duration_seconds histogram");
        for (g, name) in GROUPS.iter().enumerate() {
            let h = &self.latency[g];
            let mut cum = 0;
            for (i, b) in BUCKETS.iter().enumerate() {
                cum += h.buckets[i].load(Ordering::Relaxed);
                let _ = writeln!(
                    o,
                    "fsip_http_request_duration_seconds_bucket{{group=\"{name}\",le=\"{b}\"}} {cum}"
                );
            }
            let count = h.count.load(Ordering::Relaxed);
            let _ = writeln!(
                o,
                "fsip_http_request_duration_seconds_bucket{{group=\"{name}\",le=\"+Inf\"}} {count}"
            );
            let sum = h.sum_micros.load(Ordering::Relaxed) as f64 / 1e6;
            let _ = writeln!(
                o,
                "fsip_http_request_duration_seconds_sum{{group=\"{name}\"}} {sum}"
            );
            let _ = writeln!(
                o,
                "fsip_http_request_duration_seconds_count{{group=\"{name}\"}} {count}"
            );
        }
        let _ = writeln!(o, "# HELP fsip_http_in_flight Running requests.");
        let _ = writeln!(o, "# TYPE fsip_http_in_flight gauge");
        let _ = writeln!(
            o,
            "fsip_http_in_flight {}",
            self.in_flight.load(Ordering::Relaxed)
        );
        let _ = writeln!(
            o,
            "# HELP fsip_ready 1 if the instance should accept requests."
        );
        let _ = writeln!(o, "# TYPE fsip_ready gauge");
        let _ = writeln!(o, "fsip_ready {}", self.ready.load(Ordering::Relaxed));
        let _ = writeln!(o, "# HELP fsip_uptime_seconds Uptime of the process.");
        let _ = writeln!(o, "# TYPE fsip_uptime_seconds gauge");
        let _ = writeln!(o, "fsip_uptime_seconds {}", self.start.elapsed().as_secs());
        let _ = writeln!(o, "# HELP fsip_build_info Version of the program.");
        let _ = writeln!(o, "# TYPE fsip_build_info gauge");
        let _ = writeln!(
            o,
            "fsip_build_info{{version=\"{}\"}} 1",
            env!("CARGO_PKG_VERSION")
        );
        o
    }
}

/// Counts every request; logs it if `[log] access = true`.
/// The query (e.g. `fsip_grant`) never appears in the log.
pub async fn track(State(m): State<Arc<Metrics>>, req: Request, next: Next) -> Response {
    let started = Instant::now();
    let group = m.group(req.uri().path());
    let method = req.method().clone();
    let path = m.access_log.then(|| req.uri().path().to_owned());
    m.in_flight.fetch_add(1, Ordering::Relaxed);
    // One span per request (OpenTelemetry): method, area, status; no path,
    // no query, no account.
    let span = tracing::info_span!(
        "http",
        method = %method,
        group = GROUPS.get(group).copied().unwrap_or("other"),
        status = tracing::field::Empty
    );
    let resp = tracing::Instrument::instrument(next.run(req), span.clone()).await;
    span.record("status", resp.status().as_u16());
    m.in_flight.fetch_sub(1, Ordering::Relaxed);
    let secs = started.elapsed().as_secs_f64();
    m.record(group, resp.status().as_u16(), secs);
    if let Some(path) = path {
        tracing::info!(
            target: "access",
            method = %method,
            path = %path,
            status = resp.status().as_u16(),
            ms = (secs * 1000.0).round() as u64,
            "request"
        );
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classification_and_output() {
        let m = Metrics::new(
            Bases {
                public: "/fsip/pub".into(),
                me: "/fsip/me".into(),
                chunks: "/fsip/chunks".into(),
            },
            false,
        );
        assert_eq!(GROUPS[m.group("/.well-known/fsip.json")], "manifest");
        assert_eq!(GROUPS[m.group("/fsip/chunks/ab")], "chunks");
        assert_eq!(GROUPS[m.group("/fsip/me/session")], "me");
        assert_eq!(GROUPS[m.group("/fsip/pub/timestamp.json")], "pub");
        assert_eq!(GROUPS[m.group("/fsip/public")], "other");
        assert_eq!(GROUPS[m.group("/readyz")], "probe");
        m.record(1, 200, 0.002);
        m.record(1, 404, 20.0);
        let out = m.render();
        assert!(out.contains("fsip_http_requests_total{group=\"pub\",class=\"2xx\"} 1"));
        assert!(out.contains("fsip_http_requests_total{group=\"pub\",class=\"4xx\"} 1"));
        assert!(
            out.contains("fsip_http_request_duration_seconds_bucket{group=\"pub\",le=\"0.005\"} 1")
        );
        assert!(
            out.contains("fsip_http_request_duration_seconds_bucket{group=\"pub\",le=\"+Inf\"} 2")
        );
    }
}
