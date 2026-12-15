//! Load and retries (spec §9 "Load and retries", spec §7 mirror rules):
//! parallelism per host, halving after 429/503, wait times, bandwidth, mirrors.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Maximum number of concurrent fetches across all hosts (server guide §2).
pub const GLOBAL_MAX_PARALLEL: usize = 16;
/// Upper bound of the wait time without `Retry-After` (spec §9: min(60 s, 1 s · 2^n)).
pub const BACKOFF_CAP_SECS: u64 = 60;
/// How long a mirror with a wrong hash is avoided (spec §7 rule 3).
pub const MIRROR_AVOID_SECS: u64 = 60 * 60;
/// Earliest retry of a failed higher-priority address (spec §7 rule 4).
pub const MIRROR_RETRY_SECS: u64 = 10 * 60;

/// Wait time on the n-th consecutive failure (n ≥ 1): random between 0 and
/// min(60 s, 1 s · 2^n). `rand01` is a random number in [0, 1).
pub fn backoff_secs(n: u32, rand01: f64) -> u64 {
    let cap = 1u64
        .checked_shl(n.min(16))
        .unwrap_or(u64::MAX)
        .min(BACKOFF_CAP_SECS);
    // At least 1 s so a job never restarts immediately.
    ((cap as f64) * rand01.clamp(0.0, 1.0)).round().max(1.0) as u64
}

pub use fsip_delivery::fetch::parse_retry_after;

#[derive(Debug, Clone)]
struct HostState {
    limit: usize,
    max: usize,
    /// Blocked until (Unix seconds of the core's clock).
    blocked_until: Option<i64>,
    successes: u32,
}

/// Parallelism per host: starts with `delivery.max_parallel` (default 4), halved
/// after 429/503 (not below 1), then increased again step by step.
#[derive(Debug, Default)]
pub struct HostLimiter {
    hosts: Mutex<HashMap<String, HostState>>,
}

/// How many successful fetches are needed to raise the limit by one.
const RAISE_AFTER: u32 = 32;

impl HostLimiter {
    /// Current limit for `host` (creates the entry with `max`).
    pub fn limit(&self, host: &str, max: usize) -> usize {
        let Ok(mut m) = self.hosts.lock() else {
            return 1;
        };
        let st = m.entry(host.to_owned()).or_insert(HostState {
            limit: max.max(1),
            max: max.max(1),
            blocked_until: None,
            successes: 0,
        });
        if st.max != max.max(1) {
            st.max = max.max(1);
            st.limit = st.limit.min(st.max);
        }
        st.limit.min(GLOBAL_MAX_PARALLEL)
    }

    /// 429/503: halve the limit, block the host until `now + retry_after`.
    pub fn throttled(&self, host: &str, retry_after: Option<u64>, now: i64) {
        if let Ok(mut m) = self.hosts.lock() {
            if let Some(st) = m.get_mut(host) {
                st.limit = (st.limit / 2).max(1);
                st.successes = 0;
                st.blocked_until =
                    retry_after.map(|s| now + i64::try_from(s).unwrap_or(i64::MAX / 2));
            }
        }
    }

    /// Successful fetch: increase slowly again.
    pub fn succeeded(&self, host: &str) {
        if let Ok(mut m) = self.hosts.lock() {
            if let Some(st) = m.get_mut(host) {
                st.successes += 1;
                if st.successes >= RAISE_AFTER && st.limit < st.max {
                    st.limit += 1;
                    st.successes = 0;
                }
            }
        }
    }

    /// How many seconds before the host may be requested again?
    pub fn blocked_for(&self, host: &str, now: i64) -> Option<u64> {
        let m = self.hosts.lock().ok()?;
        let until = m.get(host)?.blocked_until?;
        (until > now).then(|| u64::try_from(until - now).unwrap_or(1))
    }
}

/// Bandwidth as a token bucket (bytes/s), shared by all jobs.
#[derive(Debug)]
pub struct TokenBucket {
    state: Mutex<(f64, Instant)>,
}

impl Default for TokenBucket {
    fn default() -> Self {
        Self {
            state: Mutex::new((0.0, Instant::now())),
        }
    }
}

impl TokenBucket {
    /// Consumes `bytes` at `rate` bytes/s and returns how long to wait.
    pub fn take(&self, bytes: u64, rate: Option<u64>) -> Duration {
        let Some(rate) = rate.filter(|r| *r > 0) else {
            return Duration::ZERO;
        };
        let Ok(mut st) = self.state.lock() else {
            return Duration::ZERO;
        };
        let now = Instant::now();
        let elapsed = now.duration_since(st.1).as_secs_f64();
        // Credit at most one second (no big burst after pauses).
        let rate = rate as f64;
        let mut tokens = (st.0 + elapsed * rate).min(rate);
        tokens -= bytes as f64;
        st.0 = tokens;
        st.1 = now;
        if tokens >= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(-tokens / rate)
        }
    }
}

/// Mirrors that are avoided due to a wrong hash or deferred due to a failure
/// (spec §7 rules 3 and 4).
#[derive(Debug, Default)]
pub struct MirrorBook {
    /// Avoided until (Unix seconds of the core's clock).
    avoid: Mutex<HashMap<String, i64>>,
}

impl MirrorBook {
    fn mark(&self, base: &str, until: i64) {
        if let Ok(mut m) = self.avoid.lock() {
            let e = m.entry(base.to_owned()).or_insert(until);
            if *e < until {
                *e = until;
            }
        }
    }

    /// Mirror with a wrong hash: avoid for at least 60 minutes.
    pub fn bad_hash(&self, base: &str, now: i64) {
        self.mark(base, now + MIRROR_AVOID_SECS as i64);
    }

    /// Failed address: prefer again after 10 minutes at the earliest.
    pub fn failed(&self, base: &str, now: i64) {
        self.mark(base, now + MIRROR_RETRY_SECS as i64);
    }

    /// Is the mirror currently avoided?
    pub fn avoided(&self, base: &str, now: i64) -> bool {
        self.avoid
            .lock()
            .ok()
            .and_then(|m| m.get(base).copied())
            .is_some_and(|t| t > now)
    }

    /// Addresses in priority order, avoided ones at the end (only as a last resort).
    pub fn order<'a>(&self, urls: &'a [(String, String)], now: i64) -> Vec<&'a (String, String)> {
        let (ok, avoided): (Vec<_>, Vec<_>) =
            urls.iter().partition(|(base, _)| !self.avoided(base, now));
        ok.into_iter().chain(avoided).collect()
    }
}

/// Speed as a moving average over the last seconds.
///
/// In the first seconds after start (or after a pause) there is no
/// reliable value yet: [`SpeedMeter::reading`] then reports "calculating" instead of
/// absurd numbers (e.g. "289 B/s, 8 hours"). Afterwards an exponential
/// moving average (time constant 3 s) smooths jumps between chunks; the remaining time only
/// counts as stable once enough time has passed since the start.
#[derive(Debug, Default)]
pub struct SpeedMeter {
    samples: Mutex<Vec<(Instant, u64)>>,
    /// Start of the measurement (first byte after start or pause).
    since: Mutex<Option<Instant>>,
    /// Smoothed value and time.
    smooth: Mutex<Option<(Instant, f64)>>,
}

const SPEED_WINDOW: Duration = Duration::from_secs(10);
/// A speed is shown from here on.
pub const SPEED_WARMUP: Duration = Duration::from_secs(3);
/// A remaining time is shown from here on.
pub const ETA_WARMUP: Duration = Duration::from_secs(6);

/// Measurement state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeedReading {
    /// Bytes per second (0 while calculating).
    pub bps: u64,
    /// Too few values yet ("Calculating…").
    pub calculating: bool,
    /// Stable enough for a remaining time.
    pub stable: bool,
}

impl SpeedMeter {
    /// New bytes from the network.
    pub fn add(&self, bytes: u64) {
        let now = Instant::now();
        if let Ok(mut s) = self.since.lock() {
            if s.is_none() {
                *s = Some(now);
            }
        }
        if let Ok(mut s) = self.samples.lock() {
            s.push((now, bytes));
            s.retain(|(t, _)| now.duration_since(*t) <= SPEED_WINDOW);
        }
    }

    /// Restart the measurement (start, resume after pause).
    pub fn reset(&self) {
        if let Ok(mut s) = self.samples.lock() {
            s.clear();
        }
        if let Ok(mut s) = self.since.lock() {
            *s = None;
        }
        if let Ok(mut s) = self.smooth.lock() {
            *s = None;
        }
    }

    /// Raw mean in the window: bytes divided by the actually measured time
    /// (not by the whole window while it is not full yet).
    pub fn bps(&self) -> u64 {
        let Ok(mut s) = self.samples.lock() else {
            return 0;
        };
        let now = Instant::now();
        s.retain(|(t, _)| now.duration_since(*t) <= SPEED_WINDOW);
        let sum: u64 = s.iter().map(|(_, b)| *b).sum();
        let measured = self
            .since
            .lock()
            .ok()
            .and_then(|g| *g)
            .map_or(Duration::ZERO, |t| now.duration_since(t));
        let span = measured.min(SPEED_WINDOW).as_secs_f64().max(1.0);
        (sum as f64 / span) as u64
    }

    /// Smoothed value with state (see type docs).
    pub fn reading(&self) -> SpeedReading {
        let now = Instant::now();
        let elapsed = self
            .since
            .lock()
            .ok()
            .and_then(|g| *g)
            .map(|t| now.duration_since(t));
        let Some(elapsed) = elapsed.filter(|e| *e >= SPEED_WARMUP) else {
            return SpeedReading {
                bps: 0,
                calculating: true,
                stable: false,
            };
        };
        let raw = self.bps() as f64;
        let value = match self.smooth.lock() {
            Ok(mut g) => {
                let v = match *g {
                    Some((t, prev)) => {
                        let dt = now.duration_since(t).as_secs_f64();
                        let alpha = 1.0 - (-dt / 3.0).exp();
                        prev + alpha * (raw - prev)
                    }
                    None => raw,
                };
                *g = Some((now, v));
                v
            }
            Err(_) => raw,
        };
        SpeedReading {
            bps: value.max(0.0) as u64,
            calculating: false,
            stable: elapsed >= ETA_WARMUP && value > 0.0,
        }
    }
}

/// Remaining time in seconds – only at a stable speed.
pub fn eta_seconds(reading: SpeedReading, done: u64, total: u64) -> Option<u64> {
    (reading.stable && reading.bps > 0 && total > done)
        .then(|| (total - done).div_ceil(reading.bps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_only_after_warm_up() {
        let m = SpeedMeter::default();
        assert!(m.reading().calculating);
        m.add(300);
        let r = m.reading();
        assert!(r.calculating && !r.stable && r.bps == 0, "{r:?}");
        assert_eq!(eta_seconds(r, 0, 1_000_000), None, "no \"8 hours\"");
        // The raw value divides by the measured time (at least 1 s), not by 10 s.
        assert_eq!(m.bps(), 300);
        let stable = SpeedReading {
            bps: 20_480,
            calculating: false,
            stable: true,
        };
        assert_eq!(eta_seconds(stable, 0, 204_800), Some(10));
        assert_eq!(eta_seconds(stable, 204_800, 204_800), None);
    }

    #[test]
    fn backoff_grows_and_is_capped() {
        assert_eq!(backoff_secs(1, 0.999), 2);
        assert_eq!(backoff_secs(3, 0.999), 8);
        assert_eq!(backoff_secs(10, 0.999), 60);
        assert_eq!(backoff_secs(40, 0.5), 30);
        assert_eq!(backoff_secs(2, 0.0), 1);
    }

    #[test]
    fn retry_after_seconds_and_date() {
        assert_eq!(parse_retry_after("5", 0), Some(5));
        let now = 1_797_107_400; // 2026-12-12 20:30:00 UTC
        assert_eq!(
            parse_retry_after("Sat, 12 Dec 2026 20:31:00 GMT", now),
            Some(60)
        );
        assert_eq!(parse_retry_after("soon", now), None);
    }

    #[test]
    fn halve_and_increase_slowly() {
        let h = HostLimiter::default();
        assert_eq!(h.limit("cdn", 8), 8);
        h.throttled("cdn", Some(5), 100);
        assert_eq!(h.limit("cdn", 8), 4);
        assert_eq!(h.blocked_for("cdn", 101), Some(4));
        assert_eq!(h.blocked_for("cdn", 105), None);
        h.throttled("cdn", None, 100);
        h.throttled("cdn", None, 100);
        h.throttled("cdn", None, 100);
        assert_eq!(h.limit("cdn", 8), 1);
        for _ in 0..RAISE_AFTER {
            h.succeeded("cdn");
        }
        assert_eq!(h.limit("cdn", 8), 2);
    }

    #[test]
    fn mirror_with_wrong_hash_goes_last() {
        let b = MirrorBook::default();
        let urls = vec![
            ("a".to_owned(), "a/x".to_owned()),
            ("b".to_owned(), "b/x".to_owned()),
        ];
        b.bad_hash("a", 0);
        let o: Vec<&str> = b
            .order(&urls, 10)
            .iter()
            .map(|(base, _)| base.as_str())
            .collect();
        assert_eq!(o, ["b", "a"]);
        // After 60 minutes back in priority order.
        let o: Vec<&str> = b
            .order(&urls, 3601)
            .iter()
            .map(|(base, _)| base.as_str())
            .collect();
        assert_eq!(o, ["a", "b"]);
    }

    #[test]
    fn bandwidth_waits() {
        let t = TokenBucket::default();
        assert_eq!(t.take(10, None), Duration::ZERO);
        let w = t.take(2_000, Some(1_000));
        assert!(w >= Duration::from_millis(900), "{w:?}");
    }
}
