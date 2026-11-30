# ManyProxy — Packaging Notes

## Windows 10/11 64-bit (the supported platform)

- **Portable first**: the app is one exe plus sidecar binaries **alongside
  the exe in the app directory** (never in system paths, never downloaded):
  `sing-box` (stock), `sing-box-awg` (the fork for AmneziaWG/Noise/XHTTP rows
  only), `xray` (rows that need Xray's own features). The release ZIP ships
  all three. An extra-core executable is the user's own: any number of
  extra-core configs may serve, each on its own process, all app dir only and
  unprivileged.
- **Resolution order**: app directory ONLY, never `PATH` (the bundled cores
  must be the placed binaries, not whatever the environment resolves;
  `resolve_extra_binary_in` looks in the app dir and nowhere else). A missing
  binary is a typed  error naming the rows + the expected file + every directory searched — the
  app never fetches an executable silently (asserted by
  `missing_binaries_state_never_downloads`).
- **Installer vs portable**: either shape works as long as the sidecars ship
  next to the exe. No registry keys, no services, no drivers, no system
  proxy/DNS/route writes — so there is nothing to roll back on uninstall
  beyond the app folder + the local data file.
- **No admin for default use**: loopback binds need no elevation. LAN binds
  (`0.0.0.0`, `::`, any non-loopback literal) need no elevation either on
  Windows for high ports, but they pass an explicit confirm gate
  (`requires_lan_confirm` + `LAN_CONFIRM_TITLE` dialog) plus a post-start
  warning. Firewall prompts for LAN binds are the OS's own and are expected.
- **Data**: local SQLite (user-owned file). The Export dialog writes
  user-owned JSON only after an explicit confirm, and only to
  `Store::default_export_path()` (`MANYPROXY_EXPORT` override, else
  `manyproxy-export.json` next to the library file); cancel writes nothing.
  The confirm surfaces `export_warning_text()` verbatim
  (asserted by `export_warning_names_secret_classes`).
- **Window close with running endpoints**: closing the window hides to the
  system tray instead of killing proxies (`ManyProxy · N running` tooltip;
  Show / Start all / Stop all / Quit menu; left-click shows). Endpoints keep
  serving behind the icon; Quit stops every endpoint and exits with no
  orphans. If the shell refuses the tray icon, the close falls back to a
  confirm naming every running row — OK stops all endpoints and closes,
  Cancel keeps them running. Never a silent kill, never a tray without hide.
- **Opt-in autostart, no silent registry writes**: the app registers nothing
  by itself. The Settings dialog offers two explicit opt-ins, both default
  off: "Start with Windows" (writes `HKCU\Software\Microsoft\Windows\
  CurrentVersion\Run\ManyProxy = "<exe>"`, removing the value on opt-out)
  and "Restore running endpoints on launch" (restarts the snapshotted
  running set; loopback rows start directly, LAN-bound rows still need their
  confirm). Registry is touched only through the checkbox; tests use temp
  keys, never the real Run key.

## AV / heuristic expectations

- Unsigned fresh binaries + process-spawning (sidecars) + loopback listeners
  routinely trip heuristics (generic "trojan"/"hacktool" labels,
  SmartScreen reputation warnings). Mitigations: code-sign the exe when a
  cert exists, publish SHA-256 hashes per release, keep sidecar spawning
  visible (named child processes, one per core), never pack/obfuscate.
- A quarantine hit on a sidecar surfaces as a typed missing/crash error
  naming the binary — never a silent fallback to a different egress
  (boundary: **Never** silently fall back).

## Non-goals with rationale (spec)

- **macOS quarantine / setuid**: not a supported platform today (Windows only). If a
  macOS build lands later, expect Gatekeeper quarantine on unsigned sidecars
  (`xattr -d com.apple.quarantine` / notarization story then). No setuid is
  ever needed: loopback + high-port LAN binds require no privilege.
- **Linux SUID-for-TUN**: ManyProxy has no TUN/virtual-interface mode and no OS DNS
  rewrite (spec non-goals), so no privileged helper, no SUID, no capabilities
  (`cap_net_admin`, …) are required. If TUN ever lands, it needs its own
  privilege design + ticket — this release must not grow one by accident
  (asserted by `binary_resolution_never_elevates_or_downloads` and the
  `assert_no_system_mutation` scan over every generated config).
- **Auto-update that replaces binaries**: prohibited. Updates are manual
  installs; the app never replaces its own or sidecar executables
  (boundary: **Ask first** for anything new; **Never** silent replacement).
- **Telemetry**: none. Network calls are user-initiated subscription refreshes
  (user-supplied URLs, generic errors that never echo the URL), health probes
  through the user's own running endpoints to the user-visible test URL, and
  one release-feed read per week at launch (Settings → Updates can turn it
  off). No analytics and no crash reporting.
