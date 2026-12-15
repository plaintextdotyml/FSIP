//! The wizard's answers: from flags, otherwise asked, otherwise the suggestion.

use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Args, ValueEnum};
use fsip_server::daemon::ops::Mode;

use super::ask::Ask;
use super::defaults::Places;
use crate::lang::Lang;
use crate::service::Kind;

/// Mode (flag).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ModeArg {
    /// One machine, one process.
    Single,
    /// Multiple instances behind a load balancer.
    Cluster,
    /// Kubernetes, object storage, CDN.
    Cloud,
}

/// Sign-in (flag).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum AuthArg {
    /// No accounts: public store.
    None,
    /// Existing OpenID Connect issuer.
    Oidc,
    /// Bundled Keycloak template.
    Keycloak,
}

/// TLS (flag).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TlsArg {
    /// Automatic via Let's Encrypt.
    Acme,
    /// Own certificate.
    Files,
    /// TLS am Load Balancer / Reverse-Proxy.
    Proxy,
    /// No TLS (development on this machine only).
    Off,
}

/// Flags of `fsip-serverd setup`. Everything missing is asked
/// (or suggested with `--non-interactive`).
#[derive(Debug, Clone, Default, Args)]
pub struct SetupArgs {
    /// Ask nothing: missing details get the suggestion.
    #[arg(short = 'y', long)]
    pub non_interactive: bool,
    /// Mode.
    #[arg(long, value_enum)]
    pub mode: Option<ModeArg>,
    /// Domain clients use to reach the server (e.g. store.example.de).
    #[arg(long)]
    pub domain: Option<String>,
    /// Public URL instead of `https://<domain>` (e.g. with a port).
    #[arg(long)]
    pub public_url: Option<String>,
    /// Port the server listens on.
    #[arg(long)]
    pub port: Option<u16>,
    /// Data directory (database, certificates).
    #[arg(long)]
    pub data_dir: Option<PathBuf>,
    /// Output directory of `fsip publish`.
    #[arg(long)]
    pub store_dir: Option<PathBuf>,
    /// Sign-in.
    #[arg(long, value_enum)]
    pub auth: Option<AuthArg>,
    /// Issuer of the sign-in service (OIDC).
    #[arg(long)]
    pub issuer: Option<String>,
    /// Key of role entitlements (`fsip keys export --role entitlements`).
    #[arg(long)]
    pub entitlements_key: Option<PathBuf>,
    /// TLS.
    #[arg(long, value_enum)]
    pub tls: Option<TlsArg>,
    /// Certificate chain (PEM) with `--tls files`.
    #[arg(long)]
    pub cert: Option<PathBuf>,
    /// Private key (PEM) with `--tls files`.
    #[arg(long)]
    pub key: Option<PathBuf>,
    /// Contact for Let's Encrypt.
    #[arg(long)]
    pub acme_email: Option<String>,
    /// Trusted proxies (repeatable), with `--tls proxy`.
    #[arg(long = "trusted-proxy")]
    pub trusted_proxies: Vec<String>,
    /// File with the Postgres URL (multiple instances).
    #[arg(long)]
    pub postgres_url_file: Option<PathBuf>,
    /// File with the Redis URL (multiple instances).
    #[arg(long)]
    pub redis_url_file: Option<PathBuf>,
    /// Ops port for /metrics, /livez, /readyz (e.g. 127.0.0.1:9090).
    #[arg(long)]
    pub ops_listen: Option<SocketAddr>,
    /// Kind of service (default: matching the system).
    #[arg(long, value_enum)]
    pub service: Option<Kind>,
    /// Do not prepare a service.
    #[arg(long)]
    pub no_service: bool,
    /// Install and start the service right away (needs administrator rights).
    #[arg(long)]
    pub install_service: bool,
    /// Service user.
    #[arg(long, default_value = "fsip")]
    pub user: String,
    /// Program the service starts (default: this one).
    #[arg(long)]
    pub binary: Option<PathBuf>,
    /// Overwrite existing files.
    #[arg(long)]
    pub force: bool,
    /// Administration with FSIP Studio (admin@1) off.
    #[arg(long)]
    pub no_admin: bool,
    /// Port of the admin interface (default 8444).
    #[arg(long, conflicts_with = "admin_path")]
    pub admin_port: Option<u16>,
    /// Administration under this path on the main port instead of its own port
    /// (e.g. `/fsip-admin`; behind a reverse proxy with its HTTPS).
    #[arg(long)]
    pub admin_path: Option<String>,
    /// IP address the server binds to (e.g. 127.0.0.1 behind a
    /// reverse proxy on the same machine; default: all addresses).
    #[arg(long)]
    pub bind: Option<std::net::IpAddr>,
    /// Do not renew the timestamp automatically (then `fsip renew` at the operator).
    #[arg(long)]
    pub no_renew: bool,
    /// Operator: private or business (hint about the imprint obligation).
    #[arg(long, value_enum)]
    pub operator: Option<OperatorArg>,
}

/// Who runs the store (for the hint about the imprint obligation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OperatorArg {
    /// Private (not commercial).
    Private,
    /// Business or commercial.
    Business,
}

/// Administration with FSIP Studio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminAnswers {
    /// Listen address of the interface (`None`: under [`Self::path`] on the main port).
    pub listen: Option<SocketAddr>,
    /// Path on the main port (instead of its own port).
    pub path: Option<String>,
    /// Address FSIP Studio enters.
    pub url: String,
    /// Online key `timestamp`.
    pub timestamp_key: PathBuf,
    /// Renew automatically.
    pub renew: bool,
}

/// Sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Auth {
    /// Public store.
    None,
    /// Existing issuer.
    Oidc(String),
    /// Keycloak from the template.
    Keycloak(String),
}

/// TLS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tls {
    /// ACME with optional e-mail.
    Acme(Option<String>),
    /// Own certificate.
    Files(PathBuf, PathBuf),
    /// At the proxy, with a list of trusted proxies.
    Proxy(Vec<String>),
    /// Development.
    Off,
}

/// All answers.
#[derive(Debug, Clone)]
pub struct Answers {
    /// Mode.
    pub mode: Mode,
    /// Public URL.
    pub public_url: String,
    /// Development mode (http://localhost).
    pub development: bool,
    /// Listen address.
    pub listen: SocketAddr,
    /// Data directory.
    pub data_dir: PathBuf,
    /// Store.
    pub store_dir: PathBuf,
    /// Sign-in.
    pub auth: Auth,
    /// Key of role entitlements.
    pub entitlements_key: Option<PathBuf>,
    /// TLS.
    pub tls: Tls,
    /// Postgres URL (file).
    pub postgres_url_file: Option<PathBuf>,
    /// Redis URL (file).
    pub redis_url_file: Option<PathBuf>,
    /// Ops port.
    pub ops_listen: Option<SocketAddr>,
    /// Service.
    pub service: Option<Kind>,
    /// Configuration file.
    pub config_path: PathBuf,
    /// Administration with FSIP Studio (`None` = off).
    pub admin: Option<AdminAnswers>,
    /// Commercial operator.
    pub business: bool,
}

fn host_of(domain: &str) -> String {
    let d = domain.trim();
    let d = d
        .strip_prefix("https://")
        .or_else(|| d.strip_prefix("http://"))
        .unwrap_or(d);
    d.split(['/', '?']).next().unwrap_or(d).to_owned()
}

fn is_local(host: &str) -> bool {
    let h = host.split(':').next().unwrap_or(host);
    h == "localhost" || h == "127.0.0.1" || h == "[::1]" || h.ends_with(".localhost")
}

/// Path of the administration on the main port: `/name`, only letters, digits, `-`, `_`, `/`.
fn admin_path(p: &str) -> Option<String> {
    let p = format!("/{}", p.trim().trim_matches('/'));
    let ok = p.len() > 1
        && p.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/'))
        && !p.contains("//")
        && !p.starts_with("/.well-known")
        && !p.starts_with("/fsip/");
    ok.then_some(p)
}

/// Collects the answers.
pub fn gather(
    a: &SetupArgs,
    ask: &mut dyn Ask,
    lang: Lang,
    places: &Places,
    config: Option<PathBuf>,
) -> Answers {
    let t = |de, en| lang.t(de, en).to_owned();
    let mode = match a.mode {
        Some(ModeArg::Single) => Mode::Single,
        Some(ModeArg::Cluster) => Mode::Cluster,
        Some(ModeArg::Cloud) => Mode::Cloud,
        None => match ask.choose(
            &t("Wie soll der Server laufen?", "How will the server run?"),
            &[
                lang.t(
                    "Ein Rechner/VPS, alles in einem Prozess (Indie)",
                    "One machine/VPS, everything in one process (indie)",
                ),
                lang.t(
                    "Mehrere Instanzen hinter einem Load Balancer",
                    "Several instances behind a load balancer",
                ),
                lang.t(
                    "Cloud/Kubernetes mit Objektspeicher und CDN",
                    "Cloud/Kubernetes with object storage and CDN",
                ),
            ],
            0,
        ) {
            1 => Mode::Cluster,
            2 => Mode::Cloud,
            _ => Mode::Single,
        },
    };
    let domain = match (&a.public_url, &a.domain) {
        (Some(u), _) => host_of(u),
        (None, Some(d)) => host_of(d),
        (None, None) => host_of(&ask.text(
            &t(
                "Domain des Servers (z. B. store.example.de; localhost zum Ausprobieren)",
                "Server domain (e.g. store.example.com; localhost to try it out)",
            ),
            "localhost",
        )),
    };
    let local = is_local(&domain);
    let tls = match a.tls {
        Some(TlsArg::Acme) => Tls::Acme(None),
        Some(TlsArg::Files) => Tls::Files(PathBuf::new(), PathBuf::new()),
        Some(TlsArg::Proxy) => Tls::Proxy(Vec::new()),
        Some(TlsArg::Off) => Tls::Off,
        None if local => Tls::Off,
        None => {
            let def = if mode == Mode::Single { 0 } else { 2 };
            match ask.choose(
                &t("Wer kümmert sich um HTTPS?", "Who handles HTTPS?"),
                &[
                    lang.t(
                        "Der Server selbst, Zertifikat automatisch von Let's Encrypt",
                        "The server itself, certificate from Let's Encrypt",
                    ),
                    lang.t(
                        "Der Server selbst, mit eigenem Zertifikat (PEM-Dateien)",
                        "The server itself, with my own certificate (PEM files)",
                    ),
                    lang.t(
                        "Ein Load Balancer/Reverse-Proxy davor (nginx, HAProxy, Caddy, Cloud)",
                        "A load balancer/reverse proxy in front (nginx, HAProxy, Caddy, cloud)",
                    ),
                ],
                def,
            ) {
                0 => Tls::Acme(None),
                1 => Tls::Files(PathBuf::new(), PathBuf::new()),
                _ => Tls::Proxy(Vec::new()),
            }
        }
    };
    let tls = match tls {
        Tls::Acme(_) => Tls::Acme(a.acme_email.clone().or_else(|| {
            let e = ask.text(
                &t(
                    "E-Mail für Let's Encrypt (Warnungen vor Ablauf; leer = keine)",
                    "E-mail for Let's Encrypt (expiry warnings; empty = none)",
                ),
                "",
            );
            (!e.is_empty()).then_some(e)
        })),
        Tls::Files(..) => {
            let cert = a.cert.clone().unwrap_or_else(|| {
                ask.text(
                    &t("Zertifikatskette (PEM)", "Certificate chain (PEM)"),
                    "/etc/fsip/tls/fullchain.pem",
                )
                .into()
            });
            let key = a.key.clone().unwrap_or_else(|| {
                ask.text(
                    &t("Privater Schlüssel (PEM)", "Private key (PEM)"),
                    "/etc/fsip/tls/privkey.pem",
                )
                .into()
            });
            Tls::Files(cert, key)
        }
        Tls::Proxy(_) => {
            let list = if a.trusted_proxies.is_empty() {
                let def = if mode == Mode::Single {
                    "127.0.0.1, ::1"
                } else {
                    "10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16"
                };
                ask.text(
                    &t(
                        "Adressen der Proxys/Load Balancer (Komma-getrennt)",
                        "Addresses of the proxies/load balancers (comma-separated)",
                    ),
                    def,
                )
                .split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
            } else {
                a.trusted_proxies.clone()
            };
            Tls::Proxy(list)
        }
        Tls::Off => Tls::Off,
    };
    let development = matches!(tls, Tls::Off) && local;
    let default_port = match tls {
        Tls::Acme(_) | Tls::Files(..) => 443,
        _ => 8080,
    };
    let port = a.port.unwrap_or_else(|| {
        ask.text(&t("Port", "Port"), &default_port.to_string())
            .parse()
            .unwrap_or(default_port)
    });
    let public_url = a.public_url.clone().unwrap_or_else(|| {
        if development {
            format!(
                "http://{}:{port}",
                domain.split(':').next().unwrap_or("localhost")
            )
        } else {
            format!("https://{domain}")
        }
    });
    let ip: std::net::IpAddr = match a.bind {
        Some(ip) => ip,
        None if development => [127, 0, 0, 1].into(),
        None => [0, 0, 0, 0].into(),
    };
    let listen = SocketAddr::from((ip, port));
    let data_dir = a.data_dir.clone().unwrap_or_else(|| {
        ask.text(
            &t(
                "Datenverzeichnis (Datenbank, Zertifikate)",
                "Data directory (database, certificates)",
            ),
            &places.data.to_string_lossy(),
        )
        .into()
    });
    let store_dir = a.store_dir.clone().unwrap_or_else(|| {
        ask.text(
            &t(
                "Store-Verzeichnis (Ausgabe von `fsip publish`)",
                "Store directory (output of `fsip publish`)",
            ),
            &places.store.to_string_lossy(),
        )
        .into()
    });
    let auth = match a.auth {
        Some(AuthArg::None) => Auth::None,
        Some(AuthArg::Oidc) => Auth::Oidc(String::new()),
        Some(AuthArg::Keycloak) => Auth::Keycloak(String::new()),
        None => match ask.choose(
            &t(
                "Anmeldung für Konten (Käufe, Rechte)?",
                "Sign-in for accounts (purchases, entitlements)?",
            ),
            &[
                lang.t(
                    "Keine – öffentlicher Store, nur kostenlose Inhalte",
                    "None – public store, free content only",
                ),
                lang.t(
                    "Vorhandener Anmeldedienst (OpenID Connect, z. B. Keycloak, Auth0, Entra ID)",
                    "Existing sign-in service (OpenID Connect, e.g. Keycloak, Auth0, Entra ID)",
                ),
                lang.t(
                    "Mitgelieferte Keycloak-Vorlage (eigener Anmeldedienst)",
                    "Bundled Keycloak template (own sign-in service)",
                ),
            ],
            0,
        ) {
            1 => Auth::Oidc(String::new()),
            2 => Auth::Keycloak(String::new()),
            _ => Auth::None,
        },
    };
    let root = domain.split(':').next().unwrap_or(&domain).to_owned();
    let auth = match auth {
        Auth::None => Auth::None,
        Auth::Oidc(_) => Auth::Oidc(a.issuer.clone().unwrap_or_else(|| {
            ask.text(
                &t(
                    "Issuer-Adresse (genau wie im Token)",
                    "Issuer URL (exactly as in the token)",
                ),
                &format!("https://login.{root}/realms/fsip"),
            )
        })),
        Auth::Keycloak(_) => Auth::Keycloak(a.issuer.clone().unwrap_or_else(|| {
            let def = if development {
                "http://localhost:8081/realms/fsip".to_owned()
            } else {
                format!("https://login.{root}/realms/fsip")
            };
            ask.text(
                &t(
                    "Adresse von Keycloak (Issuer des Realms fsip)",
                    "Keycloak address (issuer of realm fsip)",
                ),
                &def,
            )
        })),
    };
    let config_path = config.unwrap_or_else(|| places.config.clone());
    let config_dir = config_path.parent().map(PathBuf::from).unwrap_or_default();
    let entitlements_key = match auth {
        Auth::None => None,
        _ => Some(a.entitlements_key.clone().unwrap_or_else(|| {
            ask.text(
                &t(
                    "Schlüssel der Rolle entitlements (`fsip keys export --role entitlements`)",
                    "Key of role entitlements (`fsip keys export --role entitlements`)",
                ),
                &config_dir.join("entitlements.key.json").to_string_lossy(),
            )
            .into()
        })),
    };
    let shared = mode != Mode::Single;
    let postgres_url_file = shared.then(|| {
        a.postgres_url_file.clone().unwrap_or_else(|| {
            ask.text(
                &t(
                    "Datei mit der Postgres-Adresse (postgres://…)",
                    "File with the Postgres URL (postgres://…)",
                ),
                &config_dir.join("postgres-url").to_string_lossy(),
            )
            .into()
        })
    });
    let redis_url_file = shared.then(|| {
        a.redis_url_file.clone().unwrap_or_else(|| {
            ask.text(
                &t(
                    "Datei mit der Redis-Adresse (redis://…)",
                    "File with the Redis URL (redis://…)",
                ),
                &config_dir.join("redis-url").to_string_lossy(),
            )
            .into()
        })
    });
    let ops_listen = a.ops_listen.or_else(|| match mode {
        Mode::Single => None,
        Mode::Cluster => Some(SocketAddr::from(([127, 0, 0, 1], 9090))),
        Mode::Cloud => Some(SocketAddr::from(([0, 0, 0, 0], 9090))),
    });
    let service = if a.no_service || mode == Mode::Cloud {
        None
    } else {
        a.service.or_else(Kind::current)
    };
    let admin = if a.no_admin
        || !ask.yes(
            &t(
                "Inhalte mit FSIP Studio vom eigenen Rechner hochladen (Verwaltungsschnittstelle, empfohlen)?",
                "Upload content with FSIP Studio from your own computer (admin interface, recommended)?",
            ),
            true,
        ) {
        None
    } else if let Some(path) = a.admin_path.as_deref().and_then(admin_path) {
        let renew = !a.no_renew;
        Some(AdminAnswers {
            listen: None,
            url: format!("{}{path}", public_url.trim_end_matches('/')),
            path: Some(path),
            timestamp_key: data_dir.join("timestamp.key"),
            renew,
        })
    } else {
        let port = a.admin_port.unwrap_or_else(|| {
            ask.text(
                &t(
                    "Port der Verwaltung (nur für FSIP Studio, eigener Port)",
                    "Admin port (only for FSIP Studio, separate port)",
                ),
                "8444",
            )
            .parse()
            .unwrap_or(8444)
        });
        let renew = !a.no_renew
            && ask.yes(
                &t(
                    "Soll der Server den Zeitstempel selbst erneuern (kein cron-Job nötig)?",
                    "Should the server renew the timestamp itself (no cron job needed)?",
                ),
                true,
            );
        let host = domain.split(':').next().unwrap_or(&domain);
        let url = if development {
            format!("http://{host}:{port}")
        } else {
            format!("https://{host}:{port}")
        };
        Some(AdminAnswers {
            listen: Some(SocketAddr::from((ip, port))),
            path: None,
            url,
            timestamp_key: data_dir.join("timestamp.key"),
            renew,
        })
    };
    let business = match a.operator {
        Some(OperatorArg::Business) => true,
        Some(OperatorArg::Private) => false,
        None => {
            ask.choose(
                &t(
                    "Betreibst du den Store privat oder gewerblich?",
                    "Do you run the store privately or as a business?",
                ),
                &[
                    lang.t(
                        "Privat (Hobby, Familie, ohne Einnahmen)",
                        "Private (hobby, family, no income)",
                    ),
                    lang.t(
                        "Gewerblich oder geschäftsmäßig (auch kostenlose Angebote eines Unternehmens, Verein, Werbung, Verkauf)",
                        "Business or commercial (including free offers of a company, club, ads, sales)",
                    ),
                ],
                0,
            ) == 1
        }
    };
    Answers {
        mode,
        public_url,
        development,
        listen,
        data_dir,
        store_dir,
        auth,
        entitlements_key,
        tls,
        postgres_url_file,
        redis_url_file,
        ops_listen,
        service,
        config_path,
        admin,
        business,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::ask::{Defaults, Scripted};

    fn places() -> Places {
        Places {
            config: "/etc/fsip/fsip-serverd.toml".into(),
            data: "/var/lib/fsip".into(),
            store: "/srv/fsip/public".into(),
            binary: "/usr/local/bin/fsip-serverd".into(),
        }
    }

    #[test]
    fn non_interactive_with_domain() {
        let a = SetupArgs {
            domain: Some("store.example.de".into()),
            ..SetupArgs::default()
        };
        let x = gather(&a, &mut Defaults, Lang::De, &places(), None);
        assert_eq!(x.mode, Mode::Single);
        assert_eq!(x.public_url, "https://store.example.de");
        assert_eq!(x.tls, Tls::Acme(None));
        assert_eq!(x.listen.port(), 443);
        assert_eq!(x.auth, Auth::None);
        assert!(x.entitlements_key.is_none());
    }

    #[test]
    fn behind_proxy_with_path_and_binding() {
        let a = SetupArgs {
            domain: Some("store.example.de".into()),
            tls: Some(TlsArg::Proxy),
            trusted_proxies: vec!["127.0.0.1".into()],
            bind: Some([127, 0, 0, 1].into()),
            port: Some(8480),
            admin_path: Some("fsip-admin/".into()),
            ..SetupArgs::default()
        };
        let x = gather(&a, &mut Defaults, Lang::En, &places(), None);
        assert_eq!(x.listen.to_string(), "127.0.0.1:8480");
        let ad = x.admin.unwrap();
        assert_eq!(ad.listen, None);
        assert_eq!(ad.path.as_deref(), Some("/fsip-admin"));
        assert_eq!(ad.url, "https://store.example.de/fsip-admin");
        assert_eq!(admin_path("/.well-known/x"), None);
        assert_eq!(admin_path("a//b"), None);
        assert_eq!(admin_path("/"), None);
    }

    #[test]
    fn local_is_development() {
        let x = gather(
            &SetupArgs::default(),
            &mut Defaults,
            Lang::En,
            &places(),
            None,
        );
        assert!(x.development);
        assert_eq!(x.public_url, "http://localhost:8080");
        assert_eq!(x.listen.ip().to_string(), "127.0.0.1");
    }

    #[test]
    fn interactive_cluster_with_keycloak() {
        let answers = [
            "2",
            "shop.example.org",
            "",
            "",
            "",
            "",
            "",
            "3",
            "",
            "",
            "",
            "",
        ];
        let mut s = Scripted(answers.iter().map(|s| (*s).to_owned()).collect());
        let x = gather(&SetupArgs::default(), &mut s, Lang::De, &places(), None);
        assert_eq!(x.mode, Mode::Cluster);
        assert!(matches!(x.tls, Tls::Proxy(ref l) if l.len() == 3));
        assert_eq!(x.listen.port(), 8080);
        assert_eq!(
            x.auth,
            Auth::Keycloak("https://login.shop.example.org/realms/fsip".into())
        );
        assert!(x.postgres_url_file.is_some());
        assert_eq!(x.ops_listen.unwrap().port(), 9090);
    }
}
