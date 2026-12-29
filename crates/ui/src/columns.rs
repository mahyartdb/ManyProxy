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
//! frame's poll once the drag has rested. An unset Name takes its measured
//! width ([`unset_name_width`]); the trailing reserve is the one flex column.

use std::borrow::Cow;
use std::collections::HashMap;

use manyproxy_core::{
    compare_library_rows, endpoint_display, failure_label, format_bytes, proxy_urls,
    requires_lan_confirm, upstream_host_port, url_test_sparkline, ColumnId, ColumnLayout, Density,
    HealthHistoryEntry, ProxyConfig, RowHealth, RowState, SortContext,
};
use rune::{col, el, row, text, Align, El, TextStyle};
use rune_kit::{
    Badge, BadgeVariant, Cell, IconButton, IconButtonVariant, Kit, SortDir, TableColumn, TableState,
};

use crate::palette;
use crate::{t, tf};

/// Base `kit.ty.ui.size` at 100% text scale (`Kit::from_palette`), used to
/// scale line heights with `TextSize` without locking the kit cache per row.
const BASE_UI_SIZE: f32 = 13.0;

/// The horizontal cell padding configured on `table_style`.
const CELL_PAD: f32 = 8.0;

/// The endpoint chip's height in `density` at `kit`'s text size: 24pt single-line
/// in compact density (inside a 30pt row) and 31pt two-line in comfortable
/// density when the row carries the LAN exposure warning (inside a 36pt row),
/// scaling with `TextSize`.
pub fn chip_height(kit: &Kit, density: Density) -> f32 {
    let scale = text_scale(kit);
    if density == Density::Compact {
        (24.0 * scale).round()
    } else {
        lan_chip_height(kit)
    }
}

fn lan_chip_height(kit: &Kit) -> f32 {
    let scale = text_scale(kit);
    let scheme_lh = (12.0 * scale * 2.0).round() / 2.0;
    let addr_lh = (15.0 * scale * 2.0).round() / 2.0;
    (scheme_lh + addr_lh + 4.0).round()
}
/// The narrowest the chip may be in the comfortable pitch. The Endpoint
/// column's floor leaves this much inside the kit's cell padding.
pub const CHIP_MIN_WIDTH: f32 = 96.0;

/// The trailing reserve column's id. Not a `ColumnId`: the user never hides,
/// moves or resizes it.
pub const RESERVE: &str = "reserve";

/// The trailing reserve's inner content width: three 24pt `IconButton::Regular`
/// squares and two 4pt gaps.
const RESERVE_CONTENT: f32 = 80.0;

/// The trailing reserve column's width, including the table's `cell_pad` on
/// both sides (`80 + 2 * 8 = 96pt`), so no action clips on the right edge.
pub const RESERVE_WIDTH: f32 = RESERVE_CONTENT + 2.0 * CELL_PAD;

/// Horizontal chrome `Badge::build` adds (`px(4.0)` on each side).
const BADGE_CHROME: f32 = 8.0;

fn text_scale(kit: &Kit) -> f32 {
    kit.ty.ui.size / BASE_UI_SIZE
}

pub(crate) fn name_style(kit: &Kit) -> TextStyle {
    // 14pt medium on a 17pt line (21pt at 125%) so name (17) + caption (13) =
    // 30pt fits the 36pt comfortable row with 3pt breathing room top and bottom.
    let lh = (17.0 * text_scale(kit) * 2.0).round() / 2.0;
    kit.ty.body_medium.lh(lh)
}

pub(crate) fn caption_style(kit: &Kit) -> TextStyle {
    let lh = (13.0 * text_scale(kit) * 2.0).round() / 2.0;
    kit.ty.small.lh(lh)
}

fn badge_font(kit: &Kit) -> TextStyle {
    TextStyle {
        line_height: 11.0,
        ..kit.ty.small_medium
    }
}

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
pub(crate) const PENCIL: rune::Icon = rune::Icon {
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

/// What a row's cell shows in `column` at `density`. Health takes the worker's
/// verdict and history; Upstream is `RowPhase::upstream_host_port`, or a
/// chain's exit hop; Traffic is the row's stored totals, empty on a stopped
/// row; Endpoint collapses to a single 24pt line in compact density.
/// The vertical hairline between body cells, drawn inside each cell at its
/// right edge: the header's rule runs between header cells (`TableStyle.rule`
/// is the header's own), and until the body carried the same mark the grid
/// read as floating headers over unbounded text. The rule is the cell's last
/// device column, so header and body rules land on the same x. The reserve
/// column never calls this: its actions end the row, and a rule after them
/// would sit against the window's own edge.
fn with_column_rule(inner: El, kit: &'static Kit) -> Cell {
    Cell::el(
        row()
            .key("cell-rule")
            .w_full()
            .h_full()
            .border_sides([0.0, 1.0, 0.0, 0.0], palette::tones(kit.dark).hairline)
            .center_y()
            .child(inner),
    )
}

pub fn cell_for_density(
    row: &ProxyConfig,
    column: ColumnId,
    kit: &'static Kit,
    density: Density,
    facts: RowFacts<'_>,
) -> Cell {
    match column {
        ColumnId::Name => with_column_rule(nameplate(row, kit, facts.fold, facts.via), kit),
        ColumnId::Endpoint => with_column_rule(chip(row, kit, density), kit),
        ColumnId::Health => with_column_rule(health_cell(facts.health, facts.history, kit), kit),
        ColumnId::Upstream => with_column_rule(upstream_cell(facts.upstream, kit), kit),
        ColumnId::Traffic => with_column_rule(traffic_cell(facts.traffic, facts.serving, kit), kit),
        ColumnId::Group => with_column_rule(
            text(group_display(&row.group).into_owned())
                .font(kit.ty.text_small)
                .color(kit.c.text_base)
                .truncate()
                .shrink()
                .min_w(0.0),
            kit,
        ),
        ColumnId::Protocol => with_column_rule(protocol_cell(row, kit), kit),
    }
}

/// The protocol cell: a kit `Badge` so protocol names sit as quiet metadata
/// instead of competing with row names.
fn protocol_cell(row: &ProxyConfig, kit: &'static Kit) -> El {
    let label = row.protocol.as_str();
    el().key("protocol-cell")
        .w_full()
        .h_full()
        .center_y()
        .child(
            Badge::new(label)
                .variant(BadgeVariant::Neutral)
                .build(kit)
                .key("protocol-badge"),
        )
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

/// The traffic cell: `TX tx · RX rx`, muted and right-aligned via the column's
/// `Align::End`. A stopped row reads as its zeros, so the column always shows
/// data; the stored totals are the serving row's. Never a dash.
fn traffic_cell(traffic: Option<(u64, u64)>, serving: bool, kit: &'static Kit) -> El {
    // Not full-width: the column is `Align::End`, so the kit justifies this
    // cell to the column's right edge under its header. A full-width cell
    // left its values at the column's start, apart from a right-set header.
    let cell = el().key("traffic-cell").h_full().center_y();
    let (rx, tx) = if serving {
        traffic.unwrap_or((0, 0))
    } else {
        (0, 0)
    };
    cell.child(
        text(tf!(
            "columns.traffic",
            up = format_bytes(tx),
            down = format_bytes(rx)
        ))
        .key("traffic-text")
        .font(kit.ty.mono.features("'tnum' 1"))
        .align(Align::End)
        .color(kit.c.text_muted)
        .truncate()
        .shrink()
        .min_w(0.0),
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
    let has_spark = latencies.len() >= 2;
    let mut cell = el().key("health-cell").w_full().h_full().center_y();
    if has_spark {
        // Taffy ignores auto margins on absolute children, so wrapping the
        // 12pt sparkline in a full-height flex box centres it vertically at
        // every density and text scale instead of hardcoding a top offset.
        cell = cell.child(
            el().absolute(0.0, 0.0)
                .h_full()
                .center_y()
                .a11y_hidden()
                .child(crate::inspector::sparkline(&latencies, kit).w(24.0).h(12.0)),
        );
    }
    cell.child(
        text(word)
            .key("health-text")
            .font(kit.ty.text_xsmall)
            .color(color)
            .truncate()
            .ml(if has_spark { 28.0 } else { 0.0 }),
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
    pub(crate) fn caption<'a>(
        &self,
        row: &'a ProxyConfig,
        via: Option<&'a str>,
    ) -> Option<Cow<'a, str>> {
        if !self.caption {
            return None;
        }
        let mut parts = Vec::with_capacity(3);
        if self.group && !row.group.trim().is_empty() {
            parts.push(group_display(&row.group));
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

/// The name in `body_medium` (14pt at 500 weight on a 17pt line), and under it
/// one caption line, `group · protocol`, muted (11pt on a 13pt line): together
/// 30pt inside the 36pt comfortable row with 3pt breathing room top and bottom.
/// The name truncates and keeps its whole text as a tooltip, as a text cell
/// does.
fn nameplate(row: &ProxyConfig, kit: &'static Kit, fold: &Fold, via: Option<&str>) -> El {
    let caption = fold.caption(row, via);
    let mut plate = col().key("nameplate").gap(0.0).min_w(0.0).shrink().child(
        text(row.name.as_str())
            .key("name")
            .font(name_style(kit))
            // The name leads the row: the strong ink over the muted caption.
            .color(kit.c.text_strong)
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
                .font(caption_style(kit))
                .color(kit.c.text_muted)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    }
    plate
}

/// The endpoint chip: the host-first `host:port` address in mono, centred
/// vertically, with hover/press fill only (no resting border). In comfortable
/// density a LAN-exposed row adds its exposure warning caption above the
/// address; loopback rows and compact density show the address alone so the
/// column never repeats `SOCKS5 · HTTP` on every row. A press copies the SOCKS
/// URL; resting on it shows both. Missing kit feature: a multi-line chip button
/// (for LAN rows), so this is a custom `El` and not a `Button`.
///
/// Not a Tab stop: the table is one focus stop, and a control in every row
/// would multiply the stops by the mounted rows. The verb has two keyboard
/// paths without it, `Ctrl+E` and the inspector's Edit.
fn chip(row: &ProxyConfig, kit: &'static Kit, density: Density) -> El {
    let (socks, http) = proxy_urls(&row.bind_ip, row.port);
    let lan = requires_lan_confirm(&row.bind_ip);
    let label = tf!("columns.copy-socks-for", name = row.name);
    let address = endpoint_display(&row.bind_ip, row.port);
    let scale = text_scale(kit);
    let base = if density == Density::Compact || !lan {
        let base_lh = if density == Density::Compact {
            16.0
        } else {
            15.0
        };
        let addr_lh = (base_lh * scale * 2.0).round() / 2.0;
        rune::row()
            .key("endpoint-chip")
            .role("button")
            .label(label)
            .description(tf!("columns.copies", socks = socks))
            .focusable(false)
            .cursor(rune::Cursor::Pointer)
            .w_full()
            .min_w(CHIP_MIN_WIDTH)
            .h(chip_height(kit, density))
            .px(6.0)
            .center_y()
            .radius(kit.radius.sm)
            .help(socks.clone())
            .help_row(http.clone())
            .on_press(move |_app: &mut crate::App, tx: &mut rune::Tx| tx.copy(socks.clone()))
            .child(
                text(address)
                    .key("address")
                    .font(kit.ty.mono.features("'tnum' 1").lh(addr_lh))
                    .color(kit.c.text_base)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
    } else {
        // 11/12 caption + 12/15 mono + py(2.0)*2 = 31pt (38pt at 125%) inside a
        // 36pt (45pt at 125%) row; no resting border so strokes never clip glyphs.
        let scheme_lh = (12.0 * scale * 2.0).round() / 2.0;
        let addr_lh = (15.0 * scale * 2.0).round() / 2.0;
        col()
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
            .h(lan_chip_height(kit))
            .py(2.0)
            .px(6.0)
            .gap(0.0)
            .radius(kit.radius.sm)
            .help(socks.clone())
            .help_row(http.clone())
            .on_press(move |_app: &mut crate::App, tx: &mut rune::Tx| tx.copy(socks.clone()))
            .child(
                text(tf!("columns.lan", bind = row.bind_ip.trim()))
                    .key("scheme")
                    .font(kit.ty.small.lh(scheme_lh))
                    .color(palette::tones(kit.dark).advisory_text[0])
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
            .child(
                text(address)
                    .key("address")
                    .font(kit.ty.mono.features("'tnum' 1").lh(addr_lh))
                    .color(kit.c.text_base)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
    };

    // The kit's own hover and press look, so the chip answers the pointer as
    // every kit button does.
    kit.interactive(base)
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

/// The trailing reserve column: at least `RESERVE_WIDTH`, empty header, not
/// sortable or resizable, always last so horizontal scrolling never drags row
/// actions off-screen. It is the table's one flex column: whatever the named
/// columns leave lands after the last of them, and its actions sit at its end.
pub fn reserve_column() -> TableColumn {
    TableColumn::new(RESERVE, "")
        .flex(1.0)
        .min(RESERVE_WIDTH)
        .align(Align::End)
        .resizable(false)
}

/// The trailing reserve cell for `id`, ready to mount as a `TableColumn` cell.
pub fn reserve_cell(
    id: Option<&str>,
    kit: &'static Kit,
    running: bool,
    name: &str,
    shown: bool,
) -> Cell {
    Cell::el(match id {
        Some(id) => reserve(id, kit, running, name, shown),
        None => empty_reserve(),
    })
}

/// The Start or Stop of a row's reserve, its Edit pencil and its More: each a
/// 24pt square (`IconButtonVariant::GhostMuted`), filling the 80pt inner slot
/// inside the 96pt `RESERVE_WIDTH` column (`80 + 2 * 8pt cell_pad`).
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
    let glyph: &rune::Icon = if running {
        &STOP
    } else {
        kit.glyph.triangle_right
    };
    let (press_id, more_id, edit_id) = (id.to_owned(), id.to_owned(), id.to_owned());
    row()
        .key(format!("row-{id}/actions"))
        .w(RESERVE_CONTENT)
        .h_full()
        .shrink()
        .gap(4.0)
        .justify_end()
        .center_y()
        .child(paint(
            IconButton::new(glyph)
                .variant(IconButtonVariant::GhostMuted)
                .label(tf!("columns.reserve.verb", verb = verb.word(), name = name))
                .on_press(move |app: &mut crate::App| app.row_action(press_id.clone(), verb))
                .build(kit)
                .key(key),
        ))
        .child(paint(
            IconButton::new(&PENCIL)
                .variant(IconButtonVariant::GhostMuted)
                .label(tf!("columns.reserve.edit", name = name))
                .on_press(move |app: &mut crate::App, tx: &mut rune::Tx| {
                    app.open_editor_for(&edit_id, crate::EditorKind::Endpoint, tx)
                })
                .build(kit)
                .key("edit"),
        ))
        .child(paint(
            IconButton::new(kit.glyph.chevron_down)
                .variant(IconButtonVariant::GhostMuted)
                .label(tf!("columns.reserve.more", name = name))
                .on_press(move |app: &mut crate::App, tx: &mut rune::Tx| {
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
    el().key("actions").w(RESERVE_CONTENT).h(0.0)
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

/// The group name as the user reads it: the reserved default group wears
/// the nav's `Ungrouped`, never the stored sentinel. The glossary reserves
/// `Ungrouped` and keeps `default` out of user-facing copy.
pub(crate) fn group_display(group: &str) -> Cow<'_, str> {
    if group == manyproxy_core::DEFAULT_GROUP {
        Cow::Borrowed(t!("nav.ungrouped"))
    } else {
        Cow::Borrowed(group)
    }
}

/// How wide `row`'s cell in `column` lays out, in points, in the face and
/// features the kit's table paints cells with. Fit reads this; the frame loop
/// never does.
pub fn measure(row: &ProxyConfig, column: ColumnId, kit: &'static Kit) -> f32 {
    if column == ColumnId::Protocol {
        return rune::text::advance(row.protocol.as_str(), badge_font(kit)) + BADGE_CHROME;
    }
    let (style, lines): (rune::TextStyle, Vec<Cow<'_, str>>) = match column {
        ColumnId::Name => (
            kit.ty.body_medium,
            vec![
                Cow::Borrowed(row.name.as_str()),
                group_display(&row.group),
                Cow::Borrowed(row.protocol.as_str()),
            ],
        ),
        ColumnId::Endpoint => {
            let mut lines = vec![Cow::Owned(endpoint_display(&row.bind_ip, row.port))];
            if requires_lan_confirm(&row.bind_ip) {
                lines.push(Cow::Owned(tf!("columns.lan", bind = row.bind_ip.trim())));
            }
            (kit.ty.mono.features("'tnum' 1"), lines)
        }
        ColumnId::Health => (kit.ty.text_xsmall, vec![Cow::Borrowed("Not tested")]),
        // The widest address a cell can show: `255.255.255.255:65535`.
        ColumnId::Upstream => (
            kit.ty.mono.features("'tnum' 1"),
            vec![Cow::Borrowed("255.255.255.255:65535")],
        ),
        ColumnId::Traffic => (
            kit.ty.mono.features("'tnum' 1"),
            vec![Cow::Borrowed("TX 999.9 MB \u{b7} RX 999.9 MB")],
        ),
        ColumnId::Group => (kit.ty.text_small, vec![group_display(&row.group)]),
        ColumnId::Protocol => unreachable!(),
    };
    lines
        .iter()
        .map(|line| rune::text::advance(line, style))
        .fold(0.0, f32::max)
}

/// The narrowest Endpoint may be: the smallest width at which a loopback
/// address with a five-digit port (`127.0.0.1:10801`) renders whole inside the
/// chip in the kit's mono face at its default size. The width is *measured*,
/// not fixed: the mono face advances differently per rasteriser (Windows
/// measured the text at 105.47pt, which with 8pt cell padding and 6pt chip
/// padding each side totals 133.47pt, so 134 cleared it there), and a floor
/// from one platform's number ellipsises the address on another. Measuring
/// the address at run time through the same `measure` the app lays out with
/// keeps the floor correct wherever it runs, with headroom for the
/// rasteriser's own rounding.
pub fn endpoint_min() -> f32 {
    let kit = crate::base_kit(true);
    let text = endpoint_display("127.0.0.1", 10801);
    let measured = rune::text::advance(&text, kit.ty.mono.features("'tnum' 1"));
    (measured + 2.0 * CELL_PAD + 2.0 * 6.0 + 2.0).max(134.0)
}

/// The width `table_columns` declares for `column`: the user's, or the
/// column's default, never under the floor the table gives it.
pub fn declared_width(layout: &ColumnLayout, column: ColumnId) -> f32 {
    let min = if column == ColumnId::Endpoint {
        endpoint_min().max(column.min_width())
    } else {
        column.min_width()
    };
    layout.width(column).max(min)
}

/// The width an unset Name column declares: its measured nameplate
/// (`measured`, see `App::measure_name_column`), or what the `viewport` has
/// room for beside the gutter, the other columns and the reserve, whichever
/// is narrower; never under the floor. A table with less room than that
/// scrolls, as it did when Name flexed up from its floor.
pub fn unset_name_width(layout: &ColumnLayout, viewport: f32, measured: f32) -> f32 {
    let others: f32 = ColumnId::ALL
        .iter()
        .filter(|column| layout.is_visible(**column) && **column != ColumnId::Name)
        .map(|column| declared_width(layout, *column))
        .sum();
    let room = viewport - crate::mark::GUTTER - others - RESERVE_WIDTH;
    measured
        .min(room)
        .max(ColumnId::Name.min_width())
        .min(ColumnId::MAX_WIDTH)
}

/// The kit's columns for the visible part of `layout`, in its order.
///
/// Name takes `name_width` while the user has never dragged it, and its set
/// width after; every other column is fixed. Every column sorts, and clamps
/// to the floor and ceiling core gives it, so a drag can never land on a
/// width the layout would refuse. Endpoint's floor is the kit face's, not
/// core's.
pub fn table_columns(layout: &ColumnLayout, name_width: f32) -> Vec<TableColumn> {
    layout
        .order()
        .iter()
        .filter(|column| layout.is_visible(**column))
        .map(|column| {
            let min = if *column == ColumnId::Endpoint {
                endpoint_min().max(column.min_width())
            } else {
                column.min_width()
            };
            let mut sized = TableColumn::new(column.id(), column.label())
                .min(min)
                .max(ColumnId::MAX_WIDTH)
                .sortable();
            if *column == ColumnId::Traffic {
                sized = sized.align(Align::End);
            }
            if *column == ColumnId::Name && !layout.is_custom(ColumnId::Name) {
                sized.width(name_width)
            } else {
                sized.width(declared_width(layout, *column))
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
pub fn sort_rows(
    rows: &mut [ProxyConfig],
    column: ColumnId,
    direction: SortDir,
    context: &SortContext<'_>,
    running: &std::collections::HashSet<String>,
) {
    let core_direction = match direction {
        SortDir::Ascending => manyproxy_core::SortDirection::Ascending,
        SortDir::Descending => manyproxy_core::SortDirection::Descending,
    };
    let sort = manyproxy_core::LibrarySort::new(column.sort_key(), core_direction);
    rows.sort_by(|a, b| compare_library_rows(context, sort, a, b, running));
}

#[cfg(test)]
mod tests {
    use super::*;
    use manyproxy_core::RowMetrics;
    use rune::Runtime;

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
            group_id: None,
            owned: false,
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

    #[test]
    fn table_columns_aligns_traffic_end_and_pins_reserve_column() {
        let mut layout = ColumnLayout::default();
        layout.set_hidden(ColumnId::Protocol, false);
        layout.set_hidden(ColumnId::Upstream, false);
        layout.set_hidden(ColumnId::Traffic, false);
        let cols = table_columns(&layout, ColumnId::Name.min_width());
        let traffic = cols
            .iter()
            .find(|c| c.id() == ColumnId::Traffic.id())
            .expect("Traffic column");
        assert_eq!(traffic.alignment(), Align::End);
        assert_eq!(traffic.fixed_width(), Some(RowMetrics::TRAFFIC));

        let reserve = reserve_column();
        assert_eq!(reserve.id(), RESERVE);
        assert_eq!(reserve.title(), "");
        // The table's one flex column: the leftover lands in it, and it is
        // never narrower than the actions it holds.
        assert_eq!(reserve.flex_weight(), Some(1.0));
        assert_eq!(reserve.min_width(), RESERVE_WIDTH);
        assert_eq!(reserve.alignment(), Align::End);
        assert!(!reserve.is_sortable());
        assert!(!reserve.is_resizable());
        assert_eq!(RESERVE_WIDTH, 96.0);
    }

    #[test]
    fn an_unset_name_is_content_wide_and_never_wider_than_the_room() {
        let mut layout = ColumnLayout::default();
        // A 1335pt table has 805pt of room: the column is the nameplate's.
        assert_eq!(unset_name_width(&layout, 1335.0, 320.0), 320.0);
        // A nameplate past the ceiling is held there.
        assert_eq!(
            unset_name_width(&layout, 1335.0, 900.0),
            ColumnId::MAX_WIDTH
        );
        // A narrow table gives Name only what is left; a table with less
        // room than the floor keeps the floor and scrolls. The others' total
        // is what `declared_width` measures now, so the expected remainder is
        // derived from it rather than pinned to one platform's numbers.
        let others: f32 = ColumnId::ALL
            .iter()
            .filter(|column| layout.is_visible(**column) && **column != ColumnId::Name)
            .map(|column| declared_width(&layout, *column))
            .sum();
        let expected =
            (879.0 - crate::mark::GUTTER - others - RESERVE_WIDTH).max(ColumnId::Name.min_width());
        assert_eq!(unset_name_width(&layout, 879.0, 480.0), expected);
        assert_eq!(
            unset_name_width(&layout, 500.0, 480.0),
            ColumnId::Name.min_width()
        );
        // The room counts only the visible columns.
        layout.set_hidden(ColumnId::Group, true);
        assert_eq!(
            unset_name_width(&layout, 879.0, 480.0),
            ColumnId::MAX_WIDTH,
            "with Group hidden the whole nameplate fits"
        );
    }

    #[test]
    fn measure_accounts_for_protocol_badge_chrome_and_scaled_fonts() {
        let kit = crate::base_kit(true);
        let row = ProxyConfig {
            id: "1".to_owned(),
            name: "Alpha".to_owned(),
            protocol: "shadowsocks".to_owned(),
            params: manyproxy_core::Secret::default(),
            group: "work".to_owned(),
            enabled: true,
            bind_ip: "127.0.0.1".to_owned(),
            port: 10801,
            group_id: None,
            owned: false,
            identity_key: None,
            preset_id: None,
        };
        let raw = rune::text::advance("shadowsocks", badge_font(kit));
        let measured = measure(&row, ColumnId::Protocol, kit);
        assert_eq!(measured, raw + BADGE_CHROME);
        assert!(
            measured > raw,
            "Protocol measure must include badge padding: {measured} vs {raw}"
        );
    }

    #[test]
    fn cell_for_density_renders_compact_chip_and_protocol_badge() {
        use rune_kit::{Table, TableStyle};

        struct Scene {
            state: TableState,
            cols: Vec<TableColumn>,
            row: ProxyConfig,
            layout: ColumnLayout,
            density: Density,
        }

        fn view(s: &Scene, _: &mut rune::Cx<Scene>) -> El {
            let kit = crate::base_kit(true);
            let mut tbl = Table::new(
                |s: &Scene| &s.state,
                |s: &mut Scene| &mut s.state,
                |_| 1,
                |_, _| "row-1".into(),
            )
            .style(TableStyle {
                cell_pad: CELL_PAD,
                ..crate::table_style(s.density, kit)
            });
            for c in &s.cols {
                tbl = tbl.column(c.clone());
            }
            let row = s.row.clone();
            let fold = Fold::of(&s.layout, s.density);
            let density = s.density;
            tbl.cell(move |_, _, col_id| {
                let Some(column) = ColumnId::from_id(col_id) else {
                    return Cell::text("");
                };
                cell_for_density(
                    &row,
                    column,
                    kit,
                    density,
                    RowFacts {
                        fold: &fold,
                        via: None,
                        health: None,
                        history: None,
                        upstream: None,
                        traffic: Some((1024 * 1024, 2048 * 1024)),
                        serving: true,
                    },
                )
            })
            .build(s, kit)
        }

        let row = ProxyConfig {
            id: "1".to_owned(),
            name: "Alpha".to_owned(),
            protocol: "shadowsocks".to_owned(),
            params: manyproxy_core::Secret::default(),
            group: "work".to_owned(),
            enabled: true,
            bind_ip: "127.0.0.1".to_owned(),
            port: 10801,
            group_id: None,
            owned: false,
            identity_key: None,
            preset_id: None,
        };
        let mut layout = ColumnLayout::default();
        layout.set_hidden(ColumnId::Protocol, false);
        layout.set_hidden(ColumnId::Traffic, false);
        let cols = table_columns(&layout, ColumnId::Name.min_width());

        let render_row = |row: ProxyConfig, density: Density| {
            let scene = Scene {
                state: TableState::new(),
                cols: cols.clone(),
                row,
                layout,
                density,
            };
            let mut rt = Runtime::new(scene, view, (700.0, 120.0), rune::Env::new(true, 1.0));
            rt.frame(0.0);
            rt.elements()
        };

        let comp = render_row(row.clone(), Density::Comfortable);
        let comp_row = comp
            .iter()
            .find(|e| e.role == "row" && e.key.as_deref() == Some("row-1"))
            .expect("comfortable row")
            .rect;
        let chip_el = comp
            .iter()
            .find(|e| e.key.as_deref() == Some("endpoint-chip"))
            .expect("comfortable chip");
        assert_eq!(chip_el.role, "button");
        let expected = chip_height(crate::base_kit(true), Density::Comfortable);
        assert!((chip_el.rect[3] - expected).abs() <= 1.0);
        assert!(chip_el.rect[3] <= comp_row[3] - 4.0);
        assert!(chip_el.rect[2] >= CHIP_MIN_WIDTH);
        assert_eq!(chip_el.border_color, None);
        assert!(
            !comp.iter().any(|e| e.key.as_deref() == Some("scheme")),
            "loopback rows omit the repeated scheme caption"
        );
        let addr_el = comp
            .iter()
            .find(|e| e.key.as_deref() == Some("address"))
            .expect("loopback address");
        assert_eq!(addr_el.text.as_deref(), Some("127.0.0.1:10801"));
        assert!(!addr_el.text_cut, "loopback host:port fits ENDPOINT_MIN");
        let ep_cell = comp
            .iter()
            .find(|e| e.role == "gridcell" && e.key.as_deref() == Some("endpoint"))
            .expect("endpoint cell");
        let chip_mid = chip_el.rect[1] + chip_el.rect[3] * 0.5;
        let cell_mid = ep_cell.rect[1] + ep_cell.rect[3] * 0.5;
        assert!(
            (chip_mid - cell_mid).abs() <= 0.5,
            "single-line loopback chip is vertically centred ({chip_mid} vs {cell_mid})"
        );

        let mut lan_row = row.clone();
        lan_row.bind_ip = "0.0.0.0".to_owned();
        lan_row.port = 10802;
        let lan_comp = render_row(lan_row, Density::Comfortable);
        let lan_chip = lan_comp
            .iter()
            .find(|e| e.key.as_deref() == Some("endpoint-chip"))
            .expect("lan chip");
        assert_eq!(lan_chip.role, "button");
        assert!(
            (lan_chip.rect[3] - lan_chip_height(crate::base_kit(true))).abs() <= 1.0,
            "LAN chip is the two-line height"
        );
        assert!(lan_chip.rect[3] <= comp_row[3] - 4.0);
        let lan_scheme = lan_comp
            .iter()
            .find(|e| e.key.as_deref() == Some("scheme"))
            .expect("lan warning caption");
        assert_eq!(lan_scheme.text.as_deref(), Some("0.0.0.0 \u{b7} LAN"));
        assert_eq!(
            lan_comp
                .iter()
                .find(|e| e.key.as_deref() == Some("address"))
                .and_then(|e| e.text.as_deref()),
            Some("0.0.0.0:10802")
        );
        let name_el = comp
            .iter()
            .find(|e| e.role == "text" && e.key.as_deref() == Some("name"))
            .expect("name");
        let cap_el = comp
            .iter()
            .find(|e| e.role == "text" && e.key.as_deref() == Some("caption"))
            .expect("caption");
        assert_eq!(name_el.text_style.as_ref().map(|s| s.size), Some(14.0));
        assert_eq!(name_el.text_style.as_ref().map(|s| s.weight), Some(500.0));
        assert_eq!(name_el.rect[3], 17.0);
        assert_eq!(cap_el.rect[3], 13.0);
        assert!(
            name_el.rect[3] + cap_el.rect[3] <= comp_row[3],
            "2-line nameplate ({} + {}) must fit comfortable row ({})",
            name_el.rect[3],
            cap_el.rect[3],
            comp_row[3]
        );
        let badge = comp
            .iter()
            .find(|e| e.key.as_deref() == Some("protocol-badge"))
            .expect("protocol badge");
        assert_ne!(
            badge.role, "status",
            "static protocol badge is not a live status region"
        );
        assert_eq!(badge.rect[3], 16.0);
        let proto_text = comp
            .iter()
            .find(|e| e.role == "text" && e.text.as_deref() == Some("shadowsocks"))
            .expect("protocol text");
        let proto_cell = comp
            .iter()
            .find(|e| e.role == "gridcell" && e.key.as_deref() == Some("protocol"))
            .expect("protocol gridcell");
        assert!(
            !proto_text.text_cut
                && badge.rect[2] <= RowMetrics::PROTOCOL - 2.0 * CELL_PAD
                && badge.rect[0] + badge.rect[2] <= proto_cell.rect[0] + proto_cell.rect[2],
            "shadowsocks badge ({}pt, right={}, text_cut={}) must fit inside protocol cell ({}pt, right={})",
            badge.rect[2],
            badge.rect[0] + badge.rect[2],
            proto_text.text_cut,
            proto_cell.rect[2],
            proto_cell.rect[0] + proto_cell.rect[2],
        );

        let compact = render_row(row.clone(), Density::Compact);
        let chip_el = compact
            .iter()
            .find(|e| e.key.as_deref() == Some("endpoint-chip"))
            .expect("compact chip");
        assert_eq!(chip_el.role, "button");
        assert_eq!(chip_el.rect[3], 24.0);
        assert_eq!(chip_el.border_color, None);
        assert!(!compact.iter().any(|e| e.key.as_deref() == Some("scheme")));
        assert!(compact.iter().any(|e| e.key.as_deref() == Some("address")));
    }

    #[test]
    fn sparkline_centers_vertically_across_densities_and_scales() {
        struct SparkScene {
            row_h: f32,
            kit: &'static Kit,
            history: Vec<HealthHistoryEntry>,
        }
        fn view(s: &SparkScene, _: &mut rune::Cx<SparkScene>) -> El {
            el().size(120.0, s.row_h)
                .child(health_cell(None, Some(&s.history), s.kit))
        }

        for (density, scale) in [
            (Density::Comfortable, 1.0f32),
            (Density::Compact, 1.0f32),
            (Density::Comfortable, 1.25f32),
        ] {
            let size = if scale > 1.0 {
                manyproxy_core::TextSize::LARGE
            } else {
                manyproxy_core::TextSize::DEFAULT
            };
            let kit = crate::scaled_kit(true, size);
            let row_h = crate::table_style(density, kit).row_height;
            let history = vec![
                HealthHistoryEntry {
                    config_id: "1".to_owned(),
                    at: 1,
                    kind: "url_test".to_owned(),
                    latency_ms: Some(40),
                    error: None,
                },
                HealthHistoryEntry {
                    config_id: "1".to_owned(),
                    at: 2,
                    kind: "url_test".to_owned(),
                    latency_ms: Some(80),
                    error: None,
                },
            ];
            let mut rt = Runtime::new(
                SparkScene {
                    row_h,
                    kit,
                    history,
                },
                view,
                (120.0, row_h),
                rune::Env::new(true, 1.0),
            );
            rt.frame(0.0);
            let elements = rt.elements();
            let cell = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("health-cell"))
                .expect("health cell");
            let spark = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("sparkline"))
                .expect("sparkline");
            let cell_mid = cell.rect[1] + cell.rect[3] * 0.5;
            let spark_mid = spark.rect[1] + spark.rect[3] * 0.5;
            assert!(
                (spark_mid - cell_mid).abs() <= 0.5,
                "{density:?} @ {:.0}%: spark mid {spark_mid} != cell mid {cell_mid}",
                scale * 100.0
            );
        }
    }
}
