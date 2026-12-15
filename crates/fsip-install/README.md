# fsip-install

Install vocabulary from A7 and the install helper from C1.

| Module | Contents |
| --- | --- |
| `plan` | `plan_steps(manifest, ctx, policy)` checks **all** steps before the first one: unknown steps, policy, block list + `PATHEXT`, `url_handler` = item ID, `env_var` prefix (never `PATH`/`LD_*`/`DYLD_*`), registry only `Software\<publisher>\<app>`, programs/drivers only inside the installation folder, ports. Result: typed `Action`s with absolute paths, split into user and admin steps. |
| `platform` | Trait `Platform { supports, apply, undo }`; `native()` selects by `cfg`. |
| `linux` | `.desktop` (start menu/desktop, Exec quoting per the Desktop Entry Specification), MIME package + `xdg-mime default`, `x-scheme-handler/<item>`, `~/.config/environment.d`, services as systemd units with `DynamicUser=yes`. Per-program firewall rules, drivers, registry: not supported (clear rejection). |
| `windows` | `.lnk` via WScript.Shell (values only via environment variables), `reg.exe` (HKCU/HKLM, OpenWithProgids, URL protocol), `netsh advfirewall` (inbound, program only), `sc.exe` with the virtual account `NT SERVICE\<name>`, drivers. |
| `macos` | Symlink in `~/Applications`, LaunchAgent for the environment, LaunchDaemon with `UserName=nobody`, `socketfilterfw`. File types/URL schemes: only via the bundle's Info.plist → rejected. |
| `journal` | Typed `Undo` actions (no free-form commands), saved atomically after every step. |
| `installer` | `Installer::install` (all or nothing, revert on error), `uninstall`; `AdminBridge` (`NoAdmin`, `helper::InProcessHelper`, `helper::ElevatedHelper`). |
| `helper` + `fsip-helper` | Checks the root chain, the manifest signature (including delegation) and the hashes of the affected programs itself, only runs admin steps of the manifest and only undoes its own admin objects (`fsip-…`). |

All programs run without a shell through `command::CommandRunner`; this is why the Windows and macOS executors
also compile on Linux and can be tested with `RecordingRunner`.
