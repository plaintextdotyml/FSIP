# `fsip`: packaging tool for static FSIP stores

`fsip` (crate `crates/fsip-cli`) is the "static with a packaging tool" path from the server part of the
specification: a store without a backend that consists of a folder of signed, content-addressed files
and can live on any web space or CDN. Selling without a backend is possible with licence keys (A8).

## A store in 10 minutes

```sh
cargo build -j2 -p fsip-cli            # binary: target/debug/fsip
export FSIP_PASSPHRASE='a long, random passphrase'

# 1. Create the project: keys, root/1.json, fsip.toml, legal.json
fsip init my-store --name "My Store" --origin store.example --publisher "Example Studio"
#   → note the server ID and publish it on your website / via DNS `_fsip.store.example`
#   → fill in legal.json (name, address, e-mail and country; A10). `fsip init` presets no
#     country: set "country" to the operator's ISO country code before publishing
#   → move keys/root-*.key.json to a USB stick (see "Key security")

# 2. Register an item
fsip -C my-store add --item org.example.game --kind app --name "Game" \
     --description description.md --icon icon.png --category games

# 3. Pack a release (once per target; same version = same seq)
fsip -C my-store release --item org.example.game --version 1.0.0 --os windows --arch x64 \
     build/win --changelog changelog.md --launch game.exe --shortcut
fsip -C my-store release --item org.example.game --version 1.0.0 --os linux --arch x64 \
     build/linux --changelog changelog.md --launch game

# 4. Publish and verify
fsip publish my-store --out www
fsip verify www --server-id sha256:…            # inspector, verifies like a client
rsync -a www/ webspace:/var/www/store.example/   # only new files are transferred

# 5. Try it locally (add origin localhost:8080 at init)
fsip serve www --port 8080
fsip verify http://localhost:8080 --chunks
```

For the next release, steps 3 and 4 are enough. `examples/demo-store/build.sh` runs through all of it
(two items, three operating systems, an update, an offline bundle).

After that, renew the timestamp regularly (for example daily with cron):

```sh
fsip renew my-store --out www && rsync -a www/ webspace:…
```

## Commands

| Command | Effect |
| --- | --- |
| `fsip init <dir> --name --origin … [--root-keys N --root-threshold M] [--fanout 16\|64,64\|flat]` | Project, root keys (configurable threshold, default 1 of 1), role keys `targets`/`snapshot`/`timestamp`/`entitlements`, `root/1.json`, `fsip.toml`, `legal.json`, `.gitignore` |
| `fsip add --item <id> --kind <kind> --name … [--description md] [--icon] [--access] [--category] [--tag] [--external-purchase-url] [--age-ratings file.json]` | Create or change a product page. Markdown → description blocks (headings, paragraphs, lists, code, notes, images as assets; inline Markdown stays in the text and is rendered safely by the client). Short text = first paragraph without Markdown, cut at a word boundary. Without an icon a built-in placeholder icon is used (`catalog::PLACEHOLDER_ICON_SHA256`; clients may replace it with their own tile). `--age-ratings`: list `age_ratings` per A10 (required: `label.text`, a known `type`, `regions`; self-ratings are never `legal`), sets `rating_age` from the entry for `*`. `--rating-badge USK=usk-16.png --rating-badge-alt "USK=Official age rating: USK 16"`: official rating mark as `label.badge` (PNG only, ≤ 512 × 512 and ≤ 256 KiB, alt text required, only with `source.method` `authority`/`iarc` and a `certificate`; only with the right to use it). Warns if a level does not match the system's table. The deprecated `label.icon` is no longer written |
| `fsip release --item --version --os --arch <build-dir> [--channel] [--changelog md] [--update-policy optional\|recommended\|required\|security\|required_by:<RFC3339>] [--rollout %] [--launch exe] [--shortcut] [--protected] [--publisher-key file]` | Pack a build folder: content-defined chunking (Gear CDC), zstd, with `--protected` AES-256-GCM with key epochs; manifest parts per bucket (first byte of SHA-256(path)); sign the head with `targets`; extend the release list |
| `fsip publish <dir> --out <static> [--prune] [--force-snapshot] [--look on\|off]` | Always checks an existing look (errors prevent publishing; `--look off` publishes without a look and without the `look` profile). Signs all `targets` files (the version only increases on change), checks consistency, writes the snapshot tree with the delta list, timestamp and server manifest; output in the standard layout |
| `fsip look check <dir> [--file f] [--json]` | Check the look (`look.json` or a template from `[look]` in `fsip.toml`) with all files like a client does (`fsip-look`): schema, budgets, media, flashes, contrast, variants; messages with code and JSON pointer, exit code ≠ 0 on errors |
| `fsip look preview-json <dir> [--file f] [--at RFC3339]` | Print the resolved look (what clients draw from; with `--at` for seasonal variants) |
| `fsip look new <dir> --template <name> [--force]` / `fsip look templates` | Create `look.json` from a template (klar, arcade, papier, natur, pixel, winter, kino), with sample files under `assets/` / list the templates |
| `fsip renew <dir> --out <static> [--snapshot]` | New timestamp; new snapshot only if it would expire before the next timestamp (or `--snapshot`) |
| `fsip keys list` / `fsip keys rotate --role <role> [--out <static>]` | Show / rotate keys (`root`, `targets`, `snapshot`, `timestamp`, `entitlements`) through a new root version |
| `fsip keys export --role entitlements --out <file> [--plain]` | Role key for `fsip-serverd`: resealed with the passphrase of the `export` scope (`FSIP_PASSPHRASE_EXPORT`), with `--plain` as a hex seed for a secret store. Never `root`, never overwrites, permissions 0600 |
| `fsip keys export --content <id> --out <file> [--plain]` | Content keys (all epochs) of a protected item as `fsip-content-keys-v1` for the server's `content_keys_files` |
| `fsip delegate keygen --out <file>` | Generate a publisher key (at the publisher; passphrase `FSIP_PASSPHRASE_PUBLISHER`), prints the public key |
| `fsip delegate add --name <n> --key <pub\|file> --items a,b [--threshold N]` / `remove --name` / `list` | Delegation in a new root version (A4): manifests of these items additionally need the publisher's signature. An item can be in at most one delegation |
| `fsip license add --item <id> --count N \| --key K` / `license list` | Issue licence keys and add them to all protected manifests |
| `fsip revoke --item <id> --seq N` | Revoke a release (`revoked`) |
| `fsip verify <https://…\|folder\|file.fsipbundle> [--server-id] [--chunks]` | Inspector: root chain, origin, timestamp, snapshot including nodes and deltas, all `targets` files, manifests and parts, chunks; exit code 2 on errors |
| `fsip bundle <static> --out x.fsipbundle [--item id] [--all-releases]` | Offline bundle (uncompressed ZIP, `index.json`); verifies the state first |
| `fsip add … [--markets DE,AT,EU] [--price "19.99 EUR"] [--image file.png=alt text]` | Markets (A6 `markets`: country codes, `EU` for all EU states, everywhere if omitted; clients hide the item elsewhere, the server checks purchases against the billing country, no IP geolocation), gross price as a price hint, screenshots (PNG/JPEG/WebP, ≤ 4 MiB, alt text required) |
| `fsip push <dir> --server <admin-url> --key <admin.key> [--dry-run] [--out]` | For CI: like `publish`, then upload only missing files over `admin@1` (chunks first, resumable), let the server verify them (inspector, versions, foreign signatures) and switch atomically. Signing happens only locally. With `[online] timestamp = "server"` the server takes over the timestamp |
| `fsip admin keygen --out <file>` / `admin pair --server --key --code [--name]` / `admin info --server --key` | Generate an admin key (Ed25519, sealed with `FSIP_PASSPHRASE_ADMIN`), register it with a pairing code (`fsip-serverd admin pair`), show role/versions/online keys |
| `fsip keys trust-server --server --key` | Add the server's online keys (timestamp, optionally snapshot) to a new root version and set `[online]` (needs the root keys) |
| `fsip serve <static> [--port 8080] [--bind 127.0.0.1]` | Static HTTP server for tests: `Content-Type`, `ETag`, `If-None-Match`/304, `Cache-Control` (`immutable` for hashed files, 60 s for `timestamp.json`) |

Global options: `-C <project>` (for `add`, `release`, `keys`, `license`, `revoke`), `--no-prompt`.

### Together with `fsip-serverd` (dynamic profiles)

If `fsip-serverd` serves the output folder and offers `{me}`, `[dynamic]` in `fsip.toml` describes the
information for the server manifest. With the `entitlements` profile, protected releases need no licence
keys; the server hands out the content keys through `{me}/keys/{item}`.

```toml
[dynamic]
me = "/fsip/me"
[dynamic.profiles]
auth = 1
entitlements = 1
[dynamic.auth]
issuer = "https://login.store.example/realms/fsip"
methods = ["oidc"]
required_for = "some"
registration = true
```

```sh
export FSIP_PASSPHRASE_EXPORT='another passphrase for the server'
fsip -C my-store keys export --role entitlements --out /etc/fsip/entitlements.key.json
fsip -C my-store keys export --content org.example.game --out /etc/fsip/game.content-keys.json
# fsip-serverd.toml: entitlements_key_file / content_keys_files; passphrase via FSIP_SERVERD_PASSPHRASE
```

The file format (Argon2id + AES-256-GCM, AAD bound to role and key ID or to the item) lives in the
crate `fsip-keyfile` and is used by both programs. The test `crates/fsip-e2e/tests/layout.rs`
ensures that every file from `fsip publish` is served by `fsip-serverd` under the same path.

### Project folder

```text
fsip.toml        configuration (name, origins, endpoints, validity periods, buckets, chunking, Argon2)
legal.json       the legal block of the server manifest
keys/            encrypted keys (never commit!), keys/retired/ for replaced keys
roots/<n>.json   signed root versions
items/<id>/      item.json (product page), releases.json, chunks.json (index for reuse)
assets/ objects/ content-addressed images, chunks, manifests, deltas
secrets/         encrypted content and licence keys
state/           state of the last publish (versions, snapshot, retention)
layout.json      optional: own layout instead of the standard layout
```

### Output (standard layout, A3)

```text
.well-known/fsip.json
fsip/pub/root/<n>.json   fsip/pub/timestamp.json
fsip/pub/{snapshot,snapshot-node,snapshot-delta,catalog,items,releases,manifests,layout,strings,search-index}/<hex>.json
fsip/pub/assets/<hex>    fsip/chunks/<hex>
```

Generated are `catalog/0` (head, up to 1000 entries directly, otherwise parts `catalog/1…n`), per item
`items/<id>` (with `platforms`, `updated`, `released` from the releases) and `releases/<id>`, a
standard layout (new items, a row per kind, categories, grid) with texts as `t:` keys,
`strings/en` (plus one file per language in `[server] languages`), and `search-index`.

### Rules that `fsip` enforces

- **seq** (A7): unique per item, increasing across all channels. Further targets of the same version in
  the same channel extend the newest release (same seq); duplicate targets are rejected.
- **Protected items**: `access` ≠ `free` requires `--protected` (all chunks encrypted), and vice versa.
  Unchanged chunks keep their hash and `key_id`; only new chunks get a new epoch (`e1`, `e2`, …).
  AAD of every chunk: `fsip chunk v1|<item>|<key_id>` (A13).
- **Reuse**: index `plain_hash` → chunk per item; identical chunks (also across operating systems) are
  neither stored nor signed again.
- **Consistency** (A6): `publish` aborts if an image, manifest, part or chunk is missing, a manifest does
  not match its release, or the layout points to unknown items.
- **Snapshot** (A6/A13): tree according to `fanout`, root with `deltas` (at most 32, newest first);
  `timestamp.snapshot.version` = root version. Unchanged state → no new root.
- **Retention**: old content-addressed files stay in place; `--prune` only deletes files that no still
  valid snapshot needs.
- **Reminders** (B3): a notice if the root expires in less than 14 days or `legal.json` is incomplete.

### Delivery and polling intervals (`fsip.toml`)

```toml
[delivery]            # server manifest `delivery` (A4)
max_parallel = 8      # concurrent requests per host, 1–32 (clients use 4 if omitted)
range = true          # `{chunks}` answers range requests

[poll]                # timestamp `poll` (A4/A9)
min_seconds = 300
max_seconds = 900
background_seconds = 21600   # clients in the background, 3,600–604,800
```

```toml
[online]              # online roles on the server (A14, admin@1)
timestamp = "server"  # the server renews the timestamp (FSIP Studio: default after pairing)
snapshot = "local"    # "server": the server only renews expiring snapshots with unchanged content

[look]                # standard layout without an own layout.json
accent = "#1f5fd1"    # accent colour; clients enforce contrast
sections = ["new", "kinds", "categories", "all"]   # also available: "search" (search field at the top)
filters = ["kind", "platform"]   # filters as tiles (catalog facets): kind, platform, tag
```

The headings of the standard layout are `t:` keys (`t:layout.new`, `t:layout.all`,
`t:layout.filter.kind` …); `fsip publish` always writes `strings/<language>` for English
(plus the languages from `[server] languages`; `fsip init` sets `["en"]`). An own `layout.json` with literal standard headings
("Neu", "Alle Inhalte", "All content" …) is switched to the keys automatically when publishing; custom
texts stay as they are.

With `timestamp = "server"`, `fsip publish` no longer writes a timestamp and `fsip renew` refuses to
work; the server does both (`fsip push` or FSIP Studio). Items, releases and new snapshots are always
signed by the project; a compromised server cannot publish anything in the operator's name.

`fsip publish` signs the server manifest before the timestamp; the timestamp names `root_version` and
`manifest_version`. `realms` and `advisory` are only written by a server with areas.

The same can be done graphically with [FSIP Studio](fsip-studio.md).

## Key security

- Every key file contains the Ed25519 key encrypted: **Argon2id** (default 64 MiB, 3 passes; in
  `fsip.toml` under `[keys.kdf]`) and **AES-256-GCM**. The additional data binds the file to its role and
  key ID, so a timestamp key file cannot be passed off as a root key. File permissions 0600.
- Passphrases: `FSIP_PASSPHRASE_<ROLE>` (e.g. `FSIP_PASSPHRASE_ROOT`, `…_TARGETS`, `…_SECRETS` for
  content/licence keys), otherwise `FSIP_PASSPHRASE`, otherwise a prompt on the terminal. For cron jobs set
  only the variables of the online roles (`SNAPSHOT`, `TIMESTAMP`).
- **Keep root keys offline**: `keys/root-*.key.json` are only needed for `fsip keys rotate`. After `init`,
  back them up to a USB stick or paper and delete them from the computer; copy them back briefly for a
  rotation. For several people: `--root-keys 3 --root-threshold 2` and distribute the files.
- `targets` signs content and typically lives in the build system; `snapshot` and `timestamp` are online
  roles (D2: key store/HSM recommended).
- **Key rotation without downtime**: `fsip -C my-store keys rotate --role timestamp --out www` creates
  `root/{n+1}.json` (signed by the old and the new root threshold), moves the old key to `keys/retired/`
  and publishes again. Clients first load the new root and then verify with the new key. Rotating
  `targets` re-signs all manifests.
- `keys/` and `secrets/` are listed in `.gitignore`. Never commit them and never copy them to the web
  space; `publish` only writes public files to the output folder.

## Delegation to publishers (A4)

```sh
# at the publisher
FSIP_PASSPHRASE_PUBLISHER=… fsip delegate keygen --out studio.key.json   # prints the public key
# at the operator (root keys needed)
fsip -C my-store delegate add --name "Example Studio" --key <public> --items org.example.game
fsip publish my-store --out www
# every release of this item (in the publisher's build system)
fsip -C my-store release --item org.example.game … --publisher-key studio.key.json
```

Without a matching publisher key `release` refuses, and it also refuses a publisher key for an item that
is not delegated. Rotating the `targets` key keeps publisher signatures; `license add` for delegated items
also needs `--publisher-key`, because the head changes.

## Selling without a backend (A8)

```sh
fsip -C my-store add --item org.example.game --access purchase \
     --external-purchase-url https://studio.example/buy
fsip -C my-store license add --item org.example.game --count 100 > licences.txt   # for the shop
fsip -C my-store release --item org.example.game --version 1.0.0 --os windows --arch x64 build --protected
fsip publish my-store --out www
```

Every content key is wrapped per licence (`license_wrapped_keys`, HKDF-SHA-256 with the server ID as
salt). New licences (`license add`) are added to all protected manifests. Clients should use
`fsip_delivery::license::unwrap_license_keys_any`, which skips entries of other licences.

## Limits and open points

- The manifest size grows with licences × epochs (specification format); for thousands of licences a
  backend (`entitlements`) is the better way.
- For changed files, `fsip-delivery` still downloads all chunks of the file; the chunks themselves stay
  the same thanks to CDC and the index, so a client can take them over from the old installation.
- No `search`/`changes` (that needs a server).
- `serve` is meant for tests only (no TLS, one thread per connection).

## Relations, components, start view (change 2027-01-J1)

```sh
# Add-on: goes into the base item's folder; the base lists it in `addons`
fsip -C store add --item org.example.game.dlc1 --extends org.example.game --target-dir dlc/level1
fsip -C store add --item org.example.ost --companion-of org.example.game       # extra
fsip -C store add --item org.example.game --related org.example.other          # "More from this store"
fsip -C store add --item org.example.bundle --kind collection --contains org.example.game,org.example.ost
fsip -C store add --item org.example.game.dlc1 --extends none                  # remove the relation

# Components: rules in items/<id>/components.toml (or --components FILE)
fsip -C store release --item org.example.game --version 1.2 --os windows --arch x64 build/ \
     --components components.toml

# Single-title store: start view on a product page
fsip -C store layout set-start --item org.example.game     # --none: back to the start page
```

`components.toml`:

```toml
[[component]]
id = "hd"
label = "HD textures"
default = false            # true, false or "language"
paths = ["data/hd/**"]

[[component]]
id = "voice-de"
label = "German voices"
default = "language"
languages = ["de"]
group = "voice"
paths = ["audio/de/**"]

[[group]]
id = "voice"
label = "Voices"           # select = "one": exactly one

[[launch]]                 # additional launch entry, only with a component
id = "server"
label = "Start server"
exec = "bin/snaked"
components = ["server"]
```

Every file belongs to the first component whose pattern matches, otherwise to the base part. A component
without files on this platform drops out of the manifest as long as nothing refers to it; `release`
reports this as a notice. Sizes per component are in the head (`size`, `download_size`).

**Checks when publishing** (the same as the server and `fsip verify`): `addons` without a matching
`extends`, unknown items, an add-on of an add-on, an add-on folder over files of the base (every platform,
all components) or over the folder of another add-on, a start view without an item, components
(IDs, `requires` without cycles and at most 4 deep, groups, `exec`/`program` in the base part or a named
component). If an add-on is missing from its base's `addons` (older projects), `publish` adds it itself and
also writes `extends`/`companion_of` into the catalog. New item IDs that would be a reserved link scheme
(`fsip`, `fsip-…`, `http`, `https`, `file`, `mailto` …) are rejected by `fsip add`.

## Country profiles and markets (change 2027-01-I)

A tool, not legal advice; details in [country-profiles.md](country-profiles.md).

```sh
fsip profile list                      # profiles with version, date, review date, hash
fsip profile show DE                   # resolved profile (with inheritance) as JSON
fsip profile verify                    # signature, hashes, schema of the bundled profiles
fsip profile sign --dir D --key-file F # re-sign the index (client publisher)
fsip -C project legal check --country DE,JP --when sells_to_consumers [--json]
fsip -C project markets exclude CH
fsip -C project markets enable RU --acknowledge --name "Alex Example"
```

`legal check` checks the information in `legal.json` against the profile rules (without `--country`, the
declared ones), plus the price type per country, tax ID patterns and audiences under 13. It exits with
code 1 for violated `must` rules. Market rules are stored in `markets.json` and go into the server
manifest as the `markets` block when publishing; `fsip publish` rejects invalid rules.

## Codes, posts, ratings (change 2027-01-J)

| Command | Purpose |
| --- | --- |
| `fsip codes create --server URL --key K --item ID [--item ID …] [--count N] [--uses N] [--label L] [--redeem-from D] [--redeem-until D] [--valid-until D \| --valid-days N] [--passphrase \| --generate-passphrase] [--csv \| --links]` | Create a batch of redemption codes. The codes (or links `fsip://<host>/unlock?sid=…#c1.<code>`, or CSV `code,link` for a shop) appear **only in this output**; the server stores hashes. `--passphrase` reads the passphrase from `FSIP_CODE_PASSPHRASE`, `--generate-passphrase` generates five words |
| `fsip codes list --server URL --key K [--json]` | Batches with state and counters (never the codes) |
| `fsip codes revoke --server URL --key K <rb_…> [--code C] [--end-rights]` | Withdraw a batch or a single code; with `--end-rights` the entitlements granted with it end |
| `fsip post add <dir> <feed> --type devlog --title T [--body file.md] [--summary S] [--item ID] [--release SEQ] [--notify none\|list\|alert] [--cover image --alt A] [--starts-at D] [--ends-at D] [--pinned]` | Create or replace a post of a news feed (an item of kind `feed`); Markdown as for descriptions, images are checked and stored as assets |
| `fsip post list <dir> <feed>`, `fsip post remove <dir> <feed> <id>` | List and remove posts |
| `fsip feedback config <dir> --scale binary\|stars\|points\|off [--tenths] [--owners-only] [--verification owners\|accounts\|none] [--rules-url URL]` | Ratings without text (`feedback@1`, level 1) in `feedback.json`; `fsip publish` writes the block into the server manifest and sets the `feedback` profile (needs `[dynamic]`) |
| `fsip feedback show <dir>` | Show the block |

`fsip publish` builds the head `news/<feed>/0` from `items/<feed>/news.json`, archive parts of 200 posts
each, and `posts/<feed>/<id>` per post (role `targets`, payloadTypes `news` and `post`); `fsip check`
checks the references of the posts and the layout component `news`.
