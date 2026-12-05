//! The two modal dialogs: the LAN-bind confirm and the Columns sheet.
//!
//! Both go through [`dialog`], the one place a `Dialog` is built into the kit's
//! overlay layer, so scrim, focus trap and Escape dismissal are wired once.

use manyproxy_core::{lan_confirm_description, lan_confirm_text, ColumnLayout, LAN_CONFIRM_TITLE};
use rune::{col, row, El};
use rune_kit::{
    Button, ButtonVariant, Checkbox, ControlSize, Dialog, IconButton, IconButtonVariant, Kit,
};

use crate::{batch::BatchVerb, App, Confirm};

/// Builds `dialog` into the overlay `layer`: the one shared piece of overlay
/// plumbing, so scrim and focus trap are never wired twice.
fn dialog(dialog: Dialog, kit: &Kit, layer: &mut Vec<El>) {
    dialog.build(kit, layer);
}

/// The confirm shown before a bind reaches beyond the loopback: one row, or
/// the batch whose snapshot holds at least one such row. In both, Start goes
/// ahead with what was asked and Cancel starts nothing, so a cancelled batch
/// starts none of its loopback rows either.
fn lan_confirm(confirm: &Confirm, kit: &Kit, layer: &mut Vec<El>) {
    let description = match confirm {
        Confirm::One { config } => lan_confirm_text(&config.name, &config.bind_ip),
        Confirm::Batch { lan, .. } => lan_confirm_description(lan),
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
                    .child(
                        Button::new("Cancel")
                            .on_press(|app: &mut App| app.confirm = None)
                            .build(kit)
                            .key("lan-confirm-cancel"),
                    )
                    .child(
                        Button::new("Start")
                            .variant(ButtonVariant::Contrast)
                            .on_press(|app: &mut App| match app.confirm.take() {
                                Some(Confirm::One { config }) => app.start(config),
                                Some(Confirm::Batch { ids, .. }) => {
                                    app.send_batch(BatchVerb::Start, ids)
                                }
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
                    .child(
                        Button::new("Cancel")
                            .on_press(|app: &mut App| app.confirm = None)
                            .build(kit)
                            .key("delete-confirm-cancel"),
                    )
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
                    .child(
                        Button::new("Cancel")
                            .on_press(|app: &mut App| app.confirm = None)
                            .build(kit)
                            .key("clear-health-cancel"),
                    )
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
                    .child(
                        Button::new("Cancel")
                            .on_press(|app: &mut App| app.confirm = None)
                            .build(kit)
                            .key("stop-all-cancel"),
                    )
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

/// Builds whichever dialogs `app` has open into the kit's overlay `layer`.
pub fn overlays(app: &App, kit: &Kit, layer: &mut Vec<El>) {
    match &app.confirm {
        Some(Confirm::Delete { ids, names }) => delete_confirm(ids, names, kit, layer),
        Some(Confirm::ClearHealth) => clear_health_confirm(kit, layer),
        Some(Confirm::StopAll { ids, names }) => stop_all_confirm(ids, names, kit, layer),
        Some(confirm) => lan_confirm(confirm, kit, layer),
        None => {}
    }
    if app.sheet {
        columns(app.layout, kit, layer);
    }
}
