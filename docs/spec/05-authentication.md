# 5. Authentication and Session

Each server names its own sign-in methods. The client never transfers a sign-in from one server to another. Verification is always performed by the server; the client only passes tokens on.

## 5.1 Token Issuers

1. Every FSIP server with the profile `auth` has its own authorization server (`auth.issuer`). Only this authorization server issues tokens for the FSIP server.
2. The authorization server can be off-the-shelf software (for example Keycloak).
3. External providers such as Apple, Google, Microsoft Entra, or a university login are placed in front of the authorization server: it forwards the sign-in to them and then issues its own token. All tokens therefore carry the correct audience and binding, regardless of which provider is behind them.

## 5.2 Methods

| Method | Flow | Standard |
| --- | --- | --- |
| `none` | No sign-in | – |
| `oidc` | The system browser opens the sign-in page of the authorization server. Password, passkey, Apple, Google, or university login are possible there, depending on the server. Return via a loopback address | OAuth 2.0 Authorization Code (RFC 6749) with PKCE (RFC 7636), native apps per RFC 8252 |
| `os_sso` | The client obtains a token of the corporate identity provider from the operating system (Windows WAM, macOS Platform SSO) and exchanges it at the authorization server. On a corporate network without cloud: Kerberos at `{as}/negotiate/token` | Token Exchange (RFC 8693), SPNEGO (RFC 4559) |
| `mtls` | Certificate from the OS certificate store or from a smart card; the operating system asks for the PIN. The client uses it to obtain a token directly at the token endpoint | RFC 8705 |
| `device_code` | Code shown on the device, approval on a phone | RFC 8628 |
| `api_key` | Fixed key in a header, for machines only | – |

Passkeys are not a separate method. A native client cannot itself request passkeys for arbitrary third-party servers; passkeys are therefore used on the sign-in page in the system browser.

## 5.3 Client Registration

1. All FSIP clients are public clients with the fixed `client_id` `urn:fsip:client`.
2. The authorization server MUST accept them with the redirect URIs `http://127.0.0.1:{port}/callback` and `http://[::1]:{port}/callback` for any port (RFC 8252, Section 7.3).
3. The client MUST NOT use custom URI schemes such as `fsip://` for redirects, because other programs could intercept them.
4. Many identity products assign client IDs themselves. The server MAY therefore specify `auth.client_id` in the server manifest; the client then uses this value.
5. The server manifest also lists `auth.resource` (the exact value for the `resource` parameter) and `auth.scope` (default `openid fsip`).
6. If Kerberos is available, its URL is given in `auth.negotiate_endpoint`.

## 5.4 Smart Cards and Device Certificates

1. With `mtls`, the client uses `grant_type=client_credentials` at the token endpoint (RFC 8705). The subject of the certificate becomes `sub`.
2. The endpoints under `{me}` MUST then also use mTLS so that the binding can be verified.
3. If a server requires a managed device in addition to the person's sign-in, the server manifest contains `auth.device_binding: "mtls"`. The client then establishes the connection with the device certificate, and the person signs in over it with their own method.
4. Mandatory background updates use only the device certificate and do not require an inserted smart card.

## 5.5 Token Rules

1. With `oidc`, the client MUST use the system browser. The client MUST NOT use embedded browser windows for sign-in.
2. The client MUST specify the base URL of the FSIP server as `resource` (RFC 8707). The FSIP server MUST reject tokens whose audience (`aud`) does not name it.
3. The client MUST bind tokens via DPoP (RFC 9449) to a key that is used only for this one server. With `mtls`, the certificate provides the binding instead. The binding appears in the token as `cnf.jkt` (thumbprint per RFC 7638) or `cnf.x5t#S256` respectively.
4. All token responses follow RFC 6749, Section 5.1 (`access_token`, `token_type`, `expires_in`, `refresh_token`).
5. Access tokens SHOULD be valid for at most 15 minutes. Refresh tokens SHOULD be rotated on every renewal.
6. If an action requires stronger authentication, the server responds with `401`, the `WWW-Authenticate` header with `error="insufficient_user_authentication"` and `acr_values` or `max_age` (RFC 9470), and the error in the format of [Section 9.3](09-live-errors-diagnostics.md#93-error-format). The client restarts the sign-in with these values.
7. **Sign-out:** The client revokes the refresh token at the authorization server (RFC 7009) and then deletes the tokens, the DPoP key, the content keys, and all data stored for this account on this server ([Client guide, C2](guide-client.md#c2-security-obligations)). Installed content is not included and remains usable.
8. The client MUST NOT start a sign-in unless the root chain, the server manifest, and a non-expired timestamp have been verified. On the sign-in prompt, the client MUST display the server's domain, the confirmation status of the server ID, and the host of `auth.issuer`.
9. A session applies per server and is independent of which server the user interface is showing. The client MAY use it without an open store, but only for tasks related to installed content of this server: synchronizing the realm, renewing the entitlements head, obtaining keys and access grants, and synchronizing saved games.
10. The client MUST NOT start a sign-in that involves the user (system browser, device code, smart card PIN prompt) except after a user action; never from a background operation.
11. The client MUST send tokens only to `{me}`, to `{realms}` in mode `token`, and to the authorization server, never to `{pub}` or `{chunks}`.

## 5.6 Session Information

`GET {me}/session` returns information about the current session. Schema: [`session.schema.json`](../../schemas/session.schema.json).

```json
{"sub": "a8f3…", "display_name": "Alex Example",
 "groups": ["students", "dept-computer-science"],
 "auth_time": "2026-12-11T08:02:00Z", "acr": "urn:fsip:acr:mfa",
 "session_expires": "2027-01-10T08:02:00Z"}
```

1. `sub` SHOULD be pseudonymous per server, so that servers cannot link users across servers.
2. Account management (registration, password, student status) is the responsibility of the server and not part of FSIP.
3. If the server offers registration, it sets `auth.registration` to `true` in the server manifest. The client then displays "Create account" next to "Sign in" and starts the same sign-in in the system browser with the parameter `prompt=create` (OpenID Connect Initiating User Registration).
4. The client never displays account forms itself.
5. For account management, the client links only to `server.account_url` from the server manifest.
