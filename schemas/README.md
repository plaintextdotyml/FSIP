# FSIP schemas: Draft 2027-01

JSON Schemas (Draft 2020-12) for the [FSIP specification](../docs/spec/README.md), Draft 2027-01
(Federated Store Interface Protocol, part A). Every schema has the `$id` `urn:fsip:schema:2027-01:<name>`.
Shared types live in `common.schema.json` and are referenced via `$ref` with the full URN.

The schemas are licensed under the Apache License 2.0, like the code (see [`LICENSE`](../LICENSE)); this README
is licensed under CC BY 4.0.

## Schemas

| File | Contents | Spec |
| --- | --- | --- |
| `common` | Hash, server ID, key ID (plain hex), RFC 3339 time (UTC), BCP 47, localised text, description blocks, price, decimal amount, seller, chunk, platform, relative path, snapshot entry, filter, sorting, base64url | A1, A6, A7, A8, A10 |
| `dsse-envelope` | Signature envelope for all signed files, `payloadType` list including `application/vnd.in-toto+json` | A1, A11 |
| `server-manifest` | `/.well-known/fsip.json` (field `fsip`, `auth.*`, `cloud_saves`) | A4, A5, A11 |
| `legal` | `legal` block in the server manifest (SHOULD fields only) | A10 |
| `root` | `{pub}/root/{n}.json`: `keys` with `alg`/`public` (Base64), `roles`, `delegations`, `origins` | A4 |
| `timestamp` | `{pub}/timestamp.json` | A4 |
| `snapshot`, `snapshot-node`, `snapshot-delta` | Snapshot tree | A4, A6 |
| `catalog` | `{pub}/catalog/{hash}.json`: head `catalog/0` (`part: 0`, `mode`, `parts`, `categories`, `facets`, `sorts`) and parts from `catalog/1` | A6 |
| `item` | Product page `{pub}/items/{hash}.json` | A6, A8, A10, A11 |
| `releases` | `{pub}/releases/{hash}.json` | A7 |
| `release-manifest` | Signed head with `parts`, `launch`, `install_steps` (fixed fields per step, block list, `runtime.ref`), `license_wrapped_keys` (`key_id`, `nonce`, `wrapped`) | A7, A8 |
| `manifest-part` | Unsigned part with `files` | A7 |
| `layout`, `strings`, `search-index` | Start page, translations, search data | A6 |
| `session` | `GET {me}/session` | A5 |
| `entitlements`, `entitlements-items` | Signed head and list; the head is also the response of `POST {me}/redeem` | A8 |
| `keys` | `GET {me}/keys/{item}` | A8 |
| `chunk-grant-request` / `-response` | `POST {me}/chunk-grant`; response `{grant, expires_at}`, appended as `?fsip_grant=` | A7 |
| `offer` | `GET {pub}/offers/{id}` | A8, A10 |
| `order-create-request` / `-response` | `POST {me}/orders` (`lines`, `country`; `summary` with `lines`, `totals`, `seller`) | A8 |
| `order-confirm-request` / `-response` | `POST {me}/orders/{id}/confirm` | A8 |
| `order` | `GET {me}/orders/{id}` | A8 |
| `redeem-request` | `POST {me}/redeem` | A8 |
| `feeds` | `GET {me}/feeds/{id}` | A3 |
| `search-request` / `search-response` | `GET {pub}/search` (query parameters; `filter` as base64url JSON, `limit` 1–100) | A6 |
| `changes-response` | `GET {pub}/changes?since=` | A6 |
| `event` | `data` line of server-sent events | A9 |
| `problem` | Errors per RFC 9457 with `fsip_code` (including `invalid_request`, `save_conflict`, `precondition_required`) | A9, A11 |
| `health` | `GET {pub}/health` (`status`, `services`, `checked_at`) | A9 |
| `report-request` / `-response` | `POST {pub}/reports`, `GET {pub}/reports/{id}` | A10 |
| `attestation` | in-toto Statement v1 with an FSIP predicate | A11, B1 |
| `cloud-saves`, `cloud-saves-list` | Module `cloud_saves@1`: slot manifest and slot list | A11 |
| `fsipbundle-index` | `index.json` of a `.fsipbundle` | A7 |
| `markets` | `markets` block in the server manifest: market rules per country (`allow.price`, `allow.kinds`, `allow.editions`, `sell`, `include_items`, `exclude_items`) and unlocked high-risk countries (`unlocked`) *(change 2027-01-I)* | A6, A8 |
| `subscriptions`, `subscription-cancel-request` / `-response` | `GET {me}/subscriptions`, `POST {me}/subscriptions/{id}/cancel` with acknowledgement (`received_at`, `effective_at`, `confirmation`) *(2027-01-I)* | A8 |
| `withdraw-response` | Acknowledgement of a withdrawal (`received_at`, `receipt`) *(2027-01-I)* | A8 |
| `country-profile` | Country profile `country@1` (outline). The profiles themselves are stored signed in `apps/client/core/profiles/` (index `index.dsse.json`); **not legal advice** *(2027-01-I)* | B4 |

Signed files are validated in two stages: first the envelope against `dsse-envelope`, then the Base64-decoded
`payload` against the content schema. The mapping `payloadType` → schema is in `dsse-envelope.schema.json`
under `$defs/payloadSchemas`:

| `payloadType` | Schema | Role |
| --- | --- | --- |
| `application/vnd.fsip.server+json` | `server-manifest` | `targets` |
| `application/vnd.fsip.root+json` | `root` | `root` |
| `application/vnd.fsip.timestamp+json` | `timestamp` | `timestamp` |
| `application/vnd.fsip.snapshot+json` | `snapshot` (root node only) | `snapshot` |
| `application/vnd.fsip.{catalog,item,releases,layout,strings,search-index}+json` | Same name | `targets` |
| `application/vnd.fsip.manifest+json` | `release-manifest` (head only) | `targets` (+ publisher) |
| `application/vnd.fsip.entitlements+json` | `entitlements` (head only) | `entitlements` |
| `application/vnd.fsip.keys+json` | `keys` | `entitlements` |
| `application/vnd.in-toto+json` | `attestation` | Attesting party |

Not signed and only bound by their hash: `snapshot-node`, `snapshot-delta`, `manifest-part`,
`entitlements-items`. Also not signed: `changes-response` (MUST be checked against the next signed root node),
`cloud-saves` (conflicts via `If-Match`).

## Rules

- Required fields follow the MUST statements of the specification. SHOULD statements (e.g. `legal`, A10) are not
  schema requirements.
- `additionalProperties` is allowed (A1: ignore unknown fields). Vendor fields `x-<vendor>-…` are documented via
  `patternProperties` (A11). Exception: `search-request` is closed, because unknown query parameters are rejected
  with `400 invalid_request`.
- Deliberate prohibitions, so that files in an old format stand out: `targets` files carry no `expires` (A6); the
  manifest head carries no `files`, parts carry no `seq` and no signature (A7); the entitlements head carries no
  `items` (A8); catalog parts from `catalog/1` carry no head fields (A6); `service` has no `account` field (A7).
- Enumerations follow the specification. Where the specification provides for extensions, `x-` values are allowed
  in addition. `os`, `arch`, `encoding` and `payloadType` are closed.
- Amounts are decimal strings with a dot (A8). The filter is in the query string as base64url without padding;
  decoded, `common#/$defs/filter` applies (A6).
- Fields that the specification only describes but does not name are marked as an "assumption" in their
  `description` (e.g. the offline bundle index, the envelope of `strings`).
- Rules that JSON Schema cannot express are checked by the test suites (see below).

## Examples and test vectors

`examples/<schema>.spec.json` (also `<schema>.<variant>.spec.json`) are taken from the specification; placeholders
such as `sha256:…` are replaced by valid values. `examples/<schema>.<variant>.konstruiert.json` ("constructed")
have no counterpart in the specification. The file names are kept stable because tests refer to them.

The examples are hash-bound to each other like real files: `snapshot.spec` → `snapshot-node.zwischen.spec`
(intermediate node) → `snapshot-node.blatt.spec` (leaf), `snapshot.spec` → `snapshot-delta.spec`,
`releases.spec` → `release-manifest.spec` → `manifest-part.spec`/`manifest-part.symlink.spec`,
`entitlements.spec` → `entitlements-items.spec`.

`release-manifest.lizenz.konstruiert` contains a real test vector for `license_wrapped_keys` (A8): licence key
`abcd-efgh ijkl-mnop` (normalised `ABCDEFGHIJKLMNOP`), server ID = SHA-256 of `root/1.json` of the examples, item
`de.indie.game`, `key_id` `e1`, content key = bytes 0x00…0x1f. The nonce is only fixed in the test vector
(0x00…0x0b); in real manifests it is random.

`vectors/` contains test vectors computed independently of the Rust code, e.g. `spaces-v1.json` for `spaces@1`
(generated by `scripts/spaces-vectors.py` with the Python `cryptography` library).

## Validating

The Rust test suites validate the examples and vectors: `cargo test -p fsip-protocol --test examples` (examples
against the data model and the structural rules), `-p fsip-trust` and `-p fsip-delivery` (signatures, hash
bindings, the licence test vector), `-p fsip-profiles` (country profiles against `country-profile.schema.json`
with a full JSON Schema validator). The rules checked beyond JSON Schema include:

- DSSE: `payloadType` → content schema, decode and check the payload
- Root: key ID = SHA-256 of the 32 bytes from `public`; roles and delegations only name known keys; an item is in
  at most one delegation
- Snapshot: number of `nodes` = `fanout[0]`; delta: `to` > `from`
- Release list: `seq` unique
- Manifest head: `launch.env` and `env_var` only with the item ID prefix (`org.example.app` →
  `ORG_EXAMPLE_APP_`), `url_handler.scheme` = item ID, every `launch` reference exists, a bucket appears at most
  once in `parts`; licence test vector (a wrong key and a foreign server ID fail at the GCM tag)
- Manifest part: all files in the same bucket (first byte of SHA-256(path))
- Search: decode `filter` from base64url and check it against the filter schema
- Order: `summary_digest` = SHA-256 over JCS(`summary`); `line_total` = `unit_price` × `quantity`; `gross` = `net`
  + `tax`; sum of the lines = total of the price type
- health: `status` = worst service
- cloud_saves: `size` = sum of the files, file = sum of its chunks

Validating a schema with Python:

```python
import glob, json
from jsonschema import Draft202012Validator, FormatChecker
from referencing import Registry, Resource
S = {p: json.load(open(p)) for p in glob.glob("*.schema.json")}
reg = Registry().with_resources((s["$id"], Resource.from_contents(s)) for s in S.values())
v = Draft202012Validator(S["timestamp.schema.json"], registry=reg, format_checker=FormatChecker())
v.validate(json.load(open("examples/timestamp.spec.json")))
```
