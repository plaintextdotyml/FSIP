//! Secured time per server (spec §4).
//!
//! 1. Per server, the highest signed `server_time` and the highest local clock
//!    time ever seen are stored.
//! 2. "Now" is the maximum of the local clock, the highest server time and the highest
//!    local time.
//! 3. If the local clock is more than 5 minutes behind the highest local time ever
//!    seen, the clock counts as turned back: `offline_until` counts as
//!    expired until checked online again.
//! 4. If the local clock differs from the server time by more than 5 minutes, a
//!    notice is given. If the `server_time` of a freshly verified timestamp is below the
//!    highest local time, the latter is reset to it.

use fsip_protocol::UtcTime;
use fsip_protocol::limits::CLOCK_TOLERANCE_SECONDS;
use serde::{Deserialize, Serialize};

/// Source of the local time (replaceable for tests).
pub trait Clock {
    /// Unix seconds of the local clock.
    fn now_unix(&self) -> i64;
}

/// System clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix(&self) -> i64 {
        UtcTime::now_system().unix()
    }
}

/// Fixed clock for tests and tools.
#[derive(Debug, Clone, Copy)]
pub struct FixedClock(pub i64);

impl Clock for FixedClock {
    fn now_unix(&self) -> i64 {
        self.0
    }
}

/// Persistent time state of a server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeState {
    /// Highest signed server time.
    pub max_server_time: Option<i64>,
    /// Highest local time ever seen.
    pub max_local_time: Option<i64>,
    /// Clock turned back detected, not yet confirmed online.
    pub rollback_pending: bool,
}

/// Result of a time determination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecureNow {
    /// Secured "now".
    pub now: UtcTime,
    /// Clock was turned back; `offline_until` counts as expired.
    pub clock_rolled_back: bool,
}

/// Notice after accepting a server time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerTimeReport {
    /// Local clock is off by more than 5 minutes (show a system clock notice).
    pub skew_warning: bool,
    /// Highest local time was reset to the server time.
    pub local_max_reset: bool,
}

impl TimeState {
    /// Secured time without changing state.
    pub fn peek(&self, local: i64) -> SecureNow {
        let max_local = self.max_local_time.unwrap_or(local);
        let rolled_back = self.rollback_pending || local < max_local - CLOCK_TOLERANCE_SECONDS;
        let now = local
            .max(self.max_server_time.unwrap_or(local))
            .max(max_local);
        SecureNow {
            now: UtcTime::from_unix(now).unwrap_or_else(UtcTime::now_system),
            clock_rolled_back: rolled_back,
        }
    }

    /// Secured time; records the local time and a detected turn-back.
    pub fn observe(&mut self, local: i64) -> SecureNow {
        let res = self.peek(local);
        if res.clock_rolled_back {
            self.rollback_pending = true;
        }
        if self.max_local_time.is_none_or(|m| local > m) {
            self.max_local_time = Some(local);
        }
        res
    }

    /// Accepts the `server_time` of a freshly verified, valid timestamp.
    /// Clears a detected turn-back (verified online).
    pub fn accept_server_time(&mut self, server_time: UtcTime, local: i64) -> ServerTimeReport {
        let st = server_time.unix();
        let mut local_max_reset = false;
        if let Some(m) = self.max_local_time {
            if st < m {
                self.max_local_time = Some(st);
                local_max_reset = true;
            }
        }
        if self.max_server_time.is_none_or(|m| st > m) {
            self.max_server_time = Some(st);
        }
        self.rollback_pending = false;
        ServerTimeReport {
            skew_warning: (local - st).abs() > CLOCK_TOLERANCE_SECONDS,
            local_max_reset,
        }
    }
}

/// Is an `offline_until` still valid? Never after a detected turn-back (spec §4).
pub fn offline_valid(offline_until: UtcTime, now: &SecureNow) -> bool {
    !now.clock_rolled_back && now.now < offline_until
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_800_000_000;

    #[test]
    fn now_is_maximum() {
        let mut s = TimeState::default();
        s.accept_server_time(UtcTime::from_unix(T0 + 100).unwrap(), T0);
        assert_eq!(s.peek(T0).now.unix(), T0 + 100);
        assert_eq!(s.peek(T0 + 200).now.unix(), T0 + 200);
    }

    #[test]
    fn rollback_detected_and_cleared_online() {
        let mut s = TimeState::default();
        s.observe(T0);
        assert!(
            !s.observe(T0 - 60).clock_rolled_back,
            "1 minute is tolerance"
        );
        let r = s.observe(T0 - 3600);
        assert!(r.clock_rolled_back);
        assert_eq!(r.now.unix(), T0);
        assert!(!offline_valid(UtcTime::from_unix(T0 + 10_000).unwrap(), &r));
        // stays until verified online
        assert!(s.observe(T0 + 10).clock_rolled_back);
        s.accept_server_time(UtcTime::from_unix(T0 + 10).unwrap(), T0 + 10);
        assert!(!s.observe(T0 + 11).clock_rolled_back);
    }

    #[test]
    fn wrong_clock_does_not_lock_forever() {
        let mut s = TimeState::default();
        // clock was one year ahead
        s.observe(T0 + 31_536_000);
        // now correct, server confirms T0
        let rep = s.accept_server_time(UtcTime::from_unix(T0).unwrap(), T0);
        assert!(rep.local_max_reset);
        let now = s.observe(T0 + 5);
        assert!(!now.clock_rolled_back);
        assert_eq!(now.now.unix(), T0 + 5);
    }

    #[test]
    fn skew_warning() {
        let mut s = TimeState::default();
        assert!(
            s.accept_server_time(UtcTime::from_unix(T0).unwrap(), T0 + 600)
                .skew_warning
        );
        assert!(
            !s.accept_server_time(UtcTime::from_unix(T0).unwrap(), T0 + 60)
                .skew_warning
        );
    }
}
