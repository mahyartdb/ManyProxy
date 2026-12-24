//! The first-run plate and its sibling: the lesson a new user reads once, and
//! the same plate without it once the last config is gone.
//!
//! Belongs: the centred plate, its paste field, the two ways in beside it,
//! the engine line under it, and the line that reports what a paste became.
//! Not here: the import itself (`crate::forms::import` decides, the worker
//! writes), the subscription manager (`crate::forms::sub`), or the table the
//! plate gives way to (`crate::shell`).
//!
//! Three empties, three surfaces. This is two of them: first run, when the
//! library has never had a config, and emptied, when the user deleted their
//! last one. The fix differs, so the lesson shows only on the first.

use rune::{col, row, text, Color, El, TextEdit, Tx};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextArea};

use crate::palette;
use crate::{t, tf, App, Engine};

/// The plate's width, at most: the contract's 460pt.
pub const PLATE_WIDTH: f32 = 460.0;

/// The lesson's title.
pub fn title() -> &'static str {
    t!("first-run.title")
}

/// The one place the product states the product.
pub fn promise() -> &'static str {
    t!("first-run.promise")
}

/// What a share link is, for the user who has one and no name for it.
pub fn hint() -> &'static str {
    t!("first-run.hint")
}

/// The emptied plate's one line: no lesson, the next step.
pub fn emptied() -> &'static str {
    t!("first-run.emptied")
}

/// The engine line under the plate, and whether it is good news. Ready is
/// signal-go; a missing engine is signal-stop and names the file.
pub fn engine_line(engine: &Engine) -> (String, bool) {
    match engine {
        Engine::Ready => (t!("first-run.engine.ready").to_owned(), true),
        Engine::Loading => (t!("first-run.engine.loading").to_owned(), true),
        Engine::Missing { binary, .. } => (tf!("first-run.engine.missing", binary = binary), false),
    }
}

/// The paste field and what the last paste became: the plate's own state.
#[derive(Default)]
pub struct Plate {
    /// The paste field's text, kept so the caret survives a repaint.
    pub edit: TextEdit,
    /// What the last paste did, as the plate says it. `None` before a paste.
    pub report: Option<Report>,
}

/// What one paste became, from the worker's reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The rows the store wrote.
    pub imported: usize,
    /// The links that named a config the library already had.
    pub duplicates: usize,
    /// What did not import: the first reason, at the user's level.
    pub refused: Option<String>,
}

impl Report {
    /// The one line the plate says while it is still up. The plate stands
    /// only while the library is empty, so this is the line for a paste that
    /// landed nothing: a refusal said as its own sentence, or duplicates said
    /// as such. (`3 configs imported · Start them now?` is said by the toast
    /// and answered by the table's engine bar, which shows `Start all 3`.)
    ///
    /// The flag says whether the line is good news: a refusal is said in the
    /// stop tone, anything else in the plain one.
    pub fn line(&self) -> (String, bool) {
        if let Some(refused) = &self.refused {
            return (refused.clone(), false);
        }
        let mut words = crate::forms::import::imported_words(self.imported);
        if self.duplicates > 0 {
            words.push_str(&tf!(
                "first-run.report.duplicates",
                counted = crate::forms::import::counted(self.duplicates, "was", "were")
            ));
        }
        (words, true)
    }
}

impl App {
    /// The paste field changed: the last report is about an earlier paste.
    pub fn plate_changed(&mut self) {
        self.plate.report = None;
    }

    /// The paste is read when the user says so: by the button, or by Enter.
    pub fn plate_submit(&mut self, tx: &mut Tx) {
        let text = self.plate.edit.text.clone();
        self.intake(crate::forms::import::Intake::pasted(text), tx);
    }
}

/// The plate, centred in the table's slot. `lesson` is false on the emptied
/// plate, which keeps the heading, the field and the ways in, and not the
/// promise or the hint.
pub fn plate(app: &App, kit: &'static Kit, lesson: bool) -> El {
    let dark = kit.dark;
    let (engine_words, ready) = engine_line(&app.engine);
    let engine_tone = if ready {
        palette::tones(dark).serving_text[0]
    } else {
        palette::tones(dark).failed_text[0]
    };
    let field = TextArea::new(&app.plate.edit)
        .label(t!("first-run.paste.label"))
        .placeholder("vless://\u{2026}")
        .auto_grow(2, 8)
        .max_height(160.0)
        .width(None)
        .on_edit(|app: &mut App| &mut app.plate.edit)
        .on_change(|app: &mut App, _| app.plate_changed())
        .on_submit(|app: &mut App, tx: &mut Tx| app.plate_submit(tx))
        .build(kit);
    let mut body = col().key("first-run-plate-body").w_full().gap(12.0);
    if lesson {
        body = body
            .child(
                text(title())
                    .key("first-run-title")
                    .font(kit.ty.ui_medium)
                    .color(kit.c.text_base),
            )
            .child(
                text(promise())
                    .key("first-run-promise")
                    .font(kit.ty.ui)
                    .color(kit.c.text_muted)
                    .wrap(),
            );
    } else {
        body = body.child(
            text(emptied())
                .key("first-run-title")
                .font(kit.ty.ui_medium)
                .color(kit.c.text_base),
        );
    }
    body = body
        .child(
            row()
                .key("first-run-field")
                .w_full()
                .gap(8.0)
                .items_start()
                .child(field.grow(1.0).min_w(0.0).key("first-run-paste"))
                .child(
                    Button::new(t!("first-run.paste"))
                        .on_press(|app: &mut App, tx: &mut Tx| app.plate_submit(tx))
                        .build(kit)
                        .key("first-run-import"),
                ),
        )
        .children(app.plate.report.as_ref().map(|report| {
            let (words, good) = report.line();
            text(words)
                .key("first-run-report")
                .role("status")
                .font(kit.ty.ui)
                .color(if good {
                    kit.c.text_base
                } else {
                    palette::tones(dark).failed_text[0]
                })
                .wrap()
        }))
        .child(
            row()
                .key("first-run-actions")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    // Outlined, not ghost: on an empty plate these are the two
                    // ways in beside the paste field, and a ghost button is
                    // bare words until the pointer rests on it.
                    Button::new(t!("first-run.add"))
                        .variant(ButtonVariant::Outline)
                        .on_press(|app: &mut App, tx: &mut Tx| {
                            app.open_editor_for_new(crate::forms::EditorKind::Config, tx)
                        })
                        .build(kit)
                        .key("empty-add"),
                )
                .child(
                    Button::new(t!("first-run.import"))
                        .variant(ButtonVariant::Outline)
                        .on_press(|app: &mut App, tx: &mut Tx| app.browse_for_import(tx))
                        .build(kit)
                        .key("empty-import"),
                ),
        )
        .children(lesson.then(|| {
            text(hint())
                .key("first-run-hint")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap()
        }));
    col()
        .key("first-run")
        .w_full()
        .h_full()
        .center()
        .px(20.0)
        .gap(12.0)
        .child(
            // The Settings page's card: the same fill, corner and padding,
            // so the two surfaces rhyme. The kit's `Card` draws an accent
            // rule and a border, which read as a hard bright bar here.
            col()
                .key("first-run-plate")
                .role("group")
                .padding(12.0)
                .radius(kit.radius.md)
                .fill(kit.c.layer_01)
                .border(1.0, palette::tones(dark).hairline)
                .max_w(PLATE_WIDTH)
                .w_full()
                .child(body),
        )
        .child(engine(app, kit, &engine_words, engine_tone))
}

/// The engine line under the plate. A first run that cannot serve says so
/// before the first import, and names the folder it looked in beside the one
/// action that fixes it.
fn engine(app: &App, kit: &'static Kit, words: &str, tone: Color) -> El {
    let folder = match &app.engine {
        Engine::Missing { searched, .. } => Some(searched.clone()),
        Engine::Ready | Engine::Loading => None,
    };
    let line = match &folder {
        Some(folder) => tf!("first-run.engine.searched", words = words, folder = folder),
        None => words.to_owned(),
    };
    row()
        .key("first-run-engine")
        .role("status")
        .label(line.clone())
        .max_w(PLATE_WIDTH)
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(line)
                .key("first-run-engine-line")
                .font(kit.ty.small)
                .color(tone)
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children(folder.map(|folder| {
            Button::new(t!("engine.open-folder"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .help(t!("engine.open-folder.help"))
                .on_press(move |_app: &mut App, tx: &mut Tx| {
                    let _ = tx.open_path(std::path::Path::new(&folder));
                })
                .build(kit)
                .key("first-run-open-folder")
        }))
}
