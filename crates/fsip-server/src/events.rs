//! Live notices via server-sent events (profile `live`, spec §9).
//!
//! Notices never carry data, only what to reload. Keep-alives as a
//! comment line at least every 30 s; the personal stream ends when the
//! access token expires. `Last-Event-ID` is served from a small buffer.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use fsip_protocol::{EventData, EventName};
use futures_util::stream::{self, Stream, StreamExt};
use tokio::sync::broadcast;

use crate::auth::Authenticated;
use crate::context::Ctx;
use crate::error::ApiResult;
use crate::ratelimit::Scope;

/// A notice with its recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Sequential ID.
    pub id: u64,
    /// `None` = public, otherwise only for this account.
    pub sub: Option<String>,
    /// Event.
    pub name: EventName,
    /// Data.
    pub data: EventData,
}

const BACKLOG: usize = 512;

/// Forwards notices to other instances (e.g. Redis pub/sub). The
/// other side delivers them with [`EventHub::publish_local`].
pub trait EventBridge: Send + Sync {
    /// Sends a notice to the other instances. Errors are only logged:
    /// notices are an optimization; the client syncs regularly anyway.
    fn forward(&self, sub: Option<&str>, name: &EventName, data: &EventData);
}

/// Distributor for notices.
pub struct EventHub {
    tx: broadcast::Sender<Notice>,
    next: AtomicU64,
    backlog: Mutex<VecDeque<Notice>>,
    bridge: Option<std::sync::Arc<dyn EventBridge>>,
}

impl std::fmt::Debug for EventHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventHub")
            .field("bridge", &self.bridge.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for EventHub {
    fn default() -> Self {
        Self::with_bridge(None)
    }
}

impl EventHub {
    /// Distributor that additionally sends notices to other instances via `bridge`.
    pub fn with_bridge(bridge: Option<std::sync::Arc<dyn EventBridge>>) -> Self {
        let (tx, _) = broadcast::channel(1024);
        Self {
            tx,
            next: AtomicU64::new(1),
            backlog: Mutex::new(VecDeque::new()),
            bridge,
        }
    }

    /// Sends a notice (to an account or publicly), here and via the bridge.
    pub fn publish(&self, sub: Option<&str>, name: EventName, data: EventData) {
        if let Some(b) = &self.bridge {
            b.forward(sub, &name, &data);
        }
        self.publish_local(sub, name, data);
    }

    /// Delivers a notice only to the connections of this instance.
    pub fn publish_local(&self, sub: Option<&str>, name: EventName, data: EventData) {
        let n = Notice {
            id: self.next.fetch_add(1, Ordering::Relaxed),
            sub: sub.map(str::to_owned),
            name,
            data,
        };
        if let Ok(mut b) = self.backlog.lock() {
            if b.len() >= BACKLOG {
                b.pop_front();
            }
            b.push_back(n.clone());
        }
        // No recipients is not an error.
        let _ = self.tx.send(n);
    }

    fn since(&self, last: Option<u64>, sub: Option<&str>) -> Vec<Notice> {
        let Some(last) = last else { return Vec::new() };
        self.backlog
            .lock()
            .map(|b| {
                b.iter()
                    .filter(|n| n.id > last && n.sub.as_deref() == sub)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn stream(
        &self,
        sub: Option<String>,
        last: Option<u64>,
    ) -> impl Stream<Item = Result<SseEvent, Infallible>> + Send + 'static {
        let rx = self.tx.subscribe();
        let replay = self.since(last, sub.as_deref());
        let live = stream::unfold((rx, sub), |(mut rx, sub)| async move {
            loop {
                match rx.recv().await {
                    Ok(n) if n.sub == sub => return Some((n, (rx, sub))),
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        });
        stream::iter(replay).chain(live).map(|n| Ok(to_sse(&n)))
    }
}

fn to_sse(n: &Notice) -> SseEvent {
    let data = serde_json::to_string(&n.data).unwrap_or_else(|_| "{}".into());
    SseEvent::default()
        .id(n.id.to_string())
        .event(n.name.as_str())
        .data(data)
}

fn last_event_id(h: &HeaderMap) -> Option<u64> {
    h.get("last-event-id")?.to_str().ok()?.trim().parse().ok()
}

fn sse_response<S>(s: S, heartbeat: u64) -> Response
where
    S: Stream<Item = Result<SseEvent, Infallible>> + Send + 'static,
{
    let mut r = Sse::new(s)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(heartbeat))
                .text("ping"),
        )
        .into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r.headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    r
}

/// `GET {pub}/events`.
pub async fn pub_events(
    State(ctx): State<Ctx>,
    parts: axum::http::request::Parts,
) -> ApiResult<Response> {
    let ip = crate::ratelimit::client_ip(&parts, &ctx.settings.trusted_proxies);
    ctx.limiter
        .check(Scope::Events, &format!("ip:{ip}"), ctx.now_ms())?;
    let s = ctx.events.stream(None, last_event_id(&parts.headers));
    Ok(sse_response(s, ctx.settings.sse_heartbeat_secs))
}

/// `GET {me}/events`: ends when the access token expires (spec §9).
pub async fn me_events(
    State(ctx): State<Ctx>,
    who: Authenticated,
    headers: HeaderMap,
) -> ApiResult<Response> {
    ctx.limiter
        .check(Scope::Events, &format!("sub:{}", who.sub), ctx.now_ms())?;
    let remaining = u64::try_from(who.token_exp - ctx.now()).unwrap_or(0);
    let deadline = tokio::time::sleep(Duration::from_secs(remaining));
    let s = ctx
        .events
        .stream(Some(who.sub.clone()), last_event_id(&headers))
        .take_until(deadline);
    Ok(sse_response(s, ctx.settings.sse_heartbeat_secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_own_notices_and_replay() {
        let hub = EventHub::default();
        hub.publish(
            Some("a"),
            EventName::EntitlementsChanged,
            EventData::default(),
        );
        hub.publish(Some("b"), EventName::OrderChanged, EventData::default());
        let got = hub.since(Some(0), Some("a"));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, EventName::EntitlementsChanged);
        let mut s = Box::pin(hub.stream(Some("b".into()), None));
        hub.publish(None, EventName::SnapshotChanged, EventData::default());
        hub.publish(Some("b"), EventName::OrderChanged, EventData::default());
        assert!(s.next().await.is_some());
    }
}
