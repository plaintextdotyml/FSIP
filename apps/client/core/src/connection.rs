//! Connection to the server – "store only while connected".
//!
//! **A decision of the reference client, not of the protocol** (the protocol allows
//! showing cached catalogs): like a game server, a store is only
//! entered while a connection exists. On open the core loads a fresh
//! `timestamp.json` and verifies it (signature, version, expiry); if the snapshot
//! changed, it syncs. If that fails, there is [`ClientError::NotConnected`] and
//! the UI shows "Not connected" instead of the cached state.
//!
//! The cache is kept technically (fast loading, delta sync),
//! but only shown after a successful verification. Library, launching, opening and
//! uninstalling need no connection; background updates run as before.

use std::time::Duration;

use fsip_delivery::{FetchError, ServerLocations};
use fsip_protocol::ServerId;
use fsip_trust::TrustError;
use serde::Serialize;

use crate::core::ClientCore;
use crate::error::{ClientError, Result};
use crate::net::Transport;
use crate::servers::{
    IDENTITY_CHANGED_ALARM, ServerRecord, fetch_conditional, unverified_manifest,
};
use fsip_delivery::Fetcher as _;
use fsip_protocol::limits::MAX_MANIFEST_BYTES;

/// Maximum duration of the connection check when opening a store.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// A successful check counts as current for search and product page for this long
/// (the store itself re-checks on every open).
pub const RECENT_SECS: i64 = 30;

/// Why there is no connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ConnectionFailure {
    /// Network, DNS, TLS, connection refused.
    Network,
    /// No answer in time.
    Timeout,
    /// HTTP error from the server (5xx, 4xx).
    Server,
    /// The answer could not be verified (signature, format, version).
    Signature,
    /// Signed data expired (spec §4).
    Expired,
    /// Root chain not verifiable.
    KeyCheck,
    /// The policy forbids the connection.
    Policy,
    /// The server uses `http://`; the client connects only via HTTPS.
    TransportNotAllowed,
    /// The server's address points into a network the client does not allow
    /// (zone rule, e.g. an internet name pointing into the local network).
    HostNotAllowed,
    /// Other.
    Other,
}

impl ConnectionFailure {
    /// Stable code (like the serialization), for UI texts.
    pub fn code(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Timeout => "timeout",
            Self::Server => "server",
            Self::Signature => "signature",
            Self::Expired => "expired",
            Self::KeyCheck => "key_check",
            Self::Policy => "policy",
            Self::TransportNotAllowed => "transport_not_allowed",
            Self::HostNotAllowed => "host_not_allowed",
            Self::Other => "other",
        }
    }

    /// Readable text for the UI.
    pub fn text(self) -> &'static str {
        match self {
            Self::Network => "The server cannot be reached",
            Self::Timeout => "The server did not respond in time",
            Self::Server => "The server reported an error",
            Self::Signature => "The server response could not be verified",
            Self::Expired => "The signed server data has expired",
            Self::KeyCheck => "The server keys could not be checked",
            Self::Policy => "Policy does not allow this connection",
            Self::TransportNotAllowed => "This server uses http://. FSIP only connects over HTTPS",
            Self::HostNotAllowed => {
                "This server address points to a network FSIP does not connect to"
            }
            Self::Other => "The connection failed",
        }
    }

    fn of_fetch(e: &FetchError) -> Self {
        match e {
            FetchError::Network(m) => {
                let m = m.to_ascii_lowercase();
                if m.contains("timed out") || m.contains("timeout") {
                    Self::Timeout
                } else {
                    Self::Network
                }
            }
            _ => Self::Server,
        }
    }

    /// Classifies an error of the connection check.
    pub fn classify(e: &ClientError) -> Self {
        match e.transport_refusal() {
            Some("http") => return Self::TransportNotAllowed,
            Some(_) => return Self::HostNotAllowed,
            None => {}
        }
        match e {
            ClientError::Fetch(f)
            | ClientError::Delivery(fsip_delivery::DeliveryError::Fetch(f)) => Self::of_fetch(f),
            ClientError::Trust(TrustError::Expired { .. }) => Self::Expired,
            ClientError::Trust(_) | ClientError::Protocol(_) | ClientError::Delivery(_) => {
                Self::Signature
            }
            ClientError::KeyCheck(_) => Self::KeyCheck,
            ClientError::Policy(_) => Self::Policy,
            _ => Self::Other,
        }
    }
}

/// How current the connection must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    /// Check again now (open the store).
    Now,
    /// A check within the last [`RECENT_SECS`] seconds is enough (search, product page).
    Recent,
}

/// Connection state of a server (memory; not in the database,
/// so the check needs no lock and does not disturb running installs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ConnState {
    /// Last successful check (Unix seconds).
    pub last_ok: Option<i64>,
    /// Error of the last check (`None` = last check succeeded).
    pub error: Option<String>,
    /// A check is running right now.
    pub connecting: bool,
}

/// Connection status for the UI. "Connected", "Connecting" and
/// "Unreachable" only describe the open store; all others are "Idle" unless
/// they are locked or their last background attempt failed (connection model
/// of the reference client, change 2027-01-J1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionStatus {
    /// Open, last check succeeded.
    Connected,
    /// Open, check running.
    Connecting,
    /// Last check failed.
    Unreachable,
    /// Alarm: store and downloads locked.
    Alarm,
    /// Not open: no connection (anonymous background polling).
    Idle,
    /// Never checked.
    Unknown,
}

/// Alarm reason for a verification error: signature invalid with the known keys,
/// root without a valid transition, or a foreign server ID.
pub(crate) fn alarm_for(e: &ClientError) -> Option<String> {
    match e {
        ClientError::Trust(TrustError::Threshold { .. } | TrustError::RootVersion { .. }) => {
            Some("Keys changed without a valid transition".into())
        }
        ClientError::Trust(TrustError::ServerIdMismatch { .. }) => {
            Some("The server ID has changed".into())
        }
        _ => None,
    }
}

impl<T: Transport> ClientCore<T> {
    /// Records the result of a connection (check, ping, sync).
    pub(crate) fn note_connection(&self, id: &ServerId, res: std::result::Result<(), String>) {
        let now = self.now();
        if let Ok(mut m) = self.connections.lock() {
            let st = m.entry(*id).or_default();
            match res {
                Ok(()) => {
                    st.last_ok = Some(now);
                    st.error = None;
                }
                Err(e) => st.error = Some(e),
            }
        }
    }

    /// Records the open store (`None` = none). A store that was left becomes "Idle":
    /// its in-memory error and a running check no longer count.
    pub fn enter_store(&self, id: Option<ServerId>) {
        if let Ok(mut e) = self.entered.lock() {
            if let Some(Some(old)) = *e {
                if Some(old) != id {
                    if let Ok(mut m) = self.connections.lock() {
                        if let Some(st) = m.get_mut(&old) {
                            st.error = None;
                            st.connecting = false;
                        }
                    }
                }
            }
            *e = Some(id);
        }
    }

    /// Open store according to the UI.
    pub fn entered_store(&self) -> Option<ServerId> {
        self.entered.lock().map(|g| g.flatten()).unwrap_or(None)
    }

    fn is_foreground(&self, id: &ServerId) -> bool {
        match self.entered.lock().map(|g| *g).unwrap_or(None) {
            None => true,
            Some(None) => false,
            Some(Some(e)) => e == *id,
        }
    }

    fn set_connecting(&self, id: &ServerId, on: bool) {
        if let Ok(mut m) = self.connections.lock() {
            m.entry(*id).or_default().connecting = on;
        }
    }

    pub(crate) fn connection_state(&self, id: &ServerId) -> Option<ConnState> {
        self.connections.lock().ok()?.get(id).cloned()
    }

    pub(crate) fn forget_connection(&self, id: &ServerId) {
        if let Ok(mut m) = self.connections.lock() {
            m.remove(id);
        }
    }

    /// Status and last successful connection (memory, otherwise database).
    pub(crate) fn connection_status(&self, rec: &ServerRecord) -> (ConnectionStatus, Option<i64>) {
        let mem = self.connection_state(&rec.server_id);
        let last_ok = match (mem.as_ref().and_then(|m| m.last_ok), rec.status.last_ok) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let status = if rec.alarm.is_some() {
            ConnectionStatus::Alarm
        } else if !self.is_foreground(&rec.server_id) {
            if rec.status.last_error.is_some() {
                ConnectionStatus::Unreachable
            } else {
                ConnectionStatus::Idle
            }
        } else if mem.as_ref().is_some_and(|m| m.connecting) {
            ConnectionStatus::Connecting
        } else if let Some(m) = mem {
            if m.error.is_some() {
                ConnectionStatus::Unreachable
            } else {
                ConnectionStatus::Connected
            }
        } else if rec.status.last_error.is_some() {
            ConnectionStatus::Unreachable
        } else if rec.status.last_ok.is_some() {
            ConnectionStatus::Connected
        } else {
            ConnectionStatus::Unknown
        };
        (status, last_ok)
    }

    fn recently_connected(&self, id: &ServerId) -> bool {
        let now = self.now();
        self.connection_state(id).is_some_and(|s| {
            s.error.is_none() && s.last_ok.is_some_and(|t| (now - t).abs() <= RECENT_SECS)
        })
    }

    /// Establishes a current connection: fresh `timestamp.json`, verified; on a
    /// new snapshot, sync. Errors are [`ClientError::NotConnected`] or
    /// [`ClientError::ServerAlarm`] (then the server is locked).
    pub async fn connect(&self, id: &ServerId, fresh: Freshness) -> Result<()> {
        let rec = self.record(id)?;
        if let Some(a) = &rec.alarm {
            return Err(ClientError::ServerAlarm(a.clone()));
        }
        if fresh == Freshness::Recent && self.recently_connected(id) {
            return Ok(());
        }
        self.set_connecting(id, true);
        let res = tokio::time::timeout(CONNECT_TIMEOUT, self.connect_inner(rec)).await;
        self.set_connecting(id, false);
        let res = match res {
            Ok(r) => r,
            Err(_) => Err(ClientError::NotConnected {
                reason: ConnectionFailure::Timeout,
                detail: format!("no response after {} s", CONNECT_TIMEOUT.as_secs()),
            }),
        };
        match res {
            Ok(()) => {
                self.note_connection(id, Ok(()));
                Ok(())
            }
            Err(e) => {
                self.note_connection(id, Err(e.to_string()));
                Err(match e {
                    e @ (ClientError::NotConnected { .. } | ClientError::ServerAlarm(_)) => e,
                    ClientError::Blocked(a) => ClientError::ServerAlarm(a),
                    other => ClientError::NotConnected {
                        reason: ConnectionFailure::classify(&other),
                        detail: other.to_string(),
                    },
                })
            }
        }
    }

    /// Sets the alarm (timestamp not validly signed with the known keys).
    /// If another operation is working on the server, it stays a verification error;
    /// the next attempt sets the alarm.
    fn raise_alarm(
        &self,
        id: &ServerId,
        alarm: String,
        cause: &ClientError,
    ) -> Result<ClientError> {
        let Ok(_guard) = self.op_lock.try_lock() else {
            return Ok(ClientError::NotConnected {
                reason: ConnectionFailure::Signature,
                detail: cause.to_string(),
            });
        };
        let mut rec = self.record(id)?;
        rec.alarm = Some(alarm.clone());
        rec.status.last_error = Some(cause.to_string());
        self.save_record(&rec)?;
        let host = crate::servers::normalize_origin(&rec.origin)
            .map(|(_, h, _)| h)
            .unwrap_or_default();
        let _ = self.notice_alarm(id, &host);
        Ok(ClientError::ServerAlarm(alarm))
    }

    async fn connect_inner(&self, rec: ServerRecord) -> Result<()> {
        let fetcher = self.fetcher(&rec)?;
        let loc = ServerLocations::new(&rec.origin, &rec.manifest.endpoints_or_default());
        let mut v = self.verifier(&rec)?;
        // Root chain first (like ping and sync): an announced key rotation
        // must not appear as a foreign signature.
        let mut root_files = rec.root_files.clone();
        let key_check = match self
            .update_root_chain(&fetcher, &loc, &mut v, &mut root_files)
            .await
        {
            Ok(()) => None,
            // Root chain not verifiable: warning state (downloads locked) as before;
            // whether the timestamp is valid with the known root is decided below.
            Err(e @ ClientError::KeyCheck(_)) => Some(e),
            Err(e) => {
                return Err(match alarm_for(&e) {
                    Some(alarm) => self.raise_alarm(&rec.server_id, alarm, &e)?,
                    None => e,
                });
            }
        };
        let root_advanced = root_files.len() != rec.root_files.len();
        let (bytes, _) = fetch_conditional(
            &fetcher,
            &loc.timestamp(),
            rec.http_cache.timestamp.as_ref(),
        )
        .await?;
        let ts = match v.verify_timestamp(&bytes) {
            Ok(t) => t.timestamp,
            Err(e) => {
                let e = ClientError::from(e);
                // Not validly signed with the known keys: if the server now presents
                // another server ID, that is the alarm case (new keys or
                // someone impersonating this server). Otherwise – e.g. a corrupted
                // answer – only "not connected". Without a verified root chain this cannot
                // be decided: then the key check error.
                if alarm_for(&e).is_some() {
                    if let Some(kc) = key_check {
                        return Err(kc);
                    }
                    let other_id = fetcher
                        .fetch(&loc.server_manifest(), MAX_MANIFEST_BYTES)
                        .await
                        .ok()
                        .and_then(|b| unverified_manifest(&b).ok())
                        .is_some_and(|m| m.id != rec.server_id);
                    if other_id {
                        return Err(self.raise_alarm(
                            &rec.server_id,
                            IDENTITY_CHANGED_ALARM.into(),
                            &e,
                        )?);
                    }
                }
                return Err(e);
            }
        };
        let changed = root_advanced
            || rec.snapshot.is_none()
            || rec
                .timestamp
                .as_ref()
                .is_none_or(|t| t.snapshot != ts.snapshot);
        if !changed {
            return Ok(());
        }
        // New state: sync – unless another operation (e.g. an install)
        // is working on the server; then the verified state stays and the
        // background syncs afterwards.
        let synced = match self.op_lock.try_lock() {
            Ok(_guard) => match self.sync_locked(&rec.server_id).await {
                Ok(_) => true,
                // Root chain not verifiable, but timestamp valid: show the store,
                // downloads stay locked via `key_check`.
                Err(ClientError::KeyCheck(_)) if rec.snapshot.is_some() => false,
                Err(e) => return Err(e),
            },
            Err(_) if rec.snapshot.is_some() => false,
            Err(_) => {
                return Err(ClientError::State(
                    "The server is busy with another task. Try again in a moment.".into(),
                ));
            }
        };
        if synced {
            let _ = self.check_updates(&rec.server_id).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_classified() {
        let c = |e: ClientError| ConnectionFailure::classify(&e);
        assert_eq!(
            c(FetchError::Network("connection refused".into()).into()),
            ConnectionFailure::Network
        );
        assert_eq!(
            c(FetchError::Network("operation timed out".into()).into()),
            ConnectionFailure::Timeout
        );
        assert_eq!(
            c(FetchError::Status {
                status: 503,
                url: "u".into()
            }
            .into()),
            ConnectionFailure::Server
        );
        assert_eq!(
            c(ClientError::Trust(TrustError::Threshold {
                role: "timestamp".into(),
                valid: 0,
                required: 1
            })),
            ConnectionFailure::Signature
        );
        assert_eq!(
            c(ClientError::KeyCheck("403".into())),
            ConnectionFailure::KeyCheck
        );
    }
}
