//! The shell: the kit's `SplitView` with the main column in it, over the
//! engine bar. The window is a column, so the bar's rect is
//! `[0, H-40, W, 40]` on every frame and the shell takes everything above.

use rune::{col, el, row, text, Cx, El};
use rune_kit::shell::{
    PaneMotion, SidebarPeek, SidebarToggle, SplitView, TabItem, TabOrientation, Toolbar,
};
use rune_kit::{Button, ButtonVariant, Card, Kit, SplitPane, TabStrip, TableStyle};

use crate::batch;
use crate::{engine_bar, nav, palette, selection, App, Notice};

/// The slot that holds the status line and Start/Stop, or the batch bar.
pub const SLOT: f32 = 36.0;

/// A standing banner's height, between the band and the slot.
pub const BANNER: f32 = 36.0;

/// The narrowest the console gets and the widest it grows.
pub const CONSOLE_MIN: f32 = 160.0;
pub const CONSOLE_MAX: f32 = 480.0;

/// The split's key, so the view can read its laid-out height back.
const SPLIT: &str = "console-split";

/// The table's floor: the header plus five rows at the kit's pitch. Below
/// it the console takes no more height from the table.
pub fn table_floor() -> f32 {
    let style = TableStyle::from_kit(crate::kit(true));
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
/// dialogs paint above.
pub fn window(app: &App, cx: &mut Cx<App>, kit: &'static Kit, overlays: &mut Vec<El>) -> El {
    let shell = shell(app, cx, kit, overlays);
    col()
        .key("window")
        .w_full()
        .h_full()
        .child(shell.grow(1.0).min_h(0.0))
        .child(engine_bar::bar(app, kit).h(engine_bar::HEIGHT))
}

/// The band: the title, the library total, and the Columns sheet's entry
/// point. The contract's `N of M` is the filtered count and belongs to the
/// filter row; until that lands the band carries the total. Search, Import,
/// Add and the palette anchor arrive with their tasks.
fn band(app: &App, kit: &'static Kit) -> Toolbar {
    let total = app.rows.len();
    Toolbar::new()
        .title("ManyProxy")
        .leading(
            text(if total == 1 {
                "1 config".to_owned()
            } else {
                format!("{total} configs")
            })
            .key("shown-count")
            .font(kit.ty.ui)
            .color(kit.c.text_muted),
        )
        .trailing(
            Button::new("Columns")
                .variant(ButtonVariant::Ghost)
                .expanded(app.sheet)
                .on_press(|app: &mut App| {
                    app.commit_dragged_widths();
                    app.sheet = true;
                })
                .build(kit)
                .key("columns-action"),
        )
}

/// The `SplitView`: nav, band, main column, inspector. The panes are the
/// user's: nothing here opens, closes or resizes them.
pub fn shell(app: &App, cx: &mut Cx<App>, kit: &'static Kit, overlays: &mut Vec<El>) -> El {
    let nav_state = app.nav_pane;
    let inspector_state = app.inspector;
    SplitView::new(main(app, kit, overlays))
        .sidebar(
            &nav_state,
            |s: &mut App| &mut s.nav_pane,
            nav::sidebar(app, kit),
        )
        .inspector(
            &inspector_state,
            |s: &mut App| &mut s.inspector,
            inspector(kit),
        )
        .toolbar(band(app, kit))
        .sidebar_toggle(SidebarToggle::new().in_header())
        .flat_main(true)
        .frame_inset(0.0)
        .pane_motion(
            PaneMotion::new()
                .scale_with_width(300.0, 0.15, 0.3)
                .fade_tail(0.15),
        )
        .sidebar_peek(SidebarPeek::new())
        .reduced_motion(cx.is_reduced_motion())
        .build(kit)
}

/// The main column, top to bottom: the banner slot, the 36pt slot, then the
/// table over the console. The console starts collapsed: closed, the split
/// holds the table alone.
pub fn main(app: &App, kit: &'static Kit, overlays: &mut Vec<El>) -> El {
    let slot = if app.table.selected_len() >= 2 {
        row()
            .key("controls")
            .w_full()
            .h(SLOT)
            .center_y()
            .child(batch::bar(app, kit, overlays))
    } else {
        controls(app, kit)
    };
    let table_el = crate::table(app, kit, overlays);
    // One split, mounted whether or not the console stands: swapping a bare
    // column for a split under the same key would unmount the table beside
    // its own mount, and for the exit's frames every row would be drawn
    // twice. Closed, the console's pane is empty and takes no height.
    let (ratio, console_min, console_el) = if app.console_open {
        // The split's own last report of its height: known from the frame
        // it is laid out, which is every frame after the first, and so the
        // saved height is honoured from the moment the console opens.
        let ratio = app
            .console_span
            .filter(|span| *span > CONSOLE_MIN)
            .map_or(0.0, |span| console_ratio(span, app.console_height));
        (ratio, CONSOLE_MIN, console(kit))
    } else {
        (1.0, 0.0, el().key("console").a11y_hidden())
    };
    let split = SplitPane::vertical(ratio, table_el, console_el)
        .key(SPLIT)
        .min_sizes(table_floor(), console_min)
        .label("Resize table and console")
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
    col()
        .key("main")
        .w_full()
        .h_full()
        .on_key_preview(selection::on_table_key_preview)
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

/// The status line and the single Start/Stop for one selected row or none.
fn controls(app: &App, kit: &'static Kit) -> El {
    let selected = app.single_selected();
    let (status, status_color) = match &app.notice {
        Some(Notice::Info(text)) => (text.clone(), kit.c.text_muted),
        Some(Notice::Error(text)) => (text.clone(), kit.c.danger.fg),
        None => (crate::selection_text(app), kit.c.text_muted),
    };
    let action = if selected.is_some_and(|row| app.running.contains(&row.id)) {
        "Stop"
    } else {
        "Start"
    };
    row()
        .key("controls")
        .w_full()
        .h(SLOT)
        .gap(12.0)
        .px(20.0)
        .center_y()
        .child(
            text(status.clone())
                .key("status-line")
                .role("status")
                .label(status)
                .font(kit.ty.ui)
                .color(status_color)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(
            rune_kit::Button::new(action)
                .variant(rune_kit::ButtonVariant::Submit)
                .on_press(|app: &mut App| app.primary())
                .build(kit)
                .key("start-stop"),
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
    row()
        .key("banner")
        .role("status")
        .label(words.clone())
        .w_full()
        .h(BANNER)
        .px(20.0)
        .center_y()
        .child(
            text(words.clone())
                .font(kit.ty.ui)
                .color(palette::tones(kit.dark).failed_text[0])
                .truncate()
                .shrink(),
        )
}

/// The inspector's content in this task: the resting card from §Empty.
fn inspector(kit: &'static Kit) -> El {
    col().key("inspector").padding(12.0).child(
        Card::new()
            .title("No config selected", Some(kit.glyph.dash))
            .description("Select a config to see its endpoint, health and log.")
            .build(kit)
            .key("inspector-resting"),
    )
}

/// The console's content in this task: an empty column with a tab strip.
/// The console task fills it.
/// The console's content in this task: a tab strip over an empty body. The
/// console task fills it.
fn console(kit: &'static Kit) -> El {
    col()
        .key("console")
        .w_full()
        .h_full()
        // The strip sits at the top of the dock, at its own 28pt: given the
        // dock's whole height it centres its row in it. A console dock has
        // no tab to close, so its tabs carry no close button. Missing kit
        // feature: a tab with no leading slot. With neither avatar nor icon
        // the kit draws a bordered 16pt box, so each tab takes an empty
        // avatar in its place.
        .child(
            TabStrip::new("console-tabs", TabOrientation::Horizontal)
                .tabs([
                    TabItem::<App>::new("logs", "Logs")
                        .avatar(el())
                        .closable(false),
                    TabItem::<App>::new("connections", "Connections")
                        .avatar(el())
                        .closable(false),
                    TabItem::<App>::new("traffic", "Traffic")
                        .avatar(el())
                        .closable(false),
                ])
                .active(Some("logs"))
                .build(kit)
                .grow(0.0)
                .h(28.0),
        )
        // The body the console task fills; it takes the rest of the dock.
        .child(col().key("console-body").w_full().grow(1.0).min_h(0.0))
}
