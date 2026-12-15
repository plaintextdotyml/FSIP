# libfsip: C API

`libfsip` is the C interface to FSIP: build your own clients, publishing tools and servers in C (or any
language with a C FFI: C++, Go, Python, C#, Swift, ...). Header `crates/fsip-ffi/include/fsip.h` (generated
with cbindgen), 104 functions with the prefix `fsip_`, ABI version 1.0.0.

## Design decision: a C ABI over Rust, not a second implementation

The C library is a **stable C ABI over the Rust crates** (like `rustls-ffi` over `rustls`), not a
reimplementation in C. Reasons:

1. **One reviewed security logic.** Root chain, rollback protection, DSSE thresholds, delegations,
   path rules, chunk AAD, DPoP and token binding exist exactly once. Every test, every fix and every
   specification change applies to Rust and C users at the same time; two implementations would drift
   apart, and differences in security checks are security bugs in themselves.
2. **Memory safety while parsing.** Everything that reads untrusted bytes (JSON, Base64, zstd, AES-GCM, JWS)
   runs in Rust without `unsafe`. The `unsafe` code is confined to the thin translation layer
   (`crates/fsip-ffi`) and justified case by case; panics are caught at every function.
3. **Same behaviour, same errors.** C error codes are derived from the typed Rust errors (`FsipStatus`);
   test vectors and attack tests run through both paths.
4. **Cost:** a larger library (dynamic ≈ 13 MiB; the static archive is larger, but the linker only keeps
   what is used) and a Rust compiler at build time. A C program needs nothing else at run time.

## Building and linking

```sh
scripts/build-c.sh                          # release, installs into target/fsip-c
scripts/build-c.sh --prefix /usr/local      # other destination
scripts/build-c.sh --check                  # then build and run the examples through pkg-config and CMake
.\scripts\build-c.ps1 -Prefix C:\fsip -Check   # Windows (MSVC)
```

| Artefact | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Header | `include/fsip.h` | `include/fsip.h` | `include\fsip.h` |
| Static | `lib/libfsip.a` | `lib/libfsip.a` | `lib\fsip.lib` |
| Dynamic | `lib/libfsip.so.1` (+ `libfsip.so`, SONAME `libfsip.so.1`) | `lib/libfsip.1.dylib` (`@rpath`) | `bin\fsip.dll` + `lib\fsip.dll.lib` |
| pkg-config | `lib/pkgconfig/fsip.pc` | same | same |
| CMake | `lib/cmake/fsip/fsipConfig.cmake` | same | same |

```sh
cc app.c $(pkg-config --cflags --libs fsip)                       # dynamic
cc app.c $(pkg-config --cflags fsip) /path/lib/libfsip.a $(pkg-config --libs --static fsip | sed 's/-lfsip//')
```

```cmake
find_package(fsip 1 CONFIG REQUIRED)                 # package version = ABI version
target_link_libraries(app PRIVATE fsip::fsip)        # dynamic if available (FSIP_USE_STATIC=ON: static)
target_link_libraries(app PRIVATE fsip::fsip_static) # always static
```

When linked statically, the library needs `-lpthread -ldl -lm` on Linux and the frameworks
`Security` and `CoreFoundation` on macOS (listed in `Libs.private` and in the CMake target).

## Common rules

**Status and errors.** Every function (except version queries and free functions) returns `FsipStatus`
(`FSIP_STATUS_OK` = 0). Each code has a stable `snake_case` name in the style of `fsip_code`
(A9): `fsip_status_name(st)`. The last error of the **thread** is available through `fsip_last_error()`
(message, UTF-8), `fsip_last_error_code()` (stable name) and `fsip_last_error_status()`; it stays valid until
the next FSIP call on the same thread and must not be freed. Messages are for humans and may change;
programs should evaluate the code or the name.

| Code | Name | Meaning |
| --- | --- | --- |
| 0 | `ok` | Success |
| 1, 19 | `invalid_argument` | Required pointer is NULL, or value/length invalid |
| 2 | `invalid_utf8` | String is not UTF-8 |
| 3 | `invalid_request` | Invalid JSON/Base64 or structural rule violated |
| 4 | `payload_type_mismatch` | Wrong `payloadType` |
| 5 | `signature_invalid` | Signature, threshold, role |
| 6 | `hash_mismatch` | Hash does not match |
| 7 | `server_id_mismatch` | Server ID does not match (also TOFU alarm) |
| 8 | `root_version` | Root version does not increase by exactly 1 |
| 9 | `expired` | Expired (secure time) |
| 10 | `rollback` | Version, `seq` or `revision` decreased |
| 11 | `origin_not_allowed` | Address not in `origins` |
| 12 | `binding_violated` | Binding (delegation, `aud`/`sub`/`cnf`, item, revoked release) |
| 13 | `decode_failed` | Decryption/decompression, wrong licence key |
| 14 | `too_large` | Size limit exceeded |
| 15 | `unsupported` | Encoding, entry type, file type |
| 16 | `key_error` | Key missing/wrong, passphrase |
| 17 | `version_unsupported` | No common protocol version |
| 18 | `path_invalid` | Path rule violated |
| 20 | `not_found` | Fetcher reports 404, name missing |
| 21 | `network` | Fetch error of the fetcher |
| 22 | `policy_denied` | Forbidden by admin policy |
| 23 | `auth_required` | Token or DPoP proof invalid |
| 24 | `replay` | DPoP proof reused |
| 25 | `invalid_handle` | Handle NULL, freed or of the wrong type |
| 26 | `io` | File system |
| 27 | `invalid_state` | Order violated (e.g. snapshot before timestamp) |
| 28 | `verification_failed` | Verification report contains errors |
| 100 | `internal` | Internal error (caught panic) |

**Strings and buffers.** Inputs are NUL-terminated UTF-8 or pointer + length (`NULL` only with length 0);
they are only read during the call. Keys always come with a length and must be exactly 32 bytes long.

**Ownership.** Everything the library returns belongs to the caller and is freed exactly once:
`FsipBuffer` with `fsip_buffer_free(&buf)`, `char *` with `fsip_string_free(&s)`, handles with
`fsip_<type>_free(&h)`. **Free functions set the pointer to NULL** (or the buffer to empty); freeing the same
variable twice is harmless, and NULL is allowed. Output pointers are set to NULL/empty at the start of every
call (old contents are not freed) and are empty on error. Exception: `fsip_response_get` and
`fsip_response_header` return pointers **into** the response, valid until `fsip_response_free`.

**Handles** are opaque types (`FsipVerifier *`, `FsipKeyPair *`, ...). Every access checks for NULL and a
type tag (`FSIP_STATUS_ERR_HANDLE` for the wrong type). Mutable handles are locked internally.

**Threads.** All functions are thread-safe; handles may be used from several threads, but must not be freed
while in use. Callbacks (`FsipFetchFn`) run synchronously on the thread of the triggering call;
`FsipReplayFn` may be called concurrently from several threads. There is **no global state** apart from the
thread-local last error (the embedded server owns its runtime inside its handle).

**Panics** are caught with `catch_unwind` at every exported function (`FSIP_STATUS_ERR_INTERNAL`);
nothing unwinds across the C boundary.

## ABI version and versioning rules

`FSIP_ABI_VERSION` (header) and `fsip_abi_version()` (loaded library) = `MAJOR*10000 + MINOR*100 + PATCH`,
currently `10000` (1.0.0). Programs check `fsip_abi_version() / 10000 == FSIP_ABI_VERSION_MAJOR` at startup.

| Change | Version |
| --- | --- |
| Bug fix without changes to signatures, layouts or meaning | PATCH |
| New function, new handle type, new `FsipStatus` code, new `FsipUrlKind` value, new optional JSON field in outputs | MINOR |
| Signature, struct layout (`FsipBuffer`), meaning or number of a code changed; function removed | MAJOR (SONAME `libfsip.so.2`) |

Programs MUST treat unknown status codes as errors and ignore unknown JSON fields. The library version
(`fsip_version()`) follows the crates and is independent of the ABI version; pkg-config and CMake use the
ABI version as the package version.

## Functions by area

**General (11):** `fsip_version`, `fsip_spec_version`, `fsip_abi_version`, `fsip_last_error`,
`fsip_last_error_code`, `fsip_last_error_status`, `fsip_status_name`, `fsip_buffer_free`, `fsip_string_free`,
`fsip_sha256`, `fsip_dsse_verify`.

**Client (57):**

| Area | Functions |
| --- | --- |
| Discovery | `fsip_server_manifest_inspect` (unverified, `"verified": false`), `fsip_locations_new/_url/_free` |
| Network via callback | `fsip_fetcher_new/_free`, `fsip_fetch_result_set` (callback `FsipFetchFn`; NOT_FOUND = 404) |
| Trust state | `fsip_verifier_new` (root 1 + server ID), `_restore`/`_export` (persist state: rollback protection across restarts), `_info`, `_update_root`, `_verify_server_manifest`, `_verify_timestamp`, `_verify_snapshot`, `_free` |
| Snapshot | `fsip_verifier_lookup`, `_collect`, `_sync` (delta chain or tree), `fsip_snapshot_diff`, `fsip_snapshot_bucket_path` |
| Content | `fsip_verifier_verify_target` (reference from the verified snapshot), `_verify_release_manifest` (binding from the verified release list) → `FsipRelease` |
| Release | `fsip_release_payload`, `_item`, `_part_count`, `_part`, `_install_plan` (parts against hash/bucket, all or nothing), `_license_unwrap`, `_free` |
| Chunks | `fsip_keyring_new/_add/_len/_free`, `fsip_chunk_decode` (hash → AES-GCM with AAD `fsip chunk v1|item|key_id` → zstd with a limit → `plain_hash`) |
| Entitlements | `fsip_verifier_verify_entitlements` (`aud`/`sub`/`cnf.jkt`/`revision`), `_verify_entitlement_items` (`items_hash`), `_verify_keys_file` (keys only go into the keyring) |
| Sign-in | `fsip_pkce_generate`, `fsip_pkce_challenge`, `fsip_dpop_key_generate/_import/_export/_public/_free`, `fsip_dpop_proof`, `fsip_token_response_parse` (`token_type: DPoP` only) |
| Policy | `fsip_policy_new/_free`, `_check_server`, `_check_transport`, `_check_install_steps`, `_check_release` |
| Full verification | `fsip_inspect_run` (like `fsip verify`: chain down to every chunk, JSON report) |
| Stateless | `fsip_root_bootstrap`, `fsip_root_update`, `fsip_server_manifest_verify` |

**Publisher (22):** `fsip_keypair_generate/_from_seed/_open/_seal/_public/_free` (sealed key files
`fsip-key-v1`, Argon2id; passphrase ≥ 12 characters), `fsip_sign` (DSSE; the payload is checked like the
client would first), `fsip_sign_add` (additional root signature), `fsip_root_build` (from roles and public
keys), `fsip_root_server_id`, `fsip_timestamp_build`, `fsip_snapshot_build` (+ `_payload`, `_node`, `_free`;
flat or tree, deltas), `fsip_snapshot_delta_build`, `fsip_chunk_encode` (identity, zstd, zstd+aes256gcm),
`fsip_release_build` (+ `_head`, `_part`, `_free`; distributed over buckets, checked like the client),
`fsip_license_wrap`.

**Server (14):** `fsip_entitlements_issue` (head + list, always device-bound), `fsip_dpop_verifier_new/_free`,
`fsip_dpop_verify` (built-in replay store or callback `FsipReplayFn`), `fsip_authenticator_new/_free`,
`fsip_authenticator_verify` (token against JWKS + binding `cnf.jkt`/DPoP, `htu` from `public_url`),
`fsip_problem_new`, embedded server: `fsip_server_new` (configuration like `fsip-serverd`, TOML),
`fsip_server_handle`, `fsip_response_get`, `fsip_response_header`, `fsip_response_free`, `fsip_server_free`.

## Flows

**Client (one server):**

```c
fsip_server_manifest_inspect(fsip_json, n, &info);            /* id, endpoints - not yet verified */
fsip_locations_new("https://store.example", fsip_json, n, &loc);
fsip_verifier_new(root1, n1, server_id, &v);                  /* server ID from an independent source */
while (/* root/{k}.json exists (not 404) */) fsip_verifier_update_root(v, rk, nk);
fsip_verifier_verify_server_manifest(v, fsip_json, n, "store.example", 0, &m);
fsip_verifier_verify_timestamp(v, ts, nts, &tsp);
fsip_verifier_verify_snapshot(v, snap, nsnap, &sp);           /* hash from the verified timestamp */
fsip_verifier_lookup(v, fetcher, loc, "releases/org.example.app", &ref);
fsip_verifier_verify_target(v, "releases/org.example.app", file, nf, &list);
fsip_verifier_verify_release_manifest(v, "org.example.app", seq, "linux", "x64", head, nh, &rel);
fsip_release_install_plan(rel, parts, lens, nparts, &plan);   /* files, chunks, links */
fsip_chunk_decode(ring, "org.example.app", chunk_json, stored, ns, &plain);
fsip_verifier_export(v, &root_payload, &state);               /* store in a protected place */
```

The caller does network I/O; only lookup, delta sync and full verification fetch on their own through a
callback fetcher. Example: [`examples/c/verify_store.c`](../examples/c/verify_store.c).

**Publisher:** generate keys → `fsip_root_build` + `fsip_sign("root", …)` with the root threshold →
sign the server manifest, product pages and release lists with `targets` → `fsip_chunk_encode` per chunk →
`fsip_release_build` → sign the head → `fsip_snapshot_build` → `fsip_timestamp_build`. Example:
[`examples/c/publish_minimal.c`](../examples/c/publish_minimal.c) (its output is checked by `verify_store`).

**Server:** `fsip_authenticator_verify` for every `{me}` request, `fsip_entitlements_issue` for
`{me}/entitlements`, `fsip_problem_new` for errors, or embed the whole server (`fsip_server_handle`), which
uses the same routers as `fsip-serverd`. Example:
[`examples/c/dpop_roundtrip.c`](../examples/c/dpop_roundtrip.c).

## Security guarantees of the libraries

**What the API enforces:**

- **No function returns unverified data as verified.** Everything a `FsipVerifier` returns has passed the
  verification chain. References that a check needs are only taken from its own verified data:
  `verify_target` takes the hash from the verified snapshot (`lookup`/`collect`/`sync` first),
  `verify_release_manifest` the binding from the verified release list (including the `revoked` list),
  `verify_snapshot` the hash from the verified timestamp, `verify_entitlement_items` the `items_hash` from the
  verified head. A `FsipRelease` can only be created by `verify_release_manifest`. The only unverified output,
  `fsip_server_manifest_inspect`, says so in its name and with `"verified": false`.
- **No switches to turn checks off.** There is no option to skip signatures, thresholds, hashes, expiry,
  rollback checks, origin checks, path rules or the AAD, and no way to set the verifier's clock. Keys go into
  the keyring but never come out.
- **Nothing invalid gets signed.** `fsip_sign`, `fsip_root_build`, `fsip_snapshot_build` and
  `fsip_release_build` check the structural rules like the client does (duplicate buckets, paths with `..`,
  sizes, channels, thresholds). Passphrases for key files need at least 12 characters, licence keys
  16 characters.
- **Server side:** complete DPoP verification (RFC 9449, windows of at most 300/60 s, replay fails closed),
  tokens are always checked for `iss`/`aud`/`exp` and binding; unbound tokens and DPoP tokens sent as bearer
  are rejected; `htu` comes from `public_url`, never from `Host`. Entitlements heads are always bound to
  `cnf.jkt`.
- **Transport:** `public_url` must be `https://`; `http://` is only allowed in explicit development mode and
  only for `localhost`/`127.0.0.0/8`/`[::1]`, with a loud warning (`fsip_authenticator_new` accepts `http`
  only for these addresses; `fsip_server_new` requires `development_mode = true` for it). The client policy
  only allows `http` if the admin policy explicitly permits it.

**What cannot be enforced:** that a server is honest (correct entitlements, real payments, no passing on of
keys), that a caller obtains the server ID from an independent source (otherwise TOFU), actually persists
the verified state, protects secrets (passphrases, exported DPoP keys, access tokens from
`fsip_token_response_parse`) or implements callbacks correctly (a replay callback that always returns 1
defeats replay protection, which is why the built-in store is the default). The behaviour of the other side
is checked by the **conformance tests**:

```sh
fsip-conformance public --url https://store.example [--server-id sha256:…] [--chunks] [--json]
fsip-conformance gen-issuer --out ./conf
fsip-conformance server --url https://store.example --issuer https://login.store.example \
  --issuer-seed ./conf/issuer.seed --protected-item org.example.game [--paid-offer …] [--free-offer …]
```

`public` needs only the address (chain of trust down to every chunk, HTTPS, `{me}` without a token → 401
Problem Details, no HTML/JS/SVG delivery, path rules, mutable files not `immutable`); `server` adds the D3
checks with a test issuer that the server trusts (binding, replay, `aud`, entitlements, idempotency, price
change, webhook, entitlements, SSE). **Client conformance is still open** (`fsip-conformance client` says
so): the plan is a test server that serves manipulated files (rollback, mix-and-match, wrong signature,
freeze, path attacks) and expects the client to reject them.

## Examples and tests

| File | Contents |
| --- | --- |
| `examples/c/publish_minimal.c` | Generate and seal keys, root (2 of 3), server manifest, encrypted/compressed chunk, release with parts, release list, product page, snapshot tree, timestamp |
| `examples/c/verify_store.c` | Verify a folder offline: root chain, origin, timestamp, snapshot, entries, persist state, full verification down to the chunk |
| `examples/c/dpop_roundtrip.c` | PKCE, DPoP keys, proofs, verification with the built-in and a custom replay store, token response, Problem Details |
| `examples/c/CMakeLists.txt` | Build through `find_package(fsip)` |
| `crates/fsip-ffi/tests/c/fsip_test.c` | Error paths from C: NULL, wrong lengths, UTF-8, double free, wrong handle type, order, signature |

`cargo test -p fsip-ffi` builds `libfsip.a`, compiles all four programs with `-std=c11 -Wall -Wextra -Werror`
and runs them; on Linux a second time with `-fsanitize=address,undefined` (leak detection on). Attacks
through the C programs are tested too (foreign server ID, foreign origin, swapped chunk, tampered timestamp
signature). `tests/api.rs` calls the ABI from Rust: full client flow, rollback via persisted state, delta
sync, mix-and-match, wrong role, root threshold, entitlements binding and `revision`, AAD, licence,
DPoP/token, embedded server, error paths and random inputs without panics. `FSIP_NO_SANITIZE=1` skips the
sanitizer run.

## Open points

- Client conformance tests (see above).
- The embedded server does not deliver event streams (SSE) through the C ABI; `{pub}/events` and
  `{me}/events` need another mechanism (e.g. a callback per event).
- Several processes share replay protection only through a custom `FsipReplayFn` or the SQLite database of
  the embedded server; a shared implementation (Redis or similar) is missing.
- `fsip_authenticator_*` only supports JWKS (JSON); introspection (RFC 7662) is only available in the Rust SDK so far.
- The Windows script `build-c.ps1` has not been run on Windows yet (only checked on Linux).
