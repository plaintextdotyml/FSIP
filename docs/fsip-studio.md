# FSIP Studio: running your own store

FSIP Studio is the application for operators of an FSIP store. With it you create your store, describe items,
upload new versions and publish, without a command line. This guide assumes no prior knowledge.

![Welcome screen](images/studio-01-welcome.png)

## First things first: where are the keys?

Studio runs **on your own computer**, not on the server.

- Everything that customers later verify as "genuine" is **signed on your computer**: product pages,
  releases, the list of current files.
- The key files are encrypted with your passphrase (as with `fsip`). If you want, the computer remembers the
  passphrase in the system keychain (GNOME Keyring, macOS Keychain, Windows Credential Manager).
- **Only finished, signed files** go to the server. The server checks them, stores them and serves them. If
  the server is hacked, the attacker still **cannot publish anything in your name**: the keys are missing.
- The only exception, and only if you agree: the server may renew the **timestamp** (the confirmation "this
  state is current", which expires after a day). This keeps the store valid even when your computer is off.
  It cannot change any content with it.
- The **root keys** (they decide which other keys are valid) belong on a USB stick in a drawer. Studio helps
  you copy and remove them.

## 1. Set up a server

You need a Linux server (Debian, Ubuntu, Fedora, Rocky, …) with SSH access and a domain for the store, for
example `store.example.com`. Studio does the rest through **Set up a server**, either in the "Server" step
when creating the store or later under **Store → Server**. You do not have to do anything by hand on the
server.

![Set up a server](images/setup-01-connect.png)

### What you enter

1. **Server address, SSH port and user**, as your hosting provider names them. Usually `root`; another user
   needs `sudo` (Studio then asks for the sudo password).
2. **Sign-in:** preferably with an **SSH key**. Studio shows the keys from `~/.ssh` and can use the
   `ssh-agent`. A password works too.
3. **Check the server's fingerprint.** The first time, Studio shows the fingerprint (`SHA256:…`, like
   OpenSSH). Compare it with the one your hosting provider shows, or with
   `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub` on the server's console. Studio only signs in after you
   confirm; before that no password is sent to the server. If your computer already knows the server
   (`~/.ssh/known_hosts`), Studio says so. **If the fingerprint differs from a known one, Studio stops
   immediately.** This happens after a reinstall, or when someone redirects the connection. Ask your hosting
   provider before you continue.

![Check the fingerprint](images/setup-02-fingerprint.png)

### What Studio checks first (read only)

Studio looks at the server **without changing anything**: system and architecture, free disk space and
memory, systemd, who uses ports 80 and 443, which web server runs and which sites it already serves ("Caddy
is already serving 3 sites: …"), firewall, SELinux and whether FSIP is already installed (in which case Studio
repairs and updates instead of installing again). Anything that does not fit is shown clearly, together with
what to do, e.g. "Port 443 is used by an unknown program".

![What Studio found](images/setup-03-survey.png)

If **Caddy, nginx or Apache** already serves other sites, FSIP gets **its own entry** there; the other sites
stay as they are. With Caddy this is a separate file `fsip.caddy` next to the Caddyfile and an `import` line;
Caddy obtains the certificate itself. With nginx and Apache the certificate comes from certbot (if certbot is
missing, Studio offers to install it). If no web server is running, `fsip-serverd` handles HTTPS itself
(Let's Encrypt on port 443, redirect from port 80). Studio does not change Traefik or Docker proxies; the guide
for those is in [server-operations](server-operations.md).

### Domain and DNS

Studio suggests the store's domain and checks **before** any change whether it points to the server. If not,
it shows exactly which record is missing at your domain provider (type, name, value, ready to copy).
**Check again** checks immediately, **Check every 30 seconds** waits until the record has arrived.

![DNS record missing](images/setup-04-dns-record.png)

Also: deployment mode (one server; load balancers and Kubernetes are set up by hand following
[server-operations](server-operations.md)), customer accounts (none or OpenID Connect) and private/commercial.

**Optional hardening** (everything off by default, each with an explanation): a firewall that only allows
SSH, HTTP and HTTPS (Studio shows which other services would no longer be reachable from outside), automatic
security updates, turning off SSH password sign-in (only if you just signed in with a key; Studio first checks
that a second key sign-in works) and turning off root sign-in (only if there is another user with sudo).
Anyone who loses their key afterwards can only reach the server through the hosting provider's console.

### The plan: review first, then confirm

Before anything changes, Studio shows a numbered list of **all** changes: user `fsip`, folders, program in
`/usr/local/bin`, configuration in `/etc/fsip`, hardened systemd service, web server entry (or its own TLS),
firewall ports, the admin key of this computer. Nothing runs until **Set up server** and a second confirmation.

![Plan](images/setup-06-plan.png)

Then everything runs step by step, with progress. Every step can be repeated (what is already correct stays).
Changed files (e.g. the Caddyfile) are backed up with a timestamp first
(`Caddyfile.fsip-backup-20261213-101500`), new web server configuration is checked (`caddy validate`,
`nginx -t`, `apachectl configtest`) and only then **reloaded, not restarted**. **If a step fails, Studio rolls
back everything this session changed**; existing services keep running as before.

![Progress](images/setup-08-progress.png)

![Failure with rollback](images/setup-14-failed-rolled-back.png)

A log without passwords is then stored in the project folder under `logs/`.

### The server program comes from Studio

The server downloads **nothing from the internet**. Studio ships `fsip-serverd` for Linux (x86_64 and
aarch64), uploads the matching program and checks its SHA-256 checksum **on the server** before installing
it. For an unknown architecture Studio says so clearly and changes nothing.

### Pairing without a code

Studio generates its **admin key** on your computer and registers only the public part with the server over
the SSH connection (role "owner"). Then it connects through the administration interface (`admin@1`, at
`https://<domain>/fsip-admin`), compares the server ID with your store, and only then is the setup considered
complete. If that fails (e.g. port 443 closed from outside), Studio rolls back here too.

![Done](images/setup-09-done.png)

At the end you see the address, the server ID, what was set up, where the configuration lives and how to
remove everything again. **Open in client** opens the FSIP client with the address, **Copy address** copies it.

### Why root is needed only once, and what applies afterwards

- **Studio needs root rights (or sudo) only for this one setup**, to create the program, the service and the
  web server entry. Afterwards **Studio closes the SSH connection and forgets passwords and passphrases**.
  They were only held in memory (overwritten when discarded), were passed to `sudo` only via standard input
  (never on a command line) and are not stored in any file or log. Only the server's address, port, user and
  fingerprint are saved.
- **From then on Studio only talks over `admin@1`**: every request is signed with the admin key, with a
  timestamp and a nonce. The `fsip-serverd` service runs as its own unprivileged user `fsip` (systemd
  hardening: read-only system, writes only to `/var/lib/fsip`).
- Your **signing keys never go to the server.** If the server is taken over, nobody can publish in your name
  (see above).
- For **Update server program** and **Remove FSIP from server** (under Store → Server) you sign in over SSH
  again, with the same flow: fingerprint, plan, confirmation, rollback on error.

### Afterwards under Store → Server

- **Server status**: version, uptime, memory and the server's latest warnings and errors (over `admin@1`).
- **Update server program**: uploads the `fsip-serverd` from this Studio version, checks the checksum on the
  server and restarts the service (running requests may finish). On error the old program comes back.
- **Remove FSIP from server**: removes the web server entry (checked, reloaded), stops the service and removes
  program and configuration; the data (database and store files) can be kept. Other sites stay.

![Server status](images/setup-10-server-status.png)

### Updating the server

A server set up with an older Studio version is brought up to date with **Update server program** (or by
running **Set up a server** again on the same server; Studio recognises the installation and keeps data and
pairing). The plan shows every step:

1. **Replace the program**: the new `fsip-serverd` is uploaded and its SHA-256 checksum is checked before the
   swap and again at the destination; the old program is kept as a backup.
2. **Extend the configuration** (`fsip-serverd config-upgrade`): missing new keys (e.g. `profiles.device`,
   `profiles.spaces`, `profiles.realms`, `profiles.notices`) are appended with comments; existing settings are
   never overwritten. The server first creates a backup `<file>.fsip-backup-<time>`; if the new file is
   invalid, the old one comes back.
3. **Database**: at startup the server adds missing tables itself (SQLite and Postgres, only additions, nothing
   is deleted). Admin keys, audit log, codes and replay tables are kept (migration test with an old database).
4. **Restart with draining**: running requests may finish; then Studio checks `/readyz` and the version. If a
   step fails, Studio reverts the previous steps in reverse order (old program, old configuration).

Afterwards the new profiles and endpoints are available. If the store needs new settings in the published
state for them (access areas, text feedback), Studio shows "Publish again to use the new server features" at
the end, with a reason and a button to publish.

### In the cloud: "Set up for the cloud…"

Under **Store → Server**, **Set up for the cloud…** guides you through the "cloud-native" mode
([server-operations](server-operations.md) section 6) in eight expandable steps that can be ticked off (the
first open step and every step with a failed check are expanded): object storage, CDN in front of the chunks,
Postgres and Redis, Kubernetes with `deploy/helm/fsip-server` (a ready `values.yaml` with domain, server ID and
bucket to save or copy), secrets, DNS and TLS at the ingress, pairing Studio and publishing, and a test from a
client's point of view. Every step explains briefly, lists the commands to copy and, where it is possible from
outside, **Check** verifies the result: a presigned test link to the bucket, a chunk through the CDN with a
cache header, `/readyz` via `kubectl port-forward`, DNS pointing to the ingress, `admin@1` answering the same
six times (all instances), verification like a client. The state is stored per store in the project
(`state/cloud-guide.json`). Studio creates nothing at any provider and needs no credentials; provider names are
only examples.

### Diagnosis: "Run diagnosis" and "Check over SSH…"

Under **Store → Server → Diagnosis**, **Run diagnosis** checks the store the way a customer's app sees it:
over the public internet, not over `admin@1`:

| Check | Green | Red or yellow means |
| --- | --- | --- |
| DNS | Domain points to the server (address from the SSH access) | No address or a different one |
| Certificate | Valid for the domain, expiry date | Invalid, unreachable, expires soon |
| `/.well-known/fsip.json` | Present, same server ID | `404`, another error, another store |
| `{pub}/timestamp.json` | Present, not expired | Missing or expired |
| `admin@1` | Program version | Unreachable, old server program |
| Storage | Store folder writable (`GET {admin}/status` names the effective paths) | Not writable, last publish failed, read/write errors |
| Consistency | Publicly visible = published according to the server | The server has version n, the internet shows nothing or something older |

Every finding says what to do. **Copy report** copies everything as text without secrets (for support). After
every **Publish**, Studio runs the same public check and reports "Your store is online", or the cause.

**Check over SSH…** asks for the SSH sign-in like the wizard (the host key is checked, passwords stay in memory
only), then only reads: `fsip-serverd check` as the service user `fsip` (sees permissions like the service), the
contents of the data and store folders, the paths from the configuration and `journalctl -u fsip-serverd -n 50`.
Nothing is changed; the connection is closed afterwards.

After publishing, the server reads back every written file and reports an error instead of success if it did
not arrive. A file that exists but is not readable for the service results in `500` with a log entry instead of
a silent `404`. Published files are readable by everyone (`0644`, folders `0755`), even under the service's
`UMask=0077`.

### Without the wizard

On the server itself it works as before:

```sh
fsip-serverd setup
```

At the end, the wizard shows the **admin address** and a **pairing code**, for example
`ANXR-EEQG-3MRW-S4K6-P` (valid once, for at most 15 minutes; a new code with `fsip-serverd admin pair`).
Enter them in Studio under **Connect with a pairing code**.

## 2. Create a store

Start Studio → **Create store**. Four steps:

1. **Store**: name, domain (e.g. `store.example.com`), publisher, project folder and passphrase. Teams can
   create several root keys under "Several people hold the root keys"; then e.g. 2 of 3 people must sign every
   key change.
2. **Legal details**: private or commercial, name, address, e-mail, register, VAT ID. For commercial stores
   this is mandatory; otherwise Studio does not publish.
3. **Server**: Studio shows your store's **server ID**. It is your store's fingerprint; customers can compare it
   when adding the store. **Set up a server** sets up the server over SSH (section 1); for a server that is
   already running, enter the admin address and pairing code under **Connect with a pairing code**. Studio
   checks that the server belongs to this store (same server ID or still empty) and adds the server's timestamp
   key to your root.
4. **Backup**: plug in a USB stick, enter the folder (type it or use **Choose folder…** for the system's folder
   dialog), **Copy root keys**. Studio verifies the copy and, if you want, removes the root keys from this
   computer. Paths may start with `~`; relative paths are relative to your home folder (`Documents/FSIP` =
   `~/Documents/FSIP`). If the folder does not exist, Studio asks whether to create it. For a typo such as
   `/alex/Documents/…` it suggests `/Users/alex/Documents/…`; "No permission to write here" and "Not enough
   space" say what is wrong.

![Pair the server](images/studio-04-server-id.png)

**Remembering the passphrase:** with "Remember on this computer" (on by default if a keychain exists) the
passphrase is stored in the system keychain: the login keychain on macOS, Credential Manager on Windows, the
Secret Service on Linux. Studio is built with the native store for each system (`keyring` with
`apple-native`/`windows-native` or Secret Service, never the in-memory mock); if no keychain is available,
Studio says so and asks every time. Clicking a store under **Recent stores** then opens it immediately;
**Open the last store on start** (Keys → This computer, on by default) opens the last used store at startup. If
the saved passphrase no longer fits, Studio asks with the note "The saved passphrase no longer opens this
store"; the newly typed one replaces the entry. **Forget saved passphrase** (Keys → This computer) deletes it.

You open an existing store with **Open store**, including folders created with `fsip init`. Where the project
folder is located is shown on the overview and under **Store → General** (with **Show in Finder**). Every new
Studio version opens projects of older versions unchanged (tested with `apps/studio/core/tests/compat.rs`).

The **overview** shows a few key figures at the top (Items, Published, Unpublished changes, Server) and below
only what needs attention: one line each with a symbol, a short sentence and an action (the explanation is in
the (i)). It always shows the next step: without a server **Set up a server**; if the server is unreachable,
**Check connection** (and **Set up a server** if it is not set up yet); if it is connected but nothing is
online yet ("Online: Not yet"), **Publish**. You can run the wizard again for an already paired store
(Store → Server); it recognises an existing installation and repairs it.

## 3. Create items

**Items → New item.** The list shows each item's ID (selectable, with a copy button) and its state: **Draft**
(never published), **Published** (online as shown here), **Changed** (changed here; customers still see the
published version). Everything saved stays on this computer until you publish.

When creating an item, Studio checks the **item ID as you type** (format, already in the project, already
published on the server) and suggests one: the store domain reversed plus the name, e.g.
`store.lantern.example` + "Snake" → `example.lantern.snake`. Below it says "Cannot be changed later." (the only
visible field hint: a required format; all other hints are in the (i) next to the label). If the icon or age
rating is missing, the page shows a line at the top with "Add icon"/"Add rating" (it blocks nothing).

The tabs:

- **Product page**: item ID (fixed forever, e.g. `org.example.notes`), name, short text, description in
  Markdown with live preview, categories, tags.
- **Images**: icon and screenshots by drag and drop (or by entering a path). Studio checks the format (PNG,
  JPEG, WebP), the size (icon square, at least 128 px, at most 1 MB; screenshots at least 320 px wide, at most
  4 MB) and asks for an image description.
- **Age rating**: self-rating or official rating (USK, PEGI, IARC) with certificate number, reasons
  (descriptors), interactive elements and optionally the official rating mark as an image (only with the right
  to use it).
- **Access and price**: free, with sign-in, only with an entitlement, purchase; gross price and shop page.
  **Markets**: countries in which the item is offered (`DE, AT` or `EU`). Customers elsewhere see "Not
  available in your country"; the server checks purchases against the billing country. There is no
  geolocation by IP address.
- **Releases**: see below.
- **Preview**: the product page exactly as the client shows it, optionally for another country.

![Editing a product page](images/studio-07-item-page.png)

### Relations: add-on, extra, related *(change 2027-01-J1)*

Under **Product page → Belongs to** you set what an item belongs to: "On its own", "An add-on" (for another
item; Studio adds it to that item's `addons`, and both count as changed) or "An extra" (usable on its own, e.g.
a soundtrack or artbook). Rule of thumb in the (i): same price and same version as the game → component
(Releases → Components…); sold or updated separately → add-on; usable without the game → extra. An add-on gets
its own folder in the game's installation folder under "Folder in the game" (empty = item ID). It may never
replace files of the game: the check before publishing reports "Add-on would replace files of its game" with
the affected paths (all platforms, all components). "Related items" fills "More from this store"; items of the
kind "Collection" list their items under "Contains". Studio rejects new IDs that would be a reserved link
scheme (`fsip`, `http`, …).

## 4. Upload a new version

**Releases** shows the existing versions at the top (version, platforms, state; "Upload now" as the only
button, "Add platform" and "Revoke…" in the "…" menu) and below that **New release** as a **platform matrix**:
version once, channel (**Stable**, **Beta**, **Alpha**, **Development**; the effect of the channel as a
tooltip) and update rule (optional, recommended, required, security update), then only the rows that contain
something, and a row **+ Add platform** (menu with the free targets: Windows x64/arm64, macOS
universal/arm64/x64, Linux x64/arm64, "Any platform" for documents and media; Android later), which also serves
as a drop area for several builds. "What's new" appears once below the matrix and applies to all platforms.

- **Drop**: drag several builds at once from Finder or Explorer onto the area (or onto a specific row). Studio
  recognises the operating system and architecture of each build (Windows from the PE header (`.exe`; `.msi`
  with a note), macOS from `.app` and Mach-O (including universal), Linux from the ELF header (including
  `.AppImage`)) and puts it into the matching row. `.zip`, `.tar.gz` and `.tar` are extracted safely (no paths
  outside, links only inside, at most 8 GB). Studio cannot open a `.dmg` without administrator rights; drop the
  `.app` from it instead.
- **Choose file…** / **Choose folder…** per row open the system dialog. Typing a path is only possible under
  "Advanced".
- Per row: launch file (suggestion: Windows `.exe`, macOS `X.app/Contents/MacOS/X`, Linux executable),
  shortcut, minimum system version.

**Pack and sign** packs all filled rows. Studio splits the files into chunks, encrypts and signs them and shows
per platform how many chunks are new and how many it shares with other platforms ("Shares 77% of its pieces
with macOS universal"): identical game data is uploaded only once.

Every release shows its state: **Only on this computer**, **Uploaded, not published** or **Published**.
**Upload now** uploads chunks and manifests without publishing: they are on the server, but no timestamp,
snapshot, catalog or release list refers to them, so they are invisible to customers. The later **Publish**
then only switches over. "Who can get a release?" explains: everyone gets Stable, anyone who switches in the
client gets Beta/Alpha/Development (the release list is public and signed, so not secret); areas only for
signed-in users are specified but not built yet ("Coming later"). Releases built by another device appear as
"Published, no local build" after "Get from server".

**Add platform** (for the newest version): a version can be published for macOS first and extended with
Windows later, in the same release (same `seq`, like `fsip release` for another target). Older versions cannot
be extended; use a new version number instead. **Revoke** withdraws a version.

![Empty matrix](images/release-1-matrix-empty.png)
![Three builds detected](images/release-2-three-builds-detected.png)
![Packed, chunks shared](images/release-3-packed-reuse.png)

### Posts of a news feed *(change 2027-01-J)*

An item of the kind **News feed** has the **Posts** tab: the posts newest first (pinned ones at the top) with
date, type, title and one line. **New post** or a click on a row opens the editor: type (News, Devlog, Patch
notes, Event, Sale), related item, title, one line, start and end for events and sales, the release number for
patch notes, **Notify** (Don't notify, In the bell, Alert; the (i) explains the client limits: at most one
system notification per day and store, only if the user allows it), "Pin to the top", text as Markdown with
preview ("Insert picture…" inserts an image) and a cover image with required alt text. It is saved in
`items/<feed>/news.json` (the Markdown source next to it under `posts/<id>.md`) and published with the next
publish as signed files `news/<feed>/…` and `posts/<feed>/<id>`.

### Components *(change 2027-01-J1)*

**Releases → Components…** defines which parts customers can choose when installing (HD textures, languages,
server program). Per component: name, files (folders and patterns such as `data/hd/**`, `bin/server*`),
preselection (No, Yes, By language); under "Details" ID, languages, "Needs" and group. Saved as
`items/<id>/components.toml`, with the same IDs on every platform; applies from the next release. The preview
shows files and size per component in the newest packed release; a rule without matches appears as a notice
("No file matches") and is a warning when publishing. The release list names the components of every version.

## 5. Publish

**Publish** shows the **comparison with the server** at the top and below it **Changes to publish**: every
changed item (Draft, Changed, Removed here) with a checkbox and versions ("1.0.0 to 1.1.0"), and the store
settings (name, colour, sections, legal notice, delivery) as a separate row. Unchecked items keep their last
published state on the server: Studio remembers the published state of each item
(`state/studio-published.json`) and puts it into the new snapshot for items that were not selected (same signed
files, same version). Studio takes over older projects losslessly from the output folder of the last publish.

**Project ↔ server comparison** (when opening, on the overview and before every publish): **In sync**, **Local
changes not published**, **Server is ahead** (another device or a second admin published) or **Diverged**
(both). In the last two cases Studio blocks publishing, because it would overwrite the other state, and offers
**Get from server**: a preview of the changes, after which Studio takes over product pages, release lists,
manifests, images, store information, layout, new root versions and the version state. No keys and no builds;
chunks that exist only on the server are remembered by Studio (`state/remote-objects.json`), so that the next
publish does not ask for them. The old state is saved first under `backups/before-get-from-server-…`; drafts
that were never published are kept.

**Publish** checks everything first. Below the title is the state ("Ready to publish, 3 notes"); the checks are
a compact list grouped by store and item and collapsible (groups with errors are expanded); each row has a
symbol, a short sentence, an (i) and **Fix**:

- Studio checks: legal notice (mandatory for commercial stores), items without a release, no items yet (only a
  note: an empty store can also be published; the client then shows "This store is empty"), missing age
  rating, placeholder icon, description too short, purchase without a shop, root keys still on the computer,
  root expires soon.
- Dry run on the server: the server checks everything like `fsip verify` (signatures, hashes, versions,
  mandatory information of the declared country profiles) without publishing anything. Studio already
  uploads missing chunks in the process.

Then **Publish**. The server switches atomically: first all chunks and manifests, then catalog and list, the
timestamp last. If the connection drops in the middle, the old state stays valid; on the next attempt Studio
only uploads what is missing.

![Before publishing](images/studio-14-publish-check.png)

Clients then see the new version the next time they refresh:

![In the client](images/studio-22-client-product.png)

## 6. Store settings

**Store** has the tabs General, **Look**, Legal details, Delivery and Server. General: name, sections of the
start page (including a search field at the top, filters as tiles by type, system or tag), default markets for
new items. Legal details: legal notice. Delivery: parallel and resumable downloads. Server: disconnect, trust
server keys afterwards, server status, update the server program, remove FSIP from the server.

### Start page: "Opens on" *(change 2027-01-J1)*

Under **Store → General → Start page**, "Opens on" chooses between "Store front" and an item. With an item, the
client opens the store directly on its product page (layout `start`); store name, trust symbol, account and
legal line remain. If the store has exactly one main item, Studio suggests this as a line ("Open your store
directly on …", "Use"). If the item is missing when publishing, that is an error.

### Look

Under **Store → Look** you design how your store looks in clients (profile `look@1`). The settings are on the
left, on the right a **live preview** with exactly the renderer the client uses
(`apps/shared-ui/shared/look`), with your real items.

- **Templates:** Clear, Arcade, Magazine, Nature, Pixel, Winter, Cinema: very different starting points. One
  click applies the template with your colour; then you adjust it.
- **Colour:** accent colour from the palette or as `#rrggbb`. You do not need to check contrast yourself: the
  validator corrects combinations that are too weak and shows every correction as a note.
- **Type:** font for titles, headings and text from the font library `fonts@1`. Controls always keep the
  client's font. Studio accepts your own font files, but clients show the fallback font for now (see below).
- **Tiles and density:** shape of the tiles, aspect ratio, response to the pointer, spacing.
- **Motion and effects:** the store's motion level and one effect per surface from the library (snow, stars,
  grain, waves, light rays, soft particles, aurora, grid, lines, vignette). The validator rejects flashing
  motion.
- **Media:** images, patterns, animated images and a video for the header by drag and drop or "Choose file…".
  Every file is checked immediately (format, size, flashes; for video: no audio track, at most 1920 × 1080,
  30 fps, 20 s, 8 MB). Allowed: PNG/APNG, WebP, JPEG, WebM (VP9/AV1), MP4 (H.264), WOFF2, vectors in the FSIP
  format. SVG is never served.
- **Schedule:** seasonal looks (e.g. winter from 1 December to 6 January) with their own colour and effect.
  With the date field of the preview you can see how the store looks on a given day.
- **Preview:** store or product page, light or dark, 900/1280/1920 px wide, motion Full/Reduced/Off and "Design
  off" (how customers who have turned off store designs see your store).
- **Check bar** below the preview: files (MB of 16 MB), layers, effects, motion and the state ("Ready", number
  of corrections or errors). "Details" lists every message with its location in the document; errors do not
  prevent saving, but they prevent publishing.

**What is not possible, on purpose:** the look cannot change or cover the client's buttons, prices, age rating
plaques, legal information or security indicators; they sit on their own protective plates. The frame bar with
the store's name and fingerprint always keeps the client's appearance. Customers can turn off store designs
completely or partly ("Use store designs", "Motion in stores", "Store fonts", "Play videos in stores"), and
administrators can do so by policy.

The look is **saved** as `look.json` in the project folder (files under `assets/`) and published as the signed
document `look/v1`. "Use standard design" removes the look. Under Publish the look appears as its own change;
look errors appear in the checks like all others.

**Custom fonts:** a safe rebuild of WOFF2 files is not yet possible with the available Rust libraries. The
validator checks the header and table directory, but clients always use the specified fallback font from the
library (message `look.font.disabled`).

### Community *(change 2027-01-J)*

Ratings without text (`feedback@1`, level 1). A **Ratings** switch (off: clients show no ratings for this store
and the server accepts none), the **Scale** as a segmented control (Thumbs, Stars, Points; for Points "Allow
tenths"), **Only people who own the item** (sets `who` and `verification` to `owners`, otherwise `accounts`) and
optionally the address of the rules. Below that, the note from the EU profile on the authenticity of reviews and
a **Preview** with sample numbers exactly as the client shows them. Saved in `feedback.json`; effective with the
next publish. Without a connected server the switch cannot be saved.

Level 2 *(change 2027-01-J3)*: under "Texts from users" you can turn on review texts (Off/Optional/Required),
comments on news, "Helpful", "Check texts before they appear" and "Let everyone reply". Everything is **off** by
default; at first only the store can reply. On the first save with texts, Studio asks for the **duties
checklist** (reports and remedies, statements of reasons, complaints, transparency, UK Online Safety Act,
moderation, protection of minors; "Not legal advice"). The setting only goes through once every item is
confirmed; the confirmation is recorded in the server's audit log (`feedback.duties`) and in the project
(`state/community-duties.json`).

### Access *(change 2027-01-J2)*

Create areas ("New area"): title, short name and protection. **Server (recommended)**: codes on the server with
limit, expiry and revocation per person (choose "Area: …" under Accounts → Codes). **Link only (weaker)**: web
space only, access via link and passphrase. Studio always shows "Anyone who has the link can try passphrases
without limit.": there is no revocation per person, and the passphrase can be guessed offline (Argon2id with
128 MiB, your own passphrases at least 16 characters and 60 bits; the generated one with eight words is
recommended).

Per item you choose "Public", "Signed-in accounts" (`realms@1`) or an area. "New link…" creates a link and a
passphrase exactly once (copy them separately and send them separately). "Revoke" withdraws a link (with
"Change key too": new epoch; new and changed files only open with current links). **Leak check** builds the
store as for publishing and searches all public files for names, IDs and images of hidden items; publishing
aborts if anything is found.

### Moderation *(change 2027-01-J3)*

Queue (Reported, Waiting, Visible, Removed), "Remove…" with required fields (measure, reason, rule or law,
facts, source) and **Reason templates**, "Keep" and "Reply…" in the menu, **Appeals** (Keep decision / Reverse
with a reason) and **Transparency** (numbers, "Copy CSV"). User texts appear here only as sanitised text as well.

### Markets & legal

Wizard for country profiles and market rules (change 2027-01-I). **A tool, not legal advice**; this appears
unobtrusively next to each profile's date. Details in [country-profiles.md](country-profiles.md).

- The countries on the left (EU as the base, then DE, FR, ES, IT, GB, US, CA, MX, JP; Russia last with a lock).
  On the right, per country: **Off**, **Country rules** (the profile is declared in `legal.profiles`; clients
  then enforce mandatory flows) or **Restricted** with "Free content only", "Documents only", "Demos only" or
  "Show but don't sell" (market rule in `markets.json`; clients hide items, the server rejects other purchases).
- **Questions**: the profile's questions ("Do you sell to consumers?" …); a tick sets the condition that rules
  depend on. The answers stay in `studio.json`.
- **Missing for a full sale**: mandatory information that is missing for a full sale in the country, directly
  as a field with "Save" (e.g. the page 特定商取引法に基づく表記 for Japan, a cancellation page for
  subscriptions in Germany, an accessibility statement).
- **Checklist**: every rule of the profile with its state (met, missing, check yourself) and level.
  *(Change 2027-01-J)* Instead of the profile text, the **operator hint** is shown (one English sentence: "If
  you sell to consumers in the EU …, you need …"); the (i) names what to do in Studio, the profile text, the
  legal basis and the confidence level. If information is missing, **Fix** leads to the field. **Learn more**
  opens the sources: official ones first (publisher, title, host), others under "Commentary"; Studio only opens
  an address after a second dialog has shown the host, and only `https`. Without an established official
  reference, "Official source pending" is shown. Below the checklist: "Not legal advice. Checked <date>." and,
  after the profile's review date, "This note may be out of date." Conditions that Studio can derive itself are
  set without asking: ratings on (Community) → `feedback_reviews`, a news feed → `news_feed`, an offer post
  with "Alert" → `news_sale_alerts`.
- **Russia** and the embargoed countries are blocked (in `legal.markets_exclude` in new stores). "Unlock" opens
  a dialog with the profile's sanctions notice; unlocking requires a name and a confirmation. Studio does not
  assess whether a delivery is permitted. The confirmation is recorded in the server's audit log (Keys → Audit
  log); "Lock again" withdraws it.
- **Before publishing** Studio checks the declared profiles (`must` blocks, `should` warns, `unclear` informs),
  the market rules and unlocks; "Fix" leads here.
- The "Legal details" form keeps all information entered here.

## 7. Accounts

**Accounts** (needs the connected server):

- **Rights**: grant an entitlement to an account or withdraw it (e.g. after a purchase outside the store).
- **Codes** *(change 2027-01-J)*: batches of redemption codes. The list shows per batch the name, items,
  redemption period, passphrase, "9 of 25" redeemed and the state (Active, Scheduled, Ended, Paused, Revoked).
  **New codes** asks for items, number, redemptions per code, redemption period, how long the entitlement lasts
  and optionally a passphrase ("Generate" suggests five words). Studio then shows the codes **exactly once**:
  copy them, save them as CSV or copy them as links (`fsip://<host>/unlock?sid=…#c1.<code>`); the server only
  stores hashes. "Revoke…" in the row's menu withdraws the batch; if you want, the entitlements granted with it
  end too. After many failed attempts the server pauses a code (state "Paused").
- **Reports**: handle reports under the Digital Services Act: set the status, give reasons for decisions.
- **Statistics**: downloads per item, counted at the server, without personal data.

## 8. Keys and devices

**Keys**:

- **Signing keys**: which role has which key and where it is stored; **Replace key** rotates a key (new root
  version; needs the root keys).
- **Publishers**: allow other publishers to sign their own items with their own key (delegation). They never
  get your keys.
- **Devices**: computers with an admin key. You pair new devices with a pairing code; roles: Owner
  (everything), Publisher (only upload certain items), Support (entitlements, codes, reports), Read only.
- **Audit log**: every change on the server, chained by hashes. Studio remembers the last state and reports
  when entries are missing or have been changed.
- **Backup**: copy the root keys to the USB stick or bring them back for a key rotation.

## Without a UI: `fsip push` for CI

The same is available on the command line for build servers:

```sh
fsip admin keygen --out ci-admin.key            # admin key of the CI machine
fsip admin pair --server https://store.example.com:8444 --key ci-admin.key \
  --code XXXX-XXXX-XXXX-XXXX-X --name CI          # pair once (role from the code)
fsip push my-store --server https://store.example.com:8444 --key ci-admin.key
                                                # sign, upload only what is missing, publish
```

Details: [fsip-cli](fsip-cli.md). Running the server: [server-operations](server-operations.md).

## Frequently asked questions

**"The server's fingerprint has changed".** Studio stopped before sending anything. If the server was
reinstalled, remove the old entry (`ssh-keygen -R <address>` and the line in `known_hosts` in Studio's data
folder) and compare the new fingerprint with the one from your hosting provider. Otherwise: do not continue,
ask your hosting provider.

**"Port 443 is used by an unknown program".** Another program that Studio does not know holds the port. Stop it
or serve your sites with Caddy, nginx or Apache; then FSIP gets its own entry there.

**"The server does not answer at …/fsip-admin".** The setup ran through, but the administration interface was
not reachable from your computer (DNS not yet propagated everywhere, port 443 closed in the hosting provider's
firewall). Studio rolled back; fix the cause and start again.

**The pairing code is rejected.** It is valid only once and for at most 15 minutes. `fsip-serverd admin pair`
creates a new one.

**"The server belongs to another store".** The server's server ID does not match this project. Check that you
opened the right server or the right project.

**"The root keys are not on this computer".** Studio needs the root keys for a key rotation:
**Keys → Backup → Restore**, then back them up and remove them again.

**I forgot the passphrase.** Without the passphrase the keys cannot be decrypted, not even by the developers of
FSIP. Keep it like a house key.

**Can I go back to an older version?** The server rejects rollbacks, even from admins, so that nobody can push
an old, vulnerable version onto customers. For emergencies there is `fsip-serverd admin allow-rollback` on the
server: once, and recorded in the audit log.
