//! `fsip-serverd admin …`: administration on the server itself: register admin keys,
//! issue pairing codes, create online keys, verify the audit log, and the
//! emergency command for a rollback. These commands only run with access to the
//! server (configuration and state), never over the network.

use std::path::{Path, PathBuf};

use base64::Engine;
use clap::Subcommand;
use fsip_admin::Role;
use fsip_admin::proto::AddKeyRequest;
use fsip_server::admin::manage;
use fsip_server::daemon::DaemonConfig;
use fsip_trust::KeyPair;

use crate::lang::Lang;

/// Actions.
#[derive(Debug, Subcommand)]
pub enum AdminAction {
    /// Register an admin key (public, Base64) directly.
    Add {
        /// Public key (Base64) or a file containing it.
        #[arg(long)]
        key: String,
        /// Display name (e.g. "Anna's laptop").
        #[arg(long)]
        name: String,
        /// Role: owner, publisher, support, readonly.
        #[arg(long, default_value = "owner")]
        role: String,
        /// Items (role publisher only), comma-separated.
        #[arg(long, value_delimiter = ',')]
        items: Vec<String>,
    },
    /// Issue a single-use pairing code for FSIP Studio (valid for at most 15 minutes).
    Pair {
        /// Role of the new key.
        #[arg(long, default_value = "owner")]
        role: String,
        /// Items (role publisher only).
        #[arg(long, value_delimiter = ',')]
        items: Vec<String>,
        /// Validity in minutes (1–15).
        #[arg(long, default_value_t = 10)]
        minutes: u32,
    },
    /// List registered admin keys.
    List,
    /// Remove an admin key (never the last owner).
    Remove {
        /// Key ID (hex).
        #[arg(long)]
        key_id: String,
    },
    /// Create an online key for the server (timestamp or snapshot).
    Keygen {
        /// Role.
        #[arg(long, default_value = "timestamp")]
        role: String,
        /// Target file (never overwritten).
        #[arg(long)]
        out: PathBuf,
        /// As a hex seed instead of sealed (e.g. for a secret store).
        #[arg(long)]
        plain: bool,
    },
    /// Show the audit log and verify the hash chain.
    Audit {
        /// Show only the last N entries.
        #[arg(long, default_value_t = 50)]
        last: usize,
    },
    /// Emergency: allow exactly one publication with a rollback (logged).
    AllowRollback {
        /// Minutes (1–60).
        #[arg(long, default_value_t = 10)]
        minutes: u32,
        /// Reason (required, goes into the audit log).
        #[arg(long)]
        reason: String,
    },
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn role(s: &str) -> Result<Role, String> {
    Role::parse(s).ok_or_else(|| format!("role {s:?}: owner, publisher, support, readonly"))
}

fn public_arg(s: &str) -> Result<String, String> {
    let p = Path::new(s);
    let text = if p.is_file() {
        std::fs::read_to_string(p).map_err(|e| format!("{s}: {e}"))?
    } else {
        s.to_owned()
    };
    Ok(text.trim().to_owned())
}

/// Runs an action.
pub fn run(cfg: &DaemonConfig, action: &AdminAction, lang: Lang) -> Result<(), String> {
    if let AdminAction::Keygen { role, out, plain } = action {
        return keygen(cfg, role, out, *plain, lang);
    }
    let stores = cfg
        .state
        .build(&cfg.database)
        .map_err(|e| e.to_string())?
        .stores;
    match action {
        AdminAction::Add {
            key,
            name,
            role: r,
            items,
        } => {
            let k = manage::register_key(
                &stores,
                now(),
                &AddKeyRequest {
                    public: public_arg(key)?,
                    name: name.clone(),
                    role: role(r)?,
                    items: items.clone(),
                },
                "local",
            )
            .map_err(|e| e.to_string())?;
            manage::audit_local(
                &stores,
                now(),
                "keys.add",
                &k.key_id,
                &format!("{} as {}", k.name, k.role.as_str()),
            )
            .map_err(|e| e.to_string())?;
            println!(
                "{} {} ({}, {})",
                lang.t("Registriert:", "Registered:"),
                k.key_id,
                k.name,
                k.role.as_str()
            );
        }
        AdminAction::Pair {
            role: r,
            items,
            minutes,
        } => {
            let p = manage::issue_pairing_code(&stores, now(), role(r)?, items, *minutes, "local")
                .map_err(|e| e.to_string())?;
            manage::audit_local(
                &stores,
                now(),
                "pairing.create",
                "",
                &format!("role {r}, valid until {}", p.expires),
            )
            .map_err(|e| e.to_string())?;
            println!(
                "{}\n\n    {}\n",
                lang.t(
                    "Kopplungscode für FSIP Studio:",
                    "Pairing code for FSIP Studio:"
                ),
                p.code
            );
            println!(
                "{} {}. {}",
                lang.t("Gültig bis", "Valid until"),
                p.expires,
                lang.t(
                    "Nur einmal verwendbar. Nicht per E-Mail oder Chat weitergeben.",
                    "Single use. Do not send it by email or chat."
                )
            );
        }
        AdminAction::List => {
            let keys = stores.admin.keys().map_err(|e| e.to_string())?;
            if keys.is_empty() {
                println!("{}", lang.t("Keine Admin-Schlüssel. Mit `fsip-serverd admin pair` einen Kopplungscode ausgeben.", "No admin keys. Issue a pairing code with `fsip-serverd admin pair`."));
            }
            for k in keys {
                println!(
                    "{}  {:<9} {}  {} {}{}",
                    k.key_id,
                    k.role.as_str(),
                    k.name,
                    lang.t("seit", "since"),
                    k.added,
                    if k.items.is_empty() {
                        String::new()
                    } else {
                        format!("  [{}]", k.items.join(", "))
                    }
                );
            }
        }
        AdminAction::Remove { key_id } => {
            match stores.admin.remove_key(key_id).map_err(|e| e.to_string())? {
                fsip_server::store::admin::RemoveKey::Removed => {
                    manage::audit_local(&stores, now(), "keys.remove", key_id, "")
                        .map_err(|e| e.to_string())?;
                    println!("{}", lang.t("Entfernt.", "Removed."));
                }
                fsip_server::store::admin::RemoveKey::NotFound => {
                    return Err(lang.t("unbekannter Schlüssel", "unknown key").into());
                }
                fsip_server::store::admin::RemoveKey::LastOwner => {
                    return Err(lang
                        .t("der letzte owner bleibt", "the last owner stays")
                        .into());
                }
            }
        }
        AdminAction::Audit { last } => {
            let mut all = Vec::new();
            let mut after = 0;
            loop {
                let page = stores
                    .admin
                    .audit_list(after, 1000)
                    .map_err(|e| e.to_string())?;
                let Some(l) = page.last() else { break };
                after = l.seq;
                all.extend(page);
            }
            let verdict = fsip_admin::audit::verify_chain(&all, None);
            for e in all.iter().skip(all.len().saturating_sub(*last)) {
                println!(
                    "{:>6} {} {:<20} {:<8} {} {} {}",
                    e.seq,
                    e.time,
                    e.action,
                    format!("{:?}", e.result).to_lowercase(),
                    e.key_id.get(..12).unwrap_or(&e.key_id),
                    e.target,
                    e.detail
                );
            }
            match verdict {
                Ok(()) => println!(
                    "{} ({} {})",
                    lang.t("Kette in Ordnung", "Chain intact"),
                    all.len(),
                    lang.t("Einträge", "entries")
                ),
                Err(e) => {
                    return Err(format!(
                        "{}: {e}",
                        lang.t("Kette beschädigt", "Chain damaged")
                    ));
                }
            }
        }
        AdminAction::AllowRollback { minutes, reason } => {
            manage::allow_rollback(&stores, now(), *minutes, reason).map_err(|e| e.to_string())?;
            println!(
                "{}",
                lang.t(
                    "Freigabe gesetzt: die nächste Veröffentlichung darf einen Rückschritt enthalten (protokolliert).",
                    "Allowed: the next publish may contain a rollback (logged)."
                )
            );
        }
        AdminAction::Keygen { .. } => {}
    }
    Ok(())
}

fn keygen(
    cfg: &DaemonConfig,
    role: &str,
    out: &Path,
    plain: bool,
    lang: Lang,
) -> Result<(), String> {
    if !matches!(role, "timestamp" | "snapshot") {
        return Err(lang
            .t("nur timestamp oder snapshot", "only timestamp or snapshot")
            .into());
    }
    if out.exists() {
        return Err(format!(
            "{}: {}",
            out.display(),
            lang.t("existiert schon", "already exists")
        ));
    }
    let kp = KeyPair::generate();
    let bytes = if plain {
        hex::encode(*kp.secret_bytes()).into_bytes()
    } else {
        let pass = cfg.passphrase_from_env().ok_or_else(|| {
            format!(
                "{} {} {}",
                lang.t("Passphrase fehlt:", "Passphrase missing:"),
                cfg.passphrase_env,
                lang.t("setzen oder --plain", "or use --plain")
            )
        })?;
        fsip_keyfile::KeyFile::seal(role, &kp, &pass, fsip_keyfile::KdfParams::default())
            .and_then(|f| f.to_json())
            .map_err(|e| e.to_string())?
    };
    write_private(out, &bytes)?;
    println!("{} {}", lang.t("Geschrieben:", "Written:"), out.display());
    println!("{} {}", lang.t("Schlüssel-ID:", "Key ID:"), kp.key_id());
    println!(
        "{} {}",
        lang.t("Öffentlich:", "Public:"),
        base64::engine::general_purpose::STANDARD.encode(kp.public_key().to_bytes())
    );
    println!(
        "{}",
        lang.t(
            "In der Konfiguration unter [admin] eintragen; FSIP Studio nimmt den Schlüssel beim Koppeln in die Root auf.",
            "Add it under [admin] in the configuration; FSIP Studio adds the key to the root when pairing."
        )
    );
    Ok(())
}

/// Writes a file with permissions 0600 (does not overwrite).
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(bytes)
        .map_err(|e| format!("{}: {e}", path.display()))
}
