//! Pair a server (pairing code), connection, server ID check and adding the
//! server's online keys to the root.

use std::sync::Arc;

use fsip_admin::client::AdminClient;
use fsip_admin::proto::Info;
use fsip_cli::keystore::{KeyFile, SaveKeyFile};
use fsip_trust::KeyPair;
use serde::Serialize;

use crate::error::{Result, StudioError, invalid};
use crate::{Open, ServerLink, Studio};

/// Connection state.
#[derive(Debug, Clone, Serialize)]
pub struct ServerView {
    /// Paired server.
    pub link: Option<ServerLink>,
    /// Server details (if reachable).
    pub info: Option<Info>,
    /// Error while connecting.
    pub error: Option<StudioError>,
    /// The server's online keys are in this project's root.
    pub online_trusted: bool,
    /// Online keys that still need to be added (root keys required).
    pub online_pending: Vec<String>,
    /// What happened during pairing (e.g. new root version).
    pub notes: Vec<String>,
    /// Areas (`members`, access areas) expire without the server renewing
    /// them: earliest expiry (RFC 3339). Notice "Areas expire on …"
    /// (change 2027-01-J).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub areas_expire: Option<String>,
}

/// When do the areas expire? If the server renews the pointers, only the roots (and only
/// if that is within the next 30 days); otherwise the earliest pointer.
pub fn areas_expire(o: &Open, info: Option<&Info>) -> Option<String> {
    let state = fsip_cli::publish::load_state(&o.p).ok()?;
    let scopes = state.members.iter().chain(state.spaces.values());
    let renews = info.is_some_and(|i| i.renews_areas);
    let earliest = scopes
        .filter(|s| s.pointer.is_some())
        .filter_map(|s| {
            if renews {
                s.root_expires
            } else {
                s.pointer_expires.or(s.root_expires)
            }
        })
        .min()?;
    if renews {
        let soon = fsip_protocol::UtcTime::now_system().plus_seconds(30 * 86_400);
        if earliest > soon {
            return None;
        }
    }
    Some(earliest.to_string())
}

/// Connects with the stored admin key.
pub async fn reconnect(o: &mut Open) -> Result<Arc<AdminClient>> {
    let link = o
        .meta
        .server
        .clone()
        .ok_or_else(|| StudioError::new("no_server", "no server connected"))?;
    let f: KeyFile = fsip_cli::fsutil::read_json(&o.admin_key_path())?;
    let kp = f.open(&o.pass)?;
    let c = Arc::new(AdminClient::connect(&link.url, kp).await?);
    if c.instance() != link.instance {
        return Err(StudioError::new(
            "server_id_mismatch",
            "the server at this address is a different server",
        )
        .with("url", link.url.clone()));
    }
    o.client = Some(c.clone());
    Ok(c)
}

fn pending(o: &Open, info: &Info) -> (bool, Vec<String>) {
    let Ok((_, _, root)) = o.p.latest_root() else {
        return (false, Vec::new());
    };
    let mut miss = Vec::new();
    for k in &info.online {
        let rk = match k.role.as_str() {
            "timestamp" => &root.roles.timestamp,
            "snapshot" => &root.roles.snapshot,
            _ => continue,
        };
        if !rk.keyids.iter().any(|id| id.to_string() == k.key_id) {
            miss.push(k.role.clone());
        }
    }
    (miss.is_empty() && !info.online.is_empty(), miss)
}

fn check_id(o: &Open, server_id: Option<&String>) -> Result<()> {
    let ours = o.p.server_id()?.to_string();
    match server_id {
        Some(theirs) if *theirs != ours => Err(StudioError::new(
            "server_id_mismatch",
            format!("server has {theirs}, this store {ours}"),
        )
        .with("theirs", theirs.clone())
        .with("ours", ours)),
        _ => Ok(()),
    }
}

/// Adds the server's online keys to the root if root keys are present.
fn adopt_online_keys(o: &mut Open, info: &Info) -> Result<Vec<String>> {
    let (_, miss) = pending(o, info);
    if miss.is_empty() {
        return Ok(Vec::new());
    }
    let local = (1..=64).any(|i| o.p.root_key_path(i).exists());
    if !local {
        return Ok(Vec::new());
    }
    let mut pw = o.pw();
    let done = fsip_cli::push::trust_server_keys(&mut o.p, info, &mut pw)?;
    o.reload()?;
    Ok(done)
}

impl Studio {
    /// Pairs this project with a server (address of `{admin}` and pairing code).
    pub async fn connect(&self, url: &str, code: &str, device: &str) -> Result<ServerView> {
        let (p, _, _, _) = self.snapshot().await?;
        if code.trim().is_empty() {
            return Err(invalid("pairing code missing").with("field", "code"));
        }
        let device = if device.trim().is_empty() {
            "FSIP Studio"
        } else {
            device.trim()
        };
        let kp = KeyPair::generate();
        let seed = KeyPair::from_secret_bytes(&kp.secret_bytes());
        let (client, resp) = AdminClient::pair(url, kp, code, device).await?;
        let ours = p.server_id()?.to_string();
        if let Some(theirs) = &resp.server_id {
            if *theirs != ours {
                return Err(
                    StudioError::new("server_id_mismatch", "server has another Server ID")
                        .with("theirs", theirs.clone())
                        .with("ours", ours),
                );
            }
        }
        self.adopt_client(client, seed, device).await
    }

    /// Adopts a verified connection as this project's pairing: store the admin key
    /// sealed in the project, remember the connection, add the server's online keys to
    /// the root (if the root keys are here). Shared by pairing code
    /// and "Set up a server" (key registered via SSH).
    pub async fn adopt_client(
        &self,
        client: AdminClient,
        key: KeyPair,
        device: &str,
    ) -> Result<ServerView> {
        let (p, pass, _, _) = self.snapshot().await?;
        let kdf = p.config.keys.kdf;
        let link = ServerLink {
            url: client.base().to_owned(),
            instance: client.instance().to_owned(),
            key_id: client.key_id(),
            device: device.to_owned(),
        };
        let client = Arc::new(client);
        let info = client.info().await?;
        let ours = p.server_id()?.to_string();
        if let Some(theirs) = &info.server_id {
            if *theirs != ours {
                return Err(
                    StudioError::new("server_id_mismatch", "server has another Server ID")
                        .with("theirs", theirs.clone())
                        .with("ours", ours),
                );
            }
        }
        self.with(|o| {
            let path = o.admin_key_path();
            if path.exists() {
                std::fs::remove_file(&path)?;
            }
            KeyFile::seal("admin", &key, &pass, kdf)?.save(&path)?;
            o.meta.server = Some(link.clone());
            o.meta.audit_head = None;
            o.save_meta()?;
            o.client = Some(client.clone());
            let notes = adopt_online_keys(o, &info)?;
            let (trusted, pend) = pending(o, &info);
            let areas = areas_expire(o, Some(&info));
            Ok(ServerView {
                link: Some(link),
                info: Some(info),
                error: None,
                online_trusted: trusted,
                online_pending: pend,
                areas_expire: areas,
                notes,
            })
        })
        .await
    }

    /// Connection state (reconnects if needed).
    pub async fn server(&self) -> Result<ServerView> {
        let (_, _, meta, client) = self.snapshot().await?;
        let Some(link) = meta.server.clone() else {
            return Ok(ServerView {
                link: None,
                info: None,
                error: None,
                online_trusted: false,
                online_pending: Vec::new(),
                notes: Vec::new(),
                areas_expire: None,
            });
        };
        let client = match client {
            Some(c) => Ok(c),
            None => {
                let mut g = self.state.lock().await;
                match g.as_mut() {
                    Some(o) => reconnect(o).await,
                    None => Err(StudioError::new("no_project", "no project")),
                }
            }
        };
        let info = match client {
            Ok(c) => c.info().await.map_err(StudioError::from),
            Err(e) => Err(e),
        };
        self.with(|o| {
            let (trusted, pend, error, info) = match info {
                Ok(i) => {
                    check_id(o, i.server_id.as_ref())?;
                    let (t, p) = pending(o, &i);
                    (t, p, None, Some(i))
                }
                Err(e) => (false, Vec::new(), Some(e), None),
            };
            let areas = areas_expire(o, info.as_ref());
            Ok(ServerView {
                link: Some(link),
                info,
                error,
                online_trusted: trusted,
                online_pending: pend,
                notes: Vec::new(),
                areas_expire: areas,
            })
        })
        .await
    }

    /// Adds pending online keys of the server to the root.
    pub async fn trust_server(&self) -> Result<ServerView> {
        let c = self.client().await?;
        let info = c.info().await?;
        self.with(|o| {
            check_id(o, info.server_id.as_ref())?;
            let (_, miss) = pending(o, &info);
            if !miss.is_empty() && !(1..=64).any(|i| o.p.root_key_path(i).exists()) {
                return Err(StudioError::new("root_keys_missing", "root keys needed"));
            }
            let notes = adopt_online_keys(o, &info)?;
            let (t, p) = pending(o, &info);
            let areas = areas_expire(o, Some(&info));
            Ok(ServerView {
                link: o.meta.server.clone(),
                info: Some(info),
                error: None,
                online_trusted: t,
                online_pending: p,
                notes,
                areas_expire: areas,
            })
        })
        .await
    }

    /// Removes the pairing (the key stays registered with the server until the
    /// operator removes it).
    pub async fn disconnect(&self) -> Result<()> {
        self.with(|o| {
            o.meta.server = None;
            o.client = None;
            let k = o.admin_key_path();
            if k.exists() {
                std::fs::remove_file(k)?;
            }
            o.save_meta()
        })
        .await
    }

    /// Connected client.
    pub async fn client(&self) -> Result<Arc<AdminClient>> {
        let mut g = self.state.lock().await;
        let o = g
            .as_mut()
            .ok_or_else(|| StudioError::new("no_project", "no project is open"))?;
        if let Some(c) = &o.client {
            return Ok(c.clone());
        }
        reconnect(o).await
    }
}
