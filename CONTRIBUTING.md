# Contributing to FSIP

Thank you for your interest in FSIP. This repository contains two things that evolve
together:

- the **specification** of the Federated Store Interface Protocol (`docs/spec/`), and
- the **reference implementation** (Rust crates, the FSIP client, FSIP Studio,
  `fsip-serverd`, the `fsip` CLI and the C library `libfsip`).

Contributions to both are welcome: bug reports, fixes, tests, documentation, translations,
conformance tests and proposals for protocol changes.

By participating you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).
Security problems are **not** reported through issues; see [SECURITY.md](SECURITY.md).

## Development setup

Requirements:

- Rust stable (the version is pinned by `rust-toolchain.toml`; minimum supported Rust
  version is 1.85). No Node.js is needed: the UIs are plain HTML, CSS and JavaScript
  modules without a build step.
- For the desktop apps (Tauri 2): WebKitGTK 4.1 and the usual Tauri system packages on
  Linux, Xcode Command Line Tools on macOS, MSVC Build Tools and WebView2 on Windows.

The setup scripts check your system and ask before installing anything
(`--check` installs nothing, `--yes` confirms everything):

```sh
./scripts/setup-linux.sh        # Debian/Ubuntu, Fedora, Arch
./scripts/setup-macos.sh
.\scripts\setup-windows.ps1     # PowerShell
```

Then build and run the demo:

```sh
./scripts/build.sh              # workspace, tests, desktop bundles
./scripts/demo.sh               # demo store + fsip-serverd + client
```

## Before you open a pull request

Run the same checks as CI:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -j2 -- -D warnings
cargo test -j2 --workspace
./scripts/check-ui-strings.sh
```

Notes:

- `-j2` keeps memory use reasonable; the workspace is large.
- Tests that need external services (Postgres, Redis, S3) only run when
  `FSIP_TEST_POSTGRES_URL`, `FSIP_TEST_REDIS_URL` or `FSIP_TEST_S3_ENDPOINT` are set.
- The workspace forbids `unsafe` outside `fsip-ffi` and denies `unwrap`, `expect` and
  `panic!` in non-test code. Return errors instead.
- Every user-facing string in the UIs lives in the i18n tables
  (`apps/*/ui/i18n/*.js`, `apps/shared-ui/shared/i18n`); `check-ui-strings.sh`
  enforces this. Follow [docs/ui-copy.md](docs/ui-copy.md) for wording.
- Code comments, documentation, commit messages and issues are written in English.

## Commit style

- One logical change per commit. Keep refactorings separate from behaviour changes.
- Subject line in the imperative mood, at most about 72 characters, optionally with a
  scope prefix: `client: retry chunk downloads on 503`, `spec: clarify timestamp expiry`.
- Explain *why* in the body when it is not obvious. Reference issues as `Fixes #123`.
- Update tests and documentation in the same pull request.

## Developer Certificate of Origin (DCO)

All commits must be signed off. By adding a `Signed-off-by` line you certify the
[Developer Certificate of Origin 1.1](https://developercertificate.org/): that you wrote
the change or otherwise have the right to submit it under the project's licences.

```sh
git commit -s -m "delivery: verify chunk length before decrypting"
```

This adds a line such as:

```text
Signed-off-by: Jane Doe <jane@example.org>
```

Use your real name or a consistent public identity. Pull requests with commits that are
not signed off cannot be merged.

## Licensing of contributions

Unless you state otherwise, contributions are accepted under the licences of the files
they change:

- code, scripts and JSON schemas: [Apache License 2.0](LICENSE) (section 5),
- specification and documentation: [CC BY 4.0](LICENSE-docs).

## Changing the specification

The specification in `docs/spec/` is normative. Changes follow a lightweight process:

1. **Proposal issue.** Open an issue with the "Specification change" template. Describe
   the problem, the proposed change, compatibility impact (wire format, signed metadata,
   existing clients and servers) and security considerations. Small editorial fixes
   (typos, broken links, clarifications that do not change behaviour) can skip this step.
2. **Discussion.** Maintainers label the proposal and discuss it in the issue. Larger
   changes may need a prototype in the reference implementation first.
3. **Pull request.** Change the relevant files in `docs/spec/` and add an entry to
   [`docs/spec/changelog.md`](docs/spec/changelog.md) with the change identifier, a
   one-line summary and the affected sections. If the change affects behaviour, the
   same pull request (or a linked one) updates the reference implementation, the JSON
   schemas in `schemas/` and the conformance tests.
4. **Review and merge.** At least one maintainer who did not author the change must
   approve. Normative changes are released with the next draft version
   (see [GOVERNANCE.md](GOVERNANCE.md)).

### Normative language

The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD",
"SHOULD NOT", "RECOMMENDED", "NOT RECOMMENDED", "MAY" and "OPTIONAL" in the
specification are to be interpreted as described in
[BCP 14](https://www.rfc-editor.org/info/bcp14) ([RFC 2119], [RFC 8174]) when, and only
when, they appear in all capitals. Use them deliberately: every MUST should be testable,
ideally by a conformance test.

Extensions that are not (yet) part of the specification use the `x-` namespace
(see [GOVERNANCE.md](GOVERNANCE.md#extensions)).

[RFC 2119]: https://www.rfc-editor.org/rfc/rfc2119
[RFC 8174]: https://www.rfc-editor.org/rfc/rfc8174

## Reporting bugs and requesting features

Use the issue templates. For bugs, include the component (client, Studio, server, CLI,
C library, specification), the version or commit, your operating system and the steps
to reproduce. Never attach private keys, passphrases, access tokens or personal data.

## Questions

Open a discussion or an issue labelled `question`.
