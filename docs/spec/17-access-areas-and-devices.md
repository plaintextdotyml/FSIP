# 17. Access Areas, the `members` Realm, and Per-Device Entitlements

**Status:** Normative for servers, tools, and clients that implement `realms@1`, `spaces@1`, or `device@1`.

## 17.1 Principle

Nothing about non-public content appears in public files: no name, no ID, no image, no number, neither in the catalog nor in search data, news, deltas, the snapshot, or the list of chunks. Tools MUST check this before publishing (leak check) and MUST abort if they find anything.

## 17.2 `realms@1`: The `members` Realm

The `members` realm holds content for signed-in accounts only.

1. It has its own flat snapshot (`realm: "members"`) under `{realms}/members/`, with its own catalog and item files.
2. The pointer `{realms}/members/pointer.json` (kind `realm-pointer`, role `timestamp`) is also listed in the timestamp under `realms.members`.
3. Retrieval uses a token or `{me}/realm-grant` (JWS `fsip-realm-grant+jwt`).
4. Under `{realms}`, the server responds with 401 without sign-in and with 404 without entitlement (never 403), with `Cache-Control: private`.
5. `catalog_access: "login"` in the manifest means that the public catalog is empty and everything lies in `members`.

See also [Section 6.2](06-catalog-and-layout.md#62-members-realm-realms1) and [Section 7.6](07-releases-and-delivery.md#76-retrieving-protected-files-realms1).

## 17.3 `spaces@1`: Access Areas

1. **Identifier:** The area ID is `s-` followed by 32 hex characters.
2. **Sealed files:** Every file of an access area lies sealed under `{pub}/sealed/<hex>`:
   - magic `FSP1`, AES-256-GCM, one key per epoch;
   - synthetic nonce from HMAC-SHA256 over the plaintext, with a key derived via HKDF-SHA256;
   - the AAD binds server ID, area, and epoch;
   - test vectors: `schemas/vectors/spaces-v1.json`.
3. **Pointer:** The pointer `{pub}/spaces/<id>/pointer.json` (kind `space-pointer`, role `timestamp`) names the sealed root, its plaintext hash, its version, and its epoch.
4. **Root:** The root is a flat snapshot with `space` and `sealed` (logical name → hash of the sealed file).

### 17.3.1 Access Levels

| Level | Access | Revocation | Assessment |
| --- | --- | --- | --- |
| `server` (recommended) | Code on the server ([Section 8.8](08-entitlements-and-commerce.md#88-redemption) `redeem`, `grants.spaces`). The server releases area keys only for an active entitlement (`{me}/space-keys/{id}`, `{device}/space-keys/{id}`; unknown and foreign areas both 404, ended 403). | Per person, with expiry and limit | Default |
| `static` | Link with secret `s1.` ([Section 4.4](04-discovery-and-trust.md#44-links-to-servers-and-items)). The link file `{pub}/links/<locator>.json` contains the epoch keys, encrypted with a key derived from the link secret (HKDF, salt = server ID) and optionally a passphrase (Argon2id, m ≥ 19 MiB, default 128 MiB, t = 4). | Only for everyone at once: withdraw the link and rotate the key (new epoch) | **Weaker:** no per-person revocation, no limit, and the passphrase can be guessed offline. Tools MUST display this and MUST require at least 16 characters and 60 bits for user-chosen passphrases. |

1. The locator (`locator`) is HKDF(link secret) and does not reveal the secret.
2. A withdrawn link becomes `{}`.
3. The client keeps unlocked areas encrypted on the device, independent of the account.

## 17.4 `device@1`: Per-Device Entitlements

1. Codes can be valid "only on this device" (`holders: ["device"]`).
2. The device identifies itself with its own key via DPoP proofs without a token (server nonce, time window 300 s). The holder is `device:<jkt>`.
3. Endpoints under `{device}`: `/`, `/redeem`, `/entitlements`, `/keys/{item}`, `/space-keys/{id}`.
4. **Transfer to an account:** `POST {me}/device-transfer` with an assertion signed by the device key (JWS `fsip-device-transfer+jwt`, bound to account, server, and time). Afterwards the device itself no longer holds anything.
5. Non-transferable codes (`transferable: false`) remain on the device.

## 17.5 Publishing through `admin@1`

1. Sealed chunks (`{pub}/sealed/<hex>`) and the tree `{realms}/members/…` can be uploaded like other content-addressed files ([Section 14.4](14-administration.md#144-uploading)).
2. Link files and pointers are submitted only with `publish` (`files`, `scoped_complete`):
   - If the server signs the timestamp, the tool sends only the payload of the pointers and the server signs them (role `owner` only; expiry at most 400 days).
   - Otherwise they must be signed with the timestamp key of the root.
3. A server with `renews_areas` subsequently renews the pointers itself ([Section 14.6](14-administration.md#146-online-roles-on-the-server)).
