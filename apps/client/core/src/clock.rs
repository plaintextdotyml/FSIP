//! Clock of the core service (replaceable for tests).

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use fsip_trust::Clock;

/// Shared clock: system or adjustable.
#[derive(Debug, Clone)]
pub enum CoreClock {
    /// Computer clock.
    System,
    /// Adjustable time (tests).
    Manual(Arc<AtomicI64>),
}

impl CoreClock {
    /// Adjustable clock starting at `t`.
    pub fn manual(t: i64) -> Self {
        Self::Manual(Arc::new(AtomicI64::new(t)))
    }

    /// Advances an adjustable clock (no effect on the system clock).
    pub fn advance(&self, secs: i64) {
        if let Self::Manual(a) = self {
            a.fetch_add(secs, Ordering::SeqCst);
        }
    }
}

impl Clock for CoreClock {
    fn now_unix(&self) -> i64 {
        match self {
            Self::System => fsip_protocol::UtcTime::now_system().unix(),
            Self::Manual(a) => a.load(Ordering::SeqCst),
        }
    }
}
