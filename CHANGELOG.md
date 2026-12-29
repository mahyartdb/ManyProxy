# Changelog

All notable changes to ManyProxy are recorded here. The format follows Keep a Changelog 1.1.0. Ticket boards live by the artifact lifecycle in `AGENTS.md`. A board exists while work is in flight and is deleted when its outcome lands here.

## [Unreleased]

### Added

- Routing presets are applied. A config's rules now reach mihomo: its own preset if it has one, else the global default. Two global defaults ship: `Bypass LAN & localhost` sends local addresses direct and everything else through the config's proxy, and `Proxy all` sends everything through the proxy. Five one-click starters cover AI and dev tools, streaming, social, local network and tracker blocking, and the New preset dialog fills a draft from any of them in one click. A config can also override the default from its right-click menu or the inspector. A multi-hop chain refuses a preset with direct rules and says to use `Proxy all`, because a direct rule would skip the chain's later hops. Changing a preset, the global default, or a config's attachment applies to the serving configs it reaches at once, without a restart; a config whose engine refuses the new rules keeps its previous ones and says so.
- Routing presets open from the nav. The manager lists each preset with how many rules it has and how many configs use it; a preset can be created, edited, removed, attached to a config and detached. Removing one asks first and detaches it from every config that used it. A preset's rules are edited one rule at a time: each has an action chosen from a fixed list and fields for what it matches.
- Tailscale and MASQUE are served: mihomo has outbounds for both. A tailscale config joins the mesh its `auth-key` was issued for; a MASQUE config carries its SEC1 keys and tunnel address. New link grammars: `tailscale://<auth-key>@<control-url-host>` and `masque://<private-key>@<server>:<port>?ip=<address>&public-key=<key>`, and both protocols have their own fields in the config dialog.
- Settings is a page in the window, opened from `Settings` at the bottom of the left nav, from `Ctrl+,`, or from the command palette. It has four sections: Appearance, Behaviour, Network and Shortcuts, and a search field that narrows it to the settings whose words match. A change is saved as you make it. Appearance holds the appearance (System, Light or Dark), the accent colour in seven presets, the text size from 100% to 150% in steps of 5%, and the row density. Behaviour holds the tray icon, what the close button does, `Restore on launch`, and how many log lines the console keeps. With the tray icon off, closing the window always quits, and `Close button` says so until the icon is back on. Network holds the test URL and the test timeout. Shortcuts lists every command, each beside the key it has. This version has no client that could read a release feed, so Settings offers no update check and its footer carries the version only.
- The window now lives in the notification area. With the tray icon on, closing the window keeps every config serving and hides the window; double-click the icon or choose `Show` to bring it back. Its menu is `Show`, `Start all`, `Stop all` and `Quit`, and its tooltip is the same `3 serving` the engine bar shows. With the tray icon off, closing quits. With either, quitting while configs are serving asks first and names each one, and the answer is on `Cancel`.
- `Restore on launch` now needs a config's own `Start with ManyProxy` switch as well as the app-wide setting. Starting a config turns its switch on and stopping turns it off, so the switch records what you mean to keep serving. A config you stopped before closing is not brought back, and launching never turns a switch back on.
- `manyproxy://add/` links open ManyProxy from a browser, a chat or the Run box. A link arrives from outside the app, so it opens the import preview and nothing is added until you confirm. Opening ManyProxy a second time brings the window you already have back instead of starting a second copy.
- The command palette (`Ctrl+K`) lists every command, the selected configs' commands first. A command that needs a selected config is never greyed out: it says what it needs, and choosing it with nothing selected tells you what to select in the status line.
- Subscription URLs can be `https://`. The fetch transport speaks TLS, and every guard it had is unchanged: redirects are followed by hand with the policy checked at every hop, the body stays capped, and the address dialled is the one the policy validated.
- The row menu acts on the whole selection when the right-clicked row is part of one, and gains `Test`, `Edit` and `Delete`.
- The row menu gains `Move to group`, also in the command palette. Choosing the group the row is already in changes nothing.
- If the last exit was not clean, the next launch says so once, naming how many configs were still marked serving.
- Configs that are serving are re-tested every 60 seconds while the window shows, so their health figures stay current without a press.
- A panic writes a crash report into the app-data folder before the app goes down.
- The config dialog guides each protocol's fields again: constrained choices for network, TLS and transport, per-protocol blocks with their fields, WireGuard and AmneziaWG key generation and UUID generation, the chain hop picker validating hops exactly as the store does, and a help line on every field. The Advanced JSON editor stays beside it, and edits in either fold into the other.
- The window, the taskbar and the tray carry the app icon.
- CI and the live mihomo proofs now run on every push to `integration` as well as `master`.
- Releases carry Linux and macOS builds as gated targets: Linux on x64 and arm64, and macOS on Apple silicon. Each is a `.tar.gz` holding the same files as the Windows ZIP, and it appears on a release only when the format check, the lint, the whole test suite and the doctests passed on that OS and CPU, and the engine verified there. The release notes end with one line per gated target saying whether its build was green and published or red and absent. A red target never holds back another, and the Windows x64 release always ships on its own. Linux on musl, 32-bit Windows and Intel macOS are not built. On macOS the two binaries are unsigned, so the first launch needs the quarantine mark removed; the README gives the one command.
- Windows on ARM is supported. It had been called a draft while its release row was green in three rehearsals and its ZIP shipped in three releases.
- Linux on x64 and ARM64 and macOS on Apple silicon and Intel have gated release rows: each builds a `.tar.gz` with the two binaries executable, and it appears on a release only when the format check, the lint, the whole test suite and the doctests passed on that OS and CPU and the pinned engine verified there. The release notes end with one line per gated target saying whether it was green and published or red and absent; a red target never holds back another. Linux on musl and 32-bit Windows are not built.
- On Linux the window now hides to the notification area when the desktop has a StatusNotifier host and a session D-Bus; where it has none, closing falls back to the confirm naming running rows.

### Changed

- The three engines (sing-box, the AmneziaWG fork of it, and Xray) are replaced by one, mihomo. Every protocol they served is still served, and Mieru, TrustTunnel, Tailscale and MASQUE are served too. The engine files in the release ZIP go from about 81 MB to about 22 MB. On first start after the upgrade, ManyProxy closes any engine process the previous version left running, and the three old executables can be deleted.
- Chains no longer reserve a bridge port behind each hop. A chain is one config with one endpoint.
- VLESS configs that use `encryption` connect much less often than before. Import and start still work; expect most connection attempts through such a config to fail.
- A config of the custom-config kind, which held a hand-written sing-box or Xray config, and a config of the extra-core kind, which named an executable ManyProxy does not ship, are removed. On first start after this change the library is backed up beside itself, then both kinds are deleted from it, and a notice says how many configs were removed and where the backup is. Neither kind can be added again: mihomo is the one engine, and a config written for another engine could never serve.
- `juicity://` and `shadowtls://` links are refused at import: mihomo has no outbound for either protocol, so a config made from such a link could never serve. Refusals name the real cause; the wording no longer mentions engines ManyProxy no longer runs.
- `openvpn://` links are refused with the way to import: OpenVPN has no share link, so import the `.ovpn` file.
- The top bar repeats nothing: the window title and the library count are gone from it, and its count of how many configs the view holds shows only while a filter or a search narrows the view. `Start` or `Stop` sits with the bar's actions and follows the selection, at one width for either word; the filter row shows `Clear` only while a filter is active.
- The table's Name column is as wide as the longest name in the library and no wider, and the space the columns leave falls after the last one, where a row's actions sit at the table's edge. A Name width you dragged or fitted is kept as before.
- The Endpoint column shows the address, host first. Endpoints sort numerically, and the Health and Traffic headers sort by their live figures.
- Each config's state is a round dot: bright while serving, a hollow ring while stopped, a spinner while starting, red when failed.
- The Traffic column names its figures `TX` and `RX`, and a stopped row shows its zeros.
- The source strip shows a quota bar with its figures.
- A confirm that acts on four or more configs states the count instead of listing every name.
- The window's own copy now comes from one catalogue, so other languages can follow as data. This release ships English only. The English wording is unchanged, except two command tooltips where the shortcut now renders as a keycap instead of a sentence. Some library-formatting helpers in core still hold their words directly.
- The window remembers its size and place between launches. It is saved once it holds still, never while maximised, and comes back clamped to the display.
- A data folder that refuses a write raises one standing banner naming the folder, until a write succeeds.
- Pressing a connection's endpoint in the console copies that endpoint.
- Deleting a config whose engine refused to stop keeps the config in the library, still serving, and says the delete failed; the row is no longer removed behind a refused stop.
- The stopped mark's stroke in light mode is a step darker so it meets the 3:1 contrast floor against the paper, and against a selected row in either appearance.
- A config's name leads its row in the strong ink over its muted second line, and the first-run card has the same quiet fill as the Settings cards instead of an accent bar.
- Dependency vulnerabilities are fixed and gated by `cargo-audit`/`cargo-deny`, the test suite runs under `cargo-nextest`, and release artifacts now carry signed provenance/SBOM attestations produced by least-privilege jobs with committed engine digests.
- The library now builds against the same version of the Windows API bindings as the engine's dependencies, so a dependency update can no longer leave the two out of step.
- A config whose stored secret this system cannot open, such as one from a library file copied from another computer, can be deleted. It could not be, so the only way rid of it was the whole library.
- The bundled SQLite moves to 3.54.1 with its Rust binding, and five other dependencies take a patch or minor update. A library written by the previous version opens, reads and writes under the new one.
- Every push now measures whether the workspace compiles on Linux and macOS, package by package. It measures and does not gate: no build of the app exists for either system yet.
- The UI moves to the new Rune and rune-kit revision: the old vendored windowing patches are gone, the app trims Rune's default media, web and extra-codec features to the set it uses, dividers and frames come from the new hairline tokens, the bundled font and SVG licence notices ship under `licenses/`, and a selected row's caret and range follow the kit's own selection model.
- The import preview lists the configs it will add, by name, under the count; past eight it says how many more. The parse failures are a titled warning banner instead of a line of amber text.
- The first-run plate's `Add one by hand` and `Import a file or subscription` are outlined buttons, so they read as the two ways in they are.
- Groups and subscriptions are one thing. A group is now a stored record: without a link it is a manual folder you fill by hand; with a link (a subscription URL) it refreshes the configs the link brought and never the ones you added beside them. The separate sources list is gone: a feed is a group. Existing libraries migrate on first start, after a backup: every feed becomes a group under its own label and takes the configs it brought with it; a group that held two feeds splits into one group per feed; configs with no feed stay in their group, made manual; a manual group whose name a feed now takes is renamed `name (manual)`. `Ungrouped` stays the reserved bucket. The export format moves to schema version 2 (`groups`); restore still reads version 1 exports.
- The window draws its own title bar, with the scopes as tabs in it: `All configs`, every group by name (a linked group's tab carries its refresh state), `Ungrouped` when it holds rows, and `Settings` after a divider. `Start`/`Stop`, `Import`, `Add`, `Columns`, the command palette, `Routing presets` and the Groups sidebar toggle sit at the title bar's trailing end. The permanent left nav is gone; in its place a **Groups** sidebar, closed by default, lists every group with its count, Refresh (linked groups only) and Edit, and its `+` creates a group. The filtered count now sits in the filter row.

### Fixed

- Share links import with every alias they carry: a VMess link's header type, insecure flag and transport, a VLESS link's packet encoding, WebSocket early data, certificate pinning and Snell fields all reach mihomo, and tracking parameters a link carries no longer stop a config from starting. OpenVPN and AmneziaWG files import and start.
- The search field's clear button empties the search immediately; it was drawn but did nothing.
- The subscriptions manager keeps what you typed when you close and reopen it; only pasting an address starts the form over.
- The README, the security page and the user guide no longer describe an Export verb, a Share verb, a Ping test, a `Check for updates` switch, a Settings > Updates section, an About dialog or an action-bar overflow that this build does not have. The README's claim-to-code map names tests that exist.
- The notice that ships in the release ZIP names the one engine the bundle holds and its license. It had kept naming the three engines an earlier version shipped.
- A config switched off with `Restore on launch` is no longer brought back by the next launch: restore now needs both the app-wide `Restore on launch` setting and the config's own switch, and launching never turns a switch back on.
- The accent presets kept every primary button at one lightness, which left the Teal and Amber labels unreadable in Light and Indigo and Violet below contrast in Dark. Each accent now sets its fill lightness per appearance so the label stays legible at rest, on hover and when pressed.
- The Add config and Add subscription dialogs and the rule editor take as much of the window as their forms need, so the server, port and credential fields, the refresh interval and a rule's fields are in view when they open; each was a fixed height that showed only the first fields and set its buttons on the panel's bottom edge.
- Every dialog's buttons sit 16 points inside the panel's edges. Several footers sat flush on the bottom edge, and the preset draft, the rule editor, the Columns sheet and the local-network confirm ran their last button to the right edge.
- In the inspector, a field's label no longer runs into its value, at every text size, and the labels line up as one column.
- `Clear test results` sits at the right edge under the test URL, where `Change` does, instead of floating mid-panel.
- The command palette opens under its own button, ending at the button's right edge; it ran to the window's edge and lost its border there.
- The subscriptions manager's `Auto-refresh` is one labelled row with the switch at its end; its label, help and switch were squeezed onto a single 16pt line. Each subscription reads as one row, and the routing-preset picker lists the global default and every preset with one indent.
- A selected row's highlight no longer paints over the divider beside the inspector or the nav.
- The README and the packaging page no longer say the app registers an autostart entry. No build has shipped one since the previous interface was removed.
- A stable build is never offered a prerelease. The release comparison held a release back only when the feed said `prerelease: true` in exactly that form, so a feed that wrote the flag as a number, as a string or left it out had a `-rc` or `-beta` release read as newer. A release is now held back when its own tag says it is a prerelease, whatever the feed's flag says. No build reads a release feed yet, so this changes no screen today; it corrects the comparison for when one does.
- The config dialog, the rule editor and the subscriptions manager fade their body into the rule above their buttons instead of cutting a line of text in half against them.
- A first run without the engine says so in a red notice that names the folder ManyProxy looked in and carries `Open app folder`. It was a line of red text with the button beside it. The notice no longer tells you to restart: ManyProxy looks for the engine again on its own.
- The banner that stands when the data folder refuses a write is a red strip with a warning mark. It was a line of red text on the plain background, and its text is now one step darker so it stays readable on the red.
- The Columns sheet gives each column a full-height row with a rule between rows, and `Reset all` is outlined so it does not read as a fourth `Reset …` beside the three that each undo one thing.
- The release notes no longer say the app checks for updates once a week or that Settings has an Updates switch. Neither is true: this build reads no release feed.
- SECURITY.md told users to verify a download's build attestation, and gave a command that answered 404 for every release published so far. Attestations were added to the release workflow the day after v0.2.1 was cut, so no tagged release has carried one yet. The page now says which releases carry them and that v0.2.1 carries hashes only.
- The README, the packaging page, the notices and the pins file describe the targets that are actually built: the engine's Linux and macOS assets are one gzipped executable each, not archives, and each committed pin equals the `digest` GitHub records for its asset.
- A dormant About text claimed Settings has an autostart entry and session restore. No autostart ships.
- On Linux and macOS, releasing a subscription no longer destroys the secret its surviving rows still hold, and editing a subscription member no longer breaks the next refresh. Both platforms store a member's params by reference in the OS keystore; the store deleted that reference when a row was released or edited while the row's own settings still named it. Windows was unaffected because its DPAPI blob lives inside the row.
- Health tests on Linux now name the deadline as the cause instead of a read failure: Unix reports an expired socket read as `WouldBlock`, the platform mapping of a read timeout.
- Choosing an address this machine does not have (on macOS, any loopback address other than `127.0.0.1` unless aliased) now says the address is unassigned instead of claiming every port in the range is in use.
- The window shows ManyProxy's icon on Linux and macOS too, from the 256 px frame of the same ICO Windows uses.
- Error toasts now close on their own after eight seconds (hovering pauses them), so repeated failures no longer stack up; repeated refreshes replace the standing toast instead of adding another.
- The table's Group cell, caption and inspector aggregate show `Ungrouped` for the reserved default group instead of the stored `default`. New-config and subscription drafts start blank with an `Ungrouped` placeholder, and a blank field saves as the default group.
- The engine bar's serving dot is muted at zero serving instead of a green light; the search field's clear button appears only when there is text to clear; a subscription that has never refreshed no longer reads "refreshed never refreshed".
- The shell's Start/Stop drops the accent while the import preview or subscription manager is open, so one primary stays on screen; clicking the active `Ungrouped` nav row returns to `All`, matching the named groups and sources.
- Console empty states and the "what mihomo said" toggle buttons now come from the translation catalogue instead of fixed English strings.
## [0.2.1] - 2026-11-22

The bug hunt closes recovery, async-completion, and status-reporting defects
across the store, engine, import, probe, and update paths. CI's auto-port
test family stops racing itself for the same sockets, and the gate runs
lint and test in parallel.

### Fixed

- CI no longer flakes on the auto-port tests: `edit_to_auto_keeps_own_port`
  seeds a pinned neighbor so the walk's first candidate is never free by
  machine luck, and `t05_add_auto_port_skips_the_held_first_candidate`
  claims its hold through the probe's critical section, so a parallel
  walk's transient probe-hold on `AUTO_PORT_START` cannot defeat it.

- A library restore stages the replacement before touching the live file, so
  a failed swap leaves the original database and WAL intact. When the live
  file is gone, the app pins a banner naming the newest backup instead of
  opening an empty library at that path.
- A subscription whose stored rows cannot be decoded is quarantined as a
  whole instead of silently losing its configs on the next refresh.
- `rename_group` rolls every row back when one write fails, and auto-assigned
  ports probe the row's actual bind address, so `::1` rows no longer receive
  a port only `127.0.0.1` holds.
- Exports report the real importable count beside the exported total and warn
  when unreadable rows were dropped. Clearing traffic zeroes the session
  mirror too, including the single-row usage reset.
- Engine status stays honest after a failed apply in every start/stop
  wrapper, IPv6 loopback binds probe the socket the row actually binds, log
  reader handles are retained across stops, and removed config files are
  overwritten before unlink.
- Multi-file imports keep the text typed before the files, import every item
  once, and report true failure indices. Decoded hosts reject reserved
  characters, invalid UTF-8, and unexpected colons.
- A `port=` token that did not change no longer overwrites a range set in
  the port popover.
- Health fetches stop at a deadline even when a resolver hangs, resolve
  redirects per RFC 3986 (relative, dot-relative, scheme-relative), and
  saturate console byte counters instead of wrapping.
- Starting a batch claims its guard at the click, so a second click inside
  the deferral window is refused; busy refusals, empty selections, and
  cancelled LAN confirmations settle the batch bar instead of leaving
  "Starting 0/N" with every verb disabled.
- A probe hands its worker a clone, so the configured prober is never
  displaced mid-run. Each run owns its stop token, and a stopped sweep
  clears the taskbar instead of repainting stale progress.
- An idle traffic tick no longer consumes the poll gate, and a failed window
  update check falls through to the headless result instead of wedging.
- A subscription refresh whose row was deleted or retargeted during the
  fetch drops the stale body instead of writing it into the reused rowid;
  quota-save failures are logged.
- The kebab menu shows its on/off note only on Auto-start, Enter clears the
  bind-address field after a successful add, and connection copy markers
  follow the connection rather than its row position.

### Changed

- CI's gate splits into parallel lint and test jobs sharing one build cache,
  so the wall-clock is the slower job instead of the sum; checkout moves to
  v6 for the node24 runtime.

- The Settings engine rows resolve each core once when the dialog opens,
  instead of probing the filesystem on every frame; a failed row's Details
  names the resolver's real reason.

- Version stamps come from `Cargo.toml` alone, so a stale local tag can no
  longer label a build with a version it did not come from.

## [0.2.0] - 2026-11-20

The gpui-kit 0.9.1 upgrade lands, and the bug hunt closes two render-path
stalls and a Windows restore data-loss bug.

### Added

- Console tabs answer the keyboard: `Ctrl+1`/`Ctrl+2`/`Ctrl+3` open the dock on Logs, Connections and Traffic, and `Console scope: all/selected` palette verbs switch the scope — `Selected` is no longer a one-way door without a pointer.
- The console's section tabs and scope chips carry real semantics (tab set, radio pair, position and set size, focusable tab stops) and the Runtime stat lines are an accessible list whose items name their figures.
- The inspector's Health block reports `history unavailable` when the store cannot answer, instead of reading as "no probes yet".
- Shard CPU/RAM sparklines each carry a color-bound key, so the two series are told apart by more than position.

### Changed

- gpui-kit 0.6.6 → 0.9.1 (gpui-pre 0.3.12): dialogs, sheets and notifications render through the kit's Root plugin layers; theme writes go through `Theme::update`; keystroke refusal under an overlay is a keystroke observer that names the refused key ("Ctrl+N is unavailable while an overlay is open — close the sheet or dialog first"); titlebar controls use the kit's window icons.
- The console's per-exit traffic bars and the engine bar now use the kit's `Progress` and `StatusBar` components instead of hand-painted glyphs and div layout.
- The inspector's 90-day probe history is bounded in SQL to the 120 samples the sparkline draws, so a probe batch no longer re-runs an unbounded query during paint.
- CI cancels superseded runs, uses a read-only token, and skips incremental state and Windows PDB debug info; the live-proof job now reuses the build cache. The stale `ui-audit-fixes` push trigger is gone.
- Every touched paint path stopped reading the store: the console's log rows, connections exits, traffic totals and runtime figures are reload-time caches keyed on exactly the inputs that can change them (ring sequence, scope, filters, selection revision, health epoch), and the 1-second tick pays nothing while the dock is closed.
- A paused console thaws on any filter or scope change — the frozen rows belonged to the old view, and a live-looking control that changes nothing reads as broken.
- Log severity tones only the `[level]` tag; timestamp and message stay ink, so an error burst reads as text with red tags instead of a red block.
- "Clear test results…" now clears the 90-day probe history in the same transaction as the latest snapshots, and its confirm says so.
- The engine bar hides its usage segment when the store cannot read totals, instead of painting `0 B` as if measured.
- Copy: sentence case everywhere (`TLS security`, `Stop testing`), `Logs for selected rows` states its scope, the pause badge says `Logs paused`, empty states distinguish no-lines-yet from filter-no-match from paused-empty, and the shortcut reference (README, About, Settings) lists the console keys.

### Fixed

- Restoring a library on Windows no longer silently reverts to the pre-restore rows: the live connection is released before the file swap, so the old `-wal` cannot replay over the restored file. A failed reopen now pins a "cannot save" banner, names the backup and says to restart.
- The pre-restore backup now folds pending WAL pages into the copy, and refuses to advertise a backup when another reader holds the database busy.
- Configs bound to `::ffff:127.0.0.1` no longer fail every health probe or trigger the LAN-exposure confirmation: the loopback predicate is shared by the classifier, the probe gate, the collision key and the egress guard.
- Deleting a config and re-adding one could paint the deleted row's health sparkline: config ids are SQLite rowids, which are reused, so the history cache now drops on any row-list change.
- Clearing a group's test results (the group manage sheet) left the inspector drawing the deleted history; every history delete path now invalidates the cache.
- Deleting the active empty group left the library blank until the next search — the scope fallback re-runs the query.
- The console's Dest column painted at zero width until the Traffic tab was visited.
- Compound quick-filter queries (`error disk`) still match after the console cache refactor; the log search blob carries both `level message` and `[level] message` forms.
- A failed totals read at boot no longer reports measured zeros; the inspector falls back to `usage unavailable`.
- Hover no longer erases the nav's active-scope wash; the table's guarded-hover pattern is applied to scope and source rows.

## [0.1.0] - 2026-11-14

The redesign lands: one workbench shell, one selection model, one endpoint editor, the signed Native skin, and the copy contract.

### Added

- A workbench shell: a left nav carrying `All configs` and the bottom utilities, an action bar with the view title, its count, `Import`, `Add`, the command palette and a `⋯` overflow, a 36px filter slot above the table, and an engine bar under the table with the engine's state, the running count, the session traffic, `Start all`, `Stop all` and a `⋯` menu with `Test all` and `Stop testing`.
- The nav is a scope chooser. `All configs` carries the library total; a flat alphabetical `Groups` section lists every group with its count, a zero-count `New group` creation and `Ungrouped` last; a `Sources` section lists each subscription with a freshness dot, its label and row count, a per-source `↻` and a `Manage…` header; `Routing presets` and `Settings` stay pinned at the bottom. Scope entries scroll; the utilities never move.
- Groups are managed where they live: `New group` creates a group that becomes the scope, a group's context menu offers `Manage group…` and `Delete group…`, and the manage sheet carries rename, edit, refresh, auto-clear, the four prune verbs and delete for exactly the group it was opened from. Dragging a row onto a group moves just that row. A group with rows or subscriptions refuses to delete.
- Selecting a scope filters the library to it without touching search or facets, clears the selection, and names itself in the action bar. `Ctrl+R` (`Update current scope`) refreshes the source behind a source scope or the subscriptions feeding a group scope, and refuses in `All configs` with a reason instead of guessing a target.
- The source strip sits above the filter row inside a source scope: freshness (`Fresh`/`Stale`/`Failed`/never refreshed), config and running counts, last update, quota when the subscription reports one, and live session traffic, with `↻`, `All configs` and `Manage…` on its right.
- The nav's 56px collapsed state keeps every entry reachable: letters for `All configs`, groups and `Ungrouped`, the freshness dot for sources, and the utilities' letters, each with a tooltip. A long group list scrolls inside the nav; the pinned utilities stay put.
- The filter row searches configs and narrows by Status, Protocol, and a Filter popover for latency, bind, port range and custom endpoints, with `N of M` always visible and a no-match state that clears in place. Search is session-only.
- The library table has seven columns - Name, Group, Protocol, Upstream, Endpoint, Health and Traffic. Every header opens one menu with Size Column to Fit, Size All Columns to Fit, per-column visibility and `More…`; the Columns sheet adds order buttons and Reset width, order, visibility and all. Every visible header sorts on click and reverses on a second click.
- The table scrolls horizontally when the chosen widths exceed the pane, with the header and rows sharing one offset. Name and Endpoint stay visible, and no column is dropped to fit.
- One endpoint editor on every surface: the endpoint chip's pencil, `Edit` in the inspector, and `Ctrl+E` on the selected row all open the same form. It validates the bind and port as you type, offers the first free port on that bind when the port is taken, saves in place while the endpoint is stopped, and restarts with rollback while it is running. `Ctrl+Shift+E` still opens the full config form.
- The inspector is one stacked scroll - Identity, Endpoint, Health, Actions and `Open in console →` - with no tabs. One selected row shows that row; two or more show counts and point at the selection bar; none shows the empty state. Its width persists between sessions (240-360, default 300).
- A console dock above the engine bar with `Logs | Connections | Traffic`, `All | Selected` scopes, one shared quick filter, log pause/clear with auto-tail, live connections, and session traffic plus runtime stats. `` Ctrl+` `` or the engine bar's `Console` button toggles it; it starts collapsed.
- The engine bar's `⋯` gains `Clear test results…`, enabled only while health evidence exists and routed through the existing confirm.
- One selection model for the table: click, Ctrl-click, Shift-click, `Ctrl+A`, arrows, `Shift+arrows`, `Home`/`End`, `Space`, `Esc`. The selection bar swaps into the filter slot with Start/Stop/Test/Delete, `Show failures`, and a `N hidden` jump that clears the filters hiding selected rows.
- The signed lab skin ships in the app. Dark and Light paint from the design's own token values (port `Native` skin) instead of the kit's default look; System resolves to one of the two. The Settings accent picker still tints selection, primary actions and the focus ring on top of the skin.
- Contrast is a test, not a promise: text and signal tones clear WCAG AA on their surfaces in both modes, and the focus ring clears 3:1.
- The 1,000-row promise is a test: a 1,000-row fixture renders, filters and reaches its last row, and the row pitch is unchanged at scale. Nothing in the row render clones a secret or allocates per hover.
- `Ctrl+I` opens the inspector and closes it again. `Ctrl+K` palette, `Ctrl+F` search, `Ctrl+O` import, `Ctrl+N` add.

### Changed

- The whole copy speaks the new nouns: a row is a **config**, the collection is the **library**, the home view is **All configs**. Real plurals everywhere - no `(s)` anywhere in the interface, no "checked" anywhere, and counts read `1 config`, `2 configs`.
- The About dialog prints its shortcut list from the live binding table; the README's shortcut table matches it.
- Settings General reads `Relaunch the configs that were running.`; resetting columns reports `Column widths and order reset`; the no-match state says `No configs match`; the update hint points at the action bar's overflow; the auto-clear confirm's button says `Enable auto-clear`.
- Endpoint edits are explicit: the unapplied-edit dirty dot and the Start gate that blocked on it are gone, because the editor writes on Apply or not at all.
- Column order, visibility and widths persist as one `library_column_layout` value. The Row columns dialog and the eight standalone palette sort commands are retired.
- The five-menu toolbar, the three-segment status strip and the facet band are gone. Export, About and `Check for updates` live in the action bar's `⋯`, Routing presets and Settings at the bottom of the nav, and the transport controls in the engine bar.
- The window's minimum size is 1100x640 and it opens at 1200x700, so the nav starts expanded.
- Toasts park above the engine bar, so a toast never covers the engine's own controls.
- `Ctrl+1..6`, the five inspector-tab actions, the tab strip, and the Runtime stats and Traffic stats dialogs are retired. Their evidence lives in the console and the stacked inspector, and the palette no longer offers those commands.
- The old all-groups sheet and the palette's `groups` action are gone; the nav owns the group list and every group verb acts on one named group. Group order is alphabetical and no longer persisted, so `Move up`/`Move down` are gone too.
- `Update current group` became `Update current scope`: it acts on the scope, never on the selected row's group, and its shortcut copy says so.

### Fixed

- The health history's samples line shows the latency again (`N samples · latest Mms`) instead of a broken placeholder.
- The About dialog prints real line breaks instead of the literal `\n` escape sequence.
- Closing the inspector or the console returns keyboard focus to the table.
- Stopping every endpoint asks "Stop N running configs" with a real plural.
## [0.0.2] - 2026-11-07

### Added

- Rows select like a file list: click, Ctrl+click to toggle, Shift+click or Shift+Up/Down for a range, and Ctrl+A for everything visible. Row menus and Delete act on the whole selection, and the bulk bar shows both counts when they differ.
- Column headers resize by dragging their edges (double-click resets) and reorder by dragging. Widths and order persist, and Reset columns restores both.
- A latency filter in the row bar: Any, at most 100, 300, or 1000 ms, plus an Include unprobed switch. It composes with group, status, and search, and Clear facet filters resets it.
- The row you just started or stopped shows a 150 ms accent on its leading edge, then settles. Nothing moves: the row height, the pitch, and the painted row count are unchanged.
- One-line library rows with a right-hand inspector drawer: one 5-tab switcher (Details, Health, Logs, Links, Traffic), a single-scroll Details tab with merged endpoints and one copy action, and a Start/Stop/Test kebab. The tab bar sizes to its labels at the default window width.
- Sort headers are buttons: click, Enter, or Space sorts by that column and reverses on a second press, and the command palette carries every sort key plus Reverse and Clear.
- A `Text size` slider in Settings → General scales the window's text from 100% to 150% in 5% steps, and the palette's `Toggle large text` flips between 100% and the 125% stop.
- Settings → General has an accent color picker: blue (the default), indigo, violet, magenta, rose, teal, and amber. A pick tints selection, checked controls, the focus ring, and active pills at once; health and error colors never follow it.
- Settings → General has a `Window corners` choice — Auto, Rounded, Small, Square — applied through Windows 11's DWM frame preference. Windows 10 and older ignore it and keep their stock corners.
- Settings → General has a `Show tray icon` switch. Turning it off removes the icon at runtime and makes closing ManyProxy quit, because there is no tray to restore from; turning it back on returns both the icon and the saved close choice.
- Filter row `Search · Group · N of M`. Clicking a row's status lamp filters by that endpoint state. The eight-way status dropdown is gone; Enabled and Disabled live under the Group menu.
- Checked-set bulk bar: `N checked (of M)` with Start, Stop, and `More ▾`. Checked rows carry a 3px accent bar and a filled chip. `Copy proxies` copies the running endpoints as one sheet, and bulk verbs route through the batch engine ops.
- Toasts, bottom-right above the status bar, at most two at a time: batched test sweeps (`Testing N…` then one `Tested N: X live · Y dead`), single-row test results, and delete with Undo. Deletion is immediate. An 8-second stash restores the rows and their group assignments, and expiry is permanent.
- Toasts can carry up to two buttons: Retry on a failed import or test sweep, and Show on a failed subscription refresh. Hovering holds a toast open while the pointer is on it — error toasts still leave after 15 seconds — and batched test sweeps show a progress ring with the remaining count.
- Direct import from clipboard when the content parses cleanly. File picks show one `Files:` row in the dialog, and nothing blocks on a preview unless the source is ambiguous.
- Custom titlebar with hairline min, maximize, and close buttons (red wash on close hover, double-click to maximize) plus placement persistence. The status bar has three segments: `N configs · M enabled`, engine and health, out and in usage.
- A `Ctrl+K` palette hint chip parked at the right end of the status bar.
- A standing not-writable banner when the data folder refuses a write, with re-probes on the tick and after a failed save.
- The taskbar carries a Test sweep's progress, and the window's thumbnail toolbar has Start all, Stop all, and Test while the window is minimized.
- Settings → General can register ManyProxy as the handler for `manyproxy://` links; a link opens the app and runs the same intake as a dropped file.
- While the window is hidden, an engine crash, a failed subscription refresh, a taken port, or a newer release raises a Windows notification. Clicking it restores the window with Logs, Subscriptions, or the update dialog open, and Settings → General can turn the balloons off.
- Settings → Updates has `Check for updates weekly`, on by default: at launch, after seven days, ManyProxy reads the release feed once and puts `Update available - Tools > Check for updates` in the status bar. Clicking it opens the update dialog; nothing downloads, and a background failure is silent.

### Changed

- Engineering: every interface string now resolves through an embedded Fluent catalog (English only, byte-identical output). No behavior, wording, or layout change; translations are not shipped.
- A row's status lamp is a 24px target around the same 12px dot: easier to hit, and it announces itself as a pressed/not-pressed endpoint-state filter to assistive tech.
- Motion is one vocabulary: panels fade in over 150 ms with an ease-out curve instead of appearing flat, and one duration, one easing, and the reduced-motion switch govern all of it.
- Every labeled field carries its visible label as the input's accessible name, so a screen reader hears `Bind address`, not an unlabeled text box; required-field stars stay visual.

- The Add/Edit dialog follows Throne grammar: Common fields, one collapsed Advanced Settings expander, then the protocol-specific section. The raw JSON editor is gone.
- Routing presets have one creation path: three grammar boxes with inline placeholders plus an `Add remote ruleset…` row. The Rules JSON textarea is gone.
- The Tools menu is 11 grouped rows and the row context menu is 7 core actions plus `More ▾`. The unreachable speedtest and resolve cluster is deleted end to end. Settings opens straight from the toolbar.
- The settings modal is one column: a filter field with an `N of M` badge, then six sections in fixed order, each under a caps header with a hairline under it. The filter matches a row's label or id and hides a section whose rows all miss. One Cancel/Save footer, an auto-height body that scrolls past the viewport, 2×2 maintenance buttons, and a click-time confirm for Reset library. The shortcuts reference lists every binding.
- App dialogs no longer ship an invisible close hit-target. Every dialog keeps a named footer and Esc.
- Update checks stay check-only: a newer release opens in your own browser, and nothing downloads or runs on its own.
- An empty list never claims to be empty while rows are on their way: a subscription fetch or a refresh in flight paints skeleton rows at the row pitch and the count line reads `Loading…`, a failed fetch names the reason and keeps a `Retry`, and a search that matches nothing still says so while a background refresh runs.
- Inspector panes build only the rows they show: the log, links, and traffic lists are windowed to the visible range, and coming back to a pane keeps the position it was left at.
- The `main.rs` monolith is split across `app/`, `forms/`, `pickers/`, and `library/` modules. The boot-path scan pins nine functions. The crate is a workspace: `manyproxy-core` holds the logic with no gpui dependency, `manyproxy-ui` holds the UI, and the root binary is a thin shell around `manyproxy_ui::run()`.
- `DESIGN.md` describes the theme that is in effect — every color is a named gpui-kit token, and CI fails on a color literal outside the QR dialog's deliberate black on white.

### Fixed

- The update check reads the published repository; the previous owner URL returned 404, so every check reported no releases.

- High display scaling no longer forces a 620-point window minimum onto a shorter work area: the window floor and a restored rectangle both clamp to the primary display, keeping the status strip reachable.
- Opening Settings costs what it paints: the three core binaries, the two data folders, and the theme are read once when the dialog opens instead of on every frame of the entry animation, and a row's filter check no longer allocates.
- A second launch wakes the running window the moment it forwards its argv. The 200 ms instance poll is gone, so an idle app no longer wakes four times a second.
- Ships as a GUI binary with no console window. The release workflow stamps the version, gates the tag, bundles licenses, and carries the arm64 row.
- Export no longer loses the file when Windows strips ACLs from the temp file before rename.
- Overlays created during boot no longer precede the Root layer, which had panicked at startup.
- Engine batches survive individual row failures: a dead active row, a bad port on one row, or a failed batch no longer stalls the rest or restores a stale Running status.
- Log tones stay legible in the light theme, with contrast asserted in tests.
- Health bands, the serving badge, and error text stay legible in the light theme, and a stopped endpoint now shows a real `Stopped` badge instead of one painted near-white. Muted labels clear AA on row cards and the status band in both themes.
- The inspector tab bar no longer clips Links and Traffic at the default drawer width. A paint test pins this.
- Stop and Test stay live on a stopped endpoint and answer with an honest toast; the operate row no longer fakes unavailability or lights a Stop spinner during a start. Import keeps its `Importing…` label and spinner while it works.
- The Group filter round-trips the status lamp's Running, Dead, and Stopped choices, so its collapsed label and tooltip always name the filter the list is actually showing.
- The row health cell reads `● Running`, `● Running · <probe>`, or `● Failed` without repeating the endpoint, so the latency fits its 110px column. `Copy SOCKS` fits its 96px cell whole.
- Selected rows paint the 2px selection rim; the dirty-dot and collision warnings use the amber warning tone instead of selection blue and danger red. Inline form errors and warnings stay legible in the light theme.
- A failed library read no longer adds a lying `0 of 0` to the status bar. Sort menus mark the current key with a real check state, not a `✓` glued into the label.
- Committing an empty Add rule set, Add subscription, or new preset keeps the dialog open with an explicit prompt instead of closing silently. Subscription, import, group, rule-set, and preset fields drop placeholders that only repeated their label.
- The Group edit footer says `Save` instead of `Close`, and the Edit dialog's commit is primary like every other footer.

### Security

- Secrets live in one `Secret` type: the plaintext buffer is wiped when the value is dropped, `Debug` and `Display` print `***`, and storage keeps the same `dpapi1:` DPAPI marker, so an existing database opens unchanged and a copied database file does not. Proxy params, subscription URLs, and the clash controller token all go through it, and the token never reaches a command line. Export is still plaintext, because the user asked for a portable file and the dialog says so first.

## [0.0.1-beta.1] - 2026-10-21

### Added

**Foundation (2026-09).**

- gpui-kit app shell (Root, TitleBar, StatusBar, List) and library CRUD on a local SQLite store.
- Import grammar pack: vless, vmess, trojan, shadowsocks, hysteria v1/v2, tuic, wireguard and awg URIs plus `.conf`, socks, http/https, anytls, naive, throne links, sing-box and Xray JSON, SIP008, and limited Clash YAML. Parsers, batch commit, dialog, clipboard, and drag-drop intake.
- Subscriptions with labeled feeds, refresh intervals, and a store merge seam.
- Standard multi-engine on a combined `sing-box` sidecar with a mock seam. Fork-core exotics: AmneziaWG version matrix, wrong-layer guards, XHTTP path, dual sidecar. An `xray` sidecar bridge with custom rows, an extra-core slot, and chaining.
- Per-config health, logs, and stats probes with persisted traffic and redacted logs.
- Hardening and release proof: LAN-bind confirm gates, OS-mutation seam tests, secrets audit, packaging and run docs.

**Throne clean-room borrow (2026-10, T-01 through T-34).**

- Release pipeline: portable storage beside the exe, the release workflow for a windows-amd64 ZIP, a gated arm64 row, and the doc hard-rule sweep.
- Update-check client, JSON only and never executing, with a `ManyProxy/<version>` UA header.
- Routing and interop: the action enum extension with its live workflow proof family, rule attributes, rule names with the prevent-mods lock and completion, the simple-rules grammar boxes, `.srs` rule-set local staging, chain transition validation, and tray select-exit health ordering.
- Health accuracy: latency bands at 100/300 ms, keep-previous outcomes on aborted probes, the `Ctrl+.` stop-testing shortcut, the mux warm-up double probe, and per-group auto-clear of unavailable rows.
- Subscription and exchange: the named diff report, body-format parity for `json://` fragments and WireGuard INI, and the export envelope with restore-side negotiation.
- UI affordances: port-filter search grammar, click-to-copy cells, connection counters, the window title running marker, header sort pickers, QR encode of listener URLs, traffic dialog top-9 exits, per-shard CPU/RAM mini-charts, log polish with `log_max_lines`, window geometry persistence, and the bind-IP picker.
- Ops marker: `last_clean_exit` with an unclean-exit startup toast.

[0.2.0]: https://github.com/mahyartdb/ManyProxy/releases/tag/v0.2.0
[0.1.0]: https://github.com/mahyartdb/ManyProxy/releases/tag/v0.1.0
[0.0.2]: https://github.com/mahyartdb/ManyProxy/releases/tag/v0.0.2
[0.0.1-beta.1]: https://github.com/mahyartdb/ManyProxy/releases/tag/v0.0.1-beta.1
