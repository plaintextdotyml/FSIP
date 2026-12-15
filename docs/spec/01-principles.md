# 1. Principles

FSIP is a toolkit. The specification defines interfaces and data formats. It does not define how a server works internally. Requirements exist only where security or interoperability would otherwise break.

## 1.1 Requirement Keywords

The requirement keywords follow RFC 2119 and RFC 8174. They are binding only when written in capitals.

| Keyword | Meaning |
| --- | --- |
| MUST / MUST NOT | Without this, an implementation is not conforming. |
| SHOULD / SHOULD NOT | Deviation only for good reason and with understood consequences. |
| MAY | Freely selectable. An implementation that offers it MUST implement it as described. |

## 1.2 Roles

- **Server:** Provides content through the endpoints of [Section 3](03-endpoints.md). It can be fully static (files only) or have a backend.
- **Client:** Discovers servers, displays content, downloads, verifies, and installs. It is the only user interface.
- **Identity provider:** Performs sign-in. This can be the server itself or an external service (a university, a company, Apple, Google).
- **Payment service provider:** Accepts payments. This is never the client and never the specification publisher.

## 1.3 General Rules

1. The transport is HTTPS with TLS 1.3. A client MAY use plain HTTP only for `localhost` and private networks, and only if the policy allows it.
2. All metadata is JSON (RFC 8259) encoded in UTF-8. Servers SHOULD compress responses with Brotli, zstd, or gzip.
3. Timestamps use RFC 3339 in UTC. Languages are BCP 47 tags.
4. A client MUST ignore unknown fields. A client MUST treat unknown values in enumerations as "not supported" without aborting.
5. Every signed file is a DSSE envelope (Dead Simple Signing Envelope):
   1. The envelope contains the bytes of the JSON content unchanged, encoded in Base64, together with the signatures. Signatures therefore always cover bytes, never parsed JSON.
   2. The signature algorithm is Ed25519. The key ID is the SHA-256 of the raw 32 bytes of the public key, written as plain hex: 64 lowercase characters without a prefix.
   3. Each file type has a fixed `payloadType` of the form `application/vnd.fsip.<type>+json`. The types are: `server`, `root`, `timestamp`, `snapshot`, `catalog`, `item`, `releases`, `manifest`, `layout`, `strings`, `search-index`, `entitlements`, `keys`, `look`, `news`, `post`.
   4. Attestations ([Section 11](11-extensions.md)) instead carry the standard in-toto type `application/vnd.in-toto+json`.
   5. The client MUST verify the `payloadType` so that no file type can be substituted for another.
   6. In JSON, hashes are written as `sha256:` followed by 64 lowercase hex characters. In paths, only the hex characters are used.
6. An endpoint MUST NOT deliver HTML, scripts, or style sheets to the client that the client renders or executes.
7. Item identifiers are freely chosen by the server but MUST remain stable. Reverse DNS notation is RECOMMENDED (`com.example.tool`).

## 1.4 Versioning

- The specification carries a date as its version (`2027-01`).
- Each version is supported for at least 24 months.
- Modules have their own versions (`commerce@1`).
- New fields are backward compatible. Removing a field or changing its meaning requires a new major version.
