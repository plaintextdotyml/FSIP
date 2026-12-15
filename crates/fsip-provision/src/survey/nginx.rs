//! Output of `nginx -T`: server blocks with `server_name` and `listen`, and where new
//! files belong (`sites-enabled` on Debian/Ubuntu, otherwise `conf.d`).

use serde::Serialize;

/// Ein `server { … }`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Server {
    /// `server_name` values (without `_`).
    pub names: Vec<String>,
    /// `listen` values (first word).
    pub listens: Vec<String>,
    /// File.
    pub file: String,
}

/// Result.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Nginx {
    /// Server blocks.
    pub servers: Vec<Server>,
    /// Main file (`/etc/nginx/nginx.conf`).
    pub main: String,
    /// `include …/sites-enabled/*` present.
    pub sites_enabled: bool,
    /// `include …/conf.d/*.conf` present.
    pub conf_d: bool,
}

fn tokens(line: &str) -> Vec<String> {
    let line = line.split('#').next().unwrap_or_default();
    let mut v = Vec::new();
    let mut cur = String::new();
    for c in line.chars() {
        match c {
            '{' | '}' | ';' => {
                if !cur.is_empty() {
                    v.push(std::mem::take(&mut cur));
                }
                v.push(c.to_string());
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    v.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        v.push(cur);
    }
    v
}

/// Reads `nginx -T`.
pub fn parse(text: &str) -> Nginx {
    let mut n = Nginx::default();
    let mut file = String::new();
    // Stack: block name per level.
    let mut stack: Vec<String> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut current: Option<Server> = None;
    for raw in text.lines() {
        if let Some(f) = raw.strip_prefix("# configuration file ") {
            file = f.trim_end_matches(':').to_owned();
            // Each file on its own: included files appear after the main file in `nginx -T`,
            // but their place in the `http` block is what is meant.
            stack.clear();
            words.clear();
            current = None;
            if n.main.is_empty() {
                n.main = file.clone();
            }
            continue;
        }
        for t in tokens(raw) {
            match t.as_str() {
                "{" => {
                    let name = words.first().cloned().unwrap_or_default();
                    if name == "server" && stack.last().is_none_or(|s| s == "http") {
                        current = Some(Server {
                            file: file.clone(),
                            ..Server::default()
                        });
                    }
                    stack.push(name);
                    words.clear();
                }
                "}" => {
                    if stack.pop().is_some_and(|s| s == "server") {
                        if let Some(s) = current.take() {
                            n.servers.push(s);
                        }
                    }
                    words.clear();
                }
                ";" => {
                    let d = words.first().map(String::as_str).unwrap_or_default();
                    let in_server = stack.last().is_some_and(|s| s == "server");
                    match (d, in_server, current.as_mut()) {
                        ("server_name", true, Some(s)) => {
                            s.names.extend(
                                words[1..]
                                    .iter()
                                    .filter(|w| *w != "_" && !w.is_empty())
                                    .cloned(),
                            );
                        }
                        ("listen", true, Some(s)) => {
                            if let Some(w) = words.get(1) {
                                s.listens.push(w.clone());
                            }
                        }
                        ("include", _, _) => {
                            if let Some(w) = words.get(1) {
                                n.sites_enabled |= w.contains("sites-enabled");
                                n.conf_d |= w.contains("conf.d");
                            }
                        }
                        _ => {}
                    }
                    words.clear();
                }
                _ => words.push(t),
            }
        }
    }
    n
}

/// All names of all servers, without duplicates.
pub fn hosts(n: &Nginx) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for s in &n.servers {
        for h in &s.names {
            if !v.contains(h) && h != "localhost" {
                v.push(h.clone());
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = r#"nginx: the configuration file /etc/nginx/nginx.conf syntax is ok
# configuration file /etc/nginx/nginx.conf:
user www-data;
events { worker_connections 768; }
http {
	include /etc/nginx/mime.types;
	include /etc/nginx/conf.d/*.conf;
	include /etc/nginx/sites-enabled/*;
}

# configuration file /etc/nginx/sites-enabled/default:
server {
	listen 80 default_server;
	listen [::]:80 default_server;
	server_name _;
	location / { try_files $uri $uri/ =404; }
}

# configuration file /etc/nginx/sites-enabled/wiki:
server {
	server_name wiki.example.de www.wiki.example.de; # managed
	listen 443 ssl; # managed by Certbot
	location / {
		proxy_pass http://127.0.0.1:3000;
	}
}
"#;

    #[test]
    fn server_blocks() {
        let n = parse(T);
        assert_eq!(n.main, "/etc/nginx/nginx.conf");
        assert!(n.sites_enabled);
        assert!(n.conf_d);
        assert_eq!(n.servers.len(), 2, "{n:?}");
        assert_eq!(n.servers[0].listens, vec!["80", "[::]:80"]);
        assert_eq!(hosts(&n), vec!["wiki.example.de", "www.wiki.example.de"]);
        assert_eq!(n.servers[1].file, "/etc/nginx/sites-enabled/wiki");
    }
}
