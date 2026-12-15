# 2. Profiles

A server implements only the profiles its offering needs. It lists them in the server manifest under `profiles`. Only `core` is mandatory for every server.

## 2.1 Profile Catalog

| Profile | Purpose | Prerequisite | Possible on a static server |
| --- | --- | --- | --- |
| `core` | Server description, catalog, releases, chunks, status | – | Yes |
| `auth` | Sign-in for non-public content | `core` | No, requires an authorization server and a backend |
| `entitlements` | Who may download, view, or stream what | `auth` | No |
| `realms` | Catalog and product pages for signed-in accounts only (in this version only the realm `members`, [Section 17](17-access-areas-and-devices.md)) | `auth` | Files yes, access control no |
| `commerce` | Offers, orders, withdrawal | `entitlements` | No |
| `redeem` | Redeeming license keys and vouchers | `entitlements` | No |
| `feedback` | User ratings ([Section 16](16-feedback.md)). Level 1: ratings without text. Level 2: texts and moderation | `auth` | No |
| `notices` | Account notices ([Section 16](16-feedback.md)) | `auth` | No |
| `spaces` | Access areas ([Section 17](17-access-areas-and-devices.md)) | `core`; level "server" additionally requires `redeem` | Level "static" yes |
| `device` | Per-device entitlements ([Section 17](17-access-areas-and-devices.md)) | `redeem` | No |
| `feeds` | Personal lists such as "For your courses" (not news; for news see [Section 6.6](06-catalog-and-layout.md#66-news-kind-feed)) | `auth` | No |
| `search` | Server-side search instead of a local index | `core` | No |
| `changes` | Retrieving only the changes since a given version | `core` | No |
| `live` | Live notifications via Server-Sent Events | `core` | No |
| `health` | Detailed status of individual services | `core` | No |
| `reports` | Reporting content (legal violations) | `core` | No |
| `cloud_saves` | Synchronizing saved games and settings | `auth` | No |
| `telemetry` | Crash reports and metrics after consent | `core` | No |
| `admin` | Administration: uploading signed files, publishing, managing accounts and reports ([Section 14](14-administration.md)). Never listed in the server manifest | `core` | No |
| `look` | Store design: colors, surfaces, typography, tiles, media, motion ([Section 15](15-store-design.md)). Only under `profiles`, never under `requires` | `core` | Yes |

## 2.2 Typical Combinations

| Provider | Profiles |
| --- | --- |
| Independent developer, free | `core` |
| Independent developer, paid | `core`, `auth`, `entitlements`, `commerce`, `redeem` |
| University | `core`, `auth`, `entitlements`, `feeds`, `search` |
| Company | `core`, `auth`, `entitlements`, `live`, `health` |
| Large platform | All, with `telemetry` as needed |

## 2.3 Profile Support

1. A provider that offers third-party content in the EU is legally required to operate a notice procedure and therefore SHOULD implement `reports` (see [Section 10](10-legal-and-reports.md)).
2. A client MUST understand `core`. A client MAY support any other profile.
3. If a server lists a profile under `requires` that the client does not know, the client displays the server as "not supported".
4. If a server lists such a profile only under `profiles`, the client simply hides the corresponding features.

## 2.4 Full and Limited Clients

1. A full FSIP client supports all profiles of this specification. Profiles are optional only for stores (servers).
2. `x-` extensions are never required.
3. A client that does not implement all profiles is a limited client and states this.
4. The reference implementation is a full client. Profiles not yet implemented are listed in its documentation under "Limitations".
