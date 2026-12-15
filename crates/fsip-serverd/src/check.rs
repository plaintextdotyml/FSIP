//! `fsip-serverd check`: checks everything that would prevent the start or disturb
//! operation, with clear messages and what to do.

use std::path::Path;

use fsip_server::daemon::DaemonConfig;
use fsip_server::daemon::ops::{Mode, TlsMode};
use fsip_server::daemon::state::Backend;

use crate::lang::Lang;

/// Result of a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Fine.
    Ok,
    /// Works, but should be looked at.
    Warn,
    /// Prevents the start or is insecure.
    Fail,
}

/// One line of the report.
#[derive(Debug, Clone)]
pub struct Finding {
    /// Level.
    pub level: Level,
    /// Area.
    pub area: &'static str,
    /// Message.
    pub message: String,
}

/// Report.
#[derive(Debug, Default)]
pub struct Report(pub Vec<Finding>);

impl Report {
    fn push(&mut self, level: Level, area: &'static str, message: impl Into<String>) {
        self.0.push(Finding {
            level,
            area,
            message: message.into(),
        });
    }

    /// Are there errors?
    pub fn failed(&self) -> bool {
        self.0.iter().any(|f| f.level == Level::Fail)
    }

    /// Human-readable output.
    pub fn render(&self, lang: Lang) -> String {
        let mut out = String::new();
        for f in &self.0 {
            let tag = match f.level {
                Level::Ok => "  ok  ",
                Level::Warn => lang.t("Hinweis", " warn "),
                Level::Fail => lang.t("FEHLER", "ERROR "),
            };
            out.push_str(&format!("[{tag}] {:<10} {}\n", f.area, f.message));
        }
        let (w, e) = self.0.iter().fold((0, 0), |(w, e), f| match f.level {
            Level::Warn => (w + 1, e),
            Level::Fail => (w, e + 1),
            Level::Ok => (w, e),
        });
        out.push_str(&match lang {
            Lang::De => format!("\n{e} Fehler, {w} Hinweise.\n"),
            Lang::En => format!("\n{e} errors, {w} warnings.\n"),
        });
        out
    }
}

fn exists(p: &Path) -> bool {
    std::fs::metadata(p).is_ok()
}

fn store_dir(cfg: &DaemonConfig, r: &mut Report, lang: Lang) {
    let Some(dir) = &cfg.static_dir else {
        if cfg.blobs.is_some() {
            r.push(
                Level::Ok,
                "store",
                lang.t(
                    "Dateien aus dem Objektspeicher ([blobs])",
                    "files from object storage ([blobs])",
                ),
            );
        } else {
            r.push(Level::Fail, "store", lang.t(
                "weder static_dir noch [blobs] – woher sollen die Dateien kommen? Ausgabe von `fsip publish` eintragen",
                "neither static_dir nor [blobs] – set the output directory of `fsip publish`"));
        }
        return;
    };
    if cfg.admin.enabled {
        let probe = dir.join(".fsip-check-write-probe");
        let w = std::fs::write(&probe, b"");
        let _ = std::fs::remove_file(&probe);
        if let Err(e) = w {
            r.push(
                Level::Fail,
                "store",
                format!(
                    "{}: {} ({e})",
                    dir.display(),
                    lang.t(
                        "nicht beschreibbar – FSIP Studio kann nicht veröffentlichen (Besitzer/Rechte des Ordners, ReadWritePaths der systemd-Unit)",
                        "not writable – FSIP Studio cannot publish (owner/permissions of the folder, ReadWritePaths of the systemd unit)"
                    )
                ),
            );
        }
    }
    let pubdir = dir.join(cfg.paths.public.trim_start_matches('/'));
    let unreadable: Vec<String> = [
        dir.join(".well-known/fsip.json"),
        pubdir.join("timestamp.json"),
    ]
    .iter()
    .filter(|p| exists(p) && std::fs::File::open(p).is_err())
    .map(|p| p.display().to_string())
    .collect();
    if !unreadable.is_empty() {
        r.push(
            Level::Fail,
            "store",
            format!(
                "{}: {}",
                lang.t("nicht lesbar", "not readable"),
                unreadable.join(", ")
            ),
        );
    }
    let needed = [
        dir.join(".well-known/fsip.json"),
        pubdir.join("root/1.json"),
        pubdir.join("timestamp.json"),
    ];
    let missing: Vec<String> = needed
        .iter()
        .filter(|p| !exists(p))
        .map(|p| p.display().to_string())
        .collect();
    if missing.is_empty() {
        r.push(Level::Ok, "store", format!("{}", dir.display()));
    } else if cfg.admin.enabled && missing.len() == needed.len() {
        r.push(
            Level::Warn,
            "store",
            lang.t(
                "noch leer – FSIP Studio oder `fsip push` veröffentlicht über die Verwaltung",
                "still empty – FSIP Studio or `fsip push` publishes through the admin interface",
            ),
        );
        return;
    } else {
        r.push(
            Level::Fail,
            "store",
            format!(
                "{}: {} {}",
                lang.t("es fehlen", "missing"),
                missing.join(", "),
                lang.t(
                    "(ist das die Ausgabe von `fsip publish`?)",
                    "(is this the output of `fsip publish`?)"
                )
            ),
        );
        return;
    }
    if !exists(&pubdir.join("timestamp.json.br")) {
        r.push(Level::Warn, "store", lang.t(
            "keine vorkomprimierten Dateien – nach jedem `fsip publish` `fsip-serverd precompress` ausführen (spart Datenmenge und CPU bei JSON)",
            "no precompressed files – run `fsip-serverd precompress` after each `fsip publish` (saves bandwidth and CPU for JSON)"));
    }
}

fn mode(cfg: &DaemonConfig, r: &mut Report, lang: Lang) {
    let shared = cfg.state.backend == Backend::Postgres;
    match cfg.mode {
        Mode::Single => {
            if cfg.state.backend == Backend::Memory || cfg.database == ":memory:" {
                r.push(Level::Warn, "state", lang.t(
                    "Zustand nur im Arbeitsspeicher – Bestellungen und Rechte gehen beim Neustart verloren",
                    "state in memory only – orders and entitlements are lost on restart"));
            } else {
                r.push(Level::Ok, "state", format!("SQLite {}", cfg.database));
            }
        }
        Mode::Cluster | Mode::Cloud => {
            if shared {
                r.push(Level::Ok, "state", "Postgres");
            } else {
                r.push(Level::Fail, "state", lang.t(
                    "mehrere Instanzen brauchen gemeinsamen Zustand: [state] backend = \"postgres\" (SQLite gilt nur für einen Rechner)",
                    "multiple instances need shared state: [state] backend = \"postgres\" (SQLite is per machine)"));
            }
            if cfg.state.has_redis() {
                r.push(Level::Ok, "state", "Redis");
            } else {
                r.push(Level::Warn, "state", lang.t(
                    "ohne Redis laufen Replay-Schutz und Begrenzung über Postgres (geht, aber mehr Last); Live-Hinweise (SSE) erreichen nur Clients derselben Instanz",
                    "without Redis, replay protection and rate limits use Postgres (works, more load); live events (SSE) only reach clients of the same instance"));
            }
            if cfg.tls.mode == TlsMode::Acme {
                r.push(Level::Warn, "tls", lang.t(
                    "ACME mit mehreren Instanzen: jede holt eigene Zertifikate (Limits von Let's Encrypt!) – TLS besser am Load Balancer",
                    "ACME with several instances: each fetches its own certificate (Let's Encrypt limits!) – terminate TLS at the load balancer"));
            }
        }
    }
    if cfg.mode == Mode::Cloud {
        if cfg.ops.listen.is_none() {
            r.push(
                Level::Warn,
                "ops",
                lang.t(
                    "kein Betriebsport ([ops] listen) – Prometheus kann /metrics nicht abholen",
                    "no ops port ([ops] listen) – Prometheus cannot scrape /metrics",
                ),
            );
        }
        if cfg.blobs.is_none() {
            r.push(Level::Warn, "store", lang.t(
                "Cloud ohne [blobs]: jede Instanz braucht eine Kopie des Stores (Volume); Objektspeicher + CDN entlastet",
                "cloud without [blobs]: each instance needs a copy of the store; object storage + CDN offloads"));
        }
    }
}

fn transport(cfg: &DaemonConfig, r: &mut Report, lang: Lang) {
    let https = cfg.public_url.starts_with("https://");
    if !https && !cfg.development_mode {
        r.push(Level::Fail, "url", lang.t(
            "public_url muss mit https:// beginnen (Clients sprechen nur verschlüsselt mit Servern)",
            "public_url must start with https://"));
    } else if cfg.development_mode {
        r.push(
            Level::Warn,
            "url",
            lang.t(
                "Entwicklungsmodus an – nur für Tests auf diesem Rechner",
                "development mode on – only for local tests",
            ),
        );
    } else {
        r.push(Level::Ok, "url", cfg.public_url.clone());
    }
    match cfg.tls.mode {
        TlsMode::Off if https => match cfg.trusted_proxies() {
            Ok(t) if t.is_empty() => r.push(Level::Warn, "proxy", lang.t(
                "TLS endet am Proxy, aber [proxy] trusted ist leer – Begrenzungen je Adresse sehen nur die Adresse des Proxys",
                "TLS ends at the proxy but [proxy] trusted is empty – per-address limits only see the proxy")),
            Ok(_) => r.push(Level::Ok, "proxy", lang.t("TLS am Proxy, Proxy-Liste gesetzt", "TLS at proxy, trusted list set")),
            Err(e) => r.push(Level::Fail, "proxy", e.to_string()),
        },
        TlsMode::Off => {}
        TlsMode::Files => tls_files(cfg, r, lang),
        TlsMode::Acme => {
            #[cfg(feature = "acme")]
            match crate::run::acme::domains(cfg) {
                Ok(d) => r.push(Level::Ok, "tls", format!("ACME {}", d.join(", "))),
                Err(e) => r.push(Level::Fail, "tls", e.to_string()),
            }
            #[cfg(not(feature = "acme"))]
            r.push(Level::Fail, "tls", lang.t("ohne Feature acme gebaut", "built without feature acme"));
            if cfg.listen.port() != 443 {
                r.push(Level::Warn, "tls", lang.t(
                    "ACME (tls-alpn-01) braucht Port 443 von außen – listen ist nicht 443 (Portweiterleitung?)",
                    "ACME (tls-alpn-01) needs port 443 from outside – listen is not 443"));
            }
        }
    }
}

fn tls_files(cfg: &DaemonConfig, r: &mut Report, lang: Lang) {
    let (Some(c), Some(k)) = (&cfg.tls.cert_file, &cfg.tls.key_file) else {
        r.push(Level::Fail, "tls", "cert_file/key_file missing");
        return;
    };
    if let Err(e) = crate::run::tls::from_files(c, k) {
        r.push(Level::Fail, "tls", e.to_string());
        return;
    }
    let days = crate::run::tls::load_pem(c, k)
        .ok()
        .and_then(|(certs, _)| certs.first().and_then(|d| crate::certinfo::not_after(d)))
        .map(|t| (t - time::OffsetDateTime::now_utc().unix_timestamp()) / 86_400);
    match days {
        Some(d) if d < 0 => r.push(
            Level::Fail,
            "tls",
            lang.t("Zertifikat ist abgelaufen", "certificate expired"),
        ),
        Some(d) if d < 14 => r.push(
            Level::Warn,
            "tls",
            format!(
                "{} {d} {}",
                lang.t("Zertifikat läuft in", "certificate expires in"),
                lang.t("Tagen ab", "days")
            ),
        ),
        Some(d) => r.push(
            Level::Ok,
            "tls",
            format!(
                "{} {d} {}",
                lang.t("Zertifikat gültig noch", "certificate valid for"),
                lang.t("Tage", "days")
            ),
        ),
        None => r.push(
            Level::Warn,
            "tls",
            lang.t("Ablaufdatum nicht lesbar", "expiry not readable"),
        ),
    }
}

async fn ports(cfg: &DaemonConfig, r: &mut Report, lang: Lang) {
    let mut addrs = vec![("listen", cfg.listen)];
    if let Some(a) = cfg.ops.listen {
        addrs.push(("ops", a));
    }
    if let Some(a) = cfg.tls.redirect_http {
        addrs.push(("redirect", a));
    }
    if let (true, Some(a)) = (cfg.admin.enabled, cfg.admin.listen) {
        addrs.push(("admin", a));
    }
    for (name, a) in addrs {
        match tokio::net::TcpListener::bind(a).await {
            Ok(_) => r.push(
                Level::Ok,
                "port",
                format!("{name} {a} {}", lang.t("frei", "free")),
            ),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => r.push(
                Level::Warn,
                "port",
                format!(
                    "{name} {a}: {}",
                    lang.t(
                        "belegt – läuft der Server schon? (`fsip-serverd status`)",
                        "in use – already running? (`fsip-serverd status`)"
                    )
                ),
            ),
            Err(e) => r.push(
                Level::Fail,
                "port",
                format!("{name} {a}: {e}{}", crate::run::error::bind_hint(a, &e)),
            ),
        }
    }
}

/// Administration `admin@1`: configuration, online keys, state in the root, admin keys.
async fn admin(
    cfg: &DaemonConfig,
    s: &fsip_server::FsipServer,
    pass: Option<&str>,
    r: &mut Report,
    lang: Lang,
) {
    if !cfg.admin.enabled {
        r.push(
            Level::Ok,
            "admin",
            lang.t(
                "aus (Veröffentlichen per Dateien)",
                "off (publishing via files)",
            ),
        );
        return;
    }
    let st = match cfg.admin_state(s, pass) {
        Ok(Some(st)) => st,
        Ok(None) => return,
        Err(e) => {
            r.push(Level::Fail, "admin", e.to_string());
            return;
        }
    };
    let place = match cfg.admin.mount() {
        fsip_server::daemon::admin::AdminMount::Listen(a) => a.to_string(),
        fsip_server::daemon::admin::AdminMount::Path(p) => p,
    };
    r.push(Level::Ok, "admin", format!("admin@1 {place}"));
    if cfg.admin.listen.is_some_and(|a| !a.ip().is_loopback()) && cfg.admin.allow.is_empty() {
        r.push(
            Level::Warn,
            "admin",
            lang.t(
                "Verwaltung aus dem Netz erreichbar – Firewall oder admin.allow setzen",
                "admin interface reachable from the network – use a firewall or admin.allow",
            ),
        );
    }
    let live = fsip_server::admin::publish::load_live(&st).await.ok();
    let root = live
        .as_ref()
        .and_then(fsip_server::admin::publish::Live::latest_root);
    for k in fsip_server::admin::manage::online_keys(&st, root.as_ref()) {
        if k.in_root {
            r.push(
                Level::Ok,
                "admin",
                format!(
                    "{} {} {}",
                    k.role,
                    lang.t("signiert der Server", "signed by the server"),
                    k.key_id
                ),
            );
        } else {
            r.push(
                Level::Warn,
                "admin",
                format!(
                    "{} {}: {}",
                    k.role,
                    k.key_id,
                    lang.t(
                        "noch nicht in der Root – in FSIP Studio „Server koppeln“ abschließen (oder `fsip keys trust-server`)",
                        "not in the root yet – finish “Connect server” in FSIP Studio (or `fsip keys trust-server`)"
                    )
                ),
            );
        }
    }
    match st.ctx.stores.admin.keys() {
        Ok(k) if k.is_empty() => r.push(
            Level::Warn,
            "admin",
            lang.t(
                "noch kein Admin-Schlüssel: `fsip-serverd admin pair` und Code in FSIP Studio eingeben",
                "no admin key yet: run `fsip-serverd admin pair` and enter the code in FSIP Studio",
            ),
        ),
        Ok(k) => r.push(Level::Ok, "admin", format!("{} {}", k.len(), lang.t("Admin-Schlüssel", "admin keys"))),
        Err(e) => r.push(Level::Fail, "admin", e.to_string()),
    }
    let mut after = 0;
    let mut all = Vec::new();
    while let Ok(page) = st.ctx.stores.admin.audit_list(after, 1000) {
        let Some(l) = page.last() else { break };
        after = l.seq;
        all.extend(page);
    }
    match fsip_admin::audit::verify_chain(&all, None) {
        Ok(()) => r.push(
            Level::Ok,
            "audit",
            format!(
                "{} {}",
                all.len(),
                lang.t("Einträge, Kette in Ordnung", "entries, chain intact")
            ),
        ),
        Err(e) => r.push(Level::Fail, "audit", e.to_string()),
    }
}

/// All checks. Builds the server once (keys, root, database, Redis).
pub async fn run(cfg: &DaemonConfig, lang: Lang) -> Report {
    let mut r = Report::default();
    r.push(
        Level::Ok,
        "config",
        format!("{} ({})", lang.t("gelesen", "loaded"), cfg.mode.as_str()),
    );
    transport(cfg, &mut r, lang);
    store_dir(cfg, &mut r, lang);
    mode(cfg, &mut r, lang);
    if cfg.auth.is_none() {
        r.push(
            Level::Ok,
            "auth",
            lang.t(
                "keine Anmeldung (öffentlicher Store)",
                "no sign-in (public store)",
            ),
        );
    }
    let pass = cfg.passphrase_from_env();
    match cfg.build_checked(pass.as_deref().map(String::as_str)).await {
        Ok(s) => {
            r.push(
                Level::Ok,
                "server",
                format!("server_id {}", s.ctx.server_id.0),
            );
            match s.ctx.stores.ready() {
                Ok(()) => r.push(
                    Level::Ok,
                    "state",
                    lang.t("Speicher erreichbar", "storage reachable"),
                ),
                Err(e) => r.push(Level::Fail, "state", e.to_string()),
            }
            admin(cfg, &s, pass.as_deref().map(String::as_str), &mut r, lang).await;
        }
        Err(e) => r.push(Level::Fail, "server", e.to_string()),
    }
    ports(cfg, &mut r, lang).await;
    r
}
