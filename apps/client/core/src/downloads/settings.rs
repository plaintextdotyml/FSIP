//! Download manager settings (server guide §1 "Settings → Downloads") and
//! policy precedence.

use fsip_policy::{MeteredMode, Policy, TimeWindow};
use serde::{Deserialize, Serialize};

/// Behavior on a metered connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeteredChoice {
    /// Automatic jobs wait (default).
    #[default]
    Defer,
    /// Always ask (user jobs).
    Ask,
    /// Always download.
    Allow,
}

/// Settings (stored under `settings/download_settings`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadSettings {
    /// Concurrently active jobs (1–3).
    pub max_active: u8,
    /// Bandwidth limit in KiB/s (`None` = off).
    pub max_kbps: Option<u32>,
    /// Separate limit while a program launched by the client is running.
    pub max_kbps_while_running: Option<u32>,
    /// Pause automatic updates while a program is running.
    pub pause_auto_while_running: bool,
    /// Time window for automatic jobs (local time).
    pub window: Option<TimeWindow>,
    /// Offset of local time from UTC in minutes (reported by the UI).
    pub utc_offset_minutes: i32,
    /// Metered connection.
    pub metered: MeteredChoice,
    /// Automatic updates only on mains power or above 30 % battery.
    pub battery_guard: bool,
    /// All downloads paused ("Pause all").
    pub all_paused: bool,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self {
            max_active: 1,
            max_kbps: None,
            max_kbps_while_running: None,
            pause_auto_while_running: true,
            window: None,
            utc_offset_minutes: 0,
            metered: MeteredChoice::Defer,
            battery_guard: true,
            all_paused: false,
        }
    }
}

/// Settings with the fields the policy sets (greyed out in the UI).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DownloadSettingsView {
    /// Effective values.
    pub settings: DownloadSettings,
    /// Fields set by the policy.
    pub locked: Vec<&'static str>,
}

impl DownloadSettings {
    /// Clamp values to valid ranges.
    pub fn sanitized(mut self) -> Self {
        self.max_active = self.max_active.clamp(1, 3);
        self.utc_offset_minutes = self.utc_offset_minutes.clamp(-14 * 60, 14 * 60);
        self.max_kbps = self.max_kbps.filter(|k| *k > 0);
        self.max_kbps_while_running = self.max_kbps_while_running.filter(|k| *k > 0);
        self
    }

    /// Effective values: the policy takes precedence over the user's choice (client guide §2.7).
    pub fn effective(self, policy: &Policy) -> DownloadSettingsView {
        let mut s = self.sanitized();
        let mut locked = Vec::new();
        let u = &policy.updates;
        if let Some(n) = u.max_active_jobs {
            s.max_active = n.clamp(1, 3);
            locked.push("max_active");
        }
        if let Some(k) = u.max_kbps {
            s.max_kbps = Some(k);
            locked.push("max_kbps");
        }
        if let Some(w) = &u.window {
            s.window = Some(w.clone());
            locked.push("window");
        }
        if let Some(m) = u.metered {
            s.metered = match m {
                MeteredMode::Defer => MeteredChoice::Defer,
                MeteredMode::Allow => MeteredChoice::Allow,
            };
            locked.push("metered");
        }
        DownloadSettingsView {
            settings: s,
            locked,
        }
    }

    /// Local time in minutes since midnight.
    pub fn local_minute_of_day(&self, now_unix: i64) -> u32 {
        let local = now_unix + i64::from(self.utc_offset_minutes) * 60;
        u32::try_from(local.rem_euclid(86_400) / 60).unwrap_or(0)
    }

    /// Next start of the time window (Unix seconds), for "Scheduled from …".
    pub fn window_opens_at(&self, now_unix: i64) -> Option<i64> {
        let w = self.window.as_ref()?;
        let from = i64::from(TimeWindow::minutes(&w.from)?);
        let now_min = i64::from(self.local_minute_of_day(now_unix));
        let delta = (from - now_min).rem_euclid(24 * 60);
        Some(now_unix - now_unix.rem_euclid(60) + delta * 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_overrides_user() {
        let p = Policy::from_json(
            br#"{"updates": {"max_active_jobs": 7, "window": {"from": "22:00", "to": "06:00"},
                 "metered": "allow"}}"#,
        )
        .unwrap();
        let v = DownloadSettings {
            max_active: 2,
            ..DownloadSettings::default()
        }
        .effective(&p);
        assert_eq!(v.settings.max_active, 3);
        assert_eq!(v.settings.metered, MeteredChoice::Allow);
        assert!(v.locked.contains(&"window"));
        assert!(!v.locked.contains(&"max_kbps"));
    }

    #[test]
    fn local_time_and_window() {
        let s = DownloadSettings {
            utc_offset_minutes: 60,
            window: Some(TimeWindow {
                from: "22:00".into(),
                to: "06:00".into(),
            }),
            ..DownloadSettings::default()
        };
        // 2026-12-12 20:30 UTC = 21:30 local time → window opens in 30 minutes.
        let now = 1_797_107_400;
        assert_eq!(s.local_minute_of_day(now), 21 * 60 + 30);
        assert_eq!(s.window_opens_at(now), Some(now + 30 * 60));
    }
}
