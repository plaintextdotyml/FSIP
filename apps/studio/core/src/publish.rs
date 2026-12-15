//! Publishing: checks first (required details, country profile DE, age ratings,
//! legal notice, keys; plus the server's check like `fsip verify`), then one
//! click: sign locally, upload only missing chunks, make visible atomically.

use std::sync::Arc;

use fsip_admin::client::Progress;
use fsip_admin::proto::PublishReport;
use fsip_cli::push::{self, PushOptions};
use fsip_protocol::{Item, ReleaseList};
use serde::Serialize;

use crate::Studio;
use crate::drafts::{self, PublishSelection};
use crate::error::{Result, StudioError};
use crate::items::ItemForm;
use crate::project::{LegalForm, legal_of};

/// A finding of the check.
#[derive(Debug, Clone, Serialize)]
pub struct Issue {
    /// `error` (prevents publishing), `warn` or `info` (notice only).
    pub level: &'static str,
    /// Code (Text `check.<code>`).
    pub code: &'static str,
    /// Affected content.
    pub item: Option<String>,
    /// Detail (rule and basis, country).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Result of the check.
#[derive(Debug, Clone, Serialize)]
pub struct PublishCheck {
    /// Studio's findings.
    pub issues: Vec<Issue>,
    /// The server's check (dry run), if connected and without errors before.
    pub server: Option<PublishReport>,
    /// Error of the dry run.
    pub server_error: Option<StudioError>,
    /// New chunks to upload (already done in the dry run).
    pub uploaded_chunks: usize,
    /// Total chunks.
    pub all_chunks: usize,
    /// May be published.
    pub ready: bool,
    /// Comparison with the server.
    pub sync: Option<crate::sync::SyncView>,
}

/// Result of publishing.
#[derive(Debug, Clone, Serialize)]
pub struct PublishOutcome {
    /// Server report.
    pub report: PublishReport,
    /// Newly uploaded chunks.
    pub uploaded_chunks: usize,
    /// Total chunks.
    pub all_chunks: usize,
    /// Uploaded files.
    pub uploaded: usize,
    /// Uploaded bytes.
    pub bytes: u64,
}

fn local_issues(
    p: &fsip_cli::project::Project,
    meta: &crate::ProjectMeta,
    connected: bool,
    sel: Option<&PublishSelection>,
) -> Result<Vec<Issue>> {
    let business = meta.business;
    let mut out = Vec::new();
    // Country profiles and market rules (change 2027-01-I): `must` blocks, `should`
    // warns, `unclear` informs.
    for (level, code, detail) in crate::markets::publish_findings(p, meta) {
        out.push(Issue {
            level,
            code,
            item: None,
            detail: Some(detail),
        });
    }
    let mut add = |level, code, item: Option<&str>| {
        out.push(Issue {
            level,
            code,
            item: item.map(str::to_owned),
            detail: None,
        });
    };
    if !connected {
        add("error", "not_connected", None);
    }
    let legal = LegalForm::from_legal(&legal_of(p), business);
    if !legal.complete() {
        add(
            if business { "error" } else { "warn" },
            "legal_incomplete",
            None,
        );
    }
    let ids = p.item_ids()?;
    if ids.is_empty() {
        add("info", "no_items", None);
    }
    for id in &ids {
        // Only what goes along: unselected content keeps its old state.
        if sel.is_some_and(|s| !s.items.iter().any(|x| x == id.as_str())) {
            continue;
        }
        let item: Item = fsip_cli::fsutil::read_json(&p.item_path(id))?;
        let rel: Option<ReleaseList> = fsip_cli::fsutil::read_json_opt(&p.releases_path(id))?;
        let sid = Some(id.as_str());
        let needs_files = matches!(
            item.entry.kind.to_string().as_str(),
            "app" | "package" | "document" | "media" | "course"
        );
        if needs_files
            && rel
                .as_ref()
                .is_none_or(|l| l.releases.iter().all(|r| l.is_revoked(r.seq)))
        {
            add("warn", "no_release", sid);
        }
        if item.all_age_ratings().is_empty() {
            add("warn", "no_age_rating", sid);
        }
        if fsip_protocol::catalog::is_placeholder_icon(&item.entry.icon) {
            add("warn", "placeholder_icon", sid);
        }
        let f: ItemForm = crate::items::ItemForm {
            description: crate::items::blocks_to_markdown(&item),
            ..Default::default()
        };
        if f.description.trim().chars().count() < 40 {
            add("warn", "short_description", sid);
        }
        let access = item.entry.access.to_string();
        if access == "purchase" && item.external_purchase_url.is_none() && item.offers.is_none() {
            add("error", "purchase_without_shop", sid);
        }
        if access == "purchase" && item.entry.price_hint.is_none() {
            add("warn", "no_price", sid);
        }
    }
    // Relations and components (change 2027-01-J1): the same check as when
    // publishing, visible beforehand.
    let mut late: Vec<Issue> = Vec::new();
    let mut items = Vec::new();
    let mut lists = Vec::new();
    for id in &ids {
        items.push(fsip_cli::fsutil::read_json::<Item>(&p.item_path(id))?);
        if let Some(l) = fsip_cli::fsutil::read_json_opt::<ReleaseList>(&p.releases_path(id))? {
            lists.push(l);
        }
    }
    let paths = fsip_cli::publish::refs::project_release_paths(p, &lists);
    for f in fsip_cli::publish::refs::relation_findings(&items, &paths) {
        late.push(Issue {
            level: "error",
            code: f.code,
            item: Some(f.item),
            detail: (!f.other.is_empty()).then_some(f.other),
        });
    }
    for id in &ids {
        if let Ok(form) = crate::components::load(p, id.as_str()) {
            for c in form.unmatched {
                late.push(Issue {
                    level: "warn",
                    code: "component_rule_unmatched",
                    item: Some(id.to_string()),
                    detail: Some(c),
                });
            }
        }
    }
    if let Some(s) = &p.config.look.start_item {
        if !ids.iter().any(|i| i.as_str() == s) {
            late.push(Issue {
                level: "error",
                code: "start_item_missing",
                item: Some(s.clone()),
                detail: None,
            });
        }
    }
    // Designed pages (change 2027-01-K1): the same rules as when publishing.
    for (code, item, detail) in crate::pages::publish_findings(p)? {
        late.push(Issue {
            level: "error",
            code,
            item,
            detail: Some(detail),
        });
    }
    let (_, _, root) = p.latest_root()?;
    if (1..=64).any(|i| p.root_key_path(i).exists()) {
        add("warn", "root_keys_on_computer", None);
    }
    if root.expires.unix() - fsip_protocol::UtcTime::now_system().unix() < 30 * 86_400 {
        add("warn", "root_expiring", None);
    }
    out.extend(late);
    Ok(out)
}

impl Studio {
    /// Checks everything and does a dry run on the server (already uploads missing chunks,
    /// but publishes nothing).
    pub async fn check(
        &self,
        progress: Option<Box<dyn Fn(Progress) + Send + Sync>>,
    ) -> Result<PublishCheck> {
        self.check_selected(progress, None).await
    }

    /// Like [`Self::check`], only for the selection.
    pub async fn check_selected(
        &self,
        progress: Option<Box<dyn Fn(Progress) + Send + Sync>>,
        sel: Option<PublishSelection>,
    ) -> Result<PublishCheck> {
        let (p, pass, meta, _) = self.snapshot().await?;
        let connected = meta.server.is_some();
        let mut issues = local_issues(&p, &meta, connected, sel.as_ref())?;
        let blocking = issues.iter().any(|i| i.level == "error");
        let mut check = PublishCheck {
            issues: Vec::new(),
            server: None,
            server_error: None,
            uploaded_chunks: 0,
            all_chunks: 0,
            ready: false,
            sync: None,
        };
        if connected && !blocking {
            // Server unreachable: a finding on the page, the check does not abort.
            let reached = match self.client().await {
                Ok(c) => c.info().await.map(|i| (c, i)).map_err(StudioError::from),
                Err(e) => Err(e),
            };
            let (client, info) = match reached {
                Ok(x) => x,
                Err(e) => {
                    check.server_error = Some(e);
                    check.issues = issues;
                    return Ok(check);
                }
            };
            // If another device published, this state would overwrite it.
            let sync = self.sync_status().await?;
            if sync.blocks_publish() {
                issues.push(Issue {
                    level: "error",
                    code: sync.state,
                    item: None,
                    detail: None,
                });
                check.issues = issues;
                check.sync = Some(sync);
                return Ok(check);
            }
            check.sync = Some(sync);
            if info.online.iter().any(|k| !k.in_root) {
                let pending = !p
                    .latest_root()
                    .map(|(_, _, r)| {
                        info.online.iter().all(|k| {
                            r.roles
                                .timestamp
                                .keyids
                                .iter()
                                .chain(r.roles.snapshot.keyids.iter())
                                .any(|id| id.to_string() == k.key_id)
                        })
                    })
                    .unwrap_or(false);
                if pending {
                    issues.push(Issue {
                        level: "warn",
                        code: "server_keys_pending",
                        item: None,
                        detail: None,
                    });
                }
            }
            let ov = drafts::overrides(&p, sel.as_ref())?;
            match run_push(p, pass, client, true, progress, ov).await {
                Ok(o) => {
                    check.ready = o.report.ok && o.report.errors.is_empty();
                    check.uploaded_chunks = o.uploaded_chunks;
                    check.all_chunks = o.all_chunks;
                    check.server = Some(o.report);
                }
                Err(e) => check.server_error = Some(e),
            }
        }
        check.issues = issues;
        Ok(check)
    }

    /// Publishes.
    pub async fn publish(
        &self,
        progress: Option<Box<dyn Fn(Progress) + Send + Sync>>,
    ) -> Result<PublishOutcome> {
        self.publish_selected(progress, None).await
    }

    /// Publishes only the selection; unselected content keeps its last published
    /// state on the server.
    pub async fn publish_selected(
        &self,
        progress: Option<Box<dyn Fn(Progress) + Send + Sync>>,
        sel: Option<PublishSelection>,
    ) -> Result<PublishOutcome> {
        let (p, pass, meta, _) = self.snapshot().await?;
        let issues = local_issues(&p, &meta, meta.server.is_some(), sel.as_ref())?;
        if let Some(i) = issues.iter().find(|i| i.level == "error") {
            return Err(
                StudioError::new("invalid", format!("check failed: {}", i.code))
                    .with("check", i.code),
            );
        }
        let client = self.client().await?;
        // Confirmations for high-risk countries go to the audit log first.
        self.log_unlocks().await;
        let sync = self.sync_status().await?;
        if sync.blocks_publish() {
            return Err(StudioError::new(
                sync.state,
                "the server has a version this project does not know",
            )
            .with("server_snapshot", sync.server_snapshot.to_string()));
        }
        let ov = drafts::overrides(&p, sel.as_ref())?;
        let o = run_push(p.clone(), pass, client, false, progress, ov).await?;
        if o.report.ok {
            drafts::commit(&p, sel.as_ref())?;
        }
        Ok(o)
    }

    /// What can be selected for the next publish.
    pub async fn publish_plan(&self) -> Result<drafts::PublishPlan> {
        self.with(|o| drafts::plan(&o.p)).await
    }
}

async fn run_push(
    p: fsip_cli::project::Project,
    pass: zeroize::Zeroizing<String>,
    client: Arc<fsip_admin::client::AdminClient>,
    dry_run: bool,
    progress: Option<Box<dyn Fn(Progress) + Send + Sync>>,
    ov: fsip_cli::publish::SourceOverrides,
) -> Result<PublishOutcome> {
    // Signing is CPU work: own thread with its own runtime.
    let handle = tokio::runtime::Handle::current();
    let o = tokio::task::spawn_blocking(move || {
        handle.block_on(async {
            let mut pw = fsip_cli::keystore::Passphrases::fixed(&pass);
            push::push_with(
                &p,
                client,
                PushOptions {
                    out: None,
                    dry_run,
                    progress,
                },
                &mut pw,
                &ov,
            )
            .await
        })
    })
    .await
    .map_err(|e| StudioError::new("io", e.to_string()))??;
    Ok(PublishOutcome {
        report: o.remote.publish,
        uploaded_chunks: o.remote.uploaded_chunks,
        all_chunks: o.remote.all_chunks,
        uploaded: o.remote.uploaded,
        bytes: o.remote.bytes,
    })
}
