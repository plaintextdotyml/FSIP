# fsip-server: server SDK and reference server

Crate `crates/fsip-server`: the **server SDK** (library, entry point `fsip_server::sdk`) with axum building
blocks per profile and the conformance tool `fsip-conformance-server` (D3). The ready-to-run program
`fsip-serverd` (setup, TLS, HTTP/2, metrics, services) lives in `crates/fsip-serverd`; operations and
deployment are described in [server-operations.md](server-operations.md). If you do not want to write a Rust
server, you can use the same implementation through the C ABI ([c-api.md](c-api.md)).

## Server SDK (`fsip_server::sdk`)

A custom server swaps storage and integrations; the security logic stays that of the SDK.

| Interface | Trait | Included |
| --- | --- | --- |
| Files from `fsip publish` | `BlobStore` (`get(&BlobPath)`, optional `fetch` with streaming, range, `ETag`, redirect) | Directory (`StaticConfig`: range, `ETag`/304, precompressed `.br`/`.zst`), `MemoryBlobStore`, `S3BlobStore` (feature `s3`) |
| State: replay protection | `ReplayCache` | `MemoryReplayCache`, `SqliteStore`, `PostgresStore`, `RedisState` |
| State: rate limiting | `RateLimitStore` (token bucket per key) | `MemoryRateLimits`, `SqliteStore`, `PostgresStore`, `RedisState` |
| State: idempotency | `IdempotencyStore` | `MemoryStore`, `SqliteStore`, `PostgresStore`, `RedisState` (24 h, orphaned reservation released after 120 s) |
| Live notices across instances | `EventBridge` | `RedisEvents` (pub/sub) |
| Readiness | `store::Probe` (`Stores::ready`) | SQLite, Postgres, Redis |
| Authorization server | `JwksSource` (JWT) or `TokenIntrospector` (RFC 7662) | `StaticJwks`, `ChainedJwks`, `HttpJwks`, `HttpIntrospection` |
| Entitlements, keys, codes | `EntitlementStore`, `KeyStore`, `RedeemStore`, `OfferStore`, `OrderStore` | `MemoryStore`, `SqliteStore`, `PostgresStore` |
| Payments | `PaymentProvider` | `NoPayments`, `FakePayments` |
| Reports | `ReportStore` | `MemoryStore`, `SqliteStore` |
| mTLS | `ClientCertBinding` | `NoMtls`, `MtlsFromExtension` |

`Stores::sqlite(path)` puts **everything** into one file, including the replay cache and token buckets (tables
`replay`, `rate_buckets`), so that they survive restarts and several processes on one machine can share them.
`Stores::in_memory()` is the counterpart for tests. **Multiple instances:** `Stores::postgres(url, pool)` puts
everything into PostgreSQL (feature `postgres`; every commitment is atomic in the database, TLS via rustls),
`.with_redis(state)` replaces replay protection, rate limiting and idempotency with Redis (feature `redis`;
`SET NX`, Lua). Blocking clients run in `store::pool::BlockingPool` (own threads, 5 s timeout, error →
rejection). All implementations pass the same behaviour tests (`store::contract`). Sessions are held by the
authorization server; `{me}/session` is derived statelessly from the verified token, so multiple instances need
no sticky sessions.

**Proxies:** `Settings::trusted_proxies` (`proxy::TrustedProxies`, CIDR list): `X-Forwarded-For` is only
honoured from there and is read from the right (the first untrusted entry is the client).

**Type states:** `SdkBuilder::new().public_url(..).identity(server_id, entitlements_key).auth(AuthSetup::jwks(..))`;
`build()` only exists once all three required parts are set (otherwise the code does not compile; see the
`compile_fail` doctest in `sdk.rs`). Optional parts: `.stores()`, `.blob_store()`, `.static_dir()`,
`.payments()`, `.profiles()`, `.paths()`, `.limits()`, `.development_mode()`, `.configure(|b| …)`.
`build_checked().await` additionally checks the root files of a custom `BlobStore`.

**Abort at startup with a clear message (`BuildError`):** `public_url` without HTTPS (except development mode,
only `localhost`/`127.0.0.0/8`/`[::1]`), empty issuer or no audience (`aud`), server ID does not match
`root/1.json`, the `entitlements` key is not in the `entitlements` role of the newest root.

**Example:** [`examples/custom-server`](../examples/custom-server): own blob store (`FsBlobStore` over
`tokio::fs`), SQLite state, JWKS file; under 150 lines. The test `tests/smoke.rs` shows that path rules,
the HTML block, cache headers, `401` for `{me}`, the HTTPS requirement and the startup check work without any
custom code.

```rust
let server = SdkBuilder::new()
    .public_url("https://store.example")
    .identity(server_id, entitlements_key)
    .auth(AuthSetup::jwks(issuer, vec!["https://store.example".into()], jwks))
    .stores(Stores::sqlite(Path::new("/var/lib/fsip/state.db"))?)
    .blob_store(Arc::new(MyBucket::new()), "/fsip/chunks", false)
    .build_checked()
    .await?;
axum::serve(listener, server.router().into_make_service_with_connect_info::<SocketAddr>()).await?;
```

## Security guarantees of the libraries

**Enforced (cannot be turned off, there is no option for it):**

- Every `{me}` route sits behind the complete check (`MeRouter`): token authenticity (JWKS signature or
  introspection with `active: true`), then in both cases `iss`, `aud` (this server, RFC 8707), `exp`/`nbf`,
  `sub`; binding via DPoP (`typ`, embedded JWK without a private part, `htm`, `htu` from `public_url`, `iat`
  window at most 300 s/60 s, `ath`, `cnf.jkt`, `jti` replay, fail closed) or mTLS. Unbound tokens are rejected.
- HTTPS is required for `public_url`; development mode only applies to addresses of this machine and warns
  loudly (log and standard error).
- Rate limits exist for every area; `Limits::set` can tighten them and relax them to at most ten times the
  default, never to 0 or "off". Errors of the state store lead to rejection.
- Error responses are Problem Details with `fsip_code`; reasons for 401 are only logged.
- Entitlements heads, `items` and key files are always signed with the role key; keys only leave the server
  through `release_keys` (entitlement, validity, `release_at`).
- Static delivery: `BlobPath` does not allow `..`, empty, hidden or encoded segments; HTML, JS, CSS and SVG are
  never served, regardless of what a `BlobStore` contains.

**Not enforceable:** that a custom store returns the right entitlements, that a custom `PaymentProvider` reports
payments honestly, or that a custom `TokenIntrospector` trusts the real authorization server. The behaviour
from the outside is checked by `fsip-conformance` (below) against any server by URL.

## Structure

| Module | Contents |
| --- | --- |
| `jose` | Minimal JOSE over `ring`: `Jwk` (+ thumbprint RFC 7638), `CompactJws` (ES256, EdDSA, RS256, PS256; `none`/HMAC always rejected), `JwsSigner` (tests, test issuer, chunk grants) |
| `auth` | `TokenValidator` (signature against JWKS, `iss`, `aud` = this server, `exp`/`nbf`/`iat`, `typ`), `DpopVerifier` (RFC 9449: `typ`, embedded public JWK, `htm`, `htu` including normalisation, `iat` window 120 s/+10 s, `ath`, `cnf.jkt`, `jti` replay cache), `ClientCertBinding` (mTLS trait, `NoMtls`, `MtlsFromExtension`), `Authenticator`, `require_auth` middleware, `Authenticated` extractor |
| `me` | `MeRouter`: the only way to register `{me}` routes; `into_router()` puts the check over all routes including the fallback |
| `entitlements` | `GET {me}/entitlements` (head, DSSE, role `entitlements`, `aud`/`sub`/`cnf`/`revision`/`items_hash`/`rollout_seed`), `GET {me}/entitlements/items/{hash}`, `POST {me}/redeem` *(2027-01-J: batches with redemptions per code, redemption window, validity of the entitlement, withdrawal, passphrase as an Argon2id hash; codes only stored as SHA-256 with context `fsip redeem v1|`; rate limits per account, address and code, pause after 1,000 failed attempts on one code (429 with `Retry-After`); redeeming again by the same account → 200; error codes `code_exhausted`, `code_expired`, `passphrase_required`, `passphrase_invalid`, `holder_not_allowed`)* |
| `feedback` *(2027-01-J)* | `feedback@1` level 1: `GET {pub}/feedback/summary` (at most 50 items, `Cache-Control: public, max-age=60`, below three votes only the count), `GET`/`PUT`/`DELETE {me}/feedback/items/{item}/mine`, `POST {me}/feedback/erase`. Active once the published manifest declares `feedback.rating`. Ratings are stored under an HMAC of `sub` (server secret), never under `sub` itself; `who: owners` checks for a current or former entitlement. Tables `ratings` (SQLite) / `fsip_ratings` (Postgres); admin: `GET`/`POST {admin}/redeem-codes`, `POST {admin}/redeem-codes/{id}/revoke` |
| `keys` | `release_keys` (the only way to keys: entitlement `download`, validity, `release_at`), `GET {me}/keys/{item}` (DSSE, role `entitlements`), `POST {me}/chunk-grant` (EdDSA JWS `fsip-grant+jwt`, 10–60 min, without account data), `verify_chunk_grant` for CDNs |
| `commerce` | `GET {pub}/offers/{id}`, orders (`orders`), exact price calculation in minor units (`pricing`), minimal subscriptions (`subscriptions`), `PaymentProvider` trait with `NoPayments`/`FakePayments`, webhook (`webhook`), fake payment page (`fakepay`) |
| `events` | `EventHub` (broadcast + buffer for `Last-Event-ID`), `GET {pub}/events`, `GET {me}/events` (ends when the token expires), keep-alive `:ping` (default 15 s, at most 30 s) |
| `health`, `reports`, `session` | `GET {pub}/health` (`HealthProbe` trait), `POST/GET {pub}/reports`, `GET {me}/session` |
| `store` | Traits `EntitlementStore`, `KeyStore`, `OfferStore`, `OrderStore`, `RedeemStore`, `IdempotencyStore`, `ReportStore`; `MemoryStore`, `SqliteStore` (one file, WAL); `Sealed` for key material |
| `idempotency`, `ratelimit`, `version`, `error` | `Idempotency-Key`, token buckets per area/account/address, `FSIP-Version`, Problem Details |
| `statics` | Serving the `fsip publish` directory: `cache` (hashed files `immutable`, `timestamp.json` 10 s + `must-revalidate`, `fsip.json`/`root/*` 60 s, errors `no-store`), `etag` (strong `ETag`s, `If-None-Match` → 304), precompressed `.br`/`.zst`/`.gz`, range, no HTML/JS/CSS/SVG, no hidden files, optional `fsip_grant` requirement for `{chunks}` |
| `blob` | `BlobStore`, `BlobPath`, `range` (one range), `s3` (SigV4, proxy/redirect, `upload_dir`) |
| `proxy` | `TrustedProxies`/`Cidr`: client address from `X-Forwarded-For` only from listed proxies |
| `app`, `builder`, `context` | `FsipServer` (router per profile), `ServerBuilder` (secure defaults), `FsipContext`/`Settings`/`Secrets` |
| `daemon` | Configuration of `fsip-serverd`: `sections`, `state`, `blobs`, `ops`, `env` (`FSIP_…`), `secret` (files), `seed` |
| `conformance` | Server conformance tests (feature `conformance`) |

Features: `sqlite` (rusqlite, bundled), `jwks-http` (JWKS via discovery/URL over reqwest) and `conformance`
(reqwest + clap, binary `fsip-conformance-server`) are defaults; `postgres`, `redis` and `s3` can be added
(`fsip-serverd --features full`). `--no-default-features` builds the bare core.

## Secure by default (D2)

1. **`{me}` only after verification:** handlers only get the identity through `Authenticated`. It is provided
   exclusively by the `MeRouter` middleware (private marker `Verified` in the extensions). If a handler with
   `Authenticated` is accidentally mounted outside, it always responds with `401` (test `me::tests`).
2. **Binding is required:** `Authorization: DPoP` requires `cnf.jkt` in the token and a matching proof;
   `Bearer` only with `cnf.x5t#S256` and a matching certificate (`ClientCertBinding`). A DPoP token sent as
   bearer is a downgrade and is rejected. Unbound tokens are rejected (`api_key` is not implemented).
3. **`htu`** is built from `public_url` + original path (never from `Host`); query and fragment are dropped.
4. **Keys only through `release_keys`:** `StoredKey::key` is `Sealed`; only the crate can open it. Stores
   receive the bytes for storage through the deliberately named `expose_for_storage`.
5. **Webhooks** only with a verified HMAC signature (constant time, 300 s window) and idempotent (event IDs
   per order). Unlocking only happens through the webhook, never through the return redirect.
6. **Rate limits** (defaults, `Limits`): `{me}` 120/600 per minute, redeeming 5/5 per account **and** address,
   ordering 10/20, reports 5/10 per address, SSE 10/30, webhook 60/600. Response `429 rate_limited` with
   `Retry-After`.
7. **Logs** contain no tokens, keys or payment data; `Debug` output of secrets is redacted, reasons for 401
   are only logged, not returned.
8. **Body size** at dynamic endpoints is at most 64 KiB.

## Flows

**Entitlements:** the head is freshly signed on every request (`expires` = 1 day, `offline_until` = 14 days).
The list is deterministic (sorted by item); `items/{hash}` only returns the account's current list.
`revision` increases in the store on every real change (SQLite: within a transaction) and never decreases.
Changes send `entitlements.changed` with `revision` (A13).

**Order:** `POST {me}/orders` → summary from the offers (tax per line rounded commercially,
`validate_arithmetic`), `summary_digest` = SHA-256(JCS). Confirming checks ownership, expiry (`410`), the digest
against the stored **and** a freshly calculated summary (`409 price_changed`), required consents (`400`),
payment method and `return_to` (only `http://127.0.0.1:<port>` / `http://[::1]:<port>`). Free → fulfilled
immediately, otherwise `hosted_url` with `pending_payment`. Confirming again (with another key) returns the
current state. Withdrawal: `202` immediately with a receipt; open orders are cancelled, refunds are handled by
the operator.

**Fake payment:** `GET /fake-pay/{ref}` (page in the system browser, CSP `default-src 'none'`), `POST …/pay`
or `…/fail` creates a signed webhook, processes it through the same verification path and redirects to
`return_to`. Header: `FSIP-Fake-Signature: t=<unix>,v1=<hex HMAC-SHA256(secret, "<t>.<body>")>`,
body `{"id", "type": "payment.succeeded|payment.failed|payment.refunded", "payment_ref"}`.

## fsip-serverd

```
fsip-serverd setup                                      # wizard (see server-operations.md)
fsip-serverd run --config /etc/fsip/fsip-serverd.toml   # also: fsip-serverd --config …; FSIP_LOG=…
```

Operations, all sections (`[state]`, `[blobs]`, `[proxy]`, `[tls]`, `[ops]`, `[log]`, `[shutdown]`, `[otel]`),
environment variables and deployment modes: [server-operations.md](server-operations.md). Example:
`deploy/fsip-serverd.example.toml` (unknown keys are errors). Important:

- `public_url` MUST be `https://`; `development_mode = true` allows `http://` only for
  localhost/127.0.0.1/[::1] and warns loudly at startup (the demo scripts and the Docker example set it).
- `static_dir`: directory from `fsip publish`, mirrors the URL paths. Without `server_id`, the ID is computed
  from `{pub}/root/1.json`.
- `entitlements_key_file`: 32-byte seed (hex or Base64) of the `entitlements` role key from the root.
- `[auth]`: `issuer` (exact `iss`), `audiences` (default `public_url`), `discovery`, `jwks_url` (internal
  address in the container network), `jwks_file` (additional test issuer, **test instances only**, warns).
- `seed_file`: offers (`OfferRecord` = offer + `tax_rate` + `grants`), redemption codes, entitlements,
  content keys (Base64, optional `release_at`). Example: `deploy/seed.example.json`.
- `[payments] kind = "fake"` with `webhook_secret_file`; `[chunks] require_grant`; `[secrets]` for stable
  chunk grant and rollout secrets (otherwise random per start).

## Deployment (`deploy/`)

`docker-compose.yml` (Keycloak 26.4 + fsip-serverd), `Dockerfile` (multi-stage, runtime as UID 10001),
`keycloak/fsip-realm.json`, `gen-secrets.sh`, `seed.example.json`. Realm `fsip`: public client
`urn:fsip:client`, authorization code with PKCE S256 only, loopback redirects `http://127.0.0.1/callback` and
`http://[::1]/callback` (Keycloak ignores the port for loopback, RFC 8252 7.3), `dpop.bound.access.tokens`,
registration enabled (for `prompt=create`), passwordless passkeys/WebAuthn (resident key, UV required) as a
required action, access token 15 min, refresh token rotation, client scope `fsip` with an audience mapper
(`aud` = `http://localhost:8080`), group and `acr` mappers. The demo account `demo/demo` is for local
development only. The Docker setup has been checked for JSON/YAML syntax, `docker compose config` and
`sh -n`, but not yet run against a Docker daemon.

## Conformance tests (D3)

`fsip-conformance` (crate `crates/fsip-conformance`) checks **third-party** servers by URL: `public` without an
account (chain of trust down to chunks, HTTPS, `{me}` without a token, no HTML delivery, path rules, cache),
`server` additionally with a test issuer (the checks below), `--json` for machines; `client` is an open point.
See [c-api.md](c-api.md#security-guarantees-of-the-libraries). The older tool `fsip-conformance-server`
remains for the D3 checks on their own:

```
fsip-conformance-server gen-issuer --out ./conf          # issuer.seed + issuer.jwks.json
# server: [auth] jwks_file = ".../issuer.jwks.json", issuer = <same value as --issuer>
fsip-conformance-server run --base-url http://localhost:8080 --issuer http://localhost:8081/realms/fsip \
  --issuer-seed ./conf/issuer.seed --protected-item org.example.game \
  --paid-offer game-std --free-offer demo-free --webhook-path /webhooks/payment
```

| Check | Expected |
| --- | --- |
| Without a token (also an unknown `{me}` path) | `401 auth_required`, `application/problem+json` |
| Token with a foreign `aud` | `401` |
| Valid call, then the same DPoP proof; unbound bearer token; wrong `htu`; foreign DPoP key | `200`, then `401` each |
| `keys/{item}` and `chunk-grant` without entitlement | `403 forbidden` |
| Confirmation twice with the same `Idempotency-Key` | Identical response |
| Confirmation with a different `summary_digest` | `409 price_changed` |
| Webhook without/with a wrong signature | 4xx (not 404) |
| Head verifiable with `fsip-trust` (`verify_entitlements_head`, root chain from `root/1.json`), list matches `items_hash`, foreign device ≠ `cnf`, `revision` increases after a free order | Passed |
| `GET {pub}/events` | Comment line within `--sse-timeout` s (default 35) |

Run in `tests/conformance.rs` against the in-memory server and with SQLite; further flows in
`tests/flows.rs` (real price change, payment via the fake page up to a verifiable key file, `release_at`,
webhook retry/tampering, redemption including rate limits, HTML block, `fsip_grant`, reports, session).

## End of an entitlement (A8, change 2027-01-E)

- A refund (webhook `refunded`) and `entitlements::end(ctx, sub, item, reason)` set the entry to
  `state: "ended"` with `ended_reason` and `ended_at` (instead of deleting it), increase the `revision` and
  send `entitlements.changed`. Ended entries stay in the list for at least 90 days.
- `{me}/keys` and `chunk-grant` respond to ended entitlements with 403 `entitlement_revoked` (body with
  `ended_reason`, `ended_at`, `user_action` `renew`/`purchase`/`contact_support`). `run` is no longer issued
  anywhere (offers grant `download`).
- Range requests to `{chunks}` are answered by the static part via `tower-http` (`ServeDir`); `delivery` in the
  manifest is set by `fsip publish` from `[delivery]` in `fsip.toml`.
- Open: the end of a subscription term (`subscription_ended`) and the end of a course are not yet set
  automatically; 429 with `Retry-After` is so far only returned by the rate limiter (`ratelimit.rs`) for dynamic
  paths, a limit on concurrent requests per address on static paths is missing.

## Open points

1. ~~Keys from `fsip init`~~ and ~~layout of `fsip publish`~~: done. `entitlements_key_file` reads hex/Base64
   or a sealed `fsip-key-v1` file from `fsip keys export`, `content_keys_files` the `fsip-content-keys-v1`
   exports; passphrase from `FSIP_SERVERD_PASSPHRASE` (configurable with `passphrase_env`). The layout is
   aligned and covered by `crates/fsip-e2e/tests/layout.rs`.
2. ~~Multiple instances~~: done (Postgres, Redis, `RedisEvents`, `BlobStore::fetch` with range). Open:
   `Last-Event-ID` applies per instance; Redis without TLS (`rediss://`).
3. **mTLS** only as a trait; TLS is terminated by `fsip-serverd` itself (file or ACME) or by the proxy.
   `api_key`, `os_sso`, step-up (evaluating `acr_values` per route) and DPoP `nonce` are not implemented.
4. **Idempotency entries** expire in Postgres and Redis after 24 h; not yet in SQLite.
5. **Subscriptions** are minimal (cancellation only marks; no renewal/billing). Invoices (`invoice`) are missing.
6. **D3 "search for unencrypted chunks"** is not a check yet (needs a pass over catalog/manifests).
7. The Keycloak realm is checked statically, not against a running Keycloak. Passkey sign-in in the browser
   flow may need a flow adjustment depending on the Keycloak version.
8. **Specification ambiguities:** the list format of `GET {me}/orders`/`subscriptions` and the response of
   `withdraw` are not defined (implemented: `{"orders": […]}`, `{"subscriptions": […]}`, `202 {order_id, status,
   received_at}`); neither are the status and code for rejected webhooks (implemented: `401`).
