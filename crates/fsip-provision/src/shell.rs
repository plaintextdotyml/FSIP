//! Safe building blocks for shell commands on the server.

use crate::error::{Result, invalid};

/// Puts `s` in single quotes (POSIX sh), even with `'` inside.
pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('\'');
    for c in s.chars() {
        if c == '\'' {
            o.push_str("'\\''");
        } else {
            o.push(c);
        }
    }
    o.push('\'');
    o
}

/// Checks an absolute path on the server: no control characters, no `..`.
pub fn check_path(field: &'static str, p: &str) -> Result<()> {
    let ok = p.starts_with('/')
        && !p.chars().any(char::is_control)
        && !p.split('/').any(|s| s == "..")
        && p.len() < 1024;
    if ok {
        Ok(())
    } else {
        Err(invalid(field, format!("not a plain absolute path: {p:?}")))
    }
}

/// Checks a domain name (letters, digits, `-`, dots; at least one dot).
pub fn check_domain(d: &str) -> Result<()> {
    let ok = d.len() <= 253
        && d.contains('.')
        && !d.starts_with('.')
        && !d.ends_with('.')
        && d.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    if ok {
        Ok(())
    } else {
        Err(invalid("domain", format!("not a domain name: {d:?}")))
    }
}

/// Checks a user name (like `useradd`).
pub fn check_user(u: &str) -> Result<()> {
    let ok = !u.is_empty()
        && u.len() <= 32
        && u.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !u.starts_with('-');
    if ok {
        Ok(())
    } else {
        Err(invalid("user", format!("not a user name: {u:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_with_apostrophe() {
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), "'it'\\''s'");
        assert_eq!(quote(""), "''");
    }

    #[test]
    fn paths_and_names() {
        assert!(check_path("p", "/etc/fsip").is_ok());
        assert!(check_path("p", "etc").is_err());
        assert!(check_path("p", "/etc/../x").is_err());
        assert!(check_path("p", "/a\nb").is_err());
        assert!(check_domain("store.example.de").is_ok());
        assert!(check_domain("localhost").is_err());
        assert!(check_domain("a..b").is_err());
        assert!(check_domain("-a.de").is_err());
        assert!(check_domain("x.de; rm").is_err());
        assert!(check_user("fsip").is_ok());
        assert!(check_user("-x").is_err());
        assert!(check_user("a b").is_err());
    }
}
