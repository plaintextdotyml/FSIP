# Appendix B3. Expiry and Renewal

**Status:** Part B (client and ecosystem). Not part of the protocol; see [Appendix B1](appendix-b1-badges.md).

Everything that carries trust has an expiry date, so that a stolen or outdated key remains useful only for a limited time. The values are recommendations: the server sets them, and a policy can shorten them.

| What | Recommended duration | On expiry | Renewal |
| --- | --- | --- | --- |
| Access token | 5–15 minutes | Next request fails with 401 | Silently via refresh token |
| Refresh token | 30–90 days, sliding | State "Expired" | New sign-in |
| Session (`session_expires`) | Set by the server, for example 30 days; shorter for companies | State "Expired" | New sign-in |
| Entitlement list (`expires`) | 1 day | Client fetches a new list | Automatic |
| Offline key (`offline_until`) | 7–30 days | Installing, updating, and repairing protected content without a connection is no longer possible. Installed content still starts. | Go online once |
| `timestamp` | 1 day | No new downloads | Automatic: the server re-signs (with its own online key, [Section 14.6](14-administration.md#146-online-roles-on-the-server); otherwise `fsip renew` at the operator) |
| `snapshot` | 7 days | No new downloads | Automatic |
| `targets` | None of its own ([Section 6](06-catalog-and-layout.md)) | No new downloads | Server re-signs |
| `root` | 1 year | No new downloads; installed content remains usable | New root version, signed by the old and the new threshold |
| Attestation of a certification body | Set by the certification body, for example 1 year | Badge disappears | Have it re-checked |
| List of certification bodies and revocation lists | 7 days | No more certification badges | With the next client version, or through its publisher's distribution channel |
| TLS certificate of the server | According to the certificate authority; in the future 47 to 200 days | No connection | Responsibility of the server operator |

**Reminders for operators:** The reference server and `fsip-pack` should warn 14 days before `targets` and `root` expire. The client shows users nothing about this as long as everything is still valid.

**Clock:** Against which time expiry is checked is specified normatively in [Section 4.7, "Trusted Time"](04-discovery-and-trust.md#47-trusted-time).
