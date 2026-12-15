//! Listening TCP ports from `ss -H -ltnp` (or `netstat -ltnp`).

use serde::Serialize;

/// A listening port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listener {
    /// Address (`0.0.0.0`, `::`, `127.0.0.1`, `*` …).
    pub ip: String,
    /// Port.
    pub port: u16,
    /// Programs (`caddy`, `nginx`, `docker-proxy` …).
    pub processes: Vec<String>,
}

impl Listener {
    /// Reachable only on this machine?
    pub fn local_only(&self) -> bool {
        let ip = self.ip.trim_start_matches('[').trim_end_matches(']');
        ip.starts_with("127.") || ip == "::1" || ip.starts_with("::ffff:127.")
    }
}

fn split_addr(a: &str) -> Option<(String, u16)> {
    let (ip, port) = a.rsplit_once(':')?;
    let port = port.parse().ok()?;
    let ip = ip.trim_start_matches('[').trim_end_matches(']');
    let ip = ip.split('%').next().unwrap_or(ip);
    Some((ip.to_owned(), port))
}

fn processes(s: &str) -> Vec<String> {
    // users:(("caddy",pid=812,fd=7),("caddy",pid=812,fd=8))
    let mut v: Vec<String> = Vec::new();
    for part in s.split("((").flat_map(|x| x.split("),(")) {
        if let Some(start) = part.find('"') {
            if let Some(end) = part[start + 1..].find('"') {
                let name = part[start + 1..start + 1 + end].to_owned();
                if !v.contains(&name) {
                    v.push(name);
                }
            }
        }
    }
    v
}

/// Reads the output of `ss -H -ltnp` or `netstat -ltnp`.
pub fn parse(text: &str) -> Vec<Listener> {
    let mut out: Vec<Listener> = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let parsed = if cols.first() == Some(&"LISTEN") && cols.len() >= 4 {
            // ss: State Recv-Q Send-Q Local Peer [Process]
            split_addr(cols[3]).map(|(ip, port)| {
                let procs = cols
                    .get(5..)
                    .map(|r| processes(&r.join(" ")))
                    .unwrap_or_default();
                (ip, port, procs)
            })
        } else if cols.first().is_some_and(|c| c.starts_with("tcp")) && cols.len() >= 6 {
            // netstat: Proto Recv-Q Send-Q Local Foreign State PID/Program
            split_addr(cols[3]).map(|(ip, port)| {
                let procs = cols
                    .get(6)
                    .and_then(|p| p.split_once('/'))
                    .map(|(_, n)| vec![n.trim_end_matches(':').to_owned()])
                    .unwrap_or_default();
                (ip, port, procs)
            })
        } else {
            None
        };
        if let Some((ip, port, processes)) = parsed {
            if !out.iter().any(|l| l.ip == ip && l.port == port) {
                out.push(Listener {
                    ip,
                    port,
                    processes,
                });
            }
        }
    }
    out
}

/// Programs listening on `port` reachable from outside.
pub fn owners(list: &[Listener], port: u16) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for l in list.iter().filter(|l| l.port == port && !l.local_only()) {
        if l.processes.is_empty() && !v.iter().any(|x| x == "?") {
            v.push("?".into());
        }
        for p in &l.processes {
            if !v.contains(p) {
                v.push(p.clone());
            }
        }
    }
    v
}

/// Is `port` in use (on any address)?
pub fn in_use(list: &[Listener], port: u16) -> bool {
    list.iter().any(|l| l.port == port)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SS: &str = r#"LISTEN 0      4096   127.0.0.53%lo:53       0.0.0.0:*    users:(("systemd-resolve",pid=601,fd=15))
LISTEN 0      4096         0.0.0.0:22       0.0.0.0:*    users:(("sshd",pid=900,fd=3),("systemd",pid=1,fd=99))
LISTEN 0      4096               *:443            *:*    users:(("caddy",pid=812,fd=8))
LISTEN 0      4096               *:80             *:*    users:(("caddy",pid=812,fd=7))
LISTEN 0      4096       127.0.0.1:2019     0.0.0.0:*    users:(("caddy",pid=812,fd=3))
LISTEN 0      511             [::]:8080        [::]:*
LISTEN 0      4096     [::ffff:127.0.0.1]:5432 *:*   users:(("postgres",pid=7,fd=5))
"#;

    #[test]
    fn ss_output() {
        let l = parse(SS);
        assert_eq!(l.len(), 7);
        assert_eq!(l[0].ip, "127.0.0.53");
        assert!(l[0].local_only());
        assert_eq!(l[1].processes, vec!["sshd", "systemd"]);
        assert_eq!(owners(&l, 443), vec!["caddy"]);
        assert_eq!(owners(&l, 8080), vec!["?"]);
        assert!(owners(&l, 2019).is_empty());
        assert!(l[6].local_only());
        assert!(in_use(&l, 2019));
        assert!(!in_use(&l, 8480));
    }

    #[test]
    fn netstat_output() {
        let t = "Active Internet connections (only servers)\nProto Recv-Q Send-Q Local Address Foreign Address State PID/Program name\ntcp        0      0 0.0.0.0:443   0.0.0.0:*  LISTEN  1234/nginx: master\ntcp6       0      0 :::80   :::*  LISTEN  1234/nginx: master\n";
        let l = parse(t);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].processes, vec!["nginx"]);
        assert_eq!(l[1].ip, "::");
        assert_eq!(l[1].port, 80);
    }
}
