//! The server's clock (replaceable for tests).

use std::sync::Arc;

use fsip_protocol::UtcTime;
pub use fsip_trust::{Clock, FixedClock, SystemClock};

/// Shared clock.
pub type SharedClock = Arc<dyn Clock + Send + Sync>;

/// System clock as a [`SharedClock`].
pub fn system() -> SharedClock {
    Arc::new(SystemClock)
}

/// "Now" as [`UtcTime`].
pub fn now(clock: &SharedClock) -> UtcTime {
    UtcTime::from_unix(clock.now_unix()).unwrap_or_else(UtcTime::now_system)
}
