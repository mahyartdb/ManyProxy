//! The engine bar: the window's last 40pt, outside the shell. It carries the
//! one number the whole app is about, how many are serving, and never
//! moves: its rect is `[0, H-40, W, 40]` on every frame.
//!
//! Left to right: the engine's name while it is not ready, `● N serving`,
//! `N failing`, throughput, a spacer, `Start all N`, `Stop all N`, `Console`,
//! `Test ▾` and `?`. While the engine binary is missing the bar is the
//! standing banner instead: what is wrong, the folder it looked in, and the
//! two buttons.

use rune::{el, row, text, El, Tx};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, Kit, Menu, MenuItem, RollingText, Spinner,
};

use crate::batch::BatchVerb;
use crate::{console, palette, t, tf, verbs, App, Confirm};

/// The bar's height. The shell's is the viewport minus this.
pub const HEIGHT: f32 = 40.0;

/// Where a user gets `mihomo.exe`: the project's own user guide names this
/// page. ManyProxy opens it in the browser and never downloads anything.
const MIHOMO_URL: &str = "https://github.com/MetaCubeX/mihomo/releases";

/// The engine's state as the bar reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Engine {
    /// The worker has not answered yet.
    Loading,
    /// The binary resolved; the count speaks and the name is gone.
    Ready,
    /// `mihomo.exe` is not beside the app: `searched` is the folder it looked in.
    Missing { binary: String, searched: String },
}

/// The one number: how many rows in the current scope the engine serves.
/// The tray tooltip carries the same string.
pub fn serving_string(app: &App) -> String {
    let serving = app.rows.iter().filter(|row| app.serving(row)).count();
    tf!("engine.serving", count = serving)
}

/// `Start all N` / `Stop all N`: a verb with rows to act on, or nothing. A
/// verb with no row is omitted, never shown disabled: the kit drops a
/// disabled button's handler, and a verb that could do nothing misleads.
fn verb(verb: BatchVerb, count: usize, kit: &'static Kit, key: &'static str) -> Option<El> {
    (count > 0).then(|| {
        Button::new(tf!(
            "engine.all",
            verb = crate::batch::BatchVerb::word(verb),
            count = count
        ))
        .variant(ButtonVariant::Ghost)
        .on_press(move |app: &mut App| app.all(verb))
        .build(kit)
        .key(key)
    })
}

/// The missing-engine banner in the bar's rect: the first sentence is what
/// did not happen, the second the cause, then the two buttons.
fn missing(binary: &str, searched: &str, kit: &'static Kit) -> El {
    let words = tf!("engine.missing", binary = binary, searched = searched);
    let open = searched.to_owned();
    row()
        .key("engine-bar")
        .role("toolbar")
        .label(t!("engine.label"))
        .w_full()
        .h(HEIGHT)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .fill(palette::tones(kit.dark).panel)
        .border_sides([1.0, 0.0, 0.0, 0.0], palette::tones(kit.dark).hairline)
        .child(
            // The caption face, so both sentences stand whole on the bar's one
            // line at the window's minimum width; a cut sentence does not say
            // why. The whole text stays in the label and the tooltip.
            text(words.clone())
                .key("engine-missing")
                .role("status")
                .label(words.clone())
                .font(kit.ty.small)
                .color(palette::tones(kit.dark).failed_text[0])
                .truncate()
                .shrink()
                .min_w(0.0)
                .help(words),
        )
        .child(el().key("bar-spacer").grow(1.0).a11y_hidden())
        .child(
            Button::new(t!("engine.open-folder"))
                .variant(ButtonVariant::Ghost)
                .control_size(rune_kit::ControlSize::Small)
                .help(t!("engine.open-folder.help"))
                .on_press(move |_app: &mut App, tx: &mut Tx| {
                    let _ = tx.open_path(std::path::Path::new(&open));
                })
                .build(kit)
                .key("engine-open-folder"),
        )
        .child(
            Button::new(t!("engine.how-to"))
                .variant(ButtonVariant::Contrast)
                .control_size(rune_kit::ControlSize::Small)
                .help(t!("engine.how-to.help"))
                .on_press(|_app: &mut App, tx: &mut Tx| {
                    let _ = tx.open_url(MIHOMO_URL);
                })
                .build(kit)
                .key("engine-how-to"),
        )
}

/// The bar. Loading shows the engine's name and a spinner; missing, the
/// banner; ready, the count and the verbs.
pub fn bar(app: &App, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    match &app.engine {
        Engine::Loading => {
            let mut loading = row()
                .key("engine-bar")
                .role("toolbar")
                .label(t!("engine.label"))
                .w_full()
                .h(HEIGHT)
                .px(12.0)
                .gap(8.0)
                .center_y()
                .fill(palette::tones(kit.dark).panel)
                .border_sides([1.0, 0.0, 0.0, 0.0], palette::tones(kit.dark).hairline)
                .child(
                    // The binary's name, not copy: core spells it.
                    text(manyproxy_core::ENGINE_BINARY_BASE)
                        .key("engine-name")
                        .font(kit.ty.ui)
                        .color(kit.c.text_muted),
                )
                .child(
                    Spinner::new()
                        .size(14.0)
                        .color(kit.c.icon_muted)
                        .build(kit)
                        .key("engine-spinner"),
                )
                .child(el().key("bar-spacer").grow(1.0).a11y_hidden());
            // The verbs stand from the first frame, so the bar's right edge
            // does not jump when the engine answers.
            loading = loading.child(console_toggle(app, kit)).child(help(kit));
            return loading;
        }
        Engine::Missing { binary, searched } => return missing(binary, searched, kit),
        Engine::Ready => {}
    }

    // Counted over the rows in the current scope, never the filter: the nav
    // owns the scope, and the bar's all-verbs count what they will act on.
    let in_scope = |id: &String| app.row(id).is_some_and(|row| app.scope.contains(row));
    let total = app.sorted.iter().filter(|id| in_scope(id)).count();
    let serving = app
        .sorted
        .iter()
        .filter(|id| in_scope(id) && app.running.contains(*id))
        .count();
    let failing = app.failing_count();
    let stopped = total - serving - failing;
    // The count's box holds two digits whatever it shows, so the chip beside
    // it does not move when the count grows from 9 to 10.
    let two_digits = rune::text::advance("10", kit.ty.mono.features("'tnum' 1"));
    let count = el()
        .key("serving-count-box")
        .w(two_digits)
        .h_full()
        .justify_end()
        .child(
            RollingText::new("serving-count", serving.to_string())
                .value(serving as f64)
                .font(kit.ty.mono.features("'tnum' 1"))
                .color(kit.c.text_base)
                .build(kit),
        );
    let question = help(kit);
    // `N failing` sits in the count's own group, right of it, and is omitted
    // at zero: a press filters to Status=Failed. The label is built by hand so
    // it wears the signal-stop text tone, never the kit button's ink.
    let failing_button = (failing > 0).then(|| {
        let words = tf!("engine.failing", count = failing);
        let tone = palette::tones(kit.dark).failed_text[0];
        Button::new(words.clone())
            .variant(ButtonVariant::Ghost)
            .label_with(move |font, _| text(words.clone()).font(font).color(tone))
            .help(t!("engine.failing.help"))
            .on_press(|app: &mut App| app.filter_failed())
            .build(kit)
            .key("failing")
    });
    row()
        .key("engine-bar")
        .role("toolbar")
        .label(t!("engine.label"))
        .w_full()
        .h(HEIGHT)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .fill(palette::tones(kit.dark).panel)
        .border_sides([1.0, 0.0, 0.0, 0.0], palette::tones(kit.dark).hairline)
        .child(
            row()
                .key("serving")
                .role("status")
                .label(serving_string(app))
                .gap(4.0)
                .center_y()
                // The dot in the mark's serving shape: the square a row wears.
                .child(
                    el().key("dot")
                        .size(6.0, 6.0)
                        .radius(2.0)
                        .fill(if serving > 0 {
                            palette::serving_fill(kit)
                        } else {
                            kit.c.icon_muted
                        })
                        .a11y_hidden(),
                )
                .child(count)
                .child(
                    text(t!("engine.serving.word"))
                        .font(kit.ty.ui)
                        .color(kit.c.text_muted)
                        .a11y_hidden(),
                ),
        )
        .children(failing_button)
        .child(
            text(console::throughput_text(app))
                .key("throughput")
                .role("status")
                .font(kit.ty.mono.features("'tnum' 1"))
                .color(kit.c.text_muted)
                .shrink(),
        )
        // A spacer follows the count, so nothing beside it moves when it grows.
        .child(el().key("bar-spacer").grow(1.0).a11y_hidden())
        .children(verb(BatchVerb::Start, stopped, kit, "start-all"))
        .children(verb(BatchVerb::Stop, serving, kit, "stop-all"))
        .child(console_toggle(app, kit))
        .child(test_menu(app, kit, layer))
        .child(question)
}

/// `Console` with `expanded(open)`.
fn console_toggle(app: &App, kit: &'static Kit) -> El {
    Button::new(t!("engine.console"))
        .variant(ButtonVariant::Ghost)
        .expanded(app.console_open)
        .help(t!("engine.console.help"))
        // The key is the kit's to draw and to announce, from the verb table.
        .shortcut(console_chord())
        .on_press(|app: &mut App, tx: &mut Tx| app.toggle_console(tx))
        .build(kit)
        .key("console-toggle")
}

fn console_chord() -> &'static str {
    verbs::VERBS
        .iter()
        .find(|verb| verb.id == "console")
        .map_or("", |verb| verb.chord)
}

/// `?`: the shortcuts list. Missing kit feature: `Glyphs` has no question
/// mark, so the icon is drawn here, as the mark's stop square is.
const QUESTION: rune::Icon = rune::Icon {
    name: "manyproxy-question",
    view: 16.0,
    body: r#"<path d="M6.2 6.1a1.9 1.9 0 1 1 2.6 1.8c-.6.3-.8.7-.8 1.4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><circle cx="8" cy="11.6" r="0.9" fill="currentColor"/>"#,
};

/// `?`: the shortcuts list, which is Settings' Shortcuts section.
fn help(kit: &'static Kit) -> El {
    IconButton::new(&QUESTION)
        .variant(IconButtonVariant::GhostMuted)
        .label(t!("engine.help"))
        .help(t!("engine.help"))
        .on_press(|app: &mut App, tx: &mut Tx| {
            app.open_settings_section(crate::settings::Section::Shortcuts, tx);
        })
        .build(kit)
        .key("engine-help")
}

/// `Test ▾`: Test all, Stop testing, Clear results. Each opens the existing
/// confirmations where one stands.
fn test_menu(app: &App, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    Menu::new("engine-test")
        .trigger(
            Button::new(t!("batch.verb.test"))
                .variant(ButtonVariant::Ghost)
                .expanded(app.test_menu)
                .help(t!("engine.test.help"))
                .on_press(|app: &mut App| app.test_menu = !app.test_menu)
                .build(kit)
                .key("test"),
        )
        .label(t!("engine.test.label"))
        .open(app.test_menu)
        .on_close(|app: &mut App| app.test_menu = false)
        .item(
            MenuItem::new(t!("engine.test.all"))
                .key("engine-test-all")
                .on_select(|app: &mut App| {
                    app.test_menu = false;
                    app.test_all();
                }),
        )
        .item(
            MenuItem::new(t!("engine.test.stop"))
                .key("engine-stop-testing")
                .on_select(|app: &mut App| {
                    app.test_menu = false;
                    app.stop_testing();
                }),
        )
        .item(
            MenuItem::new(t!("engine.test.clear"))
                .key("engine-clear-results")
                .on_select(|app: &mut App| {
                    app.test_menu = false;
                    app.confirm = Some(Confirm::ClearHealth);
                }),
        )
        .build(kit, layer)
}

impl App {
    /// Whether `row` is serving as the bar counts it: in the scope, and
    /// running per the engine.
    pub fn serving(&self, row: &manyproxy_core::ProxyConfig) -> bool {
        self.scope.contains(row) && self.running.contains(&row.id)
    }

    /// The rows the bar names as failing: the scope's rows whose phase is
    /// Failed, from the facts the worker's replies carry.
    pub fn failing_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| self.scope.contains(row))
            .filter(|row| self.phase(&row.id) == manyproxy_core::RowPhase::Failed)
            .count()
    }

    /// A press on `N failing`: the Status facet narrows to Failed alone, so
    /// the table shows exactly the rows the number counted. The rest of the
    /// query stays; a second press through the facet's own menu lifts it.
    pub fn filter_failed(&mut self) {
        self.query.statuses = [manyproxy_core::StatusFacet::Dead].into_iter().collect();
        self.sync();
    }

    /// `Start all N` / `Stop all N` over the rows in the scope, through the
    /// batch path: a Start leaves serving rows out, a Stop stops the serving
    /// ones, and a LAN bind among them asks first.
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
        // Stop all keeps the old confirmation, whatever the count: it names
        // every row it stops, and Cancel stops none.
        if verb == BatchVerb::Stop && !ids.is_empty() {
            let names: Vec<String> = ids
                .iter()
                .filter_map(|id| self.row(id))
                .map(|row| row.name.clone())
                .collect();
            self.confirm = Some(Confirm::StopAll { ids, names });
            return;
        }
        self.batch_over(verb, ids);
    }
}
