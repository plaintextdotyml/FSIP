# 8. Entitlements and Commerce

This section defines entitlements, the end of an entitlement, content keys, selling without a backend, orders, country profiles in the order flow, subscriptions, and redemption.

## 8.1 Entitlements

`GET {me}/entitlements` returns a small head as a DSSE envelope, signed by the `entitlements` role. The actual list is stored separately and is loaded only when it has changed. Schemas: [`entitlements.schema.json`](../../schemas/entitlements.schema.json), [`entitlements-items.schema.json`](../../schemas/entitlements-items.schema.json).

```json
// Head, signed
{"aud": "sha256:<server-id>", "sub": "a8f3…",
 "cnf": {"jkt": "…"},
 "revision": 4711,
 "expires": "2026-12-12T10:00:00Z", "offline_until": "2026-12-25T10:00:00Z",
 "items_hash": "sha256:…", "rollout_seed": "…"}

// {me}/entitlements/items/{hash}, bound by hash only
{"items": [
   {"item": "com.example.tool", "state": "active", "grant": ["download"],
    "source": "org_role", "channels": ["stable", "beta"],
    "valid_until": null, "on_revoke": "remove"},
   {"item": "edu.example.matlab", "state": "active", "grant": ["download"],
    "source": "course", "valid_until": "2027-03-31T23:59:59Z",
    "seat": {"license_url": "flexlm://lic.example.org:27000"}},
   {"item": "com.example.game", "state": "ended", "grant": [],
    "source": "purchase", "ended_reason": "refunded",
    "ended_at": "2026-12-10T14:03:00Z", "on_revoke": "keep"}]}
```

### 8.1.1 Head Fields

1. **`aud`** is the server ID. **`cnf`** is the binding to the device's key (`jkt` with DPoP, `x5t#S256` with `mtls`). A conforming client MUST reject heads with an `aud` of another server, a different `sub`, or a different key. With `api_key`, `cnf` is omitted.
2. **`revision`** is an integer that the server increases with every change. The client MUST reject heads with a lower `revision` than the stored one. Revoked entitlements therefore cannot be restored with an old list.
3. **`expires`:** After this time, the client obtains a new head.
4. **`offline_until`:** Until this time, the client MAY use the last verified list and locally stored content keys without a new request in order to install, update, or repair. After this time, the client MUST NOT use stored content keys until it has verified a new head. `offline_until` is measured against trusted time ([Section 4.7](04-discovery-and-trust.md#47-trusted-time)). It has no effect on launching or opening installed content. If the value is absent, `expires` applies.
5. **`rollout_seed`** is used for rollout assignment ([Section 7.1](07-releases-and-delivery.md#71-release-list)).

### 8.1.2 Entry Fields

1. **`grant`:** `view`, `download`, `stream`. The value `run` no longer exists: a client MUST ignore it, and a server MUST NOT write it anymore. FSIP has no right to launch: whatever is installed, the operating system launches even without the client.
2. **`source`:** `free`, `purchase`, `subscription`, `org_role`, `course`, `trial`, `gift`, `redeem`, `family`.
3. **`state`:** `active` (default if the field is absent) or `ended`. An entry with `ended` has an empty `grant`.
4. **`ended_reason`** (MUST with `ended`): `subscription_ended`, `refunded`, `chargeback`, `role_removed`, `course_ended`, `trial_ended`, `expired`, `revoked`; further values start with `x-`. **`ended_at`** (MUST with `ended`): the point in time.
5. The server SHOULD keep ended entitlements for at least 90 days as an entry with `state: "ended"`. If a previously present entry is missing entirely, the client treats it as `ended` without a reason and with `on_revoke: "keep"`.
6. **`on_revoke`:** `keep` (default) or `remove`. The client MUST treat unknown values and the former value `lock` like `keep`. For the meaning, see [Section 8.2](#82-end-of-an-entitlement).
7. **`valid_until`:** The end of the entitlement, if known. The client SHOULD display the end from 14 days before.
8. **`seat`** refers to external license servers. License allocation itself is not part of FSIP.

## 8.2 End of an Entitlement

1. For the client, an entitlement has ended only when a head with a higher `revision` and a valid signature is present whose list names the item with `state: "ended"` or no longer names it at all. An expired head, an expired `offline_until`, an expired or ended sign-in, and an unreachable server do not end an entitlement.
2. If `valid_until` has passed according to trusted time, the client MUST refuse new downloads for the item and SHOULD display "Access expired". The client MAY perform the steps in items 4 and 5 only after a confirmation according to item 1.
3. When an entitlement has ended, the client MUST:
   - abort running and queued downloads of the item and delete their staging data;
   - delete the stored content keys of the item;
   - no longer load updates;
   - display the state together with the reason.
4. With `on_revoke: "keep"`, the item remains installed. The client MUST NOT prevent launching or opening it.
5. With `on_revoke: "remove"`, the client MUST notify the user once, clearly, and offer uninstallation in one step.
   - The client MAY uninstall without user action only if the device policy allows it AND the server is registered as managed by policy.
   - In that case, the client MUST wait until the item is not running, first back up the data from `save_paths`, and log the operation locally.
6. The server MUST refuse keys (`{me}/keys`), access grants, and streams for ended entitlements (403 `entitlement_revoked`). This is the only enforcement a provider can rely on. A provider that wants to limit the use of programs already delivered does so in the application itself, for example through `seat` or its own service.

## 8.3 Content Keys

1. `GET {me}/keys/{item}` returns the keys for encrypted chunks of this item as a DSSE envelope of the `entitlements` role, bound to `aud`, `sub`, and `cnf` as above: `{"item": "…", "keys": [{"key_id": "k3", "key": "…"}]}`. Schema: [`keys.schema.json`](../../schemas/keys.schema.json).
2. Only accounts with the grant `download` receive them. Keys for a `release_at` in the future are released only from that point in time.
3. The client MUST store keys in the OS keystore.

## 8.4 Selling Without a Backend

A static server without `entitlements` MAY still sell items:

- The product page lists `external_purchase_url`. The client opens it in the system browser. There the user buys, for example through a merchant of record, and receives a license key.
- The chunks are encrypted. The release manifest contains, under `license_wrapped_keys`, the content keys, each encrypted with a key derived from the license key (HKDF-SHA-256, format below).
- The client thus decrypts locally, without a server request. A shared license key therefore works everywhere. This is the deliberate price of doing without a backend.

**Derivation and format of `license_wrapped_keys`:**

1. Normalize the license key: remove spaces and hyphens, and convert the letters a–z to uppercase. The result in UTF-8 is the input keying material.
2. Derive the key: HKDF-SHA-256 (RFC 5869) with `salt` = the 32 raw bytes of the server ID, `info` = the UTF-8 encoding of `fsip license v1|<item>` (the item ID of the manifest), length 32 bytes.
3. Each content key is wrapped with AES-256-GCM under this key. The nonce consists of 12 random bytes, new for each entry. The additional authenticated data (AAD) is the `key_id` in UTF-8. `wrapped` contains the ciphertext and the 16-byte tag, 48 bytes in total.

```json
"license_wrapped_keys": [
  {"key_id": "e1", "nonce": "<Base64, 12 bytes>", "wrapped": "<Base64, 48 bytes>"}]
```

Base64 here is the standard alphabet with padding. If verification of the GCM tag fails, the license key is wrong. The client then reports only "License key invalid".

## 8.5 Orders

Schemas: [`offer.schema.json`](../../schemas/offer.schema.json), [`order-create-request.schema.json`](../../schemas/order-create-request.schema.json), [`order-create-response.schema.json`](../../schemas/order-create-response.schema.json), [`order-confirm-request.schema.json`](../../schemas/order-confirm-request.schema.json), [`order-confirm-response.schema.json`](../../schemas/order-confirm-response.schema.json), [`order.schema.json`](../../schemas/order.schema.json).

1. **Offer.** `GET {pub}/offers/{id}` returns: the price with `price_type` (`gross` or `net`), currency, tax note, seller (`seller` with name, address, role `merchant` or `reseller_of_record`), and legal texts as blocks.
   - Offers to consumers MUST state the price in the price type that the law of the destination country requires. An activated country profile with `tax.consumer_price: "gross"` requires `gross`. With `net_plus_tax_at_checkout` (United States, Canada), `net` is permitted, and `summary` MUST show the tax before confirmation.
   - An offer MAY additionally carry `markets_exclude`, `perpetual` (usable offline permanently, cannot be revoked), `price.previous_lowest`, and `price.personalised`.
   - An offer MAY carry `markets` (same form as in [Section 6.3.1](06-catalog-and-layout.md#631-markets)). If it is absent, the `markets` of the item apply.
2. **Creating an order.** `POST {me}/orders` with `Idempotency-Key` and the body `{"lines": [{"offer": "<id>", "quantity": 1}], "country": "DE"}`.
   - `lines` has at least one line; `quantity` is at least 1.
   - `country` (MAY) is the buyer's country for tax purposes. If it is absent, the server determines it itself.
   - If a country is known (from `country` or the billing address) and it is not listed in the offer's `markets`, the server MUST respond with `403 region_blocked`. Location based on the IP address is not intended for this purpose.
   - Response: `order_id`, `summary` (structure below), required consents (`consents`), payment options (`payment_options`), `confirm_label`, `expires_at`, `summary_digest`.
3. **Digest.** `summary_digest` is the SHA-256 of `summary`, canonicalized according to JCS (RFC 8785). The client MUST recompute it itself.
4. **Summary display.** The client MUST display the summary itself, with all required consents and a button whose text corresponds to `confirm_label`:

   | `confirm_label` | Button text (German example) | Meaning |
   | --- | --- | --- |
   | `order_with_obligation_to_pay` | "Zahlungspflichtig bestellen" | Order with obligation to pay |
   | `subscribe_with_obligation_to_pay` | "Kostenpflichtig abonnieren" | Subscribe with obligation to pay |
   | `get_free` | "Kostenlos erhalten" | Get for free |
   | `request_approval` | "Zur Freigabe senden" | Submit for approval |

5. **Confirming.** `POST {me}/orders/{id}/confirm` with `Idempotency-Key` and the body `{"payment_option": "<id>", "consents": ["<id>"], "summary_digest": "sha256:…", "return_to": "http://127.0.0.1:<port>/<path>"}`.
   - `payment_option` is an `id` from `payment_options`; with `invoice`, `cost_center` and `po_number` are added.
   - `return_to` is optional.
   - If the digest differs, the server MUST respond with `409 price_changed`. If a required consent is missing, the server responds with `400 invalid_request`.
6. **Action.** The response contains `action`: `hosted_url` (payment page; the client MUST derive the displayed host itself from the URL, never from a field of the response), `none` (free or invoice), or `pending_approval`.
7. **Payment page.** The client MUST open `hosted_url` in the system browser and display the host. The client MUST NOT use embedded windows for this. At the end, the payment page redirects back to a loopback address of the client if the client sent one in `return_to`. The return URL MUST NOT carry secrets.
8. **Fulfillment.** Only the server unlocks the purchase, after the payment service provider has confirmed the payment. The client learns about this through `GET {me}/orders/{id}` or the event `order.changed`, never from the redirect alone. Without live notifications, the client polls the status with increasing intervals, from 2 to 30 seconds.

**Structure of `summary`:**

```json
"summary": {
  "currency": "EUR", "price_type": "gross",
  "lines": [{"offer": "game-std", "item": "com.example.game", "name": {"en": "Standard Edition"},
             "quantity": 2, "unit_price": "19.99", "tax_rate": "19", "line_total": "39.98"}],
  "totals": {"net": "33.60", "tax": "6.38", "gross": "39.98"},
  "seller": {"name": "Example Indie Studio", "address": "2 Example Way, 54321 Example City, DE",
             "email": "shop@example.com", "role": "merchant"}}
```

- All amounts are decimal strings with a period as the decimal separator, without thousands separators, and with as many decimal places as the currency has (EUR: 2). `tax_rate` is the tax rate in percent, also as a decimal string.
- `unit_price` and `line_total` are given in the price type `price_type`; for consumers this is `gross`. `line_total` MUST equal `unit_price` × `quantity`, and `totals.gross` MUST equal `totals.net` + `totals.tax`.
- An order has exactly one currency and exactly one seller.

**States:** `created`, `pending_payment`, `processing`, `paid`, `fulfilled`, `failed`, `expired`, `canceled`, `refunded`, `disputed`, `pending_approval`.

**Payment options (`payment_options.type`):** `hosted_url`, `invoice` (with `cost_center`, `po_number`), `free`. Further types through extensions.

**Withdrawal:** `POST {me}/orders/{id}/withdraw` with `Idempotency-Key`. The server MUST acknowledge receipt immediately.

## 8.6 Country Profiles in the Order Flow

1. **Location data.** `POST {me}/orders` accepts, in addition to `country`, also `region` (ISO 3166-2, for example `US-CA`) and `postal_code`. The client sends only what the profile lists under `tax.client_collects`. If the country is listed in `markets_exclude` (offer or `legal`), is a high-risk country without unlocking, or a market rule prohibits the item, the server MUST respond with `403 region_blocked`.
2. **Consents.** `consents[].type`: `terms`, `privacy`, `digital_withdrawal_waiver`, `license_not_ownership`, `auto_renewal_terms`, `age_confirmation`, `parental_approval`; further values start with `x-`.
   - The client displays each required consent as a separate checkbox that is not pre-checked.
   - If an activated profile requires a consent that the server does not request (for example `digital_withdrawal_waiver` for immediate provision in the EU, or `license_not_ownership` in `US-CA`), the client blocks the purchase. The client never adds consents itself.
3. **Pre-contractual information.** The response MAY carry `pre_contract` (`[{"topic", "text"}]`); the client displays the blocks immediately above the button. With an activated profile, the button text comes from `purchase.confirm_labels` of the profile, in the language of the user interface or, if the profile does not provide it, in the official language of the country.
4. **Taxes.** `summary.totals.tax_lines` (`name`, `jurisdiction`, `rate`, `amount`; their sum = `tax`) and `summary.tax_country`. If `tax_country` differs from the country set in the client, the client indicates this. The client never calculates taxes itself.
5. **Withdrawal.** `GET {me}/orders/{id}` carries `withdrawal`: `{"right", "until", "lost", "lost_reason", "received_at"}`.
   - The response to `POST …/withdraw` MUST contain `received_at` and `receipt` (the text of the acknowledgment of receipt). The operator sends the same acknowledgment to the address on file.
   - With `right: true`, the client displays the withdrawal button (text from `withdrawal_function.label` of the profile) until `until`. It sends the withdrawal only after a second step with `confirm_label`, does not ask for a reason, and stores the acknowledgment locally in an exportable form.

## 8.7 Subscriptions

Schemas: [`subscriptions.schema.json`](../../schemas/subscriptions.schema.json), [`subscription-cancel-request.schema.json`](../../schemas/subscription-cancel-request.schema.json), [`subscription-cancel-response.schema.json`](../../schemas/subscription-cancel-response.schema.json).

1. Offers with `subscription` MUST carry `period` and SHOULD list `renewal` (`auto`, `manual`), `min_term`, `cancel_notice`, `trial`, and `cancel` (`{"method": "in_client" | "url", "url"}`).
2. `GET {me}/subscriptions` returns `id`, `offer`, `name`, `status` (`active`, `canceled`, `ended`, `past_due`), `current_period_end`, `next_charge`, `cancel`, `canceled_at`, `effective_at`.
3. `POST {me}/subscriptions/{id}/cancel` with `Idempotency-Key` and `{"effective": "period_end"}` or `"immediate"` (extraordinary termination, only with `reason`).
   - The response MUST contain `received_at`, `effective_at`, and `confirmation`.
   - A server that sells subscriptions MUST offer this endpoint or set `cancel.method: "url"` with a URL reachable without sign-in.
4. In the subscription overview, the client displays a cancellation button with the texts of the profile (DE: "Verträge hier kündigen" → "jetzt kündigen"), with only a confirmation page in between and no offers to stay. The client stores the acknowledgment of receipt as with a withdrawal.

## 8.8 Redemption

`POST {me}/redeem` with `Idempotency-Key` and `{"code": "…", "passphrase": "…"}` (`passphrase` only if required). Schema: [`redeem-request.schema.json`](../../schemas/redeem-request.schema.json).

1. The server normalizes the code like license keys (remove spaces and hyphens, convert to uppercase).
2. The response is the new entitlements head as a DSSE envelope, in the same format as for `GET {me}/entitlements`. The client loads the list via `items_hash` as described there.
3. If the same account redeems the same code again, the server responds with 200 and the current head.
4. Errors:

   | Status | `fsip_code` | Meaning |
   | --- | --- | --- |
   | 404 | `not_found` | Unknown code |
   | 409 | `already_owned` | The account already owns everything the code grants; the code is not consumed |
   | 410 | `code_exhausted` | All redemptions used up |
   | 410 | `code_expired` | Expired, not yet valid, or withdrawn |
   | 403 | `holder_not_allowed` | The code does not apply to this kind of holder |
   | 403 | `passphrase_required` | The code requires a passphrase |
   | 403 | `passphrase_invalid` | Wrong passphrase |
   | 429 | `rate_limited` | Too many attempts; with `Retry-After` |

**Server requirements:**

1. The server MUST generate codes with at least 64 bits of randomness, store them only as hashes, and store passphrases only as Argon2id hashes.
2. The server MUST limit attempts: per account, per address, and per code.
3. After too many failed attempts on one code, the server SHOULD pause this code for everyone and notify the operator.
4. The server MUST NOT disclose how many attempts remain.
5. Entitlements from codes carry `source: "redeem"` and, if the batch specifies it, `valid_until`.
6. A code can be passed through an FSIP link ([Section 4.4](04-discovery-and-trust.md#44-links-to-servers-and-items), `unlock` with `#c1.<code>`); the client then only pre-fills the input field.

## 8.9 Payment Handling

The client and the specification publisher never accept money. The client MUST NOT process payment data.
