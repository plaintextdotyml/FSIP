//! Tauri app of the FSIP reference client.
#![forbid(unsafe_code)]

pub mod commands;
pub mod setup;

use std::sync::Arc;
use std::time::Duration;

use commands::AppState;
use tauri::{Emitter, Manager};

/// Starts the app.
pub fn run() {
    let result = tauri::Builder::default()
        // First: a second instance hands its links to the running one and exits.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            for uri in commands::link_args(argv) {
                deliver_link(app, &uri);
            }
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let data = app.path().app_data_dir()?;
            let install_root = app.path().app_local_data_dir()?.join("apps");
            let core = setup::build_core(data, install_root).map_err(std::io::Error::other)?;
            let core = Arc::new(core);
            let state = AppState {
                core: core.clone(),
                entered: Arc::default(),
                entered_changed: Arc::default(),
            };
            let entered = (state.entered.clone(), state.entered_changed.clone());
            app.manage(state);
            app.manage(commands::PendingAdd(std::sync::Mutex::new(
                commands::add_server_arg(std::env::args()),
            )));
            spawn_background(app.handle().clone(), core, entered);
            // Links from the system (macOS: Apple event; Windows/Linux: arguments).
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let handle = app.handle().clone();
                app.deep_link().on_open_url(move |event| {
                    for url in event.urls().iter().take(4) {
                        deliver_link(&handle, url.as_str());
                    }
                });
            }
            for uri in commands::link_args(std::env::args().skip(1)) {
                deliver_link(app.handle(), &uri);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::settings,
            commands::servers,
            commands::server_add,
            commands::pending_add_server,
            commands::server_ping,
            commands::server_sync,
            commands::server_remove,
            commands::server_confirm,
            commands::store_view,
            commands::store_leave,
            commands::components_view,
            commands::change_components,
            commands::search,
            commands::product,
            commands::installed_item,
            commands::asset,
            commands::store_look,
            commands::look_asset,
            commands::set_store_look,
            commands::look_video_flashes,
            commands::install,
            commands::library,
            commands::downloads,
            commands::download_action,
            commands::download_move,
            commands::downloads_pause_all,
            commands::downloads_clear,
            commands::download_settings,
            commands::set_download_settings,
            commands::set_background_updates,
            commands::check_now,
            commands::revoke_notice_shown,
            commands::update,
            commands::rollback,
            commands::repair,
            commands::uninstall,
            commands::set_auto_update,
            commands::channels,
            commands::set_channel,
            commands::reinstall_channel,
            commands::launch,
            commands::login,
            commands::logout,
            commands::open_external,
            commands::open_content,
            commands::content_files,
            commands::reveal_install_dir,
            commands::server_set_color,
            commands::ui_prefs,
            commands::set_ui_prefs,
            commands::store_legal,
            commands::start_order,
            commands::confirm_order,
            commands::orders,
            commands::withdraw,
            commands::subscriptions,
            commands::cancel_subscription,
            commands::export_receipts,
            commands::link_push,
            commands::link_current,
            commands::link_close,
            commands::link_preview,
            commands::link_add,
            commands::redeem,
            commands::link_unlock_space,
            commands::device_redeem,
            commands::device_view,
            commands::device_transfer,
            commands::device_delete,
            commands::community_config,
            commands::feedback_entries,
            commands::feedback_profile,
            commands::feedback_review,
            commands::feedback_comment,
            commands::feedback_reply,
            commands::feedback_helpful,
            commands::feedback_report,
            commands::feedback_decisions,
            commands::feedback_appeal,
            commands::feedback_mute,
            commands::notices_fetch,
            commands::news_feed,
            commands::post,
            commands::notices,
            commands::notices_read,
            commands::notify_settings,
            commands::set_notify_settings,
            commands::store_notify,
            commands::set_store_notify,
            commands::feedback_load,
            commands::feedback_rate,
            commands::system_notify,
        ])
        .on_window_event(on_window_event)
        .build(tauri::generate_context!())
        .map(|app| app.run(on_run_event));
    if let Err(e) = result {
        eprintln!("FSIP-Client: {e}");
        std::process::exit(1);
    }
}

type Core = Arc<fsip_client_core::ClientCore<fsip_client_core::net::http::HttpTransport>>;

/// A link from the system: the core checks it without network and puts it into the
/// queue; the UI shows the dialog (`core:link`). A rejected link
/// appears as a notice (`core:link-refused`, only the reason, never the link).
fn deliver_link(app: &tauri::AppHandle, uri: &str) {
    let Some(st) = app.try_state::<AppState>() else {
        return;
    };
    match st.core.link_push(uri) {
        Ok(Some(_)) => {
            let _ = app.emit("core:link", ());
        }
        Ok(None) => {}
        Err(e) => {
            let _ = app.emit(
                "core:link-refused",
                fsip_client_core::error::UiError::from(e),
            );
        }
    }
}
type Entered = (
    Arc<std::sync::Mutex<Option<fsip_protocol::ServerId>>>,
    Arc<tokio::sync::Notify>,
);

/// Background (decisions 2 and 3): managed servers, download workers (up to 3),
/// background polling per server (also for newly added ones), live notices only for
/// the entered store, process exit, removal by policy.
fn spawn_background(app: tauri::AppHandle, core: Core, entered: Entered) {
    // New bell entries to the UI (it builds the text).
    let (mut notices, app_n) = (core.subscribe_notices(), app.clone());
    tauri::async_runtime::spawn(async move {
        loop {
            match notices.recv().await {
                Ok(n) => {
                    let _ = app_n.emit("core:notice", &n);
                }
                // Read too slowly: entries are in the bell, the UI
                // reloads the list the next time it opens.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    let _ = app_n.emit("core:notice-lagged", ());
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let c = core.clone();
    tauri::async_runtime::spawn(async move {
        for (origin, r) in c.add_managed_servers().await {
            if let Err(e) = r {
                eprintln!("managed server {origin}: {e}");
            }
        }
        let _ = c.recover_jobs();
    });
    // Download workers: the manager itself limits to 1–3 active jobs.
    for _ in 0..3 {
        let c = core.clone();
        tauri::async_runtime::spawn(async move { c.download_worker().await });
    }
    // Background polling: once shortly after start, then per server by schedule.
    let (c, ent, app_bg) = (core.clone(), entered.0.clone(), app.clone());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        let mut first = true;
        loop {
            let current = ent.lock().ok().and_then(|g| *g);
            for ev in c.background_tick(current.as_ref(), first).await {
                let _ = app_bg.emit("core:background", &ev);
            }
            first = false;
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
    // Live notices or polling only for the store in the foreground.
    let (c, ent, changed) = (core.clone(), entered.0, entered.1);
    tauri::async_runtime::spawn(async move {
        loop {
            let current = ent.lock().ok().and_then(|g| *g);
            match current {
                Some(id) => {
                    let (c2, tx2) = (c.clone(), tx.clone());
                    let watch = tauri::async_runtime::spawn(async move {
                        c2.watch(id, tx2, false).await;
                    });
                    changed.notified().await;
                    watch.abort();
                }
                None => changed.notified().await,
            }
        }
    });
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let _ = app2.emit("core:live", &ev);
        }
    });
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            for ev in core.poll_processes().await {
                let _ = app.emit("core:process", &ev);
            }
            let _ = core.apply_removals().await;
            let _ = app.emit("core:downloads", core.downloads());
        }
    });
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
