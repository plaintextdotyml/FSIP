# FSIP Specification

**Federated Store Interface Protocol**

| | |
| --- | --- |
| Version | `2027-01` |
| Status | Draft 2027-01 |
| Authors | The FSIP Authors |
| Changes | [Changelog](changelog.md) |
| Schemas | [`schemas/`](../../schemas/) |

## Abstract

FSIP is an open protocol between clients and independent content servers ("stores"). It defines how a client discovers a server, establishes trust in it, displays its catalog, signs in, obtains entitlements, and downloads, verifies, installs, and updates content. FSIP is designed for any service that delivers content to users: application and game stores, media and documentation libraries, wikis, blogs, and courses. A server can be a plain folder on static web hosting or a dynamic service with accounts, purchases, and live notifications. Security rests on signed metadata following The Update Framework (TUF), content-addressed chunks, and a client that never executes code delivered by a server.

## Status of This Document

This is a draft. Interfaces and data formats may still change before the version is finalized; see [Open Issues](open-issues.md). Implementers should expect changes and track the [changelog](changelog.md).

This English text is the normative version of the specification. The German working draft ([`docs/de/spec-snapshot.md`](../de/spec-snapshot.md)) is kept for reference only.

## Conventions

The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD", "SHOULD NOT", "RECOMMENDED", "NOT RECOMMENDED", "MAY", and "OPTIONAL" are to be interpreted as described in BCP 14 ([RFC 2119](https://www.rfc-editor.org/rfc/rfc2119), [RFC 8174](https://www.rfc-editor.org/rfc/rfc8174)) when, and only when, they appear in all capitals. See [Section 1.1](01-principles.md#11-requirement-keywords).

Examples, JSON samples, and notes are non-normative unless stated otherwise.

## Table of Contents

The **Status** column states whether a document is normative (part of the protocol), a requirement for conformance claims outside the protocol, or informative.

### Part A: Protocol

| Section | Document | Status |
| --- | --- | --- |
| 0 | [Introduction](00-introduction.md) | Informative |
| 1 | [Principles](01-principles.md) | Normative |
| 2 | [Profiles](02-profiles.md) | Normative |
| 3 | [Endpoint Catalog](03-endpoints.md) | Normative |
| 4 | [Discovery and Trust](04-discovery-and-trust.md) | Normative |
| 5 | [Authentication and Session](05-authentication.md) | Normative |
| 6 | [Catalog and Layout](06-catalog-and-layout.md) | Normative |
| 7 | [Releases, Chunks, and Installation](07-releases-and-delivery.md) | Normative |
| 8 | [Entitlements and Orders](08-entitlements-and-commerce.md) | Normative |
| 9 | [Live Notifications, Errors, and Diagnostics](09-live-errors-diagnostics.md) | Normative |
| 10 | [Legal Information and Reports](10-legal-and-reports.md) | Normative |
| 11 | [Extensions](11-extensions.md) (including `cloud_saves@1`) | Normative |
| 12 | [Mutual Verification of Client and Server](12-mutual-verification.md) | Normative |
| 13 | [Clarifications from the Reference Implementation](13-clarifications.md) | Normative |
| 14 | [Administration (`admin@1`)](14-administration.md) | Normative (optional module) |
| 15 | [Store Design (`look@1`)](15-store-design.md), with appendices `fx@1` and `fonts@1` | Normative (optional profile) |
| 16 | [User Feedback (`feedback@1`)](16-feedback.md), including `notices@1` | Normative (optional profile) |
| 17 | [Access Areas, the `members` Realm, and Per-Device Entitlements](17-access-areas-and-devices.md) | Normative (optional profiles) |

### Part B: Client and Ecosystem

Part B is not part of the protocol. It describes how the reference client and its ecosystem handle the data from Part A. Requirement keywords in Part B apply to clients and tools that adopt it.

| Appendix | Document | Status |
| --- | --- | --- |
| B1 | [Conformance Seals and Badges](appendix-b1-badges.md) | Part B |
| B2 | [Storing Credentials in the Client](appendix-b2-credential-storage.md) | Part B |
| B3 | [Expiry and Renewal](appendix-b3-expiry-and-renewal.md) | Part B |
| B4 | [Country Profiles](appendix-b4-country-profiles.md) (draft, not legal advice) | Part B |

### Parts C and D: Implementation Guides

| Part | Document | Status |
| --- | --- | --- |
| C | [Building a Client](guide-client.md) | Conformance requirements for clients (not part of the wire protocol) |
| D | [Building a Server](guide-server.md) | Informative, except the security obligations in D2 and D3, which apply to every conforming server |

### Supporting Documents

| Document | Status |
| --- | --- |
| [Glossary](glossary.md) | Informative |
| [Open Issues](open-issues.md) | Informative |
| [Changelog](changelog.md) | Informative |

## Versioning and Change Policy

1. **Specification versions** are dates (for example `2027-01`). Each version is supported for at least 24 months. A server lists the versions it speaks in its server manifest; the client selects the highest common version ([Section 4.1](04-discovery-and-trust.md#41-server-manifest)).
2. **Modules and profiles** have their own major versions, written as `<name>@<major>` (for example `admin@1`, `look@1`).
3. **Compatibility:** New fields are backward compatible, and clients ignore unknown fields. Removing a field or changing its meaning requires a new major version ([Section 1.4](01-principles.md#14-versioning)).
4. **New profiles, item kinds, and building blocks** are added only through this specification, after a public change proposal. Until then, experiments use `x-` names ([Section 11.1.2](11-extensions.md#1112-new-profiles-item-kinds-and-building-blocks)).
5. **Change identifiers:** Every change to a draft receives an identifier of the form `2027-01-<letter>` (for example `2027-01-H`). The [changelog](changelog.md) lists all changes of this version, grouped by identifier, with links to the affected sections.

## JSON Schemas

The JSON Schemas in [`schemas/`](../../schemas/) define the exact structure of the documents and request and response bodies. Completing the schemas for every file and endpoint is tracked in [Open Issues](open-issues.md).

## License

The text of this specification is licensed under the Creative Commons Attribution 4.0 International License (CC BY 4.0); see [`LICENSE-docs`](../../LICENSE-docs). Source code, scripts, and JSON Schemas in this repository are licensed separately; see [`LICENSE`](../../LICENSE).
