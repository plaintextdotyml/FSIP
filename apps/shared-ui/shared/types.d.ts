// Data contract between the Rust core and the UI – for editors only
// (autocompletion, type checking with `// @ts-check`). Not built.
export interface UiError { code: string; message: string; detail?: UiErrorDetail }
/** Details for `identity_changed` (server ID differs after removal) and `not_connected`. */
export type UiErrorDetail =
  | { kind: "identity_changed"; origin: string; previous: string; presented: string }
  | { kind: "not_connected"; reason: ConnectionFailure; reason_text: string; detail: string };
export type ConnectionFailure = "network" | "timeout" | "server" | "signature" | "expired" | "key_check" | "policy" | "other";
export type ConnectionStatus = "connected" | "connecting" | "unreachable" | "alarm" | "idle" | "unknown";

/** Accent color with text color (WCAG); origin: own choice, server suggestion, from the ID. */
export interface AccentView { color: string; text: string; source: "user" | "server" | "auto" | "neutral" }
/** Origin of the catalog data: last synced, signed snapshot (local, by hash). */
export interface DataSource { snapshot_version: number | null; synced_at: number | null; offline: boolean; last_error: string | null }

export interface ServerSummary {
  id: string; origin: string; host: string; name: string; publisher: string | null;
  badge: "managed" | "unconfirmed" | "confirmed" | "alarm" | "transport_not_allowed" | "key_check"; status: string;
  motd: string | null; maintenance: [string, string | null] | null; last_error: string | null;
  alarm: string | null; key_check: string | null; transport: "http" | "host" | null; clock_warning: boolean; has_auth: boolean; has_redeem: boolean; registration: boolean;
  account_url: string | null; session: string; display_name: string | null; access: string | null;
  legal_missing: boolean; snapshot_version: number | null;
  accent: AccentView; server_accent: string | null; user_color: string | null; auto_color: string;
  /** Connection status (dot in the sidebar) and last successful connection. */
  connection: ConnectionStatus; last_connected: number | null;
}

export interface Card {
  server_id: string; item_id: string; name: string; summary: string; kind: string;
  kind_supported: boolean; runs_here: boolean; icon: string; access: string; price: string | null;
  installed: boolean; update_available: boolean; rating: RatingView | null;
}
export interface Tile { id: string; name: string; filter: string }
export interface BlockView { kind: string; title: string | null; text: string | null; items: Card[]; tiles: Tile[] }
export interface TabView { id: string; title: string; blocks: BlockView[] }
export interface StoreView { server_id: string; server_name: string; accent: AccentView; source: DataSource; tabs: TabView[]; sorts: string[]; catalog_items: number }

export interface TextBlock { kind: string; text: string | null; items: string[][]; ordered: boolean; url: string | null; host: string | null; asset: string | null }
export interface ReleaseInfo { seq: number; version: string; channel: string; update_policy: string; deadline: string | null; changelog: TextBlock[]; revoked: boolean }
export interface DescriptorView { code: string; text: string }
export interface RatingView {
  system: string; value: string; min_age: number | null; rating_type: string; source: string; source_text: string;
  text: string; label: string | null; fill: "outline" | "half" | "full"; adult_only: boolean;
  descriptors: DescriptorView[]; interactive: DescriptorView[]; issued: string | null; raw_value: boolean;
  badge: { asset: string; alt: string; width: number; height: number } | null; local_key: string;
}
export interface AgeDecision { label: string; system: string | null; min_age: number | null; unrated: boolean; refused: boolean; self_rated: boolean; legal: boolean; descriptors: string[]; rating: RatingView | null; note: string | null; badge_image: string | null }
export interface ProductView {
  card: Card; publisher: string; developer: string; description: TextBlock[]; age: AgeDecision;
  platforms: string[]; release: ReleaseInfo | null; installable: boolean; blocked_reason: string | null;
  purchase_blocked: string | null; not_in_country: string | null; external_purchase: [string, string] | null; license: string | null;
  seller: string | null; support_until: string | null; report_contact: string | null; verified_publisher: string | null;
  source: DataSource; accent: AccentView;
}

/** Product page without a connection (from the library): only locally known details. */
export interface InstalledView {
  server_id: string; server_name: string; origin: string | null; item_id: string; name: string; icon: string;
  version: string; channel: string; install_dir: string; installed_at: number; changelog: TextBlock[];
  launchable: boolean; accent: AccentView | null; last_connected: number | null;
}
export type Lifecycle = "downloading" | "installed" | "update_available" | "update_ready" | "running" | "update_required" | "damaged";
export interface LibraryView {
  server_id: string; server_name: string; item_id: string; name: string; icon: string; version: string; seq: number;
  channel: string; state: Lifecycle; reason: string | null; update: ReleaseInfo | null; can_rollback: boolean;
  auto_update: boolean; install_dir: string; launchable: boolean; accent: AccentView | null;
  unavailable: boolean; has_saves: boolean; last_transfer: TransferStats | null;
}
export interface TransferStats { reused_files: number; reused_chunks: number; reused_bytes: number; fetched_chunks: number; fetched_bytes: number }
/** Result of `open_content`: opened, or a selection if there is no unique main entry. */
export type OpenOutcome = { kind: "opened"; path: string } | { kind: "choose"; files: string[] };
export type Theme = "system" | "light" | "dark";
export interface UiPrefs { sidebar_collapsed: boolean; theme: Theme; background_activity?: boolean; rating_badges?: boolean; country?: string | null; content_language?: string | null }
export interface AccessView {
  state: "active" | "ending" | "ended" | "paused"; reason: string | null; ended_at: string | null; valid_until: string | null;
  on_revoke: string | null; removal: "none" | "offered" | "scheduled"; notice_pending: boolean;
  pause_reason: "logged_out" | "expired" | "other_account" | "server_removed" | "background_off" | null; advisory: boolean;
}
export interface JobView {
  job_id: number; server_id: string; server_name: string; item_id: string; name: string; icon: string; accent: AccentView | null;
  kind: "install" | "update" | "preload"; class: "user" | "required" | "auto" | "preload";
  state: "queued" | "active" | "paused" | "waiting" | "verifying" | "ready" | "applying" | "done" | "failed" | "canceled";
  wait_reason: string | null; retry_at: number | null; retry_after_server: boolean; bytes_done: number; bytes_total: number;
  reused_bytes: number; speed_bps: number; eta_seconds: number | null; position: number; error: string | null;
  error_detail: string | null; error_code: string | null; version_from: string | null; version_to: string | null;
  finished_at: number | null; launchable: boolean;
}
export interface DownloadsView { speed_bps: number; eta_seconds: number | null; all_paused: boolean; global_wait: string | null; jobs: JobView[]; badge_count: number; attention: boolean }
export interface SettingsView {
  languages: string[]; country: string; country_system: string; platform: string; install_root: string; data_dir: string;
  persistent_login: boolean; policy_file: string; managed_servers: number; allow_user_servers: boolean;
  allow_http_private: boolean; denied_steps: string[]; version: string;
}
export interface SyncReport { snapshot_version: number; changed: string[]; removed: string[]; method: string }
export type SaveChoice = "keep" | "backup" | "delete";
