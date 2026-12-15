# Security Policy

FSIP moves software, keys and payments between independent parties, so security reports
are taken seriously. Thank you for helping keep users and store operators safe.

## Supported versions

FSIP is a draft specification with a reference implementation that has **not yet had an
independent security audit**. Until 1.0, only the latest release and the `main` branch
receive security fixes.

| Version | Supported |
| --- | --- |
| `main` | yes |
| latest 0.x release | yes |
| older 0.x releases | no |

## Reporting a vulnerability

**Do not report security vulnerabilities through public issues, discussions or pull
requests.**

Report them privately through GitHub:

1. Open the repository's **Security** tab.
2. Click **Report a vulnerability** to create a private security advisory.
3. Describe the issue, the affected component and version or commit, and how to
   reproduce it. A proof of concept helps but is not required.

Only the maintainers can see the advisory. Please do not include real private keys,
passphrases, tokens or other people's personal data in a report.

## What happens next

- We acknowledge the report within **5 working days**.
- We confirm or reject the issue and share our assessment and a planned timeline within
  **14 days**.
- We develop a fix in the private advisory and may invite you to collaborate there.
- We publish the fix and the advisory (with a CVE where appropriate) and credit you,
  unless you prefer to stay anonymous.

### Coordinated disclosure

We follow a **90-day** disclosure timeline: we ask that you do not disclose the issue
publicly until a fix is released or 90 days have passed since the report, whichever comes
first. If a fix needs more time (for example a change to the specification that clients
and servers must adopt), we will explain why and agree on a new date with you. If an issue
is being actively exploited, we may publish earlier.

## Scope

In scope:

- the specification in `docs/spec/`: design flaws in the trust model (root chain, roles,
  delegations, secure time), delivery, entitlements, sign-in, admin profile, look profile,
  install vocabulary or policy that allow an attacker to break a stated guarantee;
- the reference implementation in this repository: all crates, the FSIP client,
  FSIP Studio, `fsip-serverd`, the `fsip` CLI, `libfsip` (C ABI), the deployment files in
  `deploy/` and the scripts in `scripts/`.

Examples of relevant issues: signature or hash verification bypasses, rollback or freeze
attacks, path traversal during install, escaping the protected client frame from store
designs, cross-store data leaks, token or DPoP replay, privilege escalation through the
install helper, memory safety issues in the C ABI.

Out of scope:

- third-party stores, servers or clients built on FSIP (report to their operators);
- vulnerabilities in dependencies that do not affect FSIP (report upstream; we track
  advisories through Dependabot);
- the development keys and demo passphrases shipped for tests and demos (they are public
  by design; see the README);
- missing hardening that the specification already marks as optional, unless you can
  show a concrete attack;
- denial of service that requires resources out of proportion to the effect.

## Security-relevant design notes

- The country profile index (`apps/client/core/profiles/index.dsse.json`) is signed with
  a **development key**. Its public key is embedded in `fsip_profiles::PUBLISHER_KEYS`
  (`crates/fsip-profiles/src/bundle.rs`). Anyone shipping a client must replace it with
  their own key; see [docs/country-profiles.md](docs/country-profiles.md#rotating-the-signing-key).
- Key files in `apps/studio/core/tests/fixtures/` and SSH keys in tests are test-only and
  must never be used for real stores.
