//! The modal dialogs: the LAN-bind confirm, the Columns sheet, the destructive
//! confirms and the config editor.
//!
//! All of them go through [`dialog`], the one place a `Dialog` is built into
//! the kit's overlay layer, so scrim, focus trap and Escape dismissal are wired
//! once. An exposing or destructive confirm opens on its safe answer: Cancel
//! carries `autofocus`, so the keyboard lands there and never on Start, Delete
//! or Clear.

use manyproxy_core::{lan_confirm_description, lan_confirm_text, ColumnLayout, LAN_CONFIRM_TITLE};
use rune::{col, row, text, El};
use rune_kit::{
    Button, ButtonVariant, Checkbox, ControlSize, Dialog, IconButton, IconButtonVariant, Kit,
};

use crate::{batch::BatchVerb, App, Confirm};

/// Builds `dialog` into the overlay `layer`: the one shared piece of overlay
/// plumbing, so scrim and focus trap are never wired twice.
fn dialog(dialog: Dialog, kit: &Kit, layer: &mut Vec<El>) {
    dialog.build(kit, layer);
}

/// The safe answer, with the keyboard on it: the kit's modal focuses the
/// `autofocus` control when it opens, so an exposing or destructive confirm
/// never lands on the verb that acts.
fn safe(kit: &Kit, label: &str, key: &'static str, press: impl Fn(&mut App) + 'static) -> El {
    Button::new(label)
        .on_press(press)
        .build(kit)
        .key(key)
        .autofocus()
}

/// The confirm shown before a bind reaches beyond the loopback: one row, or
/// the batch whose snapshot holds at least one such row. In both, Start goes
/// ahead with what was asked and Cancel starts nothing, so a cancelled batch
/// starts none of its loopback rows either.
fn lan_confirm(confirm: &Confirm, kit: &Kit, layer: &mut Vec<El>) {
    let description = match confirm {
        Confirm::One { config } => lan_confirm_text(&config.name, &config.bind_ip),
        Confirm::Batch { lan, .. } => lan_confirm_description(lan),
        Confirm::LanCommit { name, bind } => lan_confirm_text(name, bind),
        Confirm::Delete { .. } | Confirm::ClearHealth | Confirm::StopAll { .. } => return,
    };
    dialog(
        Dialog::new("lan-confirm", LAN_CONFIRM_TITLE)
            .open(true)
            .description(description)
            .fit()
            .on_close(|app: &mut App| app.confirm = None)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .child(safe(
                        kit,
                        "Cancel",
                        "lan-confirm-cancel",
                        |app: &mut App| app.confirm = None,
                    ))
                    .child(
                        Button::new("Start")
                            .variant(ButtonVariant::Contrast)
                            .on_press(|app: &mut App| match app.confirm.take() {
                                Some(Confirm::One { config }) => app.start(config),
                                Some(Confirm::Batch { ids, .. }) => {
                                    app.send_batch(BatchVerb::Start, ids)
                                }
                                // The editor's commit asked: the answer sends
                                // the draft, and the dialog still waits for the
                                // store's reply.
                                Some(Confirm::LanCommit { .. }) => app.send_commit(),
                                Some(Confirm::Delete { .. })
                                | Some(Confirm::ClearHealth)
                                | Some(Confirm::StopAll { .. })
                                | None => {}
                            })
                            .build(kit)
                            .key("lan-confirm-start"),
                    ),
            ),
        kit,
        layer,
    );
}

/// The bulk delete confirm: the count and every row's name, with Cancel on
/// the safe answer. Deleting a running row stops it first.
fn delete_confirm(ids: &[String], names: &[String], kit: &Kit, layer: &mut Vec<El>) {
    let description = format!(
        "Delete {} config{}? {} This cannot be undone.",
        names.len(),
        if names.len() == 1 { "" } else { "s" },
        names
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let ids = ids.to_vec();
    dialog(
        Dialog::new("delete-confirm", "Delete configs")
            .open(true)
            .description(description)
            .fit()
            .on_close(|app: &mut App| app.confirm = None)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .child(safe(
                        kit,
                        "Cancel",
                        "delete-confirm-cancel",
                        |app: &mut App| app.confirm = None,
                    ))
                    .child(
                        Button::new("Delete")
                            .variant(ButtonVariant::Danger)
                            .on_press(move |app: &mut App| {
                                app.confirm = None;
                                app.delete_rows(ids.clone());
                            })
                            .build(kit)
                            .key("delete-confirm-delete"),
                    ),
            ),
        kit,
        layer,
    );
}

/// The Clear test results confirm: every stored probe goes, the inspector's
/// sparkline and history with it. Cancel is the safe answer.
fn clear_health_confirm(kit: &Kit, layer: &mut Vec<El>) {
    dialog(
        Dialog::new("clear-health-confirm", "Clear test results")
            .open(true)
            .description(
                "Delete every stored probe result? The inspector's sparkline and history clear with it. This cannot be undone.",
            )
            .fit()
            .on_close(|app: &mut App| app.confirm = None)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .child(safe(
                        kit,
                        "Cancel",
                        "clear-health-cancel",
                        |app: &mut App| app.confirm = None,
                    ))
                    .child(
                        Button::new("Clear")
                            .variant(ButtonVariant::Danger)
                            .on_press(|app: &mut App| {
                                app.confirm = None;
                                app.clear_health();
                            })
                            .build(kit)
                            .key("clear-health-clear"),
                    ),
            ),
        kit,
        layer,
    );
}

/// The Columns sheet: one row per column in order, each with a visible
/// checkbox, a Fit button and Up and Down; the four reset verbs at the bottom.
/// Its only exits are the header close and Escape, so it carries no footer of
/// its own: a second Close beside the first is two ways to say one thing.
fn columns(layout: ColumnLayout, kit: &Kit, layer: &mut Vec<El>) {
    let order = *layout.order();
    let mut rows = col().key("columns-rows").w_full().gap(2.0);
    for (index, column) in order.iter().copied().enumerate() {
        let label = column.label();
        let visible = layout.is_visible(column);
        rows = rows.child(
            row()
                .key(format!("columns-row-{}", column.id()))
                .w_full()
                .gap(4.0)
                .center_y()
                .child(
                    Checkbox::new(visible)
                        .label(label)
                        .disabled(column.locked())
                        .on_toggle(move |app: &mut App| {
                            app.set_column_visible(column, !app.layout.is_visible(column))
                        })
                        .build(kit)
                        .key(format!("columns-toggle-{}", column.id()))
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    Button::new("Fit")
                        .control_size(ControlSize::Small)
                        .on_press(move |app: &mut App| app.fit_column(column))
                        .build(kit)
                        .key(format!("columns-fit-{}", column.id())),
                )
                .child(
                    IconButton::new(kit.glyph.chevron_up)
                        .variant(IconButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .label(format!("Move {label} up"))
                        .disabled(index == 0)
                        .on_press(move |app: &mut App| app.move_column(column, true))
                        .build(kit)
                        .key(format!("columns-up-{}", column.id())),
                )
                .child(
                    IconButton::new(kit.glyph.chevron_down)
                        .variant(IconButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .label(format!("Move {label} down"))
                        .disabled(index + 1 == order.len())
                        .on_press(move |app: &mut App| app.move_column(column, false))
                        .build(kit)
                        .key(format!("columns-down-{}", column.id())),
                ),
        );
    }

    let reset = |label: &'static str, key: &'static str, verb: fn(&mut ColumnLayout)| {
        Button::new(label)
            .control_size(ControlSize::Small)
            .on_press(move |app: &mut App| app.reset_columns(verb))
            .build(kit)
            .key(key)
    };
    dialog(
        Dialog::new("columns", "Columns")
            .open(true)
            .description("Choose which columns the table shows, and in what order.")
            .width(540.0)
            .fit()
            // The header close and Escape are the sheet's exits; it carries no
            // footer of its own, so one dialog never shows two ways to say
            // Close.
            .on_close(|app: &mut App| app.sheet = false)
            .child(
                col()
                    .key("columns-body")
                    .w_full()
                    .gap(16.0)
                    .pb(4.0)
                    .child(rows)
                    .child(
                        row()
                            .key("columns-resets")
                            .w_full()
                            .gap(8.0)
                            .justify_end()
                            .child(reset(
                                "Reset widths",
                                "columns-reset-widths",
                                ColumnLayout::reset_widths,
                            ))
                            .child(reset(
                                "Reset order",
                                "columns-reset-order",
                                ColumnLayout::reset_order,
                            ))
                            .child(reset(
                                "Reset visibility",
                                "columns-reset-visibility",
                                ColumnLayout::reset_visibility,
                            ))
                            .child(reset("Reset all", "columns-reset-all", ColumnLayout::reset)),
                    ),
            ),
        kit,
        layer,
    );
}

/// The Stop all confirm: the count and every serving row's name, with Cancel
/// on the safe answer. Nothing stops until the answer.
fn stop_all_confirm(ids: &[String], names: &[String], kit: &Kit, layer: &mut Vec<El>) {
    let description = manyproxy_core::stop_all_confirm_description(names);
    let ids = ids.to_vec();
    dialog(
        Dialog::new("stop-all-confirm", "Stop all endpoints")
            .open(true)
            .description(description)
            .fit()
            .on_close(|app: &mut App| app.confirm = None)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .child(safe(kit, "Cancel", "stop-all-cancel", |app: &mut App| {
                        app.confirm = None
                    }))
                    .child(
                        Button::new("Stop all")
                            .variant(ButtonVariant::Danger)
                            .on_press(move |app: &mut App| {
                                app.confirm = None;
                                app.send_batch(BatchVerb::Stop, ids.clone());
                            })
                            .build(kit)
                            .key("stop-all-stop"),
                    ),
            ),
        kit,
        layer,
    );
}

/// The config editor: one draft, whichever surface opened it. The body is the
/// form's own, scroll inside and footer pinned; the dialog gives it the scrim,
/// the trap and Escape.
fn config_editor(app: &App, kit: &'static Kit, layer: &mut Vec<El>) {
    let title = match app.form.baseline {
        Some(_) => "Edit config",
        None => "Add config",
    };
    let description = match app.editor {
        Some(crate::EditorKind::Endpoint) => {
            "The address this config is served on. Validation is live."
        }
        _ => "What to connect with, and the address it is served on.",
    };
    // The kit's own panel height and a body that fills it: the sections scroll
    // inside and the footer and any failure stay pinned under the scroll.
    let body = app
        .form
        .element(app, kit, layer)
        .w_full()
        .h_full()
        .min_h(0.0);
    dialog(
        Dialog::new("config-dialog", title)
            .open(true)
            .description(description)
            .width(crate::forms::config::DIALOG_WIDTH)
            .on_close(|app: &mut App| app.close_editor())
            .child(body),
        kit,
        layer,
    );
}

/// The import preview: what the files, or the paste with something wrong in
/// it, will become. Its footer commits or cancels, and neither leaves a row
/// behind: Cancel writes nothing, and the commit's own reply says what
/// landed. The files are read again at the commit, so the counts the preview
/// shows are what it read, and the toast after is what was written.
fn import_preview(preview: &crate::forms::import::Preview, kit: &Kit, layer: &mut Vec<El>) {
    let mut body = col()
        .key("import-preview-body")
        .w_full()
        .gap(12.0)
        .px(crate::forms::config::DIALOG_BODY_PADDING)
        .child(
            text(preview.summary())
                .key("import-preview-summary")
                .role("status")
                .font(kit.ty.ui_medium)
                .color(kit.c.text_base),
        );
    if !preview.names.is_empty() {
        body = body.child(
            text(format!("Files: {}", preview.names.join(", ")))
                .key("import-files")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        );
    }
    if let Some(first) = &preview.first_failure {
        body = body.child(
            text(format!(
                "{}. First: {first}.",
                crate::forms::import::counted(
                    preview.failures,
                    "item did not parse and is skipped",
                    "items did not parse and are skipped"
                )
            ))
            .key("import-preview-failures")
            .role("status")
            .font(kit.ty.ui)
            .color(crate::palette::tones(kit.dark).advisory_text[0])
            .wrap(),
        );
    }
    body = body.child(crate::dialog::dialog_footer(
        kit,
        "import",
        "import-cancel",
        "import-commit",
        // A preview with nothing to add still takes the press: the commit
        // writes nothing, says so, and the dialog stays for the reason.
        true,
        |app: &mut App| app.close_import_preview(),
        |app: &mut App| app.commit_import_preview(),
    ));
    dialog(
        Dialog::new("import-dialog", "Import configs")
            .open(true)
            .description(
                "Check what was found before it joins the library. Each config is added stopped.",
            )
            .width(460.0)
            .fit()
            .on_close(|app: &mut App| app.close_import_preview())
            .child(body),
        kit,
        layer,
    );
}

/// The subscription manager: the form on top, every source under it. The
/// footer's commit adds the source the form describes, or saves the one it
/// edits. The body scrolls inside; the footer stays pinned.
fn subscriptions(app: &App, kit: &'static Kit, layer: &mut Vec<El>) {
    let editing = app.sub_form.baseline.is_some();
    let body = app
        .sub_form
        .element(app, kit)
        .w_full()
        // The form scrolls inside and the footer stays pinned under it, as
        // the config editor's does: the body takes what the footer leaves.
        .grow(1.0)
        .min_h(0.0)
        .px(crate::forms::config::DIALOG_BODY_PADDING)
        .child(crate::dialog::dialog_footer(
            kit,
            if editing {
                "subscription-edit"
            } else {
                "subscriptions"
            },
            "sub-cancel",
            "sub-commit",
            app.sub_form.can_commit(),
            |app: &mut App| app.close_subscriptions(),
            |app: &mut App| app.commit_subscription(),
        ));
    dialog(
        Dialog::new(
            "subscriptions-dialog",
            if editing {
                "Edit subscription"
            } else {
                "Add subscription"
            },
        )
        .open(true)
        .description("A source of configs that refreshes from a URL.")
        .width(crate::forms::config::DIALOG_WIDTH)
        .on_close(|app: &mut App| app.close_subscriptions())
        .child(body),
        kit,
        layer,
    );
}

/// Builds whichever dialogs `app` has open into the kit's overlay `layer`, and
/// the toast region above them: a toast traps nothing, so it stays visible and
/// inert under a dialog and its actions work when the dialog closes.
///
/// Push order is z-order, and the runtime gives the key trap to the last
/// modal pushed: a confirm that the editor opens (the LAN commit) goes after
/// it, or the editor beneath would keep the trap and the confirm's own
/// Cancel would be inert.
pub fn overlays(app: &App, kit: &'static Kit, layer: &mut Vec<El>) {
    if app.sheet {
        columns(app.layout, kit, layer);
    }
    if app.editor.is_some() {
        config_editor(app, kit, layer);
    }
    if let Some(preview) = &app.preview {
        import_preview(preview, kit, layer);
    }
    if app.subscriptions_open {
        subscriptions(app, kit, layer);
    }
    match &app.confirm {
        Some(Confirm::Delete { ids, names }) => delete_confirm(ids, names, kit, layer),
        Some(Confirm::ClearHealth) => clear_health_confirm(kit, layer),
        Some(Confirm::StopAll { ids, names }) => stop_all_confirm(ids, names, kit, layer),
        Some(confirm) => lan_confirm(confirm, kit, layer),
        None => {}
    }
    if !app.toasts.is_empty() {
        layer.push(app.toasts.region(kit));
    }
}
