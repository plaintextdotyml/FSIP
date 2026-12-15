//! Runtime details for `GET {admin}/status`: version, uptime, memory and
//! the most recent warnings and errors from the log (ring buffer, in memory only).
//!
//! By principle the logs contain no tokens, keys or query parameters;
//! the buffer takes exactly these lines and nothing more.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use fsip_admin::proto::{LogLine, RuntimeStatus};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;

/// Maximum number of remembered lines.
pub const KEEP: usize = 20;
/// Maximum length of a line.
const MAX_LINE: usize = 400;

/// Ring buffer of the most recent warnings and errors.
#[derive(Debug, Default)]
pub struct Recent {
    lines: Mutex<VecDeque<LogLine>>,
}

impl Recent {
    /// New line; the oldest drops out.
    pub fn push(&self, line: LogLine) {
        if let Ok(mut l) = self.lines.lock() {
            if l.len() >= KEEP {
                l.pop_front();
            }
            l.push_back(line);
        }
    }

    /// Copy, oldest first.
    pub fn snapshot(&self) -> Vec<LogLine> {
        self.lines
            .lock()
            .map(|l| l.iter().cloned().collect())
            .unwrap_or_default()
    }
}

fn global() -> &'static Arc<Recent> {
    static G: OnceLock<Arc<Recent>> = OnceLock::new();
    G.get_or_init(|| Arc::new(Recent::default()))
}

/// Tracing layer that writes warnings and errors to the global buffer.
pub fn layer() -> RecentLayer {
    RecentLayer(global().clone())
}

/// See [`layer`].
#[derive(Debug)]
pub struct RecentLayer(Arc<Recent>);

#[derive(Default)]
struct Fields {
    message: String,
    rest: String,
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.rest, " {}={value:?}", field.name());
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            let _ = write!(self.rest, " {}={value}", field.name());
        }
    }
}

impl<S: Subscriber> Layer<S> for RecentLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let lvl = *event.metadata().level();
        if lvl > Level::WARN {
            return;
        }
        let mut f = Fields::default();
        event.record(&mut f);
        let mut message = format!("{}{}", f.message, f.rest);
        if message.len() > MAX_LINE {
            let mut cut = MAX_LINE;
            while !message.is_char_boundary(cut) {
                cut -= 1;
            }
            message.truncate(cut);
            message.push('…');
        }
        let time = time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default();
        self.0.push(LogLine {
            time,
            level: if lvl == Level::ERROR { "error" } else { "warn" }.into(),
            message,
        });
    }
}

/// Runtime details of this process.
#[derive(Debug)]
pub struct Probe {
    started: Instant,
}

impl Probe {
    /// Counted from now on.
    pub fn start() -> Arc<Self> {
        Arc::new(Self {
            started: Instant::now(),
        })
    }
}

/// Memory in use (Linux: `VmRSS` from `/proc/self/status`).
fn memory_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    rss_from_status(&text)
}

fn rss_from_status(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line
        .trim_start_matches("VmRSS:")
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    kb.checked_mul(1024)
}

impl fsip_server::admin::RuntimeProbe for Probe {
    fn status(&self) -> RuntimeStatus {
        RuntimeStatus {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            uptime_secs: Some(self.started.elapsed().as_secs()),
            memory_bytes: memory_bytes(),
            recent: global().snapshot(),
            storage: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_keeps_the_latest() {
        let r = Recent::default();
        for i in 0..(KEEP + 5) {
            r.push(LogLine {
                time: String::new(),
                level: "warn".into(),
                message: i.to_string(),
            });
        }
        let s = r.snapshot();
        assert_eq!(s.len(), KEEP);
        assert_eq!(s[0].message, "5");
        assert_eq!(s[KEEP - 1].message, (KEEP + 4).to_string());
    }

    #[test]
    fn parse_rss() {
        let t = "Name:\tx\nVmRSS:\t   14336 kB\nThreads: 4\n";
        assert_eq!(rss_from_status(t), Some(14336 * 1024));
        assert_eq!(rss_from_status("Name: x"), None);
    }

    #[test]
    fn layer_takes_only_warnings_and_errors() {
        use tracing_subscriber::layer::SubscriberExt;
        let buf = Arc::new(Recent::default());
        let sub = tracing_subscriber::registry().with(RecentLayer(buf.clone()));
        tracing::subscriber::with_default(sub, || {
            tracing::info!("no");
            tracing::warn!(port = 443, "in use");
            tracing::error!("broken");
        });
        let s = buf.snapshot();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].message, "in use port=443");
        assert_eq!(s[1].level, "error");
    }
}
