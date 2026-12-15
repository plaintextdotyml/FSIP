# fsip-auth

Sign-in to FSIP servers (A5) and storage of credentials (B2).

- `ServerSession` per server and account: `restore` (startup), `login` (system browser, loopback
  `http://127.0.0.1:{port}/callback`, PKCE S256, `resource`, `prompt=create` with `auth.registration`,
  `acr_values`/`max_age` for step-up), `access_token` (silent renewal 60 s before expiry, rotation),
  `auth_headers` (`Authorization: DPoP …` + DPoP proof with `ath`), `logout` (RFC 7009, then delete),
  `on_session_revoked`, `mark_expired`, `block` → states `SignedOut`, `SignedIn`, `Offline`,
  `Expired`, `Revoked`, `BlockedByPolicy` (B2).
- `discovery::discover`: the issuer must match exactly, all endpoints HTTPS, PKCE S256.
- `dpop::DpopKey`: ES256 (P-256), `thumbprint()` = `cnf.jkt` (RFC 7638), nonce retry.
- `store`: `KeyringStore` (Windows Credential Manager, macOS Keychain, Linux Secret Service);
  `os_store_or_memory` falls back to `MemoryStore` without Secret Service (no persistent sign-in).
- HTTP via the trait `http::AuthHttp` (`ReqwestHttp` with feature `http`), browser via `browser::BrowserOpener`.

Not implemented: `os_sso` (token exchange, Kerberos), `mtls`, `device_code`, `api_key`; the ID token signature
is not checked (the client does not use the ID token; the identity comes from `{me}/session`).
