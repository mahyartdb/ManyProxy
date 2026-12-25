//! The field and footer grammar every dialog in the crate shares.
//!
//! A visible `Field` label is not an accessible name, so a labelled control
//! carries the same words itself; a required mark is drawn and never spoken.
//! A footer commits or cancels and never both: one row, one Cancel, one button
//! that names its own effect.

use manyproxy_core::StoreError;
use rune::{col, row, text, El, TextEdit};
use rune_kit::{Button, ButtonVariant, Divider, Field, Kit, TextArea, TextInput};

use crate::forms::config::DIALOG_BODY_PADDING;
use crate::t;
use crate::tk;

/// How far a scrolling dialog body fades at its top and bottom edges. The
/// content is padded by the same amount, so its first and last items sit
/// clear of the fade.
pub(crate) const SCROLL_FADE: f32 = 12.0;

/// The accessible name for a field: its label without the required mark, so a
/// star is drawn and never spoken.
pub fn accessible_label(label: &str) -> String {
    label.trim_end_matches('*').trim_end().to_owned()
}

/// A label with its required mark, for the visible text only.
pub fn required_label(label: &str, required: bool) -> String {
    if required {
        format!("{label} *")
    } else {
        label.to_owned()
    }
}

/// A single-line field named by `label`, filling its `Field`.
pub fn labelled_input(label: &str, edit: &TextEdit) -> TextInput {
    TextInput::new(edit)
        .label(accessible_label(label))
        .width(None)
}

/// A single-line field whose value is hidden until revealed.
pub fn labelled_masked_input(label: &str, edit: &TextEdit) -> TextInput {
    labelled_input(label, edit).secure()
}

/// A multi-line field named by `label`, filling its `Field`.
pub fn labelled_textarea(label: &str, edit: &TextEdit) -> TextArea {
    TextArea::new(edit)
        .label(accessible_label(label))
        .width(None)
}

/// The control a field wraps, under one key. The kit's own controls carry
/// their accessible name and their role on the parts inside them, so this
/// wrapper adds neither: it is transparent to assistive technology, and only
/// gives a tree read, a `Tx::focus` and a test one key to find the control by.
pub fn field_control(key: impl rune::IntoMemoKey, control: El) -> El {
    row().key(key).w_full().child(control)
}

/// A `Field` around `control`, with the label and the help under it, under one
/// key.
///
/// The group is named by the label *without* its required mark, and the mark
/// is drawn as part of the visible label only: the kit's own `Field::label`
/// names the group with whatever it draws, star included, so a required field
/// built that way would speak "Name star". The label row is therefore drawn
/// here and hidden from a reader — it says what the group already says — and
/// the control carries the same unmarked name, so a reader hears the field
/// once. The kit's own prefix and suffix keep the help text under the control.
pub fn dialog_field(
    kit: &Kit,
    key: impl rune::IntoMemoKey,
    label: &str,
    required: bool,
    help: Option<&str>,
    control: El,
) -> El {
    let name = accessible_label(label);
    let field = match help {
        Some(help) => Field::new().control(control).suffix(help.to_owned()),
        None => Field::new().control(control),
    };
    col()
        .key(key)
        .role("group")
        .label(name)
        .description(help.unwrap_or_default())
        .w_full()
        .gap(8.0)
        .items_start()
        .child(
            text(required_label(label, required))
                .key("label")
                .w_full()
                .font(rune::TextStyle {
                    line_height: 16.0,
                    ..kit.ty.ui_medium
                })
                .color(kit.c.text_base)
                .a11y_hidden(),
        )
        .child(field.build(kit))
}

/// What a dialog's commit does, in the user's words. A footer never says `OK`.
pub fn footer_commit_label(dialog: &str) -> String {
    let words = match dialog {
        "add" => tk!("dialog.commit.add"),
        "edit" => tk!("dialog.commit.edit"),
        "endpoint" => tk!("dialog.commit.endpoint"),
        "import" => tk!("dialog.commit.import"),
        "export" => tk!("dialog.commit.export"),
        "subscriptions" => tk!("dialog.commit.subscriptions"),
        "preset-edit" | "subscription-edit" | "group-edit" | "settings" => {
            tk!("dialog.commit.save")
        }
        // The manager's blank draft adds the preset it describes.
        "preset-add" => tk!("dialog.commit.preset-add"),
        "bulk-move" => tk!("dialog.commit.move"),
        "group-rename" => tk!("dialog.commit.rename"),
        "logs" => tk!("dialog.commit.logs"),
        "share" => tk!("dialog.commit.share"),
        // The Advanced sheet's one button folds it shut; its edits are already
        // in the draft, so it is done, not saved.
        "config-advanced" => tk!("dialog.commit.done"),
        // A dialog that only shows something closes with one button, and that
        // button says so.
        _ => tk!("dialog.commit.close"),
    };
    crate::i18n::text(words).to_owned()
}

/// The dialog's footer: one row, Cancel then the commit, the commit named by
/// [`footer_commit_label`]. `cancel` closes without committing; `commit` runs
/// the dialog's own path, which is what decides whether it closes. A commit
/// the draft cannot honour is unavailable rather than misleading.
pub fn dialog_footer(
    kit: &Kit,
    dialog: &str,
    cancel_key: &'static str,
    commit_key: &'static str,
    committable: bool,
    cancel: impl Fn(&mut crate::App) + 'static,
    commit: impl Fn(&mut crate::App) + 'static,
) -> El {
    row()
        .key(format!("{dialog}-footer"))
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(
            Button::new(t!("dialog.cancel"))
                .variant(ButtonVariant::Ghost)
                .on_press(cancel)
                .build(kit)
                .key(cancel_key),
        )
        .child(
            Button::new(footer_commit_label(dialog))
                .variant(ButtonVariant::Submit)
                .disabled(!committable)
                .on_press(commit)
                .build(kit)
                .key(commit_key),
        )
}

/// The sheet's footer: the same row without a Cancel, where the sheet's only
/// exit is its one button. A sheet that already has a header close carries no
/// footer, so one dialog never shows two ways to say Close.
pub fn sheet_footer(
    kit: &Kit,
    dialog: &str,
    commit_key: &'static str,
    commit: impl Fn(&mut crate::App) + 'static,
) -> El {
    row()
        .key(format!("{dialog}-footer"))
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(
            Button::new(footer_commit_label(dialog))
                .variant(ButtonVariant::Submit)
                .on_press(commit)
                .build(kit)
                .key(commit_key),
        )
}

/// The footer of a dialog that has no fields of its own to validate: the same
/// row with the commit always available.
pub fn plain_dialog_footer(
    kit: &Kit,
    dialog: &str,
    cancel_key: &'static str,
    commit_key: &'static str,
    cancel: impl Fn(&mut crate::App) + 'static,
    commit: impl Fn(&mut crate::App) + 'static,
) -> El {
    dialog_footer(kit, dialog, cancel_key, commit_key, true, cancel, commit)
}

/// A bulk confirm's quoted names: one or two or three joined with `", "`, and
/// the empty string at four or more — a dialog that names a long set names the
/// count and leaves the rows out. Straight quotes, as every builder quotes.
pub fn named(count: usize, names: &[String]) -> String {
    if count >= 4 {
        return String::new();
    }
    names
        .iter()
        .take(count)
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A confirm's footer: the divider the body lacks and the safe answer with the
/// keyboard on it, then the verb. `cancel` is its (key, label); `verb` its
/// (key, label, variant) with the closure pressing it — the confirm's own
/// answer, which clears `App::confirm` first as every one of them does. The
/// cancel button carries `autofocus`, so a modal confirm never lands the
/// keyboard on the verb that acts.
pub fn confirm_footer(
    kit: &Kit,
    key: &str,
    cancel: (&'static str, &str),
    verb: (
        &'static str,
        &str,
        ButtonVariant,
        impl Fn(&mut crate::App) + 'static,
    ),
) -> El {
    let (cancel_key, cancel_label) = cancel;
    let (verb_key, verb_label, verb_variant, on_verb) = verb;
    col()
        .key(format!("{key}-footer"))
        .w_full()
        .pt(12.0)
        .child(Divider::horizontal().build(kit))
        .child(
            row()
                .key(format!("{key}-footer-row"))
                .w_full()
                .px(DIALOG_BODY_PADDING)
                .pb(DIALOG_BODY_PADDING)
                .pt(12.0)
                .gap(8.0)
                .justify_end()
                .child(
                    Button::new(cancel_label)
                        .variant(ButtonVariant::Ghost)
                        .on_press(|app: &mut crate::App| app.confirm = None)
                        .build(kit)
                        .key(cancel_key)
                        .autofocus(),
                )
                .child(
                    Button::new(verb_label)
                        .variant(verb_variant)
                        .on_press(on_verb)
                        .build(kit)
                        .key(verb_key),
                ),
        )
}

/// What a secret field's caption says: whether a value is stored and whether
/// it is showing, never the value itself.
pub fn secret_state_caption(value: &str, revealed: bool) -> String {
    if value.trim().is_empty() {
        return t!("dialog.secret.unset").to_owned();
    }
    if revealed {
        t!("dialog.secret.shown").to_owned()
    } else {
        t!("dialog.secret.stored").to_owned()
    }
}

/// The field an invalid write names, with the message to put on it. `None`
/// for a failure that belongs to no field.
pub fn field_error_target(error: &StoreError) -> Option<(&'static str, String)> {
    match error {
        StoreError::Invalid(errors) => errors
            .first()
            .map(|first| (first.field, first.message.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_stars_are_visual_only() {
        assert_eq!(accessible_label("Password *"), "Password");
        assert_eq!(accessible_label("Name*"), "Name");
        assert_eq!(
            accessible_label("Test URL (blank = global)"),
            "Test URL (blank = global)"
        );
        assert_eq!(required_label("Name", true), "Name *");
        assert_eq!(required_label("Name", false), "Name");
    }
}
