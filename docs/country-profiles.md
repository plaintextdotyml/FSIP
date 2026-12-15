# Country profiles and market rules

> **Not legal advice.** The country profiles are a technical aid and a **draft** (research as of 2026-12-14, `status: "draft"`). They do not replace a review by a lawyer. A profile is an **offer** to store operators: whoever activates it gets questions, displays and flows tailored to the respective law. Responsibility for complying with the law stays with the operator. Neither the client nor Studio claims that a store is "legally compliant" or "legally reviewed".

Specification: [Appendix B4](spec/appendix-b4-country-profiles.md) and the related sections of the [specification](spec/README.md) (change 2027-01-I). This page explains how the reference implementation implements it.

## Principle: offered, not enforced

| What | When |
| --- | --- |
| **Display**: age rating in the country's systems, price in the country's price type with a tax note ("inkl. MwSt.", "税込", "plus tax"), provider information, privacy and legal links, the Japanese mandatory page "特定商取引法に基づく表記" | **always**, if the store provides the information |
| **Blocks and mandatory flows**: blocking purchases when mandatory information is missing, statutory button text, mandatory consents, withdrawal and cancellation buttons with the profile's texts | only when the profile is **activated** |

The profile of the user's country is activated if

1. the store declares it in the `legal` block under `profiles` (`[{"code": "DE", "version": "2027-01-draft.1"}]`), or
2. the device policy requires it (`{"legal": {"apply_profiles": ["*"]}}`, or individual codes; `legal.country` additionally fixes the country), or
3. the user turns on "Always apply country rules" in the settings.

If none of these applies, the client does not block purchases; the order summary only shows an unobtrusive "This store does not declare the rules for your country." The earlier DE profile, which blocked purchases based on the user's country alone, has been changed accordingly.

Further rules: `confidence: "unclear"` never blocks. After `review_by`, `block_purchase` is treated as a notice only, and the profile is labelled "Outdated". Member states without a profile of their own use `EU`.

## The profiles

| Code | Content | Specifics |
| --- | --- | --- |
| `EU` | Base profile, 27 member states | Withdrawal button since 2026-06-19, accessibility statement (EAA), DSA obligations per role |
| `DE`, `FR`, `ES`, `IT` | Inherit from `EU` | Button texts in the national language, cancellation button (DE, FR), 15-day notice before a subscription renews (ES) |
| `GB` | Standalone | No withdrawal button, ban on drip pricing |
| `US`, `CA` | Standalone, subdivision required (`US-CA`, `CA-QC`) | Net prices with a tax line, California licence notice |
| `MX` | Standalone | Pesos, IVA shown separately |
| `JP` | Standalone | Mandatory page 特定商取引法に基づく表記, prices 税込 |
| `RU` | `risk_level: "high"` | Blocked by default, see below |

The files live in `apps/client/core/profiles/` (readable JSON) and ship with the client and Studio. The schema is `schemas/country-profile.schema.json`. Profile texts are in German and English; statutory button texts exist only in the national language and appear in the UI in exactly that language (for example "Zahlungspflichtig bestellen" even in an English client).

### Signature and verification

- The client publisher signs an **index** (`index.dsse.json`, DSSE with `payloadType` `application/vnd.fsip.country-profile-index+json`). It names the bundle (`bundle`), the issue date and, per profile, the code, version and SHA-256.
- On first use the client checks the signature against the built-in key (`fsip_profiles::PUBLISHER_KEYS`), every hash and the structure against the schema. If anything fails, it applies **no** profile and shows "Country profiles could not be verified" on the "Provider and legal" page.
- Store servers do not distribute profiles.
- Re-sign after a change: `fsip profile sign --dir apps/client/core/profiles --key-file <secret key>`; verify: `fsip profile verify`.

Crate: `crates/fsip-profiles` (loading, inheritance, evaluation; the tests additionally check all profiles with a complete JSON Schema validator).

### Rotating the signing key

**The key in this repository is a development key. Replace it before you ship a client.**

The repository contains only the *public* half of the development key, in
`fsip_profiles::PUBLISHER_KEYS` (`crates/fsip-profiles/src/bundle.rs`), and the index signed with it
(`apps/client/core/profiles/index.dsse.json`). The private half is not published, so nobody can sign new
profile bundles that the reference client accepts with that key. Anyone who distributes a client (including
forks of the reference client) must use their own key:

1. Generate a new Ed25519 seed (32 random bytes as hex) and keep it **outside the repository**, ideally
   offline or in a hardware-backed secret store:

   ```sh
   umask 077
   head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > ~/secure/fsip-profile-signing.key
   ```

2. Sign the profile directory with it. The command prints the new public key (64 hex characters):

   ```sh
   fsip profile sign --dir apps/client/core/profiles --key-file ~/secure/fsip-profile-signing.key \
     --bundle 2027-01-draft.2 --publisher "Example Client Publisher"
   ```

3. Replace the value in `PUBLISHER_KEYS` with the printed public key. During a transition you can list the
   old and the new key (the array type allows several entries); remove the old key in the next release.
4. Run `fsip profile verify` and `cargo test -p fsip-profiles -p fsip-cli` and commit the new
   `index.dsse.json` together with the changed `PUBLISHER_KEYS`.

Never commit the seed file. `*.key` files are ignored by `.gitignore`, and `scripts/export-public.sh`
refuses to export a tree that contains private keys.

## Market rules: opening countries before everything is set up

A store can restrict per country **what** is offered there. This allows opening a country for which not all obligations are set up yet.

```json
"markets": {
  "rules": [
    {"regions": ["JP"], "allow": {"price": "free", "kinds": ["document", "demo"]}},
    {"regions": ["US"], "sell": false},
    {"regions": ["EU"], "exclude_items": ["org.example.erp"]}
  ],
  "unlocked": ["RU"]
}
```

| Restriction in Studio | Rule |
| --- | --- |
| Free content only | `allow.price: "free"` |
| Documents only | `allow.kinds: ["document"]` |
| Demos only | `allow.editions: ["demo"]` |
| Show but don't sell | `sell: false` (free content stays available) |

- **Evaluation:** exact country before the group `EU` before `*`. Allowed is what meets all conditions that are set, or is listed in `include_items` and not in `exclude_items`.
- **Client:** hides unavailable items in lists, search and layout, and shows "Not available in your country" without a buy button on the product page; for "show only" it shows "Not sold in your country". Installed content stays usable.
- **Server:** when creating any order, checks the exclusion list (`legal.markets_exclude`, `markets_exclude` on the offer), high-risk countries and market rules against the stated country, and otherwise responds with `403 region_blocked`. It reads the rules from the published server manifest (at startup and after each publish over `admin@1`). For kind and demo rules it needs the kind of the item on the offer (`item_kind`, `edition` in `PUT {admin}/offers/{id}`); if it is missing, a kind rule blocks.
- **Studio:** before publishing, checks the form of the rules, unlocks without confirmation and "Demos only" without a demo.

### Demos

New on the catalog entry and the product page: `edition` (`full` or `demo`) and, for demos, `demo_of` (ID of the full product). A demo is a separate item with its own releases. Previously the specification only knew `source: "trial"` on entitlements (time-limited full version); that remains.

## Russia and embargoed countries

- RU, BY, CU, IR, KP and SY are in `legal.markets_exclude` in new stores and are blocked at the server as long as they are not in `markets.unlocked`. `markets: ["*"]` does not include them.
- They can only be unlocked in Studio (Store → Markets & legal → Russia → Unlock) with a name and the confirmation "I have read the notice. Checking sanctions and export controls is my responsibility." The dialog shows the profile's sanctions notice and states explicitly that FSIP does not assess whether a delivery is permitted.
- The confirmation goes into the server's audit log through `POST {admin}/markets/acknowledge` (name, country, profile version). Without a connection it is recorded at the next publish. "Lock again" withdraws the unlock.
- CLI: `fsip markets enable RU --acknowledge --name "…"`; `fsip markets exclude <CODE>`.
- The RU profile describes Russian law only for the case that sanctions permit the delivery. Sanctions and export controls take precedence over every profile.

## Buying, withdrawing and cancelling in the client

- **Price** on the product page in the country's price type: gross with the profile's note, net (USA, Canada) with "plus tax". The server calculates the tax; the client shows tax lines and a note if the tax country differs.
- **Order summary:** line items, tax lines, total, seller, each consent as a separate empty checkbox (for example expiry of the right of withdrawal in the EU, the California licence notice "You are purchasing a license …" in `US-CA`), mandatory information directly above the button. With an activated profile the button text comes from the profile. If a consent required by the profile is missing, the client blocks the purchase. The payment page opens in the system browser.
- **Purchases** (store menu → Purchases): subscriptions with a cancellation button, orders with a withdrawal button. Withdrawal in two steps without giving a reason, cancellation with one confirmation page. Both acknowledgements, with the server's timestamp, stay on the device and can be exported ("Export receipts").
- **Provider and legal** (store menu or the line at the bottom of the page): all information of the `legal` block, tax IDs with the profile's label, links (opened only after showing the host), storage locations, export control notice, applied profile with its date and "Not legal advice".
- **Settings:** country, for the USA and Canada also state or province, switch "Always apply country rules".

## Studio: Store → Markets & legal

Per country: **Off**, **Country rules** (declare the profile) or **Restricted** with one of the four restrictions. Below that come the profile's questions (they set conditions such as "sells to consumers"), "Missing for a full sale" with fields that can be filled in directly, and the checklist with a state per rule (met, missing, check yourself). Next to the profile's date there is an unobtrusive "Not legal advice".

The data is stored in `legal.json` (`profiles`, `markets_exclude`, entered information) and `markets.json` (`rules`, `unlocked`); the answers to the questions stay in `studio.json` and are not published. Before publishing, violated `must` rules of declared profiles block, `should` warns and `unclear` informs.

## Hints for operators *(change 2027-01-J)*

Every rule carries a `hint`: an English sentence following a fixed pattern ("If you … in <country>, you need …" for `must`, "…, you should …" for `should`, "…, check whether …" where the situation is unclear), optionally `do` (what to do in Studio) and `go` (field for "Fix"), plus `learn_more` with 1–3 sources. Sources carry `official`, `publisher` and `lang`; the signed index lists in `official_hosts` the hosts that may count as official (law gazettes, official collections, authorities). If the first source is not official, Studio shows the sentence as "check whether you need …". Where an official reference could not be established, `source_pending: true` is set (currently four rules of the RU profile); Studio then shows "Official source pending".

`fsip-profiles` checks when signing and in `fsip profile verify`: hint present, pattern and length (at most 220 characters, one sentence), forbidden words ("must", "legal", "compliant", "guarantee", …), keyword matching the level, known sources, `official` only on hosts from `official_hosts`. Errors prevent signing; an unofficial first source is a warning. `fsip legal check` prints the hint and the first official source for every finding. The profiles are signed with the development key as bundle `2027-01-draft.2`.

Added for the modules of this round: EU: authenticity of reviews (Unfair Commercial Practices Directive Art. 7(6), Annex I no. 23b/c), rules, statements of reasons and complaints for user texts (DSA Art. 14, 17, 19–24), consent of minors (Art. 8 GDPR), access links for paid content (Directive 2011/83/EU), offer notifications as advertising (Art. 13 Directive 2002/58/EC); GB: Online Safety Act (obligations and the exemption for reviews without user replies); DE: editorial responsibility for news (§ 18(2) MStV). The rules on user texts only apply from level 2 of `feedback@1`.

## CLI

| Command | Purpose |
| --- | --- |
| `fsip profile list` | Profiles with version, date, review date and hash |
| `fsip profile show DE` | Resolved profile (with inheritance) as JSON |
| `fsip profile verify [--dir D --key HEX]` | Signature, hashes, schema |
| `fsip profile sign --dir D --key-file F` | Re-sign the index (client publisher) |
| `fsip legal check [--country DE,FR] [--when sells_to_consumers] [--json]` | Check the store's information against profiles; exit code 1 for violated `must` rules; also checks the price type per country and tax ID patterns. Each finding includes the operator hint and the first official source (JSON: `hint`, `sources`) |
| `fsip markets enable RU --acknowledge --name N` / `fsip markets exclude XX` | Unlock or block countries |

## Corrections to the specification

| Location | Before | Now |
| --- | --- | --- |
| B4 profile DE, withdrawal | § 356(6) BGB | § 356(5) BGB (expiry for digital content), plus § 356a BGB |
| B4 profile DE, reporting | "on every product page", Art. 16 DSA | Mandatory only for stores with third-party content (`legal.dsa.hosting`), otherwise recommended |
| B4 profile DE, age rating | §§ 14, 14a JuSchG | § 14a only from one million users in Germany; also § 5 JMStV |
| A8 no. 1, A10 | Consumer prices MUST be gross | Price type depends on the target country (USA, Canada: net with a tax line) |
| A10 `legal` | `vat_id`, `eu_representative` | Additionally `tax_ids`, `representatives` |
| A6 `markets` | "no IP geolocation" | Applies to the client only |
| A10 | – | No link to the discontinued EU online dispute resolution platform |

## Tests

- `crates/fsip-profiles/tests/profiles.rs`: signature and hashes, a modified file and a foreign key are rejected, every profile against the JSON schema, inheritance (DE from EU), button texts, net prices, licence notice, Russia.
- `fsip-protocol` (`markets`): market rules, high-risk countries, form checks.
- `fsip-client-core` (`legal`): activation only by declaration, policy or setting; block under § 5 DDG; gross price requirement; outdated profile; price display; legal links.
- `fsip-server` (`flows`): Russia blocked without unlock, market rules at purchase, USA net with tax line and licence notice, cancelling a subscription and withdrawal with timestamp.
- `fsip-e2e` (`commerce`): client core against `fsip-serverd`: purchase with profile button texts, withdrawal, cancellation, stored acknowledgements, "not declared", market rule Japan.
- `fsip-studio-core` (`markets`): wizard, Russia dialog with audit log, checks before publishing, enforcement at the server after publishing.
- `fsip-cli` (`legal`): `profile`, `legal check`, `markets`.

## Open points requiring legal review

1. Liability of the client publisher for distributed profiles; wording of the "not legal advice" notice.
2. Does § 312k BGB apply to a desktop client, or is the button on the operator's website sufficient?
3. Is an FSIP client a "covered application store" under California AB 1043 (user age range, parental approval; not implemented yet)?
4. Official wording of § 356a BGB; wording of the withdrawal button in FR, ES, IT.
5. Classification of a store under the DSA (hosting service, platform) and the Cyber Resilience Act.
6. Scope of the Russia sanctions for mass-market encryption software towards private individuals.
7. Tax rates and thresholds in Canada and the USA; the reference server only uses the fixed rate of the offer.
8. Not implemented yet: reminders before a subscription renews as events (`subscription.renewal_upcoming`), telemetry dialog with recipients and storage location, `Sec-GPC`, language warning, `accessibility` per item, e-mail delivery of acknowledgements by the reference server (it only logs them).

**Maintenance:** profiles go out of date. `review_by` is at most six months after `as_of`, there is one person responsible per profile, and a profile is only shipped in a released client after a legal review (`status: "reviewed"`).
