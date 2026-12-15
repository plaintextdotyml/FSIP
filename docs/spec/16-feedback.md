# 16. User Feedback (`feedback@1`)

**Status:** Normative for servers and clients that implement `feedback@1`.

`feedback@1` has two levels:

- **Level 1:** ratings without text ([Sections 16.1–16.5](#161-principles)).
- **Level 2:** review texts, comments under posts, replies, "Helpful", and moderation with statements of reasons and appeals ([Section 16.6](#166-user-texts-level-2)).

A client that does not know level 2 shows only the ratings when it receives a block with level 2 fields.

## 16.1 Principles

1. `feedback@1` is voluntary. The server lists it only under `profiles`, never under `requires`. No other part of FSIP MAY depend on it.
2. Ratings are third-party statements collected by the store. They are not signed and are not part of the chain of trust. A client MUST NOT derive a badge ([Appendix B1](appendix-b1-badges.md)) or any security statement from them, and MUST NOT compare, sort, or merge them across servers.
3. Writing requires sign-in. Reading under `{pub}` is anonymous; the client never sends a token there.

## 16.2 Declaration in the Server Manifest

```json
"feedback": {
  "rating": {"scale": "stars",
             "labels": {"1": {"en": "Poor"}, "5": {"en": "Excellent"}}},
  "who": "owners",
  "verification": {"method": "owners", "info_url": "https://store.example.org/reviews"},
  "rules_url": "https://store.example.org/community-rules"
}
```

| Field | Values | Meaning |
| --- | --- | --- |
| `rating.scale` | `binary`, `stars`, `points` | If `rating` is absent, there are no ratings. |
| `rating.decimals` | `0` (default) or `1` | Only for `points`: whole points or tenths |
| `rating.labels` | Language objects | `binary`: keys `up`, `down`. `stars`: `1` to `5`. `points`: `min`, `max`. At most 24 characters each. |
| `who` | `accounts` (default), `owners` | `owners`: only accounts with an active or former entitlement to the item |
| `read` | `public` (default), `login` | Reserved; level 1 always reads under `{pub}`. |
| `min_age` | Number | Minimum age according to the store. Display only; the server MUST enforce it. |
| `verification.method` | `owners`, `accounts`, `none` | How the store ensures that ratings come from users of the item. MUST be stated if `rating` is active. |
| `rules_url`, `verification.info_url` | `https` | The store's rules and explanation. SHOULD be present. |
| `review_text` | `none` (default), `optional`, `required` | Level 2: text accompanying a rating; requires `rating` |
| `post_comments` | `true`/`false` | Level 2: comments under news posts |
| `replies` | `none`, `publisher`, `all` | Level 2: replies. `publisher` (default as soon as texts exist): only the store. `all` only after explicit activation in the operator's tool. |
| `helpful` | `true`/`false` | Level 2: "Helpful" on reviews |
| `moderation` | `post` (default), `pre` | `pre`: new texts appear only after approval |
| `max_chars` | `{"review", "comment", "title"}` | At most 4,000 / 2,000 / 120 characters |
| `sorts` | `helpful`, `newest`, `oldest`, `rating_high`, `rating_low` | The first value is the default; `helpful` only with `helpful: true` |

A product page or a post MAY carry `feedback: false`. They cannot switch on anything that the manifest does not declare.

## 16.3 Scales

| Scale | `value` (integer) | Summary | Client display |
| --- | --- | --- | --- |
| `binary` | `1` (for), `0` (against) | `{"item", "count", "up"}` (`up`: number of votes in favor) | Percentage and count, client thumb icons |
| `stars` | `1` to `5` | `{"item", "count", "mean": "4.3", "dist": [n1 … n5]}` | Mean with one decimal place, stars, distribution |
| `points`, `decimals: 0` | `0` to `10` | `{"item", "count", "mean": "8.4", "dist": [11 values]}` | "8.4 / 10" |
| `points`, `decimals: 1` | `0` to `100` (tenths) | as above, `dist` by whole points | "8.4 / 10" |

1. `mean` is a decimal string.
2. With fewer than three votes, the server omits `mean`, `up`, and `dist`; the client then shows only the number of ratings.
3. Icons and numbers are always drawn by the client; `labels` appear next to them and never replace them.
4. If a store changes its scale, it MUST convert or discard old values itself.

## 16.4 Endpoints (Level 1)

| Endpoint | Purpose |
| --- | --- |
| `GET {pub}/feedback/summary?items=<id>,<id>` | `{"scale", "summaries": [summary …]}` for at most 50 items; `Cache-Control: public` |
| `GET {me}/feedback/items/{item}/mine` | Own rating `{"rating": {"value"}, "updated_at"}`, or 404 |
| `PUT {me}/feedback/items/{item}/mine` | Set own rating: `{"rating": {"value": 4}}` (JSON, at most 1 KiB, `Idempotency-Key`) |
| `DELETE {me}/feedback/items/{item}/mine` | Delete own rating |
| `POST {me}/feedback/erase` | Delete all own ratings on this server |

## 16.5 Obligations (Level 1)

### 16.5.1 Server Obligations

1. The server checks every write access according to [Guide: Server, D2](guide-server.md#d2-security-obligations-of-every-server); it enforces `who` (otherwise 403 `forbidden`) and checks values against the scale (400 `invalid_request`).
2. The server rate-limits per account and per address and responds with 429 and `Retry-After`.
3. The server does not store ratings with the `sub`, but under a key that cannot be traced back to the account without a server secret. It deletes own ratings on request (`DELETE`, `erase`) and removes them when the account is deleted.
4. The summary names no individual ratings and no accounts.

### 16.5.2 Client Obligations

1. The "Ratings" area is a protected element according to [Section 15](15-store-design.md#151-terms): client appearance, on a protection plate, with a heading set by the client and the origin line ("Collected by <host>"). The look has no influence on it other than its position in the page.
2. For stores in the alarm state, the client loads nothing from this module. For stores with an unconfirmed server ID, it loads only after a user action.
3. The client MUST make ratings switchable off as a whole (setting and policy).
4. The client does not persistently store third-party data from this module; it treats the user's own rating like account data ([Guide: Client, C2](guide-client.md#c2-security-obligations), item 13).
5. User texts enter the document only as text nodes, addresses in them never become links, and there are no avatars of other users.

## 16.6 User Texts (Level 2)

### 16.6.1 Endpoints

| Endpoint | Purpose |
| --- | --- |
| `GET {pub}/feedback/items/{item}/entries?sort=&cursor=` | Reviews of a public item (`EntryList`), anonymous; items from `members` or access areas never appear here |
| `GET {pub}/feedback/posts/{feed}/{post}/entries` | Comments under a post |
| `GET {pub}/feedback/entries/{id}/replies` | Replies |
| `PUT {me}/feedback/items/{item}/mine` | As in level 1, plus `title`, `text`, `lang` (body at most 16 KiB) |
| `POST {me}/feedback/posts/{feed}/{post}/entries`, `POST {me}/feedback/entries/{id}/replies` | Comment, reply (`replies: all`) |
| `PUT`/`DELETE {me}/feedback/entries/{id}/helpful` | "Helpful" |
| `PUT`/`DELETE {me}/feedback/entries/{id}`, `GET {me}/feedback/mine` | Edit or delete own text; own texts with their state |
| `GET {me}/feedback/profile` | The account's public name at this store (assigned by the server, for example `Player-7Q2K`) |
| `GET {me}/feedback/decisions`, `POST {me}/feedback/decisions/{id}/appeal` | Decisions about own texts and reports; appeal |

An entry (`Entry`) carries `id`, `kind` (`review`, `comment`, `reply`), `author` (`{id, name, role}`; `role: store` only for replies by the store), `owner`, `rating`, `title`, `text`, `lang`, `created_at`, `edited_at`, `helpful`, `replies` (`{count, first}`), and `state` (only for the author and `admin@1`).

### 16.6.2 Server Obligations

1. **Sanitization:** Before storing, the server sanitizes texts: it removes control characters, directional and isolate characters (U+202A–U+202E, U+2066–U+2069), and invisible format characters; normalizes to NFC; and enforces the length according to `max_chars`.
2. **Names:** The server assigns names. An account cannot choose a name that looks like the store, "FSIP", or a role name. Only `admin@1` sets `role: store`.
3. **Rate limits:** per account and hour at most 5 reviews, 20 comments, and 120 "Helpful" votes. The same text within a short time is rejected (429 or 409, respectively). No CAPTCHAs.
4. **Moderation actions:** Every action (`removed`, `visibility_restricted`, `edit_required`, `posting_suspended`, `account_restricted`) requires a statement of reasons with `ground` (`illegal`, `terms`), `reference`, `facts`, `source` (`notice`, `own_initiative`), and information on automated detection. The author learns of it through `notices@1` ([Section 16.7](#167-account-notices-notices1)) and can lodge an appeal.
5. **Reports:** Reports ([Section 10.6](10-legal-and-reports.md#106-reports-profile-reports)) name a target `{"type": "item"|"post"|"entry", …}`; the reporter learns of the decision (`report.decision`).

### 16.6.3 Client Obligations

1. Texts are shown only as text, with `dir="auto"` and "Read more" beyond a fixed length; no links, no images, no formatting.
2. Instead of avatars, the client draws a pattern derived from the pseudonymous author ID. The client labels replies by the store with its own icon and the name from the verified manifest, never with a name from the entry.
3. The client offers "Report…" on every text, "Hide this person" (local only), and "Copy text".
4. Operator tools enable texts only after the operator has confirmed a checklist of duties (`POST {admin}/feedback/duties`, recorded in the audit log).

## 16.7 Account Notices (`notices@1`)

`GET {me}/notices?cursor=` returns `{"notices": [{"id", "type", "created_at", "target"}], "cursor"}`.

1. Types: `feedback.reply`, `feedback.publisher_reply`, `feedback.decision`, `report.decision`, `order.changed`, `order.withdrawal_received`, `subscription.renewal_upcoming`, `subscription.canceled`, `entitlement.granted`, `entitlement.ending`, `entitlement.ended`.
2. The client ignores unknown types.
3. Notices carry no store text; the client builds the sentence.
4. The entitlements head (`entitlements`) carries `notices_seq`, so that the client queries only when needed.
5. At most 500 notices per account.
