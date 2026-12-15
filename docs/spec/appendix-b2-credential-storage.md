# Appendix B2. Storing Credentials in the Client

**Status:** Part B (client and ecosystem). Not part of the protocol; see [Appendix B1](appendix-b1-badges.md).

## B2.1 Storage

The client remembers, per server and per operating-system user, that someone is signed in. Secrets are stored only in the OS keystore. Personal data is stored in the local database only in encrypted form, with a key from the keystore.

| What | Where | Protection |
| --- | --- | --- |
| Refresh token | OS keystore | By the operating system, only for this user |
| DPoP key (one per server and account) | TPM, Secure Enclave, otherwise keystore | Non-exportable where the hardware supports it |
| Access token | Memory only | Never on disk |
| Content keys | Keystore, per account | Like the refresh token |
| Data key (one per server and account) | Keystore, local only | Like the refresh token |
| Session information, entitlements, orders, feeds, files and images from areas, search index of areas, recently viewed | Local database | Encrypted with the data key |
| Public cache | Local database | Not secret, signed |
| Root fingerprints, high-water marks, highest server time | Local database | Not secret. In managed mode, in a directory writable only by administrators |
| Library (name, icon, version, location, account hash) | Local database | Not encrypted, so that installed content remains usable without sign-in |

If no keystore is available, the client stores neither a persistent sign-in nor personal data on disk.

**Limitation:** The encryption protects copies of the database, other users of the computer, and remnants after sign-out. It does not protect against programs running with the rights of the same user.

## B2.2 Sign-In States

| State | When | What the client does |
| --- | --- | --- |
| Signed in | Refresh token present and most recently renewed successfully | Renews silently in the background shortly before the access token expires |
| Offline | Renewal fails due to the network | Uses the last entitlement list until `offline_until`; shows "offline" next to the server |
| Expired | The server rejects the refresh token, or `session_expires` has been reached | Deletes account data and keys as on revocation; shows "Sign-in expired" in the server list, the library, and on waiting downloads; asks for a new sign-in only after a user action. Public content continues to update. |
| Revoked | Event `session.revoked`, or sign-out | Deletes tokens, keys, and personal data of this server |
| Blocked by policy | Policy prohibits the server or the method | Shows the reason; sign-in is not possible |

## B2.3 After Sign-Out

Installed content remains on disk and usable. Content whose updates require sign-in shows "Updates paused – sign in". Save games remain untouched.

## B2.4 Accounts per Server

1. The protocol allows multiple accounts per server, each with its own tokens, its own DPoP key, and separately stored data.
2. The reference client maintains one account at a time per server and operating-system user. Switching accounts means signing out and signing in; the previous account's data is deleted in the process.
3. The library remembers, for each item, under which account (as a hash) it was installed. If the new account has no entitlement to it, the content remains usable but receives no updates.
