# 14. Administration (`admin@1`)

**Status:** Normative for servers and administration tools that implement `admin@1`.

`admin@1` is an optional, open module through which an administration tool (for example FSIP Studio, or `fsip push` in a CI pipeline) uploads fully signed files to a server and manages accounts, reports, and statistics. As a result, every administration tool works with every server that offers the module. Clients ([Guide: Client](guide-client.md)) do not know this module.

**Principle: signing happens at the operator, not on the server.**

1. Root, `targets`, and publisher keys never leave the operator's machine.
2. The administration tool packs, encrypts, and signs locally and uploads only fully signed files.
3. The server verifies everything as a client would before making it visible.
4. An admin key authorizes uploading, not signing. Whoever steals the server or an admin key cannot publish content in the operator's name.

## 14.1 Base URL and Visibility

1. The operator gives the base URL `{admin}` (for example `https://store.example:8444/` or `https://store.example/fsip-admin`) directly to the tool. It MUST NOT appear in the server manifest and MUST NOT lie under `{pub}`, `{me}`, `{chunks}`, or `{realms}`. The server SHOULD offer it on a separate port or on a freely chosen path, and MAY restrict it to address ranges (IP allowlist).
2. All responses carry `Cache-Control: no-store`. Errors are Problem Details ([Section 9.3](09-live-errors-diagnostics.md#93-error-format)).
3. `GET {admin}/hello` is reachable without sign-in and returns `{"module": "admin@1", "instance": "<id>", "server_id": "sha256:…" | null, "server_time": "…"}`. `instance` is a random, persistent identifier of the server (identical across multiple instances); it binds signed requests to exactly this server.

## 14.2 Admin Keys and Request Authentication

1. **Admin keys:** Each tool has its own Ed25519 key pair (admin key). The server knows only the public keys, each with name, role, and time of registration. The key ID is formed as in [Section 1.3](01-principles.md#13-general-rules) (SHA-256 of the 32 bytes, hex).
2. **Signed request (REQUIRED):** Every request except `hello` carries

   ```text
   Authorization: FSIP-Admin keyid="<hex>", ts="<Unix seconds>", nonce="<16–64 characters base64url>", sig="<base64url, 64 bytes>"
   ```

   The signature covers the UTF-8 bytes of

   ```text
   fsip-admin-v1
   <instance>
   <METHOD>
   <path with query, relative to {admin}, e.g. /blobs/missing>
   <ts>
   <nonce>
   <SHA-256 of the body, hex (empty body: hash of the empty byte string)>
   ```

   The server MUST check that:

   - the key is registered;
   - the signature is valid;
   - `ts` differs from the server clock by at most 60 seconds;
   - `nonce` has not been seen for this key within the last 120 seconds (shared state store, so that multiple instances detect replays);
   - the body hash matches.

   Every failure results in `401 admin_auth`; the reason is recorded only in the server's log.
3. **mTLS (MAY):** A server MAY additionally require a client certificate on the admin port. It does not replace signed requests; tools MUST support signed requests.
4. **Registration:** A key is added either on the server itself (command line, setup assistant) or through a **pairing code**:
   - A pairing code is single-use, valid for at most 15 minutes, has at least 80 bits of randomness, and is stored on the server only as a hash.
   - The tool sends `POST {admin}/pair` with `{"code", "name", "public": "<Base64, 32 bytes>"}`, signed with the new key (proof of possession).
   - The code is consumed atomically. A second attempt with the same code and expired codes result in `401 admin_auth`.
   - The server rate-limits failed attempts per address (reference: 5 per minute).
   - The response contains `key_id`, `role`, `server_id`, and `instance`. The tool MUST compare `server_id` with its own record of the server ID as soon as the server has one.
5. **Roles:**

   | Role | Permitted actions |
   | --- | --- |
   | `owner` | Everything, including admin keys, pairing codes, and the audit log |
   | `publisher` | Upload and publish files, but only changes to the items in `items` (product page, release list, and their entries in the catalog and search data); no root, no server manifest, no layout |
   | `support` | Grant and revoke entitlements, create redemption codes, handle reports, statistics |
   | `readonly` | `info`, `stats` |

   The last `owner` cannot be removed.
6. **Rate limits:** per key and per address (reference: 600 requests per minute; pairing 5 per minute). Request bodies are limited to 64 KiB, except for file uploads.

## 14.3 Endpoints

| Endpoint | Role | Purpose |
| --- | --- | --- |
| `GET {admin}/hello` | – | Module, `instance`, server ID, time |
| `POST {admin}/pair` | Pairing code | Register an admin key |
| `GET {admin}/info` | all | Own role, versions (`root`, `timestamp`, `snapshot`, `manifest`), the server's online keys, limits, head of the audit log |
| `POST {admin}/blobs/missing` | `owner`, `publisher` | `{"paths": [...]}` (at most 10,000) → `{"missing": [...]}` |
| `PUT {admin}/blobs/{path}` | `owner`, `publisher` | Upload one content-addressed file |
| `POST {admin}/publish` | `owner`, `publisher` | Verify a new state and make it visible atomically; `dry_run` only verifies |
| `GET`/`POST {admin}/keys`, `DELETE {admin}/keys/{key_id}`, `POST {admin}/pairing-codes` | `owner` | Admin keys and pairing codes |
| `GET {admin}/audit?after={seq}&limit={n}` | `owner` | Audit log |
| `GET {admin}/stats` | all | Retrievals per item and day |
| `GET {admin}/entitlements/{sub}`, `PUT`/`DELETE {admin}/entitlements/{sub}/{item}` | `owner`, `support` | View, grant, and end entitlements ([Section 8.2](08-entitlements-and-commerce.md#82-end-of-an-entitlement)) |
| `POST {admin}/redeem-codes` | `owner`, `support` | Create redemption codes (see below) |
| `GET {admin}/redeem-codes` | `owner`, `support` | Batches with identifier, `label`, properties, and counters (redemptions, paused and revoked codes); never the codes themselves |
| `POST {admin}/redeem-codes/{id}/revoke` | `owner`, `support` | Revoke a batch; with `{"end_rights": true}`, the entitlements granted through it also end (`ended_reason: "revoked"`) |
| `POST {admin}/markets/acknowledge` | `owner` | Record the operator's acknowledgment of a high-risk country (`code`, `name`, `action: unlock/lock`, `profile_version`) in the audit log; the unlocking itself is stated in `markets.unlocked` of the server manifest |
| `GET {admin}/reports`, `POST {admin}/reports/{id}` | `owner`, `support` | View and handle reports ([Section 10.6](10-legal-and-reports.md#106-reports-profile-reports)) |

[Section 16.6](16-feedback.md#166-user-texts-level-2) defines one further endpoint, `POST {admin}/feedback/duties` (operator confirmation of the duties checklist for user texts, recorded in the audit log). Its required role is not specified in this version.

**Request body of `POST {admin}/redeem-codes`** (field list):

```text
{"label", "count", "grants": {"items": [{"item", "grant"}]}, "max_redemptions",
 "holders": ["account"], "redeem_from", "redeem_until", "valid_until",
 "valid_for_days", "passphrase", "transferable"}
```

The older form `{"item", "count"}` remains valid. The response returns the codes exactly once, together with the identifier of the batch.

## 14.4 Uploading

1. Only **content-addressed** files under the fixed paths from [Section 3](03-endpoints.md) are uploaded:
   - `{pub}/<folder>/<hex>.json` for `snapshot`, `snapshot-node`, `snapshot-delta`, `catalog`, `items`, `releases`, `manifests`, `layout`, `strings`, `search-index`, `look`;
   - `{pub}/assets/<hex>`;
   - `{chunks}/<hex>`.

   The server MUST reject every other path (`400 invalid_path`), in particular `..`, encoded or hidden segments, `fsip.json`, `timestamp.json`, and `root/`.
2. The server MUST verify that the SHA-256 of the bytes matches the name (`422 hash_mismatch`) and MUST limit sizes (`413 too_large`; reference: chunk 64 MiB, metadata 8 MiB).
3. Because every file is named after its hash, uploading can be resumed at any point and remains invisible to clients as long as no snapshot points to the file. `blobs/missing` reports what is still missing; the tool uploads only that.

Sealed chunks and the `members` tree can also be uploaded this way; see [Section 17.5](17-access-areas-and-devices.md#175-publishing-through-admin1).

## 14.5 Publishing

`POST {admin}/publish` with:

```text
{"roots": ["<Base64 of a root envelope>", …], "manifest": "<Base64 of the envelope of fsip.json>",
 "snapshot": "sha256:…", "timestamp": "<Base64>" | null, "dry_run": false}
```

1. **Verification as a client would:** The server MUST fully verify the proposed state according to [Section 4](04-discovery-and-trust.md):
   - new root versions as an unbroken chain from the current one (threshold of the old and of the new version);
   - the server manifest with role `targets` and origin;
   - the timestamp;
   - the snapshot tree with deltas;
   - all `targets` files (with publisher signature in case of delegation);
   - release manifests with their parts, and all chunks (present, hash).

   If the snapshot names `look/v1`, the server verifies the look as a client would according to [Section 15](15-store-design.md) (schema, budgets, every file including rebuild, flash check, every variant). Errors: `422 inconsistent`, with the look's diagnostics in `errors`.

   If the server does not yet have a root, the first publication establishes `root/1.json` and thereby the server ID (role `owner` only).
2. **No rollbacks:**
   - `root` versions are only appended.
   - The `version` of timestamp, snapshot, and server manifest MUST be greater than the published one (equal only for an identical file).
   - No `targets` file in the snapshot MAY have a smaller `version` than before.
   - `root/1.json` MUST NEVER change.
   - Foreign signatures (keys not in the root) are an error.

   This also applies to `owner` (`409 rollback` or `422 invalid_signature`, respectively). A rollback is permitted only after an **emergency command on the server itself** (reference: `fsip-serverd admin allow-rollback --minutes 10 --reason …`), for at most 60 minutes and for one publication, and is recorded in the audit log. It cannot be triggered through `{admin}`.
3. **Scope of the `publisher` role:** Changed, new, or removed logical names may only be `items/<id>` and `releases/<id>` of the publisher's own items, plus `catalog/*` and `search-index` insofar as only entries of the publisher's own items change in them. No new root; the server manifest's content remains unchanged.
4. **Atomicity:** Only when all checks have passed does the server write, in this order: the new `root/{n}.json`, `.well-known/fsip.json`, and finally `timestamp.json`. The content-addressed files are already in place. If anything aborts before that, the old state remains visible and valid. Multiple instances never publish concurrently (lock in the shared state; otherwise `409 publish_in_progress`).
5. **Timestamp:** If the server holds its own online key for the role `timestamp` ([Section 14.6](#146-online-roles-on-the-server)), it signs the timestamp itself and `timestamp` remains `null`. Otherwise the tool MUST send a signed timestamp.
6. The response states the verified versions, the number of items, manifests, and chunks, as well as warnings and errors. `dry_run: true` verifies everything and writes nothing.

## 14.6 Online Roles on the Server

As is usual with TUF, `timestamp` and `snapshot` are online roles ([Section 4.2.1](04-discovery-and-trust.md#421-online-roles)). A server with `admin@1` MAY hold its own key for `timestamp` and MAY hold one for `snapshot`. The key is generated on the server and never leaves it; `GET {admin}/info` returns its public part. It becomes valid only when the operator adds it to the role in a new root version (alongside the operator's own key, threshold 1). From then on, the server:

1. renews the timestamp on its own before it expires (reference: when less than half of its validity remains), without a cron job at the operator;
2. if it holds `snapshot`, renews the snapshot root with an unchanged file list and `version` + 1 before it expires;
3. likewise renews the **area pointers** before they expire (reference: when less than half of the previous validity `expires` − `server_time` remains). Area pointers are `{realms}/members/pointer.json` (kind `realm-pointer`) and `{pub}/spaces/<id>/pointer.json` (kind `space-pointer`), both role `timestamp`. For this:
   - The server MAY re-sign only a pointer that is signed with the `timestamp` role of the current root, and MUST leave its content unchanged (`realm` or `space`, `snapshot` with `hash`, `version`, and `sealed`, `epoch`).
   - Only `expires` and `server_time` change. `expires` MUST be later than before and at most 400 days after `server_time`.
   - The version of an area stays the same and never decreases.
   - The server MUST NOT extend the `members` pointer beyond the expiry of the area's root.
   - The server never signs or seals area roots, link files, or content; it cannot read the root of an access area.

   The tool SHOULD therefore give area roots a considerably longer validity than their pointers (reference: root 365 days, pointers like the snapshot); freshness is ensured by the short-lived pointer, just as the timestamp does for the public snapshot. `GET {admin}/info` reports `renews_areas: true` if the server renews in this way; otherwise the tool SHOULD warn before the pointers expire ("Areas expire on … – publish again or enable automatic renewal").

A stolen online key only allows serving a valid state for longer, or freezing it, never publishing foreign content (which `targets` signs). This also applies to area pointers, whose roots are signed by `snapshot`. Before publishing, the tool MUST query the current versions of timestamp and snapshot from the server and count beyond them.

## 14.7 Audit Log

1. The server MUST log every request under `{admin}` except `hello`: `seq`, `time`, `key_id` (or `pairing`), `role`, `action`, `target`, `result` (`ok`, `denied`, `failed`), `detail`, address.
2. Entries are chained: `hash = SHA-256("fsip-audit-v1\n" + prev + "\n" + JCS(entry without hash))`, where `prev` is the `hash` of the previous entry (64 zeros for the first entry), in hex.
3. `info` returns `audit_head` (`seq`, `hash`). A tool SHOULD store the most recently seen head and SHOULD report a chain that no longer contains it as tampering.

## 14.8 Statistics

`GET {admin}/stats` returns `{"items": {"<id>": {"total": n, "days": {"2027-01-05": n}}}}`: retrieved release manifests per item and day. The server MUST NOT store personal data for this purpose (no addresses, no accounts).
