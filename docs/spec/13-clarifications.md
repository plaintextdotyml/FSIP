# 13. Clarifications from the Reference Implementation

**Status:** Normative, except where marked as a proposal.

While building the core, several places were found that two implementations could read differently. The following provisions are normative and take precedence over earlier sections where they make those sections more precise.

## 13.1 Protocol Clarifications

1. **Bucket in the snapshot tree:** The bucket index at level *i* is derived from the SHA-256 of the logical name (UTF-8), read as an unsigned number in mixed radix over the `fanout` values, starting with the most significant bits. With `fanout: [256]` this is exactly the first byte, as for manifest parts.
2. **Delta chain:** Instead of only `prev`, the signed root lists `deltas` with up to 32 entries `{from, to, hash}`, newest first. Only in this way are older deltas also bound by the signature.
3. **Encryption of chunks:** The additional authenticated data (AAD) is `fsip chunk v1|<item>|<key_id>`. Deriving the nonce from `plain_hash` makes the encryption deliberately deterministic, so that unchanged chunks stay identical across updates. Consequence: anyone who compares two chunks of the same item and key can see whether they are equal. This is accepted deliberately.
4. **Rollout:** `seq` enters the hash as a decimal number without separators.
5. **Trusted time:** Clock rollback is detected only against the highest local clock time ever seen, not against server time. A server clock that runs ahead does not count as a rollback.
6. **Expiry of the server manifest:** Like all `targets` files, the server manifest has no `expires` of its own. If one is present, the client ignores it.
7. **Snapshot version:** `timestamp.snapshot.version` MUST equal the `version` of the referenced root.
8. **Manifest binding:** The client MUST always check `item`, `seq`, and `target` in the manifest head against the entry in the release list, not only in case of delegation.
9. **`origins` with port:** An entry without a port applies to port 443 only.
10. **Language selection:** The fallback chain ends with `default`, then `en`, then the first entry.
11. **Canonical forms:**
    - Layout sources have the form `{"kind": "query", "filter": …, "limit": …}`.
    - Age ratings always appear in the list `age_ratings`. The field `label.icon` is no longer written ([Section 10.5](10-legal-and-reports.md#105-rating-badge-image-and-display)).
    - The event `entitlements.changed` carries `revision`.

    Clients MAY read older forms; servers MUST write the canonical forms.
12. **Policy format:** The policy is a JSON file following the schema `policy` in the schema package, with safe defaults for everything that is missing. It belongs to the client ([Guide: Client](guide-client.md)), not to the protocol between client and server.

## 13.2 Policy Fields (Proposal of the Reference Implementation)

This section refines item 12 of [Section 13.1](#131-protocol-clarifications).

```json
{"entitlements": {"auto_remove": false},
 "updates": {"hide_outdated_start": false,
             "window": {"from": "22:00", "to": "06:00"},
             "max_kbps": null, "metered": "defer", "max_active_jobs": 1,
             "background_check_hours": 6, "background_servers": "installed"},
 "ui": {"server_rating_badges": true}}
```

| Field | Meaning |
| --- | --- |
| `entitlements.auto_remove` | Default `false`. Permits uninstallation without user action when `on_revoke: "remove"`, only for servers listed under `servers.managed`. The former field `entitlements.allowed_on_revoke` is removed. |
| `updates.hide_outdated_start` | Default `false`. Replaces `updates.allow_outdated_start`. Hides "Start without update" but does not block anything. |
| `updates.window` | Applies to automatic jobs, in local time. Security updates ignore it. |
| `updates.max_kbps` | Bandwidth limit ([Guide: Client, C3a](guide-client.md#c3a-download-manager)). The value range is not further specified in this version. |
| `updates.metered` | `defer` (default) or `allow`. |
| `updates.max_active_jobs` | 1 to 3. |
| `updates.background_check_hours` | 1 to 168. |
| `updates.background_servers` | `installed` (default), `managed_only`, or `none`. |
| `ui.server_rating_badges` | Show rating badge images supplied by servers (default `true`). |

## 13.3 Policy for Store Design (`look@1`)

See [Section 15](15-store-design.md).

```json
{"ui": {"store_look": {"level": "full", "video": true, "custom_fonts": true,
                       "unverified": "static", "max_bytes": 25165824, "user_can_change": true}}}
```

| Field | Meaning |
| --- | --- |
| `level` | `full` (default), `static` (no motion, no video), `colors` (accent, scheme, and logo only), `off`. The stricter of policy and user setting applies. |
| `video`, `custom_fonts` | Default `true`. Allow videos or fonts from stores, respectively. |
| `unverified` | Level for stores whose server ID is not confirmed: `full`, `static` (default), `off`. |
| `max_bytes` | Upper limit for the files of a store's look (default 24 MiB). |
| `user_can_change` | Default `true`. Users may change the "Store designs" settings; otherwise the client only displays them. |

## 13.4 Clarifications on `look@1`

1. The shared checker `fsip-look` (version 1) is used by client, CLI, Studio, and server. The resolved look carries the checker version (`checker`).
2. **Custom fonts (asset `font`):** The reference client checks the WOFF2 header and the table directory, but does not rebuild the font, and therefore, for now, always uses the fallback font (`look.font.disabled`, [Section 15.5](15-store-design.md#155-client-obligations), item 7). Bundled from `fonts@1`: `inter`, `atkinson_mono`, `fraunces`, `space_grotesk`, `bebas_neue`, `nunito`, `pixelify`.
3. **Rendered effects from `fx@1`:** `snow`, `stars`, `grain`, `waves`, `light_rays`, `particles_soft`, `scanlines`, `grid_floor`, `vignette`, `aurora`. For all other effects, `fallback` applies.
4. **Contrast over effects:**
   - The checker calculates with the coverage of each effect instead of "arbitrary brightness"; `vignette` only darkens.
   - If the brightness range of the background is very wide (span above 0.35), the checker skips step 1 of the correction ladder.
   - Protection plates are invisible when the background is calm (span below 0.12, no video, no effect); otherwise they are 0.92 opaque.
5. **Videos:** Before the first visible frame, the UI checks videos for flashes (sampling, evaluated in the core). If anything is found, the poster frame remains.
6. **Raster images:** The core delivers raster images re-encoded as PNG or APNG (from PNG/APNG, WebP, and JPEG).
7. **Not yet implemented:** the triggers `press` and `pointer`; run-time guards based on frame rate ([Section 15.5](15-store-design.md#155-client-obligations), item 8, fixes the budgets; they are not adaptive). The layout extensions from [Section 6.5](06-catalog-and-layout.md#65-designed-pages) are implemented; `marquee` registers with the stage's motion controller like a video.
8. **Button styles:** In the reference client, button styles apply to the primary button (also in compact form on tiles, with the arrow "▾"), to the "…" menu and to quiet actions (`secondary`), and to links and category chips in layout building blocks (`link`). The surface and the nine-slice image lie behind the label; shapes with corners draw their shadow as a drop shadow of the shape.
