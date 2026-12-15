//! Tauri commands: a thin layer over the core service. The UI only gets
//! data (`dto`), never tokens or keys (client guide §1).

use std::sync::Arc;

use fsip_client_core::downloads::{
    DownloadSettings, DownloadSettingsView, DownloadsView, JobClass, JobRecord,
};
use fsip_client_core::dto::{
    Card, InstalledView, LibraryView, ProductView, ServerSummary, StoreView,
};
use fsip_client_core::error::UiError;
use fsip_client_core::files::OpenOutcome;
use fsip_client_core::install::{InstallOptions, SaveChoice};
use fsip_client_core::net::http::HttpTransport;
use fsip_client_core::prefs::UiPrefs;
use fsip_client_core::servers::AddServerOptions;
use fsip_client_core::sync::SyncReport;
use fsip_client_core::{ClientCore, ClientError};
use fsip_protocol::ServerId;
use serde::Serialize;
use tauri::State;

/// App state.
pub struct AppState {
    /// Core service.
    pub core: Arc<ClientCore<HttpTransport>>,
    /// The store in the foreground (live notices only run for it, decision 3).
    pub entered: Arc<std::sync::Mutex<Option<ServerId>>>,
    /// Wakes the live notices when another store is entered.
    pub entered_changed: Arc<tokio::sync::Notify>,
}

impl AppState {
    fn enter(&self, id: Option<ServerId>) {
        self.core.enter_store(id);
        if let Ok(mut g) = self.entered.lock() {
            if *g != id {
                *g = id;
                self.entered_changed.notify_waiters();
            }
        }
    }
}

type R<T> = Result<T, UiError>;

fn sid(s: &str) -> R<ServerId> {
    s.parse()
        .map_err(|_| UiError::from(ClientError::NotFound(format!("Server {s}"))))
}

fn ui<T>(r: Result<T, ClientError>) -> R<T> {
    r.map_err(UiError::from)
}

/// Settings and environment for the "Settings" page.
#[derive(Debug, Serialize)]
pub struct SettingsView {
    languages: Vec<String>,
    country: String,
    country_system: String,
    platform: String,
    install_root: String,
    data_dir: String,
    persistent_login: bool,
    policy_file: String,
    managed_servers: usize,
    allow_user_servers: bool,
    allow_http_private: bool,
    denied_steps: Vec<String>,
    version: String,
    /// Policy `ui.store_look`: the user may change the store design settings.
    store_look_user: bool,
    /// Policy `ui.store_look.video` / `custom_fonts`.
    store_look_video: bool,
    store_look_fonts: bool,
}

#[tauri::command]
pub fn settings(st: State<'_, AppState>) -> SettingsView {
    let c = st.core.config();
    let p = st.core.policy();
    SettingsView {
        languages: c.languages.clone(),
        country: st.core.country(),
        country_system: c.country.clone(),
        platform: c.host.label(),
        install_root: c.install_root.display().to_string(),
        data_dir: c.data_dir.display().to_string(),
        persistent_login: st.core.persistent_secrets(),
        policy_file: crate::setup::policy_path().display().to_string(),
        managed_servers: p.servers.managed.len(),
        allow_user_servers: p.servers.allow_user_servers,
        allow_http_private: p.network.allow_http_private,
        denied_steps: p.install.denied_steps.clone(),
        version: env!("CARGO_PKG_VERSION").into(),
        store_look_user: p.ui.store_look.user_can_change,
        store_look_video: p.ui.store_look.video,
        store_look_fonts: p.ui.store_look.custom_fonts,
    }
}

#[tauri::command]
pub fn servers(st: State<'_, AppState>) -> R<Vec<ServerSummary>> {
    ui(st.core.servers())
}

/// Add a server. `accept_new_identity`: after the prompt "A server with a different
/// server ID was registered at this address earlier", accept the new ID.
#[tauri::command]
pub async fn server_add(
    st: State<'_, AppState>,
    input: String,
    accept_new_identity: Option<bool>,
) -> R<ServerSummary> {
    let opts = AddServerOptions {
        accept_new_identity: accept_new_identity.unwrap_or(false),
        ..AddServerOptions::default()
    };
    let s = ui(st.core.add_server_with(&input, opts).await)?;
    let id = sid(&s.id)?;
    let _ = st.core.ping(&id).await;
    let _ = st.core.sync(&id).await;
    ui(st.core.servers()).map(|all| all.into_iter().find(|x| x.id == s.id).unwrap_or(s))
}

#[tauri::command]
pub async fn server_ping(st: State<'_, AppState>, id: String) -> R<ServerSummary> {
    ui(st.core.ping(&sid(&id)?).await)
}

#[tauri::command]
pub async fn server_sync(st: State<'_, AppState>, id: String) -> R<SyncReport> {
    let id = sid(&id)?;
    let r = ui(st.core.sync(&id).await)?;
    let _ = st.core.check_updates(&id).await;
    Ok(r)
}

/// Remove a server (installed content stays); `forget_identity` also deletes the
/// remembered server ID.
#[tauri::command]
pub fn server_remove(st: State<'_, AppState>, id: String, forget_identity: Option<bool>) -> R<()> {
    ui(st
        .core
        .remove_server(&sid(&id)?, forget_identity.unwrap_or(false)))
}

#[tauri::command]
pub fn server_confirm(st: State<'_, AppState>, id: String) -> R<()> {
    ui(st.core.confirm_server(&sid(&id)?))
}

#[tauri::command]
pub async fn store_view(st: State<'_, AppState>, id: String, only_mine: bool) -> R<StoreView> {
    let id = sid(&id)?;
    st.enter(Some(id));
    ui(st.core.store_view(&id, only_mine).await)
}

/// No store in the foreground anymore (library, downloads, settings): the last
/// opened one becomes "Idle", live notices end (connection model, change 2027-01-J1).
#[tauri::command]
pub fn store_leave(st: State<'_, AppState>) {
    st.enter(None);
}

/// Components of an item (install sheet, "Manage…" → Components).
#[tauri::command]
pub async fn components_view(
    st: State<'_, AppState>,
    id: String,
    item: String,
) -> R<fsip_client_core::dto::ComponentsView> {
    ui(st.core.components_view(&sid(&id)?, &item).await)
}

/// Change components ("Apply"): a job via the download manager.
#[tauri::command]
pub fn change_components(
    st: State<'_, AppState>,
    id: String,
    item: String,
    components: Vec<String>,
) -> R<JobRecord> {
    ui(st.core.enqueue_components(&sid(&id)?, &item, components))
}

#[tauri::command]
pub async fn search(
    st: State<'_, AppState>,
    id: String,
    q: String,
    only_mine: bool,
    filter: Option<String>,
    value: Option<String>,
) -> R<Vec<Card>> {
    // Tile of a category or filter value (`category`, `facet:<name>`, `kind`, `tag`).
    let term = match (filter.as_deref(), value) {
        (Some("category"), Some(v)) => Some(fsip_protocol::FilterTerm {
            category: Some(v),
            ..Default::default()
        }),
        (Some("kind"), Some(v)) => Some(fsip_protocol::FilterTerm {
            kind: Some(v),
            ..Default::default()
        }),
        (Some("tag"), Some(v)) => Some(fsip_protocol::FilterTerm {
            tag: Some(v),
            ..Default::default()
        }),
        (Some(f), Some(v)) if f.starts_with("facet:") => Some(fsip_protocol::FilterTerm {
            facet: Some([(f.trim_start_matches("facet:").to_owned(), v)].into()),
            ..Default::default()
        }),
        _ => None,
    };
    ui(st
        .core
        .search(
            &sid(&id)?,
            &q,
            term.map(fsip_protocol::OneOrMany::One),
            only_mine,
        )
        .await)
}

#[tauri::command]
pub async fn product(st: State<'_, AppState>, id: String, item: String) -> R<ProductView> {
    let id = sid(&id)?;
    st.enter(Some(id));
    ui(st.core.product(&id, &item).await)
}

/// Locally known details of an installed item (product page without a connection).
#[tauri::command]
pub fn installed_item(st: State<'_, AppState>, id: String, item: String) -> R<InstalledView> {
    ui(st.core.installed_view(&sid(&id)?, &item))
}

#[tauri::command]
pub async fn asset(st: State<'_, AppState>, id: String, hash: String) -> R<String> {
    ui(st.core.asset(&sid(&id)?, &hash).await)
}

/// Design of a store (`look@1`): level, reasons, resolved look.
#[tauri::command]
pub async fn store_look(
    st: State<'_, AppState>,
    id: String,
    tz_offset_min: i32,
) -> R<fsip_client_core::look::LookView> {
    ui(st.core.store_look(&sid(&id)?, tz_offset_min).await)
}

/// Verified, newly created file of a look.
#[tauri::command]
pub fn look_asset(
    st: State<'_, AppState>,
    id: String,
    key: String,
) -> R<fsip_client_core::look::LookAsset> {
    ui(st.core.look_asset(&sid(&id)?, &key))
}

/// "Use this store's design" and pause per store.
#[tauri::command]
pub fn set_store_look(
    st: State<'_, AppState>,
    id: String,
    design: Option<bool>,
    paused: Option<bool>,
) -> R<()> {
    ui(st.core.set_store_look_prefs(&sid(&id)?, design, paused))
}

/// Flash check for sampled frames of a video (`true` = still image only).
#[tauri::command]
pub fn look_video_flashes(st: State<'_, AppState>, samples: Vec<fsip_look::flash::Sample>) -> bool {
    st.core.look_video_flashes(&samples)
}

/// Enqueues an install as a user job; the download manager runs it.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // fields of the call from the UI, one argument each
pub fn install(
    st: State<'_, AppState>,
    id: String,
    item: String,
    name: Option<String>,
    channel: Option<String>,
    license_key: Option<String>,
    confirm_kernel_driver: Option<bool>,
    components: Option<Vec<String>>,
) -> R<JobRecord> {
    let opts = InstallOptions {
        channel,
        location: None,
        license_key,
        confirm_kernel_driver: confirm_kernel_driver.unwrap_or(false),
        components,
    };
    let name = name.unwrap_or_else(|| item.clone());
    ui(st.core.enqueue_install(&sid(&id)?, &item, &name, &opts))
}

#[tauri::command]
pub async fn library(st: State<'_, AppState>) -> R<Vec<LibraryView>> {
    ui(st.core.library().await)
}

/// Downloads page (server guide §1).
#[tauri::command]
pub fn downloads(st: State<'_, AppState>) -> DownloadsView {
    st.core.downloads()
}

/// "Update now" (user job); `launch_after`: "Update and launch".
#[tauri::command]
pub fn update(
    st: State<'_, AppState>,
    id: String,
    item: String,
    launch_after: Option<bool>,
) -> R<JobRecord> {
    ui(st.core.enqueue_update(
        &sid(&id)?,
        &item,
        JobClass::User,
        launch_after.unwrap_or(false),
        None,
    ))
}

/// Action on a job: `pause`, `resume`, `cancel`, `next`, `now`, `up`, `down`.
#[tauri::command]
pub fn download_action(st: State<'_, AppState>, job: u64, action: String) -> R<()> {
    let c = &st.core;
    ui(match action.as_str() {
        "pause" => c.download_pause(job),
        "resume" => c.download_resume(job),
        "cancel" => c.download_cancel(job),
        "next" => c.download_next(job),
        "now" => c.download_now(job),
        "up" => c.download_move(job, -1),
        "down" => c.download_move(job, 1),
        other => Err(ClientError::Unsupported(format!("action {other}"))),
    })
}

/// Moves a job (dragging in the queue).
#[tauri::command]
pub fn download_move(st: State<'_, AppState>, job: u64, delta: i32) -> R<()> {
    ui(st.core.download_move(job, delta))
}

/// "Pause all" / "Resume all".
#[tauri::command]
pub fn downloads_pause_all(st: State<'_, AppState>, pause: bool) -> R<()> {
    ui(st.core.downloads_pause_all(pause))
}

/// "Clear list".
#[tauri::command]
pub fn downloads_clear(st: State<'_, AppState>) -> R<()> {
    ui(st.core.downloads_clear_finished())
}

/// Settings → Downloads.
#[tauri::command]
pub fn download_settings(st: State<'_, AppState>) -> DownloadSettingsView {
    st.core.download_settings()
}

/// Save Settings → Downloads.
#[tauri::command]
pub fn set_download_settings(
    st: State<'_, AppState>,
    settings: DownloadSettings,
) -> R<DownloadSettingsView> {
    ui(st.core.set_download_settings(settings))
}

/// Background updates of a server on/off.
#[tauri::command]
pub fn set_background_updates(st: State<'_, AppState>, id: String, on: bool) -> R<()> {
    ui(st.core.set_background_updates(&sid(&id)?, on))
}

/// "Check now": sync, detect updates and enqueue automatic updates.
#[tauri::command]
pub async fn check_now(st: State<'_, AppState>, id: String) -> R<usize> {
    let id = sid(&id)?;
    ui(st.core.sync(&id).await)?;
    let _ = st.core.check_updates(&id).await;
    Ok(st.core.run_auto_updates(&id).await)
}

/// The one-time notice for `on_revoke: "remove"` has been shown.
#[tauri::command]
pub fn revoke_notice_shown(st: State<'_, AppState>, id: String, item: String) -> R<()> {
    ui(st.core.revoke_notice_shown(&sid(&id)?, &item))
}

#[tauri::command]
pub async fn rollback(st: State<'_, AppState>, id: String, item: String) -> R<LibraryView> {
    ui(st.core.rollback(&sid(&id)?, &item).await)
}

#[tauri::command]
pub async fn repair(st: State<'_, AppState>, id: String, item: String) -> R<usize> {
    ui(st.core.repair(&sid(&id)?, &item).await)
}

#[tauri::command]
pub async fn uninstall(
    st: State<'_, AppState>,
    id: String,
    item: String,
    saves: SaveChoice,
) -> R<Vec<String>> {
    ui(st.core.uninstall(&sid(&id)?, &item, saves).await)
}

/// "Update channel": channels of an installed item.
#[tauri::command]
pub async fn channels(
    st: State<'_, AppState>,
    id: String,
    item: String,
) -> R<fsip_client_core::library::ChannelsView> {
    ui(st.core.channels(&sid(&id)?, &item).await)
}

/// Choose a channel; `reinstall` means: only older versions in the channel (no downgrade).
#[tauri::command]
pub async fn set_channel(
    st: State<'_, AppState>,
    id: String,
    item: String,
    channel: String,
) -> R<fsip_client_core::library::ChannelSwitch> {
    ui(st.core.set_channel(&sid(&id)?, &item, &channel).await)
}

/// Install the newest version of the chosen channel, even if it is older.
#[tauri::command]
pub fn reinstall_channel(
    st: State<'_, AppState>,
    id: String,
    item: String,
) -> R<fsip_client_core::downloads::JobRecord> {
    ui(st.core.reinstall_in_channel(&sid(&id)?, &item))
}

#[tauri::command]
pub fn set_auto_update(st: State<'_, AppState>, id: String, item: String, on: bool) -> R<()> {
    ui(st.core.set_auto_update(&sid(&id)?, &item, on))
}

/// Launch. `start_outdated`: "Launch without update" after the warning (not if the
/// policy hides it).
#[tauri::command]
pub async fn launch(
    st: State<'_, AppState>,
    id: String,
    item: String,
    confirm: bool,
    start_outdated: Option<bool>,
    launch_id: Option<String>,
) -> R<()> {
    ui(st
        .core
        .launch(
            &sid(&id)?,
            &item,
            launch_id.as_deref(),
            confirm,
            start_outdated.unwrap_or(false),
        )
        .await)
}

#[tauri::command]
pub async fn login(st: State<'_, AppState>, id: String, create_account: bool) -> R<ServerSummary> {
    ui(st.core.login(&sid(&id)?, create_account).await)
}

#[tauri::command]
pub async fn logout(st: State<'_, AppState>, id: String) -> R<()> {
    ui(st.core.logout(&sid(&id)?).await)
}

/// Opens only https addresses in the system browser (account page, external purchase).
#[tauri::command]
pub fn open_external(url: String) -> R<()> {
    use fsip_auth::browser::BrowserOpener as _;
    if !url.starts_with("https://") {
        return Err(UiError::from(ClientError::Unsupported(
            "https addresses only".into(),
        )));
    }
    fsip_auth::browser::SystemBrowser
        .open(&url)
        .map_err(|e| UiError::from(ClientError::from(e)))
}

/// Opens a file of an installed item with the system's default app
/// (only in its own install folder, no programs, block list spec §7). Without `path`
/// the main entry or the selection.
#[tauri::command]
pub fn open_content(
    st: State<'_, AppState>,
    id: String,
    item: String,
    path: Option<String>,
) -> R<OpenOutcome> {
    ui(st.core.open_content(&sid(&id)?, &item, path.as_deref()))
}

/// Files of an installed item that can be opened.
#[tauri::command]
pub fn content_files(st: State<'_, AppState>, id: String, item: String) -> R<Vec<String>> {
    ui(st.core.content_files(&sid(&id)?, &item))
}

/// Shows an item's install folder in the file manager.
#[tauri::command]
pub fn reveal_install_dir(st: State<'_, AppState>, id: String, item: String) -> R<String> {
    ui(st.core.reveal_install_dir(&sid(&id)?, &item))
}

/// Set a server's custom color (`#rrggbb`) or reset it with `null`.
#[tauri::command]
pub fn server_set_color(st: State<'_, AppState>, id: String, color: Option<String>) -> R<()> {
    ui(st.core.set_server_color(&sid(&id)?, color.as_deref()))
}

/// UI settings.
#[tauri::command]
pub fn ui_prefs(st: State<'_, AppState>) -> R<UiPrefs> {
    ui(st.core.ui_prefs())
}

/// Saves the UI settings.
#[tauri::command]
pub fn set_ui_prefs(st: State<'_, AppState>, prefs: UiPrefs) -> R<()> {
    ui(st.core.set_ui_prefs(&prefs))
}

/// Address from `--add-server <address>` (e.g. from FSIP Studio after "Set up a
/// server"). The client adds nothing by itself: the "Servers" page shows the
/// address prefilled; it is only added on click – with the usual
/// server ID check.
#[derive(Debug, Default)]
pub struct PendingAdd(pub std::sync::Mutex<Option<String>>);

/// Reads `--add-server <address>` from the program arguments (only `https://`).
pub fn add_server_arg(args: impl IntoIterator<Item = String>) -> Option<String> {
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let v = if a == "--add-server" {
            it.next()
        } else {
            a.strip_prefix("--add-server=").map(str::to_owned)
        };
        if let Some(v) = v {
            let v = v.trim().to_owned();
            let ok = v.starts_with("https://")
                && v.len() < 2048
                && !v.chars().any(|c| c.is_whitespace() || c.is_control());
            return ok.then_some(v);
        }
    }
    None
}

/// Fetch once: the address from `--add-server`.
#[tauri::command]
pub fn pending_add_server(state: tauri::State<'_, PendingAdd>) -> Option<String> {
    state.0.lock().ok().and_then(|mut g| g.take())
}

#[cfg(test)]
mod add_server_tests {
    use super::add_server_arg;

    #[test]
    fn parse_argument() {
        let a = |v: &[&str]| add_server_arg(v.iter().map(|s| (*s).to_owned()));
        assert_eq!(
            a(&["fsip-client", "--add-server", "https://store.example.de"]).as_deref(),
            Some("https://store.example.de")
        );
        assert_eq!(
            a(&["x", "--add-server=https://a.example"]).as_deref(),
            Some("https://a.example")
        );
        assert_eq!(a(&["x", "--add-server", "http://a.example"]), None);
        assert_eq!(a(&["x"]), None);
    }
}

// ── Country profiles, purchase, withdrawal, cancellation (change 2027-01-I) ────────────────

/// "Provider and legal" page of a store.
#[tauri::command]
pub fn store_legal(st: State<'_, AppState>, id: String) -> R<fsip_client_core::legal::LegalView> {
    ui(st.core.store_legal(&sid(&id)?))
}

/// Create an order and show the summary.
#[tauri::command]
pub async fn start_order(
    st: State<'_, AppState>,
    id: String,
    offer: String,
) -> R<fsip_client_core::commerce::CheckoutView> {
    ui(st.core.start_order(&sid(&id)?, &offer).await)
}

/// Place a binding order; the core opens a payment page in the system browser (never
/// embedded, spec §8.7).
#[tauri::command]
pub async fn confirm_order(
    st: State<'_, AppState>,
    id: String,
    order: String,
    payment_option: String,
    consents: Vec<String>,
) -> R<fsip_client_core::commerce::ConfirmView> {
    use fsip_auth::browser::BrowserOpener as _;
    let r = ui(st
        .core
        .confirm_order(&sid(&id)?, &order, &payment_option, consents, None)
        .await)?;
    if let Some(url) = r.url.as_deref().filter(|_| r.action == "hosted_url") {
        fsip_auth::browser::SystemBrowser
            .open(url)
            .map_err(|e| UiError::from(ClientError::from(e)))?;
    }
    Ok(r)
}

/// Orders with a withdrawal button.
#[tauri::command]
pub async fn orders(
    st: State<'_, AppState>,
    id: String,
) -> R<Vec<fsip_client_core::commerce::OrderView>> {
    ui(st.core.orders(&sid(&id)?).await)
}

/// Withdrawal (second step).
#[tauri::command]
pub async fn withdraw(
    st: State<'_, AppState>,
    id: String,
    order: String,
) -> R<fsip_client_core::commerce::StoredReceipt> {
    ui(st.core.withdraw(&sid(&id)?, &order).await)
}

/// Subscriptions with a cancellation button.
#[tauri::command]
pub async fn subscriptions(
    st: State<'_, AppState>,
    id: String,
) -> R<Vec<fsip_client_core::commerce::SubscriptionView>> {
    ui(st.core.subscriptions(&sid(&id)?).await)
}

/// Cancel a subscription (after the confirmation page).
#[tauri::command]
pub async fn cancel_subscription(
    st: State<'_, AppState>,
    id: String,
    subscription: String,
) -> R<fsip_client_core::commerce::StoredReceipt> {
    ui(st.core.cancel_subscription(&sid(&id)?, &subscription).await)
}

/// Save receipts as a JSON file in the downloads folder; returns the path.
#[tauri::command]
pub fn export_receipts(app: tauri::AppHandle, st: State<'_, AppState>) -> R<String> {
    use tauri::Manager as _;
    let text = ui(st.core.export_receipts())?;
    let dir = app
        .path()
        .download_dir()
        .map_err(|e| UiError::from(ClientError::Io(e.to_string())))?;
    let stamp = fsip_protocol::UtcTime::now_system()
        .to_string()
        .replace([':', '.'], "-");
    let path = dir.join(format!("fsip-receipts-{stamp}.json"));
    let tmp = path.with_extension("json.part");
    std::fs::write(&tmp, text.as_bytes())
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| UiError::from(ClientError::Io(e.to_string())))?;
    Ok(path.display().to_string())
}

// ---------------------------------------------------------------- Links and codes (2027-01-J)

/// Accepts an FSIP link (pasted into the "Code or link" field or from the system).
/// No network; the plan appears in the link dialog.
#[tauri::command]
pub fn link_push(
    st: State<'_, AppState>,
    uri: String,
) -> R<Option<fsip_client_core::links::LinkPlan>> {
    ui(st.core.link_push(&uri))
}

/// The open link plan (or none).
#[tauri::command]
pub fn link_current(st: State<'_, AppState>) -> R<Option<fsip_client_core::links::LinkPlan>> {
    ui(st.core.link_current())
}

/// Close a plan; returns the next waiting one.
#[tauri::command]
pub fn link_close(
    st: State<'_, AppState>,
    plan: String,
) -> R<Option<fsip_client_core::links::LinkPlan>> {
    ui(st.core.link_close(&plan))
}

/// After "Continue": verify and show the store, store nothing.
#[tauri::command]
pub async fn link_preview(
    st: State<'_, AppState>,
    plan: String,
) -> R<fsip_client_core::dto::ServerSummary> {
    ui(st.core.link_preview(&plan).await)
}

/// "Add store" from a link.
#[tauri::command]
pub async fn link_add(
    st: State<'_, AppState>,
    plan: String,
) -> R<fsip_client_core::dto::ServerSummary> {
    ui(st.core.link_add(&plan).await)
}

/// Redeem a code (account only).
#[tauri::command]
pub async fn redeem(
    st: State<'_, AppState>,
    id: String,
    code: String,
    passphrase: Option<String>,
) -> R<fsip_client_core::links::RedeemResult> {
    ui(st
        .core
        .redeem(&sid(&id)?, &code, passphrase.as_deref())
        .await)
}

// ------------------------------------------- Access areas, devices, feedback (6.5–6.8)

/// Unlock an access area from the open link (static tier).
#[tauri::command]
pub async fn link_unlock_space(
    st: State<'_, AppState>,
    plan: String,
    passphrase: Option<String>,
) -> R<fsip_client_core::hidden::UnlockOutcome> {
    ui(st
        .core
        .link_unlock_space(&plan, passphrase.as_deref())
        .await)
}

/// Redeem a code "only on this device" (`device@1`).
#[tauri::command]
pub async fn device_redeem(
    st: State<'_, AppState>,
    id: String,
    code: String,
    passphrase: Option<String>,
) -> R<Vec<String>> {
    ui(st
        .core
        .device_redeem(&sid(&id)?, &code, passphrase.as_deref())
        .await)
}

/// Device rights of a store.
#[tauri::command]
pub fn device_view(st: State<'_, AppState>, id: String) -> R<fsip_client_core::hidden::DeviceView> {
    ui(st.core.device_view(&sid(&id)?))
}

/// Transfer this device's rights to the signed-in account.
#[tauri::command]
pub async fn device_transfer(st: State<'_, AppState>, id: String) -> R<usize> {
    ui(st.core.device_transfer(&sid(&id)?).await)
}

/// "Delete device access".
#[tauri::command]
pub async fn device_delete(st: State<'_, AppState>, id: String) -> R<()> {
    ui(st.core.device_delete(&sid(&id)?).await)
}

/// The store's settings for texts (`feedback@1` level 2).
#[tauri::command]
pub fn community_config(
    st: State<'_, AppState>,
    id: String,
) -> R<fsip_client_core::community::CommunityConfig> {
    ui(st.core.community_config(&sid(&id)?))
}

/// Reviews, comments or replies (read anonymously).
#[tauri::command]
pub async fn feedback_entries(
    st: State<'_, AppState>,
    id: String,
    target: String,
    sort: Option<String>,
    cursor: Option<String>,
) -> R<fsip_client_core::community::EntryListView> {
    ui(st
        .core
        .feedback_entries(&sid(&id)?, &target, sort.as_deref(), cursor.as_deref())
        .await)
}

/// Own profile (public name).
#[tauri::command]
pub async fn feedback_profile(
    st: State<'_, AppState>,
    id: String,
) -> R<fsip_protocol::feedback::FeedbackProfile> {
    ui(st.core.feedback_profile(&sid(&id)?).await)
}

/// Review with text.
#[tauri::command]
pub async fn feedback_review(
    st: State<'_, AppState>,
    id: String,
    item: String,
    value: i64,
    title: String,
    text: String,
) -> R<Option<String>> {
    ui(st
        .core
        .feedback_review(&sid(&id)?, &item, value, &title, &text)
        .await)
}

/// Comment under a post.
#[tauri::command]
pub async fn feedback_comment(
    st: State<'_, AppState>,
    id: String,
    feed: String,
    post: String,
    text: String,
) -> R<fsip_client_core::community::EntryView> {
    ui(st
        .core
        .feedback_comment(&sid(&id)?, &feed, &post, &text)
        .await)
}

/// Reply (only `replies: all`).
#[tauri::command]
pub async fn feedback_reply(
    st: State<'_, AppState>,
    id: String,
    entry: String,
    text: String,
) -> R<fsip_client_core::community::EntryView> {
    ui(st.core.feedback_reply(&sid(&id)?, &entry, &text).await)
}

/// "Helpful".
#[tauri::command]
pub async fn feedback_helpful(
    st: State<'_, AppState>,
    id: String,
    entry: String,
    on: bool,
) -> R<u64> {
    ui(st.core.feedback_helpful(&sid(&id)?, &entry, on).await)
}

/// Report.
#[tauri::command]
pub async fn feedback_report(
    st: State<'_, AppState>,
    id: String,
    target: String,
    reason: String,
    explanation: String,
    name: Option<String>,
    email: Option<String>,
) -> R<String> {
    ui(st
        .core
        .feedback_report(
            &sid(&id)?,
            &target,
            &reason,
            &explanation,
            name.as_deref(),
            email.as_deref(),
        )
        .await)
}

/// Decisions about the user.
#[tauri::command]
pub async fn feedback_decisions(
    st: State<'_, AppState>,
    id: String,
) -> R<Vec<fsip_protocol::feedback::Decision>> {
    ui(st.core.feedback_decisions(&sid(&id)?).await)
}

/// Appeal.
#[tauri::command]
pub async fn feedback_appeal(
    st: State<'_, AppState>,
    id: String,
    decision: String,
    text: String,
) -> R<()> {
    ui(st.core.feedback_appeal(&sid(&id)?, &decision, &text).await)
}

/// Hide an author ("Hide this user").
#[tauri::command]
pub fn feedback_mute(st: State<'_, AppState>, id: String, author: String, on: bool) -> R<()> {
    ui(st.core.feedback_mute(&sid(&id)?, &author, on))
}

/// Fetch personal notices (after a user action).
#[tauri::command]
pub async fn notices_fetch(st: State<'_, AppState>, id: String) -> R<usize> {
    ui(st.core.notices_fetch(&sid(&id)?).await)
}

/// FSIP links from the command line (first start or handed to the running
/// instance): only arguments starting with `fsip:`, each as one value, never via a
/// shell; at most four.
pub fn link_args(args: impl IntoIterator<Item = String>) -> Vec<String> {
    args.into_iter()
        .filter(|a| {
            a.len() <= fsip_protocol::link::MAX_LINK_LEN * 4
                && a.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("fsip:"))
        })
        .take(4)
        .collect()
}

#[cfg(test)]
mod link_arg_tests {
    #[test]
    fn only_fsip_links_as_one_value() {
        let args = [
            "fsip-client",
            "--flag",
            "FSIP://store.example/unlock#c1.AB",
            "fsip://a.example/; rm -rf ~",
            "https://evil.example",
            "fsip://b.example/",
            "fsip://c.example/",
            "fsip://d.example/",
            "fsip://e.example/",
        ]
        .map(str::to_owned);
        let v = super::link_args(args);
        assert_eq!(v.len(), 4, "at most four");
        assert_eq!(v[0], "FSIP://store.example/unlock#c1.AB");
        // The core rejects the second one (whitespace); here nothing is split.
        assert_eq!(v[1], "fsip://a.example/; rm -rf ~");
    }
}

// ------------------------------------------------- News, bell, ratings (2027-01-J)

/// All posts of a feed (`item`: only those for this item).
#[tauri::command]
pub async fn news_feed(
    st: State<'_, AppState>,
    id: String,
    feed: String,
    item: Option<String>,
) -> R<fsip_client_core::news::NewsSection> {
    ui(st.core.news_feed(&sid(&id)?, &feed, item.as_deref()).await)
}

/// A post.
#[tauri::command]
pub async fn post(
    st: State<'_, AppState>,
    id: String,
    feed: String,
    post: String,
) -> R<fsip_client_core::news::PostView> {
    ui(st.core.post(&sid(&id)?, &feed, &post).await)
}

/// Bell list.
#[tauri::command]
pub fn notices(st: State<'_, AppState>) -> R<fsip_client_core::notify::NoticesView> {
    ui(st.core.notices())
}

/// Mark as read (`id` missing: all).
#[tauri::command]
pub fn notices_read(
    st: State<'_, AppState>,
    id: Option<i64>,
) -> R<fsip_client_core::notify::NoticesView> {
    ui(st.core.notices_read(id))
}

/// Notification settings.
#[tauri::command]
pub fn notify_settings(st: State<'_, AppState>) -> R<fsip_client_core::notify::NotifySettings> {
    ui(st.core.notify_settings())
}

/// Save settings.
#[tauri::command]
pub fn set_notify_settings(
    st: State<'_, AppState>,
    settings: fsip_client_core::notify::NotifySettings,
) -> R<fsip_client_core::notify::NotifySettings> {
    ui(st.core.set_notify_settings(settings))
}

/// News setting of a store.
#[tauri::command]
pub fn store_notify(
    st: State<'_, AppState>,
    id: String,
) -> R<fsip_client_core::notify::StoreNotify> {
    ui(st.core.store_notify(&sid(&id)?))
}

/// Set the news setting of a store.
#[tauri::command]
pub fn set_store_notify(
    st: State<'_, AppState>,
    id: String,
    settings: fsip_client_core::notify::StoreNotify,
) -> R<fsip_client_core::notify::StoreNotify> {
    ui(st.core.set_store_notify(&sid(&id)?, settings))
}

/// Load ratings after a click (unconfirmed server ID).
#[tauri::command]
pub async fn feedback_load(
    st: State<'_, AppState>,
    id: String,
    item: String,
) -> R<Option<fsip_client_core::feedback::RatingView>> {
    ui(st.core.feedback_load(&sid(&id)?, &item).await)
}

/// Set or delete the own rating.
#[tauri::command]
pub async fn feedback_rate(
    st: State<'_, AppState>,
    id: String,
    item: String,
    value: Option<i64>,
) -> R<Option<fsip_client_core::feedback::RatingView>> {
    ui(st.core.feedback_rate(&sid(&id)?, &item, value).await)
}

/// Show a system notification: the UI builds the text from the type; here only
/// length and characters are limited. The sender is always the client.
#[tauri::command]
pub fn system_notify(
    app: tauri::AppHandle,
    st: State<'_, AppState>,
    title: String,
    body: String,
) -> R<()> {
    use tauri_plugin_notification::NotificationExt;
    if !st.core.notify_settings().map(|s| s.os).unwrap_or(false) {
        return Ok(());
    }
    let clean = |s: &str, max: usize| -> String {
        fsip_client_core::notify::clean_title(s)
            .chars()
            .take(max)
            .collect()
    };
    let _ = app
        .notification()
        .builder()
        .title(clean(&title, 80))
        .body(clean(&body, 160))
        .show();
    Ok(())
}
