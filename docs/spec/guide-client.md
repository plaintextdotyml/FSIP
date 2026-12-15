# Part C. Building a Client

**Status:** Part C. Not part of the client–server protocol. The requirements in this part define what a client MUST support and comply with in order to call itself "FSIP-conforming".

The goal is an official reference client for everyone. Anyone who wishes can nevertheless write their own client, using the same libraries and subject to the same obligations.

## C1 Components

| Component | Task | Runs with |
| --- | --- | --- |
| UI | Server list, store pages, library, settings | User rights |
| Core | Protocol, chain of trust, sign-in, downloads, policy | User rights; keeps running in the background |
| Install helper | Executes only the installation steps that require administrator rights | Administrator rights; started only when needed |

- The UI never sees tokens or keys. It asks the core.
- The install helper is a separate, signed program. It accepts only steps from a release manifest whose signature it verifies again itself. It never accepts arbitrary commands or paths.
- The core may run without an open window, so that background updates work. The policy can disable this.

## C2 Security Obligations

A conforming client MUST:

1. Verify the chain of trust exactly as in [Section 4](04-discovery-and-trust.md), in the fixed order, and remain at the last verified state on any error.
2. Verify every chunk before unpacking and restrict paths as in [Section 7.2.3](07-releases-and-delivery.md#723-limits-and-paths).
3. Never execute code, HTML, or scripts from the server in its own process. It starts applications only on explicit instruction by the user or the policy.
4. Perform sign-in and payment only in the system browser.
5. Store tokens, refresh tokens, content keys, and data keys only in the OS keystore, with a separate DPoP key per server.
6. Observe the zone rule: a server from the Internet MUST NEVER direct the client to addresses in the local network or intranet. References to such addresses are blocked.
7. Place the operating-system policy above any statement of a server.
8. Obtain confirmation before the first start of an application from a server without a publisher attestation.
9. Never update itself at the instigation of, or with data from, a server in the server list. Updating the client itself is not part of FSIP ([C5](#c5-updating-the-client)).
10. Send telemetry only after consent, and never write tokens, keys, or personal data to log files.
11. Store data from areas separately per server and account: file lists, verified files, images, search index, conditional requests (ETag), recently viewed. Data of the public tree remains account-independent.
12. Store content keys per account.
13. Encrypt all data it stores for an account with a random key per server and account (authenticated encryption with at least 256 bits; each record bound to server, account, and its name). On sign-out, on `session.revoked`, on a rejected refresh token, and on an account switch, it MUST first delete this key and then the data. Names of area content MUST NOT appear in plaintext in the database, except in the library of installed items.
14. If a different `sub` signs in on the same server and the client does not maintain separate accounts, first handle all data of the previous account according to item 13.
15. In the state "Expired" and after `offline_until`, not display area content until it has been verified online again.
16. Retain the high-water marks (`revision`, snapshot and file versions) beyond sign-out, stored under a hash of server ID and `sub`.
17. Never query areas that are named neither by the timestamp nor by a verified pointer.
18. Not tell any server which other servers are registered or which items from other servers are installed, and not contact any server because of an operation on another server, except for `runtime.ref` ([Section 7.4](07-releases-and-delivery.md#74-installation-vocabulary)).
19. Treat FSIP links ([Section 4.4](04-discovery-and-trust.md#44-links-to-servers-and-items)) only as a request to open something: no action without confirmation, secrets from links only in memory, never a link as the return target of a sign-in or payment.
20. Display post titles and all texts from `feedback@1` only as text ([Section 6.6](06-catalog-and-layout.md#66-news-kind-feed), [Section 16](16-feedback.md)).

A conforming client SHOULD be able to start applications optionally in an operating-system sandbox (Windows AppContainer, macOS App Sandbox, Linux bubblewrap) and make this enforceable by policy.

## C3 Life Cycle of an Item

| State | What the client does |
| --- | --- |
| Not installed | Shows the product page; asks for the location on installation (suggestion from policy or default) |
| Downloading | Downloads chunks into a staging directory; resumes after interruption |
| Installed | Starts, moves, repairs, uninstalls on request |
| Update available | Shows changelog and size; downloads automatically depending on settings |
| Update ready | All new chunks are verified in staging; switch-over is pending |
| Switching over | Swaps atomically; keeps the old version until the first successful start |
| Running | No switch-over while the application is running |
| Update required | A mandatory or security update is available. Primary button "Update and start"; the reason is displayed |
| Access ended | Entitlement ended ([Section 8.2](08-entitlements-and-commerce.md#82-end-of-an-entitlement)). Starting and uninstalling possible, no updates; reason shown and, if applicable, "Uninstall" according to `on_revoke` |
| Updates paused | Signed out, sign-in expired, server removed, or background updates off. Starting possible |
| Damaged | Hash verification fails; repair downloads only the broken chunks again |

**Updates like on Steam**

1. The client learns from the timestamp or a live notification that a new release exists. At system startup it checks once immediately.
2. It downloads only the changed chunks into the staging directory, even while the application is running.
3. Switch-over happens only after the application has exited. The client knows which applications are running because it starts them itself and tracks the process. For applications started externally, it checks whether files in the installation directory are in use.
4. For `required` and `security`, it offers the update before the next start ([Section 7.1](07-releases-and-delivery.md#71-release-list)). For `required_by`, it reminds the user until the deadline and proceeds in the same way afterwards. There is no start block.
5. If the first start after an update fails, it offers to return to the old version.
6. The user can switch automatic updates on and off per item. Bandwidth, time window, and behavior on metered connections and battery power are set for the whole client ([C3a](#c3a-download-manager)). The policy can override this.

**Uninstalling:** The client reverts all installation steps, deletes the installation directory, and asks beforehand whether save games from `save_paths` should be kept or deleted.

**Managing components and add-ons:** The client MUST show the user which components and add-ons of an item are installed, and let the user install and remove each one individually, also after the initial installation. Changes run as a job through the download manager ([C3a](#c3a-download-manager)) with staging and atomic switch-over; the previous selection is retained like a previous version for rollback.

## C3a Download Manager

A conforming client MUST:

1. Run all downloads from all servers through a common manager that observes `delivery.max_parallel` per host and [Section 9.2](09-live-errors-diagnostics.md#92-load-and-retry).
2. Execute jobs triggered by the user before automatic jobs.
3. Persist jobs and their progress and resume them after a restart without downloading verified chunks again.
4. Check free storage before starting a job and, if it is insufficient, wait instead of retrying.
5. Be able to display the reason for every waiting job.

A conforming client SHOULD defer automatic jobs on metered connections and at low battery level, offer a bandwidth limit and a time window for automatic jobs, and make both configurable by policy.

States and wait reasons of the reference client (data contract, not protocol): `queued`, `active`, `paused`, `waiting` (with `wait_reason`: `window`, `metered`, `battery`, `running_app`, `backoff`, `rate_limited`, `maintenance`, `disk_space`, `needs_login`, `offline`, and `retry_at`), `verifying`, `ready`, `applying`, `done`, `failed`, `canceled`.

## C4 Libraries for Custom Clients

The reference implementation provides the core as standalone libraries. With them, anyone can build their own client or command-line tool without writing security logic themselves:

| Package (Rust) | Content |
| --- | --- |
| `fsip-protocol` | Data models, schemas, version negotiation |
| `fsip-trust` | Chain of trust, DSSE, signatures, trusted time |
| `fsip-auth` | Sign-in, DPoP, OS keystore |
| `fsip-delivery` | Snapshot synchronization, chunks, staging, repair |
| `fsip-install` | Installation vocabulary, install helper, uninstallation |
| `fsip-policy` | Reading and enforcing the policy |

The reference client uses these packages with Tauri: core in Rust, UI built from its own HTML in the system WebView (WebView2 on Windows, WKWebView on macOS, WebKitGTK on Linux). The server still delivers only JSON, never HTML. The packing tool and the reference server use the same packages. Libraries for other languages (for example C#) MAY follow later.

The conformance tests for clients include a test server that deliberately performs attacks: old timestamps, swapped chunks, paths containing `..`, foreign server IDs, references into the local network. A conforming client MUST reject all of them.

## C5 Updating the Client

1. Updating the client itself is not part of FSIP. A client is distributed and updated through the usual channels: the publisher's installer or download, package repositories (for example apt/dnf, winget, Homebrew), or device management and software distribution (MDM, Intune, Jamf, SCCM).
2. A server from the server list (store) MUST NEVER update the client and MUST NOT deliver a client program that would replace the client outside the usual installation channel. A client MUST reject any installation that would write into its own program directory.
3. A server MUST NOT require a specific client version from the client ([Section 4](04-discovery-and-trust.md)). `user_action: "update_client"` and an unknown profile in `requires` MAY only trigger a notice ("This server requires a newer version of the client"), without a download and without a link determined by the server.

## C6 Notifications

A conforming client that shows notifications MUST:

1. Build every notification from a known type and from verified or self-generated information. It MAY show server text only as the title of a signed post ([Section 6.6](06-catalog-and-layout.md#66-news-kind-feed)), truncated to 80 characters, cleaned of control, directional, and invisible format characters, and together with the verified name of the store. It MUST NOT show user texts.
2. Limit notifications from the `notify` field of a post:
   - system notifications are off by default;
   - per store at most one system notification in 24 hours and three in 7 days, only for `alert`, and only if the user has switched them on for this store;
   - posts of kind `sale` only after separate opt-in;
   - none for stores with an unconfirmed server ID;
   - many new posts from one store are combined into one entry.
3. Make notifications switchable off per store and per class (`security`, `updates`, `downloads`, `access`, `news`), except for security states in the client's list.
4. Direct links from notifications only to client views, never to addresses.
5. Not contact any server in order to generate a notification, except during the synchronization that takes place anyway, and not tell any server whether a notification was shown, read, or dismissed.
6. Store personal notifications like account data ([C2](#c2-security-obligations), item 13) and delete them when a server is removed.

Personal, typed notices from a server to an account (`notices@1`, `GET {me}/notices`) are specified in [Section 16.7](16-feedback.md#167-account-notices-notices1).
