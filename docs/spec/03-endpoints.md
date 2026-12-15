# 3. Endpoint Catalog

## 3.1 Base URLs

Only `/.well-known/fsip.json` is fixed. The server announces all other base URLs in the server manifest under `endpoints`. The paths below a base URL are fixed.

| Base URL | Meaning | Default |
| --- | --- | --- |
| `{pub}` | Public and cacheable | `/fsip/pub` |
| `{me}` | Personal, only with sign-in | `/fsip/me` |
| `{chunks}` | Chunks; MAY be hosted on a CDN | `/fsip/chunks` |
| `{realms}` | Files for signed-in accounts only ([Section 3.5](#35-public-and-protected-base-urls)); MAY be hosted on a CDN | `/fsip/realms` |
| `{as}` | The server's authorization server, taken from its OpenID Connect Discovery document | – |

## 3.2 Content Addressing and Idempotency

1. Files with `{hash}` in their name are content-addressed: the name is the SHA-256 of the delivered bytes in hex. They never change and SHOULD be delivered with `Cache-Control: immutable`.
2. The client finds the current name through the snapshot.
3. All `POST` endpoints with side effects MUST accept the `Idempotency-Key` header and MUST return the same response when a request is repeated.

## 3.3 Endpoints

| Endpoint | Purpose | Profile | Requirement |
| --- | --- | --- | --- |
| `GET /.well-known/fsip.json` | Server manifest (DSSE envelope): name, icon, profiles, base URLs, sign-in, legal information | `core` | MUST |
| `GET {pub}/root/{n}.json` | Root of trust, numbered consecutively from 1 | `core` | MUST |
| `GET {pub}/timestamp.json` | Current snapshot, status, maintenance, message of the day; cacheable for a short time | `core` | MUST |
| `GET {pub}/snapshot/{hash}.json` | Directory of all current files with hash and version | `core` | MUST |
| `GET {pub}/catalog/{hash}.json` | Catalog part: entries, categories, facets | `core` | MUST |
| `GET {pub}/items/{hash}.json` | Product page of an entry | `core` | MUST |
| `GET {pub}/releases/{hash}.json` | Releases, channels, update rules, and changelog of an entry | `core` | MUST for entries with files |
| `GET {pub}/manifests/{hash}.json` | Release manifest: files, chunks, installation steps | `core` | MUST for entries with files |
| `GET {chunks}/{hash}` | A single chunk | `core` | MUST for entries with files |
| `GET {pub}/assets/{hash}` | Images and videos | `core` | MUST, if referenced |
| `GET {pub}/layout/{hash}.json` | Home page layout | `core` | MAY |
| `GET {pub}/strings/{hash}.json` | Translations per language | `core` | MAY |
| `GET {pub}/look/{hash}.json` | Store design ([Section 15](15-store-design.md)) | `look` | MAY |
| `GET {pub}/search-index/{hash}.json` | Search data for local search | `core` | SHOULD without `search` |
| `GET {pub}/snapshot-node/{hash}.json`, `GET {pub}/snapshot-delta/{hash}.json` | Nodes and changes of the snapshot tree ([Section 6.1](06-catalog-and-layout.md#61-snapshot)) | `core` | MUST if `fanout` is not empty |
| OpenID Connect Discovery, Authorization, Token, Revocation | Sign-in, renewal, sign-out | `auth` | MUST |
| `POST {as}/token` with Token Exchange (RFC 8693) | Token in exchange for the operating system sign-in (Windows WAM, macOS Platform SSO) | `auth` | MUST for method `os_sso` |
| `POST {as}/negotiate/token` | Token via Kerberos (Windows sign-in on a corporate network) | `auth` | MUST for `os_sso` with Kerberos |
| `POST {as}/token` with client certificate | Token via smart card or device certificate (RFC 8705) | `auth` | MUST for method `mtls` |
| `GET {me}/session` | Who am I, groups, session expiry | `auth` | MUST |
| `GET {me}/entitlements` | Signed list of entitlements | `entitlements` | MUST |
| `GET {me}/entitlements/items/{hash}` | Entitlement list belonging to the signed head | `entitlements` | MUST |
| `GET {me}/keys/{item}` | Keys for encrypted chunks | `entitlements` | MUST, if protected content is offered |
| `POST {me}/chunk-grant` | Short-lived access grant for the CDN | `entitlements` | MAY |
| `POST {me}/redeem` | Redeem a key or voucher | `redeem` | MUST |
| `GET {pub}/feedback/summary?items=<id>,…` | Rating summaries, at most 50 items | `feedback` | MUST |
| `GET`/`PUT`/`DELETE {me}/feedback/items/{item}/mine`, `POST {me}/feedback/erase` | Read, set, or delete one's own rating; delete all of one's own ratings | `feedback` | MUST |
| `GET {pub}/offers/{id}` | Offer: price, seller, legal texts | `commerce` | MUST |
| `POST {me}/orders` | Create an order | `commerce` | MUST |
| `POST {me}/orders/{id}/confirm` | Place a binding order, receive the payment method | `commerce` | MUST |
| `GET {me}/orders`, `GET {me}/orders/{id}` | Order history and status | `commerce` | MUST |
| `POST {me}/orders/{id}/withdraw` | Withdraw from a contract | `commerce` | MUST for consumers in the EU |
| `GET {me}/subscriptions`, `POST {me}/subscriptions/{id}/cancel` | View and cancel subscriptions | `commerce` | MUST, if subscriptions are offered |
| `GET {me}/feeds/{id}` | Personal list (IDs only) | `feeds` | MUST |
| `GET {pub}/search` | Search with filters and cursor | `search` | MUST |
| `GET {pub}/changes?since={version}` | Changes since a snapshot version | `changes` | MUST |
| `GET {pub}/events` | Public live notifications (Server-Sent Events) | `live` | MUST |
| `GET {me}/events` | Personal live notifications (Server-Sent Events) | `live` | MUST, if `auth` is present |
| `GET {pub}/health` | Status of individual services | `health` | MUST |
| `POST {pub}/reports`, `GET {pub}/reports/{id}` | Report content, status of a report | `reports` | MUST |
| `GET {me}/saves/{item}`, `GET`/`PUT`/`DELETE {me}/saves/{item}/{slot}`, `GET`/`PUT {me}/saves/{item}/chunks/{hash}` | List, load, store, and delete saved games; their chunks ([Section 11](11-extensions.md)) | `cloud_saves` | MUST |
| `POST` to the URL given in the manifest | Crash reports, metrics | `telemetry` | MUST |

## 3.4 Server List Status and Sign-In

**Status check for the server list.** There is no dedicated "ping" endpoint. The client requests `fsip.json` and `timestamp.json` with `If-None-Match`. Name and icon are in the server manifest; status, maintenance, and the message of the day are in the timestamp. This also works for purely static servers.

**Sign-in.** FSIP uses the endpoints of the authorization server as defined by OAuth 2.0 and OpenID Connect, and defines only what is missing there (see [Section 5](05-authentication.md)).

## 3.5 Public and Protected Base URLs

1. **`{pub}` is always public.** A server MUST NOT require sign-in for any URL under `{pub}`.
2. Files that only signed-in accounts may see are located under the base URL `{realms}` (default `/fsip/realms`, MAY be hosted on a CDN). In this version they are located only under `{realms}/members/`.
3. Personal responses generated per account remain under `{me}`. In addition, `{me}` provides `POST {me}/realm-grant` and `GET {me}/realm-pointer` ([Section 6.2](06-catalog-and-layout.md#62-members-realm-realms1)).
4. The following MUST be reachable without sign-in:
   - `/.well-known/fsip.json`
   - `{pub}/root/{n}.json`
   - `{pub}/timestamp.json`
   - the images under `{pub}/assets/` that the server manifest references
   - `{pub}/reports` and `{pub}/health`, if offered
