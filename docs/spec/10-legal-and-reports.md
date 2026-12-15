# 10. Legal Information and Reports

**Status:** Normative.

FSIP does not enforce any law. It gives operators a fixed place in which to meet their disclosure obligations, so that users always find this information in the same way. Which disclosures are mandatory in which country is outside the scope of this specification; [Appendix B4](appendix-b4-country-profiles.md) describes how the reference client handles country-specific requirements.

> **Note:** Nothing in this section is legal advice. Statements about specific laws describe the intent of the design; operators remain responsible for their own legal obligations.

## 10.1 The `legal` Block in the Server Manifest

```json
"legal": {
  "operator": {"name": "Example GmbH", "form": "GmbH",
               "address": "Examplestr. 1, 12345 Exampletown, DE",
               "email": "contact@example.org", "phone": "+49 …",
               "register": "HRB 12345, AG Exampletown", "vat_id": "DE123456789"},
  "country": "DE",
  "eu_representative": null,
  "contact_points": [{"for": "authorities", "email": "dsa@example.org", "languages": ["de", "en"]},
                     {"for": "users", "email": "support@example.org", "languages": ["de"]}],
  "terms_url": "https://example.org/terms",
  "privacy_url": "https://example.org/privacy",
  "transparency_report_url": null,
  "security_contact": "https://example.org/.well-known/security.txt",
  "dmca_agent": null
}
```

1. `operator.name`, `country`, and at least one contact point for users SHOULD be present. Servers with access mode `public` or `public_login` that offer content on a commercial basis MUST provide them.
2. The remaining fields SHOULD be filled in wherever the law of the operator's country of establishment or of the target markets requires them.
3. This protocol does not define how a client handles missing information. The reference client uses country profiles for this purpose ([Appendix B4](appendix-b4-country-profiles.md)).

## 10.2 Per-Item and Per-Offer Information

- `age_ratings`: List of age ratings; see [Section 10.4](#104-age-ratings). `adult_only: true` marks offers that are for adults only.
- `seller`: If the seller differs from the server operator (marketplace), the seller's name, address, and contact MUST be provided.
- `support_until`: The date until which updates and security updates are committed.
- `sbom_url`: A list of the included software components (for example CycloneDX or SPDX).
- Prices in offers carry a `price_type` (`gross` or `net`) and a currency. Offers to consumers MUST state the price in the price type required by the law of the destination country (see [Section 8.5](08-entitlements-and-commerce.md#85-orders), item 1).

## 10.3 Extended `legal` Fields

The following fields extend the `legal` block. All of them are optional (MAY or SHOULD) and backward compatible.

| Field | Meaning |
| --- | --- |
| `profiles` | Declared country profiles: `[{"code", "version"}]` |
| `operator.tax_ids` | `[{"scheme", "value"}]`. Schemes: `eu_vat`, `de_widnr`, `gb_vat`, `es_nif`, `it_piva`, `fr_siren`, `ca_gst`, `ca_qst`, `mx_rfc`, `jp_invoice`, `ru_inn`, `x-…`. `vat_id` remains readable and is treated as `eu_vat`. |
| `operator.legal_representatives` | Legal representatives of the operator |
| `operator.capital` | Share capital |
| `operator.supervisory_authority` | Supervisory authority |
| `representatives` | `[{"for": "dsa" \| "gdpr" \| "uk_gdpr" \| "x-…", …}]`. Replaces `eu_representative`. |
| `editorial_responsible` | Person responsible for editorial content |
| `publication_director` | Director of publication |
| `hosting_provider` | Hosting provider |
| `youth_protection_officer` | Youth protection officer |
| `privacy_officer` | Data protection officer |
| `privacy_requests_url` | Address for privacy requests |
| `privacy_choices` | `do_not_sell_url`, `honors_gpc` |
| `data_locations` | Locations where data is stored |
| `accessibility_statement_url` | Accessibility statement |
| `commerce_disclosure_url` | Commerce disclosure (Japan) |
| `refund_policy_url` | Refund policy |
| `withdrawal_url` | Withdrawal from a contract |
| `cancel_url` | Cancellation of a contract |
| `dispute_resolution` | Dispute resolution information |
| `dsa` | `hosting`, `platform`, `size` |
| `export` | `notice`, `sanctions_policy_url` |
| `markets_exclude` | Country codes excluded for the whole server ([Section 6.3.2](06-catalog-and-layout.md#632-exclusion-lists-market-rules-and-demos)) |

1. There is no longer a link to the EU platform for online dispute resolution; the platform was discontinued as of 2025-07-20.
2. The client shows all available information on a single "Provider and legal" page that is reachable from every store view in at most two steps.
3. The client opens addresses from this block only after displaying their host.

## 10.4 Age Ratings

An item carries a list `age_ratings` with one entry per rating system. The client selects the entry that matches the user's country.

```json
"age_ratings": [
  {"system": "USK", "regions": ["DE"], "content_kind": "game",
   "type": "min_age", "value": "16", "min_age": 16, "binding": "legal",
   "descriptors": ["usk:violence"],
   "interactive_elements": ["in_app_purchases", "random_items", "chat"],
   "source": {"method": "iarc", "certificate": "…", "issued": "2026-09-01",
              "manifest": "sha256:…"},
   "label": {"text": {"de": "USK ab 16 Jahren"}, "icon": "client"}},
  {"system": "PEGI", "regions": ["EU", "GB", "MK", "TR"], "type": "min_age",
   "value": "16", "min_age": 16, "binding": "advisory",
   "source": {"method": "iarc", "certificate": "…"},
   "label": {"text": {"en": "PEGI 16"}, "icon": "client"}}]
```

> **Note:** The field `label.icon` shown in this example is no longer written; see [Section 10.5](#105-rating-badge-image-and-display) and [Section 13](13-clarifications.md), item 11.

| Field | Meaning |
| --- | --- |
| `system` | USK, FSK, PEGI, ESRB, IARC, ACB, ClassInd, GRAC, CERO, RARS, GSRR, BBFC, Kijkwijzer, MK-AVMU, and others; further systems with `x-` |
| `regions` | Country codes, groups such as `EU`, or `*` for "everywhere else" |
| `type` | `min_age` (from age X), `range` (from–to, for example 7–9 only with an adult), `guidance` (parental guidance recommended), `adult_only`, `refused` (prohibited), `pending` (rating in progress), `unrated` (not rated), `exempt` (informational or educational software) |
| `value` | Original rating mark, for example `M`, `12A`, `MA15+` |
| `min_age`, `max_age` | Numbers for parental-control filters, independent of the rating system |
| `accompanied` | Optional: from which age the item is permitted when accompanied |
| `binding` | `legal` (statutory limit) or `advisory` (recommendation) |
| `descriptors`, `interactive_elements` | Reasons and features, such as in-game purchases, random items, chat, location sharing |
| `source` | `authority`, `iarc`, `self` (self-rating; MUST be displayed as such), or `store_survey`; certificate and binding to a release manifest, because a rating applies only to the version that was rated |
| `label` | `text` is REQUIRED (text of the rating in at least one language). `badge` (MAY): image of the official rating mark; see [Section 10.5](#105-rating-badge-image-and-display). The former field `icon` is removed. |

**Selection in the client.**

1. The client first looks for an entry with exactly the user's country, then for a group, then for `*`.
2. If several entries match, `legal` takes precedence over `advisory`, and an authority takes precedence over IARC, which takes precedence over self-rating.
3. If nothing matches, the item is treated as `unrated` and is displayed as "not rated".
4. How `unrated` is handled is governed by the country profiles ([Appendix B4](appendix-b4-country-profiles.md)). In Germany, for example, such items are treated as 18+ or hidden, as Steam has done there since 2024.
5. The client never offers an item rated `refused` in the affected country.

**Target audience is something different.** "For children up to 12" is not an age limit but a target audience. The separate field `target_audience` with `min_age` and `max_age` exists for this purpose.

**Notes for operators (informative).**

- Only a store licensed by IARC can generate IARC ratings. An FSIP server that wants to use IARC must become a licensee itself.
- Official symbols (USK, ESRB, BBFC, and others) are protected marks and may be displayed only under license; for this reason the text is always required.
- In North Macedonia, video content in the catalog must carry a dedicated rating mark of the media authority next to the title. PEGI applies to games there.

## 10.5 Rating Badge Image and Display

```json
{"system": "USK", "regions": ["DE"], "content_kind": "game",
 "type": "min_age", "value": "16", "min_age": 16, "binding": "legal",
 "descriptors": ["usk:violence"], "interactive_elements": ["in_app_purchases", "chat"],
 "source": {"method": "authority", "certificate": "…", "issued": "2026-09-01", "manifest": "sha256:…"},
 "label": {"text": {"de": "USK ab 16 Jahren"},
           "badge": {"asset": "sha256:…", "width": 256, "height": 256,
                     "alt": {"de": "Offizielles Alterskennzeichen: USK ab 16 Jahren"}}}}
```

| Field | Meaning |
| --- | --- |
| `label.badge.asset` | REQUIRED. Hash of a file under `assets/` in the same tree as the product page. Format PNG, at most 512 × 512 pixels, at most 256 KiB. |
| `label.badge.alt` | REQUIRED. Alt text in at least the languages of `label.text`. It MUST name the system and the rating level. |
| `label.badge.width`, `height` | REQUIRED. Size in pixels. |

1. A server MAY deliver `badge` only if `source.method` is `authority` or `iarc` and `source.certificate` is set. By supplying the image, the operator declares that it is entitled to use the rating mark for this item. The responsibility lies with the operator.
2. The client MUST ignore `badge` if any of the following applies:
   - rule 1 is not met;
   - `type` is one of `pending`, `unrated`, `refused`, `exempt`;
   - `alt` is missing;
   - the image violates the format or the limits.
3. For every rating it displays, the client MUST show a text it generates itself from `system` and `value` or `min_age`, even if it also shows an image. Parental-control filters use only the structured fields, never the image.
4. The client MAY show a badge image only for the rating selected according to "Selection in the client" ([Section 10.4](#104-age-ratings)), and MUST NOT alter it other than by scaling. It MAY show it on the product page and in lists. Instead of the server's image, a client MAY use a locally installed rating-mark package for which its publisher holds the usage rights.
5. The client MUST display the origin of the rating (`authority`, `iarc`, `self`, `store_survey`).
6. If no rating is available, the client SHOULD NOT show a badge, and SHOULD NOT show "not rated" as a rating mark. This does not affect how `unrated` is handled internally (parental-control filters, country profiles). The client SHOULD state the reason as text ("No rating is available for this country").
7. A client MAY never display `badge`. Policy and country profiles MAY disable it.
8. A client's own renderings MUST NOT imitate official rating marks unless the client's publisher holds a license for them. `descriptors` SHOULD carry stable codes (for example `usk:violence`); the client displays unknown codes as text.

Official rating marks (USK, FSK, PEGI, ESRB, BBFC, and others) are protected marks. The reference client therefore shows its own neutral text badges, a locally installed rating-mark package with usage rights, or the `label.badge` supplied by the server. In Germany, USK rates games and FSK rates films; the FSK outcome "no rating" ("keine Kennzeichnung", harmful to minors) is not "18+" and is treated as `refused`.

## 10.6 Reports (Profile `reports`)

`POST {pub}/reports` accepts reports about illegal content, with or without sign-in:

```json
{"item": "de.indie.game", "reason": "copyright",
 "explanation": "…", "location": "description",
 "reporter": {"name": "…", "email": "…"},
 "good_faith": true}
```

1. The response contains `report_id` and an acknowledgment of receipt.
2. `GET {pub}/reports/{id}` returns the status of the report.
3. `reason` is one of `copyright`, `trademark`, `illegal`, `malware`, `minors`, `privacy`, `other`.
4. The server MUST rate-limit unauthenticated reports per address and MAY require confirmation of the e-mail address.
5. How and where a client offers "Report content" is up to the client.

Reports can also target posts and feedback entries; see [Section 16.6](16-feedback.md#166-user-texts-level-2), server obligation 5.
