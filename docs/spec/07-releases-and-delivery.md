# 7. Releases, Chunks, and Installation

This section defines release lists, release manifests, chunks, components, the installation vocabulary, mirrors, the retrieval of protected files, and offline bundles.

## 7.1 Release List

The release list is signed by `targets`. Schema: [`releases.schema.json`](../../schemas/releases.schema.json).

```json
{"item": "com.example.tool", "version": 87,
 "default_channel": "stable",
 "releases": [{
   "seq": 42, "version": "2.3.1", "channel": "stable",
   "released_at": "2026-12-10T09:00:00Z",
   "update_policy": {"type": "required_by", "deadline": "2026-12-24T00:00:00Z"},
   "rollout": {"percent": 100},
   "targets": [{"os": "windows", "arch": "x64", "min_os": "10.0.19045",
                "manifest": "sha256:…"}],
   "changelog": [{"category": "security", "blocks": […]}]}],
 "revoked": [39]}
```

1. **`seq`** is an integer, unique per item and increasing across all channels. The client MUST reject a release whose `seq` is lower than the highest one already seen in the same channel. An intentional rollback is a new release with a higher `seq`.
2. **`version`** in a release is for display only. The `version` of the file increases with every change to the list.
3. **Targets (`targets`):**
   - `os` is one of `windows`, `macos`, `linux`, `android`, `ios`, `freebsd`, `any`; further values start with `x-`.
   - `arch` is one of `x64`, `x86`, `arm64`, `arm32`, `riscv64`, `universal`, `any`; further values start with `x-` (for example `x-6502`).
   - In addition, each target MAY specify:
     - `min_os` and `max_os` (Windows as a build number, for example 10.0.22000 for Windows 11; macOS as a version number, for example 13.0);
     - `libc` for Linux (`glibc` with a minimum version, or `musl`);
     - `requires_features` (for example `hyper-v`) instead of editions such as Home or Pro;
     - `emulation_ok` (an Intel build may run via Rosetta on Apple silicon);
     - `system_dependencies` (required system libraries or packages that the client can check in advance);
     - `permissions` (network, files outside the item's own directory, camera, microphone, background service).
   - The client offers targets with an architecture it cannot execute only for download, never for launch.
   - If the channel is absent, `default_channel` applies.
4. **`update_policy.type`:** `optional`, `recommended`, `required`, `required_by` (with `deadline`), `security`.
   - `required` and `security` apply to all devices in the channel, including those outside the rollout group.
   - The client MUST then offer the update before the next launch and SHOULD perform it in one step ("Update and launch").
   - The client MAY offer to launch the old version only after a warning. The policy MAY hide this option.
   - There is no launch block.
5. **`release_at`** (optional) allows pre-downloading encrypted chunks. The server releases the key only from that point in time.
6. **`rollout.percent`:** If the server has entitlements, it provides `rollout_seed` ([Section 8.1](08-entitlements-and-commerce.md#81-entitlements)). Otherwise the client generates a random device ID per server, which it never sends. Group = the first two bytes of SHA-256(seed or device ID ‖ item ID ‖ seq) as a number, modulo 100. A release applies to groups lower than `percent`.
7. **`revoked`** blocks releases. The client warns about installed revoked releases and updates them.

## 7.2 Release Manifest

The release manifest is signed by `targets` and, with delegation, additionally by the publisher key ([Section 4.2](04-discovery-and-trust.md#42-chain-of-trust)). It consists of a signed head and unsigned parts. Schemas: [`release-manifest.schema.json`](../../schemas/release-manifest.schema.json), [`manifest-part.schema.json`](../../schemas/manifest-part.schema.json).

```json
{"item": "com.example.tool", "seq": 42,
 "target": {"os": "windows", "arch": "x64"},
 "size": 734003200,
 "parts": [{"hash": "sha256:…", "bucket": 0}, …],
 "launch": [{"id": "default", "label": {"en": "Launch"},
             "exec": "bin/tool.exe", "args": [], "workdir": ".",
             "env": {"COM_EXAMPLE_TOOL_MODE": "normal"}}],
 "save_paths": [{"base": "user_data", "path": "Example/Tool"}],
 "install_steps": [{"type": "shortcut", "launch": "default"}],
 "chunking": "fastcdc"}

// Part {pub}/manifests/{hash}.json, bound by hash only
{"files": [
   {"type": "file", "path": "bin/tool.exe", "size": 5242880, "exec": true,
    "chunks": [{"hash": "sha256:…", "plain_hash": "sha256:…",
                "size": 4194304, "stored_size": 1834001,
                "encoding": "zstd+aes256gcm", "key_id": "k3"}]},
   {"type": "symlink", "path": "Tool.framework/Versions/Current", "target": "A"}]}
```

### 7.2.1 Head and Parts

- The head is signed (`targets`, with delegation additionally the publisher key). The parts are bound only through their hashes in the head and carry neither `seq` nor a signature.
- Each file belongs to exactly one bucket: the first byte of SHA-256(path), so there are up to 256 parts. A patch to a few files changes only their parts, and the client reloads only those.
- With delegation, the client MUST verify that `item`, `seq`, and `target` in the head exactly match the entry of the release list that references it. A compromised server therefore cannot inject an old manifest signed by the publisher under a new number.
- The position of a chunk within the file follows from the order of the chunks and the sizes of those before it.

### 7.2.2 Chunks

1. `hash` is the SHA-256 of the transferred bytes. The client MUST verify it before decompressing or decrypting. The client verifies `plain_hash` afterwards.
2. `encoding`: `identity`, `zstd`, or `zstd+aes256gcm`. Order when producing: compress first, then encrypt (AES-256-GCM, nonce = the first 12 bytes of `plain_hash`).
3. **Protected content:** For entries with `access` other than `free`, all chunks MUST be encrypted. The server releases the key only via `GET {me}/keys/{item}` to accounts with the grant `download`. Chunks can therefore be publicly hosted on any CDN without anyone gaining access to the content.
4. **Key epochs:** `key_id` names the key. Unchanged chunks keep their old `key_id`, and therefore their hash, across an update. Only new chunks receive a new key. Delta updates therefore also work for encrypted content.
5. **Additional retrieval restriction (optional):** A server MAY offer `chunk_grant`.
   - `POST {me}/chunk-grant` with `item` and `seq` returns `{"grant": "…", "expires_at": "…"}`, a short-lived access grant (10 to 60 minutes). Schemas: [`chunk-grant-request.schema.json`](../../schemas/chunk-grant-request.schema.json), [`chunk-grant-response.schema.json`](../../schemas/chunk-grant-response.schema.json).
   - The client appends it as the query parameter `fsip_grant` to every chunk URL, for example `{chunks}/{hash}?fsip_grant=…`, and the CDN verifies it. The access grant MUST NOT appear in the path.
   - The client sends it only to URLs from `endpoints.chunks` and never writes it to log files. When it expires, the client obtains a new one.
   - DPoP per chunk cannot be verified at the CDN and is not used for this purpose.
   - Note for operators: the CDN SHOULD remove `fsip_grant` from the cache key; otherwise every user gets a separate cache entry.
6. The client MUST abort decompression as soon as more than `size` bytes are produced. A chunk MUST NOT exceed 16 MiB when decompressed.
7. How the server splits files is up to the server. `chunking` is only a hint.

### 7.2.3 Limits and Paths

1. The head and each part MUST NOT exceed 16 MiB.
2. `endpoints.chunks` MAY be a list of several URLs. The client uses the first reachable one, because every chunk is verified through its hash (see also [Section 7.5](#75-mirrors-and-chunks)).
3. The client checks free storage space before the download, based on `size`.
4. Paths are relative and separated by `/`. The client MUST reject paths containing `..`, absolute paths, and drive letters.
5. Symbolic links are allowed only as entries of type `symlink`, with a relative target inside the installation directory.
6. `save_paths.base` is one of `user_data`, `user_config`, `user_documents`.
7. `launch.env` and `env_var` MAY set only variables carrying the item ID prefix. The prefix is the item ID in uppercase, with `.` and `-` replaced by `_`, followed by `_`: `com.example.tool` becomes `COM_EXAMPLE_TOOL_`, and `org.example.my-app` becomes `ORG_EXAMPLE_MY_APP_`.
8. Compatibility layers such as Proton are chosen by the client, never by the server.
9. **Add-ons.** An item with `relations.extends` is installed into the directory of its base app, under `target_dir` relative to the base's installation directory. If `target_dir` is absent, the item ID is used.
   1. The client MUST reject the installation before the first chunk if:
      - (a) the base is not installed,
      - (b) the base does not list the item in `relations.addons` and the two are not signed through the same delegation, or
      - (c) the add-on's directory (including staging and the previous version) coincides with a path of the base in any of its components or with the directory of another installed add-on.
   2. An add-on never overwrites files of the base. The `launch` entries and installation steps of an add-on MUST point only to its own files.
   3. The client likewise rejects a new version of the base that would write into the directory of an installed add-on.
   4. When the base is uninstalled, the client also uninstalls its add-ons. Companions remain.
   5. Transition: for (b), a client in this version MAY warn instead of rejecting. Tools add `addons` automatically when publishing.

## 7.3 Components

A release manifest MAY divide its files into selectable components (language packs, HD textures, server program, editor). Entitlement, release, and `seq` are the same as for the item.

```json
{"components": [
   {"id": "hd", "label": {"en": "HD textures"}, "default": false, "size": 4294967296, "download_size": 3006477107},
   {"id": "voice-common", "hidden": true},
   {"id": "voice-de", "group": "voice", "label": {"en": "German voices"}, "default": "language",
    "languages": ["de"], "requires": ["voice-common"]},
   {"id": "server", "label": {"en": "Dedicated server"}, "default": false}],
 "component_groups": [{"id": "voice", "label": {"en": "Voices"}, "select": "any"}],
 "launch": [{"id": "default", "label": {"en": "Play"}, "exec": "bin/snake.exe"},
            {"id": "server", "label": {"en": "Start server"}, "exec": "bin/snaked.exe", "components": ["server"]}],
 "install_steps": [{"type": "firewall_rule", "program": "bin/snaked.exe", "protocol": "udp",
                    "ports": [27015], "component": "server"}]}
// in a part
{"type": "file", "path": "data/hd/atlas0.pak", "size": 536870912, "component": "hd", "chunks": […]}
```

1. **`components`** (MAY, at most 64):
   - `id`: `^[a-z][a-z0-9_-]{0,31}$`; `base` is reserved.
   - `label`: at most 60 characters; required except with `hidden`.
   - `default`: `true`, `false`, or `"language"`.
   - `languages`: BCP 47; required with `"language"`.
   - `requires`: without cycles, depth at most 4.
   - `group`, `hidden`.
   - `size`, `download_size`: for display before the parts are loaded.
2. Every file and link in a part MAY carry `component`; without it, the file belongs to the base part. A file belongs to exactly one component; a path occurs exactly once in the manifest.
3. **`component_groups`:** `id`, `label`, `select`: `any` (default) or `one` (exactly one; exactly one component of the group MUST carry `default: true`).
4. **`launch[].components` and `install_steps[].component`:** The entry applies only if the named components are installed. `exec`, `program`, and `driver` MUST be located in the base part or in one of the named components.
5. `size` in the head remains the size including all components.
6. A client that supports components MUST:
   - always install the base part;
   - resolve `requires`, and select hidden components only through `requires`;
   - with `"language"`, preselect the component if one of its languages matches the user's languages (fallback chain, [Section 13.1](13-clarifications.md#131-protocol-clarifications), item 10);
   - on updates, load only selected components;
   - remove components that a new release no longer lists;
   - not add new components automatically on an update;
   - on repair, verify only selected components;
   - when removing a component, delete only its paths and undo only its installation steps.

   The client does not execute launch entries and steps of a component that is not installed. An installation helper plans with the same selection.
7. A client without component support installs all files and executes all steps. A server MUST NOT rely on a component being absent.
8. The selection applies per installation and is preserved across updates. The client MUST NOT disclose it to any server.

## 7.4 Installation Vocabulary

Installing always means first: files into a staging directory, verify everything, then switch over atomically. Anything beyond that is possible only through the following fixed steps. There are no scripts. The client records every executed step and undoes it on uninstallation.

| Step | Effect | Required fields and limits | Privileges |
| --- | --- | --- | --- |
| `shortcut` | Shortcut in the Start menu or Dock | `launch` (launch ID). MAY: `label`, `desktop` (`true` = additionally on the desktop) | User |
| `file_association` | A file type opens the app | `extension` (with a leading dot), `launch`. MAY: `mime_type`, `label`. Executable and system types are forbidden (denylist below) | User |
| `url_handler` | The app's own URI scheme | `scheme` MUST be the item ID (for example `com.example.tool`), `launch`. `scheme` MUST NOT be `fsip` (nor start with `fsip`), `http`, `https`, `file`, `mailto`, or any other scheme reserved by the operating system; the client MUST reject such steps. Tools do not assign such item IDs | User |
| `env_var` | Environment variable for the user | `name`, `value`. `name` only with the item ID prefix; `PATH`, `LD_*`, `DYLD_*` are forbidden | User |
| `registry` | Windows registry entry | `hive` (`HKCU` or `HKLM`; `HKLM` requires admin), `key` only under `Software\<Publisher>\<App>`, `value_type` (`string`, `expand_string`, `multi_string`, `dword`, `qword`), `value`. MAY: `name` (absent = default value) | User or admin |
| `runtime` | Install a known runtime (for example VC++) | `ref` with `server`, `origin`, `item`, `min_seq` of an FSIP item with a publisher signature (format below) | Admin |
| `firewall_rule` | Allow inbound connections | `program` (path in the installation directory), `protocol` (`tcp` or `udp`), `ports` (numbers or ranges such as `"9000-9010"`). Inbound only and only for this program | Admin |
| `service` | Set up a background service | `program`, `start` (`auto`, `delayed`, `manual`). MAY: `args`, `label`. Runs under its own restricted service account, never as SYSTEM or root; there is no `account` field | Admin |
| `kernel_driver` | Driver, for example for anti-cheat | `driver` (signed driver file in the installation directory); the client always displays a warning | Admin |

Each step is an object with `type` and the fields from the table. `launch` refers to an `id` from the manifest's `launch`. Paths follow the rules in [Section 7.2.3](#723-limits-and-paths). For `file_association` and `url_handler`, the client passes the file or link as the last argument to this launch entry.

```json
"install_steps": [
  {"type": "shortcut", "launch": "default", "desktop": true},
  {"type": "file_association", "extension": ".exreport", "launch": "default"},
  {"type": "url_handler", "scheme": "com.example.tool", "launch": "default"},
  {"type": "env_var", "name": "COM_EXAMPLE_TOOL_HOME", "value": "%LOCALAPPDATA%\\Example\\Tool"},
  {"type": "registry", "hive": "HKCU", "key": "Software\\Example\\Tool",
   "name": "Mode", "value_type": "string", "value": "normal"},
  {"type": "runtime", "ref": {"server": "sha256:…", "origin": "https://runtimes.example",
                              "item": "com.microsoft.vcredist.2022", "min_seq": 14}},
  {"type": "firewall_rule", "program": "bin/server.exe", "protocol": "udp",
   "ports": [27015, "27020-27030"]},
  {"type": "service", "program": "bin/toolsvc.exe", "start": "delayed"},
  {"type": "kernel_driver", "driver": "drivers/anticheat.sys"}]
```

**Denylist for `file_association`.** The client MUST reject the following extensions, regardless of case: `.exe` `.com` `.bat` `.cmd` `.ps1` `.psm1` `.vbs` `.vbe` `.js` `.jse` `.wsf` `.wsh` `.hta` `.msi` `.msp` `.msc` `.lnk` `.url` `.scr` `.pif` `.reg` `.inf` `.cpl` `.dll` `.sys` `.jar` `.appx` `.msix` `.appinstaller` `.application` `.sh` `.bash` `.zsh` `.run` `.command` `.app` `.pkg` `.dmg` `.so` `.dylib` `.desktop` `.appimage`. In addition, the client MUST reject every extension that the operating system treats as executable, for example all extensions from `PATHEXT` on Windows.

**Format of `runtime.ref`:** `{"server": "<server-id>", "origin": "https://…", "item": "…", "min_seq": n}`.

1. `server` is the server ID (`sha256:…`). `origin` is the HTTPS URL from which the client loads `/.well-known/fsip.json` of that server.
2. The client installs the runtime only if exactly this server ID applies there, `origin` (host only) is listed in its `origins`, the release manifest is signed by the publisher through delegation, and `seq` is at least `min_seq`.
3. If the runtime is already installed in a suitable version, the client skips the step.
4. The server does not need to be in the user's server list. The policy MAY prohibit third-party runtime servers.

A client MAY leave steps unsupported or prohibit them by policy. It MUST then reject the installation with a clear message instead of executing it partially.

**Note:** FSIP does not protect an installed application. The client prevents neither launching nor copying files that it has decrypted and installed. Entitlements take effect at delivery ([Section 8.2](08-entitlements-and-commerce.md#82-end-of-an-entitlement)).

## 7.5 Mirrors and Chunks

1. `endpoints.chunks` MAY be a list of several URLs (mirrors), in order of priority. Every chunk is verified through its hash, so mirrors are equivalent. The client follows these rules:
   1. It starts with the first URL and stays with a URL as long as it responds without errors.
   2. On a connection error, a timeout, 5xx, or 429 without `Retry-After`, it switches to the next URL for this chunk.
   3. If a URL delivers a chunk with a wrong hash, the client MUST discard the chunk, load it from another URL, and avoid the faulty URL for this server for at least 60 minutes. If there is no other URL, it retries exactly once and then aborts with a permanent error.
   4. The client MAY retry an avoided or failed URL of higher priority after 10 minutes at the earliest.
   5. The zone rule ([Client guide, C2](guide-client.md#c2-security-obligations), item 6) and `delivery.max_parallel` apply to every URL.
2. The client SHOULD load the keys for all `key_id` values of a release manifest before it loads the first chunk. A running download then does not depend on the lifetime of the session.
3. The client MUST keep verified chunks, and files built from them in staging, across interruptions and restarts, and MUST reuse them when resuming.

## 7.6 Retrieving Protected Files (`realms@1`)

1. The server MUST verify every request to `{realms}` before it reveals anything about the realm or a file.
2. **Mode `token`:** The client sends the access token with a DPoP proof, as to `{me}`. With `mtls`, `{realms}` MUST use mTLS.
3. **Mode `grant`:** `POST {me}/realm-grant` (without a body) returns `{"query": "fsip_grant=eyJ…", "expires_at": "…"}`.
   - The client appends `query` unchanged to every URL under `{realms}/members/`.
   - `query` is opaque to the client, at most 2,048 characters long, and contains only characters that RFC 3986 allows in a query.
   - The client sends it only to URLs from `endpoints.realms` of the verified server manifest, never writes it to log files, and does not follow redirects to another host with it.
4. An access grant SHOULD be valid for 5 to 15 minutes and MUST NOT be valid for more than 60 minutes. It contains no account data.
5. Responses under `{realms}` MUST carry `Cache-Control: private`; content-addressed responses additionally `immutable`. An operator's CDN MAY cache them if it repeats the verification before every delivery from the cache.
6. `POST {me}/chunk-grant` MAY also return `query` instead of `grant`. If `query` is present, the client uses it.
7. For items located only in the realm, the chunks MUST be encrypted, or `{chunks}` MUST be protected in the same way as `{realms}`.
8. A client with the profile `realms` MUST support both modes.

## 7.7 Offline Bundle

A `.fsipbundle` is an uncompressed ZIP archive with a file `index.json` at its root. It contains all root versions from `root/1.json` onward, the server manifest, the timestamp and the snapshot root node as of the time of creation, the required snapshot nodes, release lists, release manifests with their parts, and all chunks. Schema: [`fsipbundle-index.schema.json`](../../schemas/fsipbundle-index.schema.json).

- **Verification:** root chain complete, server ID confirmed, snapshot and `targets` signatures valid, `seq` not lower than known.
- Expired timestamps and snapshots in the bundle are accepted as long as the bundle is not older than `bundle_max_age_days` from the policy (default 90 days). Known revoked releases remain revoked.
- For protected content, the bundle MAY contain an offline entitlement: an entitlement list with keys, bound to the device certificate of the target device (`cnf.x5t#S256`).
