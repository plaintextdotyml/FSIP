# Changelog

All notable changes to the reference implementation are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Changes to the protocol itself are listed in [docs/spec/changelog.md](docs/spec/changelog.md).

## [Unreleased]

## [0.1.0] - Initial public release

First public release of the specification draft and the reference implementation.
Implements **FSIP Draft 2027-01**. Not yet independently audited; not intended for
production payments.

### Specification

- English specification in `docs/spec/`: principles, profiles, trust model (TUF-style
  root chain, roles, delegations, secure time), static layout, delivery with
  content-defined chunking and deltas, entitlements and sign-in (OIDC, PKCE, DPoP),
  sale with or without a backend, install vocabulary, policy and zone rule, admin
  profile `admin@1`, store design profile `look@1`, country profiles `country@1`,
  legal information and reports.
- JSON schemas, examples and test vectors in `schemas/`.

### Reference implementation

- Core crates: `fsip-protocol`, `fsip-trust`, `fsip-delivery`, `fsip-policy`,
  `fsip-keyfile`, `fsip-inspect`, `fsip-auth`, `fsip-install`, `fsip-look`,
  `fsip-profiles`, `fsip-admin`.
- `fsip` CLI: create, pack, sign, publish, verify and push stores.
- `fsip-server` SDK and `fsip-serverd`: static and dynamic delivery, entitlements,
  orders, live notices; SQLite, Postgres, Redis and S3 backends; TLS with ACME,
  HTTP/2, metrics, service setup; Docker, load balancer templates and a Helm chart.
- FSIP client (Tauri 2): server list, catalog, store designs inside a protected client
  frame, library, downloads with resume and repair, updates, sign-in, policy.
- FSIP Studio (Tauri 2): create stores, edit product pages and page sections with live
  preview, pack releases, sign locally, set up servers over SSH, publish over `admin@1`.
- `libfsip` C library (`include/fsip.h`, pkg-config, CMake) and C examples.
- `fsip-conformance`: conformance checks for third-party servers.
- Setup, build and demo scripts for Linux, macOS and Windows.

### Notes for users of pre-release builds

- Script options are now English (`--skip-tests`, `--fresh`, `--check`, `--yes`, `--dir`, …); the former
  German options still work as aliases.
- The demo store content, item IDs (`org.example.handbook`, `org.example.lightplay`), project folder and demo
  passphrase changed. Run `scripts/demo.sh --fresh` once and remove the old demo store in the client.
- `fsip init` now defaults the store languages to English (`["en"]`).

[Unreleased]: https://github.com/plaintextdotyml/FSIP/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/plaintextdotyml/FSIP/releases/tag/v0.1.0
