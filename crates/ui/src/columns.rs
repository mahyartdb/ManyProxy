//! The table's columns, derived on every view from the one `ColumnLayout`.
//!
//! `manyproxy_core::ColumnLayout` is the single source of truth for which
//! columns show, in what order and how wide. The kit's `TableState` keeps its
//! own order, visibility and widths, but it is never the keeper: the view
//! rebuilds the kit's columns from the layout and [`reconcile`] pushes the
//! whole layout into the `TableState` after every layout edit and worker reply,
//! so at rest the kit mirrors the layout exactly. The one thing the kit writes
//! that the layout does not yet know is a width mid-drag: it offers no
//! drag-ended hook, so [`dragged_widths`] reads that width back from the
//! frame's poll once the drag has rested.

use std::borrow::Cow;
use std::collections::HashMap;

use manyproxy_core::{
    compare_library_rows, endpoint_display, endpoint_full, failure_label, format_bytes, proxy_urls,
    requires_lan_confirm, upstream_host_port, url_test_sparkline, ColumnId, ColumnLayout,
    HealthHistoryEntry, ProxyConfig, RowHealth, RowState, SortContext,
};
use rune::{col, el, row, text, El};
use rune_kit::{
    glyphs, Cell, IconButton, IconButtonVariant, Kit, SortDir, TableColumn, TableState,
};

use crate::palette;
use crate::{t, tf};

/// The endpoint chip: one control, this tall and at least this wide, so it
/// clears the 24pt pointer floor with room in both densities. Its caption line
/// and its port line share the height: 11 and 17.
pub const CHIP_HEIGHT: f32 = 28.0;
/// The narrowest the chip may be. The Endpoint column's floor leaves this much
/// inside the kit's cell padding.
pub const CHIP_MIN_WIDTH: f32 = 96.0;

/// The trailing reserve's width: always mounted, so the row's grid never
/// shifts when its actions paint in. Three 24pt squares and two 4pt gaps.
pub const RESERVE: f32 = 80.0;

/// The kit's `Glyphs` has no stop shape, and its `MINUS` reads as the Health
/// cell's dash beside it, so Stop is the mark's own thrown square. Missing kit
/// feature: a square in `Glyphs`.
const STOP: rune::Icon = rune::Icon {
    name: "manyproxy-stop",
    view: 16.0,
    body: r#"<rect x="4.5" y="4.5" width="7" height="7" rx="1" fill="currentColor"/>"#,
};

/// The row's Edit pencil. Missing kit feature: a pencil in `Glyphs`, so it is
/// drawn here as the stop square is.
const PENCIL: rune::Icon = rune::Icon {
    name: "manyproxy-pencil",
    view: 16.0,
    body: r#"<path d="M11.6 2.4a1.4 1.4 0 0 1 2 2L6.3 11.7l-2.6.7.7-2.6z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/>"#,
};

/// What a row's cells read from state, gathered once per row by the table's
/// cell hook: the worker's verdict and history for Health, the row's upstream
/// and its stored traffic, and whether it serves.
#[derive(Clone, Copy)]
pub struct RowFacts<'a> {
    pub fold: &'a Fold,
    pub via: Option<&'a str>,
    pub health: Option<&'a RowHealth>,
    pub history: Option<&'a [HealthHistoryEntry]>,
    pub upstream: Option<&'a str>,
    pub traffic: Option<(u64, u64)>,
    pub serving: bool,
}

/// What a row's cell shows in `column`. Health takes the worker's verdict
/// and history; Upstream is `RowPhase::upstream_host_port`, or a chain's
/// exit hop; Traffic is the row's stored totals, empty on a stopped row.
pub fn cell(row: &ProxyConfig, column: ColumnId, kit: &'static Kit, facts: RowFacts<'_>) -> Cell {
    match column {
        ColumnId::Name => Cell::el(nameplate(row, kit, facts.fold, facts.via)),
        ColumnId::Endpoint => Cell::el(chip(row, kit)),
        ColumnId::Health => Cell::el(health_cell(facts.health, facts.history, kit)),
        ColumnId::Upstream => Cell::el(upstream_cell(facts.upstream, kit)),
        ColumnId::Traffic => Cell::el(traffic_cell(facts.traffic, facts.serving, kit)),
        ColumnId::Group => Cell::text(row.group.as_str()),
        ColumnId::Protocol => Cell::text(row.protocol.as_str()),
    }
}

/// The upstream cell: `server:port` in the mono face. A chain has no single
/// upstream, so it shows its exit hop's: the last node's own `server:port`,
/// read from the row it references or from the inline node. Empty, never a
/// dash, when there is none to show.
fn upstream_cell(upstream: Option<&str>, kit: &'static Kit) -> El {
    el().key("upstream-cell")
        .w_full()
        .h_full()
        .center_y()
        .child(
            text(upstream.unwrap_or_default().to_owned())
                .key("upstream-text")
                .font(kit.ty.mono.features("'tnum' 1"))
                .color(kit.c.text_base)
                .truncate(),
        )
}

/// The traffic cell: `↑ tx · ↓ rx`, muted and right-aligned. Empty on a
/// stopped row; never a dash.
fn traffic_cell(traffic: Option<(u64, u64)>, serving: bool, kit: &'static Kit) -> El {
    let cell = el().key("traffic-cell").w_full().h_full().center_y();
    if !serving {
        return cell.child(text("").key("traffic-text").a11y_hidden());
    }
    let (rx, tx) = traffic.unwrap_or((0, 0));
    cell.justify_end().child(
        text(tf!(
            "columns.traffic",
            up = format_bytes(tx),
            down = format_bytes(rx)
        ))
        .key("traffic-text")
        .font(kit.ty.mono.features("'tnum' 1"))
        .color(kit.c.text_muted)
        .truncate(),
    )
}

/// The health cell: the verdict as tone text, the sparkline behind it. The
/// sparkline is the inspector's own element, so a row and the pane never
/// disagree about the shape of a history.
fn health_cell(
    health: Option<&RowHealth>,
    history: Option<&[HealthHistoryEntry]>,
    kit: &'static Kit,
) -> El {
    let (word, color) = match health.map(|health| &health.state) {
        None | Some(RowState::Unknown) => (
            t!("inspector.verdict.untested").to_owned(),
            kit.c.text_muted,
        ),
        Some(RowState::Live) => {
            let latency = health.and_then(|health| health.latency_ms);
            (
                latency.map_or_else(
                    || t!("inspector.verdict.live").to_owned(),
                    |ms| tf!("inspector.ms", ms = ms),
                ),
                kit.c.text_base,
            )
        }
        Some(RowState::Dead) => {
            let word = health
                .and_then(|health| health.cause.as_deref())
                .map(failure_label)
                .unwrap_or_else(|| t!("phase.failed"));
            (
                word.to_owned(),
                crate::palette::tones(kit.dark).failed_text[0],
            )
        }
    };
    let latencies = history
        .map(|history| url_test_sparkline(history, 24))
        .unwrap_or_default();
    let mut cell = el().key("health-cell").w_full().h_full().center_y();
    if latencies.len() >= 2 {
        cell = cell.child(
            crate::inspector::sparkline(&latencies, kit)
                .w(24.0)
                .h(12.0)
                .absolute(0.0, 6.0),
        );
    }
    cell.child(
        text(word)
            .key("health-text")
            .font(kit.ty.small)
            .color(color)
            .truncate()
            .ml(if latencies.len() >= 2 { 28.0 } else { 0.0 }),
    )
}

/// What the nameplate folds in, decided by the layout rather than the row: a
/// column the user shows takes its fact back out of the caption, so a saved
/// layout never loses a column it asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fold {
    pub group: bool,
    pub protocol: bool,
    /// The compact pitch has no room for a caption.
    pub caption: bool,
}

impl Fold {
    /// What the layout leaves for the nameplate to say.
    pub fn of(layout: &ColumnLayout, density: manyproxy_core::Density) -> Fold {
        Fold {
            group: !layout.is_visible(ColumnId::Group),
            protocol: !layout.is_visible(ColumnId::Protocol),
            caption: density == manyproxy_core::Density::Comfortable,
        }
    }

    /// The caption under `row`'s name: the hidden columns' facts, then the
    /// chain's hop. A chain's `via` is not what the Protocol column shows, so
    /// it stays whatever the layout.
    fn caption<'a>(&self, row: &'a ProxyConfig, via: Option<&'a str>) -> Option<Cow<'a, str>> {
        if !self.caption {
            return None;
        }
        let mut parts = Vec::with_capacity(3);
        if self.group && !row.group.trim().is_empty() {
            parts.push(Cow::Borrowed(row.group.as_str()));
        }
        if self.protocol {
            parts.push(Cow::Borrowed(row.protocol.as_str()));
        }
        if let Some(hop) = via {
            parts.push(Cow::Owned(tf!("columns.via", hop = hop)));
        }
        (!parts.is_empty()).then(|| Cow::Owned(parts.join(" \u{b7} ")))
    }
}

/// The name in `ui` at 500 weight, and under it one caption line, `group ·
/// protocol`, muted: the row's only two-line cell. The name truncates and
/// keeps its whole text as a tooltip, as a text cell does.
fn nameplate(row: &ProxyConfig, kit: &'static Kit, fold: &Fold, via: Option<&str>) -> El {
    let caption = fold.caption(row, via);
    let mut plate = col().key("nameplate").gap(0.0).min_w(0.0).shrink().child(
        text(row.name.as_str())
            .key("name")
            .font(kit.ty.ui_medium)
            .color(kit.c.text_base)
            .truncate()
            .shrink()
            .min_w(0.0)
            .help_when_truncated(row.name.clone()),
    );
    // At the comfortable pitch the caption line is laid out whether or not it
    // has words, so the name sits at the same height in every row; the
    // compact pitch has no room for it and shows the name alone.
    if fold.caption {
        plate = plate.child(
            text(caption.unwrap_or_default())
                .key("caption")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    }
    plate
}

/// The endpoint chip: the schemes (or the LAN warning) over a port-first
/// address in mono, one control. A press copies the SOCKS URL; resting on it
/// shows both. Missing kit feature: a two-line chip button, so this is a
/// custom `El` and not a `Button`.
///
/// Not a Tab stop: the table is one focus stop, and a control in every row
/// would multiply the stops by the mounted rows. The verb has two keyboard
/// paths without it, `Ctrl+E` and the inspector's Edit.
fn chip(row: &ProxyConfig, kit: &'static Kit) -> El {
    let (socks, http) = proxy_urls(&row.bind_ip, row.port);
    let lan = requires_lan_confirm(&row.bind_ip);
    let (caption, caption_color) = if lan {
        (
            tf!("columns.lan", bind = row.bind_ip.trim()),
            palette::tones(kit.dark).advisory_text[0],
        )
    } else {
        (t!("columns.schemes").to_owned(), kit.c.text_muted)
    };
    let label = tf!("columns.copy-socks-for", name = row.name);
    let chip = col()
        .key("endpoint-chip")
        .role("button")
        .label(label)
        .description(tf!("columns.copies", socks = socks))
        .focusable(false)
        .cursor(rune::Cursor::Pointer)
        // The chip fills its cell's inner width, which the Endpoint floor
        // keeps at or above the contract's minimum; the minimum is its own
        // floor, so no layout can take it below.
        .w_full()
        .min_w(CHIP_MIN_WIDTH)
        .h(CHIP_HEIGHT)
        .px(6.0)
        .radius(kit.radius.sm)
        .border(1.0, kit.c.border_muted)
        .help(socks.clone())
        .help_row(http.clone())
        .on_press_tx(move |_app: &mut crate::App, tx: &mut rune::Tx| tx.copy(socks.clone()))
        .child(
            text(caption)
                .key("scheme")
                .font(kit.ty.small.lh(11.0))
                .color(caption_color)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(
            text(endpoint_display(&row.bind_ip, row.port))
                .key("address")
                .font(kit.ty.mono.features("'tnum' 1").lh(17.0))
                .color(kit.c.text_base)
                .truncate()
                .shrink()
                .min_w(0.0),
        );

    // The kit's own hover and press look, so the chip answers the pointer as
    // every kit button does.
    kit.interactive(chip)
}

/// Whether a row in `phase` keeps its reserve in view at rest. A row that is
/// not stopped or serving needs the user, so its verbs never hide: they show
/// until it is healthy again.
pub fn keeps_actions(phase: manyproxy_core::RowPhase) -> bool {
    !matches!(
        phase,
        manyproxy_core::RowPhase::Stopped | manyproxy_core::RowPhase::Running
    )
}

/// The Start or Stop of a row's reserve, its Edit pencil and its More: each a
/// 24pt square, so the three clear the pointer floor inside the 56pt reserve.
/// `shown` keeps a row that is not stopped or serving with its verbs in view;
/// every other row's are paint, revealed by the row's hover group. Each is a
/// control inside the row, so a press on it never reaches the row's own
/// handler: the selection does not move. Keys `row-{id}/actions/{start,stop,
/// edit,more}`.
pub fn reserve(id: &str, kit: &'static Kit, running: bool, name: &str, shown: bool) -> El {
    let paint = |e: El| if shown { e } else { e.group_opacity(0.0, 1.0) };
    let (verb, key) = if running {
        (crate::BatchVerb::Stop, "stop")
    } else {
        (crate::BatchVerb::Start, "start")
    };
    let glyph: &rune::Icon = if running { &STOP } else { &glyphs::CARET_RIGHT };
    let (press_id, more_id, edit_id) = (id.to_owned(), id.to_owned(), id.to_owned());
    row()
        .key("actions")
        .w(RESERVE)
        .h_full()
        .shrink()
        .gap(4.0)
        .justify_end()
        .center_y()
        .child(paint(
            IconButton::new(glyph)
                .variant(IconButtonVariant::Ghost)
                .label(tf!("columns.reserve.verb", verb = verb.word(), name = name))
                .on_press(move |app: &mut crate::App| app.row_action(press_id.clone(), verb))
                .build(kit)
                .key(key),
        ))
        .child(paint(
            IconButton::new(&PENCIL)
                .variant(IconButtonVariant::Ghost)
                .label(tf!("columns.reserve.edit", name = name))
                .on_press_tx(move |app: &mut crate::App, tx| {
                    app.open_editor_for(&edit_id, crate::EditorKind::Endpoint, tx)
                })
                .build(kit)
                .key("edit"),
        ))
        .child(paint(
            IconButton::new(kit.glyph.chevron_down)
                .variant(IconButtonVariant::Ghost)
                .label(tf!("columns.reserve.more", name = name))
                .on_press_tx(move |app: &mut crate::App, tx| {
                    let point = tx
                        .press_point()
                        .map(|press| press.window())
                        .unwrap_or(rune::PointerPress { x: 0.0, y: 0.0 });
                    app.row_menu = Some((more_id.clone(), point));
                })
                .build(kit)
                .key("more"),
        ))
}

/// The trailing reserve of a row the table has no config for: the same width,
/// empty, so the grid holds still.
pub fn empty_reserve() -> El {
    el().key("actions").w(RESERVE).h(0.0)
}

/// Each chain row's first hop as the nameplate names it, keyed by row id: the
/// row a hop references, by name, else the hop's own position, as core's
/// validator labels an inline one. Core reads the nodes; only the first is
/// asked whether it is a reference, and an inline hop's outbound, which can
/// hold credentials, is never read.
pub fn first_hops(rows: &[ProxyConfig]) -> HashMap<String, String> {
    rows.iter()
        .filter_map(|row| {
            if !manyproxy_core::is_chain_protocol(&row.protocol) {
                return None;
            }
            let mut nodes = manyproxy_core::chain_nodes_of(&row.params).into_iter();
            let first = nodes.next()?;
            let name = first
                .as_str()
                .and_then(|id| {
                    rows.iter()
                        .find(|other| other.id == id.trim())
                        .map(|other| other.name.as_str())
                })
                .map_or_else(|| "node 1".to_owned(), str::to_owned);
            Some((row.id.clone(), name))
        })
        .collect()
}

/// Each row's upstream as the Upstream column shows it, keyed by row id: a
/// plain row's own `server:port`, and a chain's the exit hop's, since a chain
/// is as live as its exit. An exit hop that references another row shows that
/// row's upstream; an inline one shows the host and port its node names, the
/// two keys core reads and never a credential. A row with no upstream to show
/// is absent, and its cell is empty.
pub fn upstreams(rows: &[ProxyConfig]) -> HashMap<String, String> {
    rows.iter()
        .filter_map(|row| {
            let upstream = if manyproxy_core::is_chain_protocol(&row.protocol) {
                let exit = manyproxy_core::chain_nodes_of(&row.params).pop()?;
                exit.as_str()
                    .and_then(|id| {
                        rows.iter()
                            .find(|other| other.id == id.trim())
                            .and_then(upstream_host_port)
                    })
                    .or_else(|| {
                        // An inline exit node's own `server:port`: the two
                        // keys core reads, and never a credential.
                        let host = ["server", "address"]
                            .iter()
                            .filter_map(|key| exit.get(*key))
                            .find_map(|value| value.as_str().map(str::trim).map(str::to_owned))
                            .filter(|host| !host.is_empty())?;
                        let port = ["server_port", "port"]
                            .iter()
                            .filter_map(|key| exit.get(*key))
                            .find_map(|value| {
                                value
                                    .as_u64()
                                    .map(|port| port.to_string())
                                    .or_else(|| value.as_str().map(str::to_owned))
                            });
                        Some(match port {
                            Some(port) => format!("{host}:{port}"),
                            None => host,
                        })
                    })
            } else {
                upstream_host_port(row)
            };
            Some((row.id.clone(), upstream?))
        })
        .collect()
}

/// How wide `row`'s cell in `column` lays out, in points, in the face and
/// features the kit's table paints cells with. Fit reads this; the frame loop
/// never does.
pub fn measure(row: &ProxyConfig, column: ColumnId, kit: &'static Kit) -> f32 {
    let (style, lines): (rune::TextStyle, Vec<Cow<'_, str>>) = match column {
        ColumnId::Name => (
            kit.ty.ui_medium,
            vec![
                Cow::Borrowed(row.name.as_str()),
                Cow::Borrowed(row.group.as_str()),
                Cow::Borrowed(row.protocol.as_str()),
            ],
        ),
        ColumnId::Endpoint => (
            kit.ty.mono.features("'tnum' 1"),
            vec![
                Cow::Owned(endpoint_full(&row.bind_ip, row.port)),
                Cow::Borrowed("SOCKS5 \u{b7} HTTP"),
            ],
        ),
        ColumnId::Health => (kit.ty.text_small, vec![Cow::Borrowed("Not tested")]),
        // The widest address a cell can show: `203.0.113.7:65535`.
        ColumnId::Upstream => (
            kit.ty.mono.features("'tnum' 1"),
            vec![Cow::Borrowed("255.255.255.255:65535")],
        ),
        ColumnId::Traffic => (
            kit.ty.mono.features("'tnum' 1"),
            vec![Cow::Borrowed("\u{2191} 999.9 MB \u{b7} \u{2193} 999.9 MB")],
        ),
        ColumnId::Group => (kit.ty.text_small, vec![Cow::Borrowed(row.group.as_str())]),
        ColumnId::Protocol => (
            kit.ty.text_small,
            vec![Cow::Borrowed(row.protocol.as_str())],
        ),
    };
    lines
        .iter()
        .map(|line| rune::text::advance(line, style))
        .fold(0.0, f32::max)
}

/// The narrowest Endpoint may be: the smallest width at which a loopback
/// address with a five-digit port (`127.0.0.1:10801`) renders whole in the
/// kit's mono face at its default size. Core's `RowMetrics::ENDPOINT` is the
/// old face's number; the kit's face is wider, so this floor sits above it.
/// Measured by rendering: the text lays out 105.47pt wide and the kit pads a
/// cell 10pt a side, so 125.5 is the first width that clears it and 125 still
/// cuts; 126 is the smallest whole point that does.
pub const ENDPOINT_MIN: f32 = 126.0;

/// The kit's columns for the visible part of `layout`, in its order.
///
/// Name flexes only while the user has never dragged it: an unset width is the
/// kit's flex column, a set one is fixed. Every column sorts, and clamps to the
/// floor and ceiling core gives it, so a drag can never land on a width the
/// layout would refuse. Endpoint's floor is the kit face's, not core's.
pub fn table_columns(layout: &ColumnLayout) -> Vec<TableColumn> {
    layout
        .order()
        .iter()
        .filter(|column| layout.is_visible(**column))
        .map(|column| {
            let min = if *column == ColumnId::Endpoint {
                ENDPOINT_MIN.max(column.min_width())
            } else {
                column.min_width()
            };
            let sized = TableColumn::new(column.id(), column.label())
                .min(min)
                .max(ColumnId::MAX_WIDTH)
                .sortable();
            if *column == ColumnId::Name && !layout.is_custom(ColumnId::Name) {
                sized.flex(1.0)
            } else {
                sized.width(layout.width(*column).max(min))
            }
        })
        .collect()
}

/// Pushes the layout's order, visibility and widths into the kit's state.
///
/// Runs after every layout edit and worker reply, never from the view. A
/// resize drag in progress writes the kit's width on every move, so a worker
/// reply landing mid-drag puts the layout's width back for one frame; the
/// kit's next move rewrites it from the drag's own start, so the drag stays
/// right. Overwriting a width the kit held from an earlier drag is what keeps
/// a sheet verb's width from losing to a stale one.
pub fn reconcile(state: &mut TableState, layout: &ColumnLayout) {
    // The kit appends columns its order does not list, so the lead gutter
    // goes first explicitly; the layout's seven follow in the user's order.
    state.set_column_order(
        std::iter::once(crate::LEAD).chain(layout.order().iter().map(|column| column.id())),
    );
    for column in ColumnId::ALL {
        state.set_column_hidden(column.id(), !layout.is_visible(column));
        match layout.is_custom(column) {
            true => state.set_column_width(column.id(), layout.width(column)),
            false => state.reset_column_width(column.id()),
        }
    }
}

/// Every column whose kit width disagrees with the layout, with the width the
/// layout should take: `Some` to set it from a drag, `None` because the kit
/// cleared it (a double-click on a header edge resets, and the kit's reset
/// never reaches past its own state).
///
/// Read by the frame's poll. [`reconcile`] makes the kit mirror the layout
/// after every layout edit and worker reply, so at rest the two agree and any
/// disagreement is a user gesture on the kit's handle.
pub fn dragged_widths(state: &TableState, layout: &ColumnLayout) -> Vec<(ColumnId, Option<f32>)> {
    ColumnId::ALL
        .iter()
        .copied()
        .filter_map(|column| match state.column_width(column.id()) {
            Some(kit) => {
                let mut as_stored = *layout;
                as_stored.set_width(column, kit);
                (as_stored != *layout).then_some((column, Some(kit)))
            }
            None if layout.is_custom(column) => Some((column, None)),
            None => None,
        })
        .collect()
}

/// Moves the visible column at `from` to `to` in the layout, both places among
/// the columns the table shows, the lead gutter at 0 counted and never moved.
/// Hidden columns keep their places relative to their neighbours, as the kit
/// keeps them. A move that names the gutter changes nothing.
pub fn move_visible(layout: &mut ColumnLayout, from: usize, to: usize) {
    let mut visible: Vec<ColumnId> = layout
        .order()
        .iter()
        .copied()
        .filter(|column| layout.is_visible(*column))
        .collect();
    // Index 0 is the gutter; the layout's first visible column sits at 1.
    let (from, to) = match (from.checked_sub(1), to.checked_sub(1)) {
        (Some(from), Some(to)) if from < visible.len() && to < visible.len() => (from, to),
        _ => return,
    };
    if from == to {
        return;
    }
    let moved = visible.remove(from);
    // The kit's rule: the column lands before the one now at `to`, or after
    // the last when `to` is past the end.
    let anchor = match visible.get(to) {
        Some(next) => (*next, false),
        None => match visible.last() {
            Some(last) => (*last, true),
            None => return,
        },
    };
    layout.move_column(moved, anchor.0, anchor.1);
}

/// Sorts `rows` the way the header says. View state only: nothing here reaches
/// the store or the worker.
///
/// The comparator is core's, so a missing value (an unmeasured latency, a row
/// with no traffic yet) pins last in both directions and never floats to the
/// top when the direction flips; ties fall back to numeric row-id order.
pub fn sort_rows(rows: &mut [ProxyConfig], column: ColumnId, direction: SortDir) {
    let (latency, pairs, text) = (HashMap::new(), HashMap::new(), HashMap::new());
    let context = SortContext {
        latency: &latency,
        data_traffic: &pairs,
        totals: &pairs,
        out_ips: &text,
        upstreams: &text,
    };
    let core_direction = match direction {
        SortDir::Ascending => manyproxy_core::SortDirection::Ascending,
        SortDir::Descending => manyproxy_core::SortDirection::Descending,
    };
    let sort = manyproxy_core::LibrarySort::new(column.sort_key(), core_direction);
    rows.sort_by(|a, b| compare_library_rows(&context, sort, a, b));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_width_the_layout_would_store_differently_counts_as_dragged() {
        let mut layout = ColumnLayout::default();
        layout.set_width(ColumnId::Endpoint, 150.0);
        let mut state = TableState::new();
        reconcile(&mut state, &layout);
        assert!(
            dragged_widths(&state, &layout).is_empty(),
            "a kit state that mirrors the layout dragged nothing"
        );

        state.set_column_width("endpoint", 200.0);
        assert_eq!(
            dragged_widths(&state, &layout),
            vec![(ColumnId::Endpoint, Some(200.0))]
        );

        // Core rounds, so a drag that lands within half a point of the
        // committed width is the same width.
        state.set_column_width("endpoint", 150.4);
        assert!(
            dragged_widths(&state, &layout).is_empty(),
            "back at the committed width is no change"
        );

        // The kit clears its width on a double-click; that is a reset.
        state.reset_column_width("endpoint");
        assert_eq!(
            dragged_widths(&state, &layout),
            vec![(ColumnId::Endpoint, None)],
            "a cleared kit width resets the layout's"
        );

        // A column the layout never customised reads the same as unset.
        let mut untouched = TableState::new();
        reconcile(&mut untouched, &ColumnLayout::default());
        assert!(dragged_widths(&untouched, &ColumnLayout::default()).is_empty());
    }

    #[test]
    fn a_header_drop_moves_the_layout_column_and_leaves_hidden_ones_in_place() {
        // Visible, the gutter first: lead(0), Name(1), Endpoint(2), Health(3),
        // Group(4); Protocol hides between Group and Upstream. The places are
        // the kit's, among the visible columns with the gutter counted.
        let mut layout = ColumnLayout::default();
        move_visible(&mut layout, 4, 1);
        assert_eq!(
            layout.order(),
            &[
                ColumnId::Group,
                ColumnId::Name,
                ColumnId::Endpoint,
                ColumnId::Health,
                ColumnId::Protocol,
                ColumnId::Upstream,
                ColumnId::Traffic,
            ],
            "Group dropped into the first slot after the gutter lands before Name"
        );
        assert_eq!(
            layout.order()[4],
            ColumnId::Protocol,
            "and the hidden Protocol stays where it was"
        );

        let mut layout = ColumnLayout::default();
        move_visible(&mut layout, 1, 3);
        assert_eq!(
            layout.order()[..4],
            [
                ColumnId::Endpoint,
                ColumnId::Health,
                ColumnId::Name,
                ColumnId::Group
            ],
            "Name dropped into Health's old slot lands before Group"
        );

        let mut layout = ColumnLayout::default();
        move_visible(&mut layout, 1, 4);
        assert_eq!(
            layout.order()[..4],
            [
                ColumnId::Endpoint,
                ColumnId::Health,
                ColumnId::Group,
                ColumnId::Name
            ],
            "Name dropped past the end lands last of the visible"
        );

        let mut layout = ColumnLayout::default();
        move_visible(&mut layout, 0, 2);
        move_visible(&mut layout, 2, 0);
        move_visible(&mut layout, 3, 9);
        assert_eq!(
            layout.order(),
            &ColumnId::ALL,
            "the gutter and out-of-range places move nothing"
        );
    }

    #[test]
    fn the_caption_drops_only_the_fact_a_shown_column_carries() {
        let mut row = ProxyConfig {
            id: "1".to_owned(),
            name: "Alpha".to_owned(),
            protocol: "vless".to_owned(),
            params: manyproxy_core::Secret::default(),
            group: "work".to_owned(),
            enabled: true,
            bind_ip: "127.0.0.1".to_owned(),
            port: 10801,
            subscription_id: None,
            identity_key: None,
            preset_id: None,
        };
        let both = Fold {
            group: true,
            protocol: true,
            caption: true,
        };
        assert_eq!(
            both.caption(&row, None).as_deref(),
            Some("work \u{b7} vless")
        );
        assert_eq!(
            both.caption(&row, Some("Amsterdam edge")).as_deref(),
            Some("work \u{b7} vless \u{b7} via Amsterdam edge")
        );
        assert_eq!(
            Fold {
                group: false,
                protocol: true,
                caption: true
            }
            .caption(&row, None)
            .as_deref(),
            Some("vless"),
            "a shown Group column takes its fact back"
        );
        assert_eq!(
            Fold {
                group: true,
                protocol: false,
                caption: true
            }
            .caption(&row, None)
            .as_deref(),
            Some("work"),
            "and a shown Protocol column takes its own"
        );
        assert_eq!(
            Fold {
                group: false,
                protocol: false,
                caption: true
            }
            .caption(&row, None),
            None,
            "with both columns shown the caption has nothing to say"
        );
        assert_eq!(
            Fold {
                group: false,
                protocol: false,
                caption: true
            }
            .caption(&row, Some("Amsterdam edge"))
            .as_deref(),
            Some("via Amsterdam edge"),
            "a chain's hop is never folded away"
        );
        row.group.clear();
        assert_eq!(
            Fold {
                group: true,
                protocol: true,
                caption: true
            }
            .caption(&row, None)
            .as_deref(),
            Some("vless"),
            "an empty group leaves no dangling dot"
        );
        assert_eq!(
            Fold {
                caption: false,
                ..both
            }
            .caption(&row, None),
            None,
            "the compact pitch has no caption"
        );
    }
}
