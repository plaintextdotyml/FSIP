# 11. Extensions

**Status:** Normative.

FSIP can be extended without breaking existing clients. There are four fixed extension points ([Section 11.1](#111-extension-points)), a set of separately versioned modules ([Section 11.2](#112-separately-versioned-modules)), and a rule that keeps core functions independent of extensions ([Section 11.3](#113-rule-for-extensions)).

## 11.1 Extension Points

### 11.1.1 Custom Fields

Anyone MAY set fields with the prefix `x-<vendor>-` (for example `x-example-costcenter`). Clients ignore such fields unless they know them.

### 11.1.2 New Profiles, Item Kinds, and Building Blocks

New profiles, item kinds, and building blocks are added only through this specification, after a public change proposal. Until then, experiments run under `x-` names.

### 11.1.3 Attestations (`attestations`)

This is the format for conformance seals and publisher confirmations. Who issues them is governed by [Appendix B1](appendix-b1-badges.md), not by the protocol.

An attestation is a DSSE envelope with the payloadType `application/vnd.in-toto+json` and an in-toto Statement (Statement v1) as its payload:

```json
{"_type": "https://in-toto.io/Statement/v1",
 "subject": [{"name": "de.indie.game@42",
              "digest": {"sha256": "<hash of the release manifest>"}}],
 "predicateType": "urn:fsip:attestation:content-scan",
 "predicate": {"server": "sha256:<server-id>",
               "issuer": "certification-body.example",
               "result": "pass", "method": "multi-engine-scan+sandbox",
               "criteria_url": "https://certification-body.example/criteria/v3",
               "issued_at": "2026-12-10T12:00:00Z",
               "expires": "2027-12-10T12:00:00Z",
               "revocation_url": "https://certification-body.example/revoked.json"}}
```

1. Types: `domain` (the server belongs to the domain), `publisher` (organization confirmed), `content-scan` (checked automatically), `manual-review` (reviewed by humans). Further types use `x-`.
2. An attestation for content MUST be bound to exactly one release manifest. A new release requires a new attestation.
3. Attestations appear in the product page (`attestations`) or, for the whole server, in the server manifest.
4. Which issuers a client trusts is determined solely by its own list ([Appendix B1](appendix-b1-badges.md)) or by the policy, never by the attestation itself. The client checks the signature, the expiry, and the revocation list.

### 11.1.4 External DRM for `media`

A server MAY describe a third-party copy-protection system. FSIP defines only the description, not the protection:

```json
"drm": {"system": "widevine", "license_url": "https://lic.example.org/wv",
        "stream": {"format": "dash", "url": "https://cdn.example.org/film.mpd"}}
```

A client that does not support the system displays "Cannot be played on this device". No client is REQUIRED to support DRM.

## 11.2 Separately Versioned Modules

| Module | Content | Status |
| --- | --- | --- |
| `cloud_saves@1` | Save games as slots made of a manifest and chunks, as for releases; conflicts via `If-Match` ([Section 11.4](#114-module-cloud_saves1)) | In this version |
| `achievements@1` | Achievements and statistics | Separate specification, later |
| `views@1` | Custom views built from building blocks with forms | Separate specification, later |

News is not a module: a server offers news as an item of kind `feed`. Ratings, reviews, and comments are the optional profile `feedback@1` ([Section 16](16-feedback.md)). Account management is deliberately not part of FSIP.

Also deliberately not part of FSIP: friend lists, online status, chat, and overlay (previously planned as `social@1`), as well as user uploads such as a workshop or user mods (previously `ugc@1`). Platforms can offer such services themselves, for example through account linking, links to their own services, or a companion app delivered as an ordinary FSIP item.


## 11.3 Rule for Extensions

1. Core functions (discovery, verification, sign-in, entitlements, purchase, download, installation, update, uninstallation) MUST NEVER depend on an `x-` profile or on any other vendor-specific extension.
2. A client that knows no extension MUST be able to use these functions completely.
3. Extensions MAY offer additional displays or services, but no mandatory steps.

**Accounts, entitlements, and payment outside FSIP (clarification).** How a server decides who may do what is up to the server (account management, shop, subscription system, directory service of a university or company). FSIP defines only the interface:

- sign-in through the server's authorization service ([Section 5](05-authentication.md));
- signed entitlements ([Section 8.1](08-entitlements-and-commerce.md#81-entitlements));
- payment through a link supplied by the server (`hosted_url`) or through an external shop with a license key.

Applications that want to talk to the provider themselves at run time (for example multiplayer sign-in or in-game purchases) MAY sign in directly with the same authorization service of the server; the client is not involved.

## 11.4 Module `cloud_saves@1`

A server with the profile `cloud_saves` stores save games and settings in slots, per account and per item. A slot is a small manifest with chunks, as for releases.

| Endpoint | Purpose |
| --- | --- |
| `GET {me}/saves/{item}` | List of slots: `{"slots": [{"slot", "etag", "updated", "device", "size"}]}` |
| `GET {me}/saves/{item}/{slot}` | Slot manifest, with an `ETag` header |
| `PUT {me}/saves/{item}/{slot}` | Store a slot manifest; MUST carry `If-Match`, or `If-None-Match: *` for a new slot |
| `DELETE {me}/saves/{item}/{slot}` | Delete a slot; MUST carry `If-Match` |
| `PUT {me}/saves/{item}/chunks/{hash}` | Upload a chunk; the server verifies the hash |
| `GET {me}/saves/{item}/chunks/{hash}` | Download a chunk |

```json
{"module": "cloud_saves@1", "item": "de.indie.game", "slot": "autosave",
 "updated": "2026-12-11T09:00:00Z", "device": "Example Laptop", "size": 1048576,
 "files": [{"base": "user_data", "path": "Indie/Game/save1.dat", "size": 1048576,
            "chunks": [{"hash": "sha256:…", "plain_hash": "sha256:…",
                        "size": 1048576, "encoding": "zstd"}]}]}
```

1. `slot` has 1 to 64 characters from `A–Z`, `a–z`, `0–9`, `.`, `_`, `-`. The `ETag` is opaque and strong ([RFC 9110](https://www.rfc-editor.org/rfc/rfc9110)).
2. `base` and `path` MUST lie within the item's `save_paths`; path rules are as in [Section 7.2.3](07-releases-and-delivery.md#723-limits-and-paths). The client never writes any other path when restoring.
3. `encoding` is `identity` or `zstd`. A chunk MUST NOT exceed 16 MiB; a slot MUST NOT exceed 256 MiB and 1,000 files. The server MAY state smaller limits in the server manifest under `cloud_saves.max_slot_size` and `cloud_saves.max_slots`.
4. The client first uploads missing chunks, then the manifest. The server rejects a manifest that references chunks it does not have with `400 invalid_request`.
5. The client synchronizes only while the application is not running: download before start, upload after exit.

**Conflicts.** If `If-Match` does not match, the server responds with `409 save_conflict`. The error additionally contains `current` (the slot manifest on the server, with its `etag`) and `rejected` (the manifest that was sent). If `If-Match` or `If-None-Match` is missing, the server responds with `428 precondition_required`.

```json
{"type": "urn:fsip:error:save-conflict", "title": "Save game changed", "status": 409,
 "fsip_code": "save_conflict", "retryable": false,
 "current": {"etag": "\"7f3a\"", "manifest": {…}},
 "rejected": {…}}
```

The client never overwrites silently. It shows both versions with time, device, and size, and asks the user to choose one of:

- use the server version;
- keep the local version (new `PUT` with `If-Match` = `current.etag`);
- keep both (the local version is stored as a new slot).
