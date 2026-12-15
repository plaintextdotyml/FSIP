//! FSIP links as an open intent (spec §4 "Links to servers and content", change 2027-01-J)
//! and redeeming codes (spec §8 "Redeeming").
//!
//! A link is an untrusted request. [`ClientCore::link_push`] checks it
//! strictly and puts a **plan** into a small queue (one open, three
//! waiting, the rest is discarded) – without network contact. Only
//! [`ClientCore::link_preview`] (after "Continue") loads the manifest and root of an
//! unknown store, only [`ClientCore::link_add`] registers it. A link never leads to
//! sign-in, purchase, install or program launch. Secrets stay only
//! in memory (Zeroizing) until the plan is closed; they appear in
//! no log and no database.

use std::collections::VecDeque;

use fsip_protocol::link::{FsipLink, LinkAction, LinkSecret};
use fsip_protocol::{EntitlementsItems, ServerId};
use serde::Serialize;
use zeroize::Zeroizing;

use crate::core::ClientCore;
use crate::dto::ServerSummary;
use crate::error::{ClientError, Result};
use crate::net::Transport;
use crate::servers::AddServerOptions;

/// At most this many waiting links behind the open one (planning 1.4).
pub const MAX_WAITING: usize = 3;

/// A plan from a link (for the UI; without the secret).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkPlan {
    /// ID of the plan (random, memory only).
    pub id: String,
    /// Host in ASCII (Punycode), with port.
    pub host: String,
    /// `store`, `item` or `unlock`.
    pub action: String,
    /// Item ID for `item`.
    pub item: Option<String>,
    /// Server ID, if a store is registered at this address.
    pub known: Option<String>,
    /// The link names a server ID (`sid`).
    pub sid: bool,
    /// Kind of secret: `code` or `space` (access areas, `spaces@1`).
    pub secret: Option<String>,
    /// The code from the link for the input field (only for `code`).
    pub code: Option<String>,
    /// Waiting links behind this one.
    pub waiting: usize,
}

#[derive(Debug)]
struct Pending {
    plan: LinkPlan,
    link: FsipLink,
    code: Option<Zeroizing<String>>,
}

/// Link queue (memory).
#[derive(Debug, Default)]
pub struct LinkQueue {
    items: VecDeque<Pending>,
    dropped: u64,
}

/// Result of a redemption.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RedeemResult {
    /// Newly unlocked content (difference old/new list), with names from the catalog.
    pub unlocked: Vec<UnlockedItem>,
}

/// An unlocked item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnlockedItem {
    /// Item-ID.
    pub item: String,
    /// Name (catalog), otherwise the ID.
    pub name: String,
}

pub(crate) fn random_id() -> String {
    let mut b = [0u8; 12];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn https_origin(link: &FsipLink) -> String {
    link.origin()
}

impl<T: Transport> ClientCore<T> {
    fn link_queue(&self) -> Result<std::sync::MutexGuard<'_, LinkQueue>> {
        self.links
            .lock()
            .map_err(|_| ClientError::State("link queue poisoned".into()))
    }

    /// Accepts a link (without network). `Ok(None)` if the queue is full
    /// and the link was discarded; otherwise the plan.
    pub fn link_push(&self, uri: &str) -> Result<Option<LinkPlan>> {
        let link = FsipLink::parse(uri).map_err(|_| ClientError::Link { reason: "invalid" })?;
        // Zone rule (client guide §2.6): hosts on the local network only with policy.
        let origin = https_origin(&link);
        let zone = fsip_policy::classify_host(&link.host, &[]);
        if (zone != fsip_policy::Zone::Internet && !self.policy.network.allow_http_private)
            || self.policy.check_server(&origin, None).is_err()
        {
            return Err(ClientError::Link { reason: "local" });
        }
        let known = self
            .load_servers()?
            .into_iter()
            .find(|r| {
                // Same host and port; the scheme is decided by the policy (HTTP only locally).
                r.origin.split_once("://").map(|(_, a)| a) == Some(link.authority().as_str())
            })
            .map(|r| r.server_id.to_string());
        let code = match &link.secret {
            Some(LinkSecret::Code(c)) => Some(Zeroizing::new(c.clone())),
            _ => None,
        };
        let mut q = self.link_queue()?;
        if q.items.len() > MAX_WAITING {
            q.dropped += 1;
            return Ok(None);
        }
        let plan = LinkPlan {
            id: random_id(),
            host: link.authority(),
            action: match &link.action {
                LinkAction::Store => "store",
                LinkAction::Item(_) => "item",
                LinkAction::Unlock => "unlock",
            }
            .into(),
            item: match &link.action {
                LinkAction::Item(i) => Some(i.clone()),
                _ => None,
            },
            known,
            sid: link.sid.is_some(),
            secret: link.secret.as_ref().map(|s| {
                match s {
                    LinkSecret::Code(_) => "code",
                    LinkSecret::Space(_) => "space",
                }
                .into()
            }),
            code: None,
            waiting: 0,
        };
        let mut shown = plan.clone();
        shown.code = code.as_ref().map(|c| c.as_str().to_owned());
        q.items.push_back(Pending { plan, link, code });
        Ok(Some(shown))
    }

    /// The open plan (at the front of the queue) with the number of waiting ones.
    pub fn link_current(&self) -> Result<Option<LinkPlan>> {
        let q = self.link_queue()?;
        Ok(q.items.front().map(|p| {
            let mut plan = p.plan.clone();
            plan.waiting = q.items.len().saturating_sub(1);
            plan.code = p.code.as_ref().map(|c| c.as_str().to_owned());
            plan
        }))
    }

    /// Closes a plan (done or cancelled); secrets are deleted.
    pub fn link_close(&self, id: &str) -> Result<Option<LinkPlan>> {
        let mut q = self.link_queue()?;
        q.items.retain(|p| p.plan.id != id);
        drop(q);
        self.link_current()
    }

    /// How many links were discarded due to flooding (tests, diagnosis).
    pub fn links_dropped(&self) -> u64 {
        self.link_queue().map(|q| q.dropped).unwrap_or(0)
    }

    /// Address for the first contact: `https://`; only if the policy allows HTTP on the
    /// local network (development), `http://` there.
    fn link_origin(&self, link: &FsipLink) -> String {
        let http = format!("http://{}", link.authority());
        if self.policy.check_transport(&http).is_ok() {
            http
        } else {
            https_origin(link)
        }
    }

    fn pending(&self, id: &str) -> Result<(FsipLink, LinkPlan)> {
        let q = self.link_queue()?;
        q.items
            .iter()
            .find(|p| p.plan.id == id)
            .map(|p| (p.link.clone(), p.plan.clone()))
            .ok_or(ClientError::Link { reason: "gone" })
    }

    fn link_options(link: &FsipLink, preview: bool) -> Result<AddServerOptions> {
        let expected = link
            .sid
            .as_deref()
            .map(|s| {
                fsip_protocol::Sha256Hash::from_hex(s)
                    .map(ServerId)
                    .map_err(|_| ClientError::Link { reason: "invalid" })
            })
            .transpose()?;
        Ok(AddServerOptions {
            accept_new_identity: false,
            expected_server_id: expected,
            preview,
        })
    }

    /// After "Continue": load and verify the store's manifest and root as when adding,
    /// without storing anything. If the server ID differs from `sid`, the
    /// core aborts (`link`/`sid_mismatch`). A matching `sid` does not change the
    /// "unconfirmed" state.
    pub async fn link_preview(&self, id: &str) -> Result<ServerSummary> {
        let (link, plan) = self.pending(id)?;
        if let Some(known) = &plan.known {
            return self
                .servers()?
                .into_iter()
                .find(|s| &s.id == known)
                .ok_or(ClientError::Link { reason: "gone" });
        }
        self.add_server_with(&self.link_origin(&link), Self::link_options(&link, true)?)
            .await
    }

    /// "Add store": registers the store (unconfirmed, TOFU), with the same `sid`
    /// check. For an already known store the core only checks the `sid`.
    pub async fn link_add(&self, id: &str) -> Result<ServerSummary> {
        let (link, plan) = self.pending(id)?;
        if let Some(known) = &plan.known {
            let s = self
                .servers()?
                .into_iter()
                .find(|s| &s.id == known)
                .ok_or(ClientError::Link { reason: "gone" })?;
            if link.sid.as_deref().is_some_and(|sid| !s.id.ends_with(sid)) {
                return Err(ClientError::Link {
                    reason: "sid_mismatch",
                });
            }
            return Ok(s);
        }
        let s = self
            .add_server_with(&self.link_origin(&link), Self::link_options(&link, false)?)
            .await?;
        let mut q = self.link_queue()?;
        if let Some(p) = q.items.iter_mut().find(|p| p.plan.id == id) {
            p.plan.known = Some(s.id.clone());
        }
        Ok(s)
    }

    /// Unlocks an access area from a link (`s1.` secret, static tier).
    /// Only after confirmation (the store is known or was just added); the
    /// secret never leaves the core and is discarded after the operation.
    pub async fn link_unlock_space(
        &self,
        plan_id: &str,
        passphrase: Option<&str>,
    ) -> Result<crate::hidden::UnlockOutcome> {
        let (link, _) = self.pending(plan_id)?;
        let Some(LinkSecret::Space(secret)) = link.secret.clone() else {
            return Err(ClientError::Link { reason: "invalid" });
        };
        let origin = link.authority();
        let rec = self
            .load_servers()?
            .into_iter()
            .find(|r| r.origin.split_once("://").map(|(_, a)| a) == Some(origin.as_str()))
            .ok_or(ClientError::Link { reason: "gone" })?;
        if let Some(sid) = &link.sid {
            if rec.server_id.to_string().trim_start_matches("sha256:") != sid {
                return Err(ClientError::Link {
                    reason: "sid_mismatch",
                });
            }
        }
        let out = self
            .space_unlock_link(
                &rec.server_id,
                Zeroizing::new(secret),
                passphrase
                    .filter(|p| !p.is_empty())
                    .map(|p| Zeroizing::new(p.to_owned())),
            )
            .await?;
        self.link_close(plan_id)?;
        Ok(out)
    }

    /// Redeem a code (`POST {me}/redeem`, spec §8). The answer is the new head; what
    /// was unlocked is the difference between the old and new list.
    pub async fn redeem(
        &self,
        id: &ServerId,
        code: &str,
        passphrase: Option<&str>,
    ) -> Result<RedeemResult> {
        let rec = self.record(id)?;
        if !rec.manifest.has_profile("redeem") {
            return Err(ClientError::Unsupported("this store has no codes".into()));
        }
        let code = fsip_protocol::link::normalize_code(code).ok_or(ClientError::Redeem {
            reason: "not_found".into(),
            retry_after: None,
        })?;
        if rec.account.sub.is_none() {
            return Err(ClientError::Redeem {
                reason: "holder_not_allowed".into(),
                retry_after: None,
            });
        }
        let before = active_items(rec.account.entitlements.as_ref().map(|e| &e.items));
        let mut body = serde_json::json!({ "code": Zeroizing::new(code).as_str() });
        if let Some(p) = passphrase.filter(|p| !p.is_empty()) {
            body["passphrase"] = serde_json::Value::String(p.to_owned());
        }
        let bytes =
            Zeroizing::new(serde_json::to_vec(&body).map_err(|e| ClientError::Protocol(e.into()))?);
        let key = random_id();
        let resp = self
            .me_send(&rec, "POST", "redeem", Some(bytes.to_vec()), Some(&key))
            .await?;
        if resp.status != 200 {
            let p: Option<fsip_protocol::Problem> = serde_json::from_slice(&resp.body).ok();
            let reason = p
                .as_ref()
                .map(|p| p.fsip_code.to_string())
                .unwrap_or_else(|| "server".into());
            return Err(ClientError::Redeem {
                reason,
                retry_after: resp
                    .header("retry-after")
                    .and_then(|v| v.trim().parse().ok()),
            });
        }
        self.absorb_entitlements_head(id, &resp.body).await?;
        let rec = self.record(id)?;
        let after = active_items(rec.account.entitlements.as_ref().map(|e| &e.items));
        let names = self.catalog_names(id).await;
        Ok(RedeemResult {
            unlocked: after
                .into_iter()
                .filter(|i| !before.contains(i))
                .map(|item| UnlockedItem {
                    name: names.get(&item).cloned().unwrap_or_else(|| item.clone()),
                    item,
                })
                .collect(),
        })
    }
}

fn active_items(list: Option<&EntitlementsItems>) -> Vec<String> {
    list.map(|l| {
        l.items
            .iter()
            .filter(|e| e.is_active())
            .map(|e| e.item.to_string())
            .collect()
    })
    .unwrap_or_default()
}
