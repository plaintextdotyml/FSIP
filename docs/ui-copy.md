# UI copy guide

Applies to every user-facing string of the FSIP client and FSIP Studio. All strings live in
`apps/client/ui/i18n/en.js`, `apps/studio/ui/i18n/en.js` (FSIP Studio) and
`apps/shared-ui/shared/i18n/en.js` (shared parts) and are used through `t(key, params)` (plural forms through
`tn(key, n)`). `scripts/check-ui-strings.sh` fails on literal text in `ui/*.js` and on
keys or error codes without a string.

## Voice

Short, calm and specific, in the manner of a well-made desktop app.

- Screens show states and actions. Explanations go into an (i) tooltip or a dialog, never as a
  sentence under every element and never as a page subtitle.
- Buttons: one or two words, a verb that names the result: “Install”, “Play”, “Open”, “Update”,
  “Publish”, “Add store”, “Check again”. Never “OK”, “Submit”, “Yes”.
- Headings: short nouns. “What’s new”, “Information”, “Changes”, “Checks”.
- States: a few words. “Ready to publish, 3 notes”, “Unpublished changes”, “No age rating”,
  “Synced 2 minutes ago” (as a tooltip).
- No marketing, no filler, no jokes, no “Oops”, no “Please”, no exclamation marks, no emojis.
- Address the user as “you” only where needed. The apps never say “I” or “we”.
- Say a thing once. A metric and a banner do not repeat each other; a status symbol does not
  repeat its tooltip as text.
- Name things as the user sees them (“Server ID”, “store”), not as the code calls them.

### Don’t

| Instead of | Write |
| --- | --- |
| “Release 1.0.0 is signed. Every chunk is checked by hash.” | Shield symbol; tooltip “Signed release 1.0.0, every file checked by hash” |
| “One queue for all stores. Every chunk is checked by hash. Paused downloads resume where they stopped.” | Nothing. The list explains itself. |
| “The root keys are on this computer. Copy them to a USB stick and remove them here.” | “Root keys are on this computer” + “Back up keys”, details in the (i) |
| “Downloading 37%” + Pause + Cancel + Show in Downloads | A button showing “37%” (click pauses), Cancel in “…” |
| “Ready. 10 notes below are worth a look.” | “Ready to publish, 10 notes” |
| “Before you publish: No icon yet. The store shows a placeholder. Add icon and images” | “No icon and no age rating” + “Add icon”, “Add rating” |

## Statutory texts (country profiles)

Some buttons have a wording the law prescribes (order button, withdrawal and cancellation
buttons). With an active country profile the core sends that wording and its language; the UI
shows it unchanged with `lang` set, even in an English UI (“Zahlungspflichtig bestellen”,
“Verträge hier kündigen”). Without a profile the UI uses its own string (`buy.label.*`,
`buy.withdraw`, `buy.cancel`). The UI never promises that a store is “legally checked”;
where profiles appear, “Not legal advice” sits quietly next to them.

## Case and form

- Sentence case everywhere: page titles, headings, buttons, menu items, badges.
- An action keeps its name through the flow: button “Uninstall” → dialog “Uninstall
  hello-fsip?” → toast “hello-fsip uninstalled”.
- Menu items that open a dialog end with “…” (U+2026, no space): “Uninstall…”, “Revoke…”.
  Buttons do not.
- Quotes are typographic: “…”. Numbers with units have a space: “12 MB”; percentages come from
  Intl (“37%”).
- No middle dots or slashes to join facts. Use separate elements, a comma or a list.

## Glossary

| Term | Use for | Not |
| --- | --- | --- |
| **Store** | What the user added and browses: one entry per address. Sidebar group "Stores" lists every added store with its state (connected, not reachable, unverified, locked); page "Manage stores" with "Add store", "Remove store", "Verify Server ID". "Open store", "Store locked". | Shop, catalog page, server (for the entry) |
| **Server** | Only where it is technical: address, Server ID, keys, "The server cannot be reached", maintenance. | Store (for the machine) |
| **Server ID** | The hash of the first root. Short form in groups of four. | Fingerprint (except the visual) |
| **Verified / Unverified** | State of the Server ID: verified by the user, unverified after first contact. | Confirmed, trusted |
| **Managed** | Server or setting set by the organization's policy. "Set by your organization". | Enterprise, admin |
| **ID changed** / **Locked** | Server ID or keys changed without a valid transition; store and downloads are locked. | Alarm (only in code) |
| **Library** | Installed items on this device. | Collection |
| **Item** | Anything a store offers (app, game, document, course). | Content, product (except "Product page") |
| **Downloads** | The queue of installs and updates. | Transfers, jobs |
| **Install / Uninstall** | Put on / remove from this device. | Download (for install), delete |
| **Update** | Newer version of an installed item. "Update available", "Update and launch". | Upgrade, patch |
| **Play / Open** | The start button (decision 2027-01): “Play” for games (catalog category `games`), “Open” for everything else – programs, documents, media, courses. A store's own start entry (“Start server”) keeps its words in the split button. Menus use the same word. | Launch, run, start |
| **Chunk** | The verified pieces a download consists of. | Block, part |
| **Signed in / Signed out / Sign-in expired** | Account state per server. | Logged in, login |
| **Access ended** | An entitlement ended; the installed version keeps working. | Revoked, expired license |
| **Background checks** | Anonymous update checks for installed items. | Polling, background activity |
| **Synced** | The catalog was fetched and verified. "Synced 2 minutes ago". "Refresh" starts it. | Snapshot (only in tooltips) |
| **Settings** | The settings page. | Preferences, options |

## Numbers, dates and sizes

All formats go through `ui/format.js` with `Intl` and the UI language (English):

- Sizes are decimal like file managers: `bytes()` → "412 MB", "1.2 GB". Rates: "1.4 MB/s".
- Dates: `date()` → "Dec 12, 2026". Times: `clock()` → "10:00 PM" (Intl, locale `en`).
- Relative times: `relative()` → "2 minutes ago", "in 3 hours", "just now".
- Durations: `duration()` → "40 s", "3 min", "1 h 5 min". Countdowns: "1:05".
- Percentages: `percent()` → "37%".
- Lists: `list()` → "a, b and c". Plurals: `tn()` with `.one` / `.other` keys.

## Errors

Every error has two lines: **what happened** and **what to do**.

- Toasts: title = what happened (`err.<code>`), second line = what to do
  (`err.<code>.fix`).
- Error states on a page: heading names the failed part ("Library not loaded"), then what
  happened, then what to do, then "Try again" and a "Technical details" disclosure with the
  core's English message.
- The core sends `UiError { code, message, params, detail }`. `code` is stable and has a
  string in `en.js` (checked by `scripts/check-ui-strings.sh` and the core test
  `error::tests`). `message` is the English fallback and the technical detail. `params`
  carries values for the text (sizes, versions, reason codes).
- Errors never blame the user and never apologise. They do not repeat the action name
  ("Install failed: install failed").

## Empty states

Heading says what is empty (“No downloads”), at most one short line says how it fills
(“Installs and updates appear here.”), optionally one action.

## Server data

Names, descriptions, ratings labels and messages from servers are shown as they are
(any language), always as text. Only the client's own strings follow this guide.

Each store decides its own look: accent colour, layout, sections, filters and search
(project decision). The client offers no colour choice; without a colour from the
store it uses the neutral graphite of the design system.

## Adding a language

Add `<lang>.js` next to each `en.js` (client, Studio, shared) with the same keys and
register it with `registerTables` in the app's `ui/i18n/setup.js`. The language is picked from the system languages; English is the
default and the fallback for missing keys.
