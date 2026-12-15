# 6. Catalog and Layout

This section defines the snapshot, the members realm, catalog entries and product pages, the layout of the store's home page, designed pages, news, and search.

## 6.1 Snapshot

The snapshot is the signed table of contents of a server. For every current `targets` file (catalog parts, product pages, release lists, layout, translations, search data), it lists the hash and the version. To stay small even with hundreds of thousands of entries, the snapshot is a tree (Merkle tree).

Schemas: [`snapshot.schema.json`](../../schemas/snapshot.schema.json), [`snapshot-node.schema.json`](../../schemas/snapshot-node.schema.json), [`snapshot-delta.schema.json`](../../schemas/snapshot-delta.schema.json).

### 6.1.1 Structure

- Each logical name (for example `items/com.example.tool`) is assigned to a bucket by the SHA-256 of its name. `fanout` specifies how many levels and buckets exist. For example, `[64, 64]` means two levels with 64 buckets each, that is 4,096 leaves.
- Only the root node is signed (role `snapshot`). All nodes below it are bound to the root node through their hashes and need no signature of their own.
- Small servers set `fanout: []`. The root node then contains the file list directly, and the entire snapshot is a single file.

```json
// {pub}/snapshot/{hash}.json  (root node, signed)
{"version": 8812, "expires": "2026-12-18T00:00:00Z",
 "fanout": [64, 64], "nodes": ["sha256:…", …],
 "prev": {"version": 8811, "delta": "sha256:…"}}

// {pub}/snapshot-node/{hash}.json  (intermediate node or leaf)
{"nodes": ["sha256:…", …]}
{"files": {"items/com.example.tool": {"hash": "sha256:…", "version": 87}}}

// {pub}/snapshot-delta/{hash}.json  (changes between two versions)
{"from": 8811, "to": 8812,
 "files": {"releases/com.example.tool": {"hash": "sha256:…", "version": 88},
           "items/com.example.old-tool": null}}
```

### 6.1.2 Synchronization by the Client

1. The client loads and verifies the new root node.
2. If `prev.version` is the stored version, the client loads the delta file. Its hash is listed in the signed root node, so the delta file is protected. In this way, the client can move forward through a chain of up to 32 deltas.
3. If the last known state is further behind, the client descends the tree only into the buckets whose hash has changed, or checks specifically the paths of the items it has installed.

**Order of magnitude** (estimate for 250,000 entries with 500 changes per hour): root node about 2.5 KB, leaf about 5 KB, delta for 125 changes about 6 KB. A synchronization in normal operation costs three requests and about 9 KB. A flat list of this size would be about 19 MB compressed and would have to be reloaded on every change.

### 6.1.3 Rules

- A snapshot node MUST NOT be larger than 1 MiB. The server chooses `fanout` so that this limit is met.
- The results of `changes` are not signed. The client MUST verify them against the next signed root node before it adopts them permanently.
- `targets` files carry no expiry date of their own. Their freshness follows from the snapshot and the timestamp. A server therefore does not need to re-sign all files regularly.

### 6.1.4 Consistency and Stale States

- Every entry referenced by the catalog, the layout, or a product page MUST be listed in the same snapshot. A server MUST NOT publish a snapshot that points to missing files. The `fsip-pack` tool and the reference server check this before publishing.
- Content-addressed files of an older snapshot MUST remain retrievable at least as long as that snapshot is valid (`expires`). A client with a slightly stale state therefore never encounters a dead link.
- If the client nevertheless receives `404`, it reloads the timestamp and the snapshot and retries once with the new hash.
- If an entry has been removed in the new snapshot (`null` in the delta file, or no longer present in the leaf), the client displays "No longer available". Installed content remains installed and usable, as far as the entitlement permits. No further updates are delivered for it.

## 6.2 Members Realm (`realms@1`)

1. In this version there is exactly one realm, with the ID `members`. Every account with a valid token can see it. Other realm IDs are reserved (for a later version `realms@2`). A client MUST ignore them.
2. Under `{realms}/members/`, the same fixed paths apply as under `{pub}`: `snapshot/`, `snapshot-node/`, `snapshot-delta/`, `catalog/`, `items/`, `releases/`, `manifests/`, `assets/`, `layout/`, `strings/`, `search-index/`, `look/`. `root/` and `timestamp.json` do not exist there.
3. The root node of the realm snapshot is signed by the `snapshot` role and MUST carry `"realm": "members"`. The public snapshot MUST NOT carry `realm`. The client MUST reject a root node with a mismatching `realm`.
4. All files of the realm are verified as in [Section 4.5](04-discovery-and-trust.md#45-update-order), step 4. Roles other than `targets` (with delegation, additionally the publisher) MUST NOT attest catalogs, product pages, release lists, or manifests.
5. The `items/<id>` and `releases/<id>` files of an item are located either in the public tree or in the realm, never in both. `seq` applies server-wide per item and channel.
6. The public tree MUST NOT contain any name, ID, text, or image of an item that exists only in the realm. The only exception is a teaser.
7. **Teaser:** A catalog entry in the public tree MAY carry `details: "login"` (default `public`). It then contains only `id`, `kind`, `name`, `summary`, `icon`, `access`, and optionally `rating_age`. The public tree contains neither `items/<id>` nor `releases/<id>` for it.
8. Anything referenced by the catalog, layout, or product page of the realm MUST be located in the realm or in the public tree. `runtime.ref` MUST point only to items in a public tree.
9. Items whose existence must be hidden even from signed-in accounts belong on a separate server with its own server ID ([Server guide](guide-server.md)). Group realms with a realm header are reserved for a later version; `{me}/realms` is reserved.

**Teasers in the client:**

| Situation | Client display |
| --- | --- |
| Not signed in | Card and "Sign in to see details" |
| Signed in | Full product page from the realm |
| Signed in, profile `entitlements`, no grant `download` or `view` | Full product page; the action is replaced by "Not available for your account" |

**Installed content from the realm:**

| Situation | Client behavior |
| --- | --- |
| Signed out or sign-in expired | Remains installed and usable; "Updates paused – sign in"; with `advisory`, additionally the security notice |
| Account suspended or access lost | As when signed out; realm data, keys, and partially completed downloads are deleted |
| Entitlement to the item ended | See [Section 8.2](08-entitlements-and-commerce.md#82-end-of-an-entitlement) |
| `offline_until` passed | No effect on installed content; the client displays realm catalog data only after a new verification |

## 6.3 Catalog Entries and Product Pages

A catalog entry is the short form of an item; a product page is the full form. Schemas: [`catalog.schema.json`](../../schemas/catalog.schema.json), [`item.schema.json`](../../schemas/item.schema.json).

| Field | Catalog | Product page | Requirement |
| --- | --- | --- | --- |
| `id`, `kind`, `name`, `summary`, `icon` | Yes | Yes | MUST |
| `categories`, `tags`, `facets` | Yes | Yes | MAY |
| `updated`, `released`, `price_hint`, `rating_age` | Yes | Yes | MAY |
| `access`: `free`, `login`, `entitlement`, `purchase` | Yes | Yes | MUST |
| `markets` (countries in which the item is visible and available) | Yes | Yes | MAY |
| `publisher`, `developer` | – | Yes | MUST |
| `description` (blocks) | – | Yes | MUST |
| `media` (images, videos with alt text) | – | Yes | MAY; alt text MUST be present for images. Each entry MAY carry a role: `icon`, `capsule`, `cover`, `key_art`, `logo`, `backdrop` |
| `platforms`, `requirements` | Only `platforms` (supported os/arch pairs), so that filters work without the product page | Yes | MUST for `app` and `package` |
| `relations`: `requires`, `extends`, `conflicts`, `addons`, `companion_of`, `related` | `extends`, `companion_of` | Yes | MAY |
| `contains` (only kind `collection`) | – | Yes | MAY |
| `age_rating` (USK, PEGI, ESRB, IARC) | – | Yes | See [Section 10](10-legal-and-reports.md) |
| `legal` (different seller, license) | – | Yes | MAY |
| `attestations` | – | Yes | MAY, see [Section 11](11-extensions.md) |
| `page_blocks` (custom sections, [Section 6.5](#65-designed-pages)) | – | Yes | MAY |

### 6.3.1 Markets

1. `markets` is a list of country codes (ISO 3166-1 alpha-2, uppercase) and groups (`EU` = all member states of the EU, `*` = everywhere) in which the item is visible and available. If the field is absent, `*` applies.
2. The catalog entry and the product page MUST carry the same value.
3. The client determines the user's country from its settings (default: the region of the system language). The client MUST NOT determine it from the IP address.
4. If the country is not listed in `markets`, the client hides the item in lists, search, and layout sources. On the product page (for example, reached through a link), it displays "Not available in your country" without installation and purchase buttons.
5. Installed content remains usable and continues to receive updates.
6. `markets` is a statement by the provider, not an access restriction. A provider that must actually restrict retrieval enforces this on the server through entitlements ([Section 8](08-entitlements-and-commerce.md)).

### 6.3.2 Exclusion Lists, Market Rules, and Demos

1. **Exclusion list.** `markets_exclude` (country codes) MAY appear on the item, on the offer ([Section 8](08-entitlements-and-commerce.md)), and in the `legal` block ([Section 10](10-legal-and-reports.md)), and takes precedence over `markets`. An item is visible and available if the country is listed in `markets` and in no `markets_exclude`.
2. **Market rules.** The server manifest MAY carry the `markets` block:

   ```json
   {"rules": [{"regions": ["JP"],
               "allow": {"price": "free", "kinds": ["document", "demo"], "editions": ["demo"]},
               "sell": false, "include_items": […], "exclude_items": […]}],
    "unlocked": ["RU"]}
   ```

   - The rule for the exact country applies; otherwise the rule with the group `EU`; otherwise the rule with `*`.
   - An item is allowed if it meets all conditions set in `allow`, or if it is listed in `include_items`; and it is not listed in `exclude_items`. The conditions are: `price: "free"` = access `free` or a price of 0; `kinds` = item kinds, where the value `demo` stands for demos of any kind; `editions` = `full` or `demo`.
   - `sell: false` means "display, do not sell". Free content remains available.
3. **Evaluation by the client.** The client evaluates exclusion lists and rules. It hides "not available" items as with `markets` and displays "Not available in your country" on the product page. For "display only", it shows the item without a purchase button. The server MUST enforce the rules ([Section 8.5](08-entitlements-and-commerce.md#85-orders), item 2).
4. **Demos.** Catalog entries and product pages MAY carry `edition` (`full`, the default, or `demo`) and, for demos, `demo_of` with the identifier of the full product. A demo is a separate item with its own releases. Entitlements with `source: "trial"` remain intended for time-limited full versions.
5. **High-risk and embargoed countries** (RU, BY, CU, IR, KP, SY) are considered excluded on the server as long as they are not listed in `markets.unlocked`; `markets: ["*"]` does not include them. FSIP Studio and the CLI unlock them only after a confirmation by name and record this in the audit log ([Section 14](14-administration.md)). The client has no additional obligation in this respect.
6. The rule "no IP-based location" binds only the client. The server is responsible for the customer's location and MAY use its own evidence (billing address, country of the payment method, IP address).

### 6.3.3 Relations

**Choosing a relation:**

- Something that belongs to the same product, is built and published with it, and may be used by anyone with an entitlement to the product is a **component** ([Section 7.3](07-releases-and-delivery.md#73-components)).
- Something that requires the base and has its own entitlement, price, release cadence, or publisher is an **add-on** (`extends`).
- Something that is usable without the base is a **companion** (`companion_of`).
- Several items together form a **bundle** (`collection` with `contains`; entitlements are created per item).
- A demo is a separate item (`edition`, `demo_of`).
- `related` is a hint without any effect.

**Rules:**

1. `extends` (a list with at most one item): This item extends the named base and is installed into the base's directory ([Section 7.4](07-releases-and-delivery.md#74-installation-vocabulary)). In lists and in search, the client shows it only if the source names it explicitly (`ids`); otherwise it appears on the product page of the base.
2. `addons` (on the base, at most 500, ordered): The add-ons that the base recognizes. Every item listed MUST carry `extends` pointing to this base. An add-on does not extend another add-on.
3. `companion_of` (at most 8): The item is a companion to the named items and usable on its own. It is installed into its own directory.
4. `related` (at most 12): Hints without technical effect.
5. An item of kind `collection` MAY carry `contains` (at most 200 item IDs). Entitlements are always created per item.
6. All items referenced MUST be located in the same tree. The client skips unknown IDs. The catalog entry and the product page carry `extends` and `companion_of` identically.
7. The name `relations.service` is reserved for background services.

### 6.3.4 Item Kinds

**Item kinds (`kind`):** `app`, `package`, `document`, `collection`, `feed`, `media`, `course`, `link`, `server-directory`. The client displays unknown kinds as "not supported".

### 6.3.5 Description Blocks

**Description blocks:** `heading`, `paragraph`, `list`, `image`, `video`, `table`, `code`, `notice`, `link`. Text in these blocks is plain text with a small subset of markup (bold, italic, link). No HTML.

### 6.3.6 Languages

Texts are given either directly as a language object (`{"de": "…", "en": "…"}`) or as a key `t:…` with translations in `strings/<language>`. The client selects a text by the fallback chain `de-AT → de → default`.

### 6.3.7 Catalog Parts

1. The catalog consists of the `targets` files with the logical names `catalog/0` to `catalog/<n>`.
2. `catalog/0` is the catalog head and MUST be present. Only the catalog head carries `mode`, `parts` (the number of further parts), `categories`, `facets`, and `sorts`.
3. The parts from `catalog/1` onward carry only `part`, `version`, and `entries`.
4. Small servers MAY list all entries directly in `catalog/0` and set `parts: 0`.

```json
// catalog/0, the catalog head
{"part": 0, "version": 3, "mode": "lazy", "parts": 12,
 "categories": [{"id": "teaching", "name": "t:cat.teaching"}],
 "facets": [{"id": "faculty", "name": "t:facet.faculty",
             "values": [{"value": "inf", "label": "t:faculty.inf"}]}],
 "sorts": ["title", "updated", "popularity"]}

// catalog/1 to catalog/12
{"part": 1, "version": 7, "entries": [{"id": "com.example.tool", "kind": "app", …}]}
```

`mode` is `full` (default) or `lazy` (see [Section 6.7](#67-search)). `sorts` lists the sort orders the client offers. If the field is absent, all five sort orders from [Section 6.4](#64-layout) ("Sort orders") apply.

## 6.4 Layout

The layout is optional. Without a layout, the client displays all entries as a grid with search. With a layout, the following applies. Schema: [`layout.schema.json`](../../schemas/layout.schema.json).

- **Blocks:** `hero`, `featured`, `row`, `grid`, `list`, `category_tiles`, `search`, `text`, `notice`, `news` (`{"type": "news", "title", "feed": "<feed-id>", "limit": 1…10}`). The client skips unknown blocks.
- **Tiles:** `tile.rating: true` allows the client to show the short form of the rating ([Section 16](16-feedback.md)) on tiles. The client then loads the summaries in batches.
- **Sources:** `ids` (fixed list), `query` (filter, sort order, count), `facet` (all values of a facet), `personal` (a list from `{me}/feeds`, only with the profile `feeds`).
- **Sort orders:** only `title`, `updated`, `released`, `price`, `popularity`.
- **Styling:** only `accent` (the client enforces contrast according to WCAG 2.2 AA), `logo`, `hero_image`. Nothing else.
  - This continues to apply to clients and servers without `look@1`. With `look@1` ([Section 15](15-store-design.md)), the document `look/v1` determines the appearance. `accent` in the layout applies only if the look does not specify an accent color.
  - Layout blocks MAY additionally carry `id`, `style` (the name of a style from the look's `styles`), `tile` (the name of a tile style), `gap_before`, `visible` (time window `from`/`until`), and, within `columns`, `span`.
  - New blocks with `look@1`: `masthead`, `poster`, `media_text`, `banner`, `collection`, `mosaic`, `columns`, `marquee`, `divider`, `spacer`. Clients without `look@1` skip them like any unknown block.
  - Links in blocks are typed (`to`: `item`, `tab`, `collection`, `query`, or `url`, the latter only with `https` and a confirmation dialog). No link triggers a purchase, an installation, or a sign-in.
- **Tabs:** The layout is divided into `tabs`, each with an `id`, a title, and blocks. The client decides how many of them it displays.
- **Start view:** The layout MAY carry `start`: `{"to": "item", "id": "<item-id>"}` or `{"to": "tab", "id": "<tab-id>"}`.
  1. With `item`, the client displays the product page of this item when the store is opened. The item MUST be located in the same tree.
  2. If the item is missing or not available to the user (`markets`, youth protection filter), the layout applies without `start`. Clients that do not know `start` display the layout.
  3. Without a layout: if the catalog contains exactly one entry without `extends`, without `companion_of`, and with an `edition` other than `demo`, the client SHOULD display its product page as the start view.
  4. The start view does not change the frame or the mandatory information ([Section 15](15-store-design.md)). If there are items not reachable from it, the frame offers "All items".

### 6.4.1 Repeated Blocks (`repeat`)

So that a store with many categories does not have to change the layout for every new category, a block can repeat a template for each value of a facet:

```json
{"type": "repeat", "for_each": {"facet": "faculty"},
 "sort": "title", "max": 200,
 "template": {"type": "row", "title": "{value.name}",
              "source": {"kind": "query", "filter": {"facet": {"faculty": "{value.id}"}},
                         "limit": 12}}}
```

- The values are listed only once in the catalog, under the facets (`facets`). When a faculty is added, its row appears automatically.
- There are only two placeholders: `{value.id}` and `{value.name}` (the name already translated). Further logic is deliberately not provided.
- `max` limits the number of repetitions, at most 500. The client builds the rows only when they scroll into view.
- Texts in the layout SHOULD be given as keys (`t:…`) with translations in `strings`. A new language is then just a new file.

## 6.5 Designed Pages

These rules define the JSON of the layout extensions from "Styling" ([Section 6.4](#64-layout)) and introduce custom sections for product pages.

Everything remains data from fixed lists: no markup, no CSS, no code. Texts are localized texts ([Section 6.3.6](#636-languages)) and enter the document only as text. Only `paragraph` and `list` on a product page and the text of `media_text` may carry the small markup of the description blocks.

1. **Common fields** of every block (including the earlier ones) and every section:
   - `id`: `^[a-z0-9][a-z0-9_-]{0,63}$`, unique within the document.
   - `style`: a name in the look's `styles`.
   - `tile`: a name in `tiles`; only for blocks with tiles; not on product pages.
   - `gap_before`: `none`, `s`, `m`, `l`, `xl`. Default: the client's spacing.
   - `visible`: `{"from", "until"}` in RFC 3339, at least one of the two; `from` inclusive, `until` exclusive.
   - `hidden`: `true` means draft, do not display.
   - `span`: 1…12 out of 12, only within `columns`.

   The client evaluates `visible` using trusted time ([Section 4.7](04-discovery-and-trust.md#47-trusted-time)). It skips unknown and invalid values (the default then applies).
2. **Image reference** (`image`): either `{"look": "<key>"}` (an asset of kind `image` in the look) or `{"asset": "sha256:…"}` (a file under `{pub}/assets/`, like images in the description), exactly one of the two; in addition `alt` (at most 300 characters) or `decorative: true`.
   - Without alt text and without `decorative`, the client omits the image.
   - Without a look, images from the look are omitted.
   - The core loads and verifies images like all others.
3. **Link** (`link`, `links`):
   - `{"to": "item"|"collection", "id": "<item-id>"}`
   - `{"to": "tab", "id": "<tab-id>"}`
   - `{"to": "query", "query": {"filter", "sort", "limit"}}` (like sources; at most 48 results, displayed as a list)
   - `{"to": "url", "url": "https://…"}` (only `https`, with a host, without credentials, at most 2,048 characters; the client opens it in the system browser after its confirmation dialog)

   Each with an optional `label` (at most 40 characters; default: the name of the target). Targets that do not exist or that the user may not see (`markets`) are dropped. No link triggers a purchase, an installation, or a sign-in. Links are never rendered as filled pills in the accent color ([Section 15.5](15-store-design.md#155-client-obligations), item 3).
4. **New blocks** (limits in characters: title 120, text 600, eyebrow `eyebrow` 40):

| `type` | Fields | Rules |
| --- | --- | --- |
| `masthead` | `title` (default: name of the store), `eyebrow`, `text`, `image`, `links` (≤ 2), `align` (`start`, `center`) | Rendered on the look's `masthead` surface. If a tab contains a `masthead`, the client does not place its own header in front of it |
| `poster` | `item` (MUST), `eyebrow`, `title`, `text` (default: name and summary), `image` (default: icon), `align` | The client's primary button as a protected element; if the item is missing, the block is omitted |
| `media_text` | `eyebrow`, `title`, `text`, `image`, `side` (`start`, `end`), `links` (≤ 2) | `title` or `text` MUST be present |
| `banner` | `title`, `text`, `image` (small), `link`, `tone` (`neutral`, `accent`, `inverse`) | `title` or `text` MUST be present |
| `collection` | `title`, `text`, `image`, `source` (MUST, `ids` or `query`), `link` | Without visible items, the block is omitted |
| `mosaic` | `title`, `cells` (2…7): each with `item` or `link` (exactly one), `title`, `text`, `image`, `size` (`s` = 1 × 1, `m` = 2 × 1, `l` = 2 × 2) | Cells without a target are omitted |
| `columns` | `title`, `blocks` (2…4) | Allowed: `text`, `notice`, `media_text`, `banner`, `poster`, `list`, `divider`, `spacer`. Sum of `span` ≤ 12; columns without `span` share the remainder; not nested |
| `marquee` | `title` (only for assistive technology), `texts` (1…12, each ≤ 60) or `source`, `speed` (`slow`, `normal`) | Runs only with motion `full`. Stops with "Pause motion", after 60 s without input, when out of view, on hover, and on focus. With `reduced`/`off`, it is shown as a wrapping line |
| `divider` | `label` (≤ 40) | Line |
| `spacer` | `size` (`s`, `m`, `l`, `xl`) | Empty space |

5. **Custom sections of the product page** (`page_blocks`; at most 40, at most 80 including the content of `columns`; at most 24 images):
   - `heading` (`text` ≤ 120, `level` 2 or 3)
   - `paragraph` (`text` ≤ 2,000)
   - `list` (`items` 1…20, `ordered`)
   - `quote` (`text` ≤ 600, `cite` ≤ 80)
   - `image` (`image` MUST, `caption`, `width`: `normal`, `wide`)
   - `gallery` (`images` 2…12)
   - `media_text`, `banner`
   - `columns` (2…4; allowed: `heading`, `paragraph`, `list`, `quote`, `image`, `media_text`, `banner`, `divider`, `spacer`)
   - `divider`, `spacer`

   Common fields as in item 1, except `tile`. The client displays the sections below the header, the metadata bar, and the image gallery, and before the description. The header with title, the primary button with price, the age rating badge, and all mandatory information remain client elements and stay in their place ([Section 15](15-store-design.md), `product`: visible at 900 × 560). The client skips unknown sections.
6. **Validation:**
   - Tools (CLI, FSIP Studio, servers with `admin@1`) check, before publishing, the schema, limits, identifiers, link targets (items in the same tree, tabs in the layout), image keys in the look, and alt texts. Errors prevent publishing.
   - A tab has at most 80 blocks (including the content of `columns`).
   - The client does not validate more strictly than necessary: it omits invalid parts instead of rejecting the page.

```json
{"type": "masthead", "eyebrow": "Winter update", "title": "Small games, made with care.",
 "image": {"look": "key_art", "alt": "Evening hills"}, "align": "start",
 "links": [{"to": "item", "id": "com.example.tetra"}, {"to": "tab", "id": "about", "label": "About us"}]}
{"type": "columns", "blocks": [{"type": "text", "title": "Fair", "text": "Pay once.", "span": 8},
                               {"type": "notice", "text": "Free updates.", "span": 4}]}
// Product page
{"page_blocks": [{"type": "heading", "text": "What's inside"},
                 {"type": "gallery", "images": [{"asset": "sha256:…", "alt": "Classic board"}, {"look": "shot", "alt": "Night theme"}]},
                 {"type": "banner", "title": "Soundtrack", "link": {"to": "item", "id": "com.example.ost"}, "style": "glow"}]}
```

## 6.6 News (`kind: feed`)

1. **Files.** An item of kind `feed` comprises the `targets` files `news/<feed-id>/0` (head, type `application/vnd.fsip.news+json`), as needed `news/<feed-id>/1` to `/<n>` (archive), and one `posts/<feed-id>/<post-id>` per post (type `application/vnd.fsip.post+json`). `<post-id>`: 1 to 64 characters from `a–z`, `0–9`, `-`.
2. **Head.** `{"feed", "version", "part": 0, "parts": n, "posts": [short form …]}` with the newest posts, at most 200, newest first (pinned posts MAY be placed at the front). Archive parts each carry at most 200 older posts.
3. **Short form and post.**
   - Short form: `{"id", "type", "title", "summary", "published_at", "updated_at", "item", "release": {"item", "seq"}, "cover": {"asset", "alt"}, "pinned", "starts_at", "ends_at", "notify", "feedback"}`. Title at most 120 characters, `summary` at most 300 characters.
   - Post: short form plus `feed`, `blocks` (description blocks as in [Section 6.3.5](#635-description-blocks)), and `author` (text).
   - A post is at most 256 KiB in size. An image without `alt` is invalid.
4. **`type`:** `news`, `devlog`, `patch_notes` (SHOULD carry `release`), `event` (MUST carry `starts_at`), `sale` (MUST carry `ends_at`). The client displays unknown values as `news`.
5. **`notify`:** `none`, `list` (default), or `alert`. Meaning and limits are defined in the [Client guide, C6](guide-client.md#c6-notifications). `sale` is considered advertising.
6. **References.** The catalog head MAY list `news` (the ID of the store's feed). A product page MAY list `news: {"feed": "<feed-id>"}`; the client then shows there the posts whose `item` is this item, or all posts if no post of the feed carries an `item`.
7. **Rendering.** Titles and texts of posts are signed texts of the store; the client always renders them as text, never as markup. Feeds in `members` are located in that realm's tree.

## 6.7 Search

1. **Server-side search** (profile `search`): `GET {pub}/search?q=&filter=&sort=&cursor=&limit=` returns IDs and a `next_cursor`. Schemas: [`search-request.schema.json`](../../schemas/search-request.schema.json), [`search-response.schema.json`](../../schemas/search-response.schema.json).
   - The server then also resolves the `query` sources of the layout (`GET {pub}/search` with the same parameters), so that the client does not have to load the entire catalog.
   - All parameters are optional.
   - `q` is free search text.
   - `filter` is the filter (form see item 4) as compact JSON in UTF-8, encoded with base64url without padding (RFC 4648, Section 5).
   - `sort` is one of the values from "Sort orders" in [Section 6.4](#64-layout); `title` sorts in ascending order, all others in descending order.
   - `cursor` is the `next_cursor` of the previous response and is opaque to the client.
   - `limit` is 1 to 100, default 20.
   - The server answers malformed parameters with 400 `invalid_request`.
   - Example: `{"kind":"app","tag":"statistics"}` becomes `filter=eyJraW5kIjoiYXBwIiwidGFnIjoic3RhdGlzdGljcyJ9`.
2. **Lazy catalog.** The catalog head (`catalog/0`) MAY set `mode: "lazy"`. The client then loads only the catalog parts it needs for display and for installed content, instead of all parts. Without this setting, `full` applies: the client loads all parts. Servers with more than about 20,000 entries SHOULD use `lazy` and offer `search`.
3. **Local search.** Without `search`, the server SHOULD provide `search-index`: a list of `id`, `title`, `tags`, and `text` per entry. The client builds its own index from it. Schema: [`search-index.schema.json`](../../schemas/search-index.schema.json).
4. **Filter form.** Filters in `query` and `search` follow a fixed form: `{"tag": "…"}`, `{"kind": "…"}`, `{"category": "…"}`, `{"facet": {"<name>": "<value>"}}`. A filter is such an object or a list of such objects. Several keys in one object and several objects in a list are combined with AND. The server rejects other keys with 400 `invalid_request`.
5. **Search across servers.** Searching all servers at once is a client feature. It SHOULD use only local indexes or ask for consent first, because otherwise servers see every search query.
