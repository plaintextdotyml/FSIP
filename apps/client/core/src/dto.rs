//! Data for the UI. Only text and numbers – never tokens, keys or HTML.

use serde::{Deserialize, Serialize};

use crate::country::AgeDecision;

/// Result of the last ping/sync.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PingStatus {
    /// Last success (Unix seconds).
    pub last_ok: Option<i64>,
    /// Last error.
    pub last_error: Option<String>,
    /// Computer clock is off by more than 5 minutes (spec §4).
    pub clock_warning: bool,
}

/// Entry of the server list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerSummary {
    /// Server-ID (`sha256:…`).
    pub id: String,
    /// Origin.
    pub origin: String,
    /// Host name (shown instead of the name when confusion is possible, appendix B1).
    pub host: String,
    /// Name from the manifest (translated).
    pub name: String,
    /// Publisher per the manifest.
    pub publisher: Option<String>,
    /// Badge: `managed`, `unconfirmed`, `confirmed`, `alarm`, `transport_not_allowed`,
    /// `key_check`.
    pub badge: String,
    /// Status from the timestamp: `ok`, `degraded`, `maintenance`, `unknown`.
    pub status: String,
    /// Message of the day.
    pub motd: Option<String>,
    /// Maintenance (RFC 3339).
    pub maintenance: Option<(String, Option<String>)>,
    /// Last error.
    pub last_error: Option<String>,
    /// Alarm (downloads locked).
    pub alarm: Option<String>,
    /// "Key check not possible" (root chain; downloads locked until the
    /// next successful check).
    pub key_check: Option<String>,
    /// The transport rules allow no connection (`http`: the server uses
    /// `http://`, the client connects only via HTTPS). Downloads locked, but
    /// no key alarm.
    pub transport: Option<String>,
    /// Notice about the system clock.
    pub clock_warning: bool,
    /// Profile `auth`.
    pub has_auth: bool,
    /// The store accepts redeem codes (`redeem`).
    #[serde(default)]
    pub has_redeem: bool,
    /// Offer "Create account".
    pub registration: bool,
    /// The server's account page (only this one is linked).
    pub account_url: Option<String>,
    /// Sign-in state (appendix B2).
    pub session: String,
    /// Displayed account name.
    pub display_name: Option<String>,
    /// Access per the manifest.
    pub access: Option<String>,
    /// Provider details missing (country profile) → purchases locked.
    pub legal_missing: bool,
    /// Snapshot-Version.
    pub snapshot_version: Option<u64>,
    /// Accent color (own choice, otherwise the server's suggestion, otherwise from the ID).
    pub accent: AccentView,
    /// Color suggested by the server (verified `#rrggbb`).
    pub server_accent: Option<String>,
    /// Locally chosen color.
    pub user_color: Option<String>,
    /// Color from the server ID (if neither own choice nor suggestion).
    pub auto_color: String,
    /// Connection status (dot in the sidebar).
    pub connection: crate::connection::ConnectionStatus,
    /// Last successful connection (Unix seconds).
    pub last_connected: Option<i64>,
    /// End of the sign-in (RFC 3339).
    pub session_expires: Option<String>,
    /// Host of the authorization server ("Account" card).
    pub auth_host: Option<String>,
    /// Terms of use (`https` only).
    pub terms_url: Option<String>,
    /// Privacy policy (`https` only).
    pub privacy_url: Option<String>,
    /// Background updates on for this server.
    pub background_updates: bool,
    /// Background polling schedule.
    pub background: crate::background::BackgroundPlan,
    /// Managed by policy (signing out may be locked).
    pub managed: bool,
}

/// Card of a content item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Card {
    /// Server.
    pub server_id: String,
    /// Content.
    pub item_id: String,
    /// Name.
    pub name: String,
    /// Short description.
    pub summary: String,
    /// Kind.
    pub kind: String,
    /// Kind is supported.
    pub kind_supported: bool,
    /// A game (launch button "Play", otherwise "Open").
    #[serde(default)]
    pub game: bool,
    /// Runs on this system.
    pub runs_here: bool,
    /// Icon hash (load via `asset`); empty for the packing tool's placeholder icon.
    pub icon: String,
    /// Access (`free`, `login`, `entitlement`, `purchase`).
    pub access: String,
    /// Price notice as text.
    pub price: Option<String>,
    /// Installed.
    pub installed: bool,
    /// Update available.
    pub update_available: bool,
    /// Neutral age badge (only with an existing rating, never an image).
    pub rating: Option<crate::ratings::RatingView>,
    /// Rating in short form (`feedback@1`, only with `tile.rating` in the layout).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<crate::feedback::CardScore>,
}

/// Tile (category or filter value).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tile {
    /// Value.
    pub id: String,
    /// Name.
    pub name: String,
    /// Filter the tile sets (`category`, `facet:<id>`).
    pub filter: String,
}

/// Block of a store page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlockView {
    /// `hero`, `featured`, `row`, `grid`, `list`, `category_tiles`, `search`, `text`, `notice`.
    pub kind: String,
    /// Title.
    pub title: Option<String>,
    /// Text (`text`, `notice`).
    pub text: Option<String>,
    /// Content.
    pub items: Vec<Card>,
    /// Tiles.
    pub tiles: Vec<Tile>,
    /// Posts for the `news` block (change 2027-01-J).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub news: Option<crate::news::NewsSection>,
    /// Feed and count for the `news` block (internal only, before loading).
    #[serde(skip)]
    pub news_request: Option<(String, u32)>,
    /// Design and content of the blocks from change 2027-01-K1.
    #[serde(flatten)]
    pub more: BlockMore,
}

/// Fields of the blocks and sections from change 2027-01-K1 (all optional).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct BlockMore {
    /// Position in the document (`/tabs/0/blocks/3`, `/page_blocks/2/blocks/1`), for
    /// Studio's preview; missing for blocks from `repeat`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// ID from the layout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Style from the look.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Tile style from the look.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile: Option<String>,
    /// Spacing before (`none`, `s`, `m`, `l`, `xl`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap_before: Option<String>,
    /// Width in `columns` (1–12).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<u8>,
    /// Eyebrow.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eyebrow: Option<String>,
    /// Caption, source of a quote.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// Alignment, side, tone, size, speed, layer (depending on the block, known values only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    /// Image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageView>,
    /// Images (`gallery`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageView>,
    /// Links.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkView>,
    /// Cells (`mosaic`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<CellView>,
    /// Blocks (`columns`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<BlockView>,
    /// Lines (`marquee` texts, list entries).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
}

/// Image reference: key in the look or hash of a file under `{pub}/assets/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImageView {
    /// Key in the look's `assets`.
    pub look: Option<String>,
    /// Hash (load via `asset`).
    pub asset: Option<String>,
    /// Alt text (empty for decoration).
    pub alt: String,
    /// Decoration only.
    pub decorative: bool,
}

/// Typed link, verified: `url` only `https`; targets that do not exist are omitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkView {
    /// `item`, `tab`, `collection`, `query`, `url`.
    pub to: String,
    /// Content or tab.
    pub id: Option<String>,
    /// Server (for `item`, `collection`).
    pub server_id: String,
    /// Address (`url`).
    pub url: Option<String>,
    /// Host of the address.
    pub host: Option<String>,
    /// Label (empty: UI default).
    pub label: String,
    /// Hits (`query`).
    pub items: Vec<Card>,
}

/// Cell of a `mosaic`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CellView {
    /// Content.
    pub card: Option<Card>,
    /// Link.
    pub link: Option<LinkView>,
    /// Title.
    pub title: String,
    /// Text.
    pub text: Option<String>,
    /// Image.
    pub image: Option<ImageView>,
    /// `s`, `m`, `l`.
    pub size: String,
}

/// Tab of a store page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TabView {
    /// ID.
    pub id: String,
    /// Title.
    pub title: String,
    /// Blocks.
    pub blocks: Vec<BlockView>,
}

/// Origin of displayed catalog data: always the last synced, signed
/// snapshot; files are cached locally by hash (spec §6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DataSource {
    /// Snapshot version.
    pub snapshot_version: Option<u64>,
    /// Last successful sync or ping (Unix seconds).
    pub synced_at: Option<i64>,
    /// The last attempt failed: the cached state is shown.
    pub offline: bool,
    /// Error of the last attempt.
    pub last_error: Option<String>,
}

/// Accent color of a server with a matching text color (WCAG contrast).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccentView {
    /// Color `#rrggbb`.
    pub color: String,
    /// Text on the color: `#ffffff` or `#000000` (higher contrast).
    pub text: String,
    /// Origin: `user` (chosen locally), `server` (layout), `auto` (from the server ID).
    pub source: String,
}

/// Store page of a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoreView {
    /// Server.
    pub server_id: String,
    /// Server name.
    pub server_name: String,
    /// Accent color (own choice, otherwise the server's suggestion, otherwise from the ID).
    pub accent: AccentView,
    /// Origin of the data.
    pub source: DataSource,
    /// Tabs.
    pub tabs: Vec<TabView>,
    /// Sort orders the server offers.
    pub sorts: Vec<String>,
    /// Entries in the catalog (before filters; 0 = the store is empty).
    pub catalog_items: usize,
    /// Start view: product page of this item (layout `start` or a single title without
    /// layout; change 2027-01-J1). The frame bar stays.
    pub start_item: Option<String>,
    /// There is content not reachable from the start view ("All items").
    pub all_items: bool,
    /// Non-public sections: `members` (signed in) and unlocked
    /// access areas, each as its own section above the tabs.
    pub unlocked: Vec<UnlockedSection>,
    /// Signing in shows more: `store` (catalog only after sign-in, `catalog_access:
    /// login`), `members` (content only for signed-in accounts) or `None`.
    pub sign_in_for: Option<String>,
}

/// Section with non-public content (`realms@1`, `spaces@1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnlockedSection {
    /// `members` or `space`.
    pub kind: String,
    /// Area ID (`space`).
    pub id: Option<String>,
    /// Title of the area (server text, sanitized) or empty.
    pub title: String,
    /// Tiles.
    pub items: Vec<Card>,
}

/// Description block as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TextBlock {
    /// `heading`, `paragraph`, `list`, `code`, `notice`, `link`, `image`, `table`, `video`, `unsupported`.
    pub kind: String,
    /// Text.
    pub text: Option<String>,
    /// List/table rows.
    pub items: Vec<Vec<String>>,
    /// Numbered list.
    pub ordered: bool,
    /// Address (only for `link`, https only; host separately).
    pub url: Option<String>,
    /// Host of the address.
    pub host: Option<String>,
    /// Asset hash (image).
    pub asset: Option<String>,
}

/// Release summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseInfo {
    /// `seq`.
    pub seq: u64,
    /// Display version.
    pub version: String,
    /// Channel.
    pub channel: String,
    /// Update rule.
    pub update_policy: String,
    /// Deadline.
    pub deadline: Option<String>,
    /// Changes.
    pub changelog: Vec<TextBlock>,
    /// Revoked.
    pub revoked: bool,
    /// Published (RFC 3339).
    pub released: Option<String>,
}

/// Product page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProductView {
    /// Card.
    pub card: Card,
    /// Publisher.
    pub publisher: String,
    /// Developer.
    pub developer: String,
    /// Description.
    pub description: Vec<TextBlock>,
    /// Age rating (country profile).
    pub age: AgeDecision,
    /// Platforms (`os/arch`).
    pub platforms: Vec<String>,
    /// Newest release for this system.
    pub release: Option<ReleaseInfo>,
    /// Installable (platform, rating, alarm, expiry).
    pub installable: bool,
    /// Reason if not installable.
    pub blocked_reason: Option<String>,
    /// Purchases blocked: code (`operator_identity`, `gross_price`, `no_sale`,
    /// `profile_rule`), UI text `prod.block.<code>`. Only with an activated
    /// country profile or the market rule "display only".
    pub purchase_blocked: Option<String>,
    /// Basis of the block (for the (i)).
    pub purchase_basis: Option<String>,
    /// Notices without a block (`not_declared`, `stale_profile`).
    pub purchase_notes: Vec<String>,
    /// Price per country profile (gross with notice, net with "plus tax").
    pub price: Option<crate::legal::PriceView>,
    /// Market verdict (`available`, `no_sale`, `not_available`).
    pub market: fsip_protocol::markets::MarketVerdict,
    /// The store's legal and privacy links (always, if present).
    pub legal_links: Vec<crate::legal::LegalLink>,
    /// Profile of the user's own country (date, activation, "Not legal advice").
    pub profile: Option<crate::legal::ProfileInfo>,
    /// Offers for purchase in the client (only with profile `commerce`).
    pub offers: Vec<String>,
    /// Edition (`demo`) and full product.
    pub edition: Option<String>,
    /// Full product of a demo.
    pub demo_of: Option<String>,
    /// Not available in the user's own country (`markets`, change 2027-01-F): country code.
    pub not_in_country: Option<String>,
    /// External purchase (host shown separately).
    pub external_purchase: Option<(String, String)>,
    /// License.
    pub license: Option<String>,
    /// Seller (if different).
    pub seller: Option<String>,
    /// Updates promised until.
    pub support_until: Option<String>,
    /// Contact for "Report content".
    pub report_contact: Option<String>,
    /// Publisher delegation (signed).
    pub verified_publisher: Option<String>,
    /// Origin of the data (snapshot, sync, offline).
    pub source: DataSource,
    /// Accent color of the server.
    pub accent: AccentView,
    /// Relations (add-ons, extras, collection, related, demo).
    pub relations: RelationsView,
    /// Launch entries of the installed version ("Play ▾").
    pub launches: Vec<LaunchView>,
    /// "News" section (spec §6 "News" no. 6).
    #[serde(default)]
    pub news: Option<crate::news::NewsSection>,
    /// Ratings (`feedback@1`, only when declared in the manifest).
    #[serde(default)]
    pub rating: Option<crate::feedback::RatingView>,
    /// Own sections of the product page (`page_blocks`, change 2027-01-K1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub page: Vec<BlockView>,
}

/// Product page without a connection (from the library): only locally known details of the
/// installed content, no purchase or install data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstalledView {
    /// Server.
    pub server_id: String,
    /// Server name (or "(removed server)").
    pub server_name: String,
    /// Server address, if still registered.
    pub origin: Option<String>,
    /// Content.
    pub item_id: String,
    /// Name.
    pub name: String,
    /// Icon from the cached catalog (empty = monogram).
    pub icon: String,
    /// Installed version.
    pub version: String,
    /// Channel.
    pub channel: String,
    /// Install folder.
    pub install_dir: String,
    /// Installed (Unix seconds).
    pub installed_at: i64,
    /// Changes of the installed version (from the cached, verified
    /// release list; empty if unknown).
    pub changelog: Vec<TextBlock>,
    /// Has a launch entry.
    pub launchable: bool,
    /// Accent color of the server.
    pub accent: Option<AccentView>,
    /// Last successful connection to the server.
    pub last_connected: Option<i64>,
}

/// State of a library entry (client guide §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleState {
    /// Loading.
    Downloading,
    /// Installed.
    Installed,
    /// Update available.
    UpdateAvailable,
    /// Verified update is staged.
    UpdateReady,
    /// Running.
    Running,
    /// A required or security update is available ("Update and launch";
    /// launching remains possible).
    UpdateRequired,
    /// Damaged.
    Damaged,
}

/// Library entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryView {
    /// Server.
    pub server_id: String,
    /// Server name.
    pub server_name: String,
    /// Content.
    pub item_id: String,
    /// Name.
    pub name: String,
    /// Icon (asset hash) from the cached catalog; empty = monogram.
    pub icon: String,
    /// Installed version (display).
    pub version: String,
    /// Installed `seq`.
    pub seq: u64,
    /// Channel of the installed version.
    pub channel: String,
    /// Chosen update channel ("Update channel").
    #[serde(default)]
    pub follow_channel: String,
    /// Kind (`app`, `document`, …) from the cached catalog; empty if
    /// unknown.
    #[serde(default)]
    pub kind: String,
    /// A game (launch button "Play", otherwise "Open").
    #[serde(default)]
    pub game: bool,
    /// Size of the installed version (bytes, decompressed).
    #[serde(default)]
    pub size: u64,
    /// Last launched (Unix seconds).
    #[serde(default)]
    pub last_launched: Option<i64>,
    /// State.
    pub state: LifecycleState,
    /// Notice (e.g. damaged).
    pub reason: Option<String>,
    /// Required update before launch (does not block).
    pub update_required: Option<crate::library::UpdateNotice>,
    /// Access (server guide §2): active, ending, ended, paused.
    pub access: crate::access::AccessView,
    /// Account (hash) under which it was installed.
    pub owner_account: Option<String>,
    /// Available update.
    pub update: Option<ReleaseInfo>,
    /// Rolling back to the previous version is possible.
    pub can_rollback: bool,
    /// Automatic updates.
    pub auto_update: bool,
    /// Install folder.
    pub install_dir: String,
    /// Has a launch entry (otherwise: open with the default app).
    pub launchable: bool,
    /// Accent color of the server.
    pub accent: Option<AccentView>,
    /// No longer in the catalog.
    pub unavailable: bool,
    /// Save folder present.
    pub has_saves: bool,
    /// Transfer of the last download (reuse of existing chunks).
    pub last_transfer: Option<TransferStats>,
    /// Launch entries ("Play ▾"), with availability per components.
    pub launches: Vec<LaunchView>,
    /// Has selectable components ("Manage…" → Components).
    pub has_components: bool,
    /// Base, if this is an add-on (sub-list in the library).
    pub addon_of: Option<String>,
    /// Add-on installed without being named by the base (transition).
    pub addon_unlisted: bool,
}

/// Launch entry of an installed version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LaunchView {
    /// ID from the manifest.
    pub id: String,
    /// The store's label (missing: UI default text).
    pub label: Option<String>,
    /// All required components are installed.
    pub available: bool,
    /// Required components.
    pub components: Vec<String>,
}

/// A component to choose (install sheet, "Manage…" → Components).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComponentOption {
    /// ID.
    pub id: String,
    /// Label (translated).
    pub label: String,
    /// Group.
    pub group: Option<String>,
    /// Hidden (only via `requires`).
    pub hidden: bool,
    /// Required components.
    pub requires: Vec<String>,
    /// Installed size (from the parts).
    pub size: u64,
    /// To download.
    pub download_size: u64,
    /// Preselected (default or language).
    pub default: bool,
}

/// Group of components.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComponentGroupView {
    /// ID.
    pub id: String,
    /// Label.
    pub label: String,
    /// Exactly one (radio buttons).
    pub one: bool,
}

/// Components of an item: before install from the newest release, afterwards
/// from the installed version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComponentsView {
    /// Content.
    pub item_id: String,
    /// Name.
    pub name: String,
    /// Version.
    pub version: String,
    /// Installed.
    pub installed: bool,
    /// Components in manifest order (including hidden ones).
    pub components: Vec<ComponentOption>,
    /// Groups.
    pub groups: Vec<ComponentGroupView>,
    /// Selected: installed or preselection (including `requires`).
    pub selected: Vec<String>,
    /// Base part: size, to download.
    pub base_size: u64,
    /// Base part: to download.
    pub base_download: u64,
    /// Install folder (installed) or default location.
    pub location: String,
    /// Free space at the location (bytes), if known.
    pub free_space: Option<u64>,
}

/// Relations on the product page (spec §6 "Relations", change 2027-01-J1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RelationsView {
    /// Base, if this is an add-on ("Add-on for …").
    pub base: Option<Card>,
    /// Base is installed.
    pub base_installed: bool,
    /// Add-ons the base names.
    pub addons: Vec<Card>,
    /// Extras (`companion_of` this content).
    pub extras: Vec<Card>,
    /// Contents of a collection.
    pub contains: Vec<Card>,
    /// "More from this store": first `related`, then other main entries (≤ 12).
    pub more: Vec<Card>,
    /// Demo of this content.
    pub demo: Option<String>,
    /// Full version of a demo.
    pub full_version: Option<Card>,
}

/// What a download transferred or reused from existing files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferStats {
    /// Unchanged files, reused whole.
    pub reused_files: u64,
    /// Chunks from existing files (verified via `plain_hash`).
    pub reused_chunks: u64,
    /// Of which bytes.
    pub reused_bytes: u64,
    /// Downloaded chunks.
    pub fetched_chunks: u64,
    /// Of which bytes (decompressed).
    pub fetched_bytes: u64,
}
