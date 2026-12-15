# Running an FSIP server: a beginner's guide

This guide shows how to put an FSIP store online: on a small machine, on several servers behind a load
balancer, or in Kubernetes. It is always **the same program** (`fsip-serverd`); the deployment mode is set in
the configuration.

**The easiest way:** choose **Set up a server** in [FSIP Studio](fsip-studio.md#1-set-up-a-server). Studio
sets up a Linux server over SSH, with a fingerprint check, a plan before every change, its own entry in an
existing Caddy, nginx or Apache (other sites stay untouched), rollback on errors and pairing without typing a
code. Afterwards no SSH access is needed. The following sections describe what happens during setup and
everything beyond it.

In short (by hand on the server):

```sh
scripts/install-server.sh              # build, install, start the wizard (Windows: install-server.ps1)
fsip-serverd check                     # checks everything and says what is missing
fsip-serverd status                    # is it running? is it ready?
```

## Contents

1. [Which deployment mode when?](#1-which-deployment-mode-when)
2. [What the server needs](#2-what-the-server-needs)
3. [Try it in 5 minutes](#3-try-it-in-5-minutes)
4. [Mode 1: single server](#4-mode-1-single-server)
5. [Mode 2: multiple instances behind a load balancer](#5-mode-2-multiple-instances-behind-a-load-balancer)
6. [Mode 3: cloud-native (Kubernetes, object storage, CDN)](#6-mode-3-cloud-native)
7. [Configuration: file, environment variables, secrets](#7-configuration)
8. [Efficiency and measurements](#8-efficiency-and-measurements)
9. [Sizing and costs](#9-sizing-and-costs)
10. [Security in operation](#10-security-in-operation)
11. [Troubleshooting](#11-troubleshooting)
12. [Test status](#12-test-status)

## 1. Which deployment mode when?

| | Single server (`single`) | Multiple instances (`cluster`) | Cloud-native (`cloud`) |
| --- | --- | --- | --- |
| For whom | Indie developers, small clubs, blogs, documentation | Growing stores that want high availability | Companies with Kubernetes, lots of traffic, users worldwide |
| Machines | 1 small VPS or home server | 2+ VMs plus a load balancer | Kubernetes cluster |
| State (accounts, purchases) | SQLite file | Postgres + Redis | Postgres + Redis (managed) |
| Store files | Folder on disk | Folder on every VM (rsync) or object storage | Object storage (S3) + CDN |
| HTTPS | The server itself (Let's Encrypt) | The load balancer | Ingress / cloud load balancer |
| Effort | One command | Set up a load balancer and a database | Helm chart, bucket, CDN |
| Goes down when … | the one machine fails | the load balancer or the database fails | (almost) never completely |

**Rule of thumb:** start with a single server. A store without accounts (free content only) can run on one
machine for a very long time, because almost everything is static and cacheable. Switch when outages become
expensive or one machine is no longer enough; the configuration grows with you (`mode`, `[state]`, `[blobs]`).

Regardless of the mode: **a plain folder is enough, too.** If you need neither accounts nor purchases nor live
notices, you can put the output of `fsip publish` on any web space or CDN (see [fsip-cli.md](fsip-cli.md)).
`fsip-serverd` adds sign-in, purchases, live notices, metrics and the right cache headers.

## 2. What the server needs

1. **The store:** the output directory of `fsip publish` (contains `.well-known/fsip.json`,
   `fsip/pub/…`, `fsip/chunks/…`). After every `fsip publish`: `fsip-serverd precompress`.
2. **Only with accounts:** the key of the `entitlements` role
   (`fsip keys export --role entitlements --out entitlements.key.json`) and a sign-in service
   (OpenID Connect, e.g. Keycloak; a template is included).
3. **A domain** that points to the server (or load balancer). Clients only speak HTTPS.

Without accounts ("public store"), point 2 and any database are not needed; the wizard asks about this.

## 3. Try it in 5 minutes

On your own machine, without a domain and without a certificate (development mode, `localhost` only):

```sh
scripts/install-server.sh --no-setup              # or: cargo build --release -p fsip-serverd
examples/demo-store/build.sh /tmp/demo            # build the example store with fsip
fsip-serverd setup --non-interactive --domain localhost --port 8080 \
  --store-dir /tmp/demo/www --data-dir /tmp/demo/data --auth none --no-service \
  --config /tmp/demo/fsip-serverd.toml
fsip-serverd precompress --config /tmp/demo/fsip-serverd.toml
fsip-serverd check --config /tmp/demo/fsip-serverd.toml
fsip-serverd run --config /tmp/demo/fsip-serverd.toml
```

Then fetch `http://localhost:8080/.well-known/fsip.json` in a browser or with `curl`, or add the store
`http://localhost:8080` in the client (debug client, see the README).

## 4. Mode 1: single server

```mermaid
flowchart LR
    C[Clients] -- "HTTPS :443 (HTTP/2)" --> S
    subgraph VPS["One machine / VPS"]
        S["fsip-serverd<br/>TLS via Let's Encrypt"]
        S --- D[("Store folder<br/>from fsip publish")]
        S --- Q[("SQLite<br/>/var/lib/fsip/fsip.db")]
    end
    S -. "only with accounts" .-> IdP["Sign-in service<br/>(Keycloak/OIDC)"]
```

### Linux (Debian, Ubuntu, Fedora, …)

With FSIP Studio: **Set up a server** (see [fsip-studio.md](fsip-studio.md#1-set-up-a-server)). Studio
creates the same files as below, behind an existing web server with `--tls proxy --bind 127.0.0.1
--admin-path /fsip-admin` (fsip-serverd only listens locally, administration goes over the same HTTPS as the
store). By hand:

```sh
git clone https://github.com/plaintextdotyml/FSIP.git && cd fsip
scripts/install-server.sh
```

The script builds `fsip-serverd`, installs it into `/usr/local/bin` and starts the wizard. Answers for a
typical indie store:

| Question | Answer |
| --- | --- |
| How should the server run? | 1 – one machine |
| Domain | `store.example.com` |
| Who takes care of HTTPS? | 1 – the server itself, Let's Encrypt |
| E-mail for Let's Encrypt | your address |
| Port | 443 |
| Data directory | `/var/lib/fsip` |
| Store directory | `/srv/fsip/public` |
| Sign-in | 1 – none (or 2/3 with accounts) |

The wizard writes `/etc/fsip/fsip-serverd.toml` (with an explanation on every line) and
`/etc/fsip/fsip-serverd.service`. With `--install-service` (or later `sudo fsip-serverd service install
--config /etc/fsip/fsip-serverd.toml`) it creates the user `fsip` and starts the systemd service.

The unit is hardened: its own user, `NoNewPrivileges`, `ProtectSystem=strict` (everything read-only except
the data directory via `ReadWritePaths`), `ProtectHome`, `PrivateTmp`, `PrivateDevices`, a syscall filter,
and `CAP_NET_BIND_SERVICE` as the only capability (for port 443 without root; none at all for ports from 1024).
`fsip-serverd service show --config …` shows the unit before setting it up.

Updating the store (on the machine that holds the keys, or via rsync):

```sh
fsip publish --out /srv/fsip/public && fsip-serverd precompress --dir /srv/fsip/public
```

No restart needed: the server reads the files on every request (with a cache for `ETag`s).

**Requirements for Let's Encrypt:** the domain points to the machine and port 443 is reachable from outside
(challenge `tls-alpn-01`; port 80 is not needed for it). Certificate and account live in
`/var/lib/fsip/acme` and are renewed while running. Port 80 redirects to HTTPS (`[tls] redirect_http`).
For testing without rate limits: `acme_staging = true`.

### macOS

As on Linux (`scripts/install-server.sh`, with `sudo` for the system locations). The wizard writes a launchd
service (`/Library/LaunchDaemons/org.fsip.serverd.plist`, log `/Library/Logs/fsip-serverd.log`);
configuration under `/usr/local/etc/fsip`, data under `/usr/local/var/fsip`. macOS also allows port 443
without root. Create a dedicated account for the service (System Settings) and pass it with `--user`.

### Windows

PowerShell **as administrator**:

```powershell
.\scripts\install-server.ps1                     # builds, copies to C:\Program Files\FSIP, starts the wizard
.\scripts\install-server.ps1 -SetupArgs '--install-service'
```

The wizard stores the configuration under `C:\ProgramData\FSIP` and writes `install-service.ps1`; with
`--install-service` it sets up the Windows service `fsip-serverd` (account `NT AUTHORITY\LocalService`,
restart on failure, write access only to the data directory). Control it like any service:
`sc.exe stop fsip-serverd`; state with `fsip-serverd status`.
Firewall: allow inbound TCP 443 (`New-NetFirewallRule -DisplayName FSIP -LocalPort 443 -Protocol TCP -Direction Inbound -Action Allow`).

### Without the wizard (Docker)

```sh
docker build -f deploy/Dockerfile --build-arg FEATURES=sqlite,acme -t fsip-serverd:single .
docker run -d -p 443:8443 -v /srv/fsip/public:/srv/fsip/public:ro -v fsip-data:/var/lib/fsip \
  -e FSIP_PUBLIC_URL=https://store.example.com -e FSIP_STATIC_DIR=/srv/fsip/public \
  -e FSIP_LISTEN=0.0.0.0:8443 -e FSIP_TLS__MODE=acme -e FSIP_DATABASE=/var/lib/fsip/fsip.db \
  fsip-serverd:single
```

## 5. Mode 2: multiple instances behind a load balancer

```mermaid
flowchart LR
    C[Clients] -- "HTTPS" --> LB["Load balancer<br/>nginx / HAProxy / Caddy / cloud LB<br/>TLS ends here"]
    LB -- "HTTP + X-Forwarded-For" --> A["fsip-serverd A"]
    LB -- "HTTP + X-Forwarded-For" --> B["fsip-serverd B"]
    A --- PG[("Postgres<br/>entitlements, orders,<br/>keys")]
    B --- PG
    A --- R[("Redis<br/>replay protection, rate limits,<br/>idempotency, live notices")]
    B --- R
    A --- ST[("Store folder<br/>(per VM or S3)")]
    B --- ST
```

### Setting up

1. **Provide the database and Redis** (own VM, managed service or `deploy/cluster`). The addresses go into
   files, not into the configuration: `/etc/fsip/postgres-url` with
   `postgres://fsip:<password>@db.internal:5432/fsip?sslmode=require`, `/etc/fsip/redis-url` with
   `redis://:<password>@redis.internal:6379/0`. `fsip-serverd` creates the tables itself at startup.
2. **On every VM** run `scripts/install-server.sh --full` and choose "2 – multiple instances" and HTTPS
   "load balancer" in the wizard. Result (excerpt):

   ```toml
   mode = "cluster"
   listen = "0.0.0.0:8080"
   public_url = "https://store.example.com"  # exactly the address clients see
   [state]
   backend = "postgres"
   postgres_url_file = "/etc/fsip/postgres-url"
   redis_url_file = "/etc/fsip/redis-url"
   [proxy]
   trusted = ["10.0.0.5"]                    # address(es) of the load balancer
   [tls]
   mode = "off"
   [shutdown]
   drain_secs = 5
   ```
3. **Load balancer** from a template: [`deploy/lb/nginx.conf`](../deploy/lb/nginx.conf),
   [`deploy/lb/haproxy.cfg`](../deploy/lb/haproxy.cfg), [`deploy/lb/Caddyfile`](../deploy/lb/Caddyfile).

### What the load balancer must do

| Requirement | Why |
| --- | --- |
| Terminate TLS, HTTP/2 to the outside | Clients only speak HTTPS |
| Set `X-Forwarded-For` (**discard** the client's own) and list the LB in `[proxy] trusted` | Rate limits (e.g. redeeming, reports) count per client address. The server only trusts the header from listed proxies and reads it from the right, so a client cannot claim someone else's address. |
| `public_url` = external address | DPoP proofs contain the requested URL (`htu`). The server builds it from `public_url` + path, never from `Host`; otherwise it would not match behind the LB (and could be forged). `public_base_url` is an equivalent name. |
| Health check on `GET /readyz` | When shutting down, an instance reports `503` immediately and keeps accepting requests for `drain_secs`, so no client loses a request. |
| Do not expose `/livez`, `/readyz`, `/metrics` | Operational internals; the templates answer `404` there. |
| Do not buffer SSE, long timeouts | Live notices (`{pub}/events`, `{me}/events`) are long-lived responses. |

### No sticky sessions needed. Why?

- The server **holds no sessions**: sign-in is done by the sign-in service; every `{me}` request carries a
  token and a DPoP proof and is verified completely on its own (`{me}/session` is derived from the token).
- Everything instances must remember is stored **centrally** in Postgres/Redis: seen DPoP `jti`s (a proof
  accepted by A is rejected by B; tested, see [12](#12-test-status)), rate-limit token buckets,
  `Idempotency-Key`s, redemption codes (exactly once), orders and entitlements. All commitments are atomic in
  the database (`INSERT … ON CONFLICT`, `SELECT … FOR UPDATE`, Lua in Redis).
- Live notices go to all instances via Redis pub/sub; a client receives them regardless of which instance
  holds its SSE connection. (A `Last-Event-ID` after switching instances is not replayed; notices are only
  nudges, and the client syncs regularly anyway.)
- Store files are content-addressed and identical on all instances.

Sticky sessions would therefore improve nothing, but distribute load worse and make outages worse.

### Trying it on one machine

```sh
./deploy/cluster/gen-secrets.sh
cp -r /tmp/demo/www deploy/cluster/public       # or fsip publish --out deploy/cluster/public
docker compose -f deploy/cluster/docker-compose.yml up --build
curl -k https://localhost:8443/.well-known/fsip.json
```

Two instances, Postgres, Redis and Caddy (with a local certificate authority). Without Docker, the same can be
reproduced with two processes on two ports; that is how it was tested in [12](#12-test-status).

### Updates without downtime

Restart instances one after another (`systemctl restart fsip-serverd`): `SIGTERM` → `/readyz` = 503 → the LB
takes the instance out → after `drain_secs` no new connections → running requests may finish until
`grace_secs` → exit. The database schema is extended at startup, never dropped.

After a program update, `fsip-serverd config-upgrade --config <file>` adds missing new keys (with comments,
without changing existing ones; backup `<file>.fsip-backup-<time>`, an invalid result is rolled back).
`--check` only reports whether something is missing (exit code 10). Studio does both in the step
"Update server program" ([fsip-studio](fsip-studio.md#updating-the-server)).

## 6. Mode 3: cloud-native

```mermaid
flowchart LR
    C[Clients] -- "Manifest, {pub}, {me}" --> ING["Ingress / cloud LB<br/>(TLS)"]
    C -- "Chunks" --> CDN["CDN"]
    CDN --> S3[("Object storage (S3)<br/>output of fsip publish")]
    ING --> SVC["Service"]
    subgraph K8S["Kubernetes"]
        SVC --> P1["Pod fsip-serverd"]
        SVC --> P2["Pod fsip-serverd"]
        SVC --> P3["… HPA scales"]
        PROM["Prometheus"] -. ":9090/metrics" .-> P1
    end
    P1 --- PG[("Postgres<br/>(managed)")]
    P1 --- RD[("Redis<br/>(managed)")]
    P1 -- "Fallback, range" --> S3
    PUB["Build machine:<br/>fsip publish +<br/>fsip-serverd upload"] --> S3
```

### Building blocks

- **Container:** [`deploy/Dockerfile`](../deploy/Dockerfile): multi-stage, distroless runtime as user 65532,
  read-only file system possible (only `/var/lib/fsip` is written, an `emptyDir` in the chart). Default
  features `full` (SQLite, ACME, Postgres, Redis, S3); `--build-arg FEATURES=sqlite,acme` for a slim
  single-server image, `full,otel` with OpenTelemetry.
- **Helm chart:** [`deploy/helm/fsip-server`](../deploy/helm/fsip-server): Deployment
  (`runAsNonRoot`, `readOnlyRootFilesystem`, all capabilities dropped, `seccompProfile: RuntimeDefault`,
  spread across nodes), Service, Ingress (SSE without buffering), HorizontalPodAutoscaler,
  PodDisruptionBudget, ConfigMap (the configuration), Secret (or `existingSecret`), optional ServiceMonitor.

  ```sh
  kubectl create secret generic fsip --from-file=postgres-url --from-file=redis-url \
    --from-file=s3-access-key-id --from-file=s3-secret-access-key
  helm install store deploy/helm/fsip-server \
    --set config.publicUrl=https://store.example.com --set ingress.host=store.example.com \
    --set config.blobs.bucket=my-store --set config.serverId=sha256:… \
    --set secrets.existingSecret=fsip
  ```
- **Object storage:** `[blobs]` (S3, MinIO, Ceph, Cloudflare R2, Hetzner, Wasabi, …). The server streams files
  straight through (using `Range` against the storage, without loading the file into memory), and answers
  `ETag`/304 for content-addressed files without asking the storage.
- **Upload after every `fsip publish`:**

  ```sh
  fsip publish --out ./www && fsip-serverd upload --config upload.toml ./www
  ```

  `upload` uses `[blobs]` from the configuration, skips existing content-addressed files and uploads in a safe
  order: first chunks and content, then `root/`, then the manifest, **`timestamp.json` last**, so a client
  never points to a file that does not exist yet. Every object gets `Content-Type` and the matching
  `Cache-Control` (important for the CDN). With your own tools (`aws s3 sync`, `rclone`), keep the same order.
- **CDN for chunks (mirrors as specified):** in the project's `fsip.toml`, list the CDN as the first entry of
  `endpoints.chunks` and the server as the fallback:

  ```toml
  [endpoints]
  chunks = ["https://cdn.example.com/fsip/chunks", "/fsip/chunks"]

  [delivery]
  max_parallel = 16    # the CDN can handle more concurrent requests
  range = true
  ```

  The server manifest is **signed offline** by `fsip publish`; the running server cannot change it, which is
  why the mirrors are listed there and not in `fsip-serverd.toml`. Clients use the first reachable address,
  verify every chunk by its hash and fall back to the next one on errors. The CDN points to the bucket (same
  prefix as in the bucket) and may cache everything under `fsip/chunks/` for a year. With
  `[chunks] require_grant = true` the CDN must check `fsip_grant` (and exclude it from the cache key).
- **Redirect mode** (`[blobs] mode = "redirect"`): the server answers chunk requests with `307` to a presigned
  address (or `public_base_url`). This offloads the server, but the reference client deliberately does not
  follow redirects (protection against redirection attacks). For it, the mirror entry above is the right way;
  `redirect` is meant for custom clients and tools.
- **Probes:** `/livez` (process alive) and `/readyz` (ready: database/Redis reachable, not shutting down). They
  are deliberately **not** under the protocol prefix (`/fsip/…`), are not needed publicly and in the chart
  only run on the operations port 9090 (`[ops] probes_on_main = false`).
- **Metrics:** Prometheus format on `[ops] listen` (`/metrics`): requests per area (`manifest`, `pub`,
  `chunks`, `me`) and status class, response times as a histogram, in-flight requests, readiness, uptime,
  version. No paths or accounts as labels. Turn off with `[ops] metrics = false` or no `listen`.
- **Tracing:** image with the `otel` feature, then `[otel] endpoint = "http://otel-collector:4318"`: one span
  per request (method, area, status; without path, query, token or account).
- **Scaling:** the HPA scales by CPU; instances are equivalent (see "No sticky sessions").
  Limits: Postgres connections = pods × `pool_size` (default 8).

## 7. Configuration

One TOML file (the wizard writes it with comments) and/or environment variables. **The environment wins.**
Unknown settings, including misspelled variables, are an error that names them.

| File | Environment variable | Meaning |
| --- | --- | --- |
| `mode` | `FSIP_MODE` | `single`, `cluster`, `cloud` (for checks and hints) |
| `listen` | `FSIP_LISTEN` or `PORT` | Listen address (default `0.0.0.0:8080`) |
| `public_url` | `FSIP_PUBLIC_URL` | External address (HTTPS), basis of the DPoP check |
| `static_dir` | `FSIP_STATIC_DIR` | Output of `fsip publish` |
| `database` | `FSIP_DATABASE` | SQLite file |
| `entitlements_key_file` | `FSIP_ENTITLEMENTS_KEY_FILE` | Key of the `entitlements` role (only with accounts) |
| `[state] backend` | `FSIP_STATE__BACKEND` | `sqlite`, `postgres`, `memory` |
| `[state] postgres_url_file` | `FSIP_STATE__POSTGRES_URL_FILE` | File containing `postgres://…` |
| `[state] redis_url_file` | `FSIP_STATE__REDIS_URL_FILE` | File containing `redis://…` |
| `[proxy] trusted` | `FSIP_PROXY__TRUSTED='["10.0.0.0/8"]'` | Trusted proxies |
| `[tls] mode` | `FSIP_TLS__MODE` | `off`, `files`, `acme` |
| `[blobs] …` | `FSIP_BLOBS__BUCKET` … | Object storage |
| `[ops] listen` | `FSIP_OPS__LISTEN` | Operations port (`/metrics`, probes) |
| `[log] format` | `FSIP_LOG__FORMAT` | `text` or `json` (one line per entry, to stdout) |
| `[log] level` | `FSIP_LOG` or `FSIP_LOG__LEVEL` | `error`, `warn`, `info`, `debug` |
| `[shutdown] drain_secs`, `grace_secs` | `FSIP_SHUTDOWN__DRAIN_SECS` … | Graceful shutdown |
| `[auth] issuer` | `FSIP_AUTH__ISSUER` | Sign-in service; without `[auth]` it is a public store |
| `[admin] enabled`, `listen`, `path` | `FSIP_ADMIN__ENABLED` … | Administration `admin@1` for FSIP Studio and `fsip push` (see below) |
| `[admin] allow` | `FSIP_ADMIN__ALLOW='["203.0.113.0/24"]'` | Allowed source addresses (empty = all; a signature is required anyway) |
| `[admin] timestamp_key_file`, `snapshot_key_file` | … | Online keys of the server (the wizard creates `timestamp.key`) |
| `[admin] renew`, `timestamp_days`, `snapshot_days` | … | Automatic renewal (checked every 5 minutes): timestamp, snapshot (with a snapshot key) and the pointers of the `members` area and access areas (only re-signed, content unchanged; change 2027-01-J) |
| `[admin] max_blob_mib`, `client_ca_file` | … | Size limit per file; optional mTLS with your own certificate authority |

Rules: sections are separated by a double underscore; `true`/`false` and integers are converted, lists use
TOML syntax. Not read as settings: `FSIP_SERVERD_CONFIG` (path of the file), `FSIP_SERVERD_PASSPHRASE`
(passphrase of sealed key files), `FSIP_LOG`, `FSIP_LANG` and `FSIP_TEST_*`. In Kubernetes set
`enableServiceLinks: false` (the chart does), otherwise Kubernetes creates variables such as
`FSIP_SERVER_PORT`.

**Secrets** never go into the configuration but into files (`*_file`), as Docker and Kubernetes secrets provide
them: `entitlements_key_file`, `postgres_url_file`, `redis_url_file`, `[blobs] secret_access_key_file`,
`[payments] webhook_secret_file`, `[secrets] chunk_grant_seed_file`, `rollout_secret_file`. Addresses with a
password never appear in error messages.

### Administration for FSIP Studio (`admin@1`)

[FSIP Studio](fsip-studio.md) and `fsip push` publish over a dedicated, signed administration interface. It is
an open, optional profile of the specification (A14), is **never** listed in `fsip.json` and is not under the
public prefix.

```toml
[admin]
enabled = true
listen = "0.0.0.0:8444"     # own port (or path = "/_admin" on the main port)
allow = ["203.0.113.0/24"]  # optional: only these source addresses
timestamp_key_file = "/var/lib/fsip/timestamp.key"
renew = true                # renew timestamps and area pointers automatically
# client_ca_file = "/etc/fsip/admin-ca.pem"   # optionally mTLS in addition
```

*(Change 2027-01-J2/J3)* With its online key the server also signs the **pointers** of access areas and of the
`members` area (`{pub}/spaces/<id>/pointer.json`, `{realms}/members/pointer.json`) when `fsip push`/Studio send
them as payload; only for the `owner` role, expiry at most 400 days. Sealed pieces (`{pub}/sealed/…`) and the
`members` tree are uploaded like other content-addressed files. Further endpoints: `feedback/*` (queue,
decisions with required fields, store replies, complaints, numbers), `feedback/duties` (duty checklist, audit
log only), `spaces/{id}/keys` (area keys of the "server" level, never logged). Switches under `[profiles]`:
`device`, `spaces`, `realms`, `notices` (on by default; `realms`, `notices` and `feedback` only with `[auth]`).

Area keys, link secrets, codes and passphrases never appear in logs or in the database in plain text: codes and
passphrases only as hashes, area keys only in the key store (like content keys), link secrets not at all (the
server only sees the locator).

What the server **may** do: check and store files, switch atomically, renew the timestamp (and, if wanted,
expiring snapshots with unchanged content) with its own online key. What it **cannot** do: sign content,
releases or new states; the keys for that stay on the operator's computer. A compromised server cannot publish
anything in the operator's name.

Built-in protections:

- Every request is signed with an Ed25519 admin key: method, path, hash of the body, time (± 60 s) and nonce.
  Repeated nonces are rejected through the shared state (also across instances). Optionally mTLS in addition.
- Keys are only added through `fsip-serverd admin add --key …` or a one-time, short-lived pairing code
  (`fsip-serverd admin pair`, at most 15 minutes, stored only as a hash).
- Roles: `owner` (everything), `publisher` (only assigned items), `support` (entitlements, codes, reports),
  `readonly`. Rate limiting per key and per address.
- Uploads: only allowed paths, the hash must match the name, signatures and versions are checked; a step back
  or foreign signatures are rejected, even from admins. The only exception is after
  `fsip-serverd admin allow-rollback` on the server (once, logged).
- Uploads in pieces, resumable ("what is missing?"); switching is atomic: first chunks and manifests, then
  catalog and snapshot, the timestamp last. If an upload aborts, the old state stays valid.
- Audit log with a hash chain; FSIP Studio remembers the last head and detects tampering.

Commands on the server:

```sh
fsip-serverd admin pair [--role publisher --items org.example.app]   # pairing code
fsip-serverd admin add --key <public key, Base64> --name CI --role publisher --items …
fsip-serverd admin list
fsip-serverd admin remove --key-id <id>    # never the last owner
fsip-serverd admin keygen …                # another online key (timestamp or snapshot)
fsip-serverd admin audit [--last 50]       # show the audit log, check the hash chain
fsip-serverd admin allow-rollback          # emergency: exactly one publish may go back
```

With S3 and multiple instances administration works the same way (blobs through the storage interface;
nonces, lock and audit log in the shared state). `fsip-serverd check` checks the settings,
`fsip-conformance admin --url … --key …` the interface from the outside.

## 8. Efficiency and measurements

What the server does on its own:

- **Cache headers by file type:** content-addressed files (name = SHA-256) `public, max-age=31536000,
  immutable`; `timestamp.json` `public, max-age=10, must-revalidate`; `fsip.json` and `root/` 60 s;
  errors `no-store`; everything under `{me}` `private, no-store`.
- **`ETag` and `If-None-Match`:** strong `ETag`s (for content-addressed files the hash from the name,
  otherwise the SHA-256 of the content, cached) → `304 Not Modified` without a body. The client polls
  `timestamp.json` exactly like this.
- **Precompression:** `fsip-serverd precompress` puts `.br` (Brotli 11) and `.zst` (Zstandard 19) next to every
  JSON file; served according to `Accept-Encoding`, without CPU per request. Chunks are encrypted and stay
  uncompressed.
- **Range requests** (`206`, also with object storage) for resumed downloads.
- **Streaming:** files are read and sent in blocks, never loaded into memory completely.
- **HTTP/2** (ALPN with TLS, h2c in plain text behind a proxy) and HTTP/1.1 with keep-alive.

**Measured** (December 2026, test machine with **2 vCPU / 8 GB**, load tool on the same machine, so the values
are rather lower bounds; release build with `--features full`; example store from `examples/demo-store`,
104 files, 6.5 MB):

| Request | Tool | Result |
| --- | --- | --- |
| `timestamp.json` (687 B), HTTP/1.1, 64 connections | `wrk -t2 -c64 -d10s` | **9,700 requests/s**, mean latency 6.5 ms |
| Same with `If-None-Match` → `304` | `wrk` | **30,300 requests/s**, mean 2.1 ms |
| `.well-known/fsip.json` with `Accept-Encoding: br` | `wrk` | 11,500 requests/s, mean 5.5 ms |
| 256 KB chunk, 16 connections | `wrk` | 4,950 requests/s = **1.18 GB/s** |
| `timestamp.json`, **HTTP/2** (h2c, 16 connections × 16 streams) | `h2load -n100000` | 9,600 requests/s, 0 errors |
| Same `304`, HTTP/2 | `h2load` | **31,600 requests/s** |
| 4 × 100 MiB concurrently | `curl` | Server memory **max. 37 MB** (idle 14 MB); files are streamed |
| Range `bytes=1000-1999` on 100 MiB | `curl` | `206`, 1,000 bytes |

Precompression in the example store: 61 JSON files, 50,023 → 31,315 bytes with Brotli (−37 %; the signed
envelopes contain Base64, which compresses less well; large catalogs and search indexes save more). Program
size: 17 MB (all features, stripped), startup to "ready" under 1 s.

Measure yourself:

```sh
wrk -t2 -c64 -d10s http://127.0.0.1:8080/fsip/pub/timestamp.json
h2load -n 100000 -c 16 -m 16 -t 2 http://127.0.0.1:8080/fsip/pub/timestamp.json
```

Dynamic `{me}` requests (token and DPoP check, replay entry in SQLite/Postgres/Redis) cannot be measured with
`wrk`, because every request needs a fresh DPoP proof; each costs one signature check and one write to the
state store.

## 9. Sizing and costs

A rough guide without prices (use the measurements above as a reference):

| Size | Recommendation |
| --- | --- |
| Up to a few thousand users, store without accounts | Smallest VPS (1 vCPU, 512 MB–1 GB RAM); the bottleneck is bandwidth, not CPU. A CDN in front of `fsip/chunks` saves most of the traffic. |
| Tens of thousands of users, with accounts | Single server with 2 vCPU/2 GB, or two small instances + a small Postgres instance + a small Redis |
| Hundreds of thousands of users, worldwide | Kubernetes with 2–10 pods (0.1–1 vCPU, 64–256 MB each), managed Postgres/Redis, object storage + CDN; the server then mostly sees manifest, timestamp and `{me}` requests |

Cost drivers in this order: **outgoing traffic** (chunks, hence CDN and mirrors), managed databases, compute.
The server itself needs a few MB of memory when idle.

## 10. Security in operation

- **Root keys offline.** The root and `targets` keys from `fsip init` do not belong on the server, only on the
  machine where `fsip publish` or FSIP Studio runs, ideally kept separately (USB stick, safe, password
  manager). The server needs at most the key of the `entitlements` role, and only with accounts. If it is
  lost, it is replaced through a new root (see [fsip-cli.md](fsip-cli.md)).
- **Updates:** rebuild/reinstall `fsip-serverd` regularly (`scripts/install-server.sh`); with multiple
  instances one after another (section 5). Operating system updates automatically (`unattended-upgrades`,
  Windows Update). Rebuild container images when the base image has updates.
- **Backups: what needs to be backed up?**

  | What | Single server | Cluster/cloud | How often |
  | --- | --- | --- | --- |
  | Project folder with keys (`fsip init`) | Yes, **the most important part**, encrypted, offline | Yes | After every key change |
  | State (entitlements, orders, redemption codes) | `/var/lib/fsip/fsip.db` (while running with `sqlite3 fsip.db ".backup target.db"`) | Postgres backup (`pg_dump` or managed backups) | Daily |
  | Configuration and secret files | `/etc/fsip` | Helm values, secrets | After changes |
  | Store folder / bucket | Not required (can be regenerated with `fsip publish`), but faster to restore | Optional (bucket versioning) | – |
  | ACME folder | Not required (reissued) | – | – |
  | Redis | Not required (short-lived) | Not required | – |
  | Keycloak (if self-hosted) | Its database | Its database | Daily |

- **Network:** only 443 to the outside (and 80 for the redirect). Never expose the operations port, Postgres
  or Redis. Probes and metrics are blocked in the load balancer templates.
- **Secrets:** only as files with tight permissions (`chmod 600`, owner `fsip`) or as secrets; sealed key files
  with the passphrase in `FSIP_SERVERD_PASSPHRASE` (systemd: `/etc/fsip/fsip-serverd.env`, permissions 600).
- **Built in** and not switchable (in every mode): HTTPS requirement (except development mode on `localhost`),
  complete DPoP verification with replay protection across all instances, rate limits with safe defaults, no
  HTML/JS delivery, logs without tokens, keys or query parameters. Errors of a state store (database gone) lead
  to rejection, never to "let it through".

## 11. Troubleshooting

Always start with `fsip-serverd check`; it names the cause and the fix. Common messages (the reference
implementation may still print some of them in German; the meaning is the same):

| Message | Cause | Fix |
| --- | --- | --- |
| `configuration: … (no configuration file …)` | Neither `--config` nor `FSIP_SERVERD_CONFIG` | `fsip-serverd setup` or pass the path |
| `environment variable FSIP_AUTH__ISUER: unknown setting` | Typo | Fix the name (sections with `__`) |
| `public_url … does not use HTTPS` | `http://` without development mode | Use `https://…`; TLS at the server or proxy |
| `0.0.0.0:443: Permission denied – ports below 1024 need privileges` | Started without the service | `sudo fsip-serverd service install …` (grants `CAP_NET_BIND_SERVICE`) or a port ≥ 1024 behind a proxy |
| `… Address already in use` | Already running / another web server | `fsip-serverd status`, `ss -ltnp` |
| `… root/1.json is missing` | `static_dir` is not the output of `fsip publish` | Set the right folder |
| `entitlements key is not in the role …` | Wrong key exported | `fsip keys export --role entitlements` from the same project |
| `multiple instances need shared state` | `mode = "cluster"` with SQLite | `[state] backend = "postgres"` |
| `database: no response from the database within 5000 ms` / `/readyz` 503 | Postgres/Redis not reachable | Check address, firewall, password; the server rejects requests until then |
| ACME: `certificate not obtained yet` | Domain does not point to the machine, port 443 closed | DNS (`dig`), firewall; for testing `acme_staging = true` |
| Clients get `401` behind the LB, direct access works | `public_url` ≠ external address (DPoP `htu`) | Set `public_url` exactly as in the browser |
| Rate limit hits all users at once | `[proxy] trusted` missing, everyone appears to come "from the LB" | Add the LB's address; the LB sets `X-Forwarded-For` |
| Live notices only arrive sometimes | Multiple instances without Redis | Set `redis_url_file` |

Logs: systemd `journalctl -u fsip-serverd -f`, macOS `/Library/Logs/fsip-serverd.log`, Windows the service's
events or `fsip-serverd run` in the foreground; more detail with `FSIP_LOG=debug`.

## 12. Test status

| What | How it was tested |
| --- | --- |
| Non-interactive `setup` on Linux, server started with it | Executed: the wizard writes the configuration and the systemd unit (`systemd-analyze verify` without findings, not installed), `check` → 0 errors, `precompress`, `run`, probes, `SIGTERM` → clean exit; automated in `crates/fsip-serverd/tests/serverd.rs` (also TLS with an own certificate and ALPN h2, HTTP/2 in plain text, range, 304, draining with `/readyz` = 503) |
| Mode 2 locally | Two processes (ports 18081/18082) from **one** file written by `setup --mode cluster`, the second instance only changed via `FSIP_LISTEN`/`FSIP_OPS__LISTEN`, local Postgres 16 and Redis 7: DPoP proof at A → `200`, the same at B → `401`, a fresh one at B → `200` (`crates/fsip-serverd/tests/live_cluster.rs`) |
| Shared state | The same behaviour tests for memory, SQLite, Postgres and Redis (`store::contract`), concurrent redemption (8 threads, exactly one winner), server conformance (D3) with Postgres + Redis, DPoP replay and live notices across two instances (`crates/fsip-server/tests/multi_instance.rs`); against real services when `FSIP_TEST_POSTGRES_URL`/`FSIP_TEST_REDIS_URL` are set, otherwise skipped |
| S3 | Signing with the test vectors from the AWS documentation; upload, range, 304 and 404 against `moto_server` (`FSIP_TEST_S3_ENDPOINT`) |
| Configuration | Every answer combination of the wizard yields a valid file; environment variables, unknown variables, `PORT` |
| "Set up a server" (FSIP Studio) | Against a real OpenSSH server on the test machine with a simulated system (own scripts for `systemctl`, `useradd`, `sudo`, `ss`; real `caddy validate`, real `fsip-serverd`): host key, sudo via stdin, survey, setup behind Caddy, `admin@1` with the registered key, repeat, update, removal and rollback when Caddy rejects the configuration (`crates/fsip-provision/tests/ssh_sim.rs`, `apps/studio/core/tests/setup_ssh.rs`). Not tested against real servers with nginx, Apache, certbot or Let's Encrypt; server programs were only built dynamically for x86_64 (glibc) in that environment |
| **Not** executed | Windows service and launchd (only generated as text and checked; Windows code not compiled in the test environment), ACME against Let's Encrypt (needs a public domain), `docker build` and `docker compose up` (`docker compose config` checked), `helm lint` (YAML and templates checked statically), Postgres with TLS, Redis with TLS (`rediss://` is not built in) |

Open points: logs of the Windows service go to stdout (not to the event log); `Last-Event-ID` only applies per
instance; Redis without TLS; Postgres connections per pod are fixed (`pool_size`).
