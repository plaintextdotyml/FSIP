//! Recent storage events for `GET {admin}/status`: errors while serving
//! (file present but unreadable) and while publishing, plus the last
//! publication. In memory only, without secrets (paths relative to the store).

use std::collections::VecDeque;
use std::sync::Mutex;

use fsip_admin::proto::{LogLine, PublishEvent};

/// Maximum number of remembered errors.
pub const KEEP: usize = 10;

/// See the module documentation.
#[derive(Debug, Default)]
pub struct StorageLog {
    errors: Mutex<VecDeque<LogLine>>,
    last_publish: Mutex<Option<PublishEvent>>,
}

impl StorageLog {
    /// Remembers an error (and writes it to the log).
    pub fn error(&self, now: i64, message: impl Into<String>) {
        let message: String = message.into();
        tracing::error!(message = %message, "storage");
        if let Ok(mut e) = self.errors.lock() {
            // The same message in a row only once (e.g. every fetch of the same file).
            if e.back().is_some_and(|l| l.message == message) {
                if let Some(l) = e.back_mut() {
                    l.time = crate::admin::rfc3339(now);
                }
                return;
            }
            if e.len() >= KEEP {
                e.pop_front();
            }
            e.push_back(LogLine {
                time: crate::admin::rfc3339(now),
                level: "error".into(),
                message,
            });
        }
    }

    /// Remembers the result of a publication.
    pub fn published(&self, now: i64, snapshot: u64, error: Option<String>) {
        if let Some(e) = &error {
            self.error(now, format!("publish: {e}"));
        }
        if let Ok(mut l) = self.last_publish.lock() {
            *l = Some(PublishEvent {
                time: crate::admin::rfc3339(now),
                ok: error.is_none(),
                snapshot,
                error,
            });
        }
    }

    /// Recent errors, oldest first.
    pub fn errors(&self) -> Vec<LogLine> {
        self.errors
            .lock()
            .map(|e| e.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Last publication.
    pub fn last_publish(&self) -> Option<PublishEvent> {
        self.last_publish.lock().ok().and_then(|l| l.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_error_without_retry() {
        let l = StorageLog::default();
        l.error(0, "a");
        l.error(1, "a");
        l.error(2, "b");
        assert_eq!(l.errors().len(), 2);
        for i in 0..20 {
            l.error(i, format!("x{i}"));
        }
        assert_eq!(l.errors().len(), KEEP);
        l.published(5, 3, Some("broken".into()));
        let p = l.last_publish().unwrap();
        assert!(!p.ok);
        assert_eq!(p.snapshot, 3);
        assert!(l.errors().last().unwrap().message.contains("broken"));
    }
}
