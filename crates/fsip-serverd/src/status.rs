//! `fsip-serverd status`: operating system service and server probes.

use std::time::Duration;

use fsip_server::daemon::DaemonConfig;
use fsip_server::daemon::ops::TlsMode;

use crate::lang::Lang;

/// Base URL for the probes: ops port, otherwise main port.
pub fn probe_base(cfg: &DaemonConfig) -> String {
    let local = |a: std::net::SocketAddr| {
        let ip = if a.ip().is_unspecified() {
            if a.is_ipv4() {
                "127.0.0.1".to_owned()
            } else {
                "[::1]".to_owned()
            }
        } else if a.is_ipv6() {
            format!("[{}]", a.ip())
        } else {
            a.ip().to_string()
        };
        format!("{ip}:{}", a.port())
    };
    if let Some(a) = cfg.ops.listen {
        return format!("http://{}", local(a));
    }
    match cfg.tls.mode {
        TlsMode::Off => format!("http://{}", local(cfg.listen)),
        _ => cfg.public_url.trim_end_matches('/').to_owned(),
    }
}

fn service_state() -> Option<String> {
    let out = if cfg!(target_os = "linux") {
        std::process::Command::new("systemctl")
            .args(["is-active", crate::service::NAME])
            .output()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("launchctl")
            .args([
                "print",
                &format!("system/{}", crate::service::LAUNCHD_LABEL),
            ])
            .output()
    } else if cfg!(windows) {
        std::process::Command::new("sc")
            .args(["query", crate::service::NAME])
            .output()
    } else {
        return None;
    };
    let out = out.ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    if cfg!(target_os = "linux") {
        return Some(text.trim().to_owned());
    }
    let state = text
        .lines()
        .find(|l| l.contains("state =") || l.contains("STATE"))
        .map(|l| l.trim().to_owned());
    Some(state.unwrap_or_else(|| "not installed".into()))
}

/// Prints the state; `false` if the server is not ready.
pub async fn run(cfg: &DaemonConfig, url: Option<String>, lang: Lang) -> bool {
    if let Some(s) = service_state() {
        println!("{}: {s}", lang.t("Dienst", "service"));
    }
    let base = url.unwrap_or_else(|| probe_base(cfg));
    let http = match reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
    {
        Ok(h) => h,
        Err(e) => {
            println!("HTTP: {e}");
            return false;
        }
    };
    let mut ok = true;
    for p in ["/livez", "/readyz"] {
        let u = format!("{base}{p}");
        match http.get(&u).send().await {
            Ok(r) => {
                ok &= r.status().is_success();
                println!("{u}: {}", r.status());
            }
            Err(e) => {
                ok = false;
                println!("{u}: {} ({e})", lang.t("nicht erreichbar", "unreachable"));
            }
        }
    }
    if cfg.ops.listen.is_some() && cfg.ops.metrics {
        if let Ok(r) = http.get(format!("{base}/metrics")).send().await {
            if let Ok(t) = r.text().await {
                for l in t.lines().filter(|l| {
                    l.starts_with("fsip_uptime_seconds") || l.starts_with("fsip_http_in_flight")
                }) {
                    println!("{l}");
                }
            }
        }
    }
    ok
}
