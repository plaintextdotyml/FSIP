# FSIP core: API overview

Status: Draft 2027-01. All crates use `#![forbid(unsafe_code)]` (except `fsip-ffi`), errors are
`thiserror` enums, and library code never panics (Clippy: `unwrap_used`, `expect_used`, `panic` = deny).

## Dependencies

```
fsip-protocol  ←  fsip-trust  ←  fsip-delivery  ←  fsip-inspect  ←  fsip-ffi (C ABI)
      ↑                                ↑                               ↑
fsip-policy                     (feature http: reqwest + rustls)   fsip-server, fsip-auth, fsip-policy
```

## 1. `fsip-protocol`: data model

| Area | Types |
| --- | --- |
| Hashes/IDs | `Sha256Hash` (`sha256:<hex>`, `to_hex()` for paths, `matches(bytes)`), `KeyId` (plain hex), `ServerId`, `ItemId` (`env_prefix()`) |
| Time/text | `UtcTime` (RFC 3339), `LocalizedText` (`resolve(&["de-AT"])`, `string_key()`), `content::Strings` |
| Envelope | `Envelope`, `payload_type::*`, `PayloadKind` (`media_type()`, `role()`), `RoleName` |
| Files | `ServerManifest` (+`AuthConfig` including `registration`), `Root`, `Timestamp`, `Snapshot`/`SnapshotNode`/`SnapshotDelta`/`ChangesResponse`, `CatalogPart`, `Item` (+`AgeRating`, `item::select_age_rating`), `ReleaseList`/`Release` (`latest_for`, `releases::rollout_group`), `ReleaseManifest`/`ManifestPart`/`Chunk`/`KnownStep`, `EntitlementsHead`/`EntitlementsItems`/`KeysFile`, `Layout` (including `RepeatBlock::expand`), `SearchIndex`, `Problem`, `EventData`, `orders::*`, `SlotManifest`, `BundleIndex`, `Attestation`, `Session`, `Health` |
| Tolerance | All enums via `open_enum!` with `Unknown(String)`; blocks, components, steps and entries as `OpenTagged<K>` (`Known`/`Unknown(Value)`); unknown fields are ignored |
| Rules | `validate_structure()` on root, snapshot, delta, catalog, release list, manifest (env prefix, deny list, `url_handler`, buckets), offer; `OrderSummary::validate_arithmetic`, `OrderCreateResponse::verify_digest_from_raw` (JCS) |
| Version | `version::negotiate`, `check_compatibility`, `ClientCapabilities`, header constants `FSIP-Version`, `FSIP-Client`, `fsip_grant` |
| Limits | `limits::*` (16 MiB, 1 MiB per node, 32 deltas, 5 min clock tolerance, 90-day bundle) |

```rust
let m: ServerManifest = serde_json::from_slice(&payload)?;
match m.compatibility(&ClientCapabilities::core_only().with_profile("auth", 1)) {
    Compatibility::Compatible { spec_version } => { /* header FSIP-Version: spec_version */ }
    _ => { /* show "not supported" */ }
}
```

## 2. `fsip-trust`: chain of trust

| Function | Purpose |
| --- | --- |
| `pae`, `verify_envelope(env, payload_type, &KeySet)`, `sign_envelope`, `add_signature` | DSSE |
| `KeyPair` (generate, `public_entry`, `key_id`), `PublicKey` | Ed25519 (`verify_strict`) |
| `TrustedRoot::bootstrap(root1_file, &server_id)` / `update(next)` / `update_chain` / `from_stored` / `ensure_not_expired` / `check_origin` / `delegation_for` | Root chain (A4) |
| `verify_server_manifest`, `verify_timestamp`, `verify_snapshot`, `verify_target`, `verify_release_manifest(&ReleaseBinding)`, `verify_entitlements_head`, `verify_keys_file`, `verify_attestation` | Pure role checks |
| `ServerVerifier<C: Clock>` | Fixed order, state is only taken over on success, monotonic `seq`/version/revision, secure time |
| `ServerTrustState` (serde) | Persistent state (B2) |
| `TimeState`, `Clock`, `SystemClock`, `FixedClock`, `secure_time::offline_valid` | Secure time (A4) |
| `TofuStore` (trait), `MemoryTofuStore`, `tofu_check` | First contact |
| `sign::sign_json(kind, &value, &[&key])` → `SignedFile { envelope, payload, file }`, `server_id_of_root1` | Packaging tool/server |
| Feature `testkit`: `testkit::TestServer` | Fully signed test server for tests |

```rust
let root = TrustedRoot::bootstrap(&root1_bytes, &manifest_id)?;          // first contact
let mut v = ServerVerifier::new(root, stored_state, SystemClock);
v.update_root(&root2_bytes)?;                                            // while 200
let ts = v.verify_timestamp(&ts_bytes)?.timestamp;
let snap = v.verify_snapshot(&snap_bytes, &ts)?;
let list: ReleaseList = v.verify_target("releases/org.example.app", &bytes, PayloadKind::Releases, &file_ref)?;
let m = v.verify_release_manifest(&head_bytes, &binding, "stable")?;     // including delegation
save(v.state());
```

## 3. `fsip-delivery`: delivery

| Module | Purpose |
| --- | --- |
| `fetch` | `Fetcher` (async, `impl Future + Send`), `MemoryFetcher`, `ServerLocations` (URLs, mirrors, `fsip_grant`), `http::ReqwestFetcher` (feature `http`) |
| `tree` | `bucket_path`, `build_tree` (server), `lookup`, `collect_all`, `diff_trees`, `diff_files`, `apply_delta`, `apply_delta_chain` (≤ 32), `sync_via_deltas` (alias `sync_via_prev`), `verify_node`, `verify_delta` |
| `chunk` | `decode_chunk(chunk, bytes, keys, item)` (hash first, AES-GCM nonce = `plain_hash[0..12]`, AAD `fsip chunk v1\|<item>\|<key_id>`, zstd with a limit, `plain_hash`), `encode_chunk` (packaging tool, `EncryptWith { item, key_id, key }`) |
| `license` | `normalize_license_key`, `derive_license_kek`, `unwrap_license_keys`, `unwrap_license_keys_any` (several licences in one manifest), `wrap_content_key(_random)` |
| `keys` | `ContentKey` (zeroize), `ContentKeyring::extend_from_keys_file` |
| `paths` | `SafeRelPath::parse`/`parse_dir`, `check_symlink_target` |
| `parts` | `verify_part`, `load_parts`, `InstallPlan::from_parts` (all or nothing) |
| `assemble` | `ChunkSource` (mirror fallback, grant), `assemble_release`, `assemble_file` (resume), `repair_file` |
| `staging` | `Staging::{prepare, reuse_from_install, commit, rollback, finalize, discard, recover}` |
| `repair` | `check_file`, `verify_install` → `RepairReport` |

```rust
let loc = ServerLocations::new("https://store.example", &manifest.endpoints_or_default());
let parts = load_parts(&fetcher, &loc, &head).await?;
let plan = InstallPlan::from_parts(&head, &parts)?;
let src = ChunkSource::new(&fetcher, &loc, &keys, &head.item);
let staging = Staging::new(install_dir);
assemble_release(&src, &staging, &plan).await?;
staging.commit()?;               // after the first successful start: staging.finalize()
```

## 4. `fsip-policy`

`Policy::from_json`, `check_server(origin, id)` → `ServerDecision { zone, managed, expected_server_id }`
(a server ID from the policy is an independent source for `tofu_check`), `check_transport(url)`,
`check_reference(from_zone, url)` (zone rule), `check_resolved_ip` (after DNS), `check_auth_method`,
`usable_auth_methods`, `check_install_steps` (before the first step; unknown steps are always rejected),
`check_bundle_age`, `on_revoke_allowed`. Zones: `classify_host`, `classify_ip`.

## 5. `fsip-ffi` (C ABI) and `fsip-inspect`

`libfsip` is the C ABI over these crates (104 functions: client, publisher, server, embedded server),
header `crates/fsip-ffi/include/fsip.h`, built with `scripts/build-c.sh` (static, dynamic, pkg-config,
CMake). Rules, versioning, function overview and security guarantees: [c-api.md](c-api.md).

`fsip-inspect` is the inspector (root chain down to chunks through a `Fetcher`, `run` → `Report`),
shared by `fsip verify`, `fsip_inspect_run` and `fsip-conformance public`; `dir::DirFetcher` reads
published folders.

## 6. `fsip-keyfile`

Shared format of encrypted key files for `fsip` and `fsip-serverd`: `Sealed` (Argon2id →
AES-256-GCM, AAD = purpose), `KeyFile` (`fsip-key-v1`, role + key ID in the AAD, `open_seed`,
`expect_role`), `ContentKeyFile` (`fsip-content-keys-v1`, sealed or plaintext, bound to the item),
`read_seed` (hex, Base64 or `fsip-key-v1`). `KdfParams::TESTING` is for tests only.

## How the other components use the core

- **CLI / packaging**: `KeyPair`, `sign::sign_json` for all roles, `chunk::encode_chunk`,
  `manifest::file_bucket` (parts per bucket), `tree::build_tree` (snapshot nodes), `license::wrap_content_key_random`,
  `validate_structure()` before publishing, `testkit` as a template for `fsip init`.
- **axum server**: types from `fsip-protocol` as request/response (`Problem::new(FsipCode, …)` for errors;
  `SearchRequest` is `deny_unknown_fields` → 400 `invalid_request`), `decode_filter`, `summary_digest`,
  online signing of timestamp/snapshot/entitlements with `sign_json`.
- **Tauri client**: one `ServerVerifier` per server with a persisted `ServerTrustState` and its own `TofuStore`
  implementation, `Policy` before every server reference, `ReqwestFetcher` behind `Policy::check_transport`/
  `check_reference`, `fsip-delivery` for download, staging and repair. The UI only receives data, never keys.

## Deviations and ambiguities in the specification (found while implementing)

These notes record how the reference implementation resolved open points of earlier drafts. Items
marked as resolved are now covered by the specification ([docs/spec/13-clarifications.md](spec/13-clarifications.md)).

1. **Bucket assignment in the snapshot tree** was not defined ("via SHA-256 of the name"). Implemented: mixed radix
   from the first 16 hash bytes (top bits; `[256]` = first byte, as for manifest parts). The examples
   put `items/de.firma.tool` into bucket 0/0 arbitrarily.
2. **Delta chain up to 32**: ~~The root only binds one `prev` delta.~~ Resolved by A13: the root carries
   `deltas` (≤ 32, `{from, to, hash}`, newest first, without gaps); `prev` is only read (as one entry).
3. **Example server ID** `sha256:4e9ad5…` ≠ SHA-256 of the payload of `dsse-envelope.root.konstruiert.json`
   (`0596884…`). The licence test vector uses `4e9ad5…` (confirmed).
4. **Example root**: 4 of 6 public keys are not valid Ed25519 points; signatures are zeros.
5. **os/arch**: the specification names `freebsd`, `arm32`, `riscv64` and `x-…`; the schema does not have them (closed enum).
6. **Layout**: the schema does not know `repeat`; the source in the specification example is `{"kind":"query", filter, limit}`,
   in the schema `{"query": {…}}`. Both forms are read.
7. **Age rating**: specification `age_ratings` (A10, rich) vs. schema `age_rating` (`system`/`rating`). Both are read.
8. **Event `entitlements.changed`**: specification `revision`, schema/example `version`. Both fields exist.
9. **Chunk encryption**: since A13 the AAD is UTF-8 `fsip chunk v1|<item>|<key_id>` (previously empty). Deriving the nonce
   from `plain_hash` makes encryption deterministic and `plain_hash` public, so equal plaintexts are recognisable.
10. **Rollout group**: the encoding of `seq` in the hash was open (implemented: decimal string, no separator).
11. **Secure time**: "highest time ever seen" was ambiguous for clock rollback detection; implemented against the
    highest local clock time (otherwise a server clock running ahead would report "rolled back" forever).
12. **Server manifest** has `expires` in the schema but not in the specification. Resolved by A13 no. 6: ignored.
13. **Policy format** is not specified anywhere; `fsip-policy` makes a proposal (JSON, secure defaults).
14. **origins with a port**: the rule for the default port was not defined; implemented: an entry without a port means 443 only.
15. **Snapshot version vs. timestamp**: since A13 `timestamp.snapshot.version` MUST equal `snapshot.version`;
    `verify_snapshot` checks this (`TrustError::Binding`).
16. **Manifest binding** of `item`/`seq`/`target` is always checked, not only for delegations (stricter than the specification).
17. **`LocalizedText` "default"**: the fallback chain ends with `default`, then `en`, then the first entry (assumption).
18. **A5 `auth.registration`**: modelled as `AuthConfig::registration` + `PROMPT_CREATE`; not yet in the JSON schemas.
