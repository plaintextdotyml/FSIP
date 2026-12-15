//! Shutdown signals: Ctrl-C everywhere, SIGTERM on Unix (systemd, Kubernetes,
//! Docker), service control on Windows via [`Trigger`].

use std::sync::Arc;

use tokio::sync::Notify;

/// Trigger that others (Windows service, tests) can pull too.
#[derive(Debug, Clone, Default)]
pub struct Trigger(Arc<Notify>);

impl Trigger {
    /// Initiates shutdown.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn fire(&self) {
        self.0.notify_waiters();
        self.0.notify_one();
    }

    /// Waits for the trigger.
    pub async fn wait(&self) {
        self.0.notified().await;
    }
}

/// Waits for Ctrl-C, SIGTERM or the trigger. Returns the reason.
pub async fn signal(trigger: Trigger) -> &'static str {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => "Ctrl-C",
        () = term => "SIGTERM",
        () = trigger.wait() => "service control",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn trigger_finishes() {
        let t = Trigger::default();
        let waiting = tokio::spawn(signal(t.clone()));
        tokio::task::yield_now().await;
        t.fire();
        assert_eq!(waiting.await.unwrap(), "service control");
    }
}
