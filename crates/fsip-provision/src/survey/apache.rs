//! Output of `apachectl -S`: names of the virtual hosts.

use serde::Serialize;

/// Result.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Apache {
    /// Names (`ServerName` and `ServerAlias`).
    pub names: Vec<String>,
    /// `ServerRoot` (`/etc/apache2` on Debian, `/etc/httpd` on RHEL).
    pub server_root: String,
}

/// Reads `apachectl -S`.
pub fn parse(text: &str) -> Apache {
    let mut a = Apache::default();
    let mut add = |n: &str| {
        let n = n.trim().to_owned();
        if !n.is_empty() && !a.names.contains(&n) && n != "localhost" && !n.contains('*') {
            a.names.push(n);
        }
    };
    let mut root = String::new();
    for line in text.lines() {
        let l = line.trim();
        if let Some(r) = l.strip_prefix("ServerRoot:") {
            root = r.trim().trim_matches('"').to_owned();
        } else if let Some(rest) = l.split_once(" namevhost ").map(|x| x.1) {
            add(rest.split_whitespace().next().unwrap_or_default());
        } else if let Some(rest) = l.strip_prefix("alias ") {
            add(rest);
        } else if let Some(rest) = l.strip_prefix("default server ") {
            add(rest.split_whitespace().next().unwrap_or_default());
        } else if l.starts_with('*') || l.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            // `*:80   example.de (/etc/apache2/sites-enabled/x.conf:1)`
            let parts: Vec<&str> = l.split_whitespace().collect();
            if parts.len() >= 3 && parts[2].starts_with('(') && parts[1] != "is" {
                add(parts[1]);
            }
        }
    }
    a.server_root = root;
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vhosts() {
        let t = r#"VirtualHost configuration:
*:443                  is a NameVirtualHost
         default server cal.example.de (/etc/apache2/sites-enabled/cal-le-ssl.conf:2)
         port 443 namevhost cal.example.de (/etc/apache2/sites-enabled/cal-le-ssl.conf:2)
                 alias www.cal.example.de
*:80                   blog.example.de (/etc/apache2/sites-enabled/blog.conf:1)
ServerRoot: "/etc/apache2"
Main DocumentRoot: "/var/www/html"
"#;
        let a = parse(t);
        assert_eq!(
            a.names,
            vec!["cal.example.de", "www.cal.example.de", "blog.example.de"]
        );
        assert_eq!(a.server_root, "/etc/apache2");
    }
}
