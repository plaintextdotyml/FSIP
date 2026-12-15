//! Reading a Caddyfile: site blocks and their addresses, `import` lines.
//!
//! Enough for the survey ("Caddy already serves 3 sites: …") and to see
//! whether the line `import fsip.caddy` is already there. The actual check is done by
//! `caddy validate`.

use serde::Serialize;

/// Ein Site-Block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Site {
    /// Addresses as written (`cal.example.de`, `http://x`, `:8080`).
    pub addresses: Vec<String>,
    /// File.
    pub file: String,
}

/// Result.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Caddyfile {
    /// Site blocks.
    pub sites: Vec<Site>,
    /// Targets of the top-level `import` lines.
    pub imports: Vec<String>,
    /// Has a global options block.
    pub global_options: bool,
}

/// Removes comments (`#` at the start of a word, outside quotes).
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    let mut prev_space = true;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted && prev_space => return &line[..i],
            _ => {}
        }
        prev_space = c.is_whitespace();
    }
    line
}

fn braces(line: &str) -> (usize, usize) {
    let mut quoted = false;
    let (mut open, mut close) = (0, 0);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            '{' if !quoted => open += 1,
            '}' if !quoted => close += 1,
            _ => {}
        }
    }
    (open, close)
}

/// Reads a file (`file` only for the result).
pub fn parse(text: &str, file: &str, out: &mut Caddyfile) {
    let mut depth: usize = 0;
    let mut pending: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let (open, close) = braces(line);
        if depth == 0 {
            if open > 0 {
                let head = line.split('{').next().unwrap_or_default().trim();
                pending.extend(
                    head.split([',', ' ', '\t'])
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                );
                if pending.is_empty() {
                    out.global_options = true;
                } else if !(pending[0].starts_with('(') || pending[0].starts_with("&(")) {
                    out.sites.push(Site {
                        addresses: pending.clone(),
                        file: file.to_owned(),
                    });
                }
                pending.clear();
            } else if let Some(rest) = line.strip_prefix("import") {
                if rest.starts_with(char::is_whitespace) {
                    if let Some(t) = rest.split_whitespace().next() {
                        out.imports.push(t.to_owned());
                    }
                }
            } else {
                // Addresses across several lines (`a.de,` line break `b.de {`).
                pending.extend(
                    line.split([',', ' ', '\t'])
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                );
            }
        }
        depth = (depth + open).saturating_sub(close);
    }
    // Caddyfile with exactly one site without braces: the first line is the address.
    if out.sites.is_empty() && !pending.is_empty() && file_has_no_blocks(text) {
        out.sites.push(Site {
            addresses: vec![pending[0].clone()],
            file: file.to_owned(),
        });
    }
}

fn file_has_no_blocks(text: &str) -> bool {
    !text.lines().any(|l| braces(strip_comment(l)).0 > 0)
}

/// Host name of an address (`https://a.de:443/x` → `a.de`); `None` for bare
/// ports (`:8080`) and placeholders.
pub fn host_of(addr: &str) -> Option<String> {
    let a = addr
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let a = a.split('/').next().unwrap_or(a);
    let host = if a.starts_with('[') {
        a.split(']').next().map(|h| format!("{h}]"))?
    } else {
        a.rsplit_once(':')
            .map_or(a, |(h, p)| {
                if p.chars().all(|c| c.is_ascii_digit()) {
                    h
                } else {
                    a
                }
            })
            .to_owned()
    };
    if host.is_empty() || host.contains('{') {
        None
    } else {
        Some(host)
    }
}

/// All host names of the sites, without duplicates.
pub fn hosts(c: &Caddyfile) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for s in &c.sites {
        for a in &s.addresses {
            if let Some(h) = host_of(a) {
                if !v.contains(&h) {
                    v.push(h);
                }
            }
        }
    }
    v
}

/// Is there an `import` line for `name` (relative or with a path)?
pub fn imports_file(c: &Caddyfile, path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    c.imports.iter().any(|i| i == path || i == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: &str = r#"# Global options
{
	email admin@example.de
	servers {
		trusted_proxies static private_ranges
	}
}

(common) {
	encode zstd gzip
	header -Server
}

cal.example.de {
	import common
	reverse_proxy 127.0.0.1:5232
}

gallery.example.de, www.gallery.example.de {
	root * /srv/gallery
	file_server
	@api path /api/*   # comment
	handle @api {
		reverse_proxy localhost:3000
	}
}

http://old.example.de:80 {
	redir https://example.de{uri}
}

:8080 {
	respond "hi #notacomment"
}

import sites/*.caddy
"#;

    #[test]
    fn sites_snippets_and_imports() {
        let mut c = Caddyfile::default();
        parse(MAIN, "/etc/caddy/Caddyfile", &mut c);
        assert!(c.global_options);
        assert_eq!(c.sites.len(), 4, "{:?}", c.sites);
        assert_eq!(
            c.sites[1].addresses,
            vec!["gallery.example.de", "www.gallery.example.de"]
        );
        assert_eq!(c.imports, vec!["sites/*.caddy"]);
        assert_eq!(
            hosts(&c),
            vec![
                "cal.example.de",
                "gallery.example.de",
                "www.gallery.example.de",
                "old.example.de"
            ]
        );
        assert!(!imports_file(&c, "/etc/caddy/fsip.caddy"));
        parse("import fsip.caddy\n", "/etc/caddy/Caddyfile", &mut c);
        assert!(imports_file(&c, "/etc/caddy/fsip.caddy"));
    }

    #[test]
    fn multiline_addresses_and_single_site() {
        let mut c = Caddyfile::default();
        parse(
            "a.example.de,\nb.example.de {\n  respond ok\n}\n",
            "f",
            &mut c,
        );
        assert_eq!(c.sites[0].addresses, vec!["a.example.de", "b.example.de"]);
        let mut c = Caddyfile::default();
        parse("solo.example.de\nrespond \"ok\"\n", "f", &mut c);
        assert_eq!(hosts(&c), vec!["solo.example.de"]);
        assert_eq!(host_of("[::1]:8080").as_deref(), Some("[::1]"));
        assert_eq!(host_of(":443"), None);
        assert_eq!(host_of("{$DOMAIN}"), None);
    }
}
