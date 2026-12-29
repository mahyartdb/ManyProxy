# The library

The library is ManyProxy's home: every stored config, listed in one table.

## The window

- **Title bar.** The window draws its own title bar. `All configs`, every
  group in alphabetical order, and `Ungrouped` when it holds rows are tabs:
  click one to narrow the library to that scope; `All configs` brings
  everything back. A linked group's tab shows its refresh state - a spinner
  while refreshing, a red dot when the last refresh failed. After a divider,
  the `Settings` tab opens the Settings page. On the right sit `Start`/`Stop`,
  `Import`, `Add`, `Columns`, the command palette (`Ctrl+K`), `Routing
  presets`, and the Groups sidebar toggle.
- **Groups sidebar.** Closed by default; the panel button at the right of the
  title bar (or `Ctrl+Shift+B`) opens it. It lists every group with its
  count, Refresh for linked groups, and Edit, and its `+` creates a group. It
  manages groups; it does not change the scope.
- **Filter row.** Search (`Ctrl+F`), Status, Protocol, and a Filter popover for
  latency, bind, port range and custom endpoints. While a search or filter
  narrows the view, the row shows how many configs it keeps of the scope's
  total: `10 of 1000` after one. With nothing filtering, the count stays
  away. The buttons show their active values and clear individually; `Clear`
  resets everything. Search and filters are session-only - a restart opens
  unfiltered.
- **Table.** Seven columns: Name, Group, Protocol, Upstream, Endpoint, Health,
  Traffic. Click a header to sort, click again to reverse; every header has a
  menu with sizing, per-column visibility, and more. Drag column edges to
  resize (double-click resets that column), drag headers to reorder. Name is
  as wide as the longest name until you drag it, and a row's actions sit at
  the table's right edge. Columns wider than the window scroll sideways -
  nothing hides on its own. Your layout persists between sessions.
- **Inspector.** `Ctrl+I` or a row click opens the right-hand panel: identity,
  endpoint, health, and actions for the selected row. Select several rows and
  it shows what they share. Its width is adjustable and remembered.
- **Engine bar.** The bottom strip: engine state, running count, session
  traffic, `Start all`, `Stop all`, `Console`, and a `⋯` menu.

## Adding and importing

`Add` (`Ctrl+N`) opens a guided form — server, port, identity — with the JSON
editor behind `Advanced`. `Import` (`Ctrl+O`) reads share links, config files,
and subscription URLs; you can also paste links straight into the window
(`Ctrl+V`) or drop files onto it. New rows land in the library unstarted.

## Selecting and bulk actions

Rows select like a file list: click to select, `Ctrl+click` to add or remove,
`Shift+click` or `Shift+Up/Down` for a range, `Ctrl+A` for everything visible,
`Esc` to clear. With two or more rows selected the filter row becomes the batch
bar: `Start`, `Stop`, `Test`, `Delete`, and `Move to group` act on the whole
selection at once. `N hidden` counts selected rows the current filter hides —
click it to clear the filters.

## Deleting

One row deletes immediately with an `Undo` toast. Several rows ask first, and
the confirm names what it is about to delete.

## Groups and links

A group is a named folder of configs. A group without a link is manual: you
add configs to it by choosing it in the Add dialog or with `Move to group`.
A group with a link is a feed: its link refreshes the configs it brought and
never the ones you added by hand. Open the group dialog from the Groups
sidebar (`+` for a new group, Edit for an existing one) or the command
palette to rename a group, attach or remove its link, set its auto-refresh
interval, or delete an empty manual group. Removing a link keeps the group
and its configs; deleting a group refuses while it still holds rows or a
link. `Ctrl+R` refreshes the linked group in the current scope (every linked
group on `All configs`).

## Routing presets

A routing preset is a named set of rules that decides which traffic goes through
a config's proxy, direct, or blocked. Open the manager from `Routing presets`
in the title bar, or from the command palette.

At the top of the manager sits the **Global default**, used by every config that
does not pick its own preset:

- **Bypass LAN & localhost** (default) — keeps localhost and private LAN ranges
  direct and sends everything else through the config's proxy.
- **Proxy all** — sends every request through each config's proxy with no
  bypass.

Below it, **Your presets** lists custom presets. Choose `Starters` for one-click
starter presets (AI & dev tools, streaming, social, local network, tracker
blocking), or `New preset` to compose rules yourself, quick-fill from a starter,
or paste a `throne://route` link or JSON. Rules match top to bottom, and anything
unmatched uses the config's own proxy.

To override the global default for one config, select it and choose `Change` next
to its routing line in the inspector, or `Routing preset…` from the right-click
menu. Multi-hop chains should use `Proxy all (no bypass)` so local traffic never
skips downstream hops.
