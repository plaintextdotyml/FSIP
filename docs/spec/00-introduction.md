# FSIP Specification: Introduction

**Federated Store Interface Protocol (FSIP)**

| | |
| --- | --- |
| Version | `2027-01` |
| Status | Draft 2027-01 |
| Authors | The FSIP Authors |
| License | Specification text: CC BY 4.0. Code and JSON Schemas: Apache License 2.0 |

## 0.1 Purpose

This specification defines the interfaces through which an FSIP client discovers, displays, downloads, installs, and updates content from any number of independent FSIP servers.

The protocol is called FSIP (Federated Store Interface Protocol). All identifiers use the prefix `fsip`.

FSIP is intended for any service that delivers content to users: application and game stores, media and documentation libraries, wikis, blogs, and courses. A single client talks to many servers. Each server can be a plain folder on static web hosting or a dynamic service with accounts, purchases, and live notifications.

## 0.2 Scope

The specification consists of four parts:

| Part | Content | Files |
| --- | --- | --- |
| Part A | The protocol itself: data formats, endpoints, trust model, and the rules that clients and servers follow | Sections 1 to 17 |
| Part B | The ecosystem around the protocol: badges, credential storage, expiry and renewal, country profiles | Appendices B1 to B4 |
| Part C | How a conforming client is built | [Client guide](guide-client.md) |
| Part D | How a conforming server is built | [Server guide](guide-server.md) |

The specification defines interfaces and data formats. It does not define how a server works internally.

Out of scope are, among others: account management on the server (registration forms, passwords, membership status), license allocation by external license servers, payment processing, and the update mechanism of clients themselves.

This specification is self-contained. Informative guides for implementers are in [guide-client.md](guide-client.md) and [guide-server.md](guide-server.md).

## 0.3 Decisions for this version

The following framework applies to version `2027-01`:

- **License:** The text of this specification is licensed under CC BY 4.0 ([`LICENSE-docs`](../../LICENSE-docs)). Code and JSON Schemas are licensed under the Apache License 2.0 ([`LICENSE`](../../LICENSE)).
- **Certification body:** The protocol only defines the format of attestations ([Section 11](11-extensions.md)). The specification publisher does not operate a certification body for now.
- **Reference implementation:** Written in Rust. The client uses Tauri and runs on Windows, macOS, and Linux. Android follows later. There is no iOS client.
- **Country profiles:** Eleven profiles in the `country@1` format are available as **drafts** (EU, DE, FR, ES, IT, GB, US, CA, MX, JP, RU), signed by the client publisher. They are not legal advice. The principle is "offered, not enforced" ([Appendix B4](appendix-b4-country-profiles.md)).

## 0.4 Conformance

The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD", "SHOULD NOT", "RECOMMENDED", "NOT RECOMMENDED", "MAY", and "OPTIONAL" in this document are to be interpreted as described in BCP 14 ([RFC 2119](https://www.rfc-editor.org/rfc/rfc2119) and [RFC 8174](https://www.rfc-editor.org/rfc/rfc8174)) when, and only when, they appear in all capitals, as shown here.

[Section 1.1](01-principles.md#11-requirement-keywords) states how FSIP applies these key words, in particular that an optional feature, once offered, MUST be implemented as described.

An implementation is conforming when it satisfies all requirements for its role (client or server) and for every profile it claims to support. [Section 2](02-profiles.md) defines profiles and the difference between a full client and a limited client.

Sections marked as examples, JSON examples, and notes are non-normative.

## 0.5 Versions and profiles at a glance

- **Specification version.** The specification carries a date as its version, for example `2027-01`. Each version is supported for at least 24 months. A server lists the versions it speaks in its server manifest, and the client selects the highest common version ([Section 4.1](04-discovery-and-trust.md#41-server-manifest)).
- **Profiles.** Functionality is grouped into profiles such as `core`, `auth`, `entitlements`, or `commerce`. A server implements only the profiles its offering needs. Only `core` is mandatory for every server ([Section 2](02-profiles.md)).
- **Modules.** Modules have their own versions, written as `<name>@<major>`, for example `commerce@1`.
- **Compatibility.** New fields are backward compatible. Removing a field or changing its meaning requires a new major version. Clients ignore unknown fields ([Section 1.3](01-principles.md#13-general-rules)).

## 0.6 Terminology

The following terms are used throughout this specification. Further terms are defined where they are introduced.

| Term | Meaning |
| --- | --- |
| Server | Provides content through the endpoints of [Section 3](03-endpoints.md). Can be fully static or have a backend. |
| Client | Discovers servers, displays content, downloads, verifies, and installs. It is the only user interface. |
| Item | A single piece of content offered by a server (an app, package, document, collection, feed, and so on), identified by a stable item ID. |
| Server manifest | The signed document at `/.well-known/fsip.json` that describes a server ([Section 4.1](04-discovery-and-trust.md#41-server-manifest)). |
| Server ID | The SHA-256 hash of the payload of a server's first root file. It never changes ([Section 4.3](04-discovery-and-trust.md#43-first-contact)). |
| Role | A signing role in the chain of trust (`root`, `targets`, `snapshot`, `timestamp`, `entitlements`), following The Update Framework. |
| Snapshot | The signed table of contents of a server: hash and version of every current `targets` file ([Section 6.1](06-catalog-and-layout.md#61-snapshot)). |
| Chunk | A content-addressed piece of a file that clients download and verify by its hash ([Section 7](07-releases-and-delivery.md)). |
| Entitlement | A signed statement that an account may view, download, or stream an item ([Section 8](08-entitlements-and-commerce.md)). |
| Realm | An area of a server whose files only signed-in accounts can retrieve. This version defines only the realm `members` ([Section 6.2](06-catalog-and-layout.md#62-members-realm-realms1)). |
| Policy | Configuration set by the device administrator. It takes precedence over any statement of a server. |
| Operator | The person or organization that runs a server. |
| Publisher | The person or organization that builds and releases an item. A publisher can hold delegated signing keys. |

## 0.7 Notation

- `{pub}`, `{me}`, `{chunks}`, `{realms}`, and `{as}` denote base URLs announced by the server ([Section 3](03-endpoints.md)).
- `{hash}` in a path denotes the lowercase hexadecimal SHA-256 of the delivered bytes.
- JSON examples are illustrative. They may contain comments (`// …`) and elisions (`…`) and are then not valid JSON. The JSON Schemas in [`schemas/`](../../schemas/) define the exact structure of each document.
- Section references such as "Section 4.4" refer to the files of this specification. Domain names use the reserved names `example.com`, `example.org`, and `.example`.

## 0.8 Document structure

| File | Content |
| --- | --- |
| [01-principles.md](01-principles.md) | Principles, roles, general rules, versioning |
| [02-profiles.md](02-profiles.md) | Profiles and typical combinations |
| [03-endpoints.md](03-endpoints.md) | Endpoint catalog |
| [04-discovery-and-trust.md](04-discovery-and-trust.md) | Server manifest, chain of trust, links, update order, timestamp, trusted time |
| [05-authentication.md](05-authentication.md) | Sign-in, tokens, session |
| [06-catalog-and-layout.md](06-catalog-and-layout.md) | Snapshot, realms, catalog, product pages, layout, designed pages, news, search |
| [07-releases-and-delivery.md](07-releases-and-delivery.md) | Releases, chunks, components, installation, mirrors, offline bundles |
| [08-entitlements-and-commerce.md](08-entitlements-and-commerce.md) | Entitlements, content keys, orders, subscriptions, redemption |
| [09-live-errors-diagnostics.md](09-live-errors-diagnostics.md) | Polling, live notifications, load and retry, errors, diagnostics |
| [10-legal-and-reports.md](10-legal-and-reports.md) to [17-access-areas-and-devices.md](17-access-areas-and-devices.md) | Legal information, extensions, mutual verification, clarifications, administration, store design, feedback, access areas |
| Appendices B1 to B4 | [Badges](appendix-b1-badges.md), [credential storage](appendix-b2-credential-storage.md), [expiry and renewal](appendix-b3-expiry-and-renewal.md), [country profiles](appendix-b4-country-profiles.md) |
| [guide-client.md](guide-client.md), [guide-server.md](guide-server.md) | Building a client (Part C) and a server (Part D) |
| [open-issues.md](open-issues.md) | Open issues of this version |
