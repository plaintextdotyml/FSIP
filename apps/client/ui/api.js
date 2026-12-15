// Typed commands of the Rust core. The UI only receives data.
import { invoke } from "./shared/tauri.js";
export const api = {
  settings: () => invoke("settings"),
  servers: () => invoke("servers"),
  serverAdd: (input, acceptNewIdentity = false) => invoke("server_add", { input, acceptNewIdentity }),
  pendingAddServer: () => invoke("pending_add_server"),
  serverPing: (id) => invoke("server_ping", { id }),
  serverSync: (id) => invoke("server_sync", { id }),
  serverRemove: (id, forgetIdentity = false) => invoke("server_remove", { id, forgetIdentity }),
  serverConfirm: (id) => invoke("server_confirm", { id }),
  storeView: (id, onlyMine) => invoke("store_view", { id, onlyMine }),
  storeLeave: () => invoke("store_leave"),
  componentsView: (id, item) => invoke("components_view", { id, item }),
  changeComponents: (id, item, components) => invoke("change_components", { id, item, components }),
  search: (id, q, onlyMine, filter = null, value = null) => invoke("search", { id, q, onlyMine, filter, value }),
  product: (id, item) => invoke("product", { id, item }),
  installedItem: (id, item) => invoke("installed_item", { id, item }),
  asset: (id, hash) => invoke("asset", { id, hash }),
  storeLook: (id, tzOffsetMin) => invoke("store_look", { id, tzOffsetMin }),
  lookAsset: (id, key) => invoke("look_asset", { id, key }),
  setStoreLook: (id, design, paused) => invoke("set_store_look", { id, design, paused }),
  lookVideoFlashes: (samples) => invoke("look_video_flashes", { samples }),
  install: (id, item, name, licenseKey, confirmKernelDriver = false, components = null) => invoke("install", { id, item, name, channel: null, licenseKey, confirmKernelDriver, components }),
  library: () => invoke("library"),
  linkPush: (uri) => invoke("link_push", { uri }),
  linkCurrent: () => invoke("link_current"),
  linkClose: (plan) => invoke("link_close", { plan }),
  linkPreview: (plan) => invoke("link_preview", { plan }),
  linkAdd: (plan) => invoke("link_add", { plan }),
  redeem: (id, code, passphrase) => invoke("redeem", { id, code, passphrase }),
  linkUnlockSpace: (plan, passphrase) => invoke("link_unlock_space", { plan, passphrase: passphrase || null }),
  deviceRedeem: (id, code, passphrase) => invoke("device_redeem", { id, code, passphrase: passphrase || null }),
  deviceView: (id) => invoke("device_view", { id }),
  deviceTransfer: (id) => invoke("device_transfer", { id }),
  deviceDelete: (id) => invoke("device_delete", { id }),
  communityConfig: (id) => invoke("community_config", { id }),
  feedbackEntries: (id, target, sort = null, cursor = null) => invoke("feedback_entries", { id, target, sort, cursor }),
  feedbackProfile: (id) => invoke("feedback_profile", { id }),
  feedbackReview: (id, item, value, title, text) => invoke("feedback_review", { id, item, value, title, text }),
  feedbackComment: (id, feed, post, text) => invoke("feedback_comment", { id, feed, post, text }),
  feedbackReply: (id, entry, text) => invoke("feedback_reply", { id, entry, text }),
  feedbackHelpful: (id, entry, on) => invoke("feedback_helpful", { id, entry, on }),
  feedbackReport: (id, target, reason, explanation, name = null, email = null) => invoke("feedback_report", { id, target, reason, explanation, name, email }),
  feedbackDecisions: (id) => invoke("feedback_decisions", { id }),
  feedbackAppeal: (id, decision, text) => invoke("feedback_appeal", { id, decision, text }),
  feedbackMute: (id, author, on) => invoke("feedback_mute", { id, author, on }),
  noticesFetch: (id) => invoke("notices_fetch", { id }),
  newsFeed: (id, feed, item) => invoke("news_feed", { id, feed, item }),
  post: (id, feed, post) => invoke("post", { id, feed, post }),
  notices: () => invoke("notices"),
  noticesRead: (id) => invoke("notices_read", { id }),
  notifySettings: () => invoke("notify_settings"),
  setNotifySettings: (settings) => invoke("set_notify_settings", { settings }),
  storeNotify: (id) => invoke("store_notify", { id }),
  setStoreNotify: (id, settings) => invoke("set_store_notify", { id, settings }),
  feedbackLoad: (id, item) => invoke("feedback_load", { id, item }),
  feedbackRate: (id, item, value) => invoke("feedback_rate", { id, item, value }),
  systemNotify: (title, body) => invoke("system_notify", { title, body }),
  downloads: () => invoke("downloads"),
  downloadAction: (job, action) => invoke("download_action", { job, action }),
  downloadMove: (job, delta) => invoke("download_move", { job, delta }),
  downloadsPauseAll: (pause) => invoke("downloads_pause_all", { pause }),
  downloadsClear: () => invoke("downloads_clear"),
  downloadSettings: () => invoke("download_settings"),
  setDownloadSettings: (settings) => invoke("set_download_settings", { settings }),
  setBackgroundUpdates: (id, on) => invoke("set_background_updates", { id, on }),
  checkNow: (id) => invoke("check_now", { id }),
  revokeNoticeShown: (id, item) => invoke("revoke_notice_shown", { id, item }),
  update: (id, item, launchAfter = false) => invoke("update", { id, item, launchAfter }),
  rollback: (id, item) => invoke("rollback", { id, item }),
  repair: (id, item) => invoke("repair", { id, item }),
  uninstall: (id, item, saves) => invoke("uninstall", { id, item, saves }),
  setAutoUpdate: (id, item, on) => invoke("set_auto_update", { id, item, on }),
  channels: (id, item) => invoke("channels", { id, item }),
  setChannel: (id, item, channel) => invoke("set_channel", { id, item, channel }),
  reinstallChannel: (id, item) => invoke("reinstall_channel", { id, item }),
  launch: (id, item, confirm, startOutdated = false, launchId = null) => invoke("launch", { id, item, confirm, startOutdated, launchId }),
  login: (id, createAccount) => invoke("login", { id, createAccount }),
  logout: (id) => invoke("logout", { id }),
  openExternal: (url) => invoke("open_external", { url }),
  openContent: (id, item, path = null) => invoke("open_content", { id, item, path }),
  contentFiles: (id, item) => invoke("content_files", { id, item }),
  revealInstallDir: (id, item) => invoke("reveal_install_dir", { id, item }),
  serverSetColor: (id, color) => invoke("server_set_color", { id, color }),
  storeLegal: (id) => invoke("store_legal", { id }),
  startOrder: (id, offer) => invoke("start_order", { id, offer }),
  confirmOrder: (id, order, paymentOption, consents) => invoke("confirm_order", { id, order, paymentOption, consents }),
  orders: (id) => invoke("orders", { id }),
  withdraw: (id, order) => invoke("withdraw", { id, order }),
  subscriptions: (id) => invoke("subscriptions", { id }),
  cancelSubscription: (id, subscription) => invoke("cancel_subscription", { id, subscription }),
  exportReceipts: () => invoke("export_receipts"),
  uiPrefs: () => invoke("ui_prefs"),
  setUiPrefs: (prefs) => invoke("set_ui_prefs", { prefs }),
};
/** Code of a core error (`UiError.code`), or "" for other errors. */
export function errorCode(e) {
  if (e && typeof e === "object" && "code" in e)
    return String(e.code);
  return "";
}

/** Values for the translated text of a core error (`UiError.params`). */
export function errorParams(e) {
  if (e && typeof e === "object" && "params" in e && e.params && typeof e.params === "object")
    return /** @type {Record<string, string>} */ (e.params);
  return {};
}

/** English message of the core (fallback and technical details). */
export function errorText(e) {
  if (e && typeof e === "object" && "message" in e)
    return String(e.message);
  return String(e);
}

/** Structured details of an error (`identity_changed`, `needs_update`, `not_connected`) or `null`. */
export function errorDetail(e) {
  if (e && typeof e === "object" && "detail" in e && e.detail && typeof e.detail === "object")
    return e.detail;
  return null;
}
