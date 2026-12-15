# 9. Live Notifications, Errors, and Diagnostics

This section defines polling, live notifications, behavior under load, the error format, and diagnostics.

## 9.1 Polling and Live Notifications

### 9.1.1 Polling

For the server in the foreground, the client SHOULD poll `timestamp.json` regularly with `If-None-Match`, within the range from `poll.min_seconds` to `poll.max_seconds` and with random jitter, never more often than `poll.min_seconds` and never more often than every 60 seconds.

For all other servers, the following applies:

1. Without installed content from this server, or with background updates switched off, the client MUST NOT contact the server without a user action.
2. Otherwise, the client MAY poll `timestamp.json` at most once per hour and MUST respect `poll.background_seconds`. The reference client polls every 6 hours and once after program start, each time with random jitter.
3. These requests are anonymous. The client MUST NOT keep live notification connections open for servers in the background.
4. The client MAY renew the entitlements head in the background at most once in 24 hours.
5. A client MUST make background contact switchable off per server.

Before every download, the client checks in any case whether the timestamp is still valid.

### 9.1.2 Live Notifications (Profile `live`)

`GET {pub}/events` delivers public notifications without sign-in; `GET {me}/events` delivers personal notifications with sign-in. Both use Server-Sent Events. Notifications never contain data, only what needs to be reloaded. Schema: [`event.schema.json`](../../schemas/event.schema.json).

```
id: 1931
event: entitlements.changed
data: {"revision": 41}
```

| Event | Meaning |
| --- | --- |
| `snapshot.changed` | Catalog or releases changed |
| `entitlements.changed` | Entitlements changed, for example after a purchase |
| `order.changed` | Order status changed |
| `session.revoked` | Session ended; sign in again |
| `status.changed` | Maintenance or outage |

1. The server MUST send a keep-alive (comment line) at least every 30 seconds. If it is missing for 45 seconds, the client falls back to polling.
2. The server MUST close the personal stream when the access token expires. The client reconnects with a new token and uses `Last-Event-ID`.
3. The server MAY limit connections per account and per address and then responds with `429`.

## 9.2 Load and Retry

1. If any URL of a server (including `{pub}`, `{chunks}`, and `{realms}`) responds with 429 or 503, the client MUST respect the `Retry-After` header (seconds or HTTP date) and MUST NOT send another request to this host before then. The client MUST NOT assume a body in Problem Details format at these URLs.
2. After a 429 or 503, the client MUST at least halve the number of concurrent requests to this host (not below 1) and MAY afterwards increase it again only gradually.
3. Without `Retry-After`, the client MUST perform retries with increasing, randomly jittered intervals: a waiting time chosen at random between 0 and min(60 s, 1 s · 2^n) on the n-th consecutive failed attempt.
4. A client MUST NOT start jobs without user action (automatic updates, pre-downloads) while the verified timestamp states `status: "maintenance"` or the current time is within the `maintenance` window. With `status: "degraded"`, the client SHOULD postpone them.
5. The client MUST delay automatic updates after a new snapshot by a random time between 0 and `poll.max_seconds`.
6. A 401 error during a download is not a permanent error. The client renews the token or access grant once. If this fails, the job waits for a sign-in. The client MUST NOT start a sign-in for this without a user action.
7. Permanent errors that the client MUST NOT retry automatically:
   - an invalid signature;
   - a wrong hash according to rule 3 for mirrors ([Section 7.5](07-releases-and-delivery.md#75-mirrors-and-chunks));
   - 403 with `forbidden`, `entitlement_expired`, `entitlement_revoked`, `not_granted`, or `region_blocked`;
   - 404 after exactly one new synchronization.

## 9.3 Error Format

All dynamic endpoints MUST return errors as Problem Details (RFC 9457) with the media type `application/problem+json`. Schema: [`problem.schema.json`](../../schemas/problem.schema.json).

```json
{"type": "urn:fsip:error:entitlement-expired",
 "title": "License expired", "status": 403,
 "fsip_code": "entitlement_expired", "retryable": false,
 "user_action": "renew", "trace_id": "4bf92f3577b34da6a3ce929d0e0e4736"}
```

### 9.3.1 General Codes

| `fsip_code` | Status | Meaning |
| --- | --- | --- |
| `version_unsupported` | 400 | No common protocol version |
| `invalid_request` | 400 | Malformed request, for example parameters or body |
| `auth_required` | 401 | Sign-in required |
| `insufficient_user_authentication` | 401 | Stronger authentication required |
| `forbidden` | 403 | No permission |
| `entitlement_expired` | 403 | Entitlement expired |
| `entitlement_revoked` | 403 | Entitlement ended. The body MAY carry `ended_reason` and `ended_at`. `user_action`: `purchase`, `renew`, or `contact_support` |
| `not_granted` | 403 | The account has no entitlement to an item with a public teaser |
| `region_blocked` | 403 | Not available in this region |
| `not_found` | 404 | Unknown |
| `already_owned` | 409 | Already purchased |
| `price_changed` | 409 | Price changed; confirm again |
| `save_conflict` | 409 | Saved game changed on the server ([Section 11](11-extensions.md)) |
| `precondition_required` | 428 | `If-Match` missing |
| `order_expired` | 410 | Order expired |
| `payment_failed` | 402 | Payment failed |
| `rate_limited` | 429 | Too many requests; respect `Retry-After` |
| `maintenance` | 503 | Maintenance; respect `Retry-After` |

`user_action` tells the client what to offer: `login`, `step_up`, `renew`, `purchase`, `update_client`, `retry`, `contact_support`. `trace_id` follows W3C Trace Context so that support requests can be correlated.

### 9.3.2 Redemption Codes

Codes for redemption ([Section 8.8](08-entitlements-and-commerce.md#88-redemption)):

| `fsip_code` | Status | Meaning |
| --- | --- | --- |
| `passphrase_required` | 403 | The code requires a passphrase |
| `passphrase_invalid` | 403 | Wrong passphrase. The body never states how many attempts remain |
| `code_exhausted` | 410 | All redemptions used up |
| `code_expired` | 410 | Code expired, not yet valid, or withdrawn |
| `holder_not_allowed` | 403 | The code does not apply to this kind of holder. `user_action`: `login` |

### 9.3.3 Administration Codes

Codes of the module `admin@1` ([Section 14](14-administration.md)):

| `fsip_code` | Status | Meaning |
| --- | --- | --- |
| `admin_auth` | 401 | Signed request missing, invalid, too old, or replayed, or pairing code invalid |
| `invalid_path` | 400 | The path is not a permitted content-addressed file |
| `hash_mismatch` | 422 | The SHA-256 of the bytes does not match the name |
| `too_large` | 413 | File or body too large |
| `invalid_signature` | 422 | Signature missing, belongs to no key of the root, or threshold not reached |
| `rollback` | 409 | Version lower than the published one, or root chain altered |
| `inconsistent` | 422 | The state references something missing or is invalid according to Sections [4](04-discovery-and-trust.md), [6](06-catalog-and-layout.md), or [7](07-releases-and-delivery.md) |
| `publish_in_progress` | 409 | Another publication is in progress |

### 9.3.4 Processing Order

1. Token verification MUST precede any evaluation of realm, path, or content. Without a valid token, the server always responds with 401 under `{realms}` and `{me}`, even for unknown resources.
2. `update_client` is only a hint to the user. FSIP does not update clients ([Client guide, C5](guide-client.md#c5-updating-the-client)).

## 9.4 Diagnostics

- **Profile `health`:** `GET {pub}/health` returns the status of individual services: `{"status": "degraded", "services": {"catalog": "ok", "auth": "ok", "content": "degraded", "commerce": "ok"}, "checked_at": "2026-12-11T10:00:00Z"}`. Schema: [`health.schema.json`](../../schemas/health.schema.json).
  - Each value is `ok`, `degraded`, or `down`.
  - `status` is the worst value of all services; `checked_at` is the time of the check.
  - Services that the server does not offer are omitted. The server MAY list further services with `x-` names.
- **Profile `telemetry`:** The server manifest lists, under `telemetry`, the URL, the data collected, and the purpose.
  - The client MUST obtain consent before sending for the first time, separately for metrics and crash reports.
  - The user MUST be able to inspect crash reports before they are sent, because they can contain memory contents.
  - Format: OpenTelemetry (OTLP) for metrics; minidump with metadata for crashes.
- The connection test and the diagnostic package are client features and are described in Part B, not in the protocol.
