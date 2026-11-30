# ManyProxy

ManyProxy is a Windows desktop app for a personal library of proxy
configurations. It stores the configs, imports share links, files and
subscriptions, and serves each config on its own loopback endpoint -
`socks5://127.0.0.1:<port>` and `http://127.0.0.1:<port>` - so individual apps
can be pointed at the proxy they need. Health testing (URL test, TCP ping)
shows which endpoints actually work.

It is local-only by design: **no system proxy, no TUN interface, no DNS rewrite,
no elevation.** Nothing outside the app folder and its own data folder is
changed.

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
   `manyproxy.exe`, `sing-box.exe`, `sing-box-awg.exe`, `xray.exe`,
   `README.md`, `THIRD-PARTY-NOTICES.md` and `licenses/`.
3. Run `manyproxy.exe`. No installer, no administrator rights, no AppData or
   Program Files writes - the defaults bind to loopback only.

The engines ship in the ZIP, so there is nothing to download or place before
the first run. See [docs/user/cores.md](docs/user/cores.md) for which engine
serves which config, and for running an engine of your own.

The beta has no code-signing story. Each release publishes `SHA256SUMS.txt`
plus Sigstore provenance and SBOM attestations; see
[SECURITY.md](SECURITY.md) for how to verify a download.

### Updating

ManyProxy checks for a newer release once a week at launch and shows
`Update available - Tools > Check for updates` in the status bar; clicking it
opens the update dialog. Turn the weekly check off in **Settings > Updates**.

There is no auto-update. Replace the folder by hand with the new release (keep
or move `data\` if you want to keep the old library).

## Where data lives

Everything the app writes lives in `data\` **beside `manyproxy.exe`**:

| Path | Contents |
| --- | --- |
| `data\library.db` | SQLite library: configurations, subscriptions, presets, health snapshots, usage totals |
| `data\manyproxy-export.json` | Default export path; written only after you confirm the plaintext-secret warning |
| `data\manyproxy-logs.txt` | Visible session logs |
| `data\library.db.bak-*`, `data\library.db.corrupt-*` | Automatic backups and quarantine copies |

Secrets at rest are sealed with Windows DPAPI (user scope, `dpapi1:` prefix),
and logs, URLs and labels are redacted. **Copy URLs** puts the bind and port on
the clipboard, never a credential; **Share** copies a link that does carry
credentials, behind a confirm that says so.

**Uninstall = delete the folder.** There is no installer, no uninstaller, and no
registry state beyond the opt-in HKCU Run autostart entry. Data outside the app
folder is never read or migrated. The `MANYPROXY_DB`, `MANYPROXY_EXPORT` and
`MANYPROXY_LOGS` environment variables override the paths above for testing.

## First run

1. **Add** (`Ctrl-N`) a configuration, or **Import** (`Ctrl-O`) share links, a
   file dropped on the window, clipboard text, or a WireGuard `.conf`.
2. Leave **Port** blank to auto-assign from the primary range `10801-10999`
   (spillover `18081-18380`), or type a port.
3. Select the row and press **Start** (`F5`), or **Start all** to start every
   row. Starting regenerates the engine config, runs the engine's own `check`,
   then (re)starts the engine. Stop with **Stop** (`Shift-F5`) or **Stop all**.
4. **Copy URLs** (`Ctrl-U`) copies both forms for the row:
   `socks5://127.0.0.1:<port>` and `http://127.0.0.1:<port>`. Point one app at
   one endpoint - apps with separate SOCKS5/HTTP fields take the matching line.
5. **Test** (`Ctrl-T`) runs a URL test against
   `http://www.gstatic.com/generate_204`; **Ping** does a TCP ping. Results stay
   on the row (`87ms` / `dead`).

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
| Copy URLs | `Ctrl-U` |
| Command palette | `Ctrl-K` |
| Update the current scope | `Ctrl-R` |

The same list appears in the About dialog and Settings > Shortcuts. The command palette lists 32 of the 45 actions; the rest are the palette itself, the console tab keys, and single-row verbs that live in the row menu. Every action's shortcut is in this table.
palette lists most actions; every action's shortcut is in this table.

## What ManyProxy does not do

No system proxy switching, no TUN / virtual interface, no OS DNS rewrite, no
routing-rule editor, no admin/elevation path, no auto-update that replaces
binaries, no telemetry, and no silent binary downloads. The network traffic the
app originates is a subscription fetch (yours, or the automatic refresh of a
subscription that has auto-refresh on), the GitHub release feed (once a week at
launch, or when you press **Check for updates**; Settings > Updates can turn the
weekly read off), explicit `throne://remoteroute/` fetches, and probes through
your own endpoints to the visible test URL. These are durable constraints,
covered by the `assert_no_system_mutation` test family.

## Troubleshooting

- **Engine binary not found.** Start fails with an error naming the affected
  rows, the expected file name, and every directory searched, ending with
  `ManyProxy never downloads executables silently`. Put the named exe
  (`sing-box.exe`, `sing-box-awg.exe`, `xray.exe`, or your extra-core exe) next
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
`shadowtls://` / `shadow-tls://` / `shadow_tls://`, `mieru://`, `juicity://`,
`trusttunnel://`, `direct://`, `xray://`, and `throne://`.

Also accepted: sing-box outbound JSON (single object, array, or full config),
Xray `protocol`-shaped objects, SIP008 `servers[]`, limited Clash `proxies[]`
YAML, and WireGuard `.conf` (one config per `[Peer]`).

Refused, with a reason: `hysteria2+realm://`, `openvpn://`, `tailscale://`,
`masque://`, and `openconnect://`.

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

## Export

**Export** (the action bar's overflow menu, or the command palette) opens a
confirm that shows the plaintext warning verbatim (_"Export carries private
keys, tokens, and passwords in plaintext. Anyone with this file can use your
proxies - store it somewhere safe."_) plus a preview `N config(s) > <path>`.
Confirm writes JSON (configs + subscriptions) to the default export path; cancel
writes nothing.

## Share links

A row's **Share** action copies a `manyproxy://add/...` link that carries the
config's credentials; its confirm says so, and shows a QR code for each
credential-free endpoint URL as an alternative. To open such links from a
browser, chat, or Windows Run, turn on **Settings > General > Handle
manyproxy:// links**. ManyProxy registers itself as the `manyproxy://` handler
for your Windows account; opening a link then launches ManyProxy and shows the
same Add preview a pasted link would. The switch's help line says whether the
registration points at this exe, and turning it off removes it.
`manyproxy://addsub/...` links open the subscription intake.

## Health, usage, and logs

Each row shows persisted health samples and data-plane usage. **Logs** opens
the engine log for the selected config with a filter field; secrets are
redacted at ingest. Health state survives restarts; the health and usage
counters can be cleared from Settings > Maintenance.

## Building from source

```text
cargo run                  # dev run (no admin needed for loopback defaults)
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked        # live proofs are opt-in and skipped by default
```

Live proofs need a local `sing-box.exe` plus `MANYPROXY_SINGBOX_BIN`,
`MANYPROXY_LIVE_CHECK=1` and (for traffic) `MANYPROXY_LIVE_TRAFFIC=1`; CI runs
them from `.github/workflows/live.yml` only.

## Reference: claim > code map (audit)

Every test named here exists in the tree at the time of writing.

| README claim | Proved by |
| --- | --- |
| The release ZIP holds exactly six files and two licences | the `bundle layout guard` in `.github/workflows/release.yml` |
| Defaults + auto port | `DEFAULT_BIND`, `DEFAULT_PROTOCOL`, `DEFAULT_GROUP`, `AUTO_PORT_START`/`END`, `AUTO_PORT_SPILL_START`/`END` in `crates/core/src/store.rs`; `auto_ports_are_unique` |
| Accepted and refused share links | `parse_link` and `VALID_LINK_SCHEMES` in `crates/core/src/import.rs`; `conf_file_holding_json_or_links_is_sniffed`, `bom_prefixed_json_parses`, `hysteria2_realm_variant` |
| Copy URLs carry the bind and port, never a secret | `proxy_urls` in `crates/core/src/store.rs`; `copy_urls_carry_binds_not_secrets` in `crates/ui/tests/engine.rs` |
| Share warns that its link carries credentials | `share_warning` in `crates/ui/src/dialog/qr.rs`; the `share-warning` id in `crates/ui/src/app/open.rs` |
| Close hides to the tray by default | `CloseAction::Tray` is `#[default]` in `crates/core/src/store.rs` |
| Restore on launch needs both switches | `partition_restore` in `crates/ui/src/tray.rs`; `restore_on_launch_keeps_a_switched_off_flag_off` in `crates/ui/tests/filters.rs` |
| Export warns before writing plaintext | `export_warning_text` and `export_warning_names_secret_classes` in `crates/core/src/store.rs` |
| A missing engine is named, never downloaded | `EngineError::MissingBinary`; `missing_binaries_state_never_downloads` in `crates/core/src/engine.rs` |
| A LAN bind confirms first | `requires_lan_confirm` and `LAN_CONFIRM_TITLE` in `crates/core/src/engine.rs` |
| No system mutation | `assert_no_system_mutation` and `session_fingerprint_roundtrip_proves_no_residue` in `crates/core/src/engine.rs` |
| Dialogs share one footer shape | `dialog_footers_audit_every_plain_dialog` in `crates/ui/tests/library.rs` |
