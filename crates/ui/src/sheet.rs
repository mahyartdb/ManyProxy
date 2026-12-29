//! The modal dialogs: the LAN-bind confirm, the Columns sheet, the destructive
//! confirms and the config editor.
//!
//! All of them go through [`dialog`], the one place a `Dialog` is built into
//! the kit's overlay layer, so scrim, focus trap and Escape dismissal are wired
//! once. An exposing or destructive confirm opens on its safe answer: Cancel
//! carries `autofocus`, so the keyboard lands there and never on Start, Delete
//! or Clear.

use manyproxy_core::preset::{
    builtin_starter_templates, GLOBAL_PRESET_BYPASS_LAN_ID, GLOBAL_PRESET_PROXY_ALL_ID,
};
use manyproxy_core::{lan_confirm_description, lan_confirm_text, ColumnLayout, LAN_CONFIRM_TITLE};
use rune::{col, el, row, text, El, Tx};
use rune_kit::{
    Badge, Button, ButtonVariant, Callout, Checkbox, Collapsible, ControlSize, Dialog, Divider,
    IconButton, IconButtonVariant, Kit, ListRow,
};

use crate::dialog::{
    confirm_footer, dialog_field, field_control, labelled_input, labelled_textarea, named,
};
use crate::forms::preset::{
    row_detail, rule_set_detail, rule_summary, starter_chip_label, starter_domains_preview,
    starter_name, starter_summary, starter_target_label,
};
use crate::lifetime;
use crate::palette;
use crate::t;
use crate::tf;
use crate::tpf;
use crate::{batch::BatchVerb, App, Confirm};

/// Builds `dialog` into the overlay `layer`: the one shared piece of overlay
/// plumbing, so scrim and focus trap are never wired twice.
fn dialog(dialog: Dialog, kit: &Kit, layer: &mut Vec<El>) {
    dialog.build(kit, layer);
}

/// The safe answer, with the keyboard on it: the kit's modal focuses the
/// `autofocus` control when it opens, so an exposing or destructive confirm
/// never lands on the verb that acts. The LAN confirm's footer is its own
/// (its verb carries the confirm's own match); the five destructive confirms
/// share [`confirm_footer`].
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
        Confirm::Batch { lan, .. } => {
            // Core's builder inlines every pair; a long batch names the count
            // instead of a list no header sentence can hold.
            if lan.len() >= 4 {
                tf!("dialog.lan.count", count = lan.len())
            } else {
                lan_confirm_description(lan)
            }
        }
        Confirm::LanCommit { name, bind } => lan_confirm_text(name, bind),
        Confirm::Delete { .. } | Confirm::ClearHealth | Confirm::StopAll { .. } => return,
        Confirm::RemovePreset { .. } | Confirm::Quit { .. } => return,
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
                    // The same inset as [`confirm_footer`], without its
                    // divider: the buttons stay inside the panel on every side.
                    .px(crate::forms::config::DIALOG_BODY_PADDING)
                    .pt(12.0)
                    .pb(crate::forms::config::DIALOG_BODY_PADDING)
                    .child(safe(
                        kit,
                        t!("dialog.cancel"),
                        "lan-confirm-cancel",
                        |app: &mut App| app.confirm = None,
                    ))
                    .child(
                        Button::new(t!("batch.verb.start"))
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
                                | Some(Confirm::RemovePreset { .. })
                                | Some(Confirm::Quit { .. })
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

/// The bulk delete confirm: the count, and the names while the set is short
/// enough to list, with Cancel on the safe answer. Deleting a running row
/// stops it first.
fn delete_confirm(ids: &[String], names: &[String], kit: &Kit, layer: &mut Vec<El>) {
    let listed = named(names.len(), names);
    let description = if listed.is_empty() {
        tpf!("dialog.delete.description", names.len())
    } else {
        tpf!(
            "dialog.delete.description.listed",
            names.len(),
            names = listed
        )
    };
    let ids = ids.to_vec();
    dialog(
        Dialog::new("delete-confirm", t!("dialog.delete.title"))
            .open(true)
            .description(description)
            .fit()
            .on_close(|app: &mut App| app.confirm = None)
            .child(confirm_footer(
                kit,
                "delete-confirm",
                ("delete-confirm-cancel", t!("dialog.cancel")),
                (
                    "delete-confirm-delete",
                    t!("batch.delete"),
                    ButtonVariant::Danger,
                    move |app: &mut App| {
                        app.confirm = None;
                        app.delete_rows(ids.clone());
                    },
                ),
            )),
        kit,
        layer,
    );
}

/// The Clear test results confirm: every stored probe goes, the inspector's
/// sparkline and history with it. Cancel is the safe answer.
fn clear_health_confirm(kit: &Kit, layer: &mut Vec<El>) {
    dialog(
        Dialog::new("clear-health-confirm", t!("dialog.clear-health.title"))
            .open(true)
            .description(t!("dialog.clear-health.description"))
            .fit()
            .on_close(|app: &mut App| app.confirm = None)
            .child(confirm_footer(
                kit,
                "clear-health",
                ("clear-health-cancel", t!("dialog.cancel")),
                (
                    "clear-health-clear",
                    t!("dialog.clear-health.button"),
                    ButtonVariant::Danger,
                    |app: &mut App| {
                        app.confirm = None;
                        app.clear_health();
                    },
                ),
            )),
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
    let mut rows = col().key("columns-rows").w_full();
    for (index, column) in order.iter().copied().enumerate() {
        let label = column.label();
        let visible = layout.is_visible(column);
        rows = rows.child(
            row()
                .key(format!("columns-row-{}", column.id()))
                // A named group, as the kit row's root was: the checkbox and
                // the three verbs belong to one column.
                .role("group")
                .label(label)
                .w_full()
                // The kit list row's pitch, at its Regular size. Missing kit
                // feature: `row_metrics` is private, and `ListRow` hides its
                // leading slot from assistive technology, and this row's
                // leading control is its checkbox.
                .min_h(kit.text_size(36.0))
                .px(10.0)
                .gap(10.0)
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
                    row()
                        .key(format!("columns-verbs-{}", column.id()))
                        .gap(2.0)
                        .child(
                            Button::new(t!("dialog.columns.fit"))
                                .variant(ButtonVariant::Ghost)
                                .control_size(ControlSize::Small)
                                .on_press(move |app: &mut App| app.fit_column(column))
                                .build(kit)
                                .key(format!("columns-fit-{}", column.id())),
                        )
                        .child(
                            IconButton::new(kit.glyph.chevron_up)
                                .variant(IconButtonVariant::Ghost)
                                .control_size(ControlSize::Small)
                                .label(tf!("dialog.columns.move-up", label = label))
                                .disabled(index == 0)
                                .on_press(move |app: &mut App| app.move_column(column, true))
                                .build(kit)
                                .key(format!("columns-up-{}", column.id())),
                        )
                        .child(
                            IconButton::new(kit.glyph.chevron_down)
                                .variant(IconButtonVariant::Ghost)
                                .control_size(ControlSize::Small)
                                .label(tf!("dialog.columns.move-down", label = label))
                                .disabled(index + 1 == order.len())
                                .on_press(move |app: &mut App| app.move_column(column, false))
                                .build(kit)
                                .key(format!("columns-down-{}", column.id())),
                        ),
                ),
        );
        if index + 1 < order.len() {
            rows = rows.child(
                Divider::horizontal()
                    .build(kit)
                    .key(format!("columns-divider-{}", column.id())),
            );
        }
    }

    let reset = |label: &'static str, key: &'static str, verb: fn(&mut ColumnLayout)| {
        Button::new(label)
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(move |app: &mut App| app.reset_columns(verb))
            .build(kit)
            .key(key)
    };
    dialog(
        Dialog::new("columns", t!("dialog.columns.title"))
            .open(true)
            .description(t!("dialog.columns.description"))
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
                    .px(crate::forms::config::DIALOG_BODY_PADDING)
                    .pb(crate::forms::config::DIALOG_BODY_PADDING)
                    .child(rows)
                    .child(
                        Divider::horizontal()
                            .build(kit)
                            .key("columns-resets-divider"),
                    )
                    .child(
                        row()
                            .key("columns-resets")
                            .w_full()
                            .gap(8.0)
                            .justify_end()
                            .child(reset(
                                t!("dialog.columns.reset-widths"),
                                "columns-reset-widths",
                                ColumnLayout::reset_widths,
                            ))
                            .child(reset(
                                t!("dialog.columns.reset-order"),
                                "columns-reset-order",
                                ColumnLayout::reset_order,
                            ))
                            .child(reset(
                                t!("dialog.columns.reset-visibility"),
                                "columns-reset-visibility",
                                ColumnLayout::reset_visibility,
                            ))
                            // Outlined: it undoes all three at once, so it is
                            // not a fourth sibling.
                            .child(
                                Button::new(t!("dialog.columns.reset-all"))
                                    .variant(ButtonVariant::Outline)
                                    .control_size(ControlSize::Small)
                                    .on_press(|app: &mut App| {
                                        app.reset_columns(ColumnLayout::reset)
                                    })
                                    .build(kit)
                                    .key("columns-reset-all"),
                            ),
                    ),
            ),
        kit,
        layer,
    );
}

/// The Stop all confirm: the count, and the serving rows' names while the set
/// is short enough to list, with Cancel on the safe answer. Nothing stops
/// until the answer.
fn stop_all_confirm(ids: &[String], names: &[String], kit: &Kit, layer: &mut Vec<El>) {
    let description = manyproxy_core::stop_all_confirm_description(names);
    let ids = ids.to_vec();
    dialog(
        Dialog::new("stop-all-confirm", t!("dialog.stop-all.title"))
            .open(true)
            .description(description)
            .fit()
            .on_close(|app: &mut App| app.confirm = None)
            .child(confirm_footer(
                kit,
                "stop-all",
                ("stop-all-cancel", t!("dialog.cancel")),
                (
                    "stop-all-stop",
                    t!("dialog.stop-all.button"),
                    ButtonVariant::Danger,
                    move |app: &mut App| {
                        app.confirm = None;
                        app.send_batch(BatchVerb::Stop, ids.clone());
                    },
                ),
            )),
        kit,
        layer,
    );
}

/// The config editor: one draft, whichever surface opened it. The body is the
/// form's own, scroll inside and footer pinned; the dialog gives it the scrim,
/// the trap and Escape.
fn config_editor(app: &App, kit: &'static Kit, layer: &mut Vec<El>) {
    let title = match app.form.baseline {
        Some(_) => t!("dialog.config.edit"),
        None => t!("dialog.config.add"),
    };
    let description = match app.editor {
        Some(crate::EditorKind::Endpoint) => {
            t!("dialog.config.description.endpoint")
        }
        _ => t!("dialog.config.description.config"),
    };
    // The kit's `fit` panel sizes to its form and the dialog layer caps it at
    // the window less its 16pt margin; the scroll has no grow, so its content
    // is the panel's natural height and the footer and any failure, which
    // never shrink, stay pinned under it.
    let body = app.form.element(app, kit, layer).w_full().min_h(0.0);
    dialog(
        Dialog::new("config-dialog", title)
            .open(true)
            .description(description)
            .width(crate::forms::config::DIALOG_WIDTH)
            .fit()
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
    let tones = crate::palette::tones(kit.dark);
    // What the commit will add, by name: the preview is a check, and a count
    // cannot be checked. The list stops at a screenful and names the rest.
    const LISTED: usize = 8;
    let mut found = col()
        .key("import-preview-found")
        .w_full()
        .gap(6.0)
        .padding(10.0)
        .radius(kit.radius.md)
        .fill(tones.panel)
        .border(1.0, tones.hairline)
        .child(
            text(preview.summary())
                .key("import-preview-summary")
                .role("status")
                .font(kit.ty.ui_medium)
                .color(kit.c.text_base),
        );
    if !preview.names.is_empty() {
        found = found.child(
            text(tf!("dialog.import.files", files = preview.names.join(", ")))
                .key("import-files")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        );
    }
    if !preview.found.is_empty() {
        let mut list = col()
            .key("import-preview-list")
            .w_full()
            .gap(2.0)
            .pt(4.0)
            .child(
                Divider::horizontal()
                    .build(kit)
                    .key("import-preview-list-divider"),
            )
            .child(
                text(t!("dialog.import.found"))
                    .key("import-preview-list-title")
                    .font(kit.ty.small_medium)
                    .color(kit.c.text_muted),
            );
        for (index, name) in preview.found.iter().enumerate().take(LISTED) {
            list = list.child(
                text(name.clone())
                    .key(format!("import-found-{index}"))
                    .font(kit.ty.mono.features("'tnum' 1"))
                    .color(kit.c.text_base)
                    .truncate(),
            );
        }
        if preview.found.len() > LISTED {
            list = list.child(
                text(tpf!(
                    "dialog.import.found-more",
                    preview.found.len() - LISTED
                ))
                .key("import-found-more")
                .font(kit.ty.small)
                .color(kit.c.text_muted),
            );
        }
        found = found.child(list);
    }
    let mut body = col()
        .key("import-preview-body")
        .w_full()
        .gap(12.0)
        .px(crate::forms::config::DIALOG_BODY_PADDING)
        .pb(crate::forms::config::DIALOG_BODY_PADDING)
        .child(found);
    if let Some(first) = &preview.first_failure {
        body = body.child(
            Callout::warning()
                .title(tf!(
                    "dialog.import.failures",
                    counted = crate::forms::import::counted(
                        preview.failures,
                        "item did not parse and is skipped",
                        "items did not parse and are skipped"
                    ),
                    first = first
                ))
                .build(kit)
                .key("import-preview-problems"),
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
        Dialog::new("import-dialog", t!("dialog.import.title"))
            .open(true)
            .description(t!("dialog.import.description"))
            .width(460.0)
            .fit()
            .on_close(|app: &mut App| app.close_import_preview())
            .child(body),
        kit,
        layer,
    );
}

/// The group manager: the form on top, every group under it. The
/// footer's commit adds the group the form describes, or saves the one it
/// edits. The body scrolls inside; the footer stays pinned.
fn group_manager(app: &App, kit: &'static Kit, layer: &mut Vec<El>) {
    let editing = app.group_form.baseline.is_some();
    // The kit's `fit` panel sizes to its form and the dialog layer caps it at
    // the window less its 16pt margin: the groups scroll with the draft,
    // and the footer, which never shrinks, stays pinned under the scroll.
    let body = app
        .group_form
        .element(app, kit)
        .w_full()
        // The form scrolls inside and the footer stays pinned under it, as
        // the config editor's does: the body takes what the footer leaves.
        .px(crate::forms::config::DIALOG_BODY_PADDING)
        .pb(crate::forms::config::DIALOG_BODY_PADDING)
        .gap(12.0)
        .child(Divider::horizontal().build(kit).key("sub-footer-divider"))
        .child(crate::dialog::dialog_footer(
            kit,
            if editing { "group-edit" } else { "groups" },
            "sub-cancel",
            "sub-commit",
            app.group_form.can_commit(),
            |app: &mut App| app.close_groups(),
            |app: &mut App| app.commit_group(),
        ));
    dialog(
        Dialog::new(
            "subscriptions-dialog",
            if editing {
                t!("dialog.group.edit")
            } else {
                t!("dialog.group.add")
            },
        )
        .open(true)
        .description(t!("dialog.group.description"))
        .width(crate::forms::config::DIALOG_WIDTH)
        .fit()
        .on_close(|app: &mut App| app.close_groups())
        .child(body),
        kit,
        layer,
    );
}

/// The preset manager: the note, the list of presets, and the draft of the
/// preset being added or edited above it while one is composed. The footer's
/// commit adds the preset the draft describes, or saves the one it edits; at
/// rest there is nothing to commit, so the footer holds one Close. The body
/// scrolls inside; the footer stays pinned.
///
/// Routing presets manager: global default selector, custom presets list,
/// collapsible one-click starters, and a compact two-line guide.
fn presets(app: &App, kit: &'static Kit, layer: &mut Vec<El>) {
    // The manager is creation-free: the global default, custom presets,
    // starters, and inline guide. A draft being composed opens its own dialog
    // over the manager so the add flow never crowds the list. The header `×`
    // and Escape close it, so no second Close button crowds the scroll body.
    let body = preset_list(app, kit)
        .key("preset-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(crate::forms::config::DIALOG_BODY_PADDING)
        .pb(crate::forms::config::DIALOG_BODY_PADDING)
        .scroll(Default::default());
    dialog(
        Dialog::new("presets-dialog", t!("nav.presets"))
            .open(true)
            .description(t!("dialog.presets.description"))
            .width(crate::forms::config::DIALOG_WIDTH)
            .on_close(|app: &mut App| app.close_presets())
            .child(body),
        kit,
        layer,
    );
    if app.preset_form.composing {
        preset_composer(app, kit, layer);
    }
    if app.rule_editor {
        rule_editor(app, kit, layer);
    }
}

/// A selectable option card for the Global Default section: uses `tones.wash`
/// and a 3×14pt `tones.rim` leading rail when selected (never `bg_accent`).
fn global_default_card(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    selected: bool,
    preset_id: &'static str,
    kit: &Kit,
) -> El {
    let tones = palette::tones(kit.dark);
    let active_badge = selected.then(|| {
        Badge::new(t!("form.preset.global.active"))
            .variant(rune_kit::BadgeVariant::Neutral)
            .build(kit)
            .key("preset-global-active-badge")
    });
    let mut head = row()
        .key("preset-global-card-head")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(title)
                .key("preset-global-card-title")
                .font(kit.ty.ui_medium)
                .color(kit.c.text_base)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if let Some(badge) = active_badge {
        head = head.child(badge);
    }
    let content = col()
        .key("preset-global-card-body")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(head)
        .child(
            text(description)
                .key("preset-global-card-desc")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        );
    let mut rail_slot = row()
        .key("preset-global-rail-slot")
        .w(3.0)
        .shrink()
        .center_y()
        .a11y_hidden();
    if selected {
        rail_slot = rail_slot.child(
            el().key("active-rail")
                .size(3.0, 14.0)
                .radius(1.5)
                .fill(tones.rim)
                .instant_changes(),
        );
    }
    let mut card = row()
        .key(key)
        .role("radio")
        .label(title)
        .description(description)
        .checked(selected)
        .focusable(true)
        .w_full()
        .gap(9.0)
        .px(12.0)
        .py(8.0)
        .center_y()
        .radius(kit.radius.md)
        .border(
            1.0,
            if selected {
                tones.rim
            } else {
                kit.c.border_muted
            },
        )
        .on_press(move |app: &mut App| {
            app.set_global_preset(preset_id.to_owned());
        });
    if selected {
        card = card.fill(tones.wash);
    }
    card.child(rail_slot).child(content)
}

/// The preset manager's body: global default selector, custom presets list
/// with collapsible one-click starters, and a compact two-line guide.
fn preset_list(app: &App, kit: &'static Kit) -> El {
    let global_section = col()
        .key("preset-global-section")
        .w_full()
        .gap(8.0)
        .child(
            col()
                .key("preset-global-head")
                .w_full()
                .gap(2.0)
                .child(
                    text(t!("form.preset.global.section"))
                        .key("preset-global-title")
                        .font(kit.ty.small_medium)
                        .color(kit.c.text_muted),
                )
                .child(
                    text(t!("form.preset.global.guide"))
                        .key("preset-global-guide")
                        .font(kit.ty.small)
                        .color(kit.c.text_muted)
                        .wrap(),
                ),
        )
        .child(global_default_card(
            "preset-global-bypass",
            t!("preset.bypass-lan.title"),
            t!("preset.bypass-lan.description"),
            app.global_preset_id == GLOBAL_PRESET_BYPASS_LAN_ID,
            GLOBAL_PRESET_BYPASS_LAN_ID,
            kit,
        ))
        .child(global_default_card(
            "preset-global-proxy-all",
            t!("form.preset.global.proxy-all.title"),
            t!("form.preset.global.proxy-all.description"),
            app.global_preset_id == GLOBAL_PRESET_PROXY_ALL_ID,
            GLOBAL_PRESET_PROXY_ALL_ID,
            kit,
        ));

    let global_section = if app.global_preset_id != GLOBAL_PRESET_BYPASS_LAN_ID
        && app.global_preset_id != GLOBAL_PRESET_PROXY_ALL_ID
    {
        let active_name = app.preset_display_name(&app.global_preset_id);
        global_section.child(
            row()
                .key("preset-global-custom")
                .w_full()
                .gap(8.0)
                .center_y()
                .px(10.0)
                .py(6.0)
                .radius(kit.radius.md)
                .fill(palette::tones(kit.dark).wash)
                .child(
                    text(tf!("form.preset.global.custom-note", name = active_name))
                        .key("preset-global-custom-note")
                        .font(kit.ty.small)
                        .color(kit.c.text_base)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    Button::new(t!("form.preset.global.reset"))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .on_press(|app: &mut App| {
                            app.set_global_preset(GLOBAL_PRESET_BYPASS_LAN_ID.to_owned())
                        })
                        .build(kit)
                        .key("preset-global-reset"),
                ),
        )
    } else {
        global_section
    };

    let mut custom_col = col().key("preset-list").w_full().gap(8.0);
    if app.presets.is_empty() {
        custom_col = custom_col.child(
            text(t!("form.preset.list.empty"))
                .key("preset-list-empty")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        );
    } else {
        let editing = app
            .preset_form
            .baseline
            .as_ref()
            .map(|preset| preset.id.as_str());
        for (idx, preset) in app.presets.iter().enumerate() {
            let detail = row_detail(preset, app.preset_attachments(&preset.id));
            let is_global = app.global_preset_id == preset.id;
            let edit = preset.clone();
            let remove = preset.id.clone();
            let set_global_id = preset.id.clone();
            if idx > 0 {
                custom_col = custom_col.child(
                    Divider::horizontal()
                        .build(kit)
                        .key(format!("preset-row-divider-{idx}")),
                );
            }
            let mut head = row()
                .key("preset-row-head")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(preset.name.clone())
                        .key("preset-row-name")
                        .font(kit.ty.ui_medium)
                        .color(kit.c.text_base)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                );
            if is_global {
                head = head.child(
                    Badge::new(t!("form.preset.global.badge"))
                        .variant(rune_kit::BadgeVariant::Neutral)
                        .build(kit)
                        .key(format!("preset-global-badge-{}", preset.id)),
                );
            }
            if !is_global {
                head = head.child(
                    Button::new(t!("form.preset.global.set"))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .help(t!("form.preset.global.set-help"))
                        .on_press(move |app: &mut App| app.set_global_preset(set_global_id.clone()))
                        .build(kit)
                        .key(format!("preset-set-global-{}", preset.id)),
                );
            }
            head = head
                .child(
                    Button::new(t!("dialog.edit"))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .expanded(editing == Some(preset.id.as_str()))
                        // A locked preset's rules are not edited: the
                        // button says why instead of refusing a press.
                        .disabled(preset.locked)
                        .help(if preset.locked {
                            t!("form.preset.locked-help")
                        } else {
                            t!("form.preset.edit-help")
                        })
                        .on_press(move |app: &mut App, tx: &mut Tx| app.edit_preset(&edit, tx))
                        .build(kit)
                        .key(format!("preset-edit-{}", preset.id)),
                )
                .child(
                    Button::new(t!("dialog.remove"))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .on_press(move |app: &mut App| app.remove_preset(&remove))
                        .build(kit)
                        .key(format!("preset-remove-{}", preset.id)),
                );
            custom_col = custom_col.child(
                col()
                    .key(format!("preset-row-{}", preset.id))
                    .w_full()
                    .gap(2.0)
                    .child(head)
                    .child(
                        text(detail)
                            .key("preset-row-detail")
                            .font(kit.ty.small)
                            .color(kit.c.text_muted)
                            .truncate(),
                    ),
            );
        }
    }

    let your_presets = col()
        .key("preset-your-section")
        .w_full()
        .gap(8.0)
        .child(
            row()
                .key("preset-list-head")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(t!("form.preset.list.title"))
                        .key("preset-list-title")
                        .font(kit.ty.small_medium)
                        .color(kit.c.text_muted)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    Button::new(t!("form.preset.starters"))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .expanded(app.preset_starters_open)
                        .on_press(|app: &mut App| {
                            app.preset_starters_open = !app.preset_starters_open
                        })
                        .build(kit)
                        .key("preset-starters-toggle"),
                )
                .child(
                    Button::new(t!("form.preset.new"))
                        .control_size(ControlSize::Small)
                        .on_press(|app: &mut App, tx: &mut Tx| app.new_preset(tx))
                        .build(kit)
                        .key("preset-new"),
                ),
        )
        .child(custom_col);

    let mut starters = Collapsible::new(t!("form.preset.starters"), app.preset_starters_open)
        .arrow_always()
        .on_toggle(|app: &mut App| app.preset_starters_open = !app.preset_starters_open)
        .child(
            text(t!("form.preset.starter.guide"))
                .key("preset-starters-guide")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        );
    for template in builtin_starter_templates() {
        let name = starter_name(template.id);
        let exists = app.presets.iter().any(|preset| preset.name == name);
        let domains = starter_domains_preview(template);
        starters = starters.child(
            row()
                .key(format!("preset-starter-row-{}", template.id))
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    col()
                        .key("preset-starter-info")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            row()
                                .key("preset-starter-head")
                                .w_full()
                                .gap(6.0)
                                .center_y()
                                .child(
                                    text(name)
                                        .key("preset-starter-name")
                                        .font(kit.ty.ui_medium)
                                        .color(kit.c.text_base)
                                        .truncate(),
                                )
                                .child(
                                    Badge::new(starter_target_label(template.target))
                                        .variant(rune_kit::BadgeVariant::Subtle)
                                        .build(kit)
                                        .key(format!("preset-starter-target-{}", template.id)),
                                ),
                        )
                        .child(
                            text(starter_summary(template.id))
                                .key("preset-starter-summary")
                                .font(kit.ty.small)
                                .color(kit.c.text_muted)
                                .truncate(),
                        )
                        .child(
                            text(domains)
                                .key("preset-starter-domains")
                                .font(kit.ty.small)
                                .color(kit.c.text_muted)
                                .truncate(),
                        ),
                )
                .child(
                    Button::new(if exists {
                        t!("form.preset.starter.added")
                    } else {
                        t!("form.preset.starter.add")
                    })
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .disabled(exists)
                    .on_press(move |app: &mut App| app.add_starter_preset(template))
                    .build(kit)
                    .key(format!("preset-starter-add-{}", template.id)),
                ),
        );
    }

    let guide = col()
        .key("preset-guide")
        .w_full()
        .gap(4.0)
        .child(Divider::horizontal().build(kit).key("preset-guide-divider"))
        .child(
            text(t!("form.preset.starters.guide"))
                .key("preset-guide-rules")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        )
        .child(
            text(t!("form.preset.starters.tip"))
                .key("preset-guide-tip")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        );

    col()
        .key("preset-content")
        .w_full()
        .gap(12.0)
        .child(global_section)
        .child(
            Divider::horizontal()
                .build(kit)
                .key("preset-global-divider"),
        )
        .child(your_presets)
        .child(starters.build(kit).key("preset-starters"))
        .child(guide)
}

/// The draft dialog, over the manager: the preset being added or edited, with
/// its name, its rules and the import door. The manager's list is never in
/// it: one dialog, one job. The body scrolls and the footer stays pinned
/// under it, as every fielded dialog's does.
fn preset_composer(app: &App, kit: &'static Kit, layer: &mut Vec<El>) {
    let editing = app.preset_form.baseline.is_some();
    let footer = crate::dialog::dialog_footer(
        kit,
        if editing { "preset-edit" } else { "preset-add" },
        "preset-cancel",
        "preset-commit",
        app.preset_form.can_commit() && !app.preset_committing,
        |app: &mut App| app.edit_preset_to_new(),
        |app: &mut App| app.commit_preset(),
    );
    let body = preset_draft(app, kit)
        .key("preset-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(Default::default());
    let body = col()
        .key("preset-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        // The kit pads a dialog's header and leaves its body flush: the
        // scroll and the footer both sit inside this inset.
        .px(crate::forms::config::DIALOG_BODY_PADDING)
        .pb(crate::forms::config::DIALOG_BODY_PADDING)
        .child(body)
        .child(footer);
    dialog(
        Dialog::new("preset-draft-dialog", t!("dialog.preset-draft.title"))
            .open(true)
            .description(t!("dialog.preset-draft.description"))
            .width(crate::forms::config::DIALOG_WIDTH)
            .on_close(|app: &mut App| app.edit_preset_to_new())
            .child(body),
        kit,
        layer,
    );
}

/// The draft being composed: the name, the rules under a visible divider, and
/// the import door, which folds the paste field away until it is asked for.
/// The failure a reply carried stands at the foot, before the footer.
fn preset_draft(app: &App, kit: &'static Kit) -> El {
    let form = &app.preset_form;
    let error = form.live_error();
    let shows = form.touched || form.commit_error.is_some();
    let field_error = |field: &str| {
        shows
            .then(|| error.as_ref().filter(|(at, _)| *at == field))
            .flatten()
            .map(|(_, words)| words.as_str())
    };
    let mut draft = col()
        .key(form.draft_key())
        .w_full()
        .gap(12.0)
        .child(dialog_field(
            kit,
            "preset-field-name",
            t!("form.preset.name.label"),
            true,
            field_error("name"),
            field_control(
                "preset-name",
                labelled_input(t!("form.preset.name.label"), &form.name)
                    .placeholder(t!("form.preset.name.placeholder"))
                    .invalid(field_error("name").is_some())
                    .on_edit(|app: &mut App| &mut app.preset_form.name)
                    .on_change(|app: &mut App, _| app.preset_form.touch())
                    .build(kit),
            ),
        ));
    if form.baseline.is_none() {
        draft = draft.child(preset_draft_starters(kit));
    }
    draft = draft
        .child(preset_rules(app, kit))
        .child(Divider::horizontal().build(kit).key("preset-rules-divider"))
        .child(preset_import(app, kit));
    if let Some(message) = &form.commit_error {
        draft = draft.child(
            text(message.clone())
                .key("preset-failure")
                .role("status")
                .font(kit.ty.ui)
                .color(crate::palette::tones(kit.dark).failed_text[0])
                .wrap(),
        );
    }
    let rule_set_refs = form.rule_set_refs();
    if !rule_set_refs.is_empty() || !app.rule_sets.is_empty() {
        draft = draft.child(preset_rule_sets(app, kit));
    }
    draft
}

/// Quick-fill chips for a brand-new preset: one click populates Name (when
/// blank) and Rules from a built-in starter template. Wraps cleanly inside
/// the 560pt dialog width.
fn preset_draft_starters(kit: &Kit) -> El {
    let mut grid = col().key("preset-draft-starter-chips").w_full().gap(6.0);
    let templates = builtin_starter_templates();
    for (row_idx, pair) in templates.chunks(3).enumerate() {
        let mut line = row()
            .key(format!("preset-draft-starter-row-{row_idx}"))
            .w_full()
            .gap(6.0);
        for template in pair {
            line = line.child(
                Button::new(starter_chip_label(template.id))
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(move |app: &mut App| app.fill_preset_from_starter(template))
                    .build(kit)
                    .key(format!("preset-draft-starter-{}", template.id)),
            );
        }
        grid = grid.child(line);
    }
    col()
        .key("preset-draft-starters")
        .w_full()
        .gap(6.0)
        .child(
            text(t!("form.preset.starter.fill-label"))
                .key("preset-draft-starters-label")
                .font(kit.ty.small)
                .color(kit.c.text_muted),
        )
        .child(grid)
}

/// The import door: a disclosure that holds the paste field and its Add its
/// rules button. Shut, it is one row that names what it opens; open, the
/// intake field stands under it. A parsed set's rules land in the draft and
/// the field empties, as the intake always did.
fn preset_import(app: &App, kit: &'static Kit) -> El {
    let open = app.preset_import_open;
    let mut door = rune_kit::Collapsible::new(t!("form.preset.intake.label"), open)
        .arrow_always()
        .on_toggle(|app: &mut App| app.preset_import_open = !app.preset_import_open);
    if open {
        let form = &app.preset_form;
        let error = form.live_error();
        let shows = form.touched || form.commit_error.is_some();
        let field_error = |field: &str| {
            shows
                .then(|| error.as_ref().filter(|(at, _)| *at == field))
                .flatten()
                .map(|(_, words)| words.as_str())
        };
        door = door
            .child(dialog_field(
                kit,
                "preset-field-intake",
                t!("form.preset.intake.field"),
                false,
                field_error("intake").or(Some(t!("form.preset.intake.hint"))),
                field_control(
                    "preset-intake",
                    labelled_textarea(t!("form.preset.intake.field"), &form.intake)
                        .placeholder("throne://route/\u{2026}")
                        .rows(2)
                        .auto_grow(2, 6)
                        .on_edit(|app: &mut App| &mut app.preset_form.intake)
                        .on_change(|app: &mut App, _| app.preset_form.touch())
                        .build(kit),
                ),
            ))
            .child(
                Button::new(t!("form.preset.intake.add-rules"))
                    .control_size(ControlSize::Small)
                    .on_press(|app: &mut App| app.take_preset_intake())
                    .build(kit)
                    .key("preset-take-intake"),
            );
    }
    door.build(kit).key("preset-import")
}

/// The draft's rules: one row each, with Edit and Delete, and Add rule.
fn preset_rules(app: &App, kit: &'static Kit) -> El {
    let mut list = col()
        .key("preset-rules")
        .w_full()
        .gap(8.0)
        .child(
            text(t!("form.preset.rules-guide"))
                .key("preset-rules-guide")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        )
        .child(
            row()
                .key("preset-rules-head")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(crate::forms::import::counted(
                        app.preset_form.rules.len(),
                        "rule",
                        "rules",
                    ))
                    .key("preset-rules-title")
                    .font(kit.ty.small_medium)
                    .color(kit.c.text_muted)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
                )
                .child(
                    Button::new(t!("form.preset.add-rule"))
                        .control_size(ControlSize::Small)
                        .on_press(|app: &mut App| app.open_rule_editor(None))
                        .build(kit)
                        .key("preset-rule-add"),
                ),
        );
    if let Some((_, words)) = app
        .preset_form
        .live_error()
        .filter(|(at, _)| *at == "rules")
    {
        list = list.child(
            text(words)
                .key("preset-rules-error")
                .role("status")
                .font(kit.ty.small)
                .color(crate::palette::tones(kit.dark).failed_text[0])
                .wrap(),
        );
    }
    for (index, rule) in app.preset_form.rules.iter().enumerate() {
        list = list.child(
            row()
                .key(format!("preset-rule-{index}"))
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(rule_summary(index, rule))
                        .key("preset-rule-summary")
                        .font(kit.ty.ui)
                        .color(kit.c.text_base)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate()
                        .help(rule_summary(index, rule)),
                )
                .child(
                    Button::new(t!("dialog.edit"))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .expanded(app.rule_editor && app.rule_draft.index == Some(index))
                        .on_press(move |app: &mut App| app.open_rule_editor(Some(index)))
                        .build(kit)
                        .key(format!("preset-rule-edit-{index}")),
                )
                .child(
                    Button::new(t!("dialog.delete"))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .on_press(move |app: &mut App| app.remove_rule(index))
                        .build(kit)
                        .key(format!("preset-rule-delete-{index}")),
                ),
        );
    }
    list
}

/// The rule sets the draft's rules reference, each with whether it is staged.
/// A reference is added on a rule (the Rule set tab); here it is only seen
/// and taken out.
fn preset_rule_sets(app: &App, kit: &'static Kit) -> El {
    let refs = app.preset_form.rule_set_refs();
    let mut list = col().key("preset-rule-sets").w_full().gap(8.0).child(
        text(crate::forms::preset::RULE_SETS_TITLE)
            .key("preset-rule-sets-title")
            .font(kit.ty.small_medium)
            .color(kit.c.text_muted),
    );
    if refs.is_empty() {
        return list.child(
            text(t!("form.preset.rule-sets.empty"))
                .key("preset-rule-sets-empty")
                .font(kit.ty.small)
                .color(kit.c.text_muted),
        );
    }
    let users = rule_set_users(app);
    for name in refs {
        // A set the store does not hold is not staged: the preset cannot be
        // attached until it is, so that is said where the set is named.
        let staged = app
            .rule_sets
            .iter()
            .find(|row| row.name == name)
            .map(|row| {
                tf!(
                    "form.preset.rule-set.staged",
                    detail = rule_set_detail(row, users.get(&name).map_or(&[][..], Vec::as_slice))
                )
            });
        let line = staged
            .clone()
            .unwrap_or_else(|| t!("form.preset.rule-set.not-staged").to_owned());
        let drop = name.clone();
        list = list.child(
            col()
                .key(format!("preset-rule-set-{name}"))
                .w_full()
                .gap(2.0)
                .child(
                    row()
                        .key("preset-rule-set-head")
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(
                            text(name.clone())
                                .key("preset-rule-set-name")
                                .font(kit.ty.ui_medium)
                                .color(kit.c.text_base)
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            Button::new(t!("dialog.remove"))
                                .variant(ButtonVariant::Ghost)
                                .control_size(ControlSize::Small)
                                .help(t!("form.preset.rule-set.remove-help"))
                                .on_press(move |app: &mut App| app.drop_rule_set(&drop))
                                .build(kit)
                                .key(format!("preset-rule-set-remove-{name}")),
                        ),
                )
                .child(
                    text(line)
                        .key("preset-rule-set-detail")
                        .font(kit.ty.small)
                        .color(if staged.is_some() {
                            kit.c.text_muted
                        } else {
                            crate::palette::tones(kit.dark).advisory_text[0]
                        })
                        .wrap(),
                ),
        );
    }
    list
}

/// Who uses each staged rule set: a set's name, and the presets whose rules
/// name it. The presets' rules are read once per call, not once per set, so
/// the manager does not re-parse every preset for every line it lists.
fn rule_set_users(app: &App) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut users: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    for preset in &app.presets {
        for name in preset
            .rules()
            .map(|rules| manyproxy_core::preset::collect_rule_set_refs(&rules))
            .unwrap_or_default()
        {
            users.entry(name).or_default().push(preset.name.clone());
        }
    }
    users
}

/// The rule editor, over the manager. Its footer saves the rule into the
/// draft or drops it; nothing reaches the store until the preset is saved.
/// The editor scrolls inside; the footer stays pinned under it.
fn rule_editor(app: &App, kit: &'static Kit, layer: &mut Vec<El>) {
    let body = crate::forms::rules::element(&app.rule_draft, kit, layer)
        .w_full()
        // No grow: the tab's content is the body's natural height, so the
        // `fit` panel sizes to it and the kit caps it at the window.
        .shrink()
        .min_h(0.0)
        .pt(crate::dialog::SCROLL_FADE)
        .pb(crate::dialog::SCROLL_FADE)
        .clip_fade(
            0.0,
            crate::dialog::SCROLL_FADE,
            0.0,
            crate::dialog::SCROLL_FADE,
        )
        .scroll(Default::default());
    let body = col()
        .key("rule-editor-body")
        .w_full()
        .shrink()
        .min_h(0.0)
        .px(crate::forms::config::DIALOG_BODY_PADDING)
        .pb(crate::forms::config::DIALOG_BODY_PADDING)
        .gap(12.0)
        .child(body)
        .child(Divider::horizontal().build(kit).key("rule-editor-divider"))
        .child(crate::forms::rules::footer(kit));
    dialog(
        Dialog::new(
            "rule-editor-dialog",
            match app.rule_draft.index {
                Some(_) => t!("dialog.rule.edit"),
                None => t!("dialog.rule.add"),
            },
        )
        .open(true)
        .description(t!("dialog.rule.description"))
        .width(crate::forms::config::DIALOG_WIDTH)
        .fit()
        .on_close(|app: &mut App| app.close_rule_editor())
        .child(body),
        kit,
        layer,
    );
}

/// The attach picker, from a config: a 1-line guide, the built-in Proxy all
/// (no bypass) choice so chain configs can opt out in one click even with zero
/// custom presets, then one row per custom preset with Attach or Detach.
fn preset_attach(app: &App, kit: &'static Kit, layer: &mut Vec<El>) {
    let Some(config) = app.attaching.as_deref().and_then(|id| app.row(id)) else {
        return;
    };
    let proxy_all_attached = config.preset_id.as_deref() == Some(GLOBAL_PRESET_PROXY_ALL_ID);
    let mut list = col()
        .key("preset-attach-list")
        .w_full()
        .gap(12.0)
        .child(
            text(t!("form.preset.attach.guide"))
                .key("preset-attach-guide")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        )
        .child(
            // The global default, as the first row of the same list: one
            // indent and rhythm for it and the presets under it.
            ListRow::new(t!("inspector.preset.proxy-all"))
                .key("preset-attach-proxy-all")
                .control_size(ControlSize::Small)
                .description(t!("form.preset.global.proxy-all.description"))
                .trailing(if proxy_all_attached {
                    Button::new(t!("form.preset.detach"))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .on_press(|app: &mut App| app.attach_preset(None))
                        .build(kit)
                        .key("preset-detach")
                } else {
                    Button::new(t!("form.preset.attach"))
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .on_press(|app: &mut App| {
                            app.attach_preset(Some(GLOBAL_PRESET_PROXY_ALL_ID.to_owned()))
                        })
                        .build(kit)
                        .key("preset-attach-proxy-all-btn")
                })
                .build(kit),
        );
    if app.presets.is_empty() {
        list = list.child(
            text(t!("form.preset.attach.empty"))
                .key("preset-attach-empty")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        );
    }
    let mut rows = col().key("preset-attach-rows").w_full().gap(8.0).child(
        Divider::horizontal()
            .build(kit)
            .key("preset-attach-divider"),
    );
    for preset in &app.presets {
        let attached = config.preset_id.as_deref() == Some(preset.id.as_str());
        let id = preset.id.clone();
        let verb = if attached {
            Button::new(t!("form.preset.detach"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|app: &mut App| app.attach_preset(None))
                .build(kit)
                .key("preset-detach")
        } else {
            Button::new(t!("form.preset.attach"))
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press(move |app: &mut App| app.attach_preset(Some(id.clone())))
                .build(kit)
                .key(format!("preset-attach-{}", preset.id))
        };
        // One kit row per preset, as the manager lists it: its name, the
        // usage line the manager shows for it, and Attach as the row's
        // trailing control.
        rows = rows.child(
            ListRow::new(preset.name.clone())
                .key(format!("preset-attach-row-{}", preset.id))
                .control_size(ControlSize::Small)
                .description(row_detail(preset, app.preset_attachments(&preset.id)))
                .trailing(verb)
                .build(kit),
        );
    }
    let list = list.child(rows);
    dialog(
        Dialog::new(
            "preset-attach-dialog",
            tf!("dialog.preset-attach.title", name = config.name),
        )
        .open(true)
        .description(t!("dialog.preset-attach.description"))
        .width(480.0)
        .fit()
        .on_close(|app: &mut App| app.close_attach())
        .child(
            list.w_full()
                .shrink()
                .min_h(0.0)
                .px(crate::forms::config::DIALOG_BODY_PADDING)
                .pb(crate::forms::config::DIALOG_BODY_PADDING)
                .scroll(Default::default()),
        ),
        kit,
        layer,
    );
}

/// The Move-to-group picker, from the row's More menu: one row per group the
/// library already has, the row's own marked. Choosing one moves the row
/// there; choosing its own group is a no-op the store makes cheap. With no
/// other group in the library it says where groups come from. Groups are not
/// created here: a group exists as its own record. Ungrouped is offered too,
/// as the way out of every group.
fn move_to_group(app: &App, kit: &'static Kit, layer: &mut Vec<El>) {
    let Some(config) = app.moving.as_deref().and_then(|id| app.row(id)) else {
        return;
    };
    let own = config
        .group_id
        .as_deref()
        .unwrap_or(manyproxy_core::DEFAULT_GROUP)
        .to_owned();
    let mut list = col().key("move-group-list").w_full().gap(8.0);
    if app.groups.len() <= 1 {
        list = list.child(
            text(t!("dialog.move-group.empty"))
                .key("move-group-empty")
                .font(kit.ty.ui)
                .color(kit.c.text_muted)
                .wrap(),
        );
    }
    let ungrouped = config.group_id.is_none();
    list = list.child(
        row()
            .key("move-group-row-default")
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text(t!("nav.ungrouped"))
                    .key("move-group-name")
                    .font(kit.ty.ui_medium)
                    .color(kit.c.text_base)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(if ungrouped {
                text(t!("dialog.move-group.here"))
                    .key("move-group-here")
                    .font(kit.ty.ui)
                    .color(kit.c.text_muted)
            } else {
                Button::new(t!("dialog.move-group.move"))
                    .control_size(ControlSize::Small)
                    .on_press(|app: &mut App| app.move_to_group(manyproxy_core::DEFAULT_GROUP))
                    .build(kit)
                    .key("move-group-to-default")
            }),
    );
    for group in &app.groups {
        let own = group.id == own;
        let id = group.id.clone();
        list = list.child(
            row()
                .key(format!("move-group-row-{}", group.id))
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(group.name.clone())
                        .key("move-group-name")
                        .font(kit.ty.ui_medium)
                        .color(kit.c.text_base)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(if own {
                    text(t!("dialog.move-group.here"))
                        .key("move-group-here")
                        .font(kit.ty.ui)
                        .color(kit.c.text_muted)
                } else {
                    Button::new(t!("dialog.move-group.move"))
                        .control_size(ControlSize::Small)
                        .on_press(move |app: &mut App| app.move_to_group(&id))
                        .build(kit)
                        .key(format!("move-group-to-{}", group.id))
                }),
        );
    }
    dialog(
        Dialog::new(
            "move-group-dialog",
            tf!("dialog.move-group.title", name = config.name),
        )
        .open(true)
        .description(t!("dialog.move-group.description"))
        .width(480.0)
        .on_close(|app: &mut App| app.close_move())
        .child(
            list.w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(crate::forms::config::DIALOG_BODY_PADDING)
                .scroll(Default::default()),
        ),
        kit,
        layer,
    );
}

/// The Remove preset confirm: the preset's name, how many configs still use
/// it, with Cancel on the safe answer. Nothing is removed until the answer.
fn remove_preset_confirm(name: &str, attached: usize, kit: &Kit, layer: &mut Vec<El>) {
    dialog(
        Dialog::new("remove-preset-confirm", t!("dialog.preset-remove.title"))
            .open(true)
            .description(crate::forms::preset::remove_words(name, attached))
            .fit()
            .on_close(|app: &mut App| app.confirm = None)
            .child(confirm_footer(
                kit,
                "remove-preset",
                ("remove-preset-cancel", t!("dialog.cancel")),
                (
                    "remove-preset-remove",
                    t!("dialog.remove"),
                    ButtonVariant::Danger,
                    |app: &mut App| app.confirm_remove_preset(),
                ),
            )),
        kit,
        layer,
    );
}

/// The quit confirm: what a quit stops, the serving configs by name while the
/// set is short enough to list, with Cancel on the safe answer. One dialog
/// for the close button's quit and the tray's Quit. Nothing stops until the
/// answer.
fn quit_confirm(names: &[String], kit: &Kit, layer: &mut Vec<El>) {
    let description = lifetime::quit_words(names);
    dialog(
        Dialog::new("quit-confirm", t!("dialog.quit.title"))
            .open(true)
            .description(description)
            .fit()
            .on_close(|app: &mut App| app.confirm = None)
            .child(confirm_footer(
                kit,
                "quit-confirm",
                ("quit-confirm-cancel", t!("dialog.cancel")),
                (
                    "quit-confirm-quit",
                    t!("dialog.quit.button"),
                    ButtonVariant::Danger,
                    |app: &mut App| app.confirm_quit(),
                ),
            )),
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
    if app.groups_open {
        group_manager(app, kit, layer);
    }
    if app.presets_open {
        presets(app, kit, layer);
    }
    if app.attaching.is_some() {
        preset_attach(app, kit, layer);
    }
    if app.moving.is_some() {
        move_to_group(app, kit, layer);
    }
    match &app.confirm {
        Some(Confirm::Delete { ids, names }) => delete_confirm(ids, names, kit, layer),
        Some(Confirm::ClearHealth) => clear_health_confirm(kit, layer),
        Some(Confirm::StopAll { ids, names }) => stop_all_confirm(ids, names, kit, layer),
        Some(Confirm::Quit { names }) => quit_confirm(names, kit, layer),
        Some(Confirm::RemovePreset { name, attached, .. }) => {
            remove_preset_confirm(name, *attached, kit, layer)
        }
        Some(confirm) => lan_confirm(confirm, kit, layer),
        None => {}
    }
    if !app.toasts.is_empty() {
        layer.push(app.toasts.region(kit));
    }
}
