//! Tauri app of FSIP Studio: a thin layer over `fsip-studio-core`. The
//! UI only gets data; keys and passphrase stay in the core.
#![forbid(unsafe_code)]

use std::sync::Arc;

use fsip_studio_core::drafts::PublishSelection;
use fsip_studio_core::items::{ImageCheck, ItemForm, ItemRow};
use fsip_studio_core::keys::{AuditView, KeysOverview};
use fsip_studio_core::project::{
    CreateRequest, LegalForm, ProjectSummary, RootBackup, StoreSettings,
};
use fsip_studio_core::publish::{PublishCheck, PublishOutcome};
use fsip_studio_core::releases::{ReleaseForm, ReleaseResult, ReleaseRow};
use fsip_studio_core::scan::BuildScan;
use fsip_studio_core::server::ServerView;
use fsip_studio_core::setup::{
    ConnectRequest, DnsView, HostKeyView, Outcome, PlanRequest, PlanView, SshMemo, StatusView,
    SurveyView,
};
use fsip_studio_core::{Studio, StudioError};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

type S<'a> = State<'a, Arc<Studio>>;
type R<T> = Result<T, StudioError>;

/// Initial UI state.
#[derive(Debug, Serialize)]
struct AppView {
    project: Option<ProjectSummary>,
    recent: Vec<String>,
    /// "Recent stores" with name and stored passphrase.
    recent_stores: Vec<fsip_studio_core::RecentStore>,
    keyring: bool,
    /// Connected keychain of this build (`macos-keychain` …) or `None`.
    keyring_backend: Option<&'static str>,
    /// "Open the last store on start".
    open_last: bool,
    default_dir: String,
    device: String,
    country: String,
}

fn country() -> String {
    let mut tags: Vec<String> = ["LC_ALL", "LANG"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .filter(|v| !v.is_empty())
        .take(1)
        .collect();
    if cfg!(any(target_os = "macos", windows)) || tags.is_empty() {
        tags.splice(0..0, sys_locale::get_locales());
    }
    fsip_client_core::locale::from_tags(&tags, "DE").1
}

fn device() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "FSIP Studio".into())
}

#[tauri::command]
async fn app_state(app: AppHandle, st: S<'_>) -> R<AppView> {
    let home = app
        .path()
        .document_dir()
        .or_else(|_| app.path().home_dir())
        .unwrap_or_default();
    Ok(AppView {
        project: st.summary().await.ok(),
        recent: st.prefs().recent,
        recent_stores: st.recent_stores(),
        keyring: st.keyring(),
        keyring_backend: fsip_auth::store::native_backend(),
        open_last: st.prefs().open_last != Some(false),
        default_dir: home.join("FSIP").display().to_string(),
        device: device(),
        country: country(),
    })
}

#[tauri::command]
async fn project_create(st: S<'_>, req: CreateRequest) -> R<ProjectSummary> {
    st.create(req).await
}

#[tauri::command]
async fn project_open(
    st: S<'_>,
    dir: String,
    passphrase: Option<String>,
    remember: bool,
) -> R<ProjectSummary> {
    st.open(&dir, passphrase, remember).await
}

/// On start: open the last store with a stored passphrase (`None` = nothing).
#[tauri::command]
async fn project_auto_open(st: S<'_>) -> R<Option<ProjectSummary>> {
    st.auto_open().await.transpose()
}

#[tauri::command]
async fn passphrase_saved(st: S<'_>) -> R<bool> {
    st.passphrase_saved().await
}

#[tauri::command]
async fn passphrase_remember(st: S<'_>, on: bool) -> R<bool> {
    st.remember_passphrase(on).await
}

#[tauri::command]
fn set_open_last(st: S<'_>, on: bool) -> R<()> {
    st.set_open_last(on);
    Ok(())
}

#[tauri::command]
async fn project_close(st: S<'_>) -> R<()> {
    st.close().await;
    Ok(())
}

#[tauri::command]
async fn project_summary(st: S<'_>) -> R<ProjectSummary> {
    st.summary().await
}

#[tauri::command]
async fn root_backup(
    st: S<'_>,
    target: String,
    remove_local: bool,
    create: Option<bool>,
) -> R<RootBackup> {
    st.backup_root_keys(&target, remove_local, create.unwrap_or(false))
        .await
}

/// Native folder dialog (Rust side of the dialog plugin; the UI only gets the
/// selected path, no file access in the WebView). `None` = cancelled.
#[tauri::command]
async fn pick_folder(app: AppHandle, start: Option<String>) -> R<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let home = fsip_studio_core::paths::home();
    let mut dlg = app.dialog().file();
    if let Some(s) = start.filter(|s| !s.trim().is_empty()) {
        let p = fsip_studio_core::paths::expand(&s, home.as_deref());
        if let Some(dir) = p.ancestors().find(|a| a.is_dir()) {
            dlg = dlg.set_directory(dir);
        }
    } else if let Some(h) = &home {
        dlg = dlg.set_directory(h);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    dlg.pick_folder(move |f| {
        let _ = tx.send(f);
    });
    let picked = rx.await.ok().flatten();
    Ok(picked
        .and_then(|f| f.into_path().ok())
        .map(|p| p.display().to_string()))
}

/// Shows the project folder in the file manager (Finder, Explorer, Files).
#[tauri::command]
async fn project_reveal(st: S<'_>) -> R<bool> {
    let dir = st.summary().await?.dir;
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(&dir);
        c
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("explorer");
        c.arg(&dir);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(&dir);
        c
    };
    Ok(cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok())
}

/// Opens a source ("Learn more") in the browser: only `https`, without whitespace or
/// control characters. The UI showed the host for confirmation beforehand.
#[tauri::command]
fn open_url(url: String) -> R<bool> {
    if !safe_https(&url) {
        return Err(StudioError::new(
            "invalid",
            "only https addresses can be opened",
        ));
    }
    let mut cmd = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        std::process::Command::new("xdg-open")
    };
    Ok(cmd
        .arg(&url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok())
}

fn safe_https(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    url.len() <= 2048
        && !host.is_empty()
        && !host.contains('@')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
        && !url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\')
}

#[tauri::command]
async fn root_restore(st: S<'_>, source: String) -> R<usize> {
    st.restore_root_keys(&source).await
}

#[tauri::command]
async fn legal_get(st: S<'_>) -> R<LegalForm> {
    st.legal().await
}

#[tauri::command]
async fn legal_set(st: S<'_>, form: LegalForm) -> R<LegalForm> {
    st.set_legal(form).await
}

#[tauri::command]
async fn markets_get(st: S<'_>) -> R<fsip_studio_core::markets::MarketsView> {
    st.markets().await
}

#[tauri::command]
async fn market_get(st: S<'_>, code: String) -> R<fsip_studio_core::markets::CountryDetail> {
    st.market(&code).await
}

#[tauri::command]
async fn market_set(
    st: S<'_>,
    code: String,
    mode: String,
    restriction: Option<String>,
) -> R<fsip_studio_core::markets::CountryDetail> {
    st.set_market(&code, &mode, restriction).await
}

#[tauri::command]
async fn market_answer(
    st: S<'_>,
    code: String,
    condition: String,
    yes: bool,
) -> R<fsip_studio_core::markets::CountryDetail> {
    st.answer_market_question(&code, &condition, yes).await
}

#[tauri::command]
async fn market_field(
    st: S<'_>,
    code: String,
    path: String,
    value: String,
) -> R<fsip_studio_core::markets::CountryDetail> {
    st.set_market_field(&code, &path, &value).await
}

#[tauri::command]
async fn community_get(st: S<'_>) -> R<fsip_studio_core::community::CommunityView> {
    st.community().await
}

#[tauri::command]
async fn community_set(
    st: S<'_>,
    form: fsip_studio_core::community::CommunityForm,
) -> R<fsip_studio_core::community::CommunityView> {
    st.set_community(form).await
}

#[tauri::command]
async fn access_get(st: S<'_>) -> R<fsip_studio_core::access::AccessView> {
    st.access().await
}

#[tauri::command]
async fn access_create(
    st: S<'_>,
    name: String,
    title: String,
    tier: String,
) -> R<fsip_studio_core::access::AccessView> {
    st.access_create(&name, &title, &tier).await
}

#[tauri::command]
async fn access_place(
    st: S<'_>,
    item: String,
    to: String,
) -> R<fsip_studio_core::access::AccessView> {
    st.access_place(&item, &to).await
}

#[tauri::command]
async fn access_link(
    st: S<'_>,
    form: fsip_studio_core::access::LinkForm,
) -> R<fsip_studio_core::access::NewLinkView> {
    st.access_link(form).await
}

#[tauri::command]
async fn access_revoke(
    st: S<'_>,
    locator: String,
    rotate: bool,
) -> R<fsip_studio_core::access::AccessView> {
    st.access_revoke(&locator, rotate).await
}

#[tauri::command]
async fn access_rotate(st: S<'_>, space: String) -> R<fsip_studio_core::access::AccessView> {
    st.access_rotate(&space).await
}

#[tauri::command]
async fn access_leak_check(st: S<'_>) -> R<fsip_studio_core::access::LeakCheck> {
    st.access_leak_check().await
}

#[tauri::command]
async fn moderation_queue(st: S<'_>, state: Option<String>) -> R<serde_json::Value> {
    st.moderation_queue(state).await
}

#[tauri::command]
async fn moderation_decide(
    st: S<'_>,
    id: String,
    form: fsip_studio_core::moderation::DecisionForm,
) -> R<serde_json::Value> {
    st.moderation_decide(&id, form).await
}

#[tauri::command]
async fn moderation_reply(st: S<'_>, id: String, text: String) -> R<serde_json::Value> {
    st.moderation_reply(&id, &text).await
}

#[tauri::command]
async fn moderation_appeals(st: S<'_>) -> R<serde_json::Value> {
    st.moderation_appeals().await
}

#[tauri::command]
async fn moderation_resolve(
    st: S<'_>,
    id: String,
    outcome: String,
    reason: String,
) -> R<serde_json::Value> {
    st.moderation_resolve(&id, &outcome, &reason).await
}

#[tauri::command]
async fn moderation_stats(st: S<'_>) -> R<serde_json::Value> {
    st.moderation_stats().await
}

#[tauri::command]
async fn moderation_templates(st: S<'_>) -> R<Vec<fsip_studio_core::moderation::ReasonTemplate>> {
    st.moderation_templates().await
}

#[tauri::command]
async fn moderation_templates_set(
    st: S<'_>,
    list: Vec<fsip_studio_core::moderation::ReasonTemplate>,
) -> R<Vec<fsip_studio_core::moderation::ReasonTemplate>> {
    st.moderation_templates_set(list).await
}

#[tauri::command]
async fn feeds(st: S<'_>) -> R<Vec<fsip_studio_core::community::FeedRow>> {
    st.feeds().await
}

#[tauri::command]
async fn posts(st: S<'_>, feed: String) -> R<Vec<fsip_studio_core::community::PostRowView>> {
    st.posts(&feed).await
}

#[tauri::command]
async fn post_form(
    st: S<'_>,
    feed: String,
    id: String,
) -> R<fsip_studio_core::community::PostFormView> {
    st.post_form(&feed, &id).await
}

#[tauri::command]
async fn post_save(
    st: S<'_>,
    feed: String,
    form: fsip_studio_core::community::NewPost,
) -> R<fsip_studio_core::community::PostRowView> {
    st.post_save(&feed, form).await
}

#[tauri::command]
async fn post_remove(st: S<'_>, feed: String, id: String) -> R<bool> {
    st.post_remove(&feed, &id).await
}

#[tauri::command]
async fn market_unlock(
    st: S<'_>,
    code: String,
    name: String,
    confirmed: bool,
) -> R<fsip_studio_core::markets::CountryDetail> {
    st.unlock_high_risk(&code, &name, confirmed).await
}

#[tauri::command]
async fn market_lock(st: S<'_>, code: String) -> R<fsip_studio_core::markets::CountryDetail> {
    st.lock_high_risk(&code).await
}

#[tauri::command]
async fn store_get(st: S<'_>) -> R<StoreSettings> {
    st.store_settings().await
}

#[tauri::command]
async fn store_set(st: S<'_>, settings: StoreSettings) -> R<StoreSettings> {
    st.set_store_settings(settings).await
}

#[tauri::command]
async fn server_connect(st: S<'_>, url: String, code: String, device: String) -> R<ServerView> {
    st.connect(&url, &code, &device).await
}

#[tauri::command]
async fn server_view(st: S<'_>) -> R<ServerView> {
    st.server().await
}

#[tauri::command]
async fn server_trust(st: S<'_>) -> R<ServerView> {
    st.trust_server().await
}

#[tauri::command]
async fn server_disconnect(st: S<'_>) -> R<()> {
    st.disconnect().await
}

#[tauri::command]
async fn items(st: S<'_>) -> R<Vec<ItemRow>> {
    st.items().await
}

#[tauri::command]
async fn item_get(st: S<'_>, id: String) -> R<ItemForm> {
    st.item(&id).await
}

#[tauri::command]
async fn item_save(st: S<'_>, form: ItemForm) -> R<ItemForm> {
    st.save_item(form).await
}

#[tauri::command]
async fn item_id_check(st: S<'_>, id: String, name: String) -> R<fsip_studio_core::items::IdCheck> {
    st.check_item_id(&id, &name).await
}

#[tauri::command]
async fn item_delete(st: S<'_>, id: String) -> R<()> {
    st.delete_item(&id).await
}

#[tauri::command]
async fn item_preview(
    st: S<'_>,
    id: String,
    country: String,
) -> R<fsip_client_core::dto::ProductView> {
    st.preview(&id, &country).await
}

#[tauri::command]
async fn pages_get(st: S<'_>) -> R<fsip_studio_core::pages::PagesState> {
    st.pages_get().await
}

#[tauri::command]
async fn pages_preview(
    st: S<'_>,
    layout: serde_json::Value,
    at: Option<i64>,
) -> R<fsip_studio_core::pages::PagesPreview> {
    st.pages_preview(layout, at).await
}

#[tauri::command]
async fn pages_save(
    st: S<'_>,
    layout: Option<serde_json::Value>,
) -> R<Vec<fsip_studio_core::pages::Issue>> {
    st.pages_save(layout).await
}

#[tauri::command]
async fn item_page_get(st: S<'_>, id: String) -> R<fsip_studio_core::pages::ItemPage> {
    st.item_page_get(&id).await
}

#[tauri::command]
async fn item_page_save(
    st: S<'_>,
    id: String,
    blocks: serde_json::Value,
) -> R<Vec<fsip_studio_core::pages::Issue>> {
    st.item_page_save(&id, blocks).await
}

#[tauri::command]
async fn item_page_preview(
    st: S<'_>,
    id: String,
    blocks: serde_json::Value,
    country: String,
) -> R<fsip_studio_core::pages::ItemPagePreview> {
    st.item_page_preview(&id, blocks, &country).await
}

#[tauri::command]
async fn page_image_import(
    st: S<'_>,
    path: String,
) -> R<fsip_studio_core::pages::ImportedImage> {
    st.page_image_import(&path).await
}

#[tauri::command]
async fn asset(st: S<'_>, hash: String) -> R<String> {
    st.asset(&hash).await
}

#[tauri::command]
async fn look_get(st: S<'_>) -> R<fsip_studio_core::look::LookState> {
    st.look_get().await
}

#[tauri::command]
fn look_templates() -> Vec<&'static str> {
    fsip_look::templates::names()
}

#[tauri::command]
async fn look_template(st: S<'_>, name: String, accent: Option<String>) -> R<serde_json::Value> {
    st.look_template(&name, accent).await
}

#[tauri::command]
async fn look_save(
    st: S<'_>,
    doc: Option<serde_json::Value>,
) -> R<fsip_studio_core::look::LookCheck> {
    st.look_save(doc).await
}

#[tauri::command]
async fn look_check(
    st: S<'_>,
    doc: serde_json::Value,
    at: Option<i64>,
    tz_offset_min: i32,
) -> R<fsip_studio_core::look::LookCheck> {
    st.look_check(doc, at, tz_offset_min).await
}

#[tauri::command]
async fn look_import(st: S<'_>, path: String) -> R<fsip_studio_core::look::Imported> {
    st.look_import(&path).await
}

#[tauri::command]
fn image_check(path: String, kind: String) -> R<ImageCheck> {
    fsip_studio_core::items::check_image_file(std::path::Path::new(&path), &kind)
}

#[tauri::command]
fn build_scan(path: String) -> R<BuildScan> {
    fsip_studio_core::scan::scan(std::path::Path::new(&path))
}

#[tauri::command]
async fn scan_builds(st: S<'_>, paths: Vec<String>) -> R<Vec<serde_json::Value>> {
    // Per path: detected or error (the UI shows both per row).
    let found = st.scan_builds(paths).await?;
    Ok(found
        .into_iter()
        .map(|r| match r {
            Ok(b) => serde_json::json!({ "ok": b }),
            Err(e) => serde_json::json!({ "error": e }),
        })
        .collect())
}

#[tauri::command]
async fn release_pack(
    st: S<'_>,
    form: fsip_studio_core::releases::PlatformRelease,
) -> R<Vec<fsip_studio_core::releases::PlatformResult>> {
    st.pack_platforms(form).await
}

/// Native dialog "Choose file…" (multiple) or "Choose folder…".
#[tauri::command]
async fn pick_paths(app: AppHandle, folder: bool) -> R<Vec<String>> {
    use tauri_plugin_dialog::DialogExt;
    let mut dlg = app.dialog().file();
    if let Some(h) = fsip_studio_core::paths::home() {
        dlg = dlg.set_directory(h);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    if folder {
        dlg.pick_folder(move |f| {
            let _ = tx.send(f.map(|x| vec![x]));
        });
    } else {
        dlg.pick_files(move |f| {
            let _ = tx.send(f);
        });
    }
    let picked = rx.await.ok().flatten().unwrap_or_default();
    Ok(picked
        .into_iter()
        .filter_map(|f| f.into_path().ok())
        .map(|p| p.display().to_string())
        .collect())
}

#[tauri::command]
async fn release_create(st: S<'_>, form: ReleaseForm) -> R<ReleaseResult> {
    st.create_release(form).await
}

#[tauri::command]
async fn releases(st: S<'_>, item: String) -> R<Vec<ReleaseRow>> {
    st.releases(&item).await
}

/// Releases → "Components…" (rules and preview).
#[tauri::command]
async fn components_get(
    st: S<'_>,
    item: String,
) -> R<fsip_studio_core::components::ComponentsForm> {
    st.components(&item).await
}

/// Saves the component rules.
#[tauri::command]
async fn components_set(
    st: S<'_>,
    form: fsip_studio_core::components::ComponentsForm,
) -> R<fsip_studio_core::components::ComponentsForm> {
    st.set_components(form).await
}

#[tauri::command]
async fn cloud_guide(st: S<'_>) -> R<fsip_studio_core::cloud::CloudView> {
    st.cloud_guide().await
}

#[tauri::command]
async fn cloud_save(
    st: S<'_>,
    guide: fsip_studio_core::cloud::CloudGuide,
) -> R<fsip_studio_core::cloud::CloudView> {
    st.cloud_save(guide).await
}

#[tauri::command]
async fn cloud_check(st: S<'_>, step: String) -> R<fsip_studio_core::cloud::CheckResult> {
    st.cloud_check(&step).await
}

#[tauri::command]
async fn cloud_write_values(st: S<'_>, dir: String) -> R<String> {
    st.cloud_write_values(&dir).await
}

#[tauri::command]
async fn sync_status(st: S<'_>) -> R<fsip_studio_core::sync::SyncView> {
    st.sync_status().await
}

#[tauri::command]
async fn pull_preview(st: S<'_>) -> R<fsip_studio_core::sync::PullPreview> {
    st.pull_preview().await
}

#[tauri::command]
async fn pull_from_server(st: S<'_>) -> R<fsip_studio_core::sync::PullOutcome> {
    st.pull_from_server().await
}

#[tauri::command]
async fn release_upload(
    st: S<'_>,
    item: String,
    seq: u64,
) -> R<fsip_studio_core::upload::UploadOutcome> {
    st.upload_release(&item, seq).await
}

#[tauri::command]
async fn release_revoke(st: S<'_>, item: String, seq: u64) -> R<()> {
    st.revoke_release(&item, seq).await
}

fn progress(app: AppHandle) -> Box<dyn Fn(fsip_admin::client::Progress) + Send + Sync> {
    Box::new(move |p| {
        let phase = match p.phase {
            fsip_admin::client::Phase::Checking => "checking",
            fsip_admin::client::Phase::Uploading => "uploading",
            fsip_admin::client::Phase::Publishing => "publishing",
        };
        let _ = app.emit(
            "publish-progress",
            serde_json::json!({
                "phase": phase, "done": p.done, "total": p.total, "new_chunks": p.new_chunks,
                "all_chunks": p.all_chunks, "bytes": p.bytes, "bytes_total": p.bytes_total,
            }),
        );
    })
}

#[tauri::command]
async fn publish_check(
    app: AppHandle,
    st: S<'_>,
    selection: Option<PublishSelection>,
) -> R<PublishCheck> {
    st.check_selected(Some(progress(app)), selection).await
}

#[tauri::command]
async fn publish_run(
    app: AppHandle,
    st: S<'_>,
    selection: Option<PublishSelection>,
) -> R<PublishOutcome> {
    st.publish_selected(Some(progress(app)), selection).await
}

#[tauri::command]
async fn publish_plan(st: S<'_>) -> R<fsip_studio_core::drafts::PublishPlan> {
    st.publish_plan().await
}

#[tauri::command]
async fn account_get(st: S<'_>, sub: String) -> R<fsip_admin::proto::EntitlementsView> {
    st.account(&sub).await
}

#[tauri::command]
async fn account_grant(
    st: S<'_>,
    sub: String,
    item: String,
    valid_until: Option<String>,
) -> R<fsip_admin::proto::EntitlementsView> {
    st.grant(&sub, &item, valid_until).await
}

#[tauri::command]
async fn account_revoke(
    st: S<'_>,
    sub: String,
    item: String,
    reason: String,
) -> R<fsip_admin::proto::EntitlementsView> {
    st.revoke(&sub, &item, &reason).await
}

#[tauri::command]
async fn codes_create(
    st: S<'_>,
    form: fsip_studio_core::accounts::CodesForm,
) -> R<fsip_studio_core::accounts::CodesCreated> {
    st.codes_create(form).await
}

#[tauri::command]
async fn codes_list(st: S<'_>) -> R<Vec<fsip_admin::proto::RedeemBatchView>> {
    st.codes_list().await
}

#[tauri::command]
async fn codes_revoke(
    st: S<'_>,
    batch: String,
    end_rights: bool,
) -> R<fsip_admin::proto::RedeemRevokeResponse> {
    st.codes_revoke(&batch, end_rights).await
}

#[tauri::command]
fn codes_passphrase() -> String {
    fsip_studio_core::Studio::generate_passphrase()
}

#[tauri::command]
async fn reports(st: S<'_>) -> R<fsip_admin::proto::ReportList> {
    st.reports().await
}

#[tauri::command]
async fn report_update(
    st: S<'_>,
    id: String,
    status: String,
    decision: Option<String>,
) -> R<fsip_admin::proto::ReportView> {
    st.update_report(&id, &status, decision).await
}

#[tauri::command]
async fn stats(st: S<'_>) -> R<fsip_admin::proto::Stats> {
    st.stats().await
}

#[tauri::command]
async fn keys_overview(st: S<'_>) -> R<KeysOverview> {
    st.keys().await
}

#[tauri::command]
async fn key_rotate(st: S<'_>, role: String) -> R<u64> {
    st.rotate(&role).await
}

#[tauri::command]
async fn delegation_add(st: S<'_>, name: String, key: String, items: Vec<String>) -> R<u64> {
    st.add_delegation(&name, &key, items).await
}

#[tauri::command]
async fn delegation_remove(st: S<'_>, name: String) -> R<u64> {
    st.remove_delegation(&name).await
}

#[tauri::command]
async fn admin_keys(st: S<'_>) -> R<Vec<fsip_admin::proto::AdminKeyInfo>> {
    st.admin_keys().await
}

#[tauri::command]
async fn admin_key_remove(st: S<'_>, key_id: String) -> R<()> {
    st.remove_admin_key(&key_id).await
}

#[tauri::command]
async fn pairing_code(
    st: S<'_>,
    role: String,
    items: Vec<String>,
    minutes: u32,
) -> R<fsip_admin::proto::PairingCodeResponse> {
    st.pairing_code(&role, items, minutes).await
}

#[tauri::command]
async fn audit_log(st: S<'_>) -> R<AuditView> {
    st.audit().await
}

#[tauri::command]
async fn setup_local_auth(st: S<'_>) -> R<fsip_studio_core::fsip_provision::ssh::keys::LocalAuth> {
    Ok(st.setup_local_auth().await)
}

#[tauri::command]
async fn setup_memo(st: S<'_>) -> R<Option<SshMemo>> {
    st.setup_memo().await
}

#[tauri::command]
async fn setup_connect(st: S<'_>, req: ConnectRequest) -> R<HostKeyView> {
    st.setup_connect(req).await
}

#[tauri::command]
async fn setup_trust(st: S<'_>, confirmed: bool) -> R<SurveyView> {
    st.setup_trust(confirmed).await
}

#[tauri::command]
async fn setup_dns(st: S<'_>, domain: String) -> R<DnsView> {
    st.setup_dns(&domain).await
}

#[tauri::command]
async fn setup_plan(st: S<'_>, req: PlanRequest) -> R<PlanView> {
    st.setup_plan(req).await
}

/// Runs the plan; progress as event `setup-progress`.
#[tauri::command]
async fn setup_run(app: AppHandle, st: S<'_>) -> R<Outcome> {
    st.setup_run(Box::new(move |p| {
        let _ = app.emit("setup-progress", p);
    }))
    .await
}

#[tauri::command]
async fn setup_cancel(st: S<'_>) -> R<()> {
    st.setup_cancel().await;
    Ok(())
}

/// Starts the FSIP client with `--add-server <address>` (the "Servers" page with the
/// address prefilled). `false` if no client was found.
#[tauri::command]
fn open_in_client(url: String) -> R<bool> {
    let ok = url.starts_with("https://")
        && url.len() < 2048
        && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    if !ok {
        return Err(StudioError::new("invalid", "not an https address"));
    }
    let name = if cfg!(windows) {
        "fsip-client.exe"
    } else {
        "fsip-client"
    };
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
    {
        candidates.push(dir.join(name));
    }
    if let Some(paths) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&paths).map(|d| d.join(name)));
    }
    let Some(bin) = candidates.into_iter().find(|p| p.is_file()) else {
        return Ok(false);
    };
    let started = std::process::Command::new(bin)
        .arg("--add-server")
        .arg(&url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok();
    Ok(started)
}

#[tauri::command]
async fn server_status(st: S<'_>) -> R<StatusView> {
    st.server_status().await
}

#[tauri::command]
async fn diagnose(st: S<'_>) -> R<fsip_studio_core::diagnose::Diagnosis> {
    st.diagnose().await
}

#[tauri::command]
async fn diagnose_ssh(st: S<'_>) -> R<fsip_studio_core::diagnose::SshReport> {
    st.diagnose_ssh().await
}

#[tauri::command]
async fn publish_verify(
    st: S<'_>,
    report: fsip_admin::proto::PublishReport,
) -> R<fsip_studio_core::diagnose::Diagnosis> {
    st.verify_online(&report).await
}

/// Demo (debug builds only, only with `FSIP_STUDIO_DEMO`): flow as a JSON file
/// that the UI runs step by step (screenshots under Xvfb).
#[tauri::command]
fn demo_script() -> Option<serde_json::Value> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let path = std::env::var("FSIP_STUDIO_DEMO").ok()?;
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Asks the demo script for a screenshot and waits until it is taken.
#[tauri::command]
async fn demo_shot(name: String) -> R<()> {
    if !cfg!(debug_assertions) {
        return Ok(());
    }
    let Ok(dir) = std::env::var("FSIP_STUDIO_DEMO_DIR") else {
        return Ok(());
    };
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Ok(());
    }
    let req = std::path::Path::new(&dir).join(format!("{name}.request"));
    std::fs::write(&req, b"")?;
    for _ in 0..200 {
        if !req.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    Ok(())
}

/// Debug builds only: demo against a simulated server (paths under one
/// folder, `admin@1` without a public certificate).
fn demo_overrides(studio: &Studio) {
    if !cfg!(debug_assertions) {
        return;
    }
    if let Ok(root) = std::env::var("FSIP_STUDIO_DEMO_LAYOUT_ROOT") {
        studio
            .set_setup_layout(fsip_studio_core::fsip_provision::plan::layout::Layout::under(&root));
    }
    if let Ok(url) = std::env::var("FSIP_STUDIO_DEMO_VERIFY_URL") {
        studio.set_setup_verify_url(Some(url));
    }
}

/// Starts the app.
pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data)?;
            let studio = Studio::new(
                data,
                fsip_auth::store::os_store_or_memory("org.fsip.studio"),
            );
            // Bundled server programs (scripts/build-server-bundle.sh).
            if let Ok(res) = app.path().resource_dir() {
                studio.set_server_bundles(vec![res.join("server-bundle")]);
            }
            demo_overrides(&studio);
            app.manage(Arc::new(studio));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            markets_get,
            market_get,
            market_set,
            market_answer,
            market_field,
            market_unlock,
            market_lock,
            app_state,
            look_get,
            look_templates,
            look_template,
            look_save,
            look_check,
            look_import,
            pages_get,
            pages_preview,
            pages_save,
            item_page_get,
            item_page_save,
            item_page_preview,
            page_image_import,
            project_create,
            project_open,
            project_close,
            project_auto_open,
            passphrase_saved,
            passphrase_remember,
            set_open_last,
            project_summary,
            root_backup,
            root_restore,
            pick_folder,
            project_reveal,
            open_url,
            legal_get,
            legal_set,
            store_get,
            store_set,
            server_connect,
            server_view,
            server_trust,
            server_disconnect,
            items,
            item_get,
            item_save,
            item_delete,
            item_id_check,
            item_preview,
            asset,
            image_check,
            build_scan,
            release_create,
            scan_builds,
            release_pack,
            pick_paths,
            releases,
            components_get,
            components_set,
            release_revoke,
            release_upload,
            sync_status,
            cloud_guide,
            cloud_save,
            cloud_check,
            cloud_write_values,
            pull_preview,
            pull_from_server,
            publish_check,
            publish_run,
            publish_plan,
            account_get,
            account_grant,
            account_revoke,
            codes_create,
            community_get,
            community_set,
            access_get,
            access_create,
            access_place,
            access_link,
            access_revoke,
            access_rotate,
            access_leak_check,
            moderation_queue,
            moderation_decide,
            moderation_reply,
            moderation_appeals,
            moderation_resolve,
            moderation_stats,
            moderation_templates,
            moderation_templates_set,
            feeds,
            posts,
            post_form,
            post_save,
            post_remove,
            codes_list,
            codes_revoke,
            codes_passphrase,
            reports,
            report_update,
            stats,
            keys_overview,
            key_rotate,
            delegation_add,
            delegation_remove,
            admin_keys,
            admin_key_remove,
            pairing_code,
            audit_log,
            setup_local_auth,
            setup_memo,
            setup_connect,
            setup_trust,
            setup_dns,
            setup_plan,
            setup_run,
            setup_cancel,
            server_status,
            diagnose,
            diagnose_ssh,
            publish_verify,
            open_in_client,
            demo_script,
            demo_shot,
        ])
        .on_window_event(on_window_event)
        .build(tauri::generate_context!())
        .map(|app| app.run(on_run_event));
    if let Err(e) = result {
        eprintln!("FSIP Studio: {e}");
        std::process::exit(1);
    }
}

/// macOS: closing via the red button hides the window (with the system animation)
/// instead of quitting right away – as with other Mac apps. Downloads keep
/// running; a click on the Dock icon brings the window back, Cmd+Q quits.
fn on_window_event<R: tauri::Runtime>(window: &tauri::Window<R>, event: &tauri::WindowEvent) {
    #[cfg(target_os = "macos")]
    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
        api.prevent_close();
        let _ = window.hide();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, event);
}

/// macOS: a click on the Dock icon shows the hidden main window again.
fn on_run_event<R: tauri::Runtime>(app: &tauri::AppHandle<R>, event: tauri::RunEvent) {
    #[cfg(target_os = "macos")]
    if let tauri::RunEvent::Reopen {
        has_visible_windows: false,
        ..
    } = event
    {
        if let Some(w) = tauri::Manager::get_webview_window(app, "main") {
            let _ = w.show();
            let _ = w.set_focus();
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, event);
}
