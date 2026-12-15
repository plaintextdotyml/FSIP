# Changelog

**Status:** Informative.

This changelog lists the changes made in draft 2027-01, grouped by change identifier. Each line names the affected section and summarizes the change. The normative text in the linked sections takes precedence over these summaries.

This version contains the change identifiers 2027-01-E to 2027-01-K2. Inline change markers have been removed from the normative text; this changelog records them instead.

## 2027-01-E

- [Section 3.5](03-endpoints.md#35-public-and-protected-base-urls): `{pub}` is always public; new base URL `{realms}` for files visible only to signed-in accounts; new endpoints `POST {me}/realm-grant` and `GET {me}/realm-pointer`.
- [Section 4.1](04-discovery-and-trust.md#41-server-manifest): New server manifest fields `delivery` (`max_parallel`, `range`), `catalog_access`, `endpoints.realms` and `realms.delivery`.
- [Section 4.5](04-discovery-and-trust.md#45-update-order): Update order extended by steps 6-8 for the members realm (realm snapshot, realm files, chunks).
- [Section 4.6](04-discovery-and-trust.md#46-timestamp): New timestamp fields `root_version`, `manifest_version`, `realms.members`, `advisory`, `poll.background_seconds`; realm pointer at `{me}/realm-pointer`.
- [Section 5.5](05-authentication.md#55-token-rules): Token rules 8-11: sign-in only after verified root chain, manifest and timestamp (prompt shows domain, ID status, issuer host); sessions per server, usable without an open store for installed content; user-involving sign-in only after a user action; tokens only to `{me}`, `{realms}` (mode `token`) and the authorization server.
- [Section 6.2](06-catalog-and-layout.md#62-members-realm-realms1): New: members realm (`realms@1`) with realm `members`, paths under `{realms}/members/`, teasers (`details: "login"`), client behavior for teasers and installed realm content.
- [Section 7.1](07-releases-and-delivery.md#71-release-list): Mandatory updates (`required`, `security`) no longer block launching; the client offers the update and MAY offer launching the old version after a warning.
- [Section 7.4](07-releases-and-delivery.md#74-installation-vocabulary): Note: FSIP does not protect installed applications; entitlements take effect at delivery.
- [Section 7.5](07-releases-and-delivery.md#75-mirrors-and-chunks): New: rules for mirrors (failover, wrong-hash handling, back-off), pre-loading keys, keeping verified chunks across restarts.
- [Section 7.6](07-releases-and-delivery.md#76-retrieving-protected-files-realms1): New: retrieving protected realm files (modes `token` and `grant`, `POST {me}/realm-grant`, caching rules).
- [Section 8.1](08-entitlements-and-commerce.md#81-entitlements): New entitlement list format: `run` grant removed (clients ignore it), `lock` removed from `on_revoke` (treated as `keep`); new fields `state`, `ended_reason`, `ended_at`; ended entitlements kept 90 days; `offline_until` has no effect on launching.
- [Section 8.2](08-entitlements-and-commerce.md#82-end-of-an-entitlement): New: end of an entitlement (when it counts as ended, client duties, `keep`/`remove`, server enforcement via 403 `entitlement_revoked`).
- [Section 9.1](09-live-errors-diagnostics.md#91-polling-and-live-notifications): New polling rules for background servers (no contact without installed content, at most hourly, `poll.background_seconds`, anonymous, entitlements head at most every 24 h, switchable per server).
- [Section 9.2](09-live-errors-diagnostics.md#92-load-and-retry): New: load and retry rules (`Retry-After`, halving parallelism, exponential back-off with jitter, maintenance windows, delayed automatic updates, 401 during downloads, permanent errors).
- [Section 9.3](09-live-errors-diagnostics.md#93-error-format): New error codes `entitlement_revoked` and `not_granted`; token check before any evaluation under `{realms}` and `{me}`.
- [Section 10.4](10-legal-and-reports.md#104-age-ratings): `label.icon` removed from age ratings; `label.badge` added.
- [Section 10.5](10-legal-and-reports.md#105-rating-badge-image-and-display): New: rating badge image (`label.badge`) and display rules for age ratings.
- [Section 13.1](13-clarifications.md#131-protocol-clarifications): Item 11: `label.icon` is no longer written.
- [Section 13.2](13-clarifications.md#132-policy-fields-proposal-of-the-reference-implementation): Policy fields `entitlements.auto_remove`, `updates.*` (replaces `allow_outdated_start`, removes `allowed_on_revoke`), `ui.server_rating_badges`.
- [Appendix B1.1](appendix-b1-badges.md#b11-who-may-certify): Lists of certification bodies, revocation lists, and country profiles are distributed by the client publisher; store servers must not vouch for them.
- [Appendix B2](appendix-b2-credential-storage.md): New version of credential storage: encrypted personal data with a per-server/account data key; one account at a time in the reference client; revised "Expired" state.
- [Appendix B4.3](appendix-b4-country-profiles.md#b43-profile-de): Age rating display on product page and tiles; no badge without rating.
- [Part C, C2](guide-client.md#c2-security-obligations): Item 9 (no self-update via stores) and items 11-18 (per-account data separation and encryption).
- [Part C, C3](guide-client.md#c3-life-cycle-of-an-item): State "Update required"; no start block for mandatory updates; client-wide update settings.
- [Part C, C3a](guide-client.md#c3a-download-manager): New: download manager.
- [Part C, C5](guide-client.md#c5-updating-the-client): New: updating the client is outside FSIP.
- [Part D, D3](guide-server.md#d3-testing-and-operation): Additions for servers (ended entitlements, `Retry-After`, rate limiting).

## 2027-01-F

- [Section 2.1](02-profiles.md#21-profile-catalog): New profile `admin` (administration, Section 14); never listed in the server manifest.
- [Section 4.2](04-discovery-and-trust.md#42-chain-of-trust): `timestamp` and `snapshot` are online roles whose keys MAY reside on the delivering server; `root`, `targets` and publisher keys MUST NOT.
- [Section 6.3](06-catalog-and-layout.md#63-catalog-entries-and-product-pages): New field `markets` on catalog entries and product pages; client determines the country from settings, never from the IP address.
- [Section 8.5](08-entitlements-and-commerce.md#85-orders): Offers MAY carry `markets`; `POST {me}/orders` answers `403 region_blocked` for a known country outside the offer's markets; no IP-based location.
- [Section 9.3](09-live-errors-diagnostics.md#93-error-format): New error codes for `admin@1`: `admin_auth`, `invalid_path`, `hash_mismatch`, `too_large`, `invalid_signature`, `rollback`, `inconsistent`, `publish_in_progress`.
- [Section 14](14-administration.md): New module `admin@1` (administration): signed admin requests, pairing, roles, upload, atomic publish with client-equivalent verification, online roles, audit log, statistics.
- [Appendix B3](appendix-b3-expiry-and-renewal.md): `timestamp` renewed automatically by the server's own online key.
- [Appendix B4.3](appendix-b4-country-profiles.md#b43-profile-de): Markets row: user country from settings, no IP geolocation.
- [Part D, D1](guide-server.md#d1-three-approaches): Reference server with `admin@1` renews the timestamp itself.
- [Part D, D2](guide-server.md#d2-security-obligations-of-every-server): Item 4: no `targets` or publisher keys on servers offering `admin@1`.
- [Part D, D3](guide-server.md#d3-testing-and-operation): Conformance tests for `admin@1`.

## 2027-01-G

- [Section 11.2](11-extensions.md#112-separately-versioned-modules): Social features (`social@1`) and user uploads (`ugc@1`) explicitly out of scope.
- [Section 11.3](11-extensions.md#113-rule-for-extensions): Rule for extensions: core functions never depend on `x-` profiles or vendor extensions; clarification on accounts, entitlements, and payment outside FSIP.

## 2027-01-H

- [Section 1.3](01-principles.md#13-general-rules): New DSSE payload type `look` (`application/vnd.fsip.look+json`).
- [Section 2.1](02-profiles.md#21-profile-catalog): New profile `look` (store design, Section 15); only under `profiles`, never under `requires`.
- [Section 3.3](03-endpoints.md#33-endpoints): New endpoint `GET {pub}/look/{hash}.json` (profile `look`).
- [Section 6.2](06-catalog-and-layout.md#62-members-realm-realms1): `look/` added to the fixed paths under `{realms}/members/`.
- [Section 6.3](06-catalog-and-layout.md#63-catalog-entries-and-product-pages): `media` entries MAY carry a role (`icon`, `capsule`, `cover`, `key_art`, `logo`, `backdrop`).
- [Section 6.4](06-catalog-and-layout.md#64-layout): With `look@1`, `look/v1` determines appearance; new common block fields (`id`, `style`, `tile`, `gap_before`, `visible`, `span`) and new blocks (`masthead`, `poster`, `media_text`, `banner`, `collection`, `mosaic`, `columns`, `marquee`, `divider`, `spacer`); typed links.
- [Section 13.3](13-clarifications.md#133-policy-for-store-design-look1): Policy `ui.store_look` for store design.
- [Section 13.4](13-clarifications.md#134-clarifications-on-look1): Clarifications on `look@1` from the reference implementation (items 1-7).
- [Section 14.4](14-administration.md#144-uploading): `look` added to the uploadable content-addressed folders.
- [Section 14.5](14-administration.md#145-publishing): Publish verifies `look/v1` like a client (`422 inconsistent`).
- [Section 15](15-store-design.md): New profile `look@1` (store design): frame/stage model, protected elements, building blocks, client obligations, budgets, diagnostics, `fx@1`, `fonts@1`.

## 2027-01-I

- [Section 0.3](00-introduction.md#03-decisions-for-this-version): Eleven draft country profiles in the `country@1` format (EU, DE, FR, ES, IT, GB, US, CA, MX, JP, RU), signed by the client publisher, replace "Germany only at launch"; principle "offered, not enforced".
- [Section 6.3.2](06-catalog-and-layout.md#632-exclusion-lists-market-rules-and-demos): New: exclusion list `markets_exclude`, market rules (`markets` block in the server manifest, `unlocked`), demos (`edition`, `demo_of`), high-risk and embargoed countries, server may use its own location evidence.
- [Section 8.5](08-entitlements-and-commerce.md#85-orders): Consumer prices in the price type required by the destination country (`tax.consumer_price`, `net_plus_tax_at_checkout`); new offer fields `markets_exclude`, `perpetual`, `price.previous_lowest`, `price.personalised`.
- [Section 8.6](08-entitlements-and-commerce.md#86-country-profiles-in-the-order-flow): New: country profiles in the order flow (`region`, `postal_code`, consent types, `pre_contract`, `tax_lines`, `tax_country`, `withdrawal` object and withdrawal button).
- [Section 8.7](08-entitlements-and-commerce.md#87-subscriptions): New: subscriptions (`GET {me}/subscriptions`, `POST {me}/subscriptions/{id}/cancel`, cancellation button).
- [Section 10.2](10-legal-and-reports.md#102-per-item-and-per-offer-information): Consumer offers state the price in the price type required by the law of the target country (previously: always gross).
- [Section 10.3](10-legal-and-reports.md#103-extended-legal-fields): Extended `legal` block: `profiles`, `operator.tax_ids`, `representatives` (replaces `eu_representative`), officer and policy URLs, `dsa`, `export`, `markets_exclude`; EU ODR link removed; "Provider and legal" page.
- [Section 14.3](14-administration.md#143-endpoints): New endpoint `POST {admin}/markets/acknowledge`.
- [Appendix B4.1](appendix-b4-country-profiles.md#b41-format-distribution-and-activation): Country profile format `country@1`, signed index, activation ("offered, not enforced"); "Germany only at launch" removed.
- [Appendix B4.3](appendix-b4-country-profiles.md#b43-profile-de): Profile DE applies only when activated; § 14a JuSchG threshold; § 356(5) and § 356a BGB (instead of § 356(6)); cancellation button (§ 312k BGB); reporting obligation only for hosting stores.
- [Appendix B4.4](appendix-b4-country-profiles.md#b44-further-profiles-draft): Further draft profiles EU, FR, ES, IT, GB, US, CA, MX, JP, RU.

## 2027-01-J

- [Section 1.3](01-principles.md#13-general-rules): New DSSE payload types `news` and `post`.
- [Section 2.1](02-profiles.md#21-profile-catalog): Profile `feedback` added (Level 1: ratings without text); `feeds` clarified as personal lists, not news.
- [Section 3.3](03-endpoints.md#33-endpoints): New endpoints for `feedback`: `GET {pub}/feedback/summary`, `GET`/`PUT`/`DELETE {me}/feedback/items/{item}/mine`, `POST {me}/feedback/erase`.
- [Section 4.4](04-discovery-and-trust.md#44-links-to-servers-and-items): New: FSIP links (`fsip://<host>/<action>`), with `sid`, secrets, validation and confirmation rules.
- [Section 6.4](06-catalog-and-layout.md#64-layout): New layout block `news`; `tile.rating` for rating short form on tiles.
- [Section 6.6](06-catalog-and-layout.md#66-news-kind-feed): New: news feeds (`kind: feed`) with head, archive parts and posts (`application/vnd.fsip.news+json`, `application/vnd.fsip.post+json`).
- [Section 8.8](08-entitlements-and-commerce.md#88-redemption): New: redemption of codes via `POST {me}/redeem` with passphrases, error codes and server-side limits; codes may be passed via FSIP links.
- [Section 9.3](09-live-errors-diagnostics.md#93-error-format): New error codes for redemption: `passphrase_required`, `passphrase_invalid`, `code_exhausted`, `code_expired`, `holder_not_allowed`.
- [Section 14.3](14-administration.md#143-endpoints): Redemption code batches: extended body of `POST {admin}/redeem-codes`, new `GET {admin}/redeem-codes` and `POST {admin}/redeem-codes/{id}/revoke`.
- [Section 14.6](14-administration.md#146-online-roles-on-the-server): Server renews area pointers (`realm-pointer`, `space-pointer`) with its online key; `renews_areas`.
- [Section 16](16-feedback.md): New profile `feedback@1`, level 1 (ratings without text).
- [Section 17.5](17-access-areas-and-devices.md#175-publishing-through-admin1): Servers with `renews_areas` renew pointers after publication.
- [Appendix B4.2](appendix-b4-country-profiles.md#b42-hints-for-operators): Hints for operators in country profiles.
- [Part C, C2](guide-client.md#c2-security-obligations): Items 19-20 (FSIP links, feedback texts as text only).
- [Part C, C6](guide-client.md#c6-notifications): New: notifications.
- [Part D, D3](guide-server.md#d3-testing-and-operation): Conformance tests for `redeem` and `feedback`.

## 2027-01-J1

- [Section 2.4](02-profiles.md#24-full-and-limited-clients): Basic rule: a full client supports all profiles; profiles are optional only for stores; clients implementing fewer are limited clients and say so.
- [Section 6.3](06-catalog-and-layout.md#63-catalog-entries-and-product-pages): `relations` extended by `addons`, `companion_of`, `related`; catalog carries `extends` and `companion_of`; new field `contains` for `collection`.
- [Section 6.3.3](06-catalog-and-layout.md#633-relations): New: relation rules (component, add-on, companion, bundle, demo) with limits; `relations.service` reserved.
- [Section 6.4](06-catalog-and-layout.md#64-layout): New: start view (`start`) in the layout; single-entry catalogs SHOULD open the product page.
- [Section 7.2.3](07-releases-and-delivery.md#723-limits-and-paths): Add-ons: `target_dir` defaults to the item ID; installation rejected if base missing, not listed in `relations.addons` (transition: warn), or directories collide; add-ons never overwrite base files and are uninstalled with the base.
- [Section 7.3](07-releases-and-delivery.md#73-components): New: components in release manifests (`components`, `component_groups`, `launch[].components`, `install_steps[].component`).
- [Section 7.4](07-releases-and-delivery.md#74-installation-vocabulary): `url_handler`: `scheme` MUST NOT be `fsip` (or start with it), `http`, `https`, `file`, `mailto` or another OS-reserved scheme.
- [Section 15.1](15-store-design.md#151-terms): Account chip and store menu in the frame bar; account information only in the frame.
- [Part C, C3](guide-client.md#c3-life-cycle-of-an-item): Managing components and add-ons.
- [Open issues](open-issues.md): Decisions on later parts (2026-12-14).

## 2027-01-J2

- [Section 2.1](02-profiles.md#21-profile-catalog): New profiles `spaces` (access areas) and `device` (per-device entitlements).
- [Section 17](17-access-areas-and-devices.md): New: access areas (`spaces@1`), `members` realm (`realms@1`), per-device entitlements (`device@1`).

## 2027-01-J3

- [Section 2.1](02-profiles.md#21-profile-catalog): `feedback` Level 2 (texts, moderation); new profile `notices` (notices to accounts).
- [Section 16.6](16-feedback.md#166-user-texts-level-2): `feedback@1` level 2: user texts, moderation, appeals.
- [Section 16.7](16-feedback.md#167-account-notices-notices1): New profile `notices@1` (account notices).

## 2027-01-K1

- [Section 6.3](06-catalog-and-layout.md#63-catalog-entries-and-product-pages): New product page field `page_blocks` (custom sections).
- [Section 6.5](06-catalog-and-layout.md#65-designed-pages): New: designed pages - JSON of the layout extensions (common fields, image references, links, new blocks) and custom product page sections (`page_blocks`) with limits and validation rules.
- [Section 13.4](13-clarifications.md#134-clarifications-on-look1): Item 7: layout extensions from Section 6.5 implemented; `marquee` registers with the motion controller.

## 2027-01-K2

- [Section 13.4](13-clarifications.md#134-clarifications-on-look1): Item 8: which client buttons the button styles apply to.
- [Section 15.1](15-store-design.md#151-terms): Protected elements are styled only through `buttons`.
- [Section 15.2](15-store-design.md#152-document-and-retrieval): New top-level field `buttons`.
- [Section 15.3](15-store-design.md#153-building-blocks-of-the-look-summary): Nine-slice fill `slice` in surfaces; new building block `buttons`.
- [Section 15.4](15-store-design.md#154-nine-slice-images-and-buttons): New: nine-slice images and button styles.
- [Section 15.6](15-store-design.md#156-budgets-errors-in-the-document): Budgets for nine-slice images and buttons.
- [Section 15.7](15-store-design.md#157-diagnostics): New diagnostic `look.slice`.
