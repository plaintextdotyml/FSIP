//! Platform of this computer and the "only for my system" filter.

use fsip_protocol::{Arch, Os, PlatformTarget};
use serde::{Deserialize, Serialize};

/// Operating system and architecture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPlatform {
    /// Operating system.
    pub os: Os,
    /// Architecture.
    pub arch: Arch,
}

impl HostPlatform {
    /// Running system.
    pub fn current() -> Self {
        let os = match std::env::consts::OS {
            "windows" => Os::Windows,
            "macos" => Os::Macos,
            "linux" => Os::Linux,
            "freebsd" => Os::Freebsd,
            other => Os::Unknown(other.to_owned()),
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => Arch::X64,
            "x86" => Arch::X86,
            "aarch64" => Arch::Arm64,
            "arm" => Arch::Arm32,
            "riscv64" => Arch::Riscv64,
            other => Arch::Unknown(other.to_owned()),
        };
        Self { os, arch }
    }

    /// Can a target run here? (`any`, universal binaries on macOS.)
    pub fn runs(&self, os: &Os, arch: &Arch) -> bool {
        let os_ok = os == &self.os || *os == Os::Any;
        let arch_ok = arch == &self.arch
            || *arch == Arch::Any
            || (*arch == Arch::Universal && self.os == Os::Macos);
        os_ok && arch_ok
    }

    /// "Only for my system" filter: entries without a platform (documents,
    /// courses …) count as matching.
    pub fn matches(&self, platforms: Option<&[PlatformTarget]>) -> bool {
        match platforms {
            None => true,
            Some([]) => true,
            Some(p) => p.iter().any(|t| self.runs(&t.os, &t.arch)),
        }
    }

    /// ID for display, e.g. `linux/x64`.
    pub fn label(&self) -> String {
        format!("{}/{}", self.os, self.arch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter() {
        let h = HostPlatform {
            os: Os::Linux,
            arch: Arch::X64,
        };
        let t = |os, arch| PlatformTarget {
            os,
            arch,
            min_os: None,
        };
        assert!(h.matches(None));
        assert!(h.matches(Some(&[t(Os::Linux, Arch::X64)])));
        assert!(h.matches(Some(&[t(Os::Any, Arch::Any)])));
        assert!(!h.matches(Some(&[
            t(Os::Windows, Arch::X64),
            t(Os::Linux, Arch::Arm64)
        ])));
        assert!(!h.matches(Some(&[t(Os::Linux, Arch::Unknown("x-6502".into()))])));
    }
}

/// Network and power supply (client guide §3a: defer automatic jobs on a metered connection
/// and low battery). Unknown always means "no".
pub trait PowerNet: Send + Sync {
    /// Metered connection?
    fn metered(&self) -> bool;
    /// Is the computer on battery?
    fn on_battery(&self) -> bool;
    /// Charge level in percent, if known.
    fn battery_percent(&self) -> Option<u8>;
    /// Power saving mode?
    fn power_saver(&self) -> bool;
}

/// Operating system values. Linux: battery from `/sys/class/power_supply`; metered
/// connection and power saving mode are not wired up yet (always "no").
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemPowerNet;

impl SystemPowerNet {
    #[cfg(target_os = "linux")]
    fn battery() -> Option<(bool, Option<u8>)> {
        let rd = std::fs::read_dir("/sys/class/power_supply").ok()?;
        for e in rd.flatten() {
            let p = e.path();
            let kind = std::fs::read_to_string(p.join("type")).unwrap_or_default();
            if kind.trim() != "Battery" {
                continue;
            }
            let status = std::fs::read_to_string(p.join("status")).unwrap_or_default();
            let pct = std::fs::read_to_string(p.join("capacity"))
                .ok()
                .and_then(|s| s.trim().parse().ok());
            return Some((status.trim() == "Discharging", pct));
        }
        None
    }

    #[cfg(not(target_os = "linux"))]
    fn battery() -> Option<(bool, Option<u8>)> {
        None
    }
}

impl PowerNet for SystemPowerNet {
    fn metered(&self) -> bool {
        false
    }
    fn on_battery(&self) -> bool {
        Self::battery().is_some_and(|(d, _)| d)
    }
    fn battery_percent(&self) -> Option<u8> {
        Self::battery().and_then(|(_, p)| p)
    }
    fn power_saver(&self) -> bool {
        false
    }
}

/// Fixed values (tests).
#[derive(Debug, Default, Clone, Copy)]
pub struct FixedPowerNet {
    /// Metered.
    pub metered: bool,
    /// Battery.
    pub on_battery: bool,
    /// Charge level.
    pub percent: Option<u8>,
    /// Power saving mode.
    pub power_saver: bool,
}

impl PowerNet for FixedPowerNet {
    fn metered(&self) -> bool {
        self.metered
    }
    fn on_battery(&self) -> bool {
        self.on_battery
    }
    fn battery_percent(&self) -> Option<u8> {
        self.percent
    }
    fn power_saver(&self) -> bool {
        self.power_saver
    }
}
