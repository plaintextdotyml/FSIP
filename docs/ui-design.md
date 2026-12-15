# UI design system

FSIP client and FSIP Studio share one design system (`apps/shared-ui/shared/css`). The goal is
a calm, precise product: large images and a lot of white space where people browse (store,
product page), a compact, keyboard-first tool where people work (library, downloads, Studio).
Light is the default; dark follows the system or the setting.

Three rules decide almost everything:

1. **Show states and actions, not explanations.** A screen says what is and what can be done.
   An explanation appears only where a decision is impossible without it, and then behind a
   small (i) (`shared/tip.js`: tooltip and accessible name) or inside a dialog.
2. **Hierarchy through size, white space, type and alignment – not boxes.** Cards only for real
   objects (store tiles, the hero). Lists are lists with hairlines. No box inside a box.
3. **One main action per view.** In the client it is one button that changes its form
   (`shared/action.js`); everything else sits in the “…” menu next to it.

## Tokens

All values are CSS custom properties in `shared/css/tokens.css`. Components use tokens only.

### Type

- **Inter** (variable, weights 100–900, optical size axis), bundled under OFL in
  `shared/fonts/` (Latin subset, WOFF2, licence `OFL-Inter.txt`). Nothing is loaded from the
  network. **Atkinson Hyperlegible Mono** (OFL) only for Server IDs, item IDs, paths, hashes and
  keys.
- Scale: 12 (`--t-xs`, meta), 13 (`--t-s`/`--t-m`, UI body), 15 (`--t-l`, descriptions, lead),
  20 (`--t-xl`, section titles), 28 (`--t-2xl`, page titles), 34 (`--t-3xl`, store and product
  names).
- Weights: 400 text, 500 UI labels and navigation, 600 buttons and row titles, 700 titles.
  Titles are tightened (−0.012 to −0.024 em).
- Numbers are tabular everywhere (`font-feature-settings: "tnum"`).

### Colour

| Token | Light | Dark | Use |
| --- | --- | --- | --- |
| `--c-bg` | `#ffffff` | `#1c1c1f` | Page |
| `--c-sunken` | `#f6f6f7` | `#18181a` | Sidebar, wells, hover of rows |
| `--c-hover` / `--c-active` | `#f1f1f3` / `#e9e9ec` | `#2a2a2f` / `#323238` | Quiet buttons, search fields, selected nav |
| `--c-line` / `--c-line-strong` | `#ececef` / `#dcdde1` | `#2d2d32` / `#3c3c43` | Hairlines / button borders |
| `--c-text` / `--c-text-2` / `--c-text-3` | `#1a1b1f` / `#63656d` / `#8a8c93` | `#ececee` / `#a3a5ac` / `#7c7e86` | Text / secondary / placeholders and labels of small meta |
| ok / warn / danger / info | `#1a7f45` / `#9a5b00` / `#c4271d` / `#2c63d6` | `#6fcf97` / `#e8b562` / `#f29a92` / `#8fb0f7` | Status, each with a light tint |

**One accent.** In the client the accent is the store colour (`setAccent` with a checked
`#rrggbb`, text colour by contrast from the core); without a store colour it is graphite. It
fills the main button, tints the hero (9 % light, 18 % dark), draws progress and generated icons.
In Studio the accent is a calm blue (`#2c63d6`); store colours only appear in previews.

### Shape and depth

- Radii: 8 (`--r-2`, controls), 12 (`--r-3`, tiles, menus, dialogs), 20 (`--r-4`, hero, preview
  frames); 4 for tiny marks; pills (`--r-full`) for the main button, badges and chips. App icons
  use a 22 % radius.
- Lines are 1 px in a very light grey. Shadows only for floating things: `--e-1` menus and
  toasts, `--e-2` dialogs.
- Spacing on a 4 px grid. Pages are centred, at most 1120 px wide (1280 px on very wide windows).

### Motion

Only as an answer: the main button morphs (colour, width, fill 240 ms), progress moves,
menus pop, dialogs rise. No entrance animations, no hover tilt. `prefers-reduced-motion` turns
all of it off.

## Components

| Component | Classes / module | Notes |
| --- | --- | --- |
| Split main action | `ui/action.js` (`.act-split`) | “Play ▾”: only with more than one start entry. Left starts the first available entry, the arrow lists all entries in the store's words; an entry whose component is missing leads to “Manage…”. Still one button. |
| Account chip | `ui/frame.js` (`.acct-chip`) | Frame only, before the store menu. Signed out “Sign in”; signed in a person symbol and the name. The popover (menu with a head) names the store and the issuer host from the checked manifest, the session end, then “Manage account”, “Purchases”, “Sign out…”. Never a picture from the identity provider. |
| Relation rows | `shared/product-view.js` (`.rel-list`, `.rel-row`) | “Add-ons”, “Extras”, “Contains”: icon 40 px, name, one line, the compact pill; more than six behind “Show all 14”. “More from this store” is a row of tiles at the end. |
| Component list | `ui/pages/product.js` (`.comp-list`) | Install sheet and “Manage…”: check boxes, groups as a sub-heading, radios for “exactly one”, sizes right in tabular figures; needed components are checked and locked. Totals as separate facts (“Download 842 MB”, “On disk 973 MB”, “Free 212 GB”), no dots. |
| Main action | `shared/action.js` (`.act`, `.act-sm`) | Install → progress (at least 156 px wide, rounded fill growing from the left, percent centred in tabular figures, click pauses, click again resumes, “Waiting” with a spinner) → Play (games) or Open (everything else); Update, Repair. Compact form on tiles and in the library: pill, during a download a ring with pause/play glyph. Hidden `role=progressbar` carries the value. |
| “…” menu | `.btn-more`, `shared/menu.js` | Everything that is not the main action. ARIA menu, keyboard complete. |
| Button | `.btn`, `.btn-primary` (accent), `.btn-quiet`, `.btn-danger`; `.btn-sm`, `.btn-icon` | Primary buttons carry no icon. |
| (i) | `shared/tip.js` (`.tip`) | Explanation on demand, next to a label or title. |
| Attention line | Studio `attention()` (`.attn`) | Symbol, one short sentence, one action; the rest in the (i). Replaces banners. |
| Field | `.field`, `.field-label`, `.input`, `.select`, `.textarea` | Two columns in forms. Help text below a field only for a required format. |
| Search | `input[type=search]` | Filled, frame only when focused. |
| Toggle, checkbox, segmented, tabs | `.switch`, `.check`, `.segmented`, `.tabs` | Rounded toggle in the accent; tabs as text with an underline. |
| Badge | `.badge-{muted,ok,warn,danger,info}` | Pill on a tint; status only. |
| Tile | `.card` | Icon, name, one line, compact main button. No frame; hover tint. |
| Item placeholder | `shared/art.js` (`.tile-item`) | Item without an icon: a quiet plate in the store colour (two close shades) with a thin symbol of the item type (`kind-*` in the sprite). Never letters. Server tiles keep one or two letters. |
| Hero | `.hero` | First or featured item, large icon, title, one line, main button. |
| Metadata strip | `.meta-strip` | Product page: age plaque (only with a rating), version, platforms, type, developer. “Information” below repeats none of these; it only adds release date, size, publisher, channel, languages. |
| List row | `.lib-row`, `.dl-item`, `.item-row`, `.release-row`, `.matrix-row` | Hairline below, hover tint, inset focus ring. |
| Progress | `shared/meter.js` (`.meter`) | 4 px bar in the accent; the reused part lighter. |
| Trust symbol | `.trust` | Shield with tooltip; “Unverified” opens the verification dialog. |
| Dialog, toast | `.dialog`, `.toast-*` | Explanations belong here. |
| Link dialogs | `ui/links.js` (`.dialog-link`, `.dialog-redeem`) | “Open this link?”: the host large in mono, one sentence what the link wants, (i) for trust; Cancel has the focus. Then the identity dialog before “Add store”. Redeem: one field, passphrase only when asked, errors as a line inside the dialog (with a countdown on 429), never a banner. |
| Bell | `ui/bell.js` (`.bell`, `.bell-pop`, `.bell-row`) | In the sidebar head. Unread: a dot (a square for security), no counter. Popover: rows with a class plate, one sentence built by the client, store name and relative time; “Mark all read”, settings. Store text only as a post title after the store name. |
| News rows | `shared/news-view.js` (`.news-row`) | Date, type as text, title, one line; hairlines, no cards. Same rows in the Studio posts list. |
| Ratings | `shared/rating-view.js` (`.rating-section`, `.rating-short`) | On a guard plate. Big figure (symbol drawn by the client, 34 px), count, thin bars (five or eleven) or one split bar for thumbs; store labels small under the ends. Own rating: thumb pair, five stars or a slider with value. Short form (symbol, value, count) in the metadata strip and on tiles only with `tile.rating`. No badge, no comparison. |
| Duty hints | Studio `pages/markets.js` (`.mk-check`, `.mk-learn`) | The checklist row carries the operator hint as its sentence, “Fix” when a field is missing, “Learn more” with official sources first; addresses open only after a dialog showed the host. Footer “Not legal advice. Checked …”. |
| Empty / error state | `.state-empty`, `.state-error` | Centred: symbol, heading, one line, one action. |

## Layout

```
┌────────────┬────────────────────────────────────────────────────────┐
│ ▣ FSIP     │  Lantern Games                  [search] ○ ⚠ Unverified ↻ │
│ Library    │  ┌──────────────────────────────────────────────────┐  │
│ Manage     │  │  FSIP Snake                               ┌────┐ │  │
│ Downloads  │  │  The classic snake game.                  │icon│ │  │
│ Settings   │  │  ( Play )                                 └────┘ │  │
│            │  └──────────────────────────────────────────────────┘  │
│ Stores     │  New                                                   │
│ ● Sameplay │  [▣ Name, line (Install)] [▣ Name (Install)] [▣ …] →    │
└────────────┴────────────────────────────────────────────────────────┘
```

- Sidebar 216 px (56 px collapsed, Ctrl/⌘+B), very light grey, icons and text; stores with a round
  icon. Only the open store shows a connection mark (filled dot = connected, spinning ring = connecting,
  ring = not reachable). Other stores are idle and show no mark, except a square (locked), a ring (last
  background check failed) and a short stroke at the icon (sign-in expired). The tooltip says the rest.
- Single-title store: the store opens on the product page; the frame bar stays complete, there is no
  back arrow, “All items” only when something is not reachable from there.
- Library: add-ons in a collapsible list under their base (a small arrow before the icon, no counter).
  “Manage…” is a page of its own with tabs (Components, Add-ons and extras, Files), not a dialog.
- Product page: icon 112 px, title 34, publisher 15, main button right; gallery; metadata strip;
  description (max 68 ch); “What’s new”; “Information” as a two-column table of supplementary facts.
- Studio forms: two columns, labels above the fields, the (i) next to the label.

## Store designs (`look@1`)

A store can style its pages with a signed look (spec A15). The client keeps the calm system around it:

- **Frame and stage.** The frame bar on top of a store (name, fingerprint, trust symbol, motion pause,
  store menu) and the legal line at the end are always in client colours and Inter, opaque, sticky.
  Only the stage below is styled (`shared/css/look.css`, `.stage.lk-on`). Security states never
  appear on the stage.
- **Guards.** Main button, price, age plaque, metadata strip, information and client notices stand on
  guard plates (`.guard`): invisible over calm surfaces, an opaque plate in the store's surface colour
  over images, video and effects. The filled accent pill is reserved for the main button.
- **Fixed stacking.** Fills and back layers below the content, front effects (≤ 0.4 opacity, no
  pointer) above it, guards above those, the focus ring on top. A look has no z-index.
- **Motion.** Effects are quiet (snow, stars, grain, waves, light rays, soft particles, aurora, grid
  floor, scan lines, vignette), ≤ 30 fps, at most two visible, paused off screen and after 60 s without
  input; Reduced shows a still frame, Off shows none. Videos are muted, start as a still and carry a
  pause button.
- **Templates** in Studio cover very different moods (Clear, Arcade, Magazine, Nature, Pixel, Winter,
  Cinema); each passes the checker without contrast corrections.
- **Off.** With “Use store designs” off a store looks exactly like the standard client.

## Don’t – what makes a screen look generated

- A sentence under every control, a subtitle under every page title, a banner on every page.
- “Release 1.0.0 is signed. Every chunk is checked by hash.” as body text: security is a symbol
  with a tooltip.
- A row of buttons (Pause, Cancel, Show in Downloads, Play, Library …): one button, one menu.
- Every element in a bordered card, cards in cards, the same radius and shadow on everything.
- Counter badges next to every heading, middle dots joining facts, labels in capitals.
- Coloured left borders as decoration on every note; gradients and glass as decoration.
- Giant monogram letters as a stand-in for images; a 40-cell meter where a thin bar says the same.
- Repeating the same state twice (a metric and a banner saying the same).
- Exclamation marks, “please”, filler words, buttons longer than two words.

## Accessibility

- Focus: 2 px ring in `--c-focus` (inputs: border plus soft ring); inset in rows and menus.
- State is never colour alone: state dots differ in shape, badges carry text, the progress button
  carries its value in a hidden progressbar and in its accessible name.
- Text pairs meet WCAG AA in both schemes; `--c-text-3` is only used for placeholders and small
  labels next to readable values.
- Keyboard: sidebar Ctrl/⌘+B, context menus with Shift+F10 / menu key, queue reordering with
  Alt+Arrow, tabs and radio groups with arrow keys, dialogs trap focus, Enter starts the item of a
  focused library row.

## App icon

`apps/client/src-tauri/icons/source/` (generated by `scripts/app-icon.py`); unchanged by this
design pass.
