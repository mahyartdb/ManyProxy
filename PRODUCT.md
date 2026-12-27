# Product

<!-- impeccable:product-schema 1 -->

## Platform

desktop (Windows 10/11 64-bit and Windows 11 on ARM; gated Linux x64/arm64 and macOS Apple-silicon/Intel release rows that ship only when the full gate is green on that OS - Rune app (anomalyco/rune, pinned rev) - outside the web/ios/android/adaptive schema, so no mobile or web native references apply)

## Users

Solo Windows user managing a personal pool of proxy configurations. They add configs manually, import share links/files/subscriptions, organize rows into groups, and serve each config on its own `127.0.0.1:<port>` endpoint (SOCKS5 + HTTP) to point individual apps at. They start, stop, test, and inspect endpoints one row at a time, and value local control with no system-wide side effects.

## Product Purpose

ManyProxy is a local-only proxy library: store configs, import share links, refresh subscriptions, and serve each config on its own loopback endpoint. It exists so a user can run and probe personal proxy endpoints without ever changing system proxy settings, network routing, DNS, or installing services/drivers. Success means the user can point apps at `socks5://127.0.0.1:<port>` / `http://127.0.0.1:<port>` and trust that nothing outside the app folder and its own data file was touched.

## Positioning

Local-only, zero system mutation — a claim a neighboring proxy client could not truthfully copy while offering system proxy switching, TUN interfaces, or silent component downloads. ManyProxy never touches the system proxy, TUN/virtual interfaces, OS DNS, routing rules, elevation paths, telemetry, or silent binary downloads. Each running config serves exactly one loopback endpoint; everything else (import breadth, subscriptions, health evidence) serves that core.

## Operating Context

Windows 10/11 64-bit desktop app (Rune), run via `cargo run` in dev or the built exe; the same build ships for Windows 11 on ARM, and as gated release rows for Linux x64/arm64 and macOS Apple silicon. The app executable and its one engine binary (`mihomo`) sit in the same folder, and the release archive (ZIP, or `.tar.gz` off Windows) ships both. Resolution is app-dir only, never `PATH`. Data lives in a local user-owned SQLite file; secrets at rest are sealed by the OS keystore (Windows DPAPI, macOS Keychain, Linux Secret Service). Core workflows: Add dialog (Name and Group under Identity, the protocol picker under Protocol, then the protocol's own guided fields, then Endpoint with bind + port and auto-assign; the params JSON editor is a separate Advanced sheet, folded shut by default), Import (paste imports directly when the content parses cleanly, files and drag-drop otherwise, preview only for ambiguous multi-source), Subscriptions manager (label, URL, group, auto-refresh with per-subscription radio intervals), per-row Start/Stop/Test/Copy URLs/Logs (Test is the URL test against the Settings test URL; there is no separate Ping verb, and no Export or Share verb ships), bulk bar for multi-select. Each library row also edits its own loopback bind + port inline (Enter commits, Esc reverts) with per-row Start/Stop and Edit in the same row; upstream and secrets stay dialog-owned. Shortcuts ride the buttons: Add `Ctrl-N`, Import `Ctrl-O`, Start `F5`, Stop `Shift-F5`, Test `Ctrl-T`, Copy SOCKS URL `Ctrl-U` — plus a `Ctrl-K` command palette. There is no Help menu. Closing the window hides to the tray by default and keeps every endpoint serving; with the tray unavailable it falls back to a confirm naming running rows. No admin rights needed for default loopback use.

## Capabilities and Constraints

Confirmed: per-config loopback endpoints (SOCKS5 + HTTP, bind + port only, never credentials over copy); broad import grammar (vless, vmess, trojan, shadowsocks, hysteria v1/v2, tuic, wireguard/awg URIs and `.conf`, socks, http/https, anytls, naive, ssh, noise, snell, throne links, xray links, mieru, trusttunnel, direct, `tailscale://` and `masque://` links, JSON outbounds, SIP008, limited Clash YAML, `.ovpn` files); links whose protocol mihomo has no outbound for are refused at import with the cause (juicity, shadowtls, openconnect, autoselector; openvpn points at the `.ovpn` file); subscription refresh that preserves renames, avoids duplicates, and keeps last-good members on failure; per-endpoint health (URL test against the visible Settings test URL) and persisted data-plane usage; per-config routing presets (a global default, per-config overrides, a rule editor, and re-applied live to every serving row a change reaches); explicit LAN-bind confirm for any non-loopback bind with post-start warning toast.

Durable prohibitions (must survive all future work): no system proxy switching, no TUN/virtual interface, no OS DNS rewrite, no admin/elevation path, no auto-update replacing binaries, no telemetry, no silent binary downloads. Routing is allowed only inside each config's own loopback listener: a per-config routing preset compiles to mihomo `IN-PORT` rules for that endpoint, so a direct/bypass rule applies to that endpoint's traffic alone, never to the system's routes, DNS, or proxy settings, and no preset can reach outside the app. Only one kind of request is automatic: the refresh of a subscription whose auto-refresh is on. Every other request is user-initiated.

Explicitly undecided: future surfaces beyond the current library/detail/dialog flow. (Decided: the dense-table spike is gone, and the card list is the only library view. Scope decisions live in Out of Scope below.)

## Out of Scope

Ratified never-builds. Do not ticket them, do not build them, and do not present them as features.

- Adblock toggle.
- Hijack-dns anything, including intake special-casing and guidance strings. Presets containing it fail the generic unknown-action error.
- Auto-selector pools. The intake refusal stays.
- Front and landing per-group chain hops.
- QR screen scan. The typed refusal stays.
- Per-app process dashboard. The stock clash API has no process attribution, and faking it is banned.
- Installers. One folder you unpack and move: a ZIP on Windows, a `.tar.gz` on Linux and macOS. Nothing is installed.
- Scheduler-task autostart. HKCU Run is the only autostart mechanism this product will use; no build has shipped one since the previous interface was removed, so treat autostart as unbuilt until it lands through that door.
- System proxy, TUN, DNS hijack, and insecure fake-IP machinery.
- Geo-asset auto-download.
- WARP cloud registration.
- HWID and `x-device-*` headers.
- Full-config clipboard copies. **Copy URLs** puts `bind:port` on the clipboard and never a credential. The inbound `manyproxy://add/` link is import-only today: no Share verb or QR code ships, so nothing copies a config's credentials out of the app.
- A crash-time stderr-to-disk stencil.
- A `running.marker` file.

Parked candidates, each needs its own decision before work starts: a language picker plus the first translated locale (the catalogue is `rune-i18n` JSON at `crates/ui/locales/app/<locale>.json`, with English extracted; a translation is now pure authoring of one more locale file plus a Settings row), a Download Profiles country menu, remote-preset auto-update with per-preset `last_update` stamps, a traffic hour-bucket history database, a beta-channel update setting, and QR codes that carry the share link itself. No share link or QR code ships today; if one lands, each QR code must carry a credential-free contact string (SOCKS or HTTP), never the share link.

Parked with a written decision (B10): a signed in-app update download. An honest version is a detached Ed25519 signature over the artifact with the public key compiled in, verified before the published hash, refusing a tampered file with the signer's fingerprint in the message, and rotating keys without a new binary. It cannot land as written: it overturns two ratified rules on this page — "no auto-update replacing binaries" and "Installers. ZIP only" — and the rotation requirement forces a user-visible trust root that does not exist yet (a data-folder trusted-keys file, a Settings row for it, and a refuse-an-unknown-signer flow), which is a policy decision, not a dependency choice. Reviving it needs the owner to overturn those two rules and ratify the trust root first; the shape to build is recorded here so the analysis is not lost. No update check ships: this build has no release-feed client, and the version shows in the Settings footer and nowhere else.

Future epics live as outlines on the GitHub tracker and need a grilling session each: #5 (a user-owned single Go core from the ThroneCore lineage; its packing half is settled, since one mihomo engine now ships instead of three sidecars) and #6 (the linux/macOS port). For #6 the keyring backends, the Linux StatusNotifier tray, and gated release rows for Linux x64/arm64 and macOS arm64/Intel are landed and green on the full cross-platform gate. Still ungrilled and open in #6: per-OS autostart and a macOS `.app` bundle versus the bare folder; a Linux musl row is deliberately not built because Rune's dynamic `dlopen` needs a musl loader no GitHub runner has, so the asset could never pass the gate on the OS it ships for.

## Brand Commitments

Name and window title: ManyProxy (single branding seam, `APP_TITLE`). Voice: honest, explicit copy — toasts state true outcomes (`Nothing to start — the library is empty`, `"<name>" is already stopped`), errors name rows plus expected files/directories, destructive and LAN actions confirm by naming affected rows. No logo, typeface, palette, or mascot commitments established.

## Evidence on Hand

- `README.md`, including the claim → code map table (audit anchor for toolbar, defaults, formats, toasts, subscriptions, endpoints, health, missing-binary/LAN/no-mutation behavior). Its Export, Share, Ping and QR passages describe verbs this build does not ship; treat this page over them until they are corrected.
- Release-gate scenarios (live egress, snapshot diff, no residue) pinned by hermetic tests such as `mihomo_document_has_no_forbidden_keys` in `crates/core/src/engine.rs`, which proves through `assert_no_system_mutation` that the generated document carries no key that could change the system's network.
- Hermetic test suite including `assert_no_system_mutation` scans and import-grammar coverage.
- Absences future work must not fabricate: no testimonials, customers, benchmarks, pricing, or licensing claims exist.

## Product Principles

1. Local-only, always — if a feature needs system mutation, elevation, or a driver, it does not ship.
2. Honest state over silent action — confirms name affected rows, failures list per item, toasts never claim clean sweeps.
3. Nothing acquired silently — binaries are placed by the user, never downloaded; updates never replace executables behind the user's back.
4. Secrets stay sealed - the platform's own store at rest (Windows DPAPI, the macOS Keychain, the Linux Secret Service), redacted URLs and logs, clipboard carries binds and ports, never credentials.
5. Density serves the task — this is an Operate tool; scanability, consistent affordances, and keyboard-visible shortcuts outrank expression.
