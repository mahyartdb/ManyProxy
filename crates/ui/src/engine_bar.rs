//! The engine bar: the window's last 40pt, outside the shell. It carries the
//! one number the whole app is about, how many are serving, and never
//! moves: its rect is `[0, H-40, W, 40]` on every frame.

use manyproxy_core::RowPhase;
use rune::{el, row, text, El};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Kit, RollingText};

use crate::batch::BatchVerb;
use crate::{palette, App};

/// The bar's height. The shell's is the viewport minus this.
pub const HEIGHT: f32 = 40.0;

/// The failing rows the bar names. A row's phase is `RowPhase::of(running,
/// false, false)` until the engine-status task arrives, so no row is Failed
/// yet and the count reads zero.
fn failing(app: &App) -> usize {
    app.rows
        .iter()
        .filter(|row| RowPhase::of(app.running.contains(&row.id), false, false) == RowPhase::Failed)
        .count()
}

/// `Start all N` / `Stop all N`: a verb with rows to act on, or nothing. A
/// verb with no row is omitted, never shown disabled: the kit drops a
/// disabled button's handler, and a verb that could do nothing misleads.
fn verb(
    word: &'static str,
    verb: BatchVerb,
    count: usize,
    kit: &'static Kit,
    key: &'static str,
) -> Option<El> {
    (count > 0).then(|| {
        Button::new(format!("{word} all {count}"))
            .variant(ButtonVariant::Ghost)
            .on_press(move |app: &mut App| app.all(verb))
            .build(kit)
            .key(key)
    })
}

/// The bar, ready state: the serving count, the failing count when there is
/// one, throughput, a spacer, the two all-verbs, the console toggle and
/// help. Detecting a missing engine is the console task's; this is the bar
/// with the engine present.
pub fn bar(app: &App, kit: &'static Kit) -> El {
    // Counted over the rows in the current scope, never the filter: the nav
    // owns the scope, and the bar's all-verbs count what they will act on.
    let in_scope = |id: &String| app.row(id).is_some_and(|row| app.scope.contains(row));
    let total = app.sorted.iter().filter(|id| in_scope(id)).count();
    let serving = app
        .sorted
        .iter()
        .filter(|id| in_scope(id) && app.running.contains(*id))
        .count();
    let failing = failing(app);
    let stopped = total - serving;
    let count = RollingText::new("serving-count", serving.to_string())
        .font(kit.ty.ui)
        .color(kit.c.text_base)
        .build(kit);
    let question = IconButton::new(kit.glyph.dash)
        .variant(IconButtonVariant::GhostMuted)
        .label("Keyboard shortcuts")
        .build(kit)
        .key("engine-help");
    let mut bar = row()
        .key("engine-bar")
        .role("toolbar")
        .label("Engine")
        .w_full()
        .h(HEIGHT)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .fill(palette::tones(kit.dark).panel)
        .child(
            row()
                .key("serving")
                .role("status")
                .label(format!("{serving} serving"))
                .gap(4.0)
                .center_y()
                .child(
                    el().key("dot")
                        .size(6.0, 6.0)
                        .radius(3.0)
                        .fill(palette::serving_fill(kit))
                        .a11y_hidden(),
                )
                .child(count)
                .child(
                    text("serving")
                        .font(kit.ty.ui)
                        .color(kit.c.text_muted)
                        .a11y_hidden(),
                ),
        )
        .child(throughput(kit))
        .child(el().key("bar-spacer").grow(1.0).a11y_hidden())
        .children(verb("Start", BatchVerb::Start, stopped, kit, "start-all"))
        .children(verb("Stop", BatchVerb::Stop, serving, kit, "stop-all"))
        .child(
            Button::new("Console")
                .variant(ButtonVariant::Ghost)
                .expanded(app.console_open)
                .on_press_tx(|app: &mut App, tx| app.toggle_console(tx))
                .build(kit)
                .key("console-toggle"),
        )
        .child(question);
    // Omitted at zero, and after the count so nothing beside it moves.
    if failing > 0 {
        bar = bar.child(
            text(format!("{failing} failing"))
                .key("failing")
                .role("status")
                .font(kit.ty.ui)
                .color(palette::tones(kit.dark).failed_text[0]),
        );
    }
    bar
}

/// Throughput in the kit's mono face: empty in this task, always mounted so
/// nothing beside the count moves when it arrives.
fn throughput(kit: &'static Kit) -> El {
    text("")
        .key("throughput")
        .font(kit.ty.mono.features("'tnum' 1"))
        .color(kit.c.text_muted)
}

impl App {
    /// `Start all N` / `Stop all N` over the rows in view, through the batch
    /// path: a Start leaves serving rows out, a Stop stops the serving ones,
    /// and a LAN bind among them asks first.
    pub fn all(&mut self, verb: BatchVerb) {
        let serving = |id: &String| self.running.contains(id);
        let ids: Vec<String> = self
            .sorted
            .clone()
            .into_iter()
            .filter(|id| {
                self.row(id).is_some_and(|row| self.scope.contains(row))
                    && serving(id) == (verb == BatchVerb::Stop)
            })
            .collect();
        self.batch_over(verb, ids);
    }
}
