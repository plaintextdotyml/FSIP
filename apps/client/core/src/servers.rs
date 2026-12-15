//! Server list: adding (first contact, spec §4), ping, removal.

use fsip_delivery::{FetchError, Fetcher, ServerLocations};
use fsip_policy::Zone;
use fsip_protocol::limits::MAX_MANIFEST_BYTES;
use fsip_protocol::version::{ClientCapabilities, Compatibility};
use fsip_protocol::{Envelope, FileMap, ServerId, ServerManifest, Snapshot, Timestamp};
use fsip_trust::{
    ServerTrustState, ServerVerifier, TofuOutcome, TofuStore as _, TrustError, TrustedRoot,
    tofu_check, tofu_replace,
};
use serde::{Deserialize, Serialize};

use crate::core::{ClientCore, b64};
use crate::db::DbTofu;
use crate::dto::{PingStatus, ServerSummary};
use crate::error::{ClientError, Result};
use crate::net::Transport;

/// Maximum number of root versions per update (protection against endless loops).
const MAX_ROOT_STEPS: u64 = 1024;

/// Stored state of a server (local database, appendix B2).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerRecord {
    /// Server-ID.
    pub server_id: ServerId,
    /// `https://host[:port]`.
    pub origin: String,
    /// Zone of the server.
    pub zone: Zone,
    /// Registered by policy.
    pub managed: bool,
    /// Server ID confirmed independently (otherwise "unconfirmed").
    pub confirmed: bool,
    /// Verified server manifest.
    pub manifest: ServerManifest,
    /// Negotiated version.
    pub spec_version: String,
    /// Current root (payload, Base64).
    pub root_payload: String,
    /// All root files from 1 on (DSSE, Base64) – for the admin helper.
    pub root_files: Vec<String>,
    /// Monotonicity and secured time.
    pub trust: ServerTrustState,
    /// Last verified timestamp.
    pub timestamp: Option<Timestamp>,
    /// Last verified snapshot root.
    pub snapshot: Option<Snapshot>,
    /// Files of the last verified snapshot.
    pub files: FileMap,
    /// Last ping/sync.
    pub status: PingStatus,
    /// Alarm (e.g. server ID changed, root without transition): downloads locked.
    pub alarm: Option<String>,
    /// Random device ID for rollouts without entitlements (never sent, spec §7).
    pub device_id: String,
    /// Added (Unix seconds).
    pub added_at: i64,
    /// Sign-in, session and entitlements (not secret, appendix B2).
    #[serde(default)]
    pub account: crate::account::AccountInfo,
    /// Last verified `fsip.json`/`timestamp.json` with `ETag` (If-None-Match).
    #[serde(default)]
    pub http_cache: HttpCache,
    /// Warning "Key check not possible": downloads locked until the
    /// root chain is fully verified again.
    #[serde(default)]
    pub key_check: Option<String>,
    /// Device data (access areas, device rights), encrypted with its own
    /// data key that survives sign-out ([`crate::hidden`]).
    #[serde(default)]
    pub hidden_sealed: Option<String>,
}

impl ServerRecord {
    /// Reason why no downloads are allowed (alarm or pending key check).
    pub fn download_block(&self) -> Option<String> {
        self.alarm.clone().or_else(|| {
            self.key_check
                .as_ref()
                .map(|w| format!("Key check not possible ({w}). Refresh the server."))
        })
    }

    /// Apply an error of a sync or ping to the warning state.
    pub(crate) fn note_key_check_error(&mut self, e: &ClientError) {
        if let ClientError::KeyCheck(w) = e {
            self.key_check = Some(w.clone());
        }
        // Refused locally (transport rules): the keys were not checked at all.
        // An older warning from this cause no longer applies.
        if e.transport_refusal().is_some() {
            self.key_check = None;
        }
    }
}

/// Answer to `root/{n+1}`: only 404 means "no newer root". 401, 403, 5xx and
/// any other answer mean "not verifiable" (security review H4) – silently treated as the end,
/// a key rotation would go unnoticed. Network errors stay network errors (offline).
pub(crate) fn root_step_end(e: FetchError) -> Result<()> {
    match e {
        FetchError::NotFound(_) => Ok(()),
        // Network and local refusal (transport rules) say nothing about the keys.
        FetchError::Network(_) | FetchError::NotAllowed(_) => Err(e.into()),
        FetchError::Forbidden(u) => Err(ClientError::KeyCheck(format!("HTTP 403 for {u}"))),
        FetchError::Status { status, url } => {
            Err(ClientError::KeyCheck(format!("HTTP {status} for {url}")))
        }
        FetchError::TooLarge { url, .. } => {
            Err(ClientError::KeyCheck(format!("response too large: {url}")))
        }
        other => Err(ClientError::KeyCheck(other.to_string())),
    }
}

/// Conditionally fetched, mutable files (spec §3: ping via `fsip.json`/`timestamp.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpCache {
    /// `/.well-known/fsip.json`.
    pub manifest: Option<CachedFile>,
    /// `{pub}/timestamp.json`.
    pub timestamp: Option<CachedFile>,
}

/// File with its `ETag` (content Base64). Re-verified on every use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedFile {
    /// `ETag` of the answer.
    pub etag: String,
    /// Bytes (Base64).
    pub file: String,
}

/// Conditional fetch with `If-None-Match`. Returns the bytes (new or remembered) and
/// the new cache entry; the caller adopts it only after successful verification.
pub(crate) async fn fetch_conditional<F: Fetcher>(
    fetcher: &F,
    url: &str,
    cached: Option<&CachedFile>,
) -> Result<(Vec<u8>, Option<CachedFile>)> {
    match fetcher
        .fetch_if_none_match(url, MAX_MANIFEST_BYTES, cached.map(|c| c.etag.as_str()))
        .await?
    {
        fsip_delivery::Conditional::NotModified => {
            let c = cached.ok_or_else(|| ClientError::State("304 without a stored copy".into()))?;
            Ok((crate::core::unb64(&c.file)?, Some(c.clone())))
        }
        fsip_delivery::Conditional::Modified { bytes, etag } => {
            let entry = etag.map(|etag| CachedFile {
                etag,
                file: b64(&bytes),
            });
            Ok((bytes, entry))
        }
    }
}

/// Origin from an input: `company.de`, `https://company.de/`, `http://nas:8080`.
pub fn normalize_origin(input: &str) -> Result<(String, String, Option<u16>)> {
    let s = input.trim();
    let with_scheme = if s.contains("://") {
        s.to_owned()
    } else {
        format!("https://{s}")
    };
    let u = url::Url::parse(&with_scheme)
        .map_err(|_| ClientError::NotFound(format!("invalid address {input}")))?;
    let host = u
        .host_str()
        .ok_or_else(|| ClientError::NotFound(format!("invalid address {input}")))?
        .to_ascii_lowercase();
    if !matches!(u.scheme(), "https" | "http") || !u.username().is_empty() || u.password().is_some()
    {
        return Err(ClientError::Unsupported(format!("address {input}")));
    }
    let origin = match u.port() {
        Some(p) => format!("{}://{host}:{p}", u.scheme()),
        None => format!("{}://{host}", u.scheme()),
    };
    Ok((origin, host, u.port()))
}

pub(crate) fn unverified_manifest(file: &[u8]) -> Result<ServerManifest> {
    let env = Envelope::from_slice(file)?;
    Ok(serde_json::from_slice(&env.payload_bytes()?)?)
}

fn capabilities() -> ClientCapabilities {
    ClientCapabilities::core_only()
        .with_profile("auth", 1)
        .with_profile("entitlements", 1)
        .with_profile("live", 1)
        .with_profile("changes", 1)
}

/// Options when adding a server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct AddServerOptions {
    /// The user agreed after [`ClientError::IdentityChangedSinceRemoval`]: the
    /// remembered server ID is replaced by the new one (unconfirmed). Only applies to
    /// servers removed by the user, not to managed servers; an independent source that
    /// contradicts the new ID stays a hard no.
    #[serde(default)]
    pub accept_new_identity: bool,
    /// Server ID from a link (`sid`, spec §4 "Links"): if the presented one differs,
    /// the core aborts before remembering anything. A matching `sid` confirms nothing.
    #[serde(skip)]
    pub expected_server_id: Option<ServerId>,
    /// Only verify and display (identity badge before "Add store"), store nothing.
    #[serde(skip)]
    pub preview: bool,
}

/// Alarm text when a registered server suddenly presents another ID.
pub const IDENTITY_CHANGED_ALARM: &str = "The server ID has changed";

fn random_id() -> String {
    use rand_core::RngCore as _;
    let mut b = [0u8; 16];
    rand_core::OsRng.fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl<T: Transport> ClientCore<T> {
    /// Do the transport rules (HTTPS only) allow this server? Otherwise the error
    /// (`transport_not_allowed`): downloads locked, without a key alarm.
    pub(crate) fn transport_block(&self, rec: &ServerRecord) -> Option<ClientError> {
        self.policy
            .check_transport(&rec.origin)
            .err()
            .map(ClientError::Policy)
            .filter(|e| e.transport_refusal().is_some())
    }

    /// Loads `root/{n+1}` … until the server answers 404 (spec §4 step 1); any other
    /// refusal is an error ([`root_step_end`]).
    pub(crate) async fn update_root_chain<F: Fetcher>(
        &self,
        fetcher: &F,
        loc: &ServerLocations,
        v: &mut ServerVerifier<crate::clock::CoreClock>,
        files: &mut Vec<String>,
    ) -> Result<()> {
        for _ in 0..MAX_ROOT_STEPS {
            let n = v.root().version() + 1;
            match fetcher.fetch(&loc.root(n), MAX_MANIFEST_BYTES).await {
                Ok(bytes) => {
                    v.update_root(&bytes)?;
                    files.push(b64(&bytes));
                }
                Err(e) => return root_step_end(e),
            }
        }
        Err(ClientError::State("too many root versions".into()))
    }

    /// Adds a server (spec §4 "First contact"). Without an independent source the
    /// server ID is remembered and shown as "unconfirmed" (TOFU).
    pub async fn add_server(&self, input: &str) -> Result<ServerSummary> {
        self.add_server_with(input, AddServerOptions::default())
            .await
    }

    /// Like [`Self::add_server`] with options.
    ///
    /// If the presented server ID differs from the remembered one:
    /// * server still in the list → [`ClientError::IdentityAlarm`], the entry
    ///   gets the alarm (store and downloads locked).
    /// * server managed by policy → [`ClientError::IdentityAlarm`].
    /// * server removed by the user → [`ClientError::IdentityChangedSinceRemoval`];
    ///   with `accept_new_identity` the new ID is remembered (unconfirmed).
    pub async fn add_server_with(
        &self,
        input: &str,
        opts: AddServerOptions,
    ) -> Result<ServerSummary> {
        let _guard = self.op_lock.lock().await;
        let (origin, host, port) = normalize_origin(input)?;
        let decision = self.policy.check_server(&origin, None)?;
        self.policy.check_transport(&origin)?;
        let fetcher = crate::net::PolicyFetcher::new(
            self.transport.fetcher(decision.zone)?,
            self.policy.clone(),
            decision.zone,
        );
        let well_known = format!("{origin}{}", fsip_protocol::version::WELL_KNOWN_PATH);
        let manifest_file = match fetcher.fetch(&well_known, MAX_MANIFEST_BYTES).await {
            Err(fsip_delivery::FetchError::NotFound(_)) => {
                return Err(ClientError::NoStore { origin });
            }
            r => r?,
        };
        let presented = unverified_manifest(&manifest_file)?;
        let id = presented.id;
        if opts.expected_server_id.is_some_and(|e| e != id) {
            return Err(ClientError::Link {
                reason: "sid_mismatch",
            });
        }
        // Check the independent source (policy) before remembering anything.
        self.policy.check_server(&origin, Some(&id))?;
        let loc = ServerLocations::new(&origin, &presented.endpoints_or_default());
        let root1 = fetcher.fetch(&loc.root(1), MAX_MANIFEST_BYTES).await?;
        let root = TrustedRoot::bootstrap(&root1, &id)?;
        let mut v = ServerVerifier::new(root, ServerTrustState::default(), self.clock.clone());
        let mut root_files = vec![b64(&root1)];
        self.update_root_chain(&fetcher, &loc, &mut v, &mut root_files)
            .await?;
        let manifest = v.verify_server_manifest(&manifest_file, &host, port)?;
        let spec_version = match manifest.compatibility(&capabilities()) {
            Compatibility::Compatible { spec_version } => spec_version.to_owned(),
            Compatibility::NoCommonVersion => {
                return Err(ClientError::Unsupported(
                    "This server needs a different client version".into(),
                ));
            }
            Compatibility::MissingProfiles(p) => {
                return Err(ClientError::Unsupported(format!(
                    "server requires profiles {}",
                    p.join(", ")
                )));
            }
        };
        if let Some(existing) = self.load_server(&id)? {
            if existing.origin != origin {
                return Err(ClientError::State(format!(
                    "server already added as {}",
                    existing.origin
                )));
            }
        }
        // Still registered, but with another ID: a real alarm case.
        let listed = self
            .load_servers()?
            .into_iter()
            .find(|r| r.origin == origin && r.server_id != id);
        if opts.preview {
            if listed.is_some() {
                return Err(ClientError::IdentityAlarm { origin });
            }
            let confirmed = decision.expected_server_id == Some(id);
            let mut rec = self.new_record(id, origin, &decision, confirmed, manifest, spec_version);
            rec.root_files = root_files;
            Self::absorb(&mut rec, &v);
            return Ok(self.summary(&rec));
        }
        if let Some(mut old) = listed {
            old.alarm = Some(IDENTITY_CHANGED_ALARM.into());
            self.save_record(&old)?;
            let _ = self.notice_alarm(&old.server_id, &host);
            self.note_connection(&old.server_id, Err(IDENTITY_CHANGED_ALARM.into()));
            return Err(ClientError::IdentityAlarm { origin });
        }
        let mut tofu = DbTofu(&self.db);
        let outcome = match tofu_check(&mut tofu, &origin, id, decision.expected_server_id) {
            Ok(o) => o,
            Err(TrustError::TofuMismatch { .. }) if decision.managed => {
                return Err(ClientError::IdentityAlarm { origin });
            }
            Err(TrustError::TofuMismatch { pinned, .. }) if !opts.accept_new_identity => {
                return Err(ClientError::IdentityChangedSinceRemoval {
                    origin,
                    previous: pinned,
                    presented: id,
                });
            }
            Err(TrustError::TofuMismatch { .. }) => {
                tofu_replace(&mut tofu, &origin, id, decision.expected_server_id)?
            }
            Err(e) => return Err(e.into()),
        };
        let confirmed = matches!(
            outcome,
            TofuOutcome::NewConfirmed | TofuOutcome::Known { confirmed: true }
        );
        let mut rec = self.new_record(id, origin, &decision, confirmed, manifest, spec_version);
        rec.root_files = root_files;
        Self::absorb(&mut rec, &v);
        self.save_record(&rec)?;
        self.note_connection(&rec.server_id, Ok(()));
        Ok(self.summary(&rec))
    }

    fn new_record(
        &self,
        id: ServerId,
        origin: String,
        decision: &fsip_policy::ServerDecision,
        confirmed: bool,
        manifest: ServerManifest,
        spec_version: String,
    ) -> ServerRecord {
        ServerRecord {
            server_id: id,
            origin,
            zone: decision.zone,
            managed: decision.managed,
            confirmed,
            manifest,
            spec_version,
            root_payload: String::new(),
            root_files: Vec::new(),
            trust: ServerTrustState::default(),
            timestamp: None,
            snapshot: None,
            files: FileMap::new(),
            status: PingStatus::default(),
            alarm: None,
            device_id: random_id(),
            added_at: self.now(),
            account: crate::account::AccountInfo::default(),
            http_cache: HttpCache::default(),
            key_check: None,
            hidden_sealed: None,
        }
    }

    /// Ping (spec §3): load and verify `fsip.json` and `timestamp.json`. Updates
    /// name, status, maintenance and message of the day.
    pub async fn ping(&self, id: &ServerId) -> Result<ServerSummary> {
        let _guard = self.op_lock.lock().await;
        let mut rec = self.record(id)?;
        let res = self.ping_inner(&mut rec).await;
        match &res {
            Ok(()) => {
                rec.status.last_ok = Some(self.now());
                rec.status.last_error = None;
                rec.key_check = None;
                self.note_connection(id, Ok(()));
            }
            Err(e) => {
                rec.status.last_error = Some(e.to_string());
                rec.note_key_check_error(e);
                if let Some(alarm) = crate::connection::alarm_for(e) {
                    rec.alarm = Some(alarm);
                    let host = normalize_origin(&rec.origin)
                        .map(|(_, h, _)| h)
                        .unwrap_or_default();
                    let _ = self.notice_alarm(id, &host);
                }
                self.note_connection(id, Err(e.to_string()));
            }
        }
        self.save_record(&rec)?;
        res.map(|()| self.summary(&rec))
    }

    async fn ping_inner(&self, rec: &mut ServerRecord) -> Result<()> {
        let fetcher = self.fetcher(rec)?;
        let (_, host, port) = normalize_origin(&rec.origin)?;
        let loc = ServerLocations::new(&rec.origin, &rec.manifest.endpoints_or_default());
        let mut v = self.verifier(rec)?;
        let mut files = rec.root_files.clone();
        self.update_root_chain(&fetcher, &loc, &mut v, &mut files)
            .await?;
        let (mf, mf_cache) = fetch_conditional(
            &fetcher,
            &loc.server_manifest(),
            rec.http_cache.manifest.as_ref(),
        )
        .await?;
        let m = v.verify_server_manifest(&mf, &host, port)?;
        let (ts_bytes, ts_cache) = fetch_conditional(
            &fetcher,
            &loc.timestamp(),
            rec.http_cache.timestamp.as_ref(),
        )
        .await?;
        let vt = v.verify_timestamp(&ts_bytes)?;
        rec.http_cache = HttpCache {
            manifest: mf_cache,
            timestamp: ts_cache,
        };
        rec.status.clock_warning = vt.time_report.is_some_and(|r| r.skew_warning);
        rec.manifest = m;
        rec.timestamp = Some(vt.timestamp);
        rec.root_files = files;
        Self::absorb(rec, &v);
        Ok(())
    }

    /// Confirms the server ID manually (e.g. after checking with the operator).
    pub fn confirm_server(&self, id: &ServerId) -> Result<()> {
        let mut rec = self.record(id)?;
        let mut tofu = DbTofu(&self.db);
        tofu_check(&mut tofu, &rec.origin, rec.server_id, Some(rec.server_id))?;
        rec.confirmed = true;
        self.save_record(&rec)
    }

    /// Removes a server from the list (installed content stays, appendix B2).
    ///
    /// Without `forget_identity` the remembered server ID stays, so a later change
    /// is noticed ([`ClientError::IdentityChangedSinceRemoval`] when adding again);
    /// with `forget_identity` the next contact counts as first contact again.
    pub fn remove_server(&self, id: &ServerId, forget_identity: bool) -> Result<()> {
        self.notices_forget(id);
        // Delete device rights and access areas with their keys (appendix B2).
        let _ = self.wipe_hidden(id, false);
        let rec = self.record(id)?;
        self.set_server_color(id, None)?;
        self.db.delete_server(id)?;
        self.forget_connection(id);
        if forget_identity {
            DbTofu(&self.db).remove(&rec.origin)?;
        }
        Ok(())
    }

    /// All servers.
    pub fn servers(&self) -> Result<Vec<ServerSummary>> {
        Ok(self
            .load_servers()?
            .iter()
            .map(|r| self.summary(r))
            .collect())
    }

    /// Adds servers registered by policy that are still missing (managed mode).
    pub async fn add_managed_servers(&self) -> Vec<(String, Result<ServerSummary>)> {
        let mut out = Vec::new();
        let managed: Vec<String> = self
            .policy
            .servers
            .managed
            .iter()
            .map(|m| m.origin.clone())
            .collect();
        let known: Vec<String> = self
            .load_servers()
            .map(|v| v.into_iter().map(|r| r.origin).collect())
            .unwrap_or_default();
        for o in managed {
            let Ok((origin, _, _)) = normalize_origin(&o) else {
                continue;
            };
            if !known.contains(&origin) {
                out.push((o.clone(), self.add_server(&o).await));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        assert_eq!(
            normalize_origin("Store.Example/").unwrap().0,
            "https://store.example"
        );
        assert_eq!(
            normalize_origin("http://nas:8080/x").unwrap(),
            ("http://nas:8080".into(), "nas".into(), Some(8080))
        );
        assert!(normalize_origin("ftp://x").is_err());
        assert!(normalize_origin("https://u:p@x.de").is_err());
    }

    #[test]
    fn only_404_ends_the_root_chain() {
        let u = || "https://x/fsip/pub/root/2.json".to_owned();
        assert!(root_step_end(FetchError::NotFound(u())).is_ok());
        for e in [
            FetchError::Forbidden(u()),
            FetchError::Status {
                status: 401,
                url: u(),
            },
            FetchError::Status {
                status: 503,
                url: u(),
            },
            FetchError::TooLarge { limit: 1, url: u() },
        ] {
            assert!(matches!(root_step_end(e), Err(ClientError::KeyCheck(_))));
        }
        assert!(matches!(
            root_step_end(FetchError::Network("weg".into())),
            Err(ClientError::Fetch(_))
        ));
        // Refused locally by the transport rules: no "Key check failed".
        let e = root_step_end(FetchError::NotAllowed(
            "transport not allowed: http:// for http://x/fsip/pub/root/2.json".into(),
        ))
        .unwrap_err();
        assert!(!matches!(e, ClientError::KeyCheck(_)), "{e}");
        assert_eq!(e.code(), "transport_not_allowed");
        let mut rec_key_check = Some("HTTP 403 for Policy: alt".to_owned());
        if e.transport_refusal().is_some() {
            rec_key_check = None;
        }
        assert!(rec_key_check.is_none());
    }
}
