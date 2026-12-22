# ManyProxy

ManyProxy is a Windows desktop app for a personal library of proxy
configurations. It stores the configs, imports share links, files and
subscriptions, and serves each config on its own loopback endpoint -
`socks5://127.0.0.1:<port>` and `http://127.0.0.1:<port>` - so individual apps
can be pointed at the proxy they need.

It is local-only by design: **no system proxy, no TUN interface, no DNS rewrite,
no elevation.** Nothing outside the app folder and its own data folder is
changed. Health testing (URL test) shows which endpoints actually work.

## Supported platform

- **Windows 10/11, x64 (windows-amd64)** - the only supported target today.
- `windows-arm64` is drafted behind a gated release row (see
  `.github/workflows/release.yml`); it is not supported yet.
- Linux and macOS are tracked as an aspiration only (issue
  [#6](https://github.com/mahyartdb/ManyProxy/issues/6)), not supported.

There is no web, mobile, or CLI edition - only the native desktop app.

## Install (portable ZIP)

1. Download `manyproxy-v<tag>-windows-amd64.zip` from
   [GitHub Releases](https://github.com/mahyartdb/ManyProxy/releases) and unzip it
   anywhere you like (a normal folder, another drive, a USB stick).
2. Keep the unzipped files together in one folder. The ZIP holds exactly
   `manyproxy.exe`, `mihomo.exe`, `README.md`, `THIRD-PARTY-NOTICES.md` and
   `licenses/`.
3. Run `manyproxy.exe`. No installer, no administrator rights, no AppData or
   Program Files writes - the defaults bind to loopback only.

The engines ship in the ZIP, so there is nothing to download or place before
the first run. See [docs/user/cores.md](docs/user/cores.md) for the engine
ManyProxy runs.

The beta has no code-signing story. Each release publishes `SHA256SUMS.txt`
plus Sigstore provenance and SBOM attestations; see
[SECURITY.md](SECURITY.md) for how to verify a download.

### Updating

This build does not check for updates: it never reads a release feed, and
Settings has no update switch. To update, compare your version (the footer of
Settings) with
[GitHub Releases](https://github.com/mahyartdb/ManyProxy/releases), then
replace the folder by hand with the new release (keep or move `data\` if you
want to keep the old library).

## Where data lives

Everything the app writes lives in `data\` **beside `manyproxy.exe`**:

| Path | Contents |
| --- | --- |
| `data\library.db` | SQLite library: configurations, subscriptions, presets, health snapshots, usage totals |
| `data\manyproxy-export.json` | Default export path (`MANYPROXY_EXPORT` overrides it); exports are not written by this build's UI |
| `data\manyproxy-logs.txt` | Visible session logs |
| `data\library.db.bak-*`, `data\library.db.corrupt-*` | Automatic backups and quarantine copies |

Secrets at rest are sealed with Windows DPAPI (user scope, `dpapi1:` prefix),
and logs, URLs and labels are redacted. **Copy URLs** puts the bind and port on
the clipboard, never a credential. A library file is sealed for the user
account and the system that sealed it: copied elsewhere, it does not open.

**Uninstall = delete the folder.** There is no installer, no uninstaller, and no
registry state. Data outside the app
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
| Show or hide the left nav | `Ctrl-Shift-B` |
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
- **SmartScreen / antivirus warning.** Unsigned fresh binaries that spawn
  engines and listen on loopback routinely trip heuristics. Verify the file
  against `SHA256SUMS.txt`; never disable antivirus.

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

## Subscriptions and auto-refresh

The **Subscriptions** manager is reached from the nav's **Sources** entry
(Manage sources) and from the command palette. Each subscription has a label,
a URL, a group and its own **Auto-refresh** switch, and shows the redacted
URL, member count, last error, and per-item failures, with Refresh /
Auto on|off / Remove. A refresh keeps your renames, adds no duplicates, and
keeps the last-good set on failure. A background 5-minute tick picks up due
subscriptions (at most one coalesced toast).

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
Cross-OS `cargo check` runs on Linux and macOS from
`.github/workflows/portability.yml` to measure portability as platform work
lands.

The UI is built on Rune (`anomalyco/rune`, pinned via the
`[patch]` table in `Cargo.toml`); `cargo run` builds it from the same lockfile.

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
