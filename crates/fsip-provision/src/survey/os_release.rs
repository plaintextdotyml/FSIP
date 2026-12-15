//! `/etc/os-release` (Debian, Ubuntu, Fedora, RHEL …).

use serde::Serialize;

/// Operating system.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OsRelease {
    /// `ID` (`ubuntu`, `debian`, `fedora` …).
    pub id: String,
    /// `ID_LIKE` (z. B. `debian`).
    pub id_like: Vec<String>,
    /// `PRETTY_NAME` (e.g. "Ubuntu 24.04.1 LTS").
    pub pretty_name: String,
    /// `VERSION_ID`.
    pub version_id: String,
}

impl OsRelease {
    /// Debian or derived (apt)?
    pub fn is_debian_like(&self) -> bool {
        self.id == "debian" || self.id == "ubuntu" || self.id_like.iter().any(|x| x == "debian")
    }

    /// Fedora/RHEL or derived (dnf)?
    pub fn is_rhel_like(&self) -> bool {
        ["fedora", "rhel", "centos", "rocky", "almalinux"].contains(&self.id.as_str())
            || self
                .id_like
                .iter()
                .any(|x| x == "fedora" || x == "rhel" || x == "centos")
    }
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    let inner = if v.len() >= 2
        && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')))
    {
        &v[1..v.len() - 1]
    } else {
        v
    };
    let mut out = String::new();
    let mut esc = false;
    for c in inner.chars() {
        if esc {
            out.push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else {
            out.push(c);
        }
    }
    out
}

/// Reads the contents of `/etc/os-release`.
pub fn parse(text: &str) -> OsRelease {
    let mut o = OsRelease::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = unquote(v);
        match k.trim() {
            "ID" => o.id = v.to_lowercase(),
            "ID_LIKE" => o.id_like = v.split_whitespace().map(str::to_lowercase).collect(),
            "PRETTY_NAME" => o.pretty_name = v,
            "VERSION_ID" => o.version_id = v,
            _ => {}
        }
    }
    if o.pretty_name.is_empty() {
        o.pretty_name = o.id.clone();
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ubuntu_and_rocky() {
        let u = parse(
            "PRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\nNAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\nID=ubuntu\nID_LIKE=debian\n",
        );
        assert_eq!(u.id, "ubuntu");
        assert_eq!(u.pretty_name, "Ubuntu 24.04.1 LTS");
        assert_eq!(u.version_id, "24.04");
        assert!(u.is_debian_like());
        assert!(!u.is_rhel_like());
        let r = parse("ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\nVERSION_ID=\"9.4\"\n");
        assert!(r.is_rhel_like());
        assert_eq!(r.pretty_name, "rocky");
        let d = parse("PRETTY_NAME='Debian GNU/Linux 12 (bookworm)'\nID=debian\n# c\nbroken\n");
        assert_eq!(d.pretty_name, "Debian GNU/Linux 12 (bookworm)");
        assert!(d.is_debian_like());
    }
}
