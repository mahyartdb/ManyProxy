//! The rule editor's body: a rule's action on the kit's combobox, its
//! attribute tabs as core gives them, and a typed field for each attribute
//! on the tab shown.
//!
//! Belongs: how one rule is laid out. Not here: the draft and the fold into
//! the stored rule (`crate::forms::preset`), or the dialog around it
//! (`crate::sheet`).
//!
//! The tabs are not the editor's own: `rule_attribute_tabs` says which a rule
//! has, from the rule as the draft stands, so a rule that matches nothing
//! shows Action alone and a rule that matches a source shows Source beside it.
//! Every tab is shown while a draft does not make a rule yet, so nothing the
//! user typed is hidden behind a refusal.

use rune::{col, row, text, El};
use rune_kit::{Button, ButtonVariant, Combobox, ComboboxOption, Kit, SegmentedControl, Switch};

use super::preset::{action_choices, Kind};
use crate::dialog::{dialog_field, field_control, labelled_input, labelled_textarea};
use crate::t;
use crate::tf;

/// The action picker's key, as the kit's `Combobox` takes it: its popover,
/// and the stem of its pressable field (`rule-action-value`). A test finds
/// the control by its role and name, not by this key.
pub const ACTION: &str = "rule-action";
/// The attribute tabs' element key.
pub const TABS: &str = "rule-tabs";

/// The action choices as the combobox lists them: ids and labels are the
/// action itself, so what is chosen is what the rule stores.
pub fn action_options() -> Vec<ComboboxOption> {
    action_choices()
        .into_iter()
        .map(|action| ComboboxOption::new(action_option(action), action))
        .collect()
}

/// The option id `action` stands on.
pub fn action_option(action: &str) -> String {
    format!("action-option-{action}")
}

/// The option's action, back from its id.
pub fn action_of(option: &str) -> String {
    option.trim_start_matches("action-option-").to_owned()
}

/// The rule editor's body: the tabs, the tab shown, and the refusal the last
/// Save met. The draft lives on `App` whether or not the editor is open, so
/// every accessor below is total.
pub fn element(draft: &super::preset::RuleDraft, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    let tabs = draft.tabs();
    let shown = tabs
        .get(draft.tab)
        .copied()
        .unwrap_or(t!("rules.tab.action"));
    let strip = SegmentedControl::new(tabs, tabs.iter().position(|tab| *tab == shown))
        .key(TABS)
        .label(t!("rules.attributes"))
        .fit()
        .as_tabs()
        .on_pick(|app: &mut crate::App, index: usize, _| {
            app.rule_draft.tab = index;
            app.rule_draft.touch();
        })
        .build(kit);
    let body = match shown {
        tab if tab == t!("rules.tab.action") => action_tab(draft, kit, layer),
        tab => attribute_tab(draft, tab, kit),
    };
    let mut editor = col()
        .key("rule-draft")
        .w_full()
        .gap(12.0)
        .child(strip)
        .child(body);
    if let Some(error) = &draft.error {
        editor = editor.child(
            text(tf!("rules.save-failed", error = error))
                .key("rule-failure")
                .role("status")
                .font(kit.ty.ui)
                .color(crate::palette::tones(kit.dark).failed_text[0])
                .wrap(),
        );
    }
    editor
}

/// The Action tab: the action, and the rule's name.
fn action_tab(draft: &super::preset::RuleDraft, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    let unknown = !action_choices().contains(&draft.action.as_str());
    let picker = Combobox::new(
        ACTION,
        &draft.action_picker,
        &action_options(),
        |app: &mut crate::App| &mut app.rule_draft.action_picker,
    )
    .label(t!("rules.tab.action"))
    .current(Some(&action_option(&draft.action)))
    .placeholder(t!("rules.action.choose"))
    .search_placeholder(t!("rules.action.search"))
    .width(crate::forms::config::DIALOG_WIDTH - crate::forms::config::DIALOG_BODY_PADDING * 2.0)
    .on_choose(|app: &mut crate::App, id: &str, _| {
        app.rule_draft.action = action_of(id);
        app.rule_draft.touch();
    })
    .build(kit, layer);
    col()
        .key("rule-tab-action")
        .role("tabpanel")
        .w_full()
        .gap(12.0)
        .child(dialog_field(
            kit,
            "rule-field-action",
            t!("rules.tab.action"),
            true,
            Some(if unknown {
                t!("rules.action.unknown")
            } else {
                t!("rules.action.help")
            }),
            picker,
        ))
        .child(dialog_field(
            kit,
            "rule-field-name",
            t!("form.preset.name.label"),
            false,
            Some(t!("rules.name.help")),
            field_control(
                "rule-name",
                labelled_input(t!("form.preset.name.label"), &draft.name)
                    .placeholder(t!("rules.name.placeholder"))
                    .on_edit(|app: &mut crate::App| &mut app.rule_draft.name)
                    .on_change(|app: &mut crate::App, _| app.rule_draft.touch())
                    .build(kit),
            ),
        ))
}

/// One attribute tab: a typed field for each of the draft's fields that core
/// files under it.
fn attribute_tab(draft: &super::preset::RuleDraft, tab: &str, kit: &'static Kit) -> El {
    let mut body = col()
        .key(format!("rule-tab-{}", tab_key(tab)))
        .role("tabpanel")
        .w_full()
        .gap(12.0);
    for field in draft.fields_on(tab) {
        body = body.child(attribute_field(field, kit));
    }
    body
}

/// One attribute's field, by the shape its value takes.
fn attribute_field(field: &super::preset::RuleField, kit: &'static Kit) -> El {
    let attribute = field.attribute;
    let key = attribute.key;
    // The field's place in the draft, which the draft keeps valid for the
    // field's life: the control is bound to it directly.
    let index = field.index;
    let help = match attribute.kind {
        Kind::List => t!("rules.help.list"),
        Kind::Text => t!("rules.help.text"),
        Kind::Flag => t!("rules.help.flag"),
    };
    match attribute.kind {
        Kind::Flag => Switch::new(field.flag)
            .label(attribute.label())
            .description(help)
            .on_toggle(move |app: &mut crate::App| {
                app.rule_draft.fields[index].flag = !app.rule_draft.fields[index].flag;
                app.rule_draft.touch();
            })
            .build(kit)
            .key(field_control_key(key)),
        Kind::List => dialog_field(
            kit,
            field_key(key),
            attribute.label(),
            false,
            Some(help),
            field_control(
                field_control_key(key),
                labelled_textarea(attribute.label(), &field.value)
                    .placeholder(attribute.hint())
                    .rows(2)
                    .auto_grow(2, 6)
                    .on_edit(move |app: &mut crate::App| &mut app.rule_draft.fields[index].value)
                    .on_change(|app: &mut crate::App, _| app.rule_draft.touch())
                    .build(kit),
            ),
        ),
        Kind::Text => dialog_field(
            kit,
            field_key(key),
            attribute.label(),
            false,
            Some(help),
            field_control(
                field_control_key(key),
                labelled_input(attribute.label(), &field.value)
                    .placeholder(attribute.hint())
                    .on_edit(move |app: &mut crate::App| &mut app.rule_draft.fields[index].value)
                    .on_change(|app: &mut crate::App, _| app.rule_draft.touch())
                    .build(kit),
            ),
        ),
    }
}

/// The `Field` group's key for an attribute: `source_ip_cidr` is
/// `rule-field-source-ip-cidr`, so a test and a reader find each field by the
/// attribute it edits.
fn field_key(key: &str) -> String {
    format!("rule-field-{}", key.replace('_', "-"))
}

/// The control's key for an attribute, beside the `Field` key.
fn field_control_key(key: &str) -> String {
    format!("rule-{}", key.replace('_', "-"))
}

/// A tab's name as an element key reads: `Rule set` is `rule-set`.
fn tab_key(tab: &str) -> String {
    tab.to_lowercase().replace(' ', "-")
}

/// The rule editor's footer: the draft is saved into the preset's draft, or
/// dropped. The Save is a plain button: nothing reaches the store here.
pub fn footer(kit: &'static Kit) -> El {
    row()
        .key("rule-editor-footer")
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(
            Button::new(t!("dialog.cancel"))
                .variant(ButtonVariant::Ghost)
                .on_press(|app: &mut crate::App| app.close_rule_editor())
                .build(kit)
                .key("rule-cancel"),
        )
        .child(
            Button::new(t!("rules.save"))
                .variant(ButtonVariant::Submit)
                .on_press(|app: &mut crate::App| {
                    app.save_rule();
                })
                .build(kit)
                .key("rule-save"),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every attribute has its own `Field` key: two fields never answer to
    /// one key, so a test finds each by the attribute it edits.
    #[test]
    fn every_attribute_has_its_own_field_key() {
        let mut seen = std::collections::BTreeSet::new();
        for attribute in super::super::preset::ATTRIBUTES {
            assert!(
                seen.insert(field_key(attribute.key)),
                "{} answers to a key another attribute has",
                attribute.key
            );
        }
    }

    /// The action options are core's list, in core's order.
    #[test]
    fn action_options_are_cores_actions() {
        let options = action_options();
        let actions = action_choices();
        assert_eq!(options.len(), actions.len());
        for (option, action) in options.iter().zip(&actions) {
            assert_eq!(option.label, *action);
            assert_eq!(action_of(&option.id), *action);
        }
    }
}
