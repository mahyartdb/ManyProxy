# Running the pool

Start and stop control serving right now — what binds a local port and carries
traffic. Two other switches decide what runs without you, and neither is
Start or Stop: the per-config Start with ManyProxy switch, and the app-wide
Restore on launch setting, which are described under Session restore below.

## One config

Select a row and press `F5` to start, `Shift+F5` to stop, `Ctrl+T` to test —
or use the row's hover actions: `Start` and `Stop` appear when you hover, and
`More` carries `Test` plus the rest. The state glyph and the Health column show
the result; the console's Logs tab shows the engine's own output.

## Everything at once

The engine bar carries `Start all` and `Stop all`. If any row binds beyond
loopback, a confirm names each config and its bind address before they start.
`Test all` and `Stop testing` live in the engine bar's `⋯` menu; `Ctrl+.`
stops a running test from anywhere.

## Watching

- **Console** (`Ctrl+``, or the engine bar's `Console` button) opens the dock
  above the engine bar: `Logs` (with pause, clear, and a level filter),
  `Connections` (live per-destination traffic), and `Traffic` (session totals
  and runtime stats). The `All | Selected` switch narrows everything to the
  selected rows.
- **Health.** Each test records a probe; the inspector's Health section shows
  the sparkline, the latest latency, and the failure reason of the last bad
  probe. `Clear test results` in the engine bar's `⋯` menu wipes the evidence
  after a confirm.
- **Restore on launch.** An app-wide switch in Settings. When on, the
  configs that were running when ManyProxy last exited come back on launch.
  A config needs its own `Start with ManyProxy` switch on too. LAN binds
  still ask first.
- **Start with ManyProxy.** A per-config switch in the row's menu and the
  batch bar. It is on after you Start a config and off after you Stop it, so
  it records which configs you mean to keep running.

## Closing, the tray and quitting

With **Show tray icon** on, closing the window hides it and keeps every
config serving. ManyProxy stays in the notification area: double-click the
icon, or right-click it and choose `Show`, to bring the window back. The
icon's tooltip reads the same as the engine bar, `3 serving`, and its menu
offers `Show`, `Start all`, `Stop all` and `Quit`.

With the tray icon off, closing the window quits. **Close button** in
Settings chooses between the two while the icon is on.

Quitting stops every config. If any are serving when you quit, whether from
the tray's `Quit` or by closing the window with the tray off, ManyProxy
asks first and names each one. The answer is on `Cancel`, so pressing
`Enter` keeps everything serving.

Opening ManyProxy again while it is running brings the window back instead
of starting a second copy.

## Share links

A `manyproxy://add/…` link opens ManyProxy from a browser, a chat or the
Run box. It shows the import preview first, and nothing is added until you
choose `Import`.

## When something refuses

Every action stays enabled and explains itself instead of disabling: starting
with an empty library says so, an already-running row says so, a failed start
carries the engine's error and keeps the old endpoint serving.
