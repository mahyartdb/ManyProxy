//! The shell: the kit's `SplitView` with the main column in it, over the
//! engine bar. The window is a column, so the bar's rect is
//! `[0, H-40, W, 40]` on every frame and the shell takes everything above.

use manyproxy_core::Density;

use rune::{col, el, icon, row, text, Cx, El, Tx};
use rune_kit::shell::{PaneMotion, PaneState, SidebarPeek, SidebarToggle, SplitView, Toolbar};
use rune_kit::{Button, ButtonVariant, Kit, SplitPane};

use crate::batch;
use crate::{engine_bar, filters, inspector, nav, palette, selection, table_style, App};
use crate::{t, tf};
use nav::NavSelection;

/// The slot that holds the filter row or the batch bar.
pub const SLOT: f32 = 36.0;

/// A standing banner's height, between the band and the slot.
pub const BANNER: f32 = 36.0;

/// The narrowest the console gets and the widest it grows.
pub const CONSOLE_MIN: f32 = 160.0;
pub const CONSOLE_MAX: f32 = 480.0;

/// The split's key, so the view can read its laid-out height back.
const SPLIT: &str = "console-split";

/// The table's floor: the header plus five rows at the current pitch and
/// text size. Below it the console takes no more height from the table.
pub fn table_floor(density: Density, kit: &Kit) -> f32 {
    let style = table_style(density, kit);
    style.header_height + 5.0 * style.row_height
}

/// The ratio that gives the console `height` of a split `span` points tall.
/// The kit takes a 1pt divider off the span before it splits it.
pub fn console_ratio(span: f32, height: f32) -> f32 {
    let available = (span - 1.0).max(0.0);
    1.0 - height / available.max(1.0)
}

/// The console height a split `span` points tall shows at `ratio`.
pub fn console_height(span: f32, ratio: f32) -> f32 {
    ((span - 1.0).max(0.0) * (1.0 - ratio)).clamp(CONSOLE_MIN, CONSOLE_MAX)
}

/// The window: the shell, then the engine bar. `root` wraps both so the
/// dialogs paint above. Files dropped anywhere on it are an import: the
/// one place that takes them, so a drop on the nav or the bar is not lost.
pub fn window(app: &App, cx: &mut Cx<App>, kit: &'static Kit, overlays: &mut Vec<El>) -> El {
    let shell = shell(app, cx, kit, overlays);
    col()
        .key("window")
        .w_full()
        .h_full()
        .on_drop_files(|app: &mut App, files, tx| {
            app.intake(crate::forms::import::Intake::files(files.to_vec()), tx);
        })
        .child(shell.grow(1.0).min_h(0.0))
        .child(engine_bar::bar(app, kit, overlays).h(engine_bar::HEIGHT))
}

/// The band: the filtered count in the leading slot, only while a filter or
/// a search narrows the view (an unfiltered `N of N` says nothing), and
/// trailing controls grouped into primary action, config actions (`Import`,
/// `Add`), a divider, and workspace tools (`Columns`, `Palette`).
fn band(app: &App, kit: &'static Kit, palette: El) -> Toolbar {
    let show_primary = !app.load_failed && !app.rows.is_empty() && app.table.selected_len() < 2;
    let mut bar = Toolbar::new();
    if filters::has_active_filters(app)
        && matches!(&app.nav, NavSelection::Scope(scope) if scope == &app.scope)
    {
        bar = bar.leading(
            text(tf!(
                "filter.count",
                shown = app.visible.len(),
                total = app.scope_total()
            ))
            .key("filter-count")
            .role("status")
            .font(kit.ty.mono.features("'tnum' 1"))
            .color(kit.c.text_muted)
            .truncate(),
        );
    }
    if show_primary {
        bar = bar.trailing(filters::primary_button(app, kit));
    }
    bar.trailing(
        Button::new(t!("band.import"))
            .variant(ButtonVariant::Ghost)
            .on_press(|app: &mut App, tx: &mut Tx| app.browse_for_import(tx))
            .build(kit)
            .key("import-action"),
    )
    .trailing(
        Button::new(t!("band.add"))
            .variant(ButtonVariant::Ghost)
            .on_press(|app: &mut App, tx: &mut Tx| {
                app.open_editor_for_new(crate::EditorKind::Config, tx)
            })
            .build(kit)
            .key("add-action"),
    )
    .trailing(
        el().key("band-divider")
            .w(1.0)
            .h(16.0)
            .mx(4.0)
            .fill(kit.c.border_base)
            .a11y_hidden(),
    )
    .trailing(
        Button::new(t!("band.columns"))
            .variant(ButtonVariant::Ghost)
            .expanded(app.sheet)
            .on_press(|app: &mut App| app.sheet = true)
            .build(kit)
            .key("columns-action"),
    )
    .trailing(palette)
}

/// The `SplitView`: nav, band, main column, inspector. The panes are the
/// user's: nothing here opens, closes or resizes them.
pub fn shell(app: &App, cx: &mut Cx<App>, kit: &'static Kit, overlays: &mut Vec<El>) -> El {
    let nav_state = app.nav_pane;
    let inspector_state = app.inspector;
    // The kit's shell ground and toolbar band are its deep background. The
    // contract's chrome bands, the title band and the nav beside it, are the
    // panel colour; the main pane's paper is `main`'s own column.
    let panel = palette::tones(kit.dark).panel;
    SplitView::new(main(app, kit, overlays))
        .sidebar(
            &nav_state,
            |s: &mut App| &mut s.nav_pane,
            nav::sidebar_with_fold(app, app.nav_fold, kit),
        )
        .inspector(
            &inspector_state,
            |s: &mut App| &mut s.inspector,
            inspector::inspector(app, kit, overlays),
        )
        .toolbar(band(app, kit, crate::commands::palette(app, kit, overlays)))
        .background(Some(panel))
        .sidebar_toggle(SidebarToggle::new().in_header())
        .flat_main(true)
        .frame_inset(0.0)
        .pane_motion(
            PaneMotion::new()
                .scale_with_width(300.0, 0.12, 0.22)
                .fade_tail(0.12),
        )
        .sidebar_peek(SidebarPeek::new())
        .reduced_motion(cx.is_reduced_motion())
        .build(kit)
}

/// The main column, top to bottom: the banner slot, the 36pt slot, then the
/// table over the console. The console starts collapsed: closed, the split
/// holds the table alone.
///
/// With no config in the library the plate stands where the slot and the
/// table would: no filter row, no header, no Start. The console keeps its
/// place under it.
///
/// The plate appears only once the worker has said the library is empty.
/// Before the first reply the app does not know whether this is a first run
/// or a library still loading, and a plate that mounted for one frame would
/// be a flash, and an exit animation the table would pay for in commits.
pub fn main(app: &App, kit: &'static Kit, overlays: &mut Vec<El>) -> El {
    // The hairline on the main pane's left edge stands only while the nav
    // pane is open, matching the 1pt padding the split leaves for it.
    let hairline = |pane: &PaneState| if pane.is_open() { 1.0 } else { 0.0 };
    // Settings stands where the table stands while the nav's `Settings` is
    // selected: a page, not a dialog, and reachable on an empty library too.
    if app.nav == NavSelection::Destination(nav::Destination::Settings) {
        return col()
            .key("main")
            .w_full()
            .h_full()
            .min_h(0.0)
            .border_sides(
                [hairline(&app.nav_pane), 0.0, 0.0, 0.0],
                palette::tones(kit.dark).hairline,
            )
            .child(crate::settings::page(app, kit, overlays));
    }
    if app.rows.is_empty() && app.now.is_some() && !app.load_failed {
        return col()
            .key("main")
            .w_full()
            .h_full()
            .clip_soft(0.0)
            .border_sides(
                [hairline(&app.nav_pane), 0.0, 0.0, 0.0],
                palette::tones(kit.dark).hairline,
            )
            .child(banner(app, kit))
            .child(
                el().key("first-run-slot")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .child(crate::first_run::plate(app, kit, !app.ever_had_configs)),
            );
    }
    let slot = if app.table.selected_len() >= 2 {
        row()
            .key("controls")
            .w_full()
            .h(SLOT)
            .px(20.0)
            .center_y()
            .child(batch::bar(app, kit, overlays))
    } else {
        filters::filter_row(app, kit, overlays)
    };
    // No match is its own surface, not an empty library: the rows exist, the
    // query keeps none. The split keeps its rect and the console its height.
    let table_el = if app.no_match() {
        filters::no_match(kit)
    } else {
        crate::table(app, kit, overlays)
    };
    // One split, mounted whether or not the console stands: swapping a bare
    // column for a split under the same key would unmount the table beside
    // its own mount, and for the exit's frames every row would be drawn
    // twice. Closed, the console's pane is empty and takes no height.
    let (ratio, console_min, console_el) = if app.console_open {
        // The split's own last report of its height: known from the frame
        // it is laid out, which is every frame after the first, and so the
        // saved height is honoured from the moment the console opens. Before
        // the first report there is nothing to divide against, and the kit
        // clamps nothing on that frame either, so the split starts even
        // rather than handing the console the table's whole height.
        let ratio = app
            .console_span
            .filter(|span| *span > CONSOLE_MIN)
            .map_or(0.5, |span| console_ratio(span, app.console_height));
        (ratio, CONSOLE_MIN, app.console(kit, overlays))
    } else {
        (1.0, 0.0, el().key("console").a11y_hidden())
    };
    let split = SplitPane::vertical(ratio, table_el, console_el)
        .key(SPLIT)
        .min_sizes(table_floor(app.density, kit), console_min)
        .label(t!("shell.resize-split"))
        // A drag follows the pointer: the height lands, it does not spring.
        .on_change_tx(|app: &mut App, ratio, tx| {
            app.console_resized(ratio);
            tx.instant();
        })
        .build(kit)
        .on_layout_tx(|app: &mut App, rect, tx| {
            app.console_laid_out(rect[3]);
            tx.live_only();
        });
    // The kit draws a 1pt hairline inside the main pane on each edge that
    // meets an open pane, under the content; a selected row's rim painted
    // over it and read as the selection bleeding into the pane. The column
    // stops at the hairline instead.
    col()
        .key("main")
        .w_full()
        .h_full()
        .clip_soft(0.0)
        .border_sides(
            [hairline(&app.nav_pane), 0.0, 0.0, 0.0],
            palette::tones(kit.dark).hairline,
        )
        .on_key_preview(selection::on_table_key_preview)
        .pl(hairline(&app.nav_pane))
        .pr(hairline(&app.inspector))
        .child(banner(app, kit))
        .child(slot)
        // The split's root is `h_full`: it needs a slot with a bounded
        // height to resolve against, or the column overflows its window and
        // the slot's text lands under the banner.
        .child(
            el().key("split-slot")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(split),
        )
}

/// The banner slot. A standing banner is above the slot, never over it, so
/// the table shrinks by exactly its height and nothing is covered; with
/// none standing the slot is 0pt.
pub fn banner(app: &App, kit: &'static Kit) -> El {
    // One element whether or not a banner stands, so one arriving is a
    // height change on it and never an unmount beside a mount: an exiting
    // element keeps its layout space, and for those frames the slot under
    // it would overlap the banner. The reply that raises it commits with
    // `tx.instant()`, as the contract says a banner lands at once.
    let Some(words) = &app.banner else {
        return el().key("banner").w_full().h(0.0).a11y_hidden();
    };
    let tones = palette::tones(kit.dark);
    row()
        .key("banner")
        .role("status")
        .label(words.clone())
        .w_full()
        .h(BANNER)
        .px(12.0)
        .gap(8.0)
        .center_y()
        // The kit's danger ground and mark: the banner is a warning, not debug text.
        .fill(kit.c.danger.bg)
        .child(
            icon(kit.glyph.circle_x, 14.0)
                .key("banner-icon")
                .color(kit.c.danger.icon)
                .a11y_hidden(),
        )
        .child(
            text(words.clone())
                .font(kit.ty.ui)
                .color(tones.failed_text_on_tint)
                .truncate()
                .shrink()
                .help(words.clone()),
        )
}
