//! Live notices (spec §9): server-sent events with heartbeats, otherwise polling.

use std::time::Duration;

use fsip_protocol::timestamp::Poll;
use fsip_protocol::{EventName, ServerId};
use serde::Serialize;
use tokio::sync::mpsc;

use crate::core::ClientCore;
use crate::error::Result;
use crate::net::Transport;

/// If the heartbeat is missing this long, fall back to polling (spec §9).
pub const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(45);
/// Maximum size of an event (notices never contain data).
pub const MAX_EVENT_BYTES: usize = 64 * 1024;

/// An event.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SseEvent {
    /// `id:`.
    pub id: Option<String>,
    /// `event:` (Standard `message`).
    pub event: String,
    /// `data:` (lines joined with `\n`).
    pub data: String,
}

/// Line-based parser per WHATWG "Server-sent events".
#[derive(Debug, Default)]
pub struct SseParser {
    line: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
    id: Option<String>,
    /// Last `id` (for `Last-Event-ID` on reconnect).
    pub last_event_id: Option<String>,
    overflow: bool,
}

impl SseParser {
    /// Processes bytes and returns completed events.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        let mut out = Vec::new();
        for &b in bytes {
            if b == b'\n' {
                let mut line = std::mem::take(&mut self.line);
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                if let Some(ev) = self.line_done(&String::from_utf8_lossy(&line)) {
                    out.push(ev);
                }
            } else if self.line.len() < MAX_EVENT_BYTES {
                self.line.push(b);
            } else {
                self.overflow = true;
            }
        }
        out
    }

    fn line_done(&mut self, line: &str) -> Option<SseEvent> {
        if line.is_empty() {
            let had = !self.data.is_empty() || self.event.is_some();
            let ev = SseEvent {
                id: self.id.clone(),
                event: self.event.take().unwrap_or_else(|| "message".into()),
                data: std::mem::take(&mut self.data).join("\n"),
            };
            if self.id.is_some() {
                self.last_event_id = self.id.clone();
            }
            let overflow = std::mem::take(&mut self.overflow);
            return (had && !overflow).then_some(ev);
        }
        if line.starts_with(':') {
            return None; // heartbeat/comment
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "event" => self.event = Some(value.to_owned()),
            "data" => self.data.push(value.to_owned()),
            "id" if !value.contains('\0') => self.id = Some(value.to_owned()),
            _ => {}
        }
        None
    }
}

/// What the UI learns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LiveEvent {
    /// Catalog/releases reloaded.
    CatalogChanged {
        /// Server.
        server_id: String,
    },
    /// Entitlements reloaded.
    EntitlementsChanged {
        /// Server.
        server_id: String,
    },
    /// Order changed.
    OrderChanged {
        /// Server.
        server_id: String,
    },
    /// Session ended.
    SessionRevoked {
        /// Server.
        server_id: String,
    },
    /// Status/maintenance changed.
    StatusChanged {
        /// Server.
        server_id: String,
    },
    /// Live connection interrupted → polling.
    Polling {
        /// Server.
        server_id: String,
        /// Interval in seconds.
        seconds: u64,
    },
}

/// Random interval between `min` and `max` (jitter, spec §9).
pub fn jitter(min: u64, max: u64) -> u64 {
    use rand_core::RngCore as _;
    if max <= min {
        return min;
    }
    min + rand_core::OsRng.next_u64() % (max - min + 1)
}

impl<T: Transport> ClientCore<T> {
    async fn react(&self, id: &ServerId, name: &EventName, tx: &mpsc::Sender<LiveEvent>) {
        let sid = id.to_string();
        let ev = match name {
            EventName::SnapshotChanged => {
                let _ = self.sync(id).await;
                let _ = self.check_updates(id).await;
                self.run_auto_updates(id).await;
                LiveEvent::CatalogChanged { server_id: sid }
            }
            EventName::EntitlementsChanged => {
                let _ = self.fetch_entitlements(id).await;
                LiveEvent::EntitlementsChanged { server_id: sid }
            }
            EventName::SessionRevoked => {
                let _ = self.session_revoked(id).await;
                LiveEvent::SessionRevoked { server_id: sid }
            }
            EventName::StatusChanged => {
                let _ = self.ping(id).await;
                LiveEvent::StatusChanged { server_id: sid }
            }
            EventName::OrderChanged => LiveEvent::OrderChanged { server_id: sid },
            _ => return,
        };
        let _ = tx.send(ev).await;
    }

    /// Holds a live connection as long as heartbeats arrive. Returns when
    /// the connection ends or is silent for 45 s.
    pub async fn listen_once(
        &self,
        id: &ServerId,
        tx: &mpsc::Sender<LiveEvent>,
        last_id: &mut Option<String>,
    ) -> Result<()> {
        let rec = self.record(id)?;
        if !rec.manifest.has_profile("live") {
            return Err(crate::error::ClientError::Unsupported("Profil live".into()));
        }
        let loc =
            fsip_delivery::ServerLocations::new(&rec.origin, &rec.manifest.endpoints_or_default());
        let url = format!("{}/events", loc.public);
        self.policy.check_transport(&url)?;
        self.policy.check_reference(rec.zone, &url)?;
        let mut headers = Vec::new();
        if let Some(l) = last_id.as_ref() {
            headers.push(("Last-Event-ID".to_owned(), l.clone()));
        }
        let mut stream = self.transport.stream(rec.zone, &url, headers).await?;
        let mut parser = SseParser::default();
        loop {
            match tokio::time::timeout(HEARTBEAT_TIMEOUT, stream.recv()).await {
                Ok(Some(Ok(bytes))) => {
                    for ev in parser.push(&bytes) {
                        self.react(id, &EventName::parse(&ev.event), tx).await;
                    }
                    if parser.last_event_id.is_some() {
                        last_id.clone_from(&parser.last_event_id);
                    }
                }
                Ok(Some(Err(e))) => return Err(e.into()),
                Ok(None) | Err(_) => return Ok(()),
            }
        }
    }

    /// Endless loop per server: live notices, otherwise polling within `poll`
    /// (never more often than every 60 s, in the background at most hourly).
    pub async fn watch(&self, id: ServerId, tx: mpsc::Sender<LiveEvent>, background: bool) {
        let mut last_id = None;
        loop {
            let live = self.listen_once(&id, &tx, &mut last_id).await;
            let poll = self
                .record(&id)
                .ok()
                .and_then(|r| r.timestamp.and_then(|t| t.poll))
                .unwrap_or(Poll {
                    min_seconds: None,
                    max_seconds: None,
                    background_seconds: None,
                });
            let (min, max) = poll.effective_bounds(background);
            let wait = jitter(min, max);
            if live.is_err() || tx.is_closed() {
                let _ = tx
                    .send(LiveEvent::Polling {
                        server_id: id.to_string(),
                        seconds: wait,
                    })
                    .await;
            }
            if tx.is_closed() {
                return;
            }
            tokio::time::sleep(Duration::from_secs(wait)).await;
            if self.sync(&id).await.is_ok() {
                let _ = self.check_updates(&id).await;
                self.run_auto_updates(&id).await;
                let _ = tx
                    .send(LiveEvent::CatalogChanged {
                        server_id: id.to_string(),
                    })
                    .await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_spec_example_and_heartbeats() {
        let mut p = SseParser::default();
        let mut evs =
            p.push(b": ping\n\nid: 1931\r\nevent: entitlements.changed\ndata: {\"revision\":");
        assert!(evs.is_empty());
        evs = p.push(b" 41}\n\n");
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].event, "entitlements.changed");
        assert_eq!(evs[0].data, "{\"revision\": 41}");
        assert_eq!(p.last_event_id.as_deref(), Some("1931"));
        assert_eq!(
            EventName::parse(&evs[0].event),
            EventName::EntitlementsChanged
        );
        let big = vec![b'a'; MAX_EVENT_BYTES + 10];
        let mut p = SseParser::default();
        p.push(b"data: ");
        p.push(&big);
        assert!(p.push(b"\n\n").is_empty());
        assert!((300..=900).contains(&jitter(300, 900)));
    }
}
