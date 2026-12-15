# Open Issues in This Version

**Status:** Informative.

This list records open questions, decisions, and ideas for draft 2027-01. Checked items are resolved; unchecked items are open. Legal questions listed here have not yet been reviewed by counsel; nothing in this list is legal advice.

## Decisions on Later Parts (decided 2026-12-14)

- [x] **Access areas (`spaces@1`):** Implemented in [Section 17](17-access-areas-and-devices.md), together with `realms@1` and `device@1`, including the "static" level. Studio and the documentation explicitly mark the static level as weaker: no per-person revocation, no limit, and the passphrase can be guessed offline.
- [x] **Feedback (`feedback@1`):** Ratings without text are available immediately (implemented as level 1 in [Section 16](16-feedback.md)). Review texts and comments are fully built (level 2 and `notices@1` in [Section 16](16-feedback.md)), are off by default in Studio, and can be switched on only after confirming a checklist of operator duties (DSA, UK Online Safety Act, moderation). Replies between users (`replies: "all"`) are specified, but shipped last and only after explicit activation in Studio; the first version supports only `replies: "publisher"`. Links in user texts are never clickable, and there are no avatars of other users.

## Specification and Tooling

- [ ] **JSON Schemas** for every file and every endpoint as an appendix, including root, snapshot, offers, orders, redemption, search, feeds, changes, reports, and `cloud_saves@1`. They will become the authoritative source from which documentation, SDKs, and tests are generated. See [`schemas/`](../../schemas/).
- [x] **Country profiles** ([Appendix B4](appendix-b4-country-profiles.md)) with the mandatory information for DE, EU, UK, and USA as a separate, signed, distributed file. Eleven profiles exist as drafts; still open is the review by counsel for each profile, only after which a profile receives `status: "reviewed"`.
- [ ] **Conformance tests and Inspector tool** for the specification.
- [x] **Later:** `notices@1` (account notices), per-device entitlements (`device@1`), access areas (`spaces@1`, secret `s1.` in links). Implemented.
- [ ] **Deviations of the reference implementation from the plan:**
  - The `sealed` mapping is at the top level of the area root (not in nodes); area snapshots are flat.
  - `{me}/realms` is reserved; the pointer is retrieved via `{me}/realm-pointer`.
  - Pointers have the same validity as the snapshot (`expiry.snapshot_days`); area roots use `expiry.area_days` (default 365).
  - The server renews the pointers with its online key (`fsip-serverd`, `admin.renew`); otherwise they are renewed on publication.
- [ ] **Areas:** `realms@1` (only `members`) is specified; group areas with an area head (`realms@2`, `{me}/realms`) are reserved.
- [ ] **Flatpak:** separate investigation of whether and how a client with an install helper can be shipped in a sandbox.

## Security Review

- [ ] **Independent cryptographic review** of the areas (synthetic nonce, Argon2 parameters, binding of link, epoch, and device).
- [ ] **Before shipping, verify:** the levels of ClassInd and GRAC against the official sources; the behavior of the keystore on Windows (local storage only, not with server-stored profiles) and on macOS (no synchronization).

## Legal Questions (to Be Reviewed by Counsel)

- [ ] Liability of the client publisher for distributed country profiles; applicability of § 312k BGB and California AB 1043 to a desktop client; wording of the withdrawal button in FR, ES, IT; classification of a store under the DSA and the Cyber Resilience Act; scope of the Russia sanctions for mass-market software (list in [`docs/country-profiles.md`](../country-profiles.md)).
- [ ] **Order button:** Is the button in the client the binding order if the payment page afterwards no longer allows changing amount and quantity?
- [ ] Classification of a store with ratings under the DSA (hosting or platform) and the UK Online Safety Act; system notifications for offers (`sale`) as advertising; wording of the hints per profile; the hints marked with `source_pending` (RU) need a verified official source.
- [ ] Checklist of operator duties (DSA Art. 16–17, 20, 24; UK Online Safety Act); partial withdrawal for bundles.
- [ ] Does a neutral text badge satisfy the labeling obligations of youth protection law for providers subject to them? Is naming the rating systems as text unobjectionable in all target markets? Does the right of withdrawal for digital content expire after express consent (country profile DE)?

## Resolved in This Version

DSSE signature envelope; hash notation; trust establishment at first contact; fixed update order; token issuance via the server's own authorization server; return via loopback; calculation of `summary_digest`; rollout assignment; the name FSIP with uniform identifiers; key ID as plain hex and payloadType of attestations ([Section 1](01-principles.md), [Section 11](11-extensions.md)); fields of the root file ([Section 4](04-discovery-and-trust.md)); catalog head `catalog/0` with `mode`, and filters as base64url JSON with `sort`, `cursor`, and `limit` ([Section 6](06-catalog-and-layout.md)); fields of the installation steps, denylist for file extensions, `runtime.ref` and `env` prefix ([Section 7](07-releases-and-delivery.md)); chunk access grant as query parameter `fsip_grant` ([Section 7](07-releases-and-delivery.md)); derivation and format of `license_wrapped_keys` ([Section 8](08-entitlements-and-commerce.md)); bodies for creating and confirming an order, with the structure of `summary` ([Section 8](08-entitlements-and-commerce.md)); response of `redeem` as entitlements head ([Section 8](08-entitlements-and-commerce.md)); response of `health` ([Section 9](09-live-errors-diagnostics.md)); module `cloud_saves@1` with conflict behavior ([Section 11](11-extensions.md)).

## Ideas for Later

- **Run-time license check in applications/SDK:** An optional, signed run-time ticket that an application can verify itself (for example via a small SDK), if a provider wants to restrict the use of programs that have already been delivered. Deliberately not part of this version: FSIP neither blocks the start nor does the client check at run time ("finders keepers").
