//! The table's columns, derived on every view from the one `ColumnLayout`.
//!
//! `manyproxy_core::ColumnLayout` is the single source of truth for which
//! columns show, in what order and how wide. The kit's `TableState` keeps its
//! own order, visibility and widths, but it is never the keeper: the view
//! rebuilds the kit's columns from the layout and [`reconcile`] pushes the
//! whole layout into the `TableState` after every layout edit and worker reply,
//! so at rest the kit mirrors the layout exactly. The one thing the kit writes
//! that the layout does not yet know is a width mid-drag: it offers no
//! drag-ended hook, so [`dragged_widths`] reads that width back on mouse-up.

use std::borrow::Cow;
use std::collections::HashMap;

use manyproxy_core::{
    compare_library_rows, endpoint_full, ColumnId, ColumnLayout, ProxyConfig, RowMetrics, RowPhase,
    SortContext,
};
use rune::el;
use rune_kit::{Cell, SortDir, TableColumn, TableState};

/// What a row's cell shows in `column`. Health, Upstream and Traffic show a
/// dash until the task that puts the health map, chain hops and traffic totals
/// on the worker's row reply lands.
pub fn cell(row: &ProxyConfig, column: ColumnId) -> Cell {
    match column {
        ColumnId::Name => Cell::text(row.name.as_str()),
        ColumnId::Endpoint => Cell::text(endpoint_full(&row.bind_ip, row.port)).mono(),
        ColumnId::Health | ColumnId::Upstream | ColumnId::Traffic => Cell::text("\u{2014}").muted(),
        ColumnId::Group => Cell::text(row.group.as_str()),
        ColumnId::Protocol => Cell::text(row.protocol.as_str()),
    }
}

/// The lead gutter's mark for `phase`: a filled circle in the phase's tone,
/// a 24pt mark and not a button. The kit's `Glyphs` has no plain dot, so the
/// circle is an element at core's `RowMetrics::GLYPH`.
pub fn lead(phase: RowPhase, kit: &'static rune_kit::Kit) -> Cell {
    let (word, tone) = match phase {
        RowPhase::Running => ("Running", kit.c.success.fg),
        RowPhase::Starting => ("Starting", kit.c.text_muted),
        RowPhase::Stopped => ("Stopped", kit.c.text_muted),
        RowPhase::Failed => ("Failed", kit.c.danger.fg),
    };
    Cell::el(
        el().key("mark")
            .role("img")
            .label_static(word)
            .focusable(false)
            .size(RowMetrics::LEAD, RowMetrics::GLYPH)
            .center()
            .child(
                el().size(RowMetrics::GLYPH, RowMetrics::GLYPH)
                    .radius(RowMetrics::GLYPH / 2.0)
                    .fill(tone),
            ),
    )
}

/// How wide `row`'s cell in `column` lays out, in points, in the face and
/// features the kit's table paints cells with (`TableStyle::from_kit`: mono
/// with tabular digits for Endpoint, the small UI face for the rest). Fit
/// reads this; the frame loop never does.
pub fn measure(row: &ProxyConfig, column: ColumnId, kit: &'static rune_kit::Kit) -> f32 {
    let style = match column {
        ColumnId::Endpoint => kit.ty.mono.features("'tnum' 1"),
        _ => kit.ty.text_small,
    };
    let text = match column {
        ColumnId::Name => Cow::Borrowed(row.name.as_str()),
        ColumnId::Endpoint => Cow::Owned(endpoint_full(&row.bind_ip, row.port)),
        ColumnId::Health | ColumnId::Upstream | ColumnId::Traffic => Cow::Borrowed("\u{2014}"),
        ColumnId::Group => Cow::Borrowed(row.group.as_str()),
        ColumnId::Protocol => Cow::Borrowed(row.protocol.as_str()),
    };
    rune::text::advance(&text, style)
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
/// Read on mouse-up. [`reconcile`] makes the kit mirror the layout after every
/// layout edit and worker reply, so at rest the two agree and any disagreement
/// is a user gesture on the kit's handle.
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
}
