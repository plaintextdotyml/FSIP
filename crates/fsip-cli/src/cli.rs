//! Arguments (clap) and dispatch to the commands.

use std::io::IsTerminal as _;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use clap::{Args, Parser, Subcommand};
use fsip_cli::commands::{add, delegate, export, init, keys, license, release, renew, revoke};
use fsip_cli::error::{CliError, Result};
use fsip_cli::inspect::{self, VerifyOptions, bundle, dir::DirFetcher};
use fsip_cli::keystore::{KdfParams, Passphrases};
use fsip_cli::project::{Project, parse_item_id};
use fsip_cli::publish::{self, PublishOptions};
use fsip_protocol::{ItemId, ServerId, UtcTime};

/// fsip: packaging tool for static FSIP servers.
#[derive(Debug, Parser)]
#[command(name = "fsip", version, about, long_about = None)]
pub struct Cli {
    /// Project folder for add, release, keys, license, revoke.
    #[arg(short = 'C', long = "project", global = true, default_value = ".")]
    project: PathBuf,
    /// Never ask for passphrases interactively (only FSIP_PASSPHRASE[_ROLE]).
    #[arg(long, global = true)]
    no_prompt: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Create a new server project with keys and root/1.json.
    Init(InitArgs),
    /// Register an item or update its product page.
    Add(AddArgs),
    /// Package a build folder as a release (chunks, manifest, release list).
    Release(ReleaseArgs),
    /// Sign and check everything and write it as a static folder.
    Publish {
        /// Project folder.
        dir: PathBuf,
        /// Output folder (web space root).
        #[arg(long)]
        out: PathBuf,
        /// Delete files that no valid snapshot needs anymore.
        #[arg(long)]
        prune: bool,
        /// Issue a new snapshot even without changes.
        #[arg(long)]
        force_snapshot: bool,
        /// Design (look@1): `on` (default) or `off` (publish without a look).
        #[arg(long, default_value = "on", value_parser = ["on", "off"])]
        look: String,
    },
    /// Store design (look@1): check, preview, create from a template.
    Look {
        #[command(subcommand)]
        cmd: LookCmd,
    },
    /// Layout: set the start view (single-title store: the product page directly).
    Layout {
        #[command(subcommand)]
        cmd: LayoutCmd,
    },
    /// Re-sign the timestamp (and the snapshot if needed) before it expires.
    Renew {
        /// Project folder.
        dir: PathBuf,
        /// Output folder.
        #[arg(long)]
        out: PathBuf,
        /// Always issue a new snapshot.
        #[arg(long)]
        snapshot: bool,
    },
    /// Show or rotate keys.
    Keys {
        #[command(subcommand)]
        cmd: KeysCmd,
    },
    /// Delegations to publisher keys (spec §4).
    Delegate {
        #[command(subcommand)]
        cmd: DelegateCmd,
    },
    /// License keys for selling without a backend (spec §8).
    License {
        #[command(subcommand)]
        cmd: LicenseCmd,
    },
    /// Block a release.
    Revoke {
        /// Item.
        #[arg(long)]
        item: String,
        /// seq of the release.
        #[arg(long)]
        seq: u64,
    },
    /// Publish via the admin@1 interface (for CI): sign locally,
    /// upload only missing files, let the server check.
    Push {
        /// Project folder.
        dir: PathBuf,
        /// Base URL `{admin}` of the server (or FSIP_ADMIN_URL).
        #[arg(long, env = "FSIP_ADMIN_URL")]
        server: String,
        /// Admin key (`fsip admin keygen`; or FSIP_ADMIN_KEY).
        #[arg(long, env = "FSIP_ADMIN_KEY")]
        key: PathBuf,
        /// Output folder (default: <project>/out).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Check only, make nothing visible.
        #[arg(long)]
        dry_run: bool,
    },
    /// News and devlogs of an item of kind `feed` (spec §6 "News"): create,
    /// list and remove posts. Published with `fsip publish`.
    Post {
        #[command(subcommand)]
        cmd: PostCmd,
    },
    /// Access areas (`spaces@1`): sealed items visible only with a link or an
    /// entitlement. Level "static" is weaker: no per-person revocation, passphrases
    /// guessable offline.
    Space {
        #[command(subcommand)]
        cmd: SpaceCmd,
    },
    /// Members area for signed-in accounts (`realms@1`, only `members`).
    Members {
        #[command(subcommand)]
        cmd: MembersCmd,
    },
    /// Ratings (`feedback@1`, level 1): the `feedback` block in the server manifest.
    Feedback {
        #[command(subcommand)]
        cmd: FeedbackCmd,
    },
    /// Redeem codes via admin@1: create, list, withdraw (spec §8, §14). Codes
    /// appear only on standard output, never in logs.
    Codes {
        #[command(subcommand)]
        cmd: CodesCmd,
    },
    /// Create an admin key for admin@1, pair it with a server, show the state.
    Admin {
        #[command(subcommand)]
        cmd: AdminCmd,
    },
    /// Check a server, folder or .fsipbundle like a client (inspector).
    Verify(VerifyArgs),
    /// Build an offline bundle (.fsipbundle) from a published folder.
    Bundle {
        /// Published folder.
        dir: PathBuf,
        /// Target file.
        #[arg(long)]
        out: PathBuf,
        /// Only these items.
        #[arg(long = "item")]
        items: Vec<String>,
        /// All releases instead of only the newest per channel.
        #[arg(long)]
        all_releases: bool,
    },
    /// Country profiles (country@1): list, show, check, sign. Not legal advice.
    Profile {
        #[command(subcommand)]
        cmd: ProfileCmd,
    },
    /// Check legal details against country profiles (error code on violated must rules).
    Legal {
        #[command(subcommand)]
        cmd: LegalCmd,
    },
    /// Markets: block or unlock countries (high-risk countries only with confirmation).
    Markets {
        #[command(subcommand)]
        cmd: MarketsCmd,
    },
    /// Serve a static folder locally over HTTP (for tests only).
    Serve {
        /// Folder.
        dir: PathBuf,
        /// Port.
        #[arg(long, default_value_t = 8080)]
        port: u16,
        /// Address.
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
    },
}

#[derive(Debug, Subcommand)]
enum ProfileCmd {
    /// Bundled profiles with version, date and hash.
    List,
    /// Resolved profile (with inheritance) as JSON.
    Show {
        /// Country or group (DE, EU, US).
        code: String,
    },
    /// Check signature, hashes and schema (bundled or a folder).
    Verify {
        /// Folder with index.dsse.json and profiles.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Public key of the publisher (hex), repeatable.
        #[arg(long = "key")]
        keys: Vec<String>,
    },
    /// Re-sign the index of a profile folder (client publisher).
    Sign {
        /// Folder.
        #[arg(long)]
        dir: PathBuf,
        /// File with the secret key (32 bytes hex).
        #[arg(long)]
        key_file: PathBuf,
        /// Bundle version.
        #[arg(long, default_value = "2027-01-draft.2")]
        bundle: String,
        /// Publisher.
        #[arg(long, default_value = "FSIP reference client")]
        publisher: String,
    },
}

#[derive(Debug, Subcommand)]
enum LegalCmd {
    /// Check details against the profiles (default: those declared in legal.json).
    Check {
        /// Countries, comma-separated (DE,FR).
        #[arg(long, value_delimiter = ',')]
        country: Vec<String>,
        /// Applicable conditions (sells_to_consumers, hosting, …), comma-separated.
        #[arg(long, value_delimiter = ',')]
        when: Vec<String>,
        /// Output as JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Subcommand)]
enum MarketsCmd {
    /// Unlock a country (high-risk countries only with --acknowledge and --name).
    Enable {
        /// Country (RU).
        code: String,
        /// Sanctions notice read and confirmed.
        #[arg(long)]
        acknowledge: bool,
        /// Name of the confirming person.
        #[arg(long)]
        name: Option<String>,
    },
    /// Block a country (legal.markets_exclude).
    Exclude {
        /// Country.
        code: String,
    },
}

#[derive(Debug, Args)]
struct InitArgs {
    /// New project folder.
    dir: PathBuf,
    /// Name of the store.
    #[arg(long)]
    name: String,
    /// Origin(s): hostname[:port] or URL, repeatable.
    #[arg(long = "origin", required = true)]
    origins: Vec<String>,
    /// Publisher.
    #[arg(long)]
    publisher: Option<String>,
    /// Website.
    #[arg(long)]
    homepage: Option<String>,
    /// Number of root keys.
    #[arg(long, default_value_t = 1)]
    root_keys: usize,
    /// Root threshold.
    #[arg(long, default_value_t = 1)]
    root_threshold: u32,
    /// Snapshot buckets, e.g. "16" or "64,64"; "flat" = flat list.
    #[arg(long, default_value = "16")]
    fanout: String,
    /// Argon2id memory in KiB for key files.
    #[arg(long, default_value_t = 64 * 1024)]
    kdf_memory_kib: u32,
    /// Argon2id iterations.
    #[arg(long, default_value_t = 3)]
    kdf_iterations: u32,
}

#[derive(Debug, Args)]
struct AddArgs {
    /// Item ID (reverse DNS recommended).
    #[arg(long)]
    item: String,
    /// Item kind (app, document, package, media, …).
    #[arg(long)]
    kind: Option<String>,
    /// Name.
    #[arg(long)]
    name: Option<String>,
    /// Short text (otherwise the first paragraph of the description).
    #[arg(long)]
    summary: Option<String>,
    /// Description as Markdown.
    #[arg(long)]
    description: Option<PathBuf>,
    /// Icon (PNG/JPEG/WebP).
    #[arg(long)]
    icon: Option<PathBuf>,
    /// Access: free, purchase, …
    #[arg(long)]
    access: Option<String>,
    /// Publisher.
    #[arg(long)]
    publisher: Option<String>,
    /// Developer.
    #[arg(long)]
    developer: Option<String>,
    /// Category (repeatable).
    #[arg(long = "category")]
    categories: Vec<String>,
    /// Tag (repeatable).
    #[arg(long = "tag")]
    tags: Vec<String>,
    /// Purchase page (selling without a backend).
    #[arg(long)]
    external_purchase_url: Option<String>,
    /// Age ratings (JSON list `age_ratings` per spec §10, e.g. self-assessment)
    #[arg(long, value_name = "FILE")]
    age_ratings: Option<std::path::PathBuf>,
    /// Official rating label as PNG (≤ 512 × 512, ≤ 256 KiB) for a rating
    /// with source authority/iarc, e.g. `USK=usk-16.png` (repeatable). Only with usage rights.
    #[arg(long = "rating-badge", value_name = "SYSTEM=FILE")]
    rating_badges: Vec<String>,
    /// Alt text of the label, e.g. `USK=Official age rating: USK 16`.
    #[arg(long = "rating-badge-alt", value_name = "SYSTEM=TEXT")]
    rating_badge_alts: Vec<String>,
    /// Markets: countries (ISO 3166-1) and groups in which the item is visible and
    /// available, e.g. `DE,AT,EU`; `*` = everywhere (removes the setting).
    #[arg(long, value_name = "LIST")]
    markets: Option<String>,
    /// Gross price for the catalog, e.g. `"19.99 EUR"`; `none` removes it.
    #[arg(long, value_name = "AMOUNT CURRENCY")]
    price: Option<String>,
    /// Image for the product page with alt text, e.g. `shot1.png=Main menu` (repeatable; replaces all).
    #[arg(long = "image", value_name = "FILE=ALT")]
    images: Vec<String>,
    /// Add-on for this base (`relations.extends`); adds it to the base's `addons`. `none` removes it.
    #[arg(long, value_name = "ITEM")]
    extends: Option<String>,
    /// Folder in the base's install folder (only with --extends).
    #[arg(long, value_name = "PATH")]
    target_dir: Option<String>,
    /// Extra for these items (`companion_of`, comma list); `none` removes it.
    #[arg(long, value_name = "LIST")]
    companion_of: Option<String>,
    /// Related items (`related`, comma list); `none` removes it.
    #[arg(long, value_name = "LIST")]
    related: Option<String>,
    /// Contained items of a collection (`contains`, comma list); `none` removes it.
    #[arg(long, value_name = "LIST")]
    contains: Option<String>,
}

fn id_list(s: Option<&str>) -> Result<Option<Vec<ItemId>>> {
    s.map(|s| {
        if s.trim().eq_ignore_ascii_case("none") {
            return Ok(Vec::new());
        }
        s.split(',')
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(parse_item_id)
            .collect()
    })
    .transpose()
}

fn parse_price(s: &str) -> std::result::Result<Option<(String, String)>, CliError> {
    if s.trim().eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let mut parts = s.split_whitespace();
    match (parts.next(), parts.next(), parts.next()) {
        (Some(a), Some(c), None) if c.len() == 3 && c.chars().all(|x| x.is_ascii_alphabetic()) => {
            Ok(Some((add::normalize_amount(a)?, c.to_ascii_uppercase())))
        }
        _ => Err(CliError::Usage(format!(
            "--price {s:?}: amount and currency, e.g. \"19.99 EUR\""
        ))),
    }
}

fn split_pair(s: &str, what: &str) -> std::result::Result<(String, String), CliError> {
    s.split_once('=')
        .map(|(a, b)| (a.trim().to_owned(), b.to_owned()))
        .filter(|(a, _)| !a.is_empty())
        .ok_or_else(|| CliError::Usage(format!("{what}: expected SYSTEM=VALUE, not {s:?}")))
}

#[derive(Debug, Args)]
struct ReleaseArgs {
    /// Item.
    #[arg(long)]
    item: String,
    /// Component rules (TOML, see docs); default `items/<id>/components.toml`.
    #[arg(long, value_name = "FILE")]
    components: Option<PathBuf>,
    /// Channel.
    #[arg(long, default_value = "stable")]
    channel: String,
    /// Display version.
    #[arg(long)]
    version: String,
    /// Operating system (windows, macos, linux, any, …).
    #[arg(long)]
    os: String,
    /// Architecture (x64, arm64, universal, any, …).
    #[arg(long)]
    arch: String,
    /// Minimum OS version.
    #[arg(long)]
    min_os: Option<String>,
    /// Build folder.
    build_dir: PathBuf,
    /// Changelog (Markdown).
    #[arg(long)]
    changelog: Option<PathBuf>,
    /// Changelog category (e.g. security).
    #[arg(long)]
    changelog_category: Option<String>,
    /// optional, recommended, required, security, required_by:<RFC3339>.
    #[arg(long)]
    update_policy: Option<String>,
    /// Encrypt chunks (access ≠ free, license keys).
    #[arg(long)]
    protected: bool,
    /// Rollout in percent.
    #[arg(long)]
    rollout: Option<u32>,
    /// Launchable file in the build folder.
    #[arg(long)]
    launch: Option<String>,
    /// Launch argument (repeatable).
    #[arg(long = "arg")]
    launch_args: Vec<String>,
    /// Create a Start menu shortcut.
    #[arg(long)]
    shortcut: bool,
    /// Publisher key (fsip-key-v1, passphrase FSIP_PASSPHRASE_PUBLISHER), required with a delegation.
    #[arg(long = "publisher-key")]
    publisher_keys: Vec<PathBuf>,
}

#[derive(Debug, Subcommand)]
enum DelegateCmd {
    /// Create a publisher key (at the publisher, not on the server).
    Keygen {
        /// Target file (sealed, scope publisher).
        #[arg(long)]
        out: PathBuf,
    },
    /// Delegate items to publisher keys (new root version).
    Add {
        /// Display name of the delegation.
        #[arg(long)]
        name: String,
        /// Public key (Base64) or key file, repeatable.
        #[arg(long = "key", required = true)]
        keys: Vec<String>,
        /// Items (repeatable or comma-separated).
        #[arg(long = "items", required = true, value_delimiter = ',')]
        items: Vec<String>,
        /// Required publisher signatures.
        #[arg(long, default_value_t = 1)]
        threshold: u32,
    },
    /// Remove a delegation (new root version).
    Remove {
        /// Name.
        #[arg(long)]
        name: String,
    },
    /// Show delegations.
    List,
}

#[derive(Debug, Subcommand)]
enum LayoutCmd {
    /// Start view: `--item <ID>` opens the store on this product page, `--none` on the start page.
    SetStart {
        /// Item.
        #[arg(long, conflicts_with = "none")]
        item: Option<String>,
        /// Remove the start view.
        #[arg(long)]
        none: bool,
    },
}

#[derive(Debug, Subcommand)]
enum LookCmd {
    /// Check look.json (or the template from [look]) with its files; non-zero exit code on errors.
    Check {
        /// Project folder.
        dir: PathBuf,
        /// Another file instead of look.json.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Print messages as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Print the resolved look as JSON (what clients draw from).
    PreviewJson {
        /// Project folder.
        dir: PathBuf,
        /// Another file instead of look.json.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Time for variants (RFC 3339, e.g. 2026-12-24T18:00:00Z).
        #[arg(long)]
        at: Option<String>,
    },
    /// Create look.json from a template (files go under assets/).
    New {
        /// Project folder.
        dir: PathBuf,
        /// Template (`fsip look templates`).
        #[arg(long)]
        template: String,
        /// Overwrite an existing look.json.
        #[arg(long)]
        force: bool,
    },
    /// List templates.
    Templates,
}

#[derive(Debug, Subcommand)]
enum KeysCmd {
    /// Roles, key IDs, expiry.
    List,
    /// Rotate the key of a role (new root version); with --out publish right away.
    Rotate {
        /// root, targets, snapshot, timestamp, entitlements.
        #[arg(long)]
        role: String,
        /// Output folder: run `publish` afterwards.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Add the server's online key (admin@1) to the root: the server then
    /// renews the timestamp itself (new root version, needs the root keys).
    TrustServer {
        /// Base address `{admin}`.
        #[arg(long, env = "FSIP_ADMIN_URL")]
        server: String,
        /// Admin key.
        #[arg(long, env = "FSIP_ADMIN_KEY")]
        key: PathBuf,
    },
    /// Export keys for fsip-serverd (a role or the content keys of an item).
    Export {
        /// Online role, e.g. entitlements.
        #[arg(long, conflicts_with = "content", required_unless_present = "content")]
        role: Option<String>,
        /// Export the content keys of this item.
        #[arg(long)]
        content: Option<String>,
        /// Target file (not overwritten, permissions 0600).
        #[arg(long)]
        out: PathBuf,
        /// Plaintext instead of resealed (only for secret stores).
        #[arg(long)]
        plain: bool,
    },
}

// Read once at startup; boxing would gain nothing here.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Subcommand)]
enum SpaceCmd {
    /// Create an area (ID from 128 random bits, first epoch).
    Create {
        /// Project folder.
        dir: PathBuf,
        /// Short name in the project (a–z, 0–9, -), never published.
        name: String,
        /// Title in the client (sealed).
        #[arg(long, default_value = "")]
        title: String,
        /// `static` (web space only, weaker) or `server` (codes, limits, revocation).
        #[arg(long, default_value = "server")]
        tier: String,
    },
    /// Areas with items and links (without secrets).
    List {
        /// Project folder.
        dir: PathBuf,
    },
    /// Assign an item to an area.
    Add {
        /// Project folder.
        dir: PathBuf,
        /// Area.
        name: String,
        /// Item.
        item: String,
    },
    /// Make an item public again.
    Remove {
        /// Project folder.
        dir: PathBuf,
        /// Item.
        item: String,
    },
    /// Link for a static area; link and passphrase appear only now.
    Link {
        /// Project folder.
        dir: PathBuf,
        /// Area.
        name: String,
        /// Host in the link (default: first entry from `origins`).
        #[arg(long)]
        host: Option<String>,
        /// Label.
        #[arg(long, default_value = "")]
        label: String,
        /// Custom passphrase (at least 16 characters, 60 bits).
        #[arg(long)]
        passphrase: Option<String>,
        /// Generate a passphrase of eight words.
        #[arg(long)]
        generate_passphrase: bool,
        /// Do not reopen afterwards (hint to clients; to enforce: remove + rotate).
        #[arg(long)]
        not_after: Option<String>,
        /// Product page that opens after unlocking.
        #[arg(long)]
        open: Option<String>,
    },
    /// Withdraw a link (the file is removed on the next publish).
    Unlink {
        /// Project folder.
        dir: PathBuf,
        /// Locator from `fsip space list`.
        locator: String,
        /// Start a new epoch at the same time.
        #[arg(long)]
        rotate: bool,
    },
    /// New epoch: new files get a new key.
    Rotate {
        /// Project folder.
        dir: PathBuf,
        /// Area.
        name: String,
    },
}

#[derive(Subcommand, Debug)]
enum MembersCmd {
    /// Item only for signed-in accounts.
    Add {
        /// Project folder.
        dir: PathBuf,
        /// Item.
        item: String,
    },
    /// Item public again.
    Remove {
        /// Project folder.
        dir: PathBuf,
        /// Item.
        item: String,
    },
}

#[derive(Subcommand, Debug)]
#[allow(clippy::large_enum_variant)]
enum PostCmd {
    /// Create or replace a post (same ID).
    Add {
        /// Project folder.
        dir: PathBuf,
        /// Feed (item ID of an item of kind `feed`).
        feed: String,
        /// `news`, `devlog`, `patch_notes`, `event`, `sale`.
        #[arg(long = "type", default_value = "news")]
        kind: String,
        /// Title (at most 120 characters).
        #[arg(long)]
        title: String,
        /// Text as a Markdown file.
        #[arg(long)]
        body: Option<PathBuf>,
        /// One line (otherwise the first paragraph).
        #[arg(long, default_value = "")]
        summary: String,
        /// ID (otherwise from the title).
        #[arg(long, default_value = "")]
        id: String,
        /// Affected item.
        #[arg(long)]
        item: Option<String>,
        /// Release `seq` (patch notes).
        #[arg(long)]
        release: Option<u64>,
        /// `none`, `list` (Standard), `alert`.
        #[arg(long, default_value = "list")]
        notify: String,
        /// Cover image (PNG, JPEG, WebP).
        #[arg(long)]
        cover: Option<String>,
        /// Alternative text of the cover image.
        #[arg(long)]
        alt: Option<String>,
        /// Start (event).
        #[arg(long)]
        starts_at: Option<String>,
        /// End (sale, event).
        #[arg(long)]
        ends_at: Option<String>,
        /// Pin to the top.
        #[arg(long)]
        pinned: bool,
    },
    /// Posts of a feed.
    List {
        /// Project folder.
        dir: PathBuf,
        /// Feed.
        feed: String,
    },
    /// Remove a post.
    Remove {
        /// Project folder.
        dir: PathBuf,
        /// Feed.
        feed: String,
        /// Post.
        post: String,
    },
}

#[derive(Debug, Subcommand)]
enum FeedbackCmd {
    /// Turn ratings on or off and choose the scale.
    Config {
        /// Project folder.
        dir: PathBuf,
        /// `binary`, `stars`, `points`, `off`.
        #[arg(long)]
        scale: String,
        /// With `points`: tenths.
        #[arg(long)]
        tenths: bool,
        /// Only accounts with an entitlement to the item (`who: owners`).
        #[arg(long)]
        owners_only: bool,
        /// How authenticity is ensured: `owners`, `accounts`, `none`.
        #[arg(long)]
        verification: Option<String>,
        /// Rules (`https`).
        #[arg(long)]
        rules_url: Option<String>,
    },
    /// Show the block.
    Show {
        /// Project folder.
        dir: PathBuf,
    },
}

#[derive(Debug, clap::Args)]
struct AdminConn {
    /// Base URL `{admin}` of the server (or FSIP_ADMIN_URL).
    #[arg(long, env = "FSIP_ADMIN_URL")]
    server: String,
    /// Admin key (or FSIP_ADMIN_KEY).
    #[arg(long, env = "FSIP_ADMIN_KEY")]
    key: PathBuf,
}

#[derive(Debug, Subcommand)]
enum CodesCmd {
    /// Create a batch; prints the codes (or links, CSV) once.
    Create {
        #[command(flatten)]
        conn: AdminConn,
        /// Item (repeatable).
        #[arg(long = "item", required = true)]
        items: Vec<String>,
        /// Number of codes (1–1000).
        #[arg(long, default_value_t = 1)]
        count: u32,
        /// Redemptions per code (different accounts).
        #[arg(long, default_value_t = 1)]
        uses: u32,
        /// Label.
        #[arg(long, default_value = "")]
        label: String,
        /// Redeemable from (RFC 3339 or YYYY-MM-DD).
        #[arg(long)]
        redeem_from: Option<String>,
        /// Redeemable until.
        #[arg(long)]
        redeem_until: Option<String>,
        /// Access until.
        #[arg(long)]
        valid_until: Option<String>,
        /// Access for this many days from redemption.
        #[arg(long)]
        valid_days: Option<u32>,
        /// Require a passphrase from FSIP_CODE_PASSPHRASE.
        #[arg(long, conflicts_with = "generate_passphrase")]
        passphrase: bool,
        /// Generate a passphrase of five words (printed once).
        #[arg(long)]
        generate_passphrase: bool,
        /// Output as CSV (`code,link`) for a shop.
        #[arg(long, conflicts_with = "links")]
        csv: bool,
        /// Print links `fsip://…/unlock#c1.…` instead of codes.
        #[arg(long)]
        links: bool,
    },
    /// Batches with counters (never the codes).
    List {
        #[command(flatten)]
        conn: AdminConn,
        /// Als JSON.
        #[arg(long)]
        json: bool,
    },
    /// Withdraw a batch or a single code.
    Revoke {
        #[command(flatten)]
        conn: AdminConn,
        /// Batch ID (`rb_…`).
        batch: String,
        /// Only this code.
        #[arg(long)]
        code: Option<String>,
        /// Also end the entitlements granted with it.
        #[arg(long)]
        end_rights: bool,
    },
}

fn day_end(v: Option<String>) -> Option<String> {
    v.map(|d| {
        if d.len() == 10 {
            format!("{d}T23:59:59Z")
        } else {
            d
        }
    })
}

#[derive(Debug, Subcommand)]
enum AdminCmd {
    /// Create a new admin key (sealed; passphrase FSIP_PASSPHRASE_ADMIN).
    Keygen {
        /// Target file.
        #[arg(long)]
        out: PathBuf,
    },
    /// Register with the server using a pairing code (`fsip-serverd admin pair`).
    Pair {
        /// Base address `{admin}`.
        #[arg(long)]
        server: String,
        /// Admin key.
        #[arg(long)]
        key: PathBuf,
        /// Pairing code.
        #[arg(long)]
        code: String,
        /// Display name (e.g. "CI").
        #[arg(long, default_value = "fsip")]
        name: String,
    },
    /// Show role, versions and online keys of the server.
    Info {
        /// Base address `{admin}`.
        #[arg(long, env = "FSIP_ADMIN_URL")]
        server: String,
        /// Admin key.
        #[arg(long, env = "FSIP_ADMIN_KEY")]
        key: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum LicenseCmd {
    /// Create or import license keys and add them to the manifests.
    Add {
        /// Item.
        #[arg(long)]
        item: String,
        /// Number of keys to create.
        #[arg(long, default_value_t = 0)]
        count: usize,
        /// Given key (e.g. from the merchant of record), repeatable.
        #[arg(long = "key")]
        keys: Vec<String>,
        /// Publisher key (required for delegated items).
        #[arg(long = "publisher-key")]
        publisher_keys: Vec<PathBuf>,
    },
    /// Show license keys.
    List {
        /// Item.
        #[arg(long)]
        item: String,
    },
}

#[derive(Debug, Args)]
struct VerifyArgs {
    /// https://… (server), folder (published) or .fsipbundle file.
    target: String,
    /// Expected server ID (sha256:…).
    #[arg(long)]
    server_id: Option<String>,
    /// Origin for folders (default: first entry of the root).
    #[arg(long)]
    origin: Option<String>,
    /// Fetch and check all chunks (always for folders and bundles).
    #[arg(long)]
    chunks: bool,
    /// Maximum age of a bundle in days (policy bundle_max_age_days).
    #[arg(long)]
    max_age_days: Option<u32>,
}

fn passphrases(no_prompt: bool) -> Passphrases {
    Passphrases::new(!no_prompt && std::io::stdin().is_terminal())
}

fn item(s: &str) -> Result<ItemId> {
    parse_item_id(s)
}

fn parse_fanout(s: &str) -> Result<Vec<u32>> {
    if s == "flat" || s.is_empty() {
        return Ok(Vec::new());
    }
    s.split(',')
        .map(|p| {
            p.trim().parse().map_err(|_| {
                CliError::Usage(format!(
                    "--fanout {s}: numbers separated by commas, or flat"
                ))
            })
        })
        .collect()
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

/// Runs the command line.
pub fn run(cli: Cli) -> Result<ExitCode> {
    let mut pw = passphrases(cli.no_prompt);
    let open = |dir: &Path| Project::open(dir);
    match cli.cmd {
        Cmd::Init(a) => {
            let opts = init::InitOptions {
                name: a.name,
                origins: a.origins,
                publisher: a.publisher,
                homepage: a.homepage,
                root_keys: a.root_keys,
                root_threshold: a.root_threshold,
                kdf: KdfParams {
                    m_cost_kib: a.kdf_memory_kib,
                    t_cost: a.kdf_iterations,
                    p_cost: 1,
                },
                fanout: parse_fanout(&a.fanout)?,
            };
            let r = init::run(&a.dir, &opts, &mut pw)?;
            print!("{}", init::describe(&r));
        }
        Cmd::Add(a) => {
            let p = open(&cli.project)?;
            let o = add::AddOptions {
                item: item(&a.item)?,
                kind: a.kind,
                name: a.name,
                summary: a.summary,
                description: a.description,
                icon: a.icon,
                access: a.access,
                publisher: a.publisher,
                developer: a.developer,
                categories: a.categories,
                tags: a.tags,
                external_purchase_url: a.external_purchase_url,
                age_ratings: a.age_ratings,
                rating_badges: a
                    .rating_badges
                    .iter()
                    .map(|s| split_pair(s, "--rating-badge").map(|(k, v)| (k, v.into())))
                    .collect::<std::result::Result<_, _>>()?,
                rating_badge_alts: a
                    .rating_badge_alts
                    .iter()
                    .map(|s| split_pair(s, "--rating-badge-alt"))
                    .collect::<std::result::Result<_, _>>()?,
                markets: a
                    .markets
                    .as_deref()
                    .map(|m| {
                        if m.trim() == "*" {
                            Ok(Vec::new())
                        } else {
                            fsip_protocol::markets::parse_list(m).ok_or_else(|| {
                                CliError::Usage(format!(
                                    "--markets {m:?}: country codes (DE, AT), EU or *"
                                ))
                            })
                        }
                    })
                    .transpose()?,
                media: if a.images.is_empty() {
                    None
                } else {
                    Some(
                        a.images
                            .iter()
                            .map(|s| split_pair(s, "--image").map(|(k, v)| (k.into(), v)))
                            .collect::<std::result::Result<_, _>>()?,
                    )
                },
                age_ratings_value: None,
                price_gross: a.price.as_deref().map(parse_price).transpose()?,
                offers: None,
                relations: add::RelationEdit {
                    extends: a
                        .extends
                        .as_deref()
                        .map(|s| {
                            if s.trim().eq_ignore_ascii_case("none") {
                                Ok(None)
                            } else {
                                parse_item_id(s.trim()).map(Some)
                            }
                        })
                        .transpose()?,
                    target_dir: a.target_dir.map(Some),
                    companion_of: id_list(a.companion_of.as_deref())?,
                    related: id_list(a.related.as_deref())?,
                    contains: id_list(a.contains.as_deref())?,
                },
            };
            let created = add::run(&p, &o)?;
            println!(
                "{} {}",
                if created { "Created:" } else { "Updated:" },
                o.item
            );
        }
        Cmd::Release(a) => {
            let p = open(&cli.project)?;
            let o = release::ReleaseOptions {
                item: item(&a.item)?,
                channel: a.channel,
                version: a.version,
                os: a.os,
                arch: a.arch,
                min_os: a.min_os,
                build_dir: a.build_dir,
                changelog: a.changelog,
                changelog_category: a.changelog_category,
                update_policy: a.update_policy,
                protected: a.protected,
                rollout: a.rollout,
                launch: a.launch,
                launch_args: a.launch_args,
                shortcut: a.shortcut,
                publisher_keys: a.publisher_keys,
                components: a.components,
            };
            let r = release::run(&p, &o, &mut pw)?;
            for c in &r.unmatched_components {
                eprintln!("Note: component {c}: no file matches its rules");
            }
            println!(
                "{} seq {} ({}/{}): manifest {}\n  {} bytes, {} new chunks ({} bytes), {} reused{}",
                o.item,
                r.seq,
                o.os,
                o.arch,
                r.manifest,
                r.size,
                r.new_chunks,
                r.new_bytes,
                r.reused_chunks,
                r.new_epoch
                    .map(|e| format!(", new key epoch {e}"))
                    .unwrap_or_default()
            );
        }
        Cmd::Publish {
            dir,
            out,
            prune,
            force_snapshot,
            look,
        } => {
            let p = open(&dir)?;
            let r = publish::run(
                &p,
                &out,
                PublishOptions {
                    prune,
                    force_snapshot,
                    look: look == "on",
                },
                &mut pw,
            )?;
            print!("{}", publish::describe(&r));
        }
        Cmd::Look { cmd } => return look_cmd(cmd),
        Cmd::Layout {
            cmd: LayoutCmd::SetStart { item: start, none },
        } => {
            let mut p = open(&cli.project)?;
            let start = match (start, none) {
                (Some(s), false) => {
                    let id = item(&s)?;
                    if !p.item_path(&id).exists() {
                        return Err(CliError::Usage(format!("{id} does not exist (fsip add)")));
                    }
                    Some(id.to_string())
                }
                (None, true) => None,
                _ => return Err(CliError::Usage("--item <ID> or --none".into())),
            };
            let layout_path = p.path("layout.json");
            if let Some(mut l) =
                fsip_cli::fsutil::read_json_opt::<fsip_protocol::Layout>(&layout_path)?
            {
                l.start = start.clone().map(|id| fsip_protocol::layout::StartRef {
                    to: "item".into(),
                    id,
                });
                fsip_cli::fsutil::write_json_pretty(&layout_path, &l)?;
            }
            p.config.look.start_item = start.clone();
            p.config.save(&p.path(Project::CONFIG))?;
            println!(
                "Start view: {}",
                start.as_deref().unwrap_or("the store's start page")
            );
        }
        Cmd::Renew { dir, out, snapshot } => {
            let p = open(&dir)?;
            let r = renew::run(&p, &out, snapshot, &mut pw)?;
            println!(
                "Timestamp v{} valid until {}; snapshot {} (valid until {})",
                r.timestamp_version,
                r.timestamp_expires,
                if r.new_snapshot { "neu" } else { "unchanged" },
                r.snapshot_expires
            );
            for w in r.warnings {
                println!("Note: {w}");
            }
        }
        Cmd::Keys { cmd } => {
            let mut p = open(&cli.project)?;
            match cmd {
                KeysCmd::List => print!("{}", keys::list(&p)?),
                KeysCmd::TrustServer { server, key } => {
                    let k = fsip_cli::push::open_key(&key, &mut pw)?;
                    let rt = runtime()?;
                    let info = rt.block_on(async {
                        let c = fsip_admin::client::AdminClient::connect(&server, k).await?;
                        c.info().await
                    })?;
                    fsip_cli::push::check_server(&p, &info).or_else(|e| match &info.server_id {
                        None => Ok(()),
                        Some(_) => Err(e),
                    })?;
                    if info.online.is_empty() {
                        return Err(CliError::Usage(
                            "the server has no online key ([admin] timestamp_key_file)".into(),
                        ));
                    }
                    for line in fsip_cli::push::trust_server_keys(&mut p, &info, &mut pw)? {
                        println!("added: {line}");
                    }
                    println!("[online] set in fsip.toml; now run `fsip push`.");
                }
                KeysCmd::Export {
                    role,
                    content,
                    out,
                    plain,
                } => {
                    let form = if plain {
                        export::ExportForm::Plain
                    } else {
                        export::ExportForm::Sealed
                    };
                    match (role, content) {
                        (Some(role), _) => {
                            let id = export::role_key(&p, &role, &out, form, &mut pw)?;
                            println!("{role} ({id}) → {}", out.display());
                        }
                        (None, Some(i)) => {
                            let n = export::content_keys(&p, &item(&i)?, &out, form, &mut pw)?;
                            println!("{i}: {n} content keys → {}", out.display());
                        }
                        (None, None) => {
                            return Err(CliError::Usage("pass --role or --content".into()));
                        }
                    }
                    if !plain {
                        println!(
                            "Provide the passphrase for fsip-serverd via FSIP_SERVERD_PASSPHRASE."
                        );
                    }
                }
                KeysCmd::Rotate { role, out } => {
                    let r = keys::rotate(&p, &role, &mut pw)?;
                    println!(
                        "{}: {} → {} (root v{})",
                        r.role,
                        r.old
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(","),
                        r.new
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(","),
                        r.root_version
                    );
                    match out {
                        Some(out) => {
                            let p = open(&cli.project)?;
                            let rep = publish::run(
                                &p,
                                &out,
                                PublishOptions {
                                    prune: false,
                                    force_snapshot: false,
                                    look: true,
                                },
                                &mut pw,
                            )?;
                            print!("{}", publish::describe(&rep));
                        }
                        None => println!("Now run `fsip publish`."),
                    }
                }
            }
        }
        Cmd::Delegate { cmd } => {
            let p = open(&cli.project)?;
            match cmd {
                DelegateCmd::Keygen { out } => {
                    let (id, public) = delegate::keygen(&out, p.config.keys.kdf, &mut pw)?;
                    println!("Publisher key {id}\nPublic: {public}");
                    println!("Give the operator only the public key.");
                }
                DelegateCmd::Add {
                    name,
                    keys,
                    items,
                    threshold,
                } => {
                    let spec = delegate::DelegationSpec {
                        name: name.clone(),
                        keys: keys
                            .iter()
                            .map(|k| delegate::parse_public_key(k))
                            .collect::<Result<_>>()?,
                        threshold,
                        items: items.iter().map(|s| item(s)).collect::<Result<_>>()?,
                    };
                    let v = delegate::add(&p, &spec, &mut pw)?;
                    println!(
                        "Delegation {name}: root v{v}; now create releases with --publisher-key and run `fsip publish`."
                    );
                }
                DelegateCmd::Remove { name } => {
                    let v = delegate::remove(&p, &name, &mut pw)?;
                    println!("Delegation {name} removed: root v{v}; now run `fsip publish`.");
                }
                DelegateCmd::List => print!("{}", delegate::list(&p)?),
            }
        }
        Cmd::License { cmd } => {
            let p = open(&cli.project)?;
            match cmd {
                LicenseCmd::Add {
                    item: i,
                    count,
                    keys,
                    publisher_keys,
                } => {
                    for k in license::add(&p, &item(&i)?, count, &keys, &publisher_keys, &mut pw)? {
                        println!("{k}");
                    }
                    eprintln!("Manifests updated; now run `fsip publish`.");
                }
                LicenseCmd::List { item: i } => {
                    for k in license::list(&p, &item(&i)?, &mut pw)? {
                        println!("{k}");
                    }
                }
            }
        }
        Cmd::Revoke { item: i, seq } => {
            let p = open(&cli.project)?;
            revoke::run(&p, &item(&i)?, seq)?;
            println!("seq {seq} blocked; now run `fsip publish`.");
        }
        Cmd::Verify(a) => return verify(a),
        Cmd::Profile { cmd } => {
            use fsip_cli::commands::legal as lg;
            let out = match cmd {
                ProfileCmd::List => lg::profile_list()?,
                ProfileCmd::Show { code } => lg::profile_show(&code)? + "\n",
                ProfileCmd::Verify { dir, keys } => lg::profile_verify(dir.as_deref(), &keys)?,
                ProfileCmd::Sign {
                    dir,
                    key_file,
                    bundle,
                    publisher,
                } => lg::profile_sign(&dir, &key_file, &bundle, &publisher)?,
            };
            print!("{out}");
        }
        Cmd::Legal {
            cmd:
                LegalCmd::Check {
                    country,
                    when,
                    json,
                },
        } => {
            let p = open(&cli.project)?;
            let r = fsip_cli::commands::legal::legal_check(&p, &country, &when)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&r)
                        .map_err(fsip_cli::error::json_err("report"))?
                );
            } else {
                print!("{}", fsip_cli::commands::legal::describe(&r));
            }
            if r.errors > 0 {
                return Ok(ExitCode::from(1));
            }
        }
        Cmd::Markets { cmd } => {
            let p = open(&cli.project)?;
            let out = match cmd {
                MarketsCmd::Enable {
                    code,
                    acknowledge,
                    name,
                } => fsip_cli::commands::legal::markets_enable(
                    &p,
                    &code,
                    acknowledge,
                    name.as_deref(),
                )?,
                MarketsCmd::Exclude { code } => {
                    fsip_cli::commands::legal::markets_exclude(&p, &code)?
                }
            };
            print!("{out}");
        }
        Cmd::Bundle {
            dir,
            out,
            items,
            all_releases,
        } => {
            let opts = bundle::BundleOptions {
                items: items.iter().map(|s| item(s)).collect::<Result<_>>()?,
                all_releases,
            };
            let r = runtime()?.block_on(bundle::create(&dir, &out, &opts))?;
            println!(
                "{}: {} files, {} bytes, items {}",
                out.display(),
                r.files,
                r.bytes,
                r.items.join(", ")
            );
        }
        Cmd::Push {
            dir,
            server,
            key,
            out,
            dry_run,
        } => {
            let p = open(&dir)?;
            let k = fsip_cli::push::open_key(&key, &mut pw)?;
            let rt = runtime()?;
            let o = rt.block_on(async {
                let c = Arc::new(fsip_admin::client::AdminClient::connect(&server, k).await?);
                fsip_cli::push::push(
                    &p,
                    c,
                    fsip_cli::push::PushOptions {
                        out,
                        dry_run,
                        progress: None,
                    },
                    &mut pw,
                )
                .await
            })?;
            let r = &o.remote;
            println!(
                "{} of {} chunks new, {} files uploaded ({} bytes), {} already present",
                r.uploaded_chunks, r.all_chunks, r.uploaded, r.bytes, r.skipped
            );
            let v = &r.publish.versions;
            println!(
                "{}: snapshot v{}, timestamp v{}{}, root v{}; {} items, {} manifests, {} chunks checked",
                if dry_run { "Checked" } else { "Published" },
                v.snapshot,
                v.timestamp,
                if r.publish.timestamp_by_server {
                    " (signed by the server)"
                } else {
                    ""
                },
                v.root,
                r.publish.items,
                r.publish.manifests,
                r.publish.chunks
            );
            for w in &r.publish.warnings {
                println!("Note: {w}");
            }
        }
        Cmd::Space { cmd } => {
            use fsip_cli::access;
            match cmd {
                SpaceCmd::Create {
                    dir,
                    name,
                    title,
                    tier,
                } => {
                    let p = open(&dir)?;
                    let tier = match tier.as_str() {
                        "static" => access::Tier::Static,
                        "server" => access::Tier::Server,
                        _ => return Err(CliError::Usage("--tier static|server".into())),
                    };
                    let r = access::create(&p, &name, &title, tier, &mut pw)?;
                    println!("{} {}", r.name, r.id);
                    if tier == access::Tier::Static {
                        eprintln!(
                            "Note: level \"static\": no per-person revocation, passphrases can be guessed offline. Recommended: --tier server."
                        );
                    }
                }
                SpaceCmd::List { dir } => {
                    let p = open(&dir)?;
                    let f = access::AccessFile::load(&p)?;
                    for sp in &f.spaces {
                        println!(
                            "{}\t{}\t{:?}\tepoch {}\t{} items",
                            sp.name,
                            sp.id,
                            sp.tier,
                            sp.epoch,
                            sp.items.len()
                        );
                        for l in &sp.links {
                            let state = if l.revoked { "withdrawn" } else { "active" };
                            println!("  {}\t{}\t{}", l.locator, state, l.label);
                        }
                    }
                }
                SpaceCmd::Add {
                    dir,
                    name,
                    item: it,
                } => {
                    let p = open(&dir)?;
                    access::place(&p, &item(&it)?, Some(&name))?;
                }
                SpaceCmd::Remove { dir, item: it } => {
                    let p = open(&dir)?;
                    access::place(&p, &item(&it)?, None)?;
                }
                SpaceCmd::Link {
                    dir,
                    name,
                    host,
                    label,
                    passphrase,
                    generate_passphrase,
                    not_after,
                    open: target,
                } => {
                    let p = open(&dir)?;
                    let host = match host {
                        Some(h) => h,
                        None => p.config.server.origins.first().cloned().ok_or_else(|| {
                            CliError::Usage("--host missing (no origins in the project)".into())
                        })?,
                    };
                    let not_after = not_after
                        .map(|t| {
                            t.parse::<fsip_protocol::UtcTime>()
                                .map_err(|_| CliError::Usage("--not-after: RFC 3339".into()))
                        })
                        .transpose()?;
                    let target = target.map(|t| item(&t)).transpose()?;
                    let l = access::new_link(
                        &p,
                        &name,
                        &host,
                        &label,
                        passphrase.as_deref(),
                        generate_passphrase,
                        not_after,
                        target,
                        &mut pw,
                    )?;
                    // Secrets only to standard output, never to logs.
                    println!("{}", l.link.as_str());
                    if let Some(pp) = &l.passphrase {
                        println!("{}", pp.as_str());
                        eprintln!(
                            "Send the passphrase separately from the link. Anyone with the link can guess offline as often as they like."
                        );
                    }
                    eprintln!(
                        "Locator {}; the link file is created with `fsip publish`.",
                        l.locator
                    );
                }
                SpaceCmd::Unlink {
                    dir,
                    locator,
                    rotate,
                } => {
                    let p = open(&dir)?;
                    let name = access::revoke_link(&p, &locator, rotate, &mut pw)?;
                    eprintln!(
                        "Link withdrawn ({name}). Whoever could already open the area keeps what they know, but not new files after an epoch change."
                    );
                }
                SpaceCmd::Rotate { dir, name } => {
                    let p = open(&dir)?;
                    let e = access::rotate(&p, &name, &mut pw)?;
                    println!("Epoche {e}");
                }
            }
        }
        Cmd::Members { cmd } => {
            let (dir, it, to) = match cmd {
                MembersCmd::Add { dir, item: it } => {
                    (dir, it, Some(fsip_protocol::spaces::MEMBERS))
                }
                MembersCmd::Remove { dir, item: it } => (dir, it, None),
            };
            let p = open(&dir)?;
            fsip_cli::access::place(&p, &item(&it)?, to)?;
        }
        Cmd::Post { cmd } => match cmd {
            PostCmd::Add {
                dir,
                feed,
                kind,
                title,
                body,
                summary,
                id,
                item,
                release,
                notify,
                cover,
                alt,
                starts_at,
                ends_at,
                pinned,
            } => {
                let p = open(&dir)?;
                let feed = fsip_cli::news::feed_item(&p, &feed)?;
                let body = match body {
                    Some(b) => std::fs::read_to_string(&b).map_err(|source| {
                        fsip_cli::error::CliError::Io {
                            path: b.clone(),
                            source,
                        }
                    })?,
                    None => String::new(),
                };
                let x = fsip_cli::news::add_post(
                    &p,
                    &feed,
                    &fsip_cli::news::NewPost {
                        id,
                        kind,
                        title,
                        summary,
                        body,
                        item,
                        release,
                        notify: Some(notify),
                        cover,
                        cover_alt: alt,
                        starts_at,
                        ends_at,
                        pinned,
                        lang: None,
                    },
                    fsip_protocol::UtcTime::now_system(),
                )?;
                println!(
                    "posts/{feed}/{} saved (publish with `fsip publish`)",
                    x.head.id
                );
            }
            PostCmd::List { dir, feed } => {
                let p = open(&dir)?;
                let feed = fsip_cli::news::feed_item(&p, &feed)?;
                for x in fsip_cli::news::ordered(&fsip_cli::news::load(&p, &feed)?.posts) {
                    let title = match &x.head.title {
                        fsip_protocol::LocalizedText::Plain(t) => t.clone(),
                        fsip_protocol::LocalizedText::Map(m) => {
                            m.values().next().cloned().unwrap_or_default()
                        }
                    };
                    println!(
                        "{}\t{}\t{}\t{}",
                        x.head.published_at,
                        x.head.kind.as_str(),
                        x.head.id,
                        title
                    );
                }
            }
            PostCmd::Remove { dir, feed, post } => {
                let p = open(&dir)?;
                let feed = fsip_cli::news::feed_item(&p, &feed)?;
                if fsip_cli::news::remove_post(&p, &feed, &post)? {
                    println!("posts/{feed}/{post} removed");
                } else {
                    return Err(fsip_cli::error::CliError::Usage(format!(
                        "post {post} does not exist"
                    )));
                }
            }
        },
        Cmd::Feedback { cmd } => match cmd {
            FeedbackCmd::Config {
                dir,
                scale,
                tenths,
                owners_only,
                verification,
                rules_url,
            } => {
                let p = open(&dir)?;
                if scale == "off" {
                    fsip_cli::feedback::save(&p, None)?;
                    println!("Ratings off");
                } else {
                    let method = verification.unwrap_or_else(|| {
                        if owners_only {
                            "owners".into()
                        } else {
                            "accounts".into()
                        }
                    });
                    let f: fsip_protocol::feedback::FeedbackManifest = serde_json::from_value(serde_json::json!({
                        "rating": {"scale": scale, "decimals": (tenths && scale == "points").then_some(1)},
                        "who": if owners_only { "owners" } else { "accounts" },
                        "verification": {"method": method},
                        "rules_url": rules_url,
                    }))
                    .map_err(|e| fsip_cli::error::CliError::Usage(format!("scale: {e}")))?;
                    f.validate()
                        .map_err(|e| fsip_cli::error::CliError::Usage(e.to_string()))?;
                    fsip_cli::feedback::save(&p, Some(&f))?;
                    println!("Ratings: {scale} (feedback.json; publish with `fsip publish`)");
                }
            }
            FeedbackCmd::Show { dir } => {
                let p = open(&dir)?;
                match fsip_cli::feedback::load(&p)? {
                    Some(f) => println!(
                        "{}",
                        serde_json::to_string_pretty(&f)
                            .map_err(|e| fsip_cli::error::CliError::Usage(e.to_string()))?
                    ),
                    None => println!("Ratings off"),
                }
            }
        },
        Cmd::Codes { cmd } => {
            let rt = runtime()?;
            match cmd {
                CodesCmd::Create {
                    conn,
                    items,
                    count,
                    uses,
                    label,
                    redeem_from,
                    redeem_until,
                    valid_until,
                    valid_days,
                    passphrase,
                    generate_passphrase,
                    csv,
                    links,
                } => {
                    let pass = if generate_passphrase {
                        Some(fsip_admin::words::passphrase(5))
                    } else if passphrase {
                        Some(std::env::var("FSIP_CODE_PASSPHRASE").map_err(|_| {
                            fsip_cli::error::CliError::Usage(
                                "--passphrase: FSIP_CODE_PASSPHRASE missing".into(),
                            )
                        })?)
                    } else {
                        None
                    };
                    let k = fsip_cli::push::open_key(&conn.key, &mut pw)?;
                    let mut req = fsip_admin::proto::RedeemCodesRequest::simple(&items[0], count);
                    req.grants = Some(fsip_admin::proto::CodeGrants {
                        items: items
                            .iter()
                            .map(|i| fsip_admin::proto::CodeItemGrant {
                                item: i.clone(),
                                grant: vec!["download".into()],
                            })
                            .collect(),
                        spaces: Vec::new(),
                    });
                    req.label = label;
                    req.max_redemptions = uses;
                    req.redeem_from =
                        day_end(redeem_from).map(|d| d.replace("T23:59:59Z", "T00:00:00Z"));
                    req.redeem_until = day_end(redeem_until);
                    req.valid_until = day_end(valid_until);
                    req.valid_for_days = valid_days;
                    req.passphrase = pass.clone();
                    let (r, info) = rt.block_on(async {
                        let c = fsip_admin::client::AdminClient::connect(&conn.server, k).await?;
                        let r = c.redeem_codes(&req).await?;
                        let info = if csv || links {
                            Some(c.info().await?)
                        } else {
                            None
                        };
                        Ok::<_, fsip_admin::client::ClientError>((r, info))
                    })?;
                    let link = |code: &str| {
                        info.as_ref().and_then(|i| {
                            fsip_admin::words::code_link(
                                &i.public_url,
                                i.server_id.as_deref(),
                                code,
                            )
                        })
                    };
                    let mut out = String::new();
                    if csv {
                        out.push_str("code,link\n");
                    }
                    for c in &r.codes {
                        if csv {
                            out.push_str(&format!("{c},{}\n", link(c).unwrap_or_default()));
                        } else if links {
                            out.push_str(&link(c).unwrap_or_else(|| c.clone()));
                            out.push('\n');
                        } else {
                            out.push_str(c);
                            out.push('\n');
                        }
                    }
                    print!("{out}");
                    eprintln!("Batch {} ({} codes)", r.batch, r.codes.len());
                    if generate_passphrase {
                        if let Some(p) = pass {
                            eprintln!("Passphrase (share separately): {p}");
                        }
                    }
                }
                CodesCmd::List { conn, json } => {
                    let k = fsip_cli::push::open_key(&conn.key, &mut pw)?;
                    let l = rt.block_on(async {
                        let c = fsip_admin::client::AdminClient::connect(&conn.server, k).await?;
                        c.redeem_batches().await
                    })?;
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&l.batches)
                                .map_err(|e| fsip_cli::error::CliError::Usage(e.to_string()))?
                        );
                    } else {
                        for b in &l.batches {
                            println!(
                                "{}\t{}\t{}\t{} of {}\t{}{}",
                                b.id,
                                b.state,
                                if b.label.is_empty() { "-" } else { &b.label },
                                b.redemptions,
                                b.count * b.max_redemptions,
                                b.items
                                    .iter()
                                    .map(|g| g.item.as_str())
                                    .collect::<Vec<_>>()
                                    .join(","),
                                if b.passphrase { "\tPassphrase" } else { "" }
                            );
                        }
                    }
                }
                CodesCmd::Revoke {
                    conn,
                    batch,
                    code,
                    end_rights,
                } => {
                    let k = fsip_cli::push::open_key(&conn.key, &mut pw)?;
                    let r = rt.block_on(async {
                        let c = fsip_admin::client::AdminClient::connect(&conn.server, k).await?;
                        c.redeem_revoke(
                            &batch,
                            &fsip_admin::proto::RedeemRevokeRequest { end_rights, code },
                        )
                        .await
                    })?;
                    println!(
                        "Withdrawn. {} holders, {} entitlements ended.",
                        r.holders, r.ended
                    );
                }
            }
        }
        Cmd::Admin { cmd } => match cmd {
            AdminCmd::Keygen { out } => {
                let k = fsip_cli::push::keygen(
                    &out,
                    &mut pw,
                    fsip_cli::keystore::KdfParams::default(),
                )?;
                println!(
                    "{} → {}\nPublic: {}",
                    k.key_id(),
                    out.display(),
                    fsip_admin::sig::public_b64(&k)
                );
            }
            AdminCmd::Pair {
                server,
                key,
                code,
                name,
            } => {
                let k = fsip_cli::push::open_key(&key, &mut pw)?;
                let rt = runtime()?;
                let (_, r) = rt.block_on(fsip_admin::client::AdminClient::pair(
                    &server, k, &code, &name,
                ))?;
                println!(
                    "Paired as {} (role {}){}",
                    r.key_id,
                    r.role.as_str(),
                    r.server_id
                        .map(|i| format!(", Server-ID {i}"))
                        .unwrap_or_else(|| ", server has no state yet".into())
                );
            }
            AdminCmd::Info { server, key } => {
                let k = fsip_cli::push::open_key(&key, &mut pw)?;
                let rt = runtime()?;
                let i = rt.block_on(async {
                    let c = fsip_admin::client::AdminClient::connect(&server, k).await?;
                    c.info().await
                })?;
                println!(
                    "{}\nServer ID {}\nRole {}\nRoot v{}, snapshot v{}, timestamp v{} (until {}), fsip.json v{}",
                    i.public_url,
                    i.server_id.as_deref().unwrap_or("(none yet)"),
                    i.role.as_str(),
                    i.versions.root,
                    i.versions.snapshot,
                    i.versions.timestamp,
                    i.versions.timestamp_expires.as_deref().unwrap_or("-"),
                    i.versions.manifest
                );
                for o in &i.online {
                    println!(
                        "Online key {} {}{}",
                        o.role,
                        o.key_id,
                        if o.in_root {
                            " (in the root)"
                        } else {
                            " (not yet in the root: `fsip keys trust-server`)"
                        }
                    );
                }
            }
        },
        Cmd::Serve { dir, port, bind } => {
            let listener = TcpListener::bind((bind.as_str(), port))?;
            println!(
                "fsip serve: http://{}/ → {} (Ctrl+C stops)",
                listener.local_addr()?,
                dir.display()
            );
            fsip_cli::serve::serve(listener, dir, Arc::new(AtomicBool::new(false)))?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn verify(a: VerifyArgs) -> Result<ExitCode> {
    let rt = runtime()?;
    let expected = a
        .server_id
        .as_deref()
        .map(|s| {
            s.parse::<ServerId>()
                .map_err(|_| CliError::Usage(format!("--server-id {s}: expected sha256:<hex>")))
        })
        .transpose()?;
    let path = Path::new(&a.target);
    let report = if a.target.starts_with("https://") || a.target.starts_with("http://") {
        let fetcher = fsip_delivery::http::ReqwestFetcher::new("fsip-cli/0.1")?;
        let opts = VerifyOptions {
            expected_server_id: expected,
            check_chunks: a.chunks,
            partial: false,
            known_chunks: None,
        };
        rt.block_on(inspect::run(
            &fetcher,
            a.target.trim_end_matches('/'),
            fsip_trust::SystemClock,
            &opts,
        ))?
    } else if path.is_file() {
        rt.block_on(bundle::verify(path, a.max_age_days, UtcTime::now_system()))?
    } else {
        let origin = match a.origin {
            Some(o) => o,
            None => inspect::dir::origin_of_dir(path)?,
        };
        let fetcher = DirFetcher::new(&origin, path);
        let opts = VerifyOptions {
            expected_server_id: expected,
            check_chunks: true,
            partial: false,
            known_chunks: None,
        };
        rt.block_on(inspect::run(
            &fetcher,
            &origin,
            fsip_trust::SystemClock,
            &opts,
        ))?
    };
    print!("{}", report.render());
    Ok(if report.errors.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    })
}

/// Reads look.json (or `--file`, otherwise the template from `[look]`).
fn look_doc(dir: &Path, file: Option<&Path>) -> Result<(Project, serde_json::Value)> {
    let p = Project::open(dir)?;
    let doc = match file {
        Some(f) => {
            let b = std::fs::read(f).map_err(|e| CliError::Io {
                path: f.to_path_buf(),
                source: e,
            })?;
            serde_json::from_slice(&b)
                .map_err(fsip_cli::error::json_err(f.display().to_string()))?
        }
        None => fsip_cli::look::source(&p)?.ok_or_else(|| {
            CliError::Usage("no look.json and no template in [look] template".into())
        })?,
    };
    Ok((p, doc))
}

fn look_cmd(cmd: LookCmd) -> Result<ExitCode> {
    match cmd {
        LookCmd::Check { dir, file, json } => {
            let (p, doc) = look_doc(&dir, file.as_deref())?;
            let b = fsip_cli::look::check(&p, &doc, Some(UtcTime::now_system().unix()));
            if json {
                let out = serde_json::json!({"ok": !b.messages.iter().any(fsip_look::Message::is_error),
                                              "messages": b.messages, "budgets": b.budgets});
                println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
            } else {
                for m in &b.messages {
                    println!("{}", m.line());
                }
                let bb = &b.budgets;
                println!(
                    "{} files, {:.1} MB of 16 MB, {} layers, {} effects, {} motions",
                    bb.assets,
                    bb.bytes as f64 / 1_000_000.0,
                    bb.layers,
                    bb.effects,
                    bb.motions
                );
            }
            let errors = fsip_cli::look::errors(&b);
            if errors.is_empty() {
                if !json {
                    println!("look: ok");
                }
                Ok(ExitCode::SUCCESS)
            } else {
                Err(CliError::Consistency(errors))
            }
        }
        LookCmd::PreviewJson { dir, file, at } => {
            let (p, doc) = look_doc(&dir, file.as_deref())?;
            let now = match at {
                Some(t) => Some(fsip_look::check::parse_utc(&t).ok_or_else(|| {
                    CliError::Usage(format!("--at {t}: expected e.g. 2026-12-24T18:00:00Z"))
                })?),
                None => Some(UtcTime::now_system().unix()),
            };
            let b = fsip_cli::look::check(&p, &doc, now);
            let Some(r) = b.resolved.as_ref().filter(|_| !b.rejected) else {
                return Err(CliError::Consistency(fsip_cli::look::errors(&b)));
            };
            println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
            Ok(ExitCode::SUCCESS)
        }
        LookCmd::New {
            dir,
            template,
            force,
        } => {
            let p = Project::open(&dir)?;
            let path = p.path(fsip_cli::look::FILE);
            if path.exists() && !force {
                return Err(CliError::Usage(
                    "look.json already exists (--force overwrites)".into(),
                ));
            }
            let doc = fsip_cli::look::template(&p, &template)?;
            fsip_cli::fsutil::write_json_pretty(&path, &doc)?;
            println!("{} created from template {template}", path.display());
            Ok(ExitCode::SUCCESS)
        }
        LookCmd::Templates => {
            for n in fsip_look::templates::names() {
                println!("{n}");
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}
