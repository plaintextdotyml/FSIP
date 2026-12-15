# FSIP reference client

Status: Draft 2027-01. Tauri 2 with a Rust core and its own UI (HTML/CSS/JavaScript as ES modules, without a
framework and without a build step) for Windows, macOS and Linux. Built and tested on Linux; the Windows and
macOS parts compile behind `cfg`, but have not been tried on real systems yet.

## Architecture

```
apps/client/
├── core/          fsip-client-core  – core service (workspace member, no GUI dependencies)
├── src-tauri/     fsip-client       – Tauri app (separate workspace), commands + background services
└── ui/            UI (HTML/CSS/JS, no Node.js), only data from the core;
                   types.d.ts describes the data contract for editors
crates/
├── fsip-auth      OIDC code + PKCE, loopback, discovery, refresh rotation, DPoP, key storage
└── fsip-install   install vocabulary A7, executors per OS, journal, privileged helper `fsip-helper`
```

Parts according to C1:

| Part | Implementation | Privileges |
| --- | --- | --- |
| UI | `apps/client/ui`, WebView with a strict CSP (`default-src 'self'`, no `unsafe-inline`, no foreign connections) | User |
| Core | `fsip-client-core` in the Tauri app; keeps running as long as the app runs (background tasks for live notices, polling, process exit, auto-updates) | User |
| Install helper | `fsip-helper` (from `fsip-install`), started via `pkexec` / UAC / `osascript` only for admin steps | Admin |

### Core service (`fsip-client-core`)

| Module | Task |
| --- | --- |
| `net` | `Transport` trait; `HttpTransport` (reqwest/rustls, TLS ≥ 1.3, no redirects, `FSIP-Version`/`FSIP-Client`, DNS answers checked per zone against the zone rule); `PolicyFetcher` checks **every** address with `check_transport` + `check_reference`; `DirTransport` reads a store from a folder (tests, mirrors). |
| `db`, `scope` | SQLite (rusqlite, bundled): `servers` (server record including `ServerTrustState`, root, snapshot file list), `tofu`, `cache` (verified files by hash, key **server ID + scope + name**; scope `anonym` for the public tree, `konto:<hash of sub>` for personal data), `secret_names` (names of personal entries in the key store, so that signing out finds all of them), `library` (key **server ID + item ID**), `settings`. No secrets. Older databases are migrated when opened (old cache → `anonym`). |
| `servers` | First contact A4 (removing/re-adding see below) (fsip.json → `root/1` = server ID → root chain → manifest signature + `origins` → version negotiation → TOFU with the policy as an independent source); ping via `fsip.json` + `timestamp.json`; alarm on a root without a valid transition. **Root chain:** only a 404 on `root/{n+1}` means "no newer root"; 401, 403, 5xx and responses that are too large are the error `key_check` ("key check not possible"). The server gets the warning state `key_check`, and downloads (install, update, product page) are blocked until a sync or ping verifies the chain completely again. Network errors stay network errors (offline). **Transport rules:** if the client itself rejects an address (`http://` without permission, e.g. in a release build; zone rule, also after DNS resolution), that is `FetchError::NotAllowed` or the error code `transport_not_allowed` (parameter `reason`: `http` or `host`), never `key_check`. `ServerSummary.transport` and the badge `transport_not_allowed` ("HTTPS required") show this; downloads are blocked, and an old `key_check` warning state with this cause is cleared. |
| `connection` | **Store only while connected** (see below): `connect(id, Freshness)` loads the root chain and a fresh `timestamp.json` (If-None-Match, bytes always re-verified), verifies it (`verify_timestamp`) and syncs on a new snapshot (only if no other operation locks the server; otherwise the verified state stays); timeout 15 s. Errors: `NotConnected { reason, detail }` with `ConnectionFailure` (`network`, `timeout`, `server`, `signature`, `expired`, `key_check`, `policy`, `transport_not_allowed`, `host_not_allowed`, `other`; for the two transport reasons "Not connected" offers the way to "Servers" instead of "Reconnect") or `ServerAlarm`. Connection state per server in memory (`ServerSummary.connection`: `connected`/`connecting`/`unreachable`/`alarm`/`idle`/`unknown`, `last_connected`). **Connection model (change 2027-01-J1):** `enter_store(Some(id))` remembers the open store (Tauri: `store_view`, `product`; `store_leave` when leaving). Only that store is `connected`/`connecting`/`unreachable`; all others are `idle`, unless locked (`alarm`) or their last background attempt failed. If the UI reports nothing (tests, tools), every store counts as open. |
| `sync` | Root → timestamp → snapshot → `targets`; snapshot tree: delta via `prev` (`sync_via_prev`), otherwise `diff_trees`, otherwise complete; removed entries → cache dropped, "no longer available". Errors: the last verified state stays. |
| `view` | Layout components (`hero`, `featured`, `row`, `grid`, `list`, `category_tiles`, `search`, `text`, `notice`, `repeat`), sources `ids`/`query`/`facet`, filter/sort per A6, `strings` via the fallback chain (`de-AT → de → default → en`), accent colour with WCAG AA contrast, platform filter "only for my system", local search, assets only as hash-verified raster images (`data:` URL, no SVG). |
| `product`, `country` | Product page as plain text blocks; age rating by country (A10) and country profile DE (USK/FSK → IARC → `*`, `unrated` like 18, `refused` never offered, self-ratings marked); B4: missing provider information blocks purchases, "report content" contact. |
| `install` | Release selection (channel, revoked list, rollout group from `rollout_seed` or a local device ID, platform), manifest head with binding/delegation, parts, `InstallPlan` (only selected **components**, A7; selection per version in `InstalledRelease.components`), **add-on rules** (base installed, consent via `addons` or the same delegation (transition K15: otherwise only `addon_unlisted`), folder free of paths of the base in all components and of other add-ons; add-on folders move along when the base switches or rolls back; uninstalling the base removes its add-ons), changing components as a separate job (`JobKind::Components`) with staging, switching and returning to the previous selection, **all steps planned and checked before the first chunk**, download into staging (unchanged files taken over from the installation), atomic switch, steps with a journal; updates in the background, switching only when the app is not running, rollback, repair (only broken chunks), uninstall with a save-game question (keep / back up / delete). |
| `library`, `process` | States from C3, update detection via `seq`. **Nothing blocks launching** (decision 1): required and security updates return `needs_update` on launch (UI: "Update and launch", "Launch without updating …" after a warning, can be hidden by the policy `updates.hide_outdated_start`); `run`, `lock` and `offline_until` do not affect launching; own processes are tracked, on Linux additionally via `/proc/*/exe`; first launch without a prompt (without a delegation the store operator is the publisher, C2.8, see "Strings"); after the first successful launch the previous version is removed, otherwise rollback is offered. |
| `account` | Sign in / "Create account" (`prompt=create`) via `fsip-auth`, `{me}/session`, entitlements (head with `aud`/`sub`/`cnf.jkt` and monotonic `revision`, list via `items_hash`, cached only in the account scope), keys from `{me}/keys/{item}` (signed, bound, in the OS key store under `{server}/konto:<hash>/content/…`, only with a known `sub`) or licence keys (`license_wrapped_keys`, under `{server}/license/…`; they belong to the licence, not the account). **Deletion:** signing out, `session.revoked` and a rejected refresh token (state "Expired") delete all account scopes of the server, the accounts' content keys and the session data; if a different `sub` signs in (account switch), everything of the previous account is deleted first. High-water marks (`revision`, versions) stay in the trust state. Keys of the old storage without an account reference are never read again. |
| `downloads` | **Download manager** (see below): one persistent queue across all servers (table `jobs`), classes user > required > auto > prefetch, preemption at chunk boundaries, chunk-exact pause/resume also after a restart, 429/503 with `Retry-After`, backoff, parallelism per host (`delivery.max_parallel`, halved after 429/503), mirror rules, bandwidth, time windows, battery/metered, disk space, waiting reasons |
| `access` | **End of an entitlement** (A8): only after a freshly verified list with a higher `revision`; cancel jobs, discard staging, delete content keys, library "Access ended" with a reason; `remove` only as an offer, automatically only with the policy `entitlements.auto_remove` AND a managed server (after the program exits, save games backed up, log `removals.log`); access state `active`/`ending`/`ended`/`paused` |
| `background` | Contact classes per server (entered, background, dormant), polling every 6 h (policy 1–168 h, never below `poll.background_seconds`) and once after startup, anonymous; entitlements head at most every 24 h; "Sign-in expired" at most every 7 days; new servers immediately in the schedule |
| `vault` | **Account data encrypted** (decision 7): AES-256-GCM per record, key per server and account in the key store (`{server}/konto:<hash>/dek`), row names as HMAC, additional data `fsip db v1|server|scope|name`; without a persistent key store, memory only; migration of old databases (seal or delete) |
| `ratings` | Age rating plaques: system table (USK, FSK, PEGI, ESRB, IARC, ACB, CERO, BBFC, Kijkwijzer, RARS, GSRR, MPA, ClassInd, GRAC), USK reasons as codes with German texts, fill by age, `label.badge` only for `authority`/`iarc` with a certificate, PNG ≤ 512 px/256 KiB, alt text required |
| `events` | SSE parser, `{pub}/events` with `Last-Event-ID`, 45 s without keep-alive → polling within `poll` with jitter (≥ 60 s, background ≥ 1 h). |
| `files` | Open content with the system's default program and show the installation folder in the file manager (`FileOpener`: `SystemFiles` via the `open` crate: Linux `xdg-open`, macOS `open`, Windows `ShellExecute`); rules see below. |
| `links` *(2027-01-J)* | FSIP links (`fsip_protocol::link`): strict parser (A4 "links to servers and items"), in-memory queue (one open, three waiting, more dropped), zone rule, `sid` check; `link_preview` only loads after "Continue", `link_add` only adds after "Add store" (with the expected server ID). Codes stay in memory (`Zeroizing`), never in the log. `redeem` redeems (`{me}/redeem` with passphrase), loads the head and reports the newly entitled items |
| `news` *(2027-01-J)* | Documents `news/<feed>/<n>` and `posts/<feed>/<id>` from the sync: "News" section on the product page and in the `news` component, pages "All posts" and post |
| `notify` *(2027-01-J)* | Bell (C6): entries of the classes `security`, `updates`, `downloads`, `access`, `news` from own events and verified posts (title sanitised, at most 80 characters, with the store name); table `notifications` (account data rules, deleted with the server); budget for system notifications (off by default; per store one per day, three per week, only `alert`, `sale` only separately, never for unverified servers); settings global and per store |
| `feedback` *(2027-01-J)* | Ratings (A16 level 1): anonymous summary under `{pub}` (batched for tiles with `tile.rating`), own rating under `{me}` (PUT/DELETE); for unverified servers only after a click; Settings → Privacy → "Show ratings" |
| `color`, `prefs` | Accent colour per server (store's colour, otherwise neutral; see "Colour per store"), only `#rrggbb`, text colour white/black by WCAG contrast; UI preferences (`UiPrefs`: collapsed sidebar, colour scheme `system`/`light`/`dark`) in the `settings` table. |

### UI

All UI strings are in English ([`ui-copy.md`](ui-copy.md)); the exact strings are in
`apps/client/ui/i18n/en.js` and `apps/shared-ui/shared/i18n/en.js`.

Pages: Library, "Manage stores" (all added stores with adding, status, TOFU check, sign in/register, warning
"Key check failed"; the sidebar "Stores" lists each of them with its state, unverified ones dashed), Store
(with an unverified server ID a calm notice with "Verify Server ID…" and a comparison dialog) (tabs,
components, filter "Only for this system", search), product page (age rating visible without a click),
Downloads, Settings. Server data is only set through `textContent`/checked attributes (`ui/dom.js`); there is
no `innerHTML`. Images only as `data:` URLs verified by the core.

**Descriptions:** the core delivers structured blocks (`TextBlock`: heading, paragraph, list with `ordered`,
code, note, table, link, image). Texts in them may carry simple inline Markdown; `ui/markdown.js` recognises
`` `code` ``, `**bold**`, `*italic*`, `\` escaping and `[text](https://…)` with its own small parser and only
creates DOM nodes (text in text nodes). Links never open directly: a dialog shows the host in large type and the
whole address, and only "Open in browser" calls `open_external` (only `https`). Other addresses stay text. Short
texts on cards show Markdown without formatting; `fsip add` already stores short texts without Markdown and
cuts them at word boundaries. Colours are only set as checked `#rrggbb` values via CSSOM (`setAccent`). External
addresses (account page, external purchase, links) are only opened by the core in the system browser, and only
`https`.

UI modules (ES modules, no build step). What the client and [FSIP Studio](fsip-studio.md) share lives in
`apps/shared-ui/shared/` and is shipped by Tauri under `shared/` (`frontendDist` names both folders): `dom.js`
(DOM helpers, icons, accent, checked colour variables), `i18n/index.js` + `i18n/en.js` (shared strings,
`t`/`tn`/`tOr`, language selection; each app registers its own table with `registerTables`, the client in
`ui/i18n/setup.js`), `product-view.js` (product page, also for the preview in Studio), `tiles.js`, `blocks.js`,
`feedback.js`, `nav.js`, `tauri.js`, `host.js`, `format.js` (numbers, sizes, dates, relative time via `Intl`),
`errors.js` (core error codes → text: what happened, what to do), `menu.js` (reusable menu), `swatches.js`
(colour picker), `ui.js` (notices, dialogs, confirmation of external links), `widgets.js` (badges, tiles, cards,
empty/error states, identity plate, provenance, "Not connected"/"Store locked"), `meter.js` (thin progress bar),
`action.js` (morphing main button), `tip.js` ((i) with tooltip), `art.js` (generated icons), `color.js` (colour
maths, contrast for white text), `theme.js` (colour scheme), `markdown.js`, `pages/*.js`; styles in
`shared/css/` (`tokens`, `base`, `shell`, `components`, `product`) and `ui/css/pages.css`; icons in the own sprite
`shared/icons/sprite.svg`; fonts in `shared/fonts/` (OFL, with licence files). The client also has a country
setting (Settings; default from the system language, e.g. `de-DE` → DE): items with `markets` that do not include
the country are hidden or shown as "Not available in your country"; install and purchase are then blocked. No
geolocation by IP.

#### Commands (Tauri)

| Command | Purpose |
| --- | --- |
| `settings`, `servers`, `server_ping`, `server_sync`, `server_confirm` | Settings, server list, sync, TOFU |
| `server_add(input, accept_new_identity?)` | Add; `accept_new_identity` after the `identity_changed` prompt |
| `server_remove(id, forget_identity?)` | Remove (installed items stay); `forget_identity` deletes the remembered server ID |
| `store_view`, `search`, `product`, `asset` | Store, search, product page (only while connected; errors `not_connected`/`alarm`), images |
| `installed_item(id, item)` | Product page from the library without a connection: name, version, channel, location, changes of the installed version (`InstalledView`) |
| `install(id, item, name?, …, components?)` | Queues an installation as a user job (returns the job); `components`: selection from the install sheet |
| `components_view(id, item)`, `change_components(id, item, components)` | Components with sizes (from the installed version if installed, otherwise from the newest release, checked like an installation), change as a job |
| `store_leave` | No store is open any more (connection model) |
| `update(id, item, launch_after?)` | "Update now" or "Update and launch" (user job) |
| `downloads`, `download_action(job, pause\|resume\|cancel\|next\|now\|up\|down)`, `download_move(job, delta)`, `downloads_pause_all(pause)`, `downloads_clear` | Downloads page (`DownloadsView`, `JobView`) |
| `download_settings`, `set_download_settings` | Settings → Downloads (policy fields locked) |
| `set_background_updates(id, on)`, `check_now(id)` | Background updates per server, "Check now" |
| `revoke_notice_shown(id, item)` | One-time notice for `on_revoke: "remove"` |
| `library`, `rollback`, `repair`, `uninstall`, `set_auto_update` | Library and lifecycle |
| `launch(id, item, confirm, start_outdated?, launch_id?)` | Launch (without `launch_id` the first available entry; entries of a component that is not installed are rejected); `needs_update` for a required update, `start_outdated` after a warning |
| `open_content(id, item, path?)` | Open a file of an installed item with the default program; without `path` the main entry, otherwise `{kind: "choose", files}` |
| `content_files(id, item)` | Openable files of an item |
| `reveal_install_dir(id, item)` | Show the installation folder in the file manager (only the folder stored in the library) |
| `server_set_color(id, color?)` | Own colour of a server (`#rrggbb`, `null` = reset) |
| `ui_prefs`, `set_ui_prefs(prefs)` | UI preferences (`sidebar_collapsed`, `theme`) |
| `login`, `logout`, `open_external` | Sign-in, system browser (only `https`) |

#### Opening with the default program: security rules

1. **Only inside the item's own installation folder:** the path is relative and without `..` (`SafeRelPath`),
   is canonicalised and must then be inside the (canonicalised) installation folder. Links pointing outside are
   rejected; links and hidden files do not appear in the file picker at all.
2. **Only regular files**: no folders, hence no `.app` bundles either.
3. **No executables:** extension on the block list (`fsip_protocol::manifest::is_blocked_extension`: the
   specification's list for `file_association` plus `CLIENT_BLOCKED_EXTENSIONS`, e.g. `.deb`, `.rpm`, `.py`;
   **one source** for `fsip-install` and the client), on Windows additionally every extension from `PATHEXT`;
   execute permission (Unix); program or script signature at the start of the file (ELF, `MZ`, Mach-O, `#!`).
4. The client still starts programs **only through the signed `launch` entries** ("Launch").
5. Damaged installations (hash check failed) are not opened; they are repaired first.

**Main entry** (without a path): the only openable file; otherwise `index.*` in the top folder, then
`README*`, then `LIESMICH*`; otherwise the UI shows the list to choose from. Items without `launch` (e.g. a
`document` like the demo "FSIP Handbook") show "Open" instead of "Launch" in the library.

#### Channels ("Update channel")

Per installed item in the context menu ("Update channel: Stable…") and on the product page. Only channels that
exist for the item and this system are offered (default channel first, then Stable, Beta, Alpha, Development).
Updates follow the chosen channel (`LibraryRecord.follow_channel`). If the chosen channel has a newer version,
that is a normal update. If it only has older ones (back from Beta to Stable), the client **never downgrades
automatically** (A7: highest `seq` per channel): the dialog explains this and offers "Reinstall 1.0.0" (save
games stay) or "Keep 1.1.0-beta"; then the next Stable version arrives as a normal update as soon as it is
newer. Test: `apps/studio/core/tests/channels.rs`.

#### Library and context menu

Above the list: search, filters by type and store, state (Installed, Update available, Access ended, Updates
paused) and sorting (name, last launched, size). Every entry shows state, store (with store colour), version
and the **location** (a click shows it in the file manager). Right-click, the "…" button or
**Shift+F10/context menu key** on the focused entry opens the menu: Launch or Open, Show in folder, Product
page, Check for updates, Install update (if available), Repair / Verify files, Previous version (if possible),
Automatic updates (on/off), Uninstall. The menu (`ui/menu.js`) is generic: `role=menu`,
`menuitem`/`menuitemcheckbox`, arrow keys, Home/End, first letter, Enter/Space, Esc (focus back to the trigger),
Tab; it closes on a click outside, on resize and on window switch, and flips left or up at the window edge.

#### Data provenance

Product page and store show the same source: the last synced, **signed snapshot**; the `targets` files are
cached locally by hash and only reloaded on a new hash. Notice "Synced X ago" (tooltip with the catalog
version), next to it "Refresh" (sync, then reload). Data: `ProductView.source`/`StoreView.source`
(`DataSource`).

#### Store only while connected ("like a game server")

**A decision of the reference client, not of the protocol.** The specification allows showing cached, signed
catalogs offline too (A4/A6: the last verified state stays valid until it expires). The reference client still
only shows a store while a connection exists, so you never see outdated prices, ratings or withdrawn items.

- **Opening a store** (`store_view`): always fresh: load and verify the root chain and `timestamp.json`, sync on
  a new snapshot. **Search and product page from the store**: a successful check within the last 30 s is enough
  (`RECENT_SECS`), otherwise also fresh.
- **Without a connection** (network, timeout, HTTP error, invalid signature, expired data) the result is
  `not_connected` with a reason; the UI shows "Not connected" (identity plate of the server, reason, last
  connection, "Reconnect", "Go to library", "Technical details" expandable), **no** cached store content.
- **The cache** is kept technically (fast loading, delta sync, library icons, required-update check), but is
  only shown in the store after a successful check.
- **The library** stays fully usable offline (launch, open, show in folder, uninstall). "Product page" from the
  library shows only locally known information offline (name, version, channel, location, changes of the
  installed version from the verified, cached release list) with the note "Offline. Showing what is stored on
  this device.", without purchase or install buttons.
- **Background updates** of installed items run as before (live notices/polling, `run_auto_updates`).
- **States in the sidebar (change 2027-01-J1):** "Connected" (filled dot), "Connecting" (spinning ring) and
  "Not reachable" (empty ring) only describe the open store. Stores that are not open show no connection sign
  ("Idle", tooltip only), except "Locked" (square), "Sign-in expired" (short line at the store icon) and a
  failed last background attempt (empty ring).
- **Key change vs. outage:** if the timestamp is not validly signed with the known keys and the server now
  presents a **different server ID**, the entry gets the alarm; otherwise (e.g. a damaged response) only "not
  connected". If the root chain cannot be verified (`key_check`), there is no alarm, but downloads stay blocked.

#### Removing and re-adding (TOFU)

- **Remove** asks first; checkbox "Forget Server ID" (off by default, with an explanation). Installed items stay.
  Without the tick, the remembered ID stays (TOFU pin); with it, the ID is deleted (`TofuStore::remove`) and the
  next contact counts as the first contact.
- **Re-adding, same ID:** normal (an earlier confirmation still applies).
- **Re-adding, different ID, server had been removed:** no alarm, but `identity_changed`
  (`ClientError::IdentityChangedSinceRemoval { origin, previous, presented }`). The dialog explains that a
  server with a different server ID was previously registered at this address: either the operator created new
  keys, or someone is impersonating this server, and asks the user to compare the new server ID with the
  operator. Old and new IDs are shown shortened and in full (selectable and copyable), "Cancel" (focused) or
  "Add as new server" (`accept_new_identity`, `fsip_trust::tofu_replace`): the new ID is added as
  **unverified**, confirmation as usual.
- **Different ID, server still in the list:** `IdentityAlarm` (a real attack case), the entry gets the alarm.
  **Servers managed by policy:** always an alarm. An independent source (policy `server_id`; DNS/directory once
  implemented) that contradicts the new ID stays a hard no.
- **Alarm state** blocks store, search, product page (`ServerAlarm`) and downloads. The store page shows "Store
  locked" with the steps (ask the operator → remove and re-add the server and compare the new ID → when in doubt,
  install nothing); the server's name is replaced by the host, as for "unverified".

#### Download manager (decision 2)

- **One queue** for all servers, stored in the database. Active at the same time: 1 (configurable 1–3, policy
  `updates.max_active_jobs`); per job up to `delivery.max_parallel` (default 4, at most 16) chunks in parallel,
  written in order.
- **Priority:** user job > required/security > automatic > prefetch. A user job makes a running automatic job
  yield at the next chunk boundary; that job resumes afterwards.
- **Chunk-exact:** the partial file (`*.fsip-part`) only contains complete chunks; on resume (also after a
  restart, `recover_jobs`) it is checked chunk by chunk against `plain_hash` and truncated at the first
  mismatch. Finished chunks are never downloaded again. Cancelling discards the staging.
- **Errors:** 429/503 with `Retry-After` → host blocked until then (`rate_limited`, no "Try now"), without it →
  random backoff up to min(60 s, 2^n s); parallelism halved and slowly increased again; wrong hash → another
  mirror, the faulty one avoided for 60 min; permanent errors (signature, 403, …) → `failed` with an error code
  for the UI (no access tokens in the text).
- **Conditions:** time window (local time, only automatic jobs, not required ones), metered connection, battery
  below 30 %, running program (automatic jobs pause), server maintenance, free disk space (size + 32 MiB,
  re-checked every 10 min), sign-in expired (`needs_login`, resumes after sign-in). "Download now" overrides
  window/battery/metered/program for one job.
- **Bandwidth:** token bucket before every request (smooth), a separate limit while a program runs. With a limit
  (or for chunks over 4 MiB) a chunk is downloaded in pieces via HTTP `Range` (about half a second per piece,
  16 KiB to 1 MiB) into `<file>.fsip-part.pieces/<hash>`; progress is smooth, resuming starts in the middle of
  the chunk (also after a restart), and the whole chunk is verified by its hash at the end.
- **Pause/cancel immediately:** running requests and waits are aborted (not only at the end of a chunk); states
  "Pausing…" and "Cancelling…" until the job has wound down. Cancelling removes the job with its partial data
  (asks only from 50 MB or 25 %), pausing keeps everything.
- **Speed and remaining time:** "Calculating…" during the first 3 s, then smoothed (time constant 3 s, divided by
  the actually measured time); the remaining time only after 6 s of stable measurement.
- **No duplicate jobs:** "Install" while a job for the item is waiting or running returns the same job (test
  `install_never_enqueues_twice`). The main button on tiles and the product page shows Waiting, 37 %, Resume,
  Installing (a click pauses/resumes, Cancel in the "…" menu); right-clicking a card and "…" on the product page
  open the same menu as in the library.
- **Updates and running programs:** downloading into staging always; switching only after the program exits
  (state `ready`, "Update downloaded, will be installed once … has quit").
- Limits: metered connections and power saving mode are not yet connected to the operating system (always "no";
  battery on Linux from `/sys/class/power_supply`). HTTP range resumption within a chunk and prefetch downloads
  (`release_at`) are prepared (data contract) but not implemented; repair runs directly, not through the queue.

#### Access, accounts and background (decisions 1 and 3)

- Library: states "Update required", "Access until …", "Access ended" (with a reason; for `remove` a one-time
  dialog with focus on "Later" and a band "… asks you to remove this content"), "Being removed" (managed),
  "Updates paused" (signed out/expired with a security note for `advisory`, another account, server removed,
  background off). Filters: All, Update available, Access ended, Updates paused.
- Server: card "Account" (not signed in / signed in with expiry / expired / policy) with domain, state of the
  server ID, host of the issuer, terms and privacy; signing out and switching accounts with a dialog (what stays,
  what is paused, how many downloads are cancelled). Card "Background" with a switch, text, last/next check and
  "Check now". Settings → Privacy: main switch, switch per server.
- One account per server; the library remembers the account hash (`owner_account`). Live notices (SSE) only for
  the entered store; background only anonymous. The core never starts a sign-in from the background.

#### Account data encrypted (decision 7)

Personal fields of the server record (`sub`, display name, groups, entitlements) and all rows of the account
scopes are stored only as `enc:v1:` records in the database; row names as HMAC. Signing out, revocation, a
rejected refresh token and an account switch first delete the data key, then the rows, then the WAL
(`secure_delete=ON`). Trust state, library, public cache and settings stay readable.

**Language of store texts:** from the system languages (`sys-locale`: on macOS and Windows via the system,
because programs started from Finder have no `LANG`; on Linux `LC_ALL`/`LANG`; English if nothing is set) or
from Settings → General → "Store language". Fallback chain per A13 no. 10: chosen language, system languages,
`default`, `en`, first entry. The standard sections of the layout are `t:` keys with texts for English and
German.

**Launch without a prompt:** without a delegation the store operator is the publisher; their `targets` signature
is the publisher proof per C2.8. The client no longer shows a warning on the first launch. With a delegation,
installation checks the publisher signature strictly; if it does not match, nothing is installed.

**Store search and filters:** tiles (`category_tiles`) filter by category or facet (no longer by text search);
if the server offers the `search` profile, the client searches via `GET {pub}/search` and matches the hits
against the verified catalog, otherwise locally.

**Without Secret Service (Linux):** account data only in memory, no persistent sign-in, no account rows on disk;
no plain-text fallback, no password dialog. **Key store per system (check before shipping):** on Windows,
`keyring` 3 creates entries in Credential Manager with `CRED_PERSIST_ENTERPRISE` as far as known (they roam with
server-stored profiles); for "local only", a dedicated store with `CRED_PERSIST_LOCAL_MACHINE` is needed. On macOS,
`keyring` uses the login keychain without iCloud sync. Neither has been verified on real systems here.

#### Age rating plaques

A plaque only when a rating exists (no plaque without a rating; internally `unrated` in DE still counts as 18).
Image source: 1) the local rating mark pack `ui/ratings/` (`ratings.json`, files only with the right to use them,
excluded by `.gitignore`, see `ui/ratings/README.md`), 2) the server's verified `label.badge` (product page only;
policy `ui.server_rating_badges`, setting "Show official rating images"), 3) the client's own neutral plaque
(system name + level, fill outline/half/full, no colours of the rating systems). Product page: plaque with text in
the metadata bar; provenance, date, reasons and usage risks in the "Information" table. Store tiles: 20 px plaque
next to the name.

#### Strings

All UI strings are in English and live in `ui/i18n/en.js`; components only use keys (`t(key, params)`, plurals via
`tn`, core texts with fallback via `tOr`). Style, glossary (server = connection and identity, store = catalog view
of a server) and formats: [`ui-copy.md`](ui-copy.md). The language is chosen from the system languages; English is
the default and fallback; another table (`de.js`) only needs to be added to `TABLES`.
`scripts/check-ui-strings.sh` fails on literal text in `ui/*.js`, missing keys and error codes without a string.
Server data (names, descriptions, rating texts) stays as the server delivers it.

**Errors from the core:** `UiError { code, message, params, detail? }`. `code` is stable (`ClientError::code`, plus
`confirm_first_start`, `confirm_kernel_driver`, `access_ended`), `params` carries values for the text (version,
sizes, `reason` of `not_connected`, `refusal` of `open_refused`), `message` is the core's English message (fallback
and "Technical details"). The UI shows `err.<code>` (what happened) and `err.<code>.fix` (what to do). The test
`error::tests` checks that every code has a string in `en.js`. Messages of the crates that can reach the UI (error
types of `fsip-trust`, `-delivery`, `-install`, `-auth`, `-policy`, `-protocol` and the client core) are English.

#### Design

Calm and precise ([`ui-design.md`](ui-design.md)): white surface, lots of white space, hierarchy through size and
typography instead of boxes, fine 1 px lines, shadows only for floating elements (menus, dialogs, toasts). Tokens
as CSS variables in `shared/css/tokens.css` (4 px spacing, type scale 12/13/15/20/28/34, radii 8/12/20). Font
Inter (variable, OFL, local), Atkinson Hyperlegible Mono (OFL) for server IDs, paths and hashes. The store colour
is the one accent colour: main button, hero area (softly tinted), progress, generated icons.

- **One main button per view that changes its form** (`shared/action.js`, `ui/action.js`): Install → during the
  download fill level and percentage in the button (a click pauses, another click resumes; "Waiting" with a
  spinner in the queue) → Launch/Open; Update when an update is available, Repair for a damaged installation.
  Everything else (Cancel, Show in Downloads, Show in folder, Update channel, Uninstall, …) in the "…" menu next
  to it. On tiles and in the library the same logic in compact form: a pill, during a download a ring with a
  pause/resume sign. A hidden `role=progressbar` carries the value for screen readers.
- **Store:** large name, search on the right, "Only for this system", verification state as a symbol with tooltip
  ("Unverified" opens the verification dialog) and Refresh (tooltip "Synced …"). Hero for the first/featured
  item, rows of horizontally scrolling tiles (icon, name, one line, button), categories as chips.
- **Product page:** large icon, title, publisher, short text, main button + "…" on the right. Description images
  as a gallery, below that a metadata bar (age plaque only with a rating, version, platforms, type, developer),
  description, "What's new", "Information" (a table only with additional facts such as release date, size,
  publisher, channel, languages; nothing from the metadata bar). Without an icon a calm symbol of the type on the
  store colour.
- **Library** as a list with separators (name, version, main button, "…"); **Downloads** as a slim list: icon,
  name, thin bar, size, speed/remaining time, pause and cancel symbols; total speed below the title.
- Explanations are not placed under every element: only as (i) with a tooltip (`shared/tip.js`) or in a dialog.
- Motion only as a response (button morph, progress, dialog/menu); `prefers-reduced-motion` turns it off.
- **Colour scheme:** light is the default. Settings → Appearance → System/Light/Dark (radio group, stored in the
  core, `UiPrefs.theme`); "System" follows `prefers-color-scheme` at run time too. Dark is graphite.
- **Accessibility:** 2 px focus ring everywhere, text at least WCAG AA (light and dark, status texts on their
  tint), borders of inputs/switches ≥ 3:1 (`--c-control`), states never by colour alone (dot/ring/square, dashed,
  text). Windows from 900 × 560.

**Colour per store:** the store decides its look: `layout.style.accent` (only `#rrggbb`, otherwise discarded),
without it the neutral graphite `#4a525e` of the design language. There is no user colour choice any more;
previously saved own colours no longer apply. The colour tints the store header, title bars, card accents,
library entries and the dot in the sidebar; text on the colour is automatically white or black, whichever has the
higher WCAG contrast (at least 4.5:1 for all preset colours, test `color::tests`).

#### Country profiles, buying, withdrawal and cancellation (change 2027-01-I)

Principle "offered, not enforced" ([country-profiles.md](country-profiles.md); not legal advice):

- **Profiles** ship signed with the client (`apps/client/core/profiles/`, crate `fsip-profiles`). The core checks
  signature, hashes and schema once on first use; on error it applies no profile.
- **Always shown** when present: age rating in the country's systems, price in the country's price type (gross
  with "inkl. MwSt." or "税込", net with "plus tax"), provider information, legal and privacy links, in Japan the
  link "特定商取引法に基づく表記" below the buy button.
- **Only with an activated profile** (the store declares it, policy `legal.apply_profiles`, or the setting
  "Always apply country rules"): block purchases when mandatory information is missing (basis in the (i)), button
  texts from the profile in its language, block when mandatory consents are missing. Outdated profiles
  (`review_by` passed) do not block.
- **The store's market rules:** hide unavailable items and show "Not available in your country" on the product
  page; "show only" without a buy button. The user sets the country (no IP geolocation); in the USA and Canada
  also the state or province.
- **Buying** (profile `commerce`): one "Buy" button, then the summary in a dialog with line items, tax lines,
  total, seller, one empty checkbox per consent (e.g. the California licence notice) and the mandatory
  information directly above the button. The core recomputes `summary_digest` itself. The core opens the payment
  page in the system browser.
- **Purchases** (store menu): subscriptions with "Verträge hier kündigen" → confirmation page → "jetzt kündigen"
  (DE; other countries with their text or "Cancel subscription"), orders with "Vertrag widerrufen" → "Widerruf
  bestätigen" while the period runs and the right has not expired. Acknowledgements with the server's timestamp
  stay in the database and can be exported as JSON into the download folder.
- **Provider and legal** (store menu and the line at the bottom of the page): all information of the `legal`
  block, the profile of the user's country with its date, activation and "Not legal advice".
- Commands: `store_legal`, `start_order`, `confirm_order`, `orders`, `withdraw`, `subscriptions`,
  `cancel_subscription`, `export_receipts`.

#### Relations, components and single-title stores (change 2027-01-J1)

- **Product page:** sections "Add-ons" (only those the base lists in `addons`), "Extras" (`companion_of`),
  "Contains" (collection) as rows with icon, name, one line and the compact pill; "More from this store" (first
  `related`, then other main entries, at most 12) as a row of tiles at the bottom of the page. An add-on shows
  "Add-on for …" below the title; if the base is not installed, the main button reads "Install … first" and
  leads to the base. A demo shows "Full version: …", the full version offers "Try the demo" in the "…" menu.
  Add-ons do not appear in grids, queries and search.
- **Split main button "Play ▾":** only with more than one launch entry. On the left the first available entry
  (the store's label), the arrow shows all entries; one with a missing component leads to "Manage…" → Components.
- **Install sheet:** if the release has components, "Install" opens a sheet with checkboxes (groups as a
  separator row, `select: one` as radio buttons, required components selected and locked), sizes on the right,
  below that download size, space on disk, free space and location.
- **Library:** add-ons appear in a collapsible sub-list below their base (arrow before the icon, no counter).
  "…" → "Manage…" opens a separate page with the tabs Components (collect changes, "Apply" with "Downloads …,
  frees …"), Add-ons and extras, Files (location, size, "Verify files"). Uninstalling the base names the add-ons
  that go with it; extras stay.
- **Single-title store:** if the layout names `start` (or, without a layout, there is exactly one main entry),
  the store opens on that product page. The frame bar stays complete, there is no back arrow; "All items" only
  appears if items are not reachable from there.
- **Account chip:** in the frame bar before the store menu (only with `auth`). Signed out "Sign in", signed in a
  person symbol and the display name (sanitised, at most 24 characters). The popover names the name, "Signed in
  to <store>", "Sign-in by <host of auth.issuer>", the end of the session and offers "Manage account" (only
  `account_url`, after host confirmation), "Purchases", "Sign out…". No picture from the identity provider.
  Settings → Privacy → "Hide account names" shows "Signed in" everywhere.
- **Reserved link schemes (K31):** `url_handler` with `fsip`, `fsip-…`, `http`, `https`, `file`, `mailto` and
  other taken schemes is rejected by `fsip-install` (`is_reserved_scheme`).
- Internal Tauri events are named `core:live`, `core:downloads`, `core:background`, `core:process` (K30), so that
  nothing confuses a real `fsip:` link with an event.

#### Links, codes, news, bell, ratings (change 2027-01-J)

- **FSIP links:** the `fsip` scheme is registered in the bundles (macOS `CFBundleURLTypes`, Windows registry via
  the installer, Linux `.desktop` with `MimeType=x-scheme-handler/fsip`; `tauri-plugin-deep-link`). A second launch
  passes the link to the running window via `tauri-plugin-single-instance` (`link_args`). Events
  `core:link`/`core:link-refused`. Dialog 1 "Open this link?" shows the host (Punycode) and what the link wants;
  network access only after "Continue". Dialog 2 shows name, host, fingerprint and verification state and only
  adds after "Add store". Known stores open directly. A link never signs in, buys, installs or launches anything.
- **Redeem code…** (store menu and account popover, only with `redeem`): field "Code or link" (a pasted link is
  treated like a clicked one), a passphrase if needed, line "Adds to your account …". Errors appear in the dialog
  (with a countdown for 429). Afterwards a toast with the new items.
- **News:** section "News" (three newest, "All posts"), post page with cover image, blocks and, for patch notes,
  the release; store component `news`.
- **Bell** in the sidebar header: a dot for unread items (a square for security), no counter; popover with entries
  by class, "Mark all read", settings. Settings → Notifications: system notifications (off), classes, "Store news"
  per store; store menu "Notifications…". System notifications via `tauri-plugin-notification`, only when turned on.
- **Ratings:** short form in the metadata bar and on tiles, section "Ratings" on a protective plate (summary,
  distribution, own rating: thumbs, five stars or a 0–10 slider), provenance in the (i).
- Commands: `link_push`, `link_current`, `link_close`, `link_preview`, `link_add`, `link_args`, `redeem`,
  `news_feed`, `post`, `notices`, `notices_read`, `notify_settings`, `set_notify_settings`, `store_notify`,
  `set_store_notify`, `feedback_load`, `feedback_rate`, `system_notify`.
- **Tests:** `cargo test -p fsip-protocol link` (parser: length, whitespace, control and invisible characters,
  `user@`, IPv6, percent encoding, IDN, secrets), `-p fsip-client-core --test links` (queue and flooding, zone rule,
  `sid` mismatch, nothing without confirmation), `--test news`, `-p fsip-e2e --test redeem`, `--test feedback`.

#### Store designs (`look@1`)

Stores can define their appearance with a signed look ([specification, store design](spec/15-store-design.md)).
The **core** loads the look during the normal sync, loads all files with a hard length limit, checks them with the
shared validator `fsip-look` (schema, budgets, flashes, contrast, media) and rebuilds images (PNG/APNG). The UI
only receives the **resolved look** (`store_look`) and verified files (`look_asset`) and applies them without its
own evaluation (`shared/look/`). No code, no markup, no CSS text from store data: values only reach the page via
`style.setProperty` on `--lk-*` variables or fixed properties and via `data-lk-*` from fixed lists; gradients,
masks and shadows are built by the translator from numbers. The CSP stays `style-src 'self'`; the only addition is
`media-src 'self' blob:` for verified videos.

- **Frame and stage:** the frame bar (name, fingerprint of the server ID, trust symbol, pause, menu) is opaque and
  always has the client's appearance. Below it is the clipped stage with the look. The legal line at the bottom of
  the page also has the client's appearance. Locked, Not connected and error states have no look.
- **Protective plates:** main button, price, age plaque, metadata bar, information and notices sit on the client's
  plates (`.guard`, colours `--guard-*` from the core), above all layers and effects (fixed stacking order in
  `look.css`). Over calm areas the plates are invisible.
- **Renderer:** fills, gradients (linear, radial, conic), patterns, images, animated images, vectors, masks, edge
  shapes, layers, keyframe motion (triggers enter, in_view, scroll, hover, loop) and the effect library: snow,
  stars, grain, waves, light_rays, particles_soft, aurora, grid_floor, scanlines, vignette (Canvas 2D, at most
  30 fps, at most 2 visible, paused outside the viewport and after 60 s without input). Hero video: muted, still
  image first, flash check before the first frame, pause button, at most three loops.
- **Settings** (Settings → Store designs): "Use store designs" On / Colours only / Off, "Motion in stores" Full /
  Reduced / Off, "Store fonts", "Play videos in stores"; per store in the frame bar menu "Use this store's
  design". `prefers-reduced-motion` results in Reduced. Policy `ui.store_look` (`level`, `video`, `custom_fonts`,
  `unverified` = `static`, `max_bytes`, `user_can_change`).
- **Scheduled looks:** variants with `from`/`until` are selected by the core by date (re-evaluated hourly).
- **Fallback:** rejected look → standard, code in the store's menu. A broken file → only its use is dropped. Custom
  fonts: for now always the fallback font (`look.font.disabled`); seven fonts from `fonts@1` ship with the client
  (`shared/fonts/`).
- **Tests:** `cargo test -p fsip-look` (attack tests A-03, A-07, A-10, A-12, A-21 … A-43, static check A-11 of the
  UIs), `cargo test -p fsip-client-core --test look`, render tests A-01/A-02/A-06 with
  `scripts/look-render-test.py` (Chromium via Playwright, data from the real core, see the script header).

**Access areas and `members` (change 2027-01-J2):** a link with the secret `s1.` opens the dialog "Unlock area of
…?" after "Open this link?"; it only asks for the passphrase if the area requires one (field with "Show"). Errors
appear as a line in the dialog ("This link does not open anything here any more.", "Passphrase is not right.").
Unlocked areas and items only for signed-in accounts appear as **separate sections** above the tabs (badge
"Unlocked" or "For your account"). Areas are stored encrypted with a dedicated device key in the database and
survive signing out; `members` belongs to the account and goes away on sign-out. Store with `catalog_access: login`
without sign-in: "Sign in to see this store".

**Entitlements only on this device (`device@1`):** "Redeem code…" asks "Counts for": the account or "Only this
device" (possible without an account). In the account menu "Access on this device (n)…" with "Move to account"
(signed assertion of the device key) and "Delete access" (permanent, with confirmation).

**Texts from users (change 2027-01-J3):** "Reviews" below the ratings and "Comments" below news posts only if the
store declares them. Texts only as text (`dir=auto`, never links, never images), instead of avatars a pattern from
the pseudonymous author ID, "Owns it", the store's reply indented with the store symbol and the name from the
verified manifest. "…" per text: "Report…", "Hide this person" (local only), "Copy text". Report dialog with reason,
description and optional contact. "Decisions about your texts…" in the account menu and via the bell: measure,
reason, rule or law, facts, "Appeal…".

**Launch button:** games (catalog category `games`) "Play", everything else "Open"; a store's own launch entries
keep their words in the split button.

**Keyboard shortcuts:** Ctrl/⌘+K page search, Ctrl/⌘+1…9 stores in sidebar order, Ctrl/⌘+, settings, Ctrl/⌘+B
sidebar, Ctrl/⌘+Shift+N bell.

**Connection loss:** if the connection of the open store drops, the page stays for 60 seconds; a calm line says
"Connection lost, reconnecting", and buttons that need the store (install, buy, rate, write) are disabled meanwhile.
If the connection comes back, everything is enabled again, otherwise the offline state follows.

**Switching accounts:** one account per store; "Switch account…" signs out and opens the sign-in for the other
account.

**Bundles:** a collection (`collection`) with an offer grants a separate entitlement per contained item on purchase;
after the purchase "Install all" queues all missing items.

**Sidebar:** collapsible via the button at the bottom, **Ctrl+B** (macOS ⌘B) or Settings → Appearance; collapsed it
shows only icons and server tiles (with a state dot) with tooltips. The state lives in the core (`ui_prefs`) and
survives restarts.

### `fsip-install`

`plan_steps` checks all rules from A7 before the first step and separates user from admin steps. `Platform`
executors: Linux (`.desktop`, MIME package + `xdg-mime`, `x-scheme-handler/<item>`, `environment.d`, systemd unit
with `DynamicUser=yes`), Windows (`.lnk`, `reg.exe`, `netsh`, `sc.exe` with `NT SERVICE\<name>`), macOS
(`~/Applications`, LaunchAgent/LaunchDaemon with `nobody`, `socketfilterfw`). All programs without a shell; values
for PowerShell only via environment variables. Journal with typed undo actions (no free-form commands).
`fsip-helper` itself checks the root chain, the manifest signature including delegation and the hashes of the
affected programs and only accepts admin steps of the signed manifest; undo only for its own `fsip-…` objects.
Optional `/etc/fsip/helper.json` (`allowed_install_roots`, `policy`).

### `fsip-auth`

`ServerSession` per server/account with states from B2; loopback `http://127.0.0.1:{port}/callback`, PKCE S256,
`resource`, `client_id` `urn:fsip:client` or `auth.client_id`, DPoP ES256 per server (`cnf.jkt`), DPoP nonce,
silent renewal 60 s before expiry with rotation, `invalid_grant` → "Expired", network error → "Offline". Refresh
tokens and DPoP keys in the OS key store (`keyring`); without Secret Service only in memory (no persistent
sign-in). Access tokens never on disk.

## Building

Requirements: Rust ≥ 1.85 and the Tauri CLI (`cargo install tauri-cli --version "^2" --locked`). No Node.js. The
easiest way is the scripts: `scripts/setup-linux.sh` / `setup-macos.sh` / `setup-windows.ps1`, then
`scripts/build.sh` or `build.ps1` (packages) and `scripts/demo.sh` or `demo.ps1` (demo store + `fsip-serverd` +
client). Only debug builds read `FSIP_DEV_POLICY` (development policy, e.g. HTTP to the local demo server). The
example store (`examples/demo-store`) comes with its own icons and images (SVG sources under `content/*/art`,
regenerate the PNGs with `examples/demo-store/art.sh`, needs `rsvg-convert`) and gives both items a self-rated age
rating (`--age-ratings`, type `exempt`, "informational and educational software, no age restriction", regions
`*`), so in Germany the demo is shown as "0+" with the note "self-rated" instead of "18+". To demonstrate a live
update: while the demo is running, `scripts/demo-update.sh` or `demo-update.ps1` publishes hello-fsip 1.2.0 (one
changed file per platform); the client reports the update, downloads only the new chunk and takes over the other
files.

```sh
# Core crates and core service (without GUI libraries)
cargo build -j2
cargo test -j2 -p fsip-install -p fsip-auth -p fsip-client-core

# Tauri app (debug)
cd apps/client/src-tauri && cargo build -j2
# Development with live reload
cd apps/client && cargo tauri dev     # loads ui/ directly, changes by reloading
```

**App icon:** an original SVG design (`apps/client/src-tauri/icons/source/`, generated by `scripts/app-icon.py`):
"Plate", the sidebar mark (frame with an edge and two lines) in ink on a light ground. `scripts/app-icon.sh`
(needs `python3` and `rsvg-convert`) generates Linux PNGs, Windows `.ico` (16–256, PNG entries), store tiles and
macOS `.icns` from a separate version with a 1024 grid, about 10 % transparent margin, a squircle shape and a soft
shadow. `cargo tauri icon` is not needed (it would not set the macOS margin).

### Linux

Packages (Debian/Ubuntu): `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev
libdbus-1-dev pkg-config build-essential`. Build a package:

```sh
cargo build --release -p fsip-install --bin fsip-helper     # goes into the .deb (/usr/bin)
cd apps/client && cargo tauri build --bundles deb              # or appimage
```

The `.deb` contains `fsip-helper` and the polkit action `org.fsip.helper`. Persistent sign-in only with Secret
Service (GNOME Keyring, KWallet).

### Windows

Visual Studio Build Tools (C++), WebView2 (included from Windows 10 1803). `cargo tauri build --bundles msi` or
`nsis`. Put `fsip-helper.exe` next to `fsip-client.exe` (started via UAC). Credentials in Credential Manager.

### macOS

Xcode Command Line Tools. `cargo tauri build --bundles app,dmg`. Put `fsip-helper` into `Contents/MacOS` next to
the main program (started via `osascript … with administrator privileges`). Keychain for credentials. Sign and
notarise for distribution.

### Policy

Admin file (`/etc/fsip/policy.json`, `C:\ProgramData\FSIP\policy.json`,
`/Library/Application Support/FSIP/policy.json`), format from `fsip-policy`. An unreadable file prevents startup
(never silently ignored). Managed servers are added at startup; their server ID from the policy counts as an
independent confirmation.

## Tests

| Test | Contents |
| --- | --- |
| `crates/fsip-install` (12) | Plan rules, rejections, Linux installation + uninstallation with the helper, tampered program → helper refuses and everything is reverted, foreign signatures/roots, admin request for a user step, foreign undo actions, Windows/macOS commands |
| `crates/fsip-auth` (6) | PKCE test vector RFC 7636, DPoP proof, loopback; end to end against an in-memory AS: registration (`prompt=create`), PKCE, DPoP check, refresh rotation, restart from the key store, expired session, sign-out + revocation, wrong `state`, foreign issuer, policy block, DPoP nonce |
| `fsip-client-core` e2e (2) | Store from the `fsip-trust` testkit in a temp folder: add (unverified) → tree sync → layout/`repeat`/`strings` → product page (USK) → install → launch confirmation → new release (delta) → background download while the app runs → switch after process exit → rollback → required update: `needs_update`, launch without update possible after a warning → repair → uninstall with save-game backup → removed item; licence key items with delegation |
| `fsip-client-core` network (2) | If-None-Match for `fsip.json`/`timestamp.json` (304 → remembered bytes re-verified), missing product page → new sync and exactly one retry |
| `fsip-e2e` (3) | `fsip` → `fsip-serverd` → client core over HTTP: sign-in (PKCE, DPoP, test issuer), entitlements, `{me}/keys`, protected installation, update with only new chunks, attacks; layout and key export |
| `fsip-client-core` opening (2) | Main entry rule, selection, show folder; rejection of programs (execute permission, ELF under a harmless name), block list (`.sh`, `.AppImage`, `.desktop`, `.deb`, `.LNK`), `PATHEXT`, folders, `..`, absolute paths and links pointing outside |
| `fsip-client-core` attacks (8) | Old timestamp (replay), expired timestamp, tampered chunks, `..` path, blocked extension, unknown step, foreign server ID (manifest, policy, TOFU change), origin not in the root, LAN reference of an internet server, HTTP without policy; **401/403/500/503 on `root/2`** → `key_check`, warning state, installation and product page blocked, ping does not lift it, only a 404 releases it; 403 on first contact → server is not added |
| `fsip-client-core` identity (7) | Remove + same ID → normal; remove + new ID → `IdentityChangedSinceRemoval` (both IDs in the `UiError`), added as unverified with `accept_new_identity`, then without a prompt; still in the list + new ID → `IdentityAlarm`, the alarm blocks store/search/product page/installation; new keys on opening → alarm; managed + new ID → alarm (even with consent); policy ID contradicts → policy error; "Forget Server ID" → like new |
| `fsip-client-core` connection (1) | Store with a connection; server off → `NotConnected(network)` for store, search, product page, status "not reachable"; library, `installed_view` (with changes), launch offline; 503 → `server`; tampered timestamp → `signature` without alarm; reconnected → new snapshot taken over; 30 s window for search; uninstall offline |
| `fsip-client-core` units | Cache per account (same name/hash, a foreign account and `anonym` see nothing), migration of old databases, scope `anonym` never reachable by an account named "anonym", only 404 ends the root chain, colour scheme in `UiPrefs`, self-rating `exempt` in DE not "18+" |
| `fsip-client-core` downloads (6) | 429 with `Retry-After: 5` → no request before it expires, "Try now" changes nothing; 503 without header → growing intervals; `max_parallel: 2` → never more than 2 open requests (counter in the fetcher), 4 if omitted; abort after 10 chunks + restart → only missing chunks downloaded; a user job preempts an auto update, which resumes afterwards; time window, battery 10 %, metered, full disk (`disk_space`, 10 min); cancel empties staging, reorder, pause/resume |
| `fsip-client-core` background (1) | Dormant server: zero requests in 24 simulated hours; with installed items: once after startup, then ~6 h; entered store not in the background; switch off → zero requests, library "Updates paused"; newly added server in the schedule without a restart |
| `fsip-client-core` components (3) | Installing without `hd` downloads no chunk from it (request counter) and creates no path; launch entry of a missing component rejected; adding downloads only its chunks and runs its step; partial rollback restores selection and steps; removing deletes exactly its paths; an update downloads no changed file of an unselected component, adds no new ones, removes vanished ones; repair only of selected ones; attacks: `..` in a component, component ID as a path, unknown component, `exec` in an unnamed component, cycle in `requires`, each rejected before the first chunk. Add-ons: rejected without the base; `target_dir: "bin"` over `bin/snake.exe` and the folder of an unselected component of the base → `addon_collision` without a chunk; without being listed only a warning (transition); update and rollback of the base keep add-ons; a new base over an add-on folder rejected; uninstalling removes add-ons, extras stay |
| `fsip-client-core` connection model | Only the open store is connected; after leaving `idle`, also after an error in the foreground |
| `fsip-client-core` encryption | A record in another place/with another key is not readable, names as HMAC; an old database with plain-text account data → cleaned up (with and without a key store), server still readable |
| `fsip-e2e` revocation | Refund → "Access ended", reason `refunded`, content key deleted, no update, launch not blocked; bought again → active; `remove` without a managed server → only an offer; policy `auto_remove` + managed → removed (logged); without a key store no account rows; after sign-in the database contains no plain-text `sub`, after sign-out the data key is gone |
| `fsip-e2e` accounts | After a protected installation: key names with the account hash (no plain-text `sub`), list in the account scope, nothing personal under `anonym`; switching accounts deletes the keys and cache of customer 1, customer 2 cannot reach their keys (installation fails); switching back to customer 1 works; signing out deletes everything personal, public entries stay |
| `fsip-client-core` areas (`tests/spaces.rs`), `fsip-e2e` round 6c | Link unlocks an area, wrong/missing passphrase, secret not in the DB/logs, signing out keeps areas, `members` only when signed in, device code, transfer, deletion, texts sanitised (bidi, control characters, length), store name cannot be spoofed |

## Limits (open)

- Sign-in methods `os_sso`, `mtls`, `device_code`, `api_key`; several accounts per server (only `default`); the ID
  token is not checked (identity from `{me}/session`).
- Per the basic rule (A2, change 2027-01-J1) the reference client is a complete client; not yet implemented:
  `realms` (sync of the area, see below), `feeds`, `changes`, `health`, `reports` (contact display only),
  `cloud_saves`, `telemetry`; proofs/badges from B1 except "Managed", "unverified", "keys changed". Implemented:
  `core`, `auth`, `entitlements`, `commerce` (purchase, withdrawal, cancellation), `redeem`, `search`, `live`,
  `look`, `feedback` (level 1: ratings without text). Review texts, comments and moderation (level 2),
  `notices@1`, `device@1` and `spaces@1` were added in later rounds (see the J2/J3 notes above).
- Bundles: `contains` is shown ("Contains"); buying a collection with individual entitlements is still open.
- Account chip without `picture` and `public_name`; comes in later rounds.
- The step `runtime` is rejected (runtime as a separate FSIP item not implemented yet). `kernel_driver`: the core
  requires `confirm_kernel_driver`, and the UI always shows a warning first (Linux/macOS reject drivers anyway).
- No `moved_to`, no sandbox. The client does not update itself (distribution via installers, package sources or
  software distribution; C5).
- Areas (`realms@1`, only `members`) are specified and the protocol types exist (`Timestamp.realms`, `advisory`,
  `root_version`, `manifest_version`); syncing the area, teasers and `{me}/realm-grant` in client and server are
  the next step (the `advisory` notice already appears in the library).
- "Open" checks path, type and program signature, not the file's hash before opening (use "Repair / Verify files"
  for that); which program the system associates is decided by the operating system. Open, "Show in folder" and
  `demo-update.ps1` have not been tried on Windows/macOS yet (checked on Linux with `xdg-open` and the demo).

### Implemented in follow-up work

- **Delta updates per chunk:** `fsip_delivery::LocalChunks` indexes the installed and the previous version by
  `plain_hash`; changed files are built from existing (verified) chunks plus only the new chunks, also for
  encrypted items. `LibraryView.last_transfer` shows reused/downloaded chunks and bytes.
- **If-None-Match** for `fsip.json` and `timestamp.json` (ping and sync, `ServerRecord.http_cache`); on 304 the
  remembered bytes are fully re-verified (expiry, signature).
- **404 → sync again:** if a `targets` file or a chunk is missing, the core reloads timestamp and snapshot and
  retries exactly once (A6).
- **Free disk space** is checked before every download (32 MiB reserve, error code `disk_space`).
- **`mode: lazy`:** the sync only loads the head + the first part; the view uses the head, this part and parts
  already loaded; `load_catalog_part` loads more.
- Helper: polkit action only for the `.deb`; start on Windows/macOS untested. If the installation folder belongs to
  the user, a file could be swapped between the check and the service start (the service still only runs as
  `DynamicUser`/`NT SERVICE`/`nobody`); `allowed_install_roots` closes this gap.
- The Tauri app itself has no automated UI tests (core and UI tested separately; UI via screenshots under Xvfb
  with the demo, light/dark, 900 × 560 to 1920 × 1080).
- The connection state lives in memory (plus the last sync in the database); newly added servers are immediately
  in the schedule of background polling (every round re-reads the server list).
- Licence keys apply per device.
- `fsip inspect`/`verify` treats the root chain like the client (only 404 is the end); the specification was
  changed accordingly (A4, change 2027-01-E).
