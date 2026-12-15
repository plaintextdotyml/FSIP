# FSIP: Federated Store Interface Protocol

**An open protocol and reference implementation that lets anyone run their own store for apps, games,
media and documents, and lets users reach all of them with one client.**

[![CI](https://github.com/plaintextdotyml/FSIP/actions/workflows/ci.yml/badge.svg)](https://github.com/plaintextdotyml/FSIP/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/code-Apache--2.0-blue.svg)](LICENSE)
[![Docs: CC BY 4.0](https://img.shields.io/badge/spec%20%26%20docs-CC%20BY%204.0-lightgrey.svg)](LICENSE-docs)
[![Spec: Draft 2027-01](https://img.shields.io/badge/spec-Draft%202027--01-orange.svg)](docs/spec/README.md)

## What is FSIP?

Today every store builds its own launcher: one for each game platform, one for each media service, one for each
company's internal software catalog. Users juggle many clients, and small publishers, universities or
companies who want their own store have to build the whole stack themselves or hand their content to a large
platform.

FSIP separates the **store** from the **client**, the way the web separates websites from browsers, or the way
anyone can host a Minecraft server that every player's client can join. Any indie developer, university, club
or company can host a store; users add it to one client by its address and install, update and launch content
from all their stores in one place. Nobody needs permission from a central party.

FSIP defines how a client discovers a store, establishes trust in it, shows its catalog, signs in, obtains
entitlements, and downloads, verifies, installs and updates content. It is meant for anything that delivers
content to users: app and game stores, media and documentation libraries, wikis, blogs and courses.

## Key properties

- **No central authority.** All metadata is signed (DSSE, Ed25519) in a versioned root chain modelled on
  [The Update Framework](https://theupdateframework.io/). A store's identity is its **server ID**, the hash of its
  first root. Roles (`targets`, `snapshot`, `timestamp`, `entitlements`) and delegations to publishers limit the
  damage of a stolen key.
- **Static first.** Catalog, product pages, releases and chunks are content-addressed and cacheable.
  `fsip publish` produces a folder that any web server or CDN can serve; a dynamic server is only needed for
  accounts, purchases and live notices.
- **Efficient updates.** Files are split with content-defined chunking; an update only downloads new chunks,
  across versions and platforms.
- **Selling with or without a backend.** Licence keys embedded in the manifest, or accounts with OpenID Connect,
  DPoP-bound tokens and signed entitlements.
- **Finders keepers.** Installed content stays usable. Servers enforce entitlements at delivery time (keys, access
  grants); clients never block launching software the user already has.
- **Secure by default.** Admin policies for organisations, a zone rule (internet servers cannot point into the
  local network), no HTML or JavaScript from servers in the client UI, and installation steps only from a fixed,
  verifiable vocabulary.
- **Store designs within a protected frame.** With the `look@1` profile a store can style its pages (colours,
  fonts, layouts, effects, media), while the client's frame, buttons, prices, age ratings and security indicators
  stay under the client's control and cannot be imitated.

## Architecture

```text
                 publisher's machine                         any web host / server                user's machine
  ┌───────────────────────────────────────┐         ┌──────────────────────────────┐      ┌─────────────────────────┐
  │  build folder                         │         │  static folder or CDN        │      │  FSIP client            │
  │      │                                │ publish │   .well-known/fsip.json      │HTTPS │   fsip-client-core      │
  │      ▼                                │────────▶│   fsip/pub/  (signed JSON)   │◀─────│   verifies every file   │
  │  fsip CLI  or  FSIP Studio            │         │   fsip/chunks/ (content-     │      │   against the root chain│
  │  (signs locally, keys never leave)    │ admin@1 │    addressed, cacheable)     │      │   installs, updates,    │
  │                                       │────────▶│  fsip-serverd (optional):    │      │   launches              │
  └───────────────────────────────────────┘         │   accounts, orders, live     │      └─────────────────────────┘
                                                    └──────────────────────────────┘
```

Signing happens only on the publisher's machine. A server stores and serves signed files and may at most renew
the timestamp with its own online key, so a compromised server cannot publish anything in the operator's name.

## Repository layout

| Path | Contents |
| --- | --- |
| [`docs/spec/`](docs/spec/README.md) | The FSIP specification (normative) |
| `crates/fsip-protocol` | Data model of all files and messages, tolerant enums, hashes, version negotiation |
| `crates/fsip-trust` | DSSE, root chain, role verification, delegations, secure time, TOFU |
| `crates/fsip-delivery` | Snapshot tree and deltas, chunks (zstd, AES-256-GCM), licence keys, staging, repair |
| `crates/fsip-policy` | Admin policy, zone rule, transport rules, allowed install steps |
| `crates/fsip-keyfile`, `fsip-inspect` | Encrypted key files; inspector that verifies a store like a client |
| `crates/fsip-auth`, `fsip-install` | OIDC + PKCE + DPoP for clients; install steps per OS and the privileged helper |
| `crates/fsip-look`, `fsip-profiles` | Store design profile `look@1`; signed country profiles `country@1` |
| `crates/fsip-admin`, `fsip-provision` | Admin profile `admin@1`; server setup over SSH for FSIP Studio |
| `crates/fsip-cli` | The `fsip` packaging tool: init, add, release, publish, verify, push, … |
| `crates/fsip-server`, `fsip-serverd` | Server SDK (axum) and the ready-to-run server |
| `crates/fsip-ffi` | C library `libfsip` with a stable C ABI (header `crates/fsip-ffi/include/fsip.h`) |
| `crates/fsip-conformance`, `fsip-e2e` | Conformance checks for third-party servers; end-to-end tests |
| `apps/client` | FSIP, the reference client (Tauri 2; UI in plain HTML/CSS/JS) |
| `apps/studio` | FSIP Studio, the desktop tool for store operators |
| `apps/shared-ui` | UI parts shared by client and Studio |
| `schemas/` | JSON Schemas, examples and test vectors |
| `deploy/` | Dockerfile, docker-compose, load balancer templates, Helm chart |
| `examples/` | Demo store, custom server with the SDK, C examples |
| `scripts/` | Setup, build and demo scripts for Linux, macOS and Windows |

## Quick start

Prerequisites: Rust stable (1.85 or newer) and, for the desktop apps, the Tauri system dependencies
(WebKitGTK 4.1 on Linux, Xcode Command Line Tools on macOS, MSVC Build Tools and WebView2 on Windows). No Node.js
is needed. The setup scripts check your system and ask before installing anything (`--check` installs nothing,
`--yes` confirms everything):

```sh
git clone https://github.com/plaintextdotyml/FSIP.git && cd fsip
./scripts/setup-linux.sh        # or ./scripts/setup-macos.sh, or .\scripts\setup-windows.ps1
./scripts/build.sh              # workspace, tests, client and Studio packages (Windows: build.ps1)
./scripts/demo.sh               # demo store + fsip-serverd on 127.0.0.1:8080 + client (Windows: demo.ps1)
```

In the client, open **Manage stores → Add store** and enter `http://127.0.0.1:8080`. The debug client accepts
plain HTTP on the local network through a development policy; release builds only speak HTTPS. While the demo is
running, `./scripts/demo-update.sh` publishes an update and the client downloads only the changed chunk.

The demo keeps its working folder in `~/.fsip-demo`, so the server ID stays the same across restarts. If you
used the demo before this release (German demo content), start once with `./scripts/demo.sh --fresh` and
remove the old store entry in the client.

### Your first store

With **FSIP Studio** (graphical): start Studio → **Create store** → **Set up a server** (sets up a Linux server
over SSH, with a plan you confirm before anything changes) → add an item → drop your builds → **Publish**. See the
[FSIP Studio guide](docs/fsip-studio.md).

With the **CLI** (static hosting, no backend):

```sh
cargo build --release -p fsip-cli
export FSIP_PASSPHRASE='a long, random passphrase'
fsip init my-store --name "My Store" --origin store.example.com --publisher "Example Studio"
# fill in my-store/legal.json: operator name, address, e-mail and "country" (no country is preset)
fsip -C my-store add --item com.example.game --kind app --name "Game" --description description.md
fsip -C my-store release --item com.example.game --version 1.0.0 --os linux --arch x64 build/linux --launch game
fsip publish my-store --out www          # upload www/ to any web space or CDN
fsip verify www                          # verify it like a client would
```

To publish to a running `fsip-serverd` from CI, use `fsip push`. See the [CLI guide](docs/fsip-cli.md).

### Running from source

```sh
cargo build -j2
cargo test -j2 --workspace
cargo clippy --workspace --all-targets -j2 -- -D warnings
cd apps/client && cargo tauri dev        # needs: cargo install tauri-cli --version "^2" --locked
```

## Documentation

- [Specification](docs/spec/README.md): the protocol, profiles, changelog, glossary and
  [open issues](docs/spec/open-issues.md); implementer guides for [clients](docs/spec/guide-client.md) and
  [servers](docs/spec/guide-server.md)
- [FSIP Studio](docs/fsip-studio.md): running your own store, step by step
- [`fsip` CLI](docs/fsip-cli.md): packaging, keys, delegation, selling without a backend
- [Server operations](docs/server-operations.md): single server, load balancer, Kubernetes, backups, troubleshooting
- [Server SDK](docs/fsip-server.md): building your own server in Rust, security guarantees, conformance tests
- [C API](docs/c-api.md): `libfsip` for C and any language with a C FFI
- [Core API](docs/core-api.md): the core Rust crates
- [Reference client](docs/fsip-client.md): architecture, building per OS, limits
- [Country profiles](docs/country-profiles.md): legal display rules per country (not legal advice)
- [UI design](docs/ui-design.md) and [UI copy](docs/ui-copy.md) guidelines
- `cargo doc --no-deps --open`: API documentation

## Status

FSIP is at **Draft 2027-01**. The specification and data formats may still change before a stable version. This
repository is a **reference implementation**:

- It has **not had an independent security or cryptography review yet**. Do not use it for production payments
  or for distributing software where a compromise would cause harm.
- The country profiles have **not been reviewed by lawyers**; they are marked as drafts and are not legal advice.
- Development and CI run on Linux. The macOS and Windows code paths compile, but device tests of the desktop
  apps, installers, the Windows service and launchd integration are partly pending.
- The bundled country profile index is signed with a **development key**; anyone shipping a client must replace it
  (see [docs/country-profiles.md](docs/country-profiles.md#rotating-the-signing-key)). Demo passphrases, test key
  files and the development policy are for demos and tests only.
- All crates are `publish = false` for now. `fsip-protocol`, `fsip-trust`, `fsip-delivery` and the `fsip-server`
  SDK are candidates for crates.io once the formats stabilise.

The roadmap and known gaps are tracked in [docs/spec/open-issues.md](docs/spec/open-issues.md) and in the
issue tracker.

## Contributing

Contributions to the specification and the implementation are welcome. Please read
[CONTRIBUTING.md](CONTRIBUTING.md) (development setup, checks, DCO sign-off, how specification changes work) and
the [Code of Conduct](CODE_OF_CONDUCT.md). Project decisions are described in [GOVERNANCE.md](GOVERNANCE.md);
changes are listed in [CHANGELOG.md](CHANGELOG.md).

## Security

Please report vulnerabilities privately through GitHub's
[private vulnerability reporting](https://github.com/plaintextdotyml/FSIP/security/advisories/new), not in public issues.
See [SECURITY.md](SECURITY.md).

## License

- Code, scripts and JSON schemas: [Apache License 2.0](LICENSE).
- Specification and documentation (`docs/`, this README and other prose): [CC BY 4.0](LICENSE-docs).

Copyright The FSIP Authors. See [NOTICE](NOTICE) for third-party components (fonts, images).

**Trademark note:** "FSIP" and "Federated Store Interface Protocol" refer to this project. You may use the names to
say that your software implements or is compatible with FSIP. Please do not use them in a way that suggests
endorsement by the project, or for software that changes the protocol incompatibly. See
[GOVERNANCE.md](GOVERNANCE.md#trademark).
