# Glossary

**Status:** Informative.

This glossary lists terms used throughout the FSIP specification, with short definitions and the section where each term is defined or mainly used. The normative definitions are in the referenced sections. The German term of the working draft is given in parentheses for reference.

| Term | Definition | See |
| --- | --- | --- |
| Access area (Zugangsbereich) | A sealed content tree (`spaces@1`) that is unlocked by a code on the server or by a link with a secret. | [17.3](17-access-areas-and-devices.md#173-spaces1-access-areas) |
| Access grant (Zugriffszeichen) | A short-lived permission to retrieve protected chunks, passed as the query parameter `fsip_grant`. Not to be confused with an access token. | [7](07-releases-and-delivery.md) |
| Access token | Short-lived OAuth token sent to `{me}` and `{realms}`; kept only in memory. | [5](05-authentication.md), [B2](appendix-b2-credential-storage.md) |
| Admin key (Admin-Schlüssel) | Ed25519 key pair of an administration tool; authorizes uploading and publishing, not signing content. | [14.2](14-administration.md#142-admin-keys-and-request-authentication) |
| Area (Bereich) | Collective term for non-public content trees: the `members` realm and access areas. | [17](17-access-areas-and-devices.md) |
| Area pointer (Zeiger) | Short-lived signed file (`realm-pointer`, `space-pointer`, role `timestamp`) that names the current root of an area. | [14.6](14-administration.md#146-online-roles-on-the-server), [17](17-access-areas-and-devices.md) |
| Attestation (Nachweis) | DSSE envelope with an in-toto Statement asserting a property of a server or release (`domain`, `publisher`, `content-scan`, `manual-review`). | [11.1.3](11-extensions.md#1113-attestations-attestations) |
| Audit log (Prüfprotokoll) | Hash-chained log of all requests under `{admin}`. | [14.7](14-administration.md#147-audit-log) |
| Badge | Visual mark in the client derived only from verified signatures (for example "Publisher confirmed"). | [B1](appendix-b1-badges.md) |
| Base URL (Basisadresse) | Announced URL prefix for a group of endpoints: `{pub}`, `{me}`, `{chunks}`, `{realms}`, `{as}`, `{device}`, `{admin}`. | [3.1](03-endpoints.md#31-base-urls), [14.1](14-administration.md#141-base-url-and-visibility) |
| Bucket (Fach) | Slot in the snapshot tree into which a logical name is hashed. | [6.1](06-catalog-and-layout.md#61-snapshot), [13.1](13-clarifications.md#131-protocol-clarifications) |
| Certification body (Prüfstelle) | Organization that issues attestations; trusted only through the client's list or the policy. | [B1](appendix-b1-badges.md) |
| Chain of trust (Vertrauenskette) | Sequence of signed metadata (root, timestamp, snapshot, targets) following The Update Framework. | [4.2](04-discovery-and-trust.md#42-chain-of-trust) |
| Checker (Prüfer, `fsip-look`) | Shared validator for looks, used by client, CLI, Studio, and server. | [15.8](15-store-design.md#158-checking-before-publication) |
| Chunk (Datenstück) | Content-addressed, optionally encrypted piece of file data, verified by its hash. | [7.2.2](07-releases-and-delivery.md#722-chunks) |
| Client publisher (Herausgeber des Clients) | Organization that builds and distributes a client, including its lists of certification bodies and country profiles. | [B1](appendix-b1-badges.md), [B4](appendix-b4-country-profiles.md) |
| Conformance seal (Prüfsiegel) | Badge based on an attestation from a recognized certification body. | [B1](appendix-b1-badges.md) |
| Content key (Inhaltsschlüssel) | Key that decrypts the chunks of a protected item; released only for a valid entitlement. | [8.3](08-entitlements-and-commerce.md#83-content-keys) |
| Core (Kern) | The client component that implements protocol, trust, sign-in, downloads, and policy. | [C1](guide-client.md#c1-components) |
| Correction ladder (Korrekturleiter) | Fixed order of contrast corrections: shift lightness, black/white, scrim, opaque plate. | [15.5](15-store-design.md#155-client-obligations) |
| Country profile (Länderprofil) | Signed file of the client publisher describing which information a client displays and, when activated, enforces for users in a country. Not legal advice. | [B4](appendix-b4-country-profiles.md) |
| Data key (Datenschlüssel) | Random key per server and account with which the client encrypts stored account data. | [B2](appendix-b2-credential-storage.md), [C2](guide-client.md#c2-security-obligations) |
| Download manager (Download-Verwaltung) | Client component that runs all download jobs of all servers. | [C3a](guide-client.md#c3a-download-manager) |
| DSSE | Dead Simple Signing Envelope; the signature format of every signed FSIP file. | [1.3](01-principles.md#13-general-rules) |
| Entitlement (Berechtigung, Recht) | Signed statement that an account (or device) may view, download, or stream an item. | [8.1](08-entitlements-and-commerce.md#81-entitlements) |
| Entitlements head (Kopf) | The head of the entitlement list, carrying for example `revision` and `notices_seq`. | [8.1.1](08-entitlements-and-commerce.md#811-head-fields) |
| Epoch (Epoche) | Key generation of an access area; rotating the key starts a new epoch. | [17.3](17-access-areas-and-devices.md#173-spaces1-access-areas) |
| Feedback (Rückmeldungen) | Optional profile `feedback@1` for ratings (level 1) and user texts (level 2). | [16](16-feedback.md) |
| Frame (Rahmen) | Everything the client draws in its own colors and fonts around and above the stage; never styled by a look. | [15.1](15-store-design.md#151-terms) |
| Holder (Halter) | The party that holds an entitlement: an account or a device (`device:<jkt>`). | [17.4](17-access-areas-and-devices.md#174-device1-per-device-entitlements) |
| Install helper (Installationshelfer) | Separate signed client program that executes only the installation steps requiring administrator rights. | [C1](guide-client.md#c1-components) |
| Item (Inhalt) | A single piece of content offered by a server, identified by a stable item ID. | [0.6](00-introduction.md#06-terminology) |
| Leak check (Leck-Prüfung) | Check by tools before publishing that nothing about non-public content appears in public files. | [17.1](17-access-areas-and-devices.md#171-principle) |
| Limited client (eingeschränkter Client) | A client that implements fewer than all profiles and says so. | [2.4](02-profiles.md#24-full-and-limited-clients) |
| Locator (Ortsschlüssel) | Identifier of a link file, derived from the link secret via HKDF; does not reveal the secret. | [17.3.1](17-access-areas-and-devices.md#1731-access-levels) |
| Look | A store's design document (`look@1`), describing appearance with data from fixed lists. | [15](15-store-design.md) |
| Members realm (Bereich `members`) | Content tree visible only to signed-in accounts (`realms@1`). | [6.2](06-catalog-and-layout.md#62-members-realm-realms1), [17.2](17-access-areas-and-devices.md#172-realms1-the-members-realm) |
| Module (Modul) | A separately versioned part of the specification, written `<name>@<major>`. | [11.2](11-extensions.md#112-separately-versioned-modules) |
| Nine-slice image (Neun-Teile-Bild) | Fill whose corners stay fixed while edges and center stretch or tile, like CSS `border-image`. | [15.4.1](15-store-design.md#1541-nine-slice-image) |
| Notice (Hinweis, `notices@1`) | Typed message from a server to an account; the client builds the text. | [16.7](16-feedback.md#167-account-notices-notices1) |
| Online role (Online-Rolle) | Signing role whose key may reside on the server: `timestamp` and `snapshot`. | [4.2.1](04-discovery-and-trust.md#421-online-roles), [14.6](14-administration.md#146-online-roles-on-the-server) |
| Operator (Betreiber) | The person or organization that runs a server. | [0.6](00-introduction.md#06-terminology) |
| Pairing code (Kopplungscode) | Single-use code with which a new admin key is registered on a server. | [14.2](14-administration.md#142-admin-keys-and-request-authentication) |
| Policy | Configuration set by the device administrator; takes precedence over any statement of a server. | [13.1](13-clarifications.md#131-protocol-clarifications) |
| Product page (Produktseite) | The full description of an item, as opposed to the short catalog entry. | [6.3](06-catalog-and-layout.md#63-catalog-entries-and-product-pages) |
| Profile (Profil) | A group of functionality a server can offer, such as `core`, `auth`, or `look`. | [2](02-profiles.md) |
| Protected element (Schutzelement) | Client control or mandatory disclosure on the stage, drawn on a protection plate. | [15.1](15-store-design.md#151-terms) |
| Protection plate (Schutzplatte) | Client-computed backing surface under a protected element that guarantees contrast. | [15.5](15-store-design.md#155-client-obligations) |
| Publisher (Herausgeber) | The person or organization that builds and releases an item; may hold delegated signing keys. | [0.6](00-introduction.md#06-terminology) |
| Redemption code (Einlösecode) | Code that grants an entitlement when redeemed. | [8.8](08-entitlements-and-commerce.md#88-redemption) |
| Release manifest | Signed description of a release: files, chunks, components, and installation steps. | [7.2](07-releases-and-delivery.md#72-release-manifest) |
| Report (Meldung) | Notice of allegedly illegal content submitted through the `reports` profile. | [10.6](10-legal-and-reports.md#106-reports-profile-reports) |
| Resolved look (aufgelöster Look) | Output of the checker: only verified values, rendered by the UI without further evaluation. | [15.1](15-store-design.md#151-terms) |
| Root (Root-Datei) | The root metadata file that defines the keys and thresholds of all roles. | [4.2.2](04-discovery-and-trust.md#422-root-file) |
| Sealed (versiegelt) | Encrypted with AES-256-GCM under an access area's epoch key and stored under `{pub}/sealed/`. | [17.3](17-access-areas-and-devices.md#173-spaces1-access-areas) |
| Server ID | SHA-256 hash of the payload of a server's first root file; never changes. | [0.6](00-introduction.md#06-terminology) |
| Server manifest | The signed document at `/.well-known/fsip.json` that describes a server. | [4.1](04-discovery-and-trust.md#41-server-manifest) |
| Slot | A named save-game unit in `cloud_saves@1`, consisting of a manifest and chunks. | [11.4](11-extensions.md#114-module-cloud_saves1) |
| Snapshot | The signed table of contents of a server: hash and version of every current `targets` file. | [6.1](06-catalog-and-layout.md#61-snapshot) |
| Stage (Bühne) | The area below the frame bar in which a look takes effect. | [15.1](15-store-design.md#151-terms) |
| Staging directory (Staging-Ordner) | Directory in which the client collects verified chunks before switching over. | [C3](guide-client.md#c3-life-cycle-of-an-item) |
| Timestamp | Short-lived signed file that names the current snapshot and guarantees freshness. | [4.6](04-discovery-and-trust.md#46-timestamp) |
| Trusted time (gesicherte Zeit) | The time against which the client checks expiry, protected against clock rollback. | [4.7](04-discovery-and-trust.md#47-trusted-time) |
| Variant (Variante) | Time-controlled change to a look (seasonal look), applied as a JSON Merge Patch. | [15.3](15-store-design.md#153-building-blocks-of-the-look-summary) |
| Zone rule (Zonenregel) | A server from the Internet must never direct the client to addresses in the local network or intranet. | [C2](guide-client.md#c2-security-obligations) |
