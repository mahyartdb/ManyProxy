# ManyProxy

ManyProxy is a desktop app for a personal library of proxy configurations.
It stores the configs, imports share links, files and subscriptions, and
serves each config on its own loopback endpoint - `socks5://127.0.0.1:<port>`
and `http://127.0.0.1:<port>` - so individual apps can be pointed at the proxy
they need.

It is local-only by design: **no system proxy, no TUN interface, no DNS rewrite,
no elevation.** Nothing outside the app folder and its own data folder is
changed. Health testing (URL test) shows which endpoints actually work.

## Supported platforms

Every target ships as one folder you unzip or untar anywhere and run. No
installer, no administrator rights, no writes outside the folder.

| Target | Archive | Status |
| --- | --- | --- |
| Windows 10/11, x64 | `manyproxy-v<tag>-windows-amd64.zip` | Supported |
| Windows 11 on ARM | `manyproxy-v<tag>-windows-arm64.zip` | Supported |
| Linux, x64 (glibc 2.39+) | `manyproxy-v<tag>-linux-amd64.tar.gz` | Gated: see below |
| Linux, arm64 (glibc 2.39+) | `manyproxy-v<tag>-linux-arm64.tar.gz` | Gated: see below |
| macOS 15+, Apple silicon | `manyproxy-v<tag>-macos-arm64.tar.gz` | Gated: see below |
| macOS 15+, Intel | `manyproxy-v<tag>-macos-amd64.tar.gz` | Gated: see below |

**Gated** means a target's archive exists on a release only when that
release's full gate - format, lint, and the whole test suite - passed on that
OS and CPU, and the engine verified there. The release notes end with one line
per gated target saying whether it was green and published, or red and absent.
A red row never holds back another: the Windows x64 release always ships on
its own gate. If your platform's archive is missing from a release, that row
was red for it; the notes say so.

Not built: Windows on 32-bit x86, and Linux on musl (Alpine). A musl build
would have to be cross-compiled and shipped unexecuted: Rune needs dynamic
`dlopen` for its keyboard libraries, which on musl requires dynamic linking
against `/lib/ld-musl-x86_64.so.1`, a loader GitHub's glibc runners do not
have. Since a gated row here means the whole suite passed on that OS and CPU,
we do not publish a musl archive that no machine in our CI has ever run.
The Linux builds are made on Ubuntu 24.04 and need its glibc, 2.39, or a newer
one; they do not run on an older distribution.

There is no web, mobile, or CLI edition - only the native desktop app.

## Install

1. Download the archive for your platform from
   [GitHub Releases](https://github.com/mahyartdb/ManyProxy/releases) and
   unpack it anywhere you like: a normal folder, another drive, a USB stick.
   On Linux and macOS, in a terminal:
   `tar -xzf manyproxy-v<tag>-<target>.tar.gz`.
2. Keep the files together in one folder. It holds exactly `manyproxy` and
   `mihomo` (`manyproxy.exe` and `mihomo.exe` on Windows), `README.md`,
   `THIRD-PARTY-NOTICES.md` and `licenses/`.
3. Run `manyproxy.exe`, or on Linux and macOS `./manyproxy` from inside the
   folder. The defaults bind to loopback only.

The engine ships in the archive, so there is nothing to download or place
before the first run. See [docs/user/cores.md](docs/user/cores.md) for the
engine ManyProxy runs.

On macOS, both binaries are unsigned and not notarized. A browser download
marks them quarantined and Gatekeeper refuses them: `"manyproxy" cannot be
opened because the developer cannot be verified`. Remove the mark once, for
the whole folder, then run from a terminal:

```sh
xattr -dr com.apple.quarantine manyproxy-v<tag>-macos-arm64
./manyproxy-v<tag>-macos-arm64/manyproxy
```

A download made with `curl` or `wget` is not marked and needs no such step.

On Linux, closing the window hides to the notification area when the
desktop has a StatusNotifier host and a session D-Bus (GNOME with the
AppIndicator extension, KDE Plasma, XFCE, COSMIC, Hyprland with a bar
that supports StatusNotifier). ManyProxy needs `libxkbcommon0` and
`libwayland-client0` installed, and sealing secrets at rest needs a
running Secret Service daemon plus `secret-tool` (`libsecret-tools` on
Debian/Ubuntu): without them a config with credentials cannot be saved or
started. Where no tray host is available, ManyProxy says so and closing
falls back to a confirm naming running rows instead of hiding an
unreachable window. Run `./manyproxy` from the folder.

The beta has no code-signing story. Each target publishes its own
`SHA256SUMS-<target>.txt` (`SHA256SUMS.txt` for Windows x64), and releases
after v0.2.1 also carry Sigstore provenance and SBOM attestations; see
[SECURITY.md](SECURITY.md) for how to verify a download.

### Updating

This build does not check for updates: it never reads a release feed, and
Settings has no update switch. To update, compare your version (the footer of
Settings) with
[GitHub Releases](https://github.com/mahyartdb/ManyProxy/releases), then
replace the folder by hand with the new release (keep or move `data\` if you
want to keep the old library).

## Where data lives

Everything the app writes lives in a `data` folder **beside the ManyProxy
executable** (`manyproxy.exe` on Windows, `manyproxy` elsewhere):

| Path | Contents |
| --- | --- |
| `data\library.db` | SQLite library: configurations, groups, presets, health snapshots, usage totals |
| `data\manyproxy-export.json` | Default export path (`MANYPROXY_EXPORT` overrides it); exports are not written by this build's UI |
| `data\manyproxy-logs.txt` | Visible session logs |
| `data\library.db.bak-*`, `data\library.db.corrupt-*` | Automatic backups and quarantine copies |

(The table shows the Windows spelling; elsewhere the folder separator is `/`.)

Secrets at rest are sealed by the OS keystore for the signed-in user: Windows
DPAPI (user scope, `dpapi1:` prefix), the macOS Keychain (`keychain1:`), or
the Linux Secret Service (`secrets1:`). Logs, URLs and labels are redacted.
**Copy URLs** puts the bind and port on the clipboard, never a credential. A
library file is sealed for the user account and the system that sealed it:
copied elsewhere, it does not open.

**Uninstall = delete the folder.** There is no installer, no uninstaller, and
on Windows no registry state. Data outside the app
folder is never read or migrated. The `MANYPROXY_DB`, `MANYPROXY_EXPORT` and
`MANYPROXY_LOGS` environment variables override the paths above for testing.

## First run

1. **Add** (`Ctrl-N`) a configuration, or **Import** (`Ctrl-O`) share links, a
   file dropped on the window, clipboard text, a WireGuard `.conf`, or an
   OpenVPN `.ovpn` file.
2. Leave **Port** blank to auto-assign from the primary range `10801-10999`
   (spillover `18081-18380`), or type a port.
3. Select the row and press **Start** (`F5`), or **Start all** to start every
   row. Starting regenerates the engine config, runs the engine's own `check`,
   then (re)starts the engine. Stop with **Stop** (`Shift-F5`) or **Stop all**.
4. **Copy URLs** (`Ctrl-U`) copies both forms for the row:
   `socks5://127.0.0.1:<port>` and `http://127.0.0.1:<port>`. Point one app at
   one endpoint - apps with separate SOCKS5/HTTP fields take the matching line.
5. **Test** (`Ctrl-T`) runs a URL test against
   `http://www.gstatic.com/generate_204` (change it in Settings > Network).
   Results stay on the row (`87ms` / `dead`).

**Configs and groups**: a *config* is one proxy row with its own endpoint.
A *group* is a named folder of configs (`work`, `personal`, …) - it is not a
proxy itself and never serves. A group is either manual (you add configs to
it) or holds a subscription **link** that refreshes the configs it brought.
Groups are tabs in the title bar: click one to see only its rows. Every
config sits in exactly one group; rows without one sit under `Ungrouped`.
The **Groups** sidebar (the panel button at the right of the title bar, or
`Ctrl-Shift-B`) lists every group with its count, Refresh (linked groups
only) and Edit, and its `+` creates a group. Rename, attach a link, remove a
link or delete an empty group in the group dialog that Edit opens.

Closing the window hides it to the tray by default and keeps every endpoint
serving; change that in Settings. If the tray is unavailable, closing falls
back to a confirm that names every running row. The tray icon offers
Start all / Stop all / Show / Quit.

What runs at the next launch is decided by two switches: the app-wide
**Restore on launch** setting and each row's own switch. Both are described in
[docs/user/running.md](docs/user/running.md).

## Keyboard shortcuts

| Action | Keys |
| --- | --- |
| Add config | `Ctrl-N` |
| Import configs | `Ctrl-O` |
| Paste clipboard into Import | `Ctrl-V` |
| Start selected | `F5` |
| Stop selected | `Shift-F5` |
| Test selected | `Ctrl-T` |
| Stop Testing | `Ctrl-.` |
| Edit endpoint | `Ctrl-E` |
| Edit config | `Ctrl-Shift-E` |
| Delete selected | `Delete` |
| Extend selection up / down | `Shift-Up` / `Shift-Down` |
| Move focus up / down | `Up` / `Down` |
| Move focus to first / last row | `Home` / `End` |
| Select all visible | `Ctrl-A` |
| Focus search | `Ctrl-F` |
| Toggle inspector | `Ctrl-I` |
| Toggle console | `` Ctrl-` `` |
| Console: logs / connections / traffic | `Ctrl-1` / `Ctrl-2` / `Ctrl-3` |
| Clear selection | `Esc` |
| Copy SOCKS URL | `Ctrl-U` |
| Copy HTTP URL / Copy both | palette (no key) |
| Command palette | `Ctrl-K` |
| Refresh the scope | `Ctrl-R` |
| Show or hide the groups sidebar | `Ctrl-Shift-B` |
| Settings | `Ctrl-,` |

The same list is in Settings > Shortcuts, drawn from the same table as the
command palette. The palette lists 31 of the 33 commands; the other two are
the palette itself and Select all, which the table takes directly.

## What ManyProxy does not do

No system proxy switching, no TUN / virtual interface, no OS DNS rewrite, no
admin/elevation path, no auto-update that replaces binaries, no telemetry, and
no silent binary downloads. The network traffic the
app originates is a subscription fetch (yours, or the automatic refresh of a
subscription that has auto-refresh on), explicit `throne://remoteroute/`
fetches, and probes through your own endpoints to the visible test URL. It
reads no release feed. These are durable constraints, covered by the
`assert_no_system_mutation` test family.

## Troubleshooting

- **Engine binary not found.** Start fails with an error naming the affected
  rows, the expected file name, and every directory searched, ending with
  `ManyProxy never downloads executables silently`. Put the named exe
  (`mihomo.exe`) next
  to `manyproxy.exe` and start again. A file quarantined by antivirus surfaces
  the same way - never a silent fallback.
- **Port already in use.** The second start fails naming both configs; the first
  one keeps serving. Edit the row's Port (blank = a fresh auto port) or stop the
  other endpoint, then start again.
- **Non-loopback bind.** Any non-loopback bind (`0.0.0.0`, `::`, a LAN address)
  stops at an explicit confirm naming the config and bind before anything
  starts; dismissing changes nothing. A firewall prompt for such a bind is
  Windows' own and expected.
- **The library looks empty.** A read failure shows `Cannot load library: .`
  instead of an empty list; if the list says `No proxy configurations yet`, the
  store really has no rows.
- **Subscription refresh failed.** The subscription keeps its last-good members
  and shows the error. Common causes: unreachable URL, non-2xx response, a body
  over 8 MiB, a fetch that takes longer than 20 s, or a non-UTF-8 body.
- **SmartScreen / antivirus warning** (Windows), **Gatekeeper** (macOS).
  Unsigned fresh binaries that spawn engines and listen on loopback routinely
  trip heuristics. Verify the file against `SHA256SUMS-<target>.txt`; never
  disable antivirus. On macOS, see the quarantine step under
  [Install](#install).

## Import formats

Accepted share links: `vless://`, `vmess://` (URI and legacy base64 JSON),
`trojan://`, `ss://` / `shadowsocks://`, `hysteria2://` / `hy2://`,
`hysteria://`, `tuic://`, `wireguard://` / `wg://`, `awg://` / `amneziawg://` /
`amnezia-wg://`, `socks://` / `socks5://`, `http://`, `https://`,
`anytls://`, `naive://` / `naive+https://`, `ssh://`, `noise://`, `snell://`,
`mieru://`, `trusttunnel://`, `direct://`, `xray://`, `throne://`,
`tailscale://` (`<auth-key>@<control-url-host>[?hostname=…][&ephemeral=1]`),
and `masque://` (`<private-key>@<server>:<port>?ip=<addr>&public-key=<key>`).

Also accepted: JSON outbounds (single object, array, or full config),
SIP008 `servers[]`, limited Clash `proxies[]`
YAML, WireGuard `.conf` (one config per `[Peer]`), and OpenVPN `.ovpn` files
(the CA must be an inline `<ca>` PEM block).

Refused, with a reason: `hysteria2+realm://`, `juicity://`,
`shadowtls://` / `shadow-tls://` / `shadow_tls://`, `openvpn://` (import the
`.ovpn` file instead), `openconnect://`, and `autoselector://` - mihomo, the
one engine, has no outbound for those protocols. JSON items whose type is
`custom-config` or `extra-core` (another engine's whole config) are refused
too; a library upgraded from an earlier version deletes stored rows of those
two kinds after backing the library up.

Malformed items are listed per item as `item N (label): reason`; valid items
still land as unstarted rows, and import never starts anything. Identical
re-imports add nothing. `throne://addsub/...` lines create a subscription and
refresh it once; `throne://route/...` links import into routing presets and
`throne://remoteroute/...` URLs fetch explicitly without auto-refresh.

## Groups and links

The **Groups** sidebar (the panel button at the right of the title bar, or
`Ctrl-Shift-B`) lists every group with its count, Refresh for linked groups,
and Edit, and its `+` creates a group. The same group dialog opens from the
command palette. Each group has a name and an optional link; a group without
one is manual, a group with one refreshes the configs it brought. A refresh
keeps your renames, adds no duplicates, and keeps the last-good set on
failure. A background 5-minute tick picks up due linked groups (at most one
coalesced toast). Removing a link keeps the group and its configs.

## Share links

A `manyproxy://add/...` link opens ManyProxy from a browser, chat or the Run
box (a second launch hands the link to the running window and exits). The link
shows the import preview first, and nothing is added until you choose
`Import`. `manyproxy://addsub/...` links open the subscription intake. There
is no Share verb: nothing copies a config's credentials out of the app.

## Health, usage, and logs

Each row shows persisted health samples and data-plane usage. **Logs** opens
the engine log for the selected config with a filter field; secrets are
redacted at ingest. Health state survives restarts. `Clear test results` in
the engine bar's `⋯` menu (with a confirm) wipes the health and usage
evidence.

## Building from source

```text
cargo run                  # dev run (no admin needed for loopback defaults)
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked        # live proofs are opt-in and skipped by default
```

Live proofs need a local `mihomo.exe` plus `MANYPROXY_MIHOMO_BIN`
and `MANYPROXY_LIVE_CHECK=1`; CI runs
them from `.github/workflows/live.yml` only.
On Linux and macOS the whole gate - format, lint, the test suite and the
doctests - runs from `.github/workflows/portability.yml` on every push, to
measure portability as platform work lands. It never fails the commit; the
release workflow (`.github/workflows/release.yml`) is where the same gate
decides whether a Linux or macOS archive may exist.

The UI is built on Rune (`anomalyco/rune`, pinned by the `rune` entries in
`Cargo.toml`); `cargo run` builds it from the same lockfile.

## Reference: claim > code map (audit)

Every test named here exists in the tree at the time of writing.

| README claim | Proved by |
| --- | --- |
| The release ZIP holds exactly six files and two licences | the `bundle layout guard` in `.github/workflows/release.yml` |
| Defaults + auto port | `DEFAULT_BIND`, `DEFAULT_PROTOCOL`, `DEFAULT_GROUP`, `AUTO_PORT_START`/`END`, `AUTO_PORT_SPILL_START`/`END` in `crates/core/src/store.rs`; `auto_ports_are_unique` |
| Accepted and refused share links | `parse_link` and `VALID_LINK_SCHEMES` in `crates/core/src/import.rs`; `conf_file_holding_json_or_links_is_sniffed`, `bom_prefixed_json_parses`, `hysteria2_realm_variant` |
| Copy URLs carry the bind and port, never a secret | `proxy_urls` in `crates/core/src/store.rs`; `t06_endpoint_copy_copies_the_rows_urls` in `crates/ui/src/tests_inspector.rs` |
| Close hides to the tray by default | `CloseAction::Tray` is `#[default]` in `crates/core/src/store.rs` |
| Restore on launch needs both switches | `partition_restore` in `crates/ui/src/lifetime.rs`; `restore_on_launch_keeps_a_switched_off_flag_off` in `crates/ui/src/tests_lifetime.rs` |
| A missing engine is named, never downloaded | `EngineError::MissingBinary`; `missing_binary_error_lists_searched_dirs` in `crates/core/src/engine.rs` |
| A LAN bind confirms first | `requires_lan_confirm` and `LAN_CONFIRM_TITLE` in `crates/core/src/engine.rs` |
| No system mutation | `assert_no_system_mutation` and `mihomo_document_has_no_forbidden_keys` in `crates/core/src/engine.rs` |
| Retired row kinds are removed on upgrade | `remove_retired_engine_rows` in `crates/core/src/store.rs`; `v8_deletes_custom_and_extra_rows_after_a_backup` |
| Links mihomo cannot serve are refused at import | `unservable_protocol` and `unsupported_protocol_guidance` in `crates/core/src/import.rs`; `t08_exotic_fates_reject_direct_lands` |
| Dialogs share one footer shape | `dialog_footers_audit_every_plain_dialog` in `crates/ui/src/tests_dialog.rs` |
