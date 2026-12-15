# Part D. Building a Server

**Status:** Part D. Not part of the client–server protocol. The security obligations in [D2](#d2-security-obligations-of-every-server) and the additions in [D3](#d3-testing-and-operation) apply to every conforming server, regardless of how it is built.

The protocol does not prescribe how a server is built internally. Part D describes three approaches that the reference implementation provides ready-made, and the security obligations that every server MUST comply with regardless of the approach. The goal: an indie developer without server expertise should have a secure store within one hour.

## D1 Three Approaches

| Approach | For whom | What is needed | What is possible |
| --- | --- | --- | --- |
| Static with `fsip-pack` | Indie developers, free content, sales via license keys | Web hosting or CDN, one command-line tool | Catalog, releases, updates, changelogs, sales without a backend ([Section 8.4](08-entitlements-and-commerce.md#84-selling-without-a-backend)) |
| Ready-made reference server | Indie developers with accounts, universities, small companies | One machine with Docker | Everything: sign-in, entitlements, orders, live notifications |
| Server library | Companies and platforms with their own systems | Their own developers | Connect FSIP to existing account data and shops |

**The static approach step by step**

1. `fsip init` creates the server and generates all keys. The root key is stored encrypted and SHOULD then be moved to a USB stick or a paper backup.
2. `fsip add --item de.studio.game ./build` adds a build directory.
3. `fsip release --channel stable --changelog changelog.md` creates a new release: chunks, manifest, release list, snapshot, timestamp, all signed.
4. `fsip publish` uploads only the new files to the web hosting or CDN.
5. Players add the address in the client. For the next release, steps 2 to 4 suffice again; the client distributes the update by itself.

The timestamp must be renewed before it expires; `fsip renew` does this. Anyone who does not want to set up a recurring job chooses a long validity ([Section 4](04-discovery-and-trust.md)).

With the reference server and `admin@1` this is no longer necessary: the server holds its own `timestamp` key and renews by itself ([Section 14](14-administration.md)). An administration tool such as FSIP Studio uploads fully signed states via `{admin}` instead of copying files with rsync.

## D2 Security Obligations of Every Server

A conforming server MUST:

1. Fully verify every request to `{me}`: token valid, audience is this server, binding via DPoP or mTLS matches, DPoP proof not reused.
2. Release content keys, access grants, and personal data only after verifying the entitlement. When in doubt, refuse.
3. Deliver only encrypted chunks for protected content ([Section 7](07-releases-and-delivery.md)).
4. Keep the root key offline. Online keys (`timestamp`, `snapshot`, `entitlements`) SHOULD reside in a keystore or hardware security module. `targets` and publisher keys MUST NOT reside on the server if it offers `admin@1`; the server verifies uploaded states according to [Section 14](14-administration.md) instead of signing them.
5. Accept messages from the payment service provider only with a verified signature, and process orders idempotently.
6. Rate-limit requests, especially sign-in, redemption, ordering, and reports.
7. Use TLS 1.3, and store no tokens, keys, or payment data in log files.

**Secure by default:** The server library is designed so that a developer cannot forget the checks. An endpoint under `{me}` can only be registered with built-in token verification, and keys can be released only through a function that checks the entitlement. Anyone who bypasses this must switch it off explicitly.

## D3 Testing and Operation

- **Conformance tests for servers:** A test tool attacks one's own server: fetch keys without entitlement, use a token for a different server, replay a DPoP proof, confirm an order twice, search for unencrypted chunks. Only when everything is rejected is the server considered conforming.
- **Inspector:** Shows, for each server, what it offers, whether all signatures are correct, and when keys expire.
- **Operation:** The reference server and `fsip-pack` warn about expiring keys, support key rotation without downtime, and generate offline bundles on request.

**Additions for servers:**

1. Ended entitlements remain in the list for at least 90 days with `state: "ended"`, `ended_reason`, and `ended_at`; the `revision` increases. The server refuses keys, access grants, and streams for ended entitlements with 403 `entitlement_revoked`.
2. 429 and 503 carry `Retry-After`, also at static addresses; `delivery.max_parallel` describes what the server can handle.
3. The server MUST rate-limit: without sign-in per address, with sign-in per account. It SHOULD count 404 responses under `{realms}` and `{me}` per account and throttle when they accumulate.

**Conformance tests for `admin@1`** (if offered):

| Test | Expected result |
| --- | --- |
| Request without signature, with a wrong signature, with a replayed signature | 401 |
| `ts` older than 60 s | 401 |
| Role without permission | 403 |
| Path with `..` or outside the content-addressed directories | 400 |
| Wrong hash | 422 |
| Publication with a smaller version or a foreign signature | 409/422, and the public state remains unchanged |
| Pairing code used twice | 401 |
| `{admin}` in the server manifest | Must not appear |

**Conformance tests for `redeem` and `feedback`:**

| Test | Expected result |
| --- | --- |
| Unknown code | 404 |
| Second redemption by the same account | 200 with the same head |
| Exhausted code | 410 `code_exhausted` |
| Expired or revoked code | 410 `code_expired` |
| Wrong passphrase | 403, without stating remaining attempts |
| Flood of failed attempts | 429 with `Retry-After`, and the code is paused |
| Rating outside the scale | 400 |
| No entitlement with `who: owners` | 403 |
| Body over 1 KiB | 413 |
| Content type other than JSON | 415 |
| `summary` with more than 50 items | 400 |
| Summary with fewer than three votes | No `mean` |

**Further conformance tests:**

| Test | Expected result |
| --- | --- |
| Key after refund | 403 |
| Entitlement list | Contains `ended` entries with reason |
| Entitlement grants | No `run` grant ([Section 8.1](08-entitlements-and-commerce.md#81-entitlements)) |
| 429 response | Carries `Retry-After` |
| Range request | Correct (206) |
| `badge` | Only with `authority`/`iarc` |
| Names from areas | Not in the public tree |
| Responses under `{realms}` | `Cache-Control: private` |
