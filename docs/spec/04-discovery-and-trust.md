# 4. Discovery and Trust

This section defines the server manifest, the chain of trust, the first contact with a server, FSIP links, the fixed order of metadata updates, the timestamp, and trusted time.

## 4.1 Server Manifest

The DSSE envelope at `/.well-known/fsip.json` has the type `application/vnd.fsip.server+json`. Schema: [`server-manifest.schema.json`](../../schemas/server-manifest.schema.json).

Example payload:

```json
{
  "fsip": ["2027-01"],
  "version": 14,
  "server": {
    "name": {"de": "Beispiel-Apps", "en": "Example Apps"},
    "icon": "sha256:…", "publisher": "Example Corp.",
    "homepage": "https://example.com", "account_url": "https://account.example.com"
  },
  "id": "sha256:<hash of root/1.json>",
  "profiles": {"core": 1, "auth": 1, "entitlements": 1, "live": 1},
  "requires": ["core@1", "auth@1"],
  "endpoints": {"pub": "/fsip/pub", "me": "/fsip/me",
                "chunks": "https://cdn.example.com/fsip"},
  "auth": {"issuer": "https://login.example.com",
           "methods": ["oidc", "os_sso"],
           "required_for": "all"},
  "access": "org_only",
  "content_kinds": ["app", "document", "collection"],
  "legal": { "…": "see Section 10" }
}
```

### 4.1.1 Fields

1. **`fsip`:** The client MUST use `fsip` to select the highest common specification version and MUST send it in the `FSIP-Version` header with every request to a dynamic endpoint. If there is no common version, the client displays "This server requires a different client version".
2. **`requires`:** Profiles and versions that a client MUST understand in order to use the server. There is no minimum version of any particular client.
3. **`auth.issuer`:** The authorization server of this FSIP server (see [Section 5](05-authentication.md)).
4. **`auth.required_for`:** `none`, `some` (individual items require sign-in or purchase), or `all`.
5. **`access`:** `public`, `public_login`, `invite`, `org_external`, or `org_only`. The client displays this value; the server enforces it.
6. **Signature:** The server manifest MUST be signed by the `targets` role. The client verifies it only after it has verified the root.
7. **`delivery`** (MAY), for example `"delivery": {"max_parallel": 8, "range": true}`:
   - `delivery.max_parallel` (1 to 32): The maximum number of concurrent requests a client makes per host under `{chunks}`, `{pub}`, and `{realms}`. The client MUST NOT exceed this number. If the value is absent, the client MUST NOT make more than 4 concurrent requests per host.
   - `delivery.range` (default `false`): `true` declares that `{chunks}` answers range requests (RFC 9110, `Range: bytes`). Servers SHOULD offer this.
8. **`catalog_access`:** `public` (default) or `login`. With `login`, the server has no public catalog:
   1. The public snapshot remains mandatory and is then empty.
   2. The server MUST list `realms@1` and `auth@1` in `requires`.
   3. `auth.required_for` MUST be `all`.
   4. `access` MUST NOT be `public`.
   5. The server manifest MUST still contain `server.name`, `auth`, and, where [Section 10](10-legal-and-reports.md) requires it, `legal`.
9. **`endpoints.realms`:** The base URL `{realms}`. **`realms.delivery`:** `token` or `grant` ([Section 7.6](07-releases-and-delivery.md#76-retrieving-protected-files-realms1)). A server that offers the realm alongside a public catalog lists `realms` only under `profiles`.

## 4.2 Chain of Trust

The chain of trust follows The Update Framework (TUF).

| Role | Signs | Keys | Validity (recommended) |
| --- | --- | --- | --- |
| `root` | All role keys with thresholds, delegations, domain moves | Offline, several persons, threshold for example 2 of 3 | 1 year |
| `targets` | Server manifest, catalog, product pages, release lists, release manifests, layout, translations, search data | In the build system or online | None of its own; freshness through the snapshot ([Section 6.1](06-catalog-and-layout.md#61-snapshot)) |
| `snapshot` | Directory of all current `targets` files with version | Online | 7 days |
| `timestamp` | Current snapshot, status, message of the day | Online | 1 day |
| `entitlements` | Entitlement lists | Online in the backend | 1 day |

### 4.2.1 Online Roles

1. `timestamp` and `snapshot` are online roles. Their keys MAY reside on the server that delivers the files, so that the server can renew the timestamp without operator involvement ([Section 14.6](14-administration.md#146-online-roles-on-the-server)).
2. For this purpose, a role MAY have several keys with threshold 1 (the operator's key and the server's key).
3. `root`, `targets`, and publisher keys MUST NOT reside on the delivering server. A server holding these keys is not a protocol error, but it removes the protection described in [Section 12](12-mutual-verification.md).

### 4.2.2 Root File

The root file lists, for each role, the key IDs, the public keys, and the threshold (how many signatures are required).

1. The root file MAY additionally delegate `targets` for individual items to publisher keys. The release manifests of those items MUST then also be signed by the delegated key. A compromised server therefore cannot inject builds from someone else.
2. The root file MUST list `origins`: the domains under which the server may appear. The client MUST verify that the URL from which it loaded the server manifest is listed there. This prevents anyone from serving the signed files of another server under their own domain.

Structure of the root file (payload of the DSSE envelope at `{pub}/root/{n}.json`, type `application/vnd.fsip.root+json`, key IDs shortened). Schema: [`root.schema.json`](../../schemas/root.schema.json).

```json
{"version": 3, "expires": "2027-12-01T00:00:00Z",
 "keys": {
   "4e1f…c2": {"alg": "ed25519", "public": "pUXui/QEpiS0Vfh8iL4ddQ7GFNpn6UOs1SkH/w0jZZY="},
   "9b07…11": {"alg": "ed25519", "public": "…"}, …},
 "roles": {
   "root":         {"keyids": ["4e1f…c2", "9b07…11", "d3a8…5e"], "threshold": 2},
   "targets":      {"keyids": ["7c55…a0"], "threshold": 1},
   "snapshot":     {"keyids": ["0f92…7d"], "threshold": 1},
   "timestamp":    {"keyids": ["0f92…7d"], "threshold": 1},
   "entitlements": {"keyids": ["a61b…44"], "threshold": 1}},
 "delegations": [{"name": "Indie Studio", "keyids": ["e8d0…3b"], "threshold": 1,
                  "items": ["com.example.game"]}],
 "origins": ["example.com", "apps.example.com"]}
```

- `version` starts at 1 and increases by exactly 1 with each new version. `expires` is required.
- `keys`: key ID → `{alg, public}`. `alg` is `ed25519`. `public` is the raw 32-byte key in Base64 (standard alphabet with padding). The client MUST verify that the key ID is the SHA-256 of these 32 bytes ([Section 1.3](01-principles.md#13-general-rules)).
- `roles`: Every root file MUST list `root`, `targets`, `snapshot`, and `timestamp`. Only servers with the profile `entitlements` list `entitlements`. Each role has `keyids` (only IDs from `keys`) and `threshold` (at least 1, at most the number of `keyids`).
- `delegations` (MAY): Each entry has `name`, `keyids`, `threshold`, and `items` (item IDs). An item MUST NOT appear in more than one delegation.
- `origins`: Host names in lowercase, without scheme and path, optionally with port. At least one.

## 4.3 First Contact

The server ID is the SHA-256 of the payload (not the envelope) of `root/1.json`. It never changes, not even with new root versions.

1. The client loads `fsip.json`, reads `id` from it, and loads `root/1.json`.
2. The client MUST verify that the hash of `root/1.json` equals `id` and that the file is signed by its own root threshold.
3. The client MUST confirm the server ID from an independent source if one is available: the policy, a signed server directory, an offline bundle with a known ID, or a DNS record `_fsip.<domain>` (TXT) with DNSSEC.
4. If no such source exists, the client displays the ID as "unconfirmed" and remembers it (as with SSH). From then on, any deviation is an alarm.
5. The update follows as described in [Section 4.5](#45-update-order).

## 4.4 Links to Servers and Items

1. **Form.** An FSIP link has the form `fsip://<host>[:<port>]/<action>[?sid=<server-id>][#<secret>]`.
   - `<host>` is the host from which the client loads `https://<host>[:<port>]/.well-known/fsip.json`.
   - Actions: `store` (or empty): display the store, and offer to add it if it is not yet in the server list; `item/<item-id>`: display the product page; `unlock`: offer access.
   - `<secret>` is `c1.<code>` (a redemption code, [Section 8.8](08-entitlements-and-commerce.md#88-redemption)) or, reserved for `spaces@1`, `s1.<43 base64url characters>`.
2. **`sid`** (MAY) is the server ID as 64 hex characters. If the server's server ID differs, the client MUST abort. A matching `sid` is **not** an independent confirmation as described in [Section 4.3](#43-first-contact) item 3 and MUST NOT change the status "unconfirmed".
3. **Validation.** A link is at most 1,024 characters long.
   - The client MUST reject links that contain user information (`user@`), whitespace, control characters, invisible formatting characters, percent-encoding in the host, a different structure, or an unknown version of the secret.
   - The client treats an unknown action like `store`.
   - The client displays hosts with non-ASCII characters in their Punycode form.
4. **A link is a request to open something.** Without explicit user confirmation, the client MUST NOT, as a result of a link, contact a server that is not in the server list, add a server, or redeem a code. The client MUST NOT, as a result of a link, ever trigger a sign-in, an order, an installation, or a program launch.
5. **Display before acting.** Before the first network contact, the client MUST display the host from the link and the requested action. Before adding a server, the client MUST display the name, host, fingerprint, and confirmation status of the server ID, taken from the verified data. If several links arrive in quick succession, the client displays them one after another; it SHOULD hold at most a few and discard the rest.
6. **No tokens.** An FSIP link never carries tokens. Servers and clients MUST NOT use `fsip:` URLs as the redirect target of a sign-in or payment ([Section 5](05-authentication.md), [Section 8](08-entitlements-and-commerce.md)).
7. **Secrets.** The client MUST NOT log secrets from links and MUST keep them in memory only until the operation has completed or been aborted.
8. **Zone rule.** The zone rule applies ([Client guide, C2](guide-client.md#c2-security-obligations), item 6): a link to a host on the local network is opened only if the policy allows it.

## 4.5 Update Order

The client updates the metadata of a server in the following fixed order.

1. **Root:** Load `root/{n+1}.json` until the server responds with 404.
   - Only 404 ends the chain. 401, 403, 5xx, an oversized response, or a network error is a failure: the client MUST treat the synchronization as failed, display "Key verification not possible", and refuse new downloads until the chain has again been fully verified.
   - Each new version MUST be signed both by the threshold of the previous version and by its own threshold, and `version` MUST increase by exactly 1.
2. **Timestamp:** Signature by the `timestamp` keys, `version` not lower than the stored one, not expired.
3. **Snapshot:** Hash as stated in the timestamp, signature by the `snapshot` keys, `version` not lower, not expired.
4. **Targets files:** Hash as stated in the snapshot AND signature by the `targets` keys (with delegation, additionally the publisher keys). The `version` of each file MUST NOT decrease.
5. **Chunks:** Hash as stated in the release manifest.

**Members realm** (signed in only, only with the profile `realms`), after step 4:

6. **Realm snapshot:** The pointer is taken from the verified timestamp (`realms.members`), or alternatively from the verified pointer at `{me}/realm-pointer`. Hash as stated in the pointer, signature by the `snapshot` role, `realm` equal to `members`, `version` equal to the one in the pointer and not lower than the stored one, not expired.
7. **Realm files:** As in step 4, with a separate high-water mark per name.
8. **Chunks:** Hash as stated in the release manifest.

If a step from step 6 onward fails, the public tree remains unaffected.

**Failure handling.**

1. If a step fails, the client discards everything from that step onward and keeps the last verified state.
2. If `timestamp` or `snapshot` has expired and there is no new version, the client MUST refuse new downloads. Installed content remains usable.
3. An expired `root` can only be resolved by a new root version.

**Moving to a new domain.** The server manifest at the old location lists `moved_to`. The client follows only if the same server ID applies at the new location and the new domain is listed in the `origins` of a valid root version. The move is therefore authorized by the root threshold, not by the online key.

## 4.6 Timestamp

Schema: [`timestamp.schema.json`](../../schemas/timestamp.schema.json).

```json
{"version": 8812, "expires": "2026-12-12T10:00:00Z",
 "server_time": "2026-12-11T10:00:00Z",
 "snapshot": {"hash": "sha256:…", "version": 8812},
 "status": "ok",
 "motd": {"en": "New version of Tool X"},
 "maintenance": {"from": "2026-12-20T22:00:00Z", "to": "2026-12-21T02:00:00Z"},
 "poll": {"min_seconds": 300, "max_seconds": 900}}
```

`status` is `ok`, `degraded`, or `maintenance`. Mandatory updates are not listed here but in the release list ([Section 7.1](07-releases-and-delivery.md#71-release-list)), because they apply per item and are signed by `targets`.

Example with additional fields:

```json
{"version": 8812, "expires": "2026-12-13T10:00:00Z",
 "server_time": "2026-12-12T10:00:00Z",
 "snapshot": {"hash": "sha256:…", "version": 8812},
 "root_version": 3, "manifest_version": 15,
 "realms": {"members": {"hash": "sha256:…", "version": 412}},
 "advisory": {"level": "security", "since": "2026-12-10T09:00:00Z"},
 "status": "ok",
 "poll": {"min_seconds": 300, "max_seconds": 900, "background_seconds": 21600}}
```

- **`root_version`:** The current root version. If it is higher than the verified one and the missing version cannot be loaded, the client MUST treat the synchronization as failed and refuse new downloads.
- **`manifest_version`:** The client MUST reject a server manifest whose `version` is lower.
- **`poll.background_seconds`** (MAY): The minimum interval for requests from clients that do not show the server in the foreground. The client MUST use the larger of this value and its own interval. It treats values below 3,600 as 3,600 and values above 604,800 as 604,800.
- **`realms.members`** (SHOULD with the profile `realms`): Pointer to the realm snapshot. This makes it publicly visible that and when the realm changes, but not what changed.
  - A server that wants to hide this as well omits the field and provides, at `GET {me}/realm-pointer`, a DSSE envelope of the `timestamp` role (type `application/vnd.fsip.realm-pointer+json`) with `{"realm": "members", "snapshot": {"hash", "version"}, "expires", "server_time"}`. It is identical for all accounts.
  - Other realm IDs are reserved. The client MUST ignore them.
- **`advisory`** (MAY): `level` is `security`. The server thereby states that since `since` there are security-relevant releases that only signed-in accounts can see. The client SHOULD show a notice to signed-out users who have installed content from this server. The field MUST NOT reveal anything about individual items.

Static servers without a daily signing run SHOULD choose a validity of 7 to 30 days for `timestamp`. New releases, and revocations as well, then reach clients correspondingly later.

## 4.7 Trusted Time

The client does not check expiry blindly against the system clock.

1. The client persistently stores, per server, the highest signed `server_time` it has seen and the highest system time it has ever seen.
2. "Now" is the largest of these three values: the system clock, the highest server time, and the highest system time ever seen.
3. If the system clock is more than 5 minutes behind the highest time ever seen, the client MUST treat this as the clock having been set back: every `offline_until` is then considered expired until the client has verified online again.
4. If the system clock deviates from the server time by more than 5 minutes, the client displays a notice about the system clock.
5. If the `server_time` of a freshly loaded, valid timestamp is lower than the stored highest system time, the client resets that stored value for the server to the `server_time`. A clock that was once set incorrectly therefore does not lock the client permanently.
