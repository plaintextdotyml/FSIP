# Appendix B4. Country Profiles

**Status:** Part B (client and ecosystem). Not part of the protocol; see [Appendix B1](appendix-b1-badges.md). Draft. **Not legal advice.**

A country profile describes which information a client should display, and which it should require, for users in a given country. Profiles are signed files of the client publisher and are distributed like the list of certification bodies ([Appendix B1](appendix-b1-badges.md)). New countries require no change to the protocol.

> **Note:** This appendix and the profiles it describes are drafts and do not constitute legal advice. An explanation is available in [`docs/country-profiles.md`](../country-profiles.md).

## B4.1 Format, Distribution, and Activation

1. **Format:** A country profile is a JSON file in the format `country@1` (schema `country-profile`). It consists of:
   - a header (`code`, `version`, `as_of`, `review_by`, `status`, `risk_level`, `inherits`, `not_legal_advice: true`);
   - the sections `operator`, `purchase`, `subscription`, `tax`, `age_ratings`, `privacy`, `accessibility`, `languages`, `high_risk`;
   - individual rules `rules` (`id`, `level`, `actor`, `client_action`, `when`, `fields`, `basis`, `confidence`, `sources`);
   - questions `checklist`.

   Profiles inherit via `inherits`: sections of the country override those of the base profile field by field; texts are overridden per language as a whole; `rules`, `checklist`, and `sources` are overridden by `id`.
2. **Distribution:** The client publisher ships the profiles with the client. A signed index (DSSE, `payloadType` `application/vnd.fsip.country-profile-index+json`) binds each profile with its version and SHA-256. The client verifies the signature, hashes, and schema; if anything fails, it applies no profile. Store servers do not distribute profiles.
3. **Offered, not enforced.**
   - The client always shows displays (age rating, operator information, prices with tax notice, privacy and legal links) when the information is available.
   - Blocks and mandatory flows (`client_action` `block_purchase`, `block_feature`, `filter`; statutory button labels, required consents) take effect only for an **activated** profile. A profile is activated when the store declares it in `legal.profiles`, when the device policy requires it (`legal.apply_profiles`), or when the user switches on "Always apply country rules".
   - For EU member states without a profile of their own, the profile `EU` applies.
4. If no profile is activated, the client MUST NOT block purchases for that reason alone; it SHOULD show before the purchase: "This store does not declare that it complies with the requirements for your country."
5. **Uncertainty and staleness:**
   - Rules with `confidence: "unclear"` never block.
   - If `review_by` has passed, `block_purchase` acts only as a warning and the profile is marked as outdated.
   - The status and the note "not legal advice" are accessible on the "Provider and legal" page ([Section 10.3](10-legal-and-reports.md#103-extended-legal-fields)).
   - The client never gives the impression that a store has been "legally reviewed".
6. For countries with `subdivision_required` (US, CA), the client keeps the subdivision according to ISO 3166-2 in its settings and sends it only at purchase.

## B4.2 Hints for Operators

7. A rule MAY carry `hint`:
   - `en` (REQUIRED): one sentence, at most 220 characters, beginning with "If you ", following the pattern for the rule's level: `must` "…, you need …", `should` "…, you should …", unclear situation "…, check whether …"; without the words "must", "legal", "legally", "compliant", "compliance", "guarantee";
   - `do` (MAY, at most 160 characters): what to do in the tool;
   - `go` (MAY): the field or view that "Fix" leads to;
   - `learn_more`: 1 to 3 identifiers from `sources`; the first SHOULD carry `official: true`;
   - `source_pending` (boolean): an official source has not yet been verified.
8. Sources additionally carry `official` (boolean), `publisher`, and `lang`. The signed index names the hosts that may count as official (`official_hosts`); `official: true` on any other host is an error.
9. If the first source is not official, a tool shows the sentence in the form "check whether you need …".
10. A tool that shows hints MUST:
    - show the sentence unchanged;
    - name the sources with publisher and title (official ones first, others under "Commentary");
    - add "Not legal advice" and the date `as_of`;
    - open addresses only after displaying the host;
    - after `review_by`, add "This note may be out of date."

    It MUST NOT derive from hints any statement that a store complies with the law.
11. Hints are not rules: what a client blocks continues to be determined solely by `client_action` for an activated profile.

## B4.3 Profile DE

The rules apply only for an activated profile (item 3 above); age rating, prices, and operator information are always displayed.

| Area | Rule in the client | Basis |
| --- | --- | --- |
| Operator information | If name, address, or e-mail is missing from the `legal` block of a commercial server, the client shows a notice and blocks purchases. | § 5 DDG |
| Age rating | Precedence USK/FSK, then IARC, then `*`. `unrated` is treated as 18. Badge and rating text are visible without clicking at the top of the product page and on store tiles, with the reasons directly next to them. A rating badge image is shown if available. Without a rating, no badge is shown; internally `unrated` continues to be treated as 18+. The labeling obligation for film and game platforms under § 14a JuSchG applies only from one million users in Germany; § 5 JMStV applies in addition. | §§ 14, 14a JuSchG, § 5 JMStV |
| Prices | Gross prices only, with currency and "inkl. MwSt." (VAT included); if `price_type: gross` is missing for consumer offers, no purchase | Preisangabenverordnung (Price Indication Ordinance) |
| Order | Button label "Zahlungspflichtig bestellen" ("order with obligation to pay"); otherwise no purchase | § 312j BGB |
| Withdrawal | Required checkbox for the expiry of the right of withdrawal for digital content; function "Vertrag widerrufen" ("withdraw from contract") → "Widerruf bestätigen" ("confirm withdrawal") in the order history, with an acknowledgment of receipt including date and time | § 356(5), § 356a BGB |
| Cancellation | Subscriptions: "Verträge hier kündigen" ("cancel contracts here") → confirmation page → "jetzt kündigen" ("cancel now"), immediate confirmation | § 312k BGB (applicability to a desktop client is open) |
| Reporting | "Report content" on every product page, via `reports` or the user contact. Mandatory only for stores that store third-party content (`legal.dsa.hosting`); otherwise a recommendation | Art. 16 DSA |
| Markets | User's country from the settings (default: region of the system language), no IP geolocation; hide items outside `markets` | – |

The profiles enforce only what the client displays and permits. Legal responsibility for the information remains with the server operator.

## B4.4 Further Profiles (Draft)

EU (base), FR, ES, IT, GB, US, CA, MX, JP, and RU (`risk_level: "high"`, excluded by default, [Section 6.3.2](06-catalog-and-layout.md#632-exclusion-lists-market-rules-and-demos)). Content, confidence levels, and sources are contained in the profile files and in [`docs/country-profiles.md`](../country-profiles.md).
