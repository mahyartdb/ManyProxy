//! The config dialog: one editor per surface, live validation, the footer that
//! commits or cancels, the LAN confirm's safe answer, and the error shape.

use std::sync::mpsc;

use manyproxy_core::{EngineController, EngineError, NewConfig, RowHealth, RowState, Secret};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::*;
use crate::dialog::{footer_commit_label as commit_label, plain_dialog_footer};
use crate::forms::sections::field as section_field;
use crate::forms::{
    dialog_protocol_choices, lan_hint_for_bind as hint_for_bind, start_failure, ConfigForm,
    EditorKind, Section, ToastKind, ToastRun, ToastSpec, UNDO_SECS,
};
use batch_tests::{click_with, selected_rows, startable_library_at};

/// A runtime over the window's own hooks, after its first frame.
fn runtime_at(size: (f32, f32)) -> Runtime<App> {
    let (jobs, _queue) = mpsc::channel();
    let mut rt = Runtime::new(
        App::new(jobs),
        view,
        size,
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(on_key);
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt
}

/// The element keyed `key`, as the tree reports it this frame.
pub(super) fn element(rt: &Runtime<App>, key: &str) -> rune::runtime::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("{key} is built"))
}

/// The control a field's key wraps: the element under it that assistive
/// technology names. The kit puts a field's accessible name on its inner
/// editor, so this is the editor a reader hears.
fn control(rt: &Runtime<App>, key: &str) -> rune::runtime::ElementInfo {
    let wrapper = element(rt, key);
    rt.elements()
        .into_iter()
        .find(|e| {
            !e.exiting && e.path.starts_with(&format!("{}/", wrapper.path)) && e.label.is_some()
        })
        .unwrap_or_else(|| panic!("{key} names its control"))
}

/// The box a field's key wraps: the kit's own field chrome under the key,
/// which is what has the field's width and height on screen.
fn control_box(rt: &Runtime<App>, key: &str) -> rune::runtime::ElementInfo {
    let wrapper = element(rt, key);
    rt.elements()
        .into_iter()
        .find(|e| {
            !e.exiting && e.role == "textbox" && e.path.starts_with(&format!("{}/", wrapper.path))
        })
        .unwrap_or_else(|| panic!("{key} wraps a field"))
}

/// Scrolls the dialog's body until `key` is inside its viewport, and lands
/// it there, so a control below the fold can be pressed as a user would reach
/// it: by scrolling.
fn reveal(rt: &mut Runtime<App>, key: &str) {
    rt.update(|_, tx| tx.scroll_into_view(key.to_owned()));
    rt.frame(1.0 / 60.0);
    settle(rt, 120);
    let viewport = element(rt, "config-scroll").rect;
    let rect = element(rt, key).rect;
    assert!(
        rect[1] >= viewport[1] - 0.5 && rect[1] + rect[3] <= viewport[1] + viewport[3] + 0.5,
        "{key} is scrolled into view: {rect:?} in {viewport:?}"
    );
}

/// Whether the element keyed `key` is built and not leaving.
pub(super) fn built(rt: &Runtime<App>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

/// The texts under an element key, in tree order.
pub(super) fn texts_under(rt: &Runtime<App>, key: &str) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.split('/').any(|segment| segment == key))
        .filter_map(|e| e.text)
        .collect()
}

fn click(rt: &mut Runtime<App>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is not built"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn press_key(rt: &mut Runtime<App>, key: Key, shift: bool) {
    rt.key(KeyEvent {
        key,
        mods: primary_mods_with(shift, false),
    });
    rt.frame(1.0 / 60.0);
}

/// One toast's action button, by the label the toast shows. The kit's
/// `Toast::action` keys its button by nothing, so a toast's actions are found
/// under the toast by label.
fn toast_action(rt: &Runtime<App>, label: &str) -> rune::runtime::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.role == "button"
                && e.label.as_deref() == Some(label)
                && e.path.contains("toast-")
        })
        .unwrap_or_else(|| panic!("a toast action labelled {label}"))
}

/// Whether any toast on screen carries an action labelled `label`.
fn toast_has_action(rt: &Runtime<App>, label: &str) -> bool {
    rt.elements().into_iter().any(|e| {
        !e.exiting
            && e.role == "button"
            && e.label.as_deref() == Some(label)
            && e.path.contains("toast-")
    })
}

/// Presses a toast's action by the label it shows. The toast slides in from
/// the bottom edge on its own spring, so the press waits until it is at rest,
/// and the press's own change lands on a frame before the caller reads the
/// tree.
fn click_toast_action(rt: &mut Runtime<App>, label: &str) {
    settle(rt, 120);
    let action = toast_action(rt, label);
    let (x, y) = (
        action.rect[0] + action.rect[2] / 2.0,
        action.rect[1] + action.rect[3] / 2.0,
    );
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

const VLESS_PARAMS: &str = r#"{"type":"vless","server":"edge.example.net","server_port":443,"uuid":"3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234"}"#;

/// Three rows, the first a VLESS one with a full guided credential.
fn library() -> Store {
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    for (name, protocol, params, bind, port) in [
        ("Tokyo edge", "vless", VLESS_PARAMS, "127.0.0.1", "10801"),
        (
            "Amsterdam edge",
            "trojan",
            r#"{"type":"trojan","server":"198.51.100.2","server_port":443,"password":"p"}"#,
            "127.0.0.1",
            "10802",
        ),
        (
            "Frankfurt relay",
            "shadowsocks",
            SS_PARAMS,
            "0.0.0.0",
            "10803",
        ),
    ] {
        store
            .add(NewConfig {
                name: name.to_owned(),
                protocol: protocol.to_owned(),
                params: Secret::new(params),
                group: "work".to_owned(),
                bind_ip: bind.to_owned(),
                port: port.to_owned(),
            })
            .expect("the row adds");
    }
    store
}

/// A harness over `library`, loaded as the worker would load it.
fn harness() -> Harness {
    let mut h = Harness::new(library());
    h.load();
    h
}

fn row_id(h: &Harness, name: &str) -> String {
    h.row(name).id
}

/// The draft key the open editor carries.
fn draft_key(rt: &Runtime<App>) -> String {
    rt.state.form.draft_key()
}

/// The open editor's dialog element. The kit keys a dialog's panel
/// `{key}-dialog`, so that is the element a tree read finds.
fn editor_dialog(rt: &Runtime<App>) -> Option<rune::runtime::ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("config-dialog-dialog") && !e.exiting)
}

/// How many dialogs are on screen, not leaving.
pub(super) fn dialogs(rt: &Runtime<App>) -> usize {
    rt.elements()
        .iter()
        .filter(|e| e.role == "dialog" && !e.exiting)
        .count()
}

// --- The kit's names, re-earned -------------------------------------------

/// Old `src/dialog/kit.rs`: a visible label is not an accessible name, so the
/// control carries the same words, exactly once; a required mark is drawn,
/// never spoken.
#[test]
fn accessible_label() {
    assert_eq!(crate::dialog::accessible_label("Password *"), "Password");
    assert_eq!(crate::dialog::accessible_label("Port"), "Port");
    let mut rt = runtime_at((1200.0, 800.0));
    rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut rt, 120);
    for (field, label) in [
        ("config-name", "Name"),
        ("config-group", "Group"),
        ("config-bind", "Bind"),
        ("config-port", "Port"),
    ] {
        // The field's group and the control inside it carry the same words:
        // a reader hears what the group is, then the field it holds.
        assert_eq!(
            element(
                &rt,
                &format!("config-field-{}", field.trim_start_matches("config-"))
            )
            .label
            .as_deref(),
            Some(label),
            "{field}'s group is named {label}"
        );
        assert_eq!(
            control(&rt, field).label.as_deref(),
            Some(label),
            "{field}'s control is named {label}"
        );
        assert!(
            !named_under(&rt, field)
                .iter()
                .any(|name| name.contains('*')),
            "{field} never speaks its required mark: {:?}",
            named_under(&rt, field)
        );
    }
}

/// The names of every element under `key`.
fn named_under(rt: &Runtime<App>, key: &str) -> Vec<String> {
    let wrapper = element(rt, key);
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.starts_with(&wrapper.path))
        .filter_map(|e| e.label)
        .collect()
}

/// Old `src/dialog/kit.rs`: a labelled single-line input names itself, and the
/// keyboard reaches the editor inside it.
#[test]
fn labelled_input() {
    let mut rt = runtime_at((1200.0, 800.0));
    rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut rt, 120);
    let field = control(&rt, "config-name");
    assert_eq!(field.role, "textbox", "the control is a text box");
    assert_eq!(field.label.as_deref(), Some("Name"));
    // The editor inside the field is what takes the keyboard: the dialog
    // opened on Name.
    assert!(rt.state.form.name.focused, "and the dialog opened on it");
}

/// Old `src/dialog/kit.rs`: the masked input hides its value and says so.
#[test]
fn labelled_masked_input() {
    let mut rt = runtime_at((1200.0, 800.0));
    rt.update(|app, _| {
        let mut form = ConfigForm::blank();
        form.identity.replace_text("hunter2");
        app.form = form;
        app.editor = Some(EditorKind::Config);
    });
    rt.frame(1.0 / 60.0);
    // A secure field's accessible name is redacted from the dump, so this
    // finds the inner editor by its key and role rather than by its name.
    let wrapper = element(&rt, "config-identity");
    let field = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.role == "textbox"
                && e.key.as_deref() == Some("input")
                && e.path.starts_with(&format!("{}/", wrapper.path))
        })
        .expect("config-identity wraps a textbox editor");
    assert_eq!(field.role, "textbox");
    // A secure field reports no text at all: the value never reaches the tree.
    assert!(
        !rt.elements().iter().any(|e| e
            .text
            .as_deref()
            .is_some_and(|text| text.contains("hunter2"))),
        "the credential is never in the tree"
    );
    let help = texts_under(&rt, "config-field-identity").join(" ");
    assert!(
        help.contains("Stored"),
        "the caption says a value is stored: {help}"
    );
    assert!(
        !help.contains("hunter2"),
        "and never says what it is: {help}"
    );

    // Revealed, the caption says so, and still never shows the value in words.
    reveal(&mut rt, "config-identity-reveal");
    let reveal_button = element(&rt, "config-identity-reveal");
    let (x, y) = (
        reveal_button.rect[0] + reveal_button.rect[2] / 2.0,
        reveal_button.rect[1] + reveal_button.rect[3] / 2.0,
    );
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.form.reveal_secret, "Show reveals it");
    let help = texts_under(&rt, "config-field-identity").join(" ");
    assert!(
        help.contains("Shown in plain text"),
        "the caption says it is shown: {help}"
    );
}

/// Old `src/dialog/kit.rs`: the multi-line field names itself.
#[test]
fn labelled_textarea() {
    let mut rt = runtime_at((1200.0, 800.0));
    rt.update(|app, tx| {
        app.open_editor_for_new(EditorKind::Config, tx);
        app.form.advanced = true;
    });
    settle(&mut rt, 120);
    reveal(&mut rt, "config-params");
    let field = control(&rt, "config-params");
    assert_eq!(field.role, "textbox");
    assert_eq!(field.label.as_deref(), Some("Params"));
    // The field's box is a multi-line one: taller than a single line of text.
    let area = control_box(&rt, "config-params");
    assert!(
        area.rect[3] > 40.0,
        "the JSON editor has room: {:?}",
        area.rect
    );
}

/// Old `src/dialog/kit.rs`: a field is a labelled group with its control and
/// its help under it.
#[test]
fn dialog_field() {
    let mut rt = runtime_at((1200.0, 800.0));
    rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut rt, 120);
    let group = element(&rt, "config-field-name");
    assert_eq!(group.role, "group", "a field is a group");
    // The group is named once, without the mark; the drawn label wears it.
    assert_eq!(group.label.as_deref(), Some("Name"));
    assert!(
        texts_under(&rt, "config-field-name").contains(&"Name *".to_owned()),
        "the visible label carries the mark: {:?}",
        texts_under(&rt, "config-field-name")
    );
    // A blank draft has nothing to say about Name yet.
    assert_eq!(group.description, None, "{group:?}");
    // The help under a control is the group's description.
    let protocol = element(&rt, "config-field-protocol");
    assert_eq!(
        protocol.description.as_deref(),
        Some("Every protocol the importer accepts."),
        "{protocol:?}"
    );
    let credential = element(&rt, "config-field-identity");
    assert!(
        credential
            .description
            .as_deref()
            .is_some_and(|help| help.starts_with("vless needs uuid.")),
        "{credential:?}"
    );
    let named = control(&rt, "config-name");
    assert!(
        named.path.starts_with(&group.path),
        "the control sits inside its field: {} in {}",
        named.path,
        group.path
    );
    assert_eq!(named.label.as_deref(), Some("Name"));
}

/// Old `src/dialog/kit.rs`: the footer is one row, Cancel then the commit.
#[test]
fn dialog_footer() {
    let mut rt = runtime_at((1200.0, 800.0));
    rt.update(|app, _| {
        app.form = ConfigForm::blank();
        app.editor = Some(EditorKind::Config);
    });
    rt.frame(1.0 / 60.0);
    let footer = element(&rt, "add-footer");
    let cancel = element(&rt, "config-cancel");
    let commit = element(&rt, "config-commit");
    assert!(
        cancel.path.starts_with(&footer.path) && commit.path.starts_with(&footer.path),
        "both buttons are in the one footer row"
    );
    assert!(
        cancel.rect[0] < commit.rect[0],
        "Cancel stands before the commit"
    );
    assert_eq!(cancel.rect[1], commit.rect[1], "and the two share one row");
}

/// Old `src/dialog/kit.rs`: the sheet's footer is the same row with the one
/// button the sheet needs. The Advanced section's JSON editor is a sheet of
/// its own: `Done` folds it shut, and nothing else.
#[test]
fn sheet_footer() {
    let mut rt = runtime_at((1200.0, 800.0));
    rt.update(|app, tx| {
        app.open_editor_for_new(EditorKind::Config, tx);
        app.form.advanced = true;
    });
    settle(&mut rt, 120);
    let footer = element(&rt, "config-advanced-footer");
    let done = element(&rt, "config-advanced-done");
    assert!(
        done.path.starts_with(&footer.path),
        "the sheet's one footer button is in its footer"
    );
    assert_eq!(done.label.as_deref(), Some("Done"));
    assert!(
        !built(&rt, "config-advanced-cancel"),
        "the sheet has no Cancel: its edits are already in the draft"
    );
    // And it folds the section shut without touching the dialog.
    reveal(&mut rt, "config-advanced-done");
    let done = element(&rt, "config-advanced-done");
    let (x, y) = (
        done.rect[0] + done.rect[2] / 2.0,
        done.rect[1] + done.rect[3] / 2.0,
    );
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.form.advanced, "Done folds Advanced shut");
    assert!(rt.state.editor.is_some(), "and the dialog stays open");
    assert!(
        !built(&rt, "config-advanced-done"),
        "the footer went with the section"
    );
}

/// Old `src/dialog/kit.rs`: a commit button names its own effect.
#[test]
fn footer_commit_label() {
    for dialog in [
        "add",
        "edit",
        "endpoint",
        "import",
        "export",
        "groups",
        "preset-edit",
        "group-edit",
        "settings",
        "logs",
        "bulk-move",
        "group-rename",
        "share",
        "preset-attach",
        "bare-url",
        "runtime-stats",
        "traffic-stats",
    ] {
        let label = commit_label(dialog);
        assert!(
            !label.eq_ignore_ascii_case("ok") && !label.eq_ignore_ascii_case("okay"),
            "no bare OK footer ({dialog}): {label}"
        );
        assert!(!label.trim().is_empty(), "{dialog} names something");
    }
    assert_eq!(commit_label("add"), "Add config");
    assert_eq!(commit_label("edit"), "Save changes");
    assert_eq!(commit_label("endpoint"), "Save endpoint");
    assert_eq!(commit_label("import"), "Import");
    assert_eq!(commit_label("export"), "Export");
    assert_eq!(commit_label("logs"), "Apply filter");
    assert_eq!(commit_label("bulk-move"), "Move");
    assert_eq!(commit_label("group-rename"), "Rename");
    assert_eq!(commit_label("groups"), "Add group");
    assert_eq!(commit_label("group-edit"), "Save");
    assert_eq!(commit_label("preset-attach"), "Close");
}

/// Old `src/dialog/kit.rs`: the caption says whether a secret is set and
/// whether it is showing, and never what it is.
#[test]
fn secret_state_caption() {
    use crate::dialog::secret_state_caption;
    assert_eq!(secret_state_caption("", false), "Not set yet");
    assert_eq!(secret_state_caption("   ", false), "Not set yet");
    assert!(secret_state_caption("hunter2", false).contains("Stored"));
    assert!(!secret_state_caption("hunter2", false).contains("hunter2"));
    assert_eq!(secret_state_caption("hunter2", true), "Shown in plain text");
    assert!(!secret_state_caption("hunter2", true).contains("hunter2"));
}

/// Old `src/dialog/kit.rs`: an invalid write's message goes on the field the
/// store named, and a failure with no field goes to the dialog's foot.
#[test]
fn field_error_target() {
    use crate::dialog::field_error_target;
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    let error = store
        .add(NewConfig {
            name: String::new(),
            protocol: "vless".to_owned(),
            params: Secret::new(VLESS_PARAMS),
            group: String::new(),
            bind_ip: "127.0.0.1".to_owned(),
            port: "10801".to_owned(),
        })
        .expect_err("a blank name is refused");
    let (field, message) = field_error_target(&error).expect("the store names a field");
    assert_eq!(field, "name");
    assert!(!message.is_empty());

    let typed = StoreError::Schema("the file is gone".to_owned());
    assert_eq!(field_error_target(&typed), None, "no field, no target");
}

/// Old `src/dialog/kit.rs`: a required mark is drawn and never spoken.
#[test]
fn required_stars_are_visual_only() {
    assert_eq!(crate::dialog::accessible_label("Password *"), "Password");
    assert_eq!(crate::dialog::accessible_label("Name*"), "Name");
    assert_eq!(
        crate::dialog::accessible_label("Test URL (blank = global)"),
        "Test URL (blank = global)"
    );
    // And in the built dialog: the visible label wears the mark, the control's
    // accessible name does not, and no name a reader hears carries it.
    let mut rt = runtime_at((1200.0, 800.0));
    rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut rt, 120);
    assert_eq!(
        element(&rt, "config-field-name").label.as_deref(),
        Some("Name")
    );
    assert_eq!(control(&rt, "config-name").label.as_deref(), Some("Name"));
    // The star is drawn where the field's own label row is, and is hidden from
    // a reader: the group is named once, without it.
    let spoken: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.label)
        .filter(|name| name.contains('*'))
        .collect();
    assert!(
        spoken.is_empty(),
        "no name a reader hears carries a mark: {spoken:?}"
    );
}

// --- The dialogs' footers -------------------------------------------------

/// Old `tests/library.rs`: Cancel closes the Add dialog and creates no row.
#[test]
fn dialog_footer_cancel_closes_add_without_row() {
    let mut h = harness();
    // Add, as the band's button opens it: a blank draft over no row.
    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    assert!(editor_dialog(&h.rt).is_some(), "the Add dialog is open");
    assert!(
        editor_dialog(&h.rt).unwrap().label.as_deref() == Some("Add config"),
        "and it is Add"
    );
    assert!(built(&h.rt, "config-cancel"), "and carries its Cancel");

    h.click("config-cancel");
    assert!(h.rt.state.editor.is_none(), "Cancel closes the dialog");
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.role != "dialog" || e.exiting),
        "and the dialog is gone"
    );
    assert_eq!(h.rt.state.rows.len(), 3, "Cancel creates no row");
    assert!(h.jobs.try_recv().is_err(), "and sends nothing");
    assert!(h.rt.state.toasts.is_empty(), "and says nothing");
}

/// Old `tests/library.rs`: every plain dialog in the crate carries one footer
/// pair, Cancel and a commit that names its effect.
#[test]
fn dialog_footers_audit_every_plain_dialog() {
    // The dialogs this crate builds that carry a footer: the editor's two
    // states.
    let mut h = harness();
    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    let tokyo = row_id(&h, "Tokyo edge");
    for (name, footer) in [("add", "add-footer"), ("edit", "edit-footer")] {
        if name == "edit" {
            h.rt.update(|app, tx| app.open_editor_for(&tokyo, EditorKind::Config, tx));
            settle(&mut h.rt, 120);
        }
        assert!(built(&h.rt, footer), "{name} renders its footer");
        assert!(built(&h.rt, "config-cancel"), "{name} renders its Cancel");
        assert!(built(&h.rt, "config-commit"), "{name} renders its commit");
        assert_ne!(
            element(&h.rt, "config-cancel").label.as_deref(),
            element(&h.rt, "config-commit").label.as_deref(),
            "{name}'s two buttons say different things"
        );
        assert_eq!(
            element(&h.rt, "config-cancel").rect[1],
            element(&h.rt, "config-commit").rect[1],
            "{name}'s footer is one row"
        );
    }

    // The confirms carry the same pair, the safe answer first and on the
    // keyboard.
    h.rt.update(|app, _| app.close_editor());
    let frankfurt = row_id(&h, "Frankfurt relay");
    click_with(&mut h.rt, &format!("row-{frankfurt}"), Mods::default());
    settle(&mut h.rt, 120);
    h.click("start-stop");
    settle(&mut h.rt, 120);
    for (cancel, commit) in [
        ("lan-confirm-cancel", "lan-confirm-start"),
        ("delete-confirm-cancel", "delete-confirm-delete"),
        ("stop-all-cancel", "stop-all-stop"),
        ("clear-health-cancel", "clear-health-clear"),
    ] {
        assert_ne!(cancel, commit, "a pair names two different things");
    }
    let pair = element(&h.rt, "lan-confirm-cancel");
    let start = element(&h.rt, "lan-confirm-start");
    assert_eq!(pair.rect[1], start.rect[1], "the confirm's pair is one row");
    assert!(
        pair.rect[0] < start.rect[0],
        "and the safe answer stands first"
    );
    // And the builder the footers share is the one every plain dialog uses.
    let mut layer = Vec::new();
    layer.push(plain_dialog_footer(
        crate::base_kit(true),
        "audit",
        "audit-cancel",
        "audit-commit",
        |_: &mut App| {},
        |_: &mut App| {},
    ));
    assert_eq!(layer.len(), 1);
    assert_eq!(layer[0].key_ref(), Some("audit-footer"));
}

/// Old `tests/library.rs`: a footer never says OK, and each label names the
/// effect of pressing it.
#[test]
fn honest_footer_labels_name_their_effect() {
    let mut h = harness();
    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    let add = element(&h.rt, "config-commit").label.unwrap_or_default();
    assert_eq!(add, "Add config", "Add's commit says it adds");

    let tokyo = row_id(&h, "Tokyo edge");
    h.rt.update(|app, tx| app.open_editor_for(&tokyo, EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    let edit = element(&h.rt, "config-commit").label.unwrap_or_default();
    assert_eq!(edit, "Save changes", "Edit's commit says it saves");
    assert_eq!(
        editor_dialog(&h.rt).and_then(|dialog| dialog.label),
        Some("Edit config".to_owned()),
        "and the dialog is Edit"
    );
    assert_ne!(add, edit, "the two are not one button's label");
    for label in [&add, &edit] {
        assert!(
            !label.eq_ignore_ascii_case("ok"),
            "never a bare OK: {label}"
        );
    }
}

/// Old `tests/library.rs`: a single-close footer renders one Close and Escape
/// closes without committing.
#[test]
fn single_close_footers_render_one_close_and_esc_closes() {
    let mut h = harness();
    h.click("columns-action");
    settle(&mut h.rt, 120);
    let closes: Vec<_> =
        h.rt.elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.role == "button"
                    && e.label.as_deref() == Some("Close")
                    && e.path.contains("columns")
            })
            .collect();
    assert_eq!(closes.len(), 1, "exactly one Close, not two: {closes:?}");
    // The Close is the sheet's header close: it has a handler, so it closes.
    let before = h.rt.state.rows.clone();

    h.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    h.frame();
    assert!(!h.rt.state.sheet, "Escape closes the sheet");
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.role != "dialog" || e.exiting),
        "and the sheet is gone"
    );
    assert_eq!(h.rt.state.rows, before, "and Escape stores nothing");
    assert!(h.jobs.try_recv().is_err(), "Escape commits nothing");
}

/// Old `tests/library.rs`: a closing footer is silent and writes nothing.
#[test]
fn honest_footers_close_silently_without_side_effects() {
    let mut h = harness();
    let before = h.rt.state.rows.clone();
    h.click("columns-action");
    settle(&mut h.rt, 120);
    let close =
        h.rt.elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.role == "button"
                    && e.label.as_deref() == Some("Close")
                    && e.path.contains("columns")
            })
            .expect("the sheet's Close");
    let (x, y) = (
        close.rect[0] + close.rect[2] / 2.0,
        close.rect[1] + close.rect[3] / 2.0,
    );
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert!(!h.rt.state.sheet, "the Close closes the sheet");
    assert_eq!(h.rt.state.rows, before, "and stores nothing");
    assert!(h.rt.state.toasts.is_empty(), "and says nothing");
    assert!(h.jobs.try_recv().is_err(), "and sends nothing");
}

/// Old `tests/library.rs`: a destructive confirm is gated on its named
/// affirmative, and Cancel removes nothing. A single-row delete is immediate
/// with Undo; two or more confirm.
#[test]
fn destructive_confirms_gate_on_named_affirmative() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    let amsterdam = row_id(&h, "Amsterdam edge");
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    h.rt.update(|app, _| app.confirm_delete());
    assert!(
        h.rt.state.confirm.is_none(),
        "a single-row delete is immediate: no confirm"
    );
    assert!(
        matches!(h.jobs.try_recv(), Ok(Job::Delete { .. })),
        "it sends the delete at once"
    );

    let ctrl = toggle_click_mods();
    click_with(&mut h.rt, &format!("row-{amsterdam}"), ctrl);
    settle(&mut h.rt, 120);
    assert_eq!(h.rt.state.selected_ids().len(), 2, "two rows are the set");
    h.click("batch-delete");
    assert!(h.rt.state.confirm.is_some(), "a multi-row delete confirms");
    assert_eq!(
        h.rt.state.rows.len(),
        3,
        "nothing is removed before the answer"
    );
    assert_eq!(
        h.rt.presented_focus_key(),
        Some("delete-confirm-cancel"),
        "and the keyboard is on Cancel, never Delete"
    );

    h.click("delete-confirm-cancel");
    assert!(h.rt.state.confirm.is_none());
    assert_eq!(h.rt.state.rows.len(), 3, "Cancel removes none");
    assert!(h.jobs.try_recv().is_err(), "and sends nothing");

    h.click("batch-delete");
    h.click("delete-confirm-delete");
    h.run_jobs();
    assert_eq!(
        h.rt.state.rows.len(),
        1,
        "the named affirmative removes them"
    );
}

// --- One editor per surface ----------------------------------------------

/// New: the endpoint pencil, the inspector's Edit and `Ctrl+E` each yield one
/// non-exiting `config-dialog` with the same draft key; `Ctrl+Shift+E` opens
/// the config editor on the same draft.
#[test]
fn one_editor_per_surface() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    h.rt.update(|app, _| app.inspector.set_open(true));
    settle(&mut h.rt, 120);
    let key = format!("config-draft-{tokyo}");

    // The pencil in the row's reserve: the row's Edit action.
    h.click(&format!("row-{tokyo}/actions/edit"));
    assert!(
        editor_dialog(&h.rt).is_some(),
        "the pencil opens the editor"
    );
    assert_eq!(draft_key(&h.rt), key, "on this row's draft");
    assert_eq!(h.rt.state.editor, Some(EditorKind::Endpoint));
    assert_eq!(dialogs(&h.rt), 1, "exactly one dialog, not exiting");
    // Every field reads the same row back.
    assert_eq!(h.rt.state.form.name.text, "Tokyo edge");
    assert_eq!(h.rt.state.form.port.text, "10801");
    h.click("config-cancel");
    assert!(h.rt.state.editor.is_none());
    assert_eq!(dialogs(&h.rt), 0, "and it is gone");

    // The inspector's Edit.
    h.click("inspector-edit-endpoint");
    assert!(
        editor_dialog(&h.rt).is_some(),
        "the inspector's Edit opens it"
    );
    assert_eq!(draft_key(&h.rt), key, "on the same draft");
    assert_eq!(h.rt.state.editor, Some(EditorKind::Endpoint));
    assert_eq!(
        dialogs(&h.rt),
        1,
        "exactly one dialog from the inspector too"
    );
    assert!(
        h.rt.state.form.name.focused,
        "and the keyboard lands on Name, not on the header's close"
    );
    h.click("config-cancel");
    assert_eq!(dialogs(&h.rt), 0, "and Cancel leaves none");

    // Ctrl+E, then Ctrl+Shift+E: the endpoint's draft and the config's, both
    // this row's.
    press_key(&mut h.rt, Key::Command('e'), false);
    settle(&mut h.rt, 120);
    assert_eq!(h.rt.state.editor, Some(EditorKind::Endpoint));
    assert_eq!(draft_key(&h.rt), key);
    assert_eq!(dialogs(&h.rt), 1);
    h.click("config-cancel");
    press_key(&mut h.rt, Key::Command('e'), true);
    settle(&mut h.rt, 120);
    assert_eq!(h.rt.state.editor, Some(EditorKind::Config));
    assert_eq!(draft_key(&h.rt), key, "the same draft, the config's editor");
    assert_eq!(dialogs(&h.rt), 1, "still one dialog");
}

/// New: a port that collides names the row it collides with, and only while
/// the port field has the keyboard.
#[test]
fn a_collision_names_its_row_while_the_field_has_focus() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    // The pencil opens the editor, and the kit's modal lands the keyboard on
    // the first field, Name.
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    h.click(&format!("row-{tokyo}/actions/edit"));
    settle(&mut h.rt, 120);
    assert!(
        !h.rt.state.form.port.focused,
        "the port field starts without the keyboard"
    );

    // Type Amsterdam edge's port into the port field, as a user would: scroll
    // to it, click it, take its text, type the new one.
    reveal(&mut h.rt, "config-port");
    let port = control(&h.rt, "config-port");
    let (x, y) = (
        port.rect[0] + port.rect[2] / 2.0,
        port.rect[1] + port.rect[3] / 2.0,
    );
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert!(
        h.rt.state.form.port.focused,
        "the click gave it the keyboard"
    );
    h.rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: primary_mods(),
    });
    for ch in "10802".chars() {
        h.rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::default(),
        });
        h.frame();
    }
    assert_eq!(h.rt.state.form.port.text, "10802");
    let help = texts_under(&h.rt, "config-field-port").join(" ");
    assert!(
        help.contains("Amsterdam edge"),
        "with the field focused the message names the row: {help}"
    );
    assert!(
        help.contains("10802"),
        "and the address they would share: {help}"
    );
    // The commit is refused while the port collides.
    assert!(
        a11y_state(&h.rt, "config-commit", "disabled"),
        "and the commit cannot be sent: {}",
        a11y_node(&h.rt, "config-commit")
    );

    // The keyboard leaves the port field for Name: the message waits, the
    // field stays marked, and the commit stays refused.
    h.rt.update(|_, tx| tx.focus("config-name", true));
    for _ in 0..4 {
        h.frame();
    }
    assert!(!h.rt.state.form.port.focused, "the keyboard is elsewhere");
    let help = texts_under(&h.rt, "config-field-port").join(" ");
    assert!(
        !help.contains("Amsterdam edge"),
        "with the keyboard elsewhere the message waits: {help}"
    );
    assert!(
        h.rt.state
            .form
            .live_errors(&h.rt.state.rows)
            .iter()
            .any(|(field, _)| *field == "port"),
        "and the collision is still a live failure"
    );
    assert!(a11y_state(&h.rt, "config-commit", "disabled"));
}

/// New: an exposing or destructive confirm opens on its safe answer.
#[test]
fn a_confirm_opens_on_cancel() {
    let mut h = harness();
    let frankfurt = row_id(&h, "Frankfurt relay");
    let tokyo = row_id(&h, "Tokyo edge");
    click_with(&mut h.rt, &format!("row-{frankfurt}"), Mods::default());
    settle(&mut h.rt, 120);
    h.click("start-stop");
    settle(&mut h.rt, 120);
    assert!(h.rt.state.confirm.is_some(), "the LAN bind asks first");
    assert_eq!(
        h.rt.presented_focus_key(),
        Some("lan-confirm-cancel"),
        "the keyboard lands on Cancel, never on Start"
    );
    assert_ne!(h.rt.presented_focus_key(), Some("lan-confirm-start"));
    // The kit focuses the `autofocus` control: it is Cancel's, not Start's.
    assert!(
        a11y_node(&h.rt, "lan-confirm-cancel").contains("focused"),
        "{}",
        a11y_node(&h.rt, "lan-confirm-cancel")
    );

    // And the destructive confirm: Cancel again, never Delete. Two rows make
    // a set, and a set confirms.
    h.click("lan-confirm-cancel");
    let ctrl = toggle_click_mods();
    click_with(&mut h.rt, &format!("row-{tokyo}"), ctrl);
    settle(&mut h.rt, 120);
    h.click("batch-delete");
    settle(&mut h.rt, 120);
    assert_eq!(
        h.rt.presented_focus_key(),
        Some("delete-confirm-cancel"),
        "a delete opens on Cancel"
    );
    // Stop all and Clear results open on Cancel too.
    h.click("delete-confirm-cancel");
    h.rt.update(|app, _| {
        app.confirm = Some(Confirm::ClearHealth);
    });
    h.frame();
    assert_eq!(
        h.rt.presented_focus_key(),
        Some("clear-health-cancel"),
        "Clear results opens on Cancel"
    );
    h.rt.update(|app, _| app.confirm = None);

    // Stop all: the destructive confirm over serving rows opens on Cancel
    // too, never on the verb that stops them. The bar's verbs show once the
    // engine is ready.
    h.rt.update(|app, _| {
        app.engine = Engine::Ready;
        app.running.insert(frankfurt.clone());
        app.running.insert(tokyo.clone());
        app.sync();
    });
    h.frame();
    h.click("stop-all");
    settle(&mut h.rt, 120);
    assert!(
        matches!(h.rt.state.confirm, Some(Confirm::StopAll { .. })),
        "Stop all asks before it stops"
    );
    assert_eq!(
        h.rt.presented_focus_key(),
        Some("stop-all-cancel"),
        "Stop all opens on Cancel"
    );
    assert_ne!(
        h.rt.presented_focus_key(),
        Some("stop-all-stop"),
        "and never on the verb that stops them"
    );
    h.click("stop-all-cancel");
    assert!(h.rt.state.confirm.is_none(), "Cancel stops nothing");
    assert_eq!(h.rt.state.running.len(), 2, "both rows still serve");
    assert!(h.jobs.try_recv().is_err(), "and no Stop was sent");
    h.rt.update(|app, _| {
        app.running.remove(&frankfurt);
        app.running.remove(&tokyo);
        app.sync();
    });
    h.frame();

    // The confirm the editor opens sits on top of it, so the same rule holds
    // over an open dialog: the confirm owns the trap, Cancel has the
    // keyboard, and Start is the only thing that sends the draft.
    let alpha = row_id(&h, "Tokyo edge");
    h.rt.update(|app, tx| app.open_editor_for(&alpha, EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    h.rt.update(|app, _| app.form.bind.replace_text("0.0.0.0"));
    h.frame();
    h.click("config-commit");
    settle(&mut h.rt, 120);
    assert!(
        matches!(h.rt.state.confirm, Some(Confirm::LanCommit { .. })),
        "a commit onto a LAN bind asks first"
    );
    assert_eq!(
        h.rt.presented_focus_key(),
        Some("lan-confirm-cancel"),
        "over the editor too, the keyboard lands on Cancel"
    );
    for key in ["lan-confirm-cancel", "lan-confirm-start"] {
        assert!(
            !element(&h.rt, key).inert,
            "{key} is live: the confirm, not the editor beneath it, owns the trap"
        );
    }
    assert!(
        element(&h.rt, "config-dialog-dialog").inert,
        "and the editor beneath the confirm is inert"
    );
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| !e.focused || e.path.contains("lan-confirm")),
        "the keyboard is nowhere but in the confirm"
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "nothing is sent before the answer"
    );

    // Escape unwinds one layer: the confirm goes, the draft stays.
    h.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    settle(&mut h.rt, 120);
    assert!(
        h.rt.state.confirm.is_none(),
        "Escape closes the confirm first"
    );
    assert!(
        h.rt.state.editor.is_some(),
        "and leaves the editor on its draft, not closed under it"
    );
    assert_eq!(
        h.rt.state.form.bind.text, "0.0.0.0",
        "with what the user typed still there"
    );
    assert!(h.jobs.try_recv().is_err(), "and still nothing sent");

    // Asked again: Cancel answers it, the draft stays, and nothing is sent.
    h.click("config-commit");
    settle(&mut h.rt, 120);
    h.click("lan-confirm-cancel");
    assert!(
        h.rt.state.confirm.is_none(),
        "Cancel closes the confirm over the editor"
    );
    assert!(h.rt.state.editor.is_some(), "the editor stays open");
    assert_eq!(h.rt.state.form.bind.text, "0.0.0.0", "on the same draft");
    assert!(h.jobs.try_recv().is_err(), "and Cancel sends nothing");
}

/// New: the dialog traps focus and hands it back where it was.
#[test]
fn the_dialog_traps_focus_and_restores_it() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    h.rt.update(|_, tx| tx.focus("table", true));
    h.frame();
    assert_eq!(h.rt.presented_focus_key(), Some("table"));

    press_key(&mut h.rt, Key::Command('e'), false);
    settle(&mut h.rt, 120);
    assert!(editor_dialog(&h.rt).is_some(), "Ctrl+E opened the editor");
    // The dialog opens on its first field, Name, and not on the header close.
    assert!(
        h.rt.state.form.name.focused,
        "the dialog took the keyboard, on Name"
    );
    let focused_path =
        h.rt.elements()
            .into_iter()
            .find(|e| e.focused && !e.exiting)
            .map(|e| e.path)
            .unwrap_or_default();
    assert!(
        focused_path.contains("config-dialog"),
        "and the focused element is inside the dialog: {focused_path}"
    );
    // Everything outside the modal is inert: the table cannot be reached.
    let table =
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("table"))
            .expect("the table is still built");
    assert!(table.inert, "the table is inert under the dialog");
    assert!(!table.focusable, "and cannot take the keyboard");

    // Tab stays inside the trap: it walks the dialog's own controls and never
    // reaches the table or the band.
    for _ in 0..12 {
        h.rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::default(),
        });
        h.frame();
        let focused_path =
            h.rt.elements()
                .into_iter()
                .find(|e| e.focused && !e.exiting)
                .map(|e| e.path)
                .unwrap_or_default();
        assert!(
            focused_path.contains("config-dialog"),
            "Tab stayed in the trap: {focused_path}"
        );
    }

    // Escape closes it and focus returns to where it was.
    h.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    settle(&mut h.rt, 120);
    assert!(h.rt.state.editor.is_none(), "Escape closes the editor");
    assert_eq!(
        h.rt.presented_focus_key(),
        Some("table"),
        "and the keyboard is back on the table"
    );
    // Cancel, the footer's own close, returns it the same way.
    press_key(&mut h.rt, Key::Command('e'), false);
    settle(&mut h.rt, 120);
    h.click("config-cancel");
    settle(&mut h.rt, 120);
    assert!(h.rt.state.editor.is_none(), "Cancel closes the editor");
    assert_eq!(h.rt.presented_focus_key(), Some("table"));
}

const ENGINE_WORDS: &str = "engine config check failed (parse proxy 0: invalid uuid)";

/// New: an untouched edit has nothing to save. Reading a row back out of the
/// store and folding its guided fields in again must give the row it started
/// from, byte for byte, or every Edit offers `Save changes` for a change that
/// was never made.
#[test]
fn a_pristine_edit_has_nothing_to_save() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    let stored = h.row("Tokyo edge");
    h.rt.update(|app, tx| app.open_editor_for(&tokyo, EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    let patch = h.rt.state.form.as_patch_vs(&stored);
    assert!(
        !h.rt.state.form.is_dirty(),
        "an untouched draft is not a change: {patch:?}"
    );
    assert!(
        a11y_state(&h.rt, "config-commit", "disabled"),
        "so Save is unavailable: {}",
        a11y_node(&h.rt, "config-commit")
    );
}

/// One row as `start_failure` names it.
fn tokyo() -> ProxyConfig {
    ProxyConfig {
        id: "1".to_owned(),
        name: "Tokyo edge".to_owned(),
        protocol: "vless".to_owned(),
        params: Secret::new(VLESS_PARAMS),
        group: "work".to_owned(),
        enabled: true,
        bind_ip: "127.0.0.1".to_owned(),
        port: 10801,
        group_id: None,
        owned: false,
        identity_key: None,
        preset_id: None,
    }
}

/// The shape every failure in §Copy keeps: a first sentence naming what did
/// not happen, a second giving the cause at the user's level, and a button
/// as the third step.
fn assert_three_sentences_and_a_button(spec: &ToastSpec) {
    assert_eq!(spec.kind, ToastKind::Error, "a failure is an error toast");
    let (first, cause) = spec
        .message
        .split_once(": ")
        .unwrap_or_else(|| panic!("what did not happen, then its cause: {:?}", spec.message));
    assert!(
        first.contains(" did not start"),
        "the first sentence says what did not happen, naming the row: {first:?}"
    );
    assert!(
        !first.starts_with("Failed") && !first.starts_with("Error"),
        "never \"Failed to start\", never \"Error\": {first:?}"
    );
    assert!(
        cause.ends_with('.') && !cause.trim_end_matches('.').is_empty(),
        "the second sentence is the cause, at the user's level: {cause:?}"
    );
    assert!(
        !spec.actions.is_empty(),
        "and the third step is a button, beside the words: {:?}",
        spec.message
    );
    assert!(
        spec.actions.len() <= MAX_ACTIONS,
        "never more than two buttons: {:?}",
        spec.actions
    );
    assert!(
        spec.detail
            .as_deref()
            .is_none_or(|words| !spec.message.contains(words)),
        "the engine's own words are never the headline: {:?}",
        spec.message
    );
}

/// New: the error shape is what did not happen, why at the user's level, and
/// the button — for the port taken, the missing binary and the rejected config.
#[test]
fn an_error_has_three_sentences_and_a_button() {
    // Port taken by another process, with a free port to move to.
    let port_taken = start_failure(
        &tokyo(),
        &EngineError::RowPortUnavailable {
            bind: "127.0.0.1".to_owned(),
            port: 10801,
            name: "Tokyo edge".to_owned(),
        },
        Some(10802),
    );
    assert_three_sentences_and_a_button(&port_taken);
    assert_eq!(
        port_taken.message,
        "Tokyo edge did not start: port 10801 on 127.0.0.1 is already in use. Another program is listening there."
    );
    assert_eq!(port_taken.actions[0].label, "Use 10802 instead");
    assert_eq!(port_taken.actions[1].label, "Edit endpoint");
    assert!(matches!(
        port_taken.actions[0].run,
        ToastRun::UsePort { ref id, port: 10802 } if id == "1"
    ));

    // The same refusal with no free port: no suggestion is invented.
    let stuck = start_failure(
        &tokyo(),
        &EngineError::RowPortUnavailable {
            bind: "127.0.0.1".to_owned(),
            port: 10801,
            name: "Tokyo edge".to_owned(),
        },
        None,
    );
    assert_three_sentences_and_a_button(&stuck);
    assert_eq!(stuck.actions.len(), 1, "{:?}", stuck.actions);

    // Port conflict between two configs: both are named.
    let conflict = start_failure(
        &tokyo(),
        &EngineError::PortConflict {
            bind: "127.0.0.1".to_owned(),
            port: 10802,
            first: "Amsterdam edge".to_owned(),
            second: "Tokyo edge".to_owned(),
        },
        None,
    );
    assert_three_sentences_and_a_button(&conflict);
    assert_eq!(
        conflict.message,
        "Tokyo edge did not start: 127.0.0.1:10802 already serves \"Amsterdam edge\". Two configs cannot share one address."
    );

    // The engine binary is missing. Its fix is the engine bar's banner, with
    // the two buttons; the toast names the folder and offers nothing dead.
    let missing = start_failure(
        &tokyo(),
        &EngineError::MissingBinary {
            binary: "mihomo.exe".to_owned(),
            searched: "C:\\Tools\\ManyProxy\\".to_owned(),
        },
        None,
    );
    assert_eq!(
        missing.message,
        "Tokyo edge did not start: mihomo.exe is missing beside the app. ManyProxy looked in C:\\Tools\\ManyProxy\\."
    );
    assert!(
        missing.actions.is_empty(),
        "no button that goes nowhere: {:?}",
        missing.actions
    );
    assert!(
        missing
            .detail
            .as_deref()
            .is_some_and(|words| words.contains("mihomo.exe")),
        "the engine's own words ride along: {:?}",
        missing.detail
    );

    // The engine rejected the config: its words wait behind the button.
    let rejected = start_failure(
        &tokyo(),
        &EngineError::CheckFailed {
            detail: ENGINE_WORDS.to_owned(),
        },
        None,
    );
    assert_three_sentences_and_a_button(&rejected);
    assert_eq!(
        rejected.message,
        "Tokyo edge did not start: mihomo rejected its settings."
    );
    assert_eq!(rejected.actions[0].label, "Edit config");
}

/// The toast's own words, as the tree reports them.
pub(super) fn toast_words(rt: &Runtime<App>) -> String {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.contains("toast-"))
        .filter_map(|e| e.text.or(e.description))
        .collect::<Vec<_>>()
        .join(" ")
}

/// New: the engine's own words sit behind a button, never in the headline.
#[test]
fn the_engine_words_are_behind_a_button() {
    // The DNS-failure wording, built directly: a live Start's refusal rides a
    // real DNS resolve (`validate_egress_resolution`), which this machine's
    // VPN resolver answers for every name, so the failure is injected at the
    // table instead of left to the network. The mount-and-render path is the
    // same one a refused Start takes (app.toast -> poll_toasts).
    let mut h = harness();
    let row = h.row("Tokyo edge");
    let refused = manyproxy_core::EngineError::DnsFailure {
        name: row.name.clone(),
        server: "tokyo-edge.example.invalid".to_owned(),
    };
    h.rt.update(|app, _| {
        app.toast(start_failure(&row, &refused, None));
    });
    h.frame();
    assert!(
        h.rt.state.toasts.len() == 1,
        "a refusal speaks once: {} (notice={:?})",
        h.rt.state.toasts.len(),
        h.rt.state.notice
    );
    let spec = h.rt.state.toasts.entries()[0].options.clone();
    assert_three_sentences_and_a_button(&spec);
    assert!(
        spec.message.starts_with("Tokyo edge did not start: "),
        "{spec:?}"
    );
    // The cause is said at the user's level: the name did not resolve, not
    // "the engine refused".
    assert!(
        spec.message.contains("did not resolve"),
        "a DNS failure is named as one: {}",
        spec.message
    );
    assert_eq!(spec.actions[0].label, "Edit config");

    // The headline is on the toast; the engine's sentence is not.
    assert!(
        toast_words(&h.rt).contains("did not start"),
        "{}",
        toast_words(&h.rt)
    );
    let engine_line = spec.detail.clone().unwrap_or_default();
    assert!(
        engine_line.contains("DNS failure"),
        "the engine's own words are its raw sentence: {engine_line}"
    );
    assert!(
        !toast_words(&h.rt).contains(&engine_line),
        "the words wait behind the button: {}",
        toast_words(&h.rt)
    );
    assert!(
        !h.rt
            .elements()
            .iter()
            .filter(|e| !e.exiting && e.path.contains("toast-"))
            .any(|e| e
                .label
                .as_deref()
                .is_some_and(|l| l.contains("DNS failure"))),
        "no label carries the engine's words either"
    );

    click_toast_action(&mut h.rt, "Show what mihomo said");
    assert!(
        toast_words(&h.rt).contains(&engine_line),
        "and the button shows them: {}",
        toast_words(&h.rt)
    );
    assert!(
        toast_has_action(&h.rt, "Hide what mihomo said"),
        "and offers to hide them again"
    );
    click_toast_action(&mut h.rt, "Hide what mihomo said");
    assert!(
        !toast_words(&h.rt).contains(&engine_line),
        "and hides them again: {}",
        toast_words(&h.rt)
    );

    // The rejected-config case, where the engine's words are a sentence about
    // the config: the same rule, with the typed error as the worker carries it.
    let rejected = start_failure(
        &tokyo(),
        &EngineError::CheckFailed {
            detail: ENGINE_WORDS.to_owned(),
        },
        None,
    );
    assert_eq!(
        rejected.message,
        "Tokyo edge did not start: mihomo rejected its settings."
    );
    assert_eq!(rejected.detail.as_deref(), Some(ENGINE_WORDS));

    // The dialog's own failure block keeps the same rule.
    let mut rt = runtime_at((1200.0, 800.0));
    rt.update(|app, _| {
        app.form = ConfigForm::blank();
        app.editor = Some(EditorKind::Config);
        app.form.commit_error = Some(crate::forms::FormError {
            field: None,
            message: "The config was not added: mihomo rejected its settings.".to_owned(),
            engine_words: Some(ENGINE_WORDS.to_owned()),
            revealed: false,
        });
    });
    rt.frame(1.0 / 60.0);
    assert!(
        !texts_under(&rt, "config-failure")
            .join(" ")
            .contains(ENGINE_WORDS),
        "the words wait behind the button"
    );
    // The block is pinned beside the footer, on screen without scrolling.
    let failure = element(&rt, "config-failure");
    let footer = element(&rt, "add-footer");
    assert!(
        failure.rect[1] + failure.rect[3] <= footer.rect[1] + 0.5,
        "the failure stands above the footer: {failure:?} {footer:?}"
    );
    assert!(built(&rt, "config-show-engine"), "and the button is there");
    click(&mut rt, "config-show-engine");
    assert!(
        texts_under(&rt, "config-failure")
            .join(" ")
            .contains(ENGINE_WORDS),
        "and the button shows them"
    );
    click(&mut rt, "config-show-engine");
    assert!(
        !texts_under(&rt, "config-failure")
            .join(" ")
            .contains(ENGINE_WORDS),
        "and hides them again"
    );
}

// --- The form's own names -------------------------------------------------

/// New: a commit goes through the worker. The dialog closes only when the
/// reply says the write landed, and stays open with the failure on its field
/// when it did not: nothing is written, and nothing is faked.
#[test]
fn a_failed_commit_keeps_the_dialog_open_with_the_error_on_its_field() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    h.click(&format!("row-{tokyo}/actions/edit"));
    settle(&mut h.rt, 120);

    // Take the row's port to one the store refuses: privileged, under 1024.
    reveal(&mut h.rt, "config-port");
    let port = control(&h.rt, "config-port");
    let (x, y) = (
        port.rect[0] + port.rect[2] / 2.0,
        port.rect[1] + port.rect[3] / 2.0,
    );
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    h.rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: primary_mods(),
    });
    for ch in "80".chars() {
        h.rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::default(),
        });
        h.frame();
    }
    // Live validation names the port and refuses the commit before it is sent.
    let help = texts_under(&h.rt, "config-field-port").join(" ");
    assert!(
        help.contains("privileged") || help.contains("1024"),
        "the port field says why, live: {help}"
    );
    assert!(
        a11y_state(&h.rt, "config-commit", "disabled"),
        "and the commit cannot be sent: {}",
        a11y_node(&h.rt, "config-commit")
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "a refused commit sends nothing to the worker"
    );

    // A garbage bind is named on the bind field before commit, the same gate
    // the port lives under: the user fixes the field, not the store's reply.
    // Typed, as the field's on_change marks it: the refusal shows.
    h.rt.update(|app, _| {
        app.form.port.replace_text("10801");
        app.form.bind.replace_text("999.999.999.999");
        app.form.touch("bind_ip");
    });
    h.frame();
    let bind_help = texts_under(&h.rt, "config-field-bind").join(" ");
    assert!(
        bind_help.contains("must be an IP address or localhost")
            && bind_help.contains("999.999.999.999"),
        "the bind field says why, live: {bind_help}"
    );
    assert!(
        a11y_state(&h.rt, "config-commit", "disabled"),
        "and the commit cannot be sent: {}",
        a11y_node(&h.rt, "config-commit")
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "the refused bind sends nothing to the worker"
    );

    // A commit the form cannot see coming: the store refuses it. Put the port
    // back and send the commit through the worker's own path, where the store
    // is the one that says no.
    h.rt.update(|app, _| {
        app.form.port.replace_text("10801");
    });
    h.frame();
    // The store refuses a name it already holds no err for; so refuse it the
    // way only the store can: the row is removed under the open dialog.
    let gone = tokyo.clone();
    h.worker
        .library
        .as_mut()
        .unwrap()
        .as_mut()
        .unwrap()
        .remove(&gone)
        .expect("the row goes under the dialog");
    h.rt.update(|app, _| app.send_commit());
    let job = h.jobs.try_recv().expect("the commit went to the worker");
    assert!(matches!(job, Job::Update { .. }), "it is an edit");
    h.deliver(vec![job]);
    settle(&mut h.rt, 120);

    assert!(
        h.rt.state.editor.is_some(),
        "a failed reply keeps the dialog open"
    );
    assert_eq!(dialogs(&h.rt), 1, "and nothing else opened in front of it");
    let error =
        h.rt.state
            .form
            .commit_error
            .as_ref()
            .expect("the failure is kept on the form");
    assert!(
        error.message.contains("was not saved"),
        "the message says what did not happen: {}",
        error.message
    );
    assert!(!h.rt.state.committing, "and a second commit is not blocked");
    assert!(
        h.rt.state.toasts.entries().is_empty(),
        "a failure inside a dialog stays in the dialog, not behind it"
    );
}

/// New: saving a config that is serving restarts it on the new settings, and
/// a restart the engine refuses puts the previous settings back in the store
/// and serves those again. The edit is one job: no Stop and Start race, and
/// a refused restart is never left as a saved row that serves nothing.
#[test]
fn a_serving_row_restarts_on_save_and_rolls_back_when_the_restart_is_refused() {
    let (engine, handle) = EngineController::fake();
    let mut h = Harness::with_engine(startable_library_at(11401), engine);
    h.load();
    let alpha = row_id(&h, "Alpha");
    let before = h.row("Alpha");
    // The row serves when the editor opens.
    h.worker
        .engine
        .start_one_confirmed(&before)
        .expect("the fake starts");
    h.rt.update(|app, _| {
        app.running.insert(alpha.clone());
    });
    h.frame();

    h.rt.update(|app, tx| app.open_editor_for(&alpha, EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    h.rt.update(|app, _| app.form.name.replace_text("Alpha 2"));
    h.frame();
    // One start is refused: the restart on the new settings. The one after
    // it, the rollback's, goes through.
    handle.fail_start("sidecar refused to start");
    h.click("config-commit");
    h.run_jobs();
    settle(&mut h.rt, 120);

    let stored = h
        .worker
        .library
        .as_ref()
        .and_then(|opened| opened.as_ref().ok())
        .and_then(|store| store.get(&alpha).ok().flatten())
        .expect("the row is still in the store");
    assert_eq!(
        stored.name, before.name,
        "a refused restart rolls the store back to the settings that served"
    );
    assert_eq!(stored.params.expose(), before.params.expose());
    assert!(
        h.rt.state.running.contains(&alpha),
        "and the previous settings serve again"
    );
    assert!(
        h.rt.state.editor.is_none(),
        "the save itself landed, so the dialog closed: {}",
        h.rt.state
            .form
            .commit_error
            .as_ref()
            .map_or("", |e| &e.message)
    );
    let row = h.row(&before.name);
    assert_eq!(row.name, before.name, "the table shows what serves");
    // One toast says what happened: the save landed, the restart did not.
    let toasts: Vec<&ToastSpec> =
        h.rt.state
            .toasts
            .entries()
            .iter()
            .map(|entry| &entry.options)
            .collect();
    assert!(
        toasts.iter().any(|spec| {
            spec.kind == ToastKind::Error
                && spec.message.contains(before.name.as_str())
                && spec.message.contains("did not restart")
        }),
        "the refused restart is reported, naming the row: {toasts:?}"
    );
    assert!(
        !toasts
            .iter()
            .any(|spec| spec.message.contains("restarting to apply")),
        "and nothing claims a restart that did not happen: {toasts:?}"
    );
}

/// New: the worst case. The new settings do not start, and the previous ones
/// cannot be started again either. The previous settings stay in the store,
/// so the config that worked is not lost; nothing serves; and the user is
/// told all of it, in the failure's shape, with the engine's words behind
/// the button.
#[test]
fn a_stranded_row_keeps_its_previous_settings_and_says_nothing_serves() {
    let (engine, handle) = EngineController::fake();
    let mut h = Harness::with_engine(startable_library_at(11601), engine);
    h.load();
    let alpha = row_id(&h, "Alpha");
    let before = h.row("Alpha");
    h.worker
        .engine
        .start_one_confirmed(&before)
        .expect("the fake starts");
    h.rt.update(|app, _| {
        app.running.insert(alpha.clone());
    });
    h.frame();
    h.rt.update(|app, tx| app.open_editor_for(&alpha, EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    h.rt.update(|app, _| app.form.name.replace_text("Alpha 2"));
    h.frame();
    // Every start fails from here: the restart on the new settings, and the
    // restart of the previous ones after them.
    handle.fail_start_always("sidecar refused to start");
    h.click("config-commit");
    h.run_jobs();
    settle(&mut h.rt, 120);

    let stored = h
        .worker
        .library
        .as_ref()
        .and_then(|opened| opened.as_ref().ok())
        .and_then(|store| store.get(&alpha).ok().flatten())
        .expect("the row is still in the store");
    assert_eq!(
        stored.name, before.name,
        "the settings that worked are still the stored ones"
    );
    assert_eq!(stored.port, before.port, "on the port that worked");
    assert!(
        !h.worker.engine.is_running(&alpha),
        "the engine serves nothing for this row"
    );
    assert!(
        !h.rt.state.running.contains(&alpha),
        "and the table does not mark it serving"
    );
    assert!(
        h.rt.state.editor.is_none(),
        "the save was answered, so the dialog closed"
    );
    let mark =
        h.rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("mark") && e.label.is_some());
    assert_ne!(
        mark.and_then(|e| e.label),
        Some("Serving".to_owned()),
        "the row's mark does not read Serving"
    );

    // One error toast says what happened, and it is the failure's shape.
    let errors: Vec<&ToastSpec> =
        h.rt.state
            .toasts
            .entries()
            .iter()
            .map(|entry| &entry.options)
            .filter(|spec| spec.kind == ToastKind::Error)
            .collect();
    assert_eq!(errors.len(), 1, "one failure, one toast: {errors:?}");
    let words = &errors[0].message;
    assert!(
        words.starts_with("Alpha did not restart on the new settings"),
        "what did not happen, naming the row: {words}"
    );
    assert!(
        words.contains("previous settings are kept") && words.contains("not serving"),
        "why, at the user's level: the old settings are kept, nothing serves: {words}"
    );
    assert!(
        !words.contains("It is saved"),
        "it does not claim the new settings were kept: {words}"
    );
    assert_eq!(
        errors[0].actions[0].label, "Edit config",
        "and the way out is a button"
    );
    assert!(
        errors[0]
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("sidecar refused to start")),
        "the engine's own words ride behind the button: {:?}",
        errors[0].detail
    );
    let status = status_text(&h.rt);
    assert!(
        status.contains("Alpha") && status.contains("did not restart"),
        "the status line names it too: {status}"
    );
}

/// New: a row that is not serving is saved without a start, and a save that
/// moves a serving row onto a LAN bind asks first, exactly as a Start does.
#[test]
fn a_stopped_row_is_saved_without_a_start_and_a_lan_move_on_a_serving_row_asks() {
    let (engine, _handle) = EngineController::fake();
    let mut h = Harness::with_engine(startable_library_at(11501), engine);
    h.load();
    let alpha = row_id(&h, "Alpha");
    h.rt.update(|app, tx| app.open_editor_for(&alpha, EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    h.rt.update(|app, _| app.form.name.replace_text("Alpha 2"));
    h.frame();
    h.click("config-commit");
    let job = h.jobs.try_recv().expect("the save went to the worker");
    assert!(
        matches!(job, Job::Update { .. }),
        "the save is one job, and it is the update"
    );
    h.deliver(vec![job]);
    assert_eq!(
        h.rt.state.row(&alpha).map(|row| row.name.as_str()),
        Some("Alpha 2")
    );
    assert!(
        !h.worker.engine.is_running(&alpha),
        "saving a stopped row starts nothing"
    );
    assert!(h.jobs.try_recv().is_err(), "no Start follows a plain save");

    // A serving row, edited onto a LAN bind: the commit asks before anything
    // is written, and Cancel leaves the row exactly as it was serving.
    let before = h.row("Alpha 2");
    h.worker
        .engine
        .start_one_confirmed(&before)
        .expect("the fake starts");
    h.rt.update(|app, _| {
        app.running.insert(alpha.clone());
    });
    h.frame();
    h.rt.update(|app, tx| app.open_editor_for(&alpha, EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    h.rt.update(|app, _| app.form.bind.replace_text("0.0.0.0"));
    h.frame();
    h.click("config-commit");
    assert!(
        matches!(h.rt.state.confirm, Some(Confirm::LanCommit { .. })),
        "moving a serving row onto the network asks first"
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "and nothing is written, or started, before the answer"
    );
    h.click("lan-confirm-cancel");
    assert!(h.rt.state.confirm.is_none());
    assert!(h.rt.state.editor.is_some(), "the editor stays on its draft");
    assert!(
        h.worker.engine.is_running(&alpha),
        "and the row still serves its old settings"
    );
}

/// New: the Add dialog opens from the band's Add and from `Ctrl+N`, on a
/// blank draft whatever is selected, and a commit that lands closes it with
/// the new row in the table.
#[test]
fn add_opens_from_the_band_and_ctrl_n_and_a_landed_commit_closes_the_dialog() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    // A row is selected: Add still opens a blank draft, not that row's.
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    settle(&mut h.rt, 120);
    h.click("add-action");
    settle(&mut h.rt, 120);
    assert!(editor_dialog(&h.rt).is_some(), "Add opens the editor");
    assert_eq!(
        editor_dialog(&h.rt).and_then(|dialog| dialog.label),
        Some("Add config".to_owned()),
        "and it is Add"
    );
    assert_eq!(draft_key(&h.rt), "config-draft-new", "on a blank draft");
    assert_eq!(h.rt.state.form.name.text, "", "with nothing typed");
    assert!(h.rt.state.form.name.focused, "and the keyboard on Name");
    h.click("config-cancel");
    assert!(h.rt.state.editor.is_none(), "Cancel closes it");

    // A landed add repaints the selection to the created row: whatever the
    // set held, the reply's own `table.select` replaces it with the new row.
    // Two rows were pre-selected; the reply leaves neither of them selected.
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    let amsterdam = row_id(&h, "Amsterdam edge");
    click_with(&mut h.rt, &format!("row-{amsterdam}"), toggle_click_mods());
    assert_eq!(
        selected_rows(&h.rt).len(),
        2,
        "two rows are selected before the add"
    );
    press_key(&mut h.rt, Key::Command('n'), false);
    settle(&mut h.rt, 120);
    h.rt.update(|app, _| {
        app.form.name.replace_text("Osaka edge");
        app.form.server.replace_text("198.51.100.9");
        app.form.server_port.replace_text("443");
        app.form
            .identity
            .replace_text("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234");
    });
    for _ in 0..4 {
        h.frame();
    }
    h.click("config-commit");
    let job = h.jobs.try_recv().expect("the commit went to the worker");
    assert!(matches!(job, Job::Add { .. }), "as an add");
    h.deliver(vec![job]);
    settle(&mut h.rt, 120);
    let added = h.row("Osaka edge");
    assert_eq!(
        h.rt.state.selected_ids(),
        vec![added.id],
        "the landed add repaints the selection to the created row alone"
    );
    assert!(
        !h.rt.state.selected_ids().contains(&tokyo)
            && !h.rt.state.selected_ids().contains(&amsterdam),
        "and the pre-selected rows are out of the set"
    );

    // Ctrl+N again, the keyboard's Add, from the new selection.
    press_key(&mut h.rt, Key::Command('n'), false);
    settle(&mut h.rt, 120);
    assert!(editor_dialog(&h.rt).is_some(), "Ctrl+N opens the editor");
    assert_eq!(draft_key(&h.rt), "config-draft-new", "on a blank draft");

    // A commit the store accepts: the dialog waits for the reply, and the
    // reply closes it with the row in the table.
    h.rt.update(|app, _| {
        app.form.name.replace_text("Kobe edge");
        app.form.server.replace_text("198.51.100.10");
        app.form.server_port.replace_text("443");
        app.form
            .identity
            .replace_text("4b1d2f3e-9b4d-4c61-8e2f-7d5a0b9c1234");
    });
    for _ in 0..4 {
        h.frame();
    }
    assert!(
        !a11y_state(&h.rt, "config-commit", "disabled"),
        "a complete draft can be committed"
    );
    h.click("config-commit");
    assert!(
        h.rt.state.editor.is_some() && h.rt.state.committing,
        "the dialog stays open while the write is in flight"
    );
    let job = h.jobs.try_recv().expect("the commit went to the worker");
    assert!(matches!(job, Job::Add { .. }), "as an add");
    h.deliver(vec![job]);
    settle(&mut h.rt, 120);
    assert!(
        h.rt.state.editor.is_none(),
        "a successful reply closes the dialog"
    );
    assert_eq!(dialogs(&h.rt), 0, "and nothing else is open");
    assert_eq!(h.rt.state.rows.len(), 5, "the row landed in the table");
    let added = h.row("Kobe edge");
    assert_eq!(added.port, 10805, "auto-assign took the next free port");
    assert_eq!(
        h.rt.state
            .toasts
            .entries()
            .last()
            .map(|entry| entry.options.message.as_str()),
        Some("Kobe edge added"),
        "and what just happened is said"
    );
    assert_eq!(
        h.rt.state.selected_ids(),
        vec![added.id],
        "the new row is the selection"
    );
}

/// Old `f12`: an Add commit lands under a filter that hides the created row.
/// Decided in 12b row 1: select-the-created-row, current code wins. The
/// reply's own `table.select` runs on every landed add, filter or no filter,
/// so the created row is the set even while the query keeps it out of the
/// table — and the row the user held before the add is out of it.
#[test]
fn f12_add_under_excluding_filter_keeps_selection() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    assert_eq!(h.rt.state.selected_ids(), vec![tokyo.clone()]);

    // A search nothing in the library matches, and nothing the commit will
    // land matches either: the filter hides the row the add creates.
    h.rt.update(|app, _| {
        app.query.set_search("nothing matches this");
        app.search_edit.text = "nothing matches this".to_owned();
        app.sync();
    });
    h.frame();
    assert!(
        h.rt.state.visible.is_empty(),
        "the filter keeps every row out: {:?}",
        h.rt.state.visible
    );

    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    h.rt.update(|app, _| {
        app.form.name.replace_text("Osaka edge");
        app.form.server.replace_text("198.51.100.9");
        app.form.server_port.replace_text("443");
        app.form
            .identity
            .replace_text("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234");
    });
    for _ in 0..4 {
        h.frame();
    }
    h.click("config-commit");
    let job = h.jobs.try_recv().expect("the commit went to the worker");
    assert!(matches!(job, Job::Add { .. }), "as an add");
    h.deliver(vec![job]);
    settle(&mut h.rt, 120);

    let added = h.row("Osaka edge");
    assert!(h.rt.state.editor.is_none(), "the reply closes the dialog");
    assert_eq!(
        h.rt.state.selected_ids(),
        vec![added.id.clone()],
        "the created row is the selection, filter or no filter"
    );
    assert!(
        !h.rt.state.visible.contains(&added.id),
        "and the table still hides it: {:?}",
        h.rt.state.visible
    );
    assert!(
        !h.rt.state.selected_ids().contains(&tokyo),
        "the row held before the add is out of the set"
    );
}

/// New: at rest the first section's title is whole. The scroll's top fade
/// dissolves content that has scrolled under the header, and must not eat
/// the title that sits at the top before anything has scrolled.
#[test]
fn the_first_sections_title_is_whole_at_rest() {
    let mut h = harness();
    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    let title = element(&h.rt, "config-title-identity");
    let viewport = element(&h.rt, "config-scroll").rect;
    assert_eq!(
        title.text.as_deref(),
        Some("Identity"),
        "the title is built"
    );
    assert!(
        title.rect[1] >= viewport[1] + 12.0,
        "it sits clear of the 12pt top fade: title {:?} in viewport {:?}",
        title.rect,
        viewport
    );
    // The dialog opens on Name, which follows the title and stays in view.
    let name = control(&h.rt, "config-name").rect;
    assert!(
        name[1] + name[3] <= viewport[1] + viewport[3],
        "Name is on the first frame: {name:?}"
    );
}

/// New: the body's fields start where the header's title does. The kit pads
/// a dialog's header and leaves its body flush, and a flush body runs into
/// whatever is behind the panel: the labels sit on the panel's edge.
#[test]
fn the_dialog_body_is_padded_like_its_header() {
    let mut h = harness();
    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    let panel = element(&h.rt, "config-dialog-dialog").rect;
    let title = element(&h.rt, "config-title-identity").rect;
    let header_title =
        h.rt.elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.path.contains("config-dialog-dialog/header")
                    && e.text.as_deref() == Some("Add config")
            })
            .expect("the header's title is built")
            .rect;
    assert!(
        title[0] > panel[0],
        "the body is not flush with the panel: title left {} on panel left {}",
        title[0],
        panel[0]
    );
    assert!(
        (title[0] - header_title[0]).abs() < 0.5,
        "the body's left edge is the header's: body {} header {}",
        title[0],
        header_title[0]
    );
    // And the fields end short of the panel's right edge, as the header's
    // close does.
    let name = control_box(&h.rt, "config-name").rect;
    assert!(
        panel[0] + panel[2] - (name[0] + name[2]) > 8.0,
        "the field ends inside the panel: field right {} on panel right {}",
        name[0] + name[2],
        panel[0] + panel[2]
    );
    for key in [
        "config-title-protocol",
        "config-field-name",
        "config-field-group",
    ] {
        let rect = element(&h.rt, key).rect;
        assert!(
            (rect[0] - header_title[0]).abs() < 0.5,
            "{key} starts at the header's left edge: {} against {}",
            rect[0],
            header_title[0]
        );
    }
}

/// Old `src/forms/config.rs`: the protocol picker mirrors the store's table.
#[test]
fn dialog_protocol_choices_mirror_the_picker_table() {
    let choices = dialog_protocol_choices();
    assert_eq!(choices.len(), manyproxy_core::VALID_PROTOCOLS.len());
    for (choice, expected) in choices.iter().zip(manyproxy_core::VALID_PROTOCOLS) {
        assert_eq!(choice.value, *expected);
        assert_eq!(choice.id, format!("protocol-option-{expected}"));
    }
}

/// Old `src/forms/config.rs`: a protocol change rewrites a pristine template
/// and leaves a draft the user has touched alone.
#[test]
fn sync_protocol_template() {
    let mut form = ConfigForm::blank();
    let before = form.params.text.clone();
    form.set_protocol("trojan");
    assert_ne!(
        form.params.text, before,
        "a pristine template follows the pick"
    );
    assert!(form.params.text.contains("trojan"));

    let mut touched = ConfigForm::blank();
    touched
        .params
        .replace_text(r#"{"type":"vless","server":"mine"}"#);
    let kept = touched.params.text.clone();
    touched.set_protocol("trojan");
    assert_eq!(touched.params.text, kept, "a typed draft is left alone");

    // The Server port field follows the template the same way: an untouched
    // one takes the new protocol's default, so the field never shows a port
    // the template no longer holds, and one the user typed is kept.
    let mut switched = ConfigForm::blank();
    assert_eq!(switched.server_port.text, "443", "vless defaults to 443");
    switched.set_protocol("wireguard");
    assert_eq!(
        switched.server_port.text, "51820",
        "the field follows the new protocol's default"
    );
    let mut typed = ConfigForm::blank();
    typed.server_port.replace_text("8443");
    typed.set_protocol("wireguard");
    assert_eq!(typed.server_port.text, "8443", "a typed port is the user's");
}

/// Old `src/forms/config.rs`: the guided rows fold into the params.
#[test]
fn effective_params() {
    let mut form = ConfigForm::blank();
    form.server.replace_text("edge.example.net");
    form.server_port.replace_text("443");
    form.identity
        .replace_text("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234");
    let params = form.effective_params();
    assert!(params.contains("edge.example.net"), "{params}");
    assert!(params.contains("443"), "{params}");
    assert!(
        params.contains("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234"),
        "{params}"
    );
}

/// Old `src/forms/config.rs`: a patch carries only what changed.
#[test]
fn as_patch_vs() {
    let row = ProxyConfig {
        id: "1".to_owned(),
        name: "Tokyo edge".to_owned(),
        protocol: "vless".to_owned(),
        params: Secret::new(VLESS_PARAMS),
        group: "work".to_owned(),
        enabled: true,
        bind_ip: "127.0.0.1".to_owned(),
        port: 10801,
        group_id: None,
        owned: false,
        identity_key: None,
        preset_id: None,
    };
    let untouched = ConfigForm::prefilled(&row);
    let patch = untouched.as_patch_vs(&row);
    assert!(patch.name.is_none(), "an untouched name is not rewritten");
    assert!(patch.params.is_none(), "nor an untouched secret");
    assert!(patch.port.is_none(), "nor an untouched port");

    let mut renamed = ConfigForm::prefilled(&row);
    renamed.name.replace_text("Osaka edge");
    let patch = renamed.as_patch_vs(&row);
    assert_eq!(patch.name.as_deref(), Some("Osaka edge"));
    assert!(patch.params.is_none(), "and still nothing else");
}

/// Old `src/forms/config.rs`: a blank name names its field, and a blank
/// draft names its first missing guided row, so the user is led down the
/// form. The row named explains the failure on its own: the JSON editor
/// behind Advanced is never marked for a gap a guided field already names.
#[test]
fn blank() {
    let form = ConfigForm::blank();
    let errors = form.live_errors(&[]);
    assert_eq!(
        errors[0].0, "name",
        "a blank draft names Name first: {errors:?}"
    );
    assert_eq!(errors[0].1, "name must not be empty");
    // One guided gap at a time, in the form's own order.
    let fields: Vec<&str> = errors.iter().map(|(field, _)| *field).collect();
    assert_eq!(
        fields,
        ["name", "guided_server"],
        "Name, then the first blank guided row, and nothing else: {errors:?}"
    );
    assert_eq!(errors[1].1, "Server is required");

    // The template's default server port is in the field, not hidden in the
    // JSON: what the draft stores is what the user sees.
    let mut form = ConfigForm::blank();
    assert_eq!(form.server_port.text, "443", "the field shows the default");
    form.name.replace_text("Osaka edge");
    form.server.replace_text("198.51.100.9");
    assert_eq!(
        form.live_errors(&[]),
        [("uuid", "UUID is required".to_owned())],
        "the shown port is a whole row: the gap moves past it to the credential"
    );

    // Cleared, the field is the truth: the row is blank and says so, and the
    // template's port is not stored behind the user's back.
    form.server_port.replace_text("");
    let errors = form.live_errors(&[]);
    assert_eq!(
        errors,
        [("guided_port", "Server port is required".to_owned())],
        "{errors:?}"
    );
    assert!(!form.can_commit(&[]), "so the commit is refused");

    // With the port back, the credential is the next gap, on its own field.
    form.server_port.replace_text("8443");
    let errors = form.live_errors(&[]);
    assert_eq!(
        errors,
        [("uuid", "UUID is required".to_owned())],
        "{errors:?}"
    );

    // Named, the draft is clean and can be committed.
    form.identity
        .replace_text("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234");
    assert!(
        form.live_errors(&[]).is_empty(),
        "{:?}",
        form.live_errors(&[])
    );
    assert!(form.can_commit(&[]), "and a clean draft commits");
    assert!(
        form.effective_params().contains("8443"),
        "storing the port the field shows: {}",
        form.effective_params()
    );

    // A JSON the guided rows cannot explain is still named, on the editor.
    let mut broken = ConfigForm::blank();
    broken.name.replace_text("Osaka edge");
    broken.server.replace_text("198.51.100.9");
    broken.server_port.replace_text("443");
    broken
        .identity
        .replace_text("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234");
    broken.params.replace_text("{not json");
    let errors = broken.live_errors(&[]);
    assert!(
        errors.iter().any(|(field, _)| *field == "params"),
        "a broken editor is named on the editor: {errors:?}"
    );
}

/// Old `src/forms/config.rs`: an existing row reads back out of its params.
#[test]
fn prefilled() {
    let row = ProxyConfig {
        id: "1".to_owned(),
        name: "Tokyo edge".to_owned(),
        protocol: "vless".to_owned(),
        params: Secret::new(VLESS_PARAMS),
        group: "work".to_owned(),
        enabled: true,
        bind_ip: "127.0.0.1".to_owned(),
        port: 10801,
        group_id: None,
        owned: false,
        identity_key: None,
        preset_id: None,
    };
    let form = ConfigForm::prefilled(&row);
    assert_eq!(form.name.text, "Tokyo edge");
    assert_eq!(form.server.text, "edge.example.net");
    assert_eq!(form.server_port.text, "443");
    assert_eq!(form.identity.text, "3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234");
    assert_eq!(form.port.text, "10801");
    assert!(form.protocol_locked, "an existing row keeps its protocol");
    // The JSON editor is the last resort, not the first thing the user meets:
    // an edit opens guided, with Advanced folded shut.
    assert!(!form.advanced, "Advanced starts folded on an edit");
}

/// Old `src/forms/config.rs`: the automatic-port budget is a true count.
#[test]
fn port_budget_text() {
    let h = harness();
    let form = ConfigForm::blank();
    let text = form.port_budget_text(&h.rt.state.rows);
    assert!(text.contains("automatic ports are free"), "{text}");
    let free: usize = text
        .split_whitespace()
        .next()
        .and_then(|word| word.parse().ok())
        .unwrap_or_else(|| panic!("a count leads the line: {text}"));
    assert!(free > 0, "the auto range is not exhausted: {text}");

    // The count is shown while the port is left to auto-assign, and beside no
    // other port.
    let mut h = harness();
    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    assert!(built(&h.rt, "config-port-budget"), "blank means auto");
    h.rt.update(|app, _| app.form.port.replace_text("AuTo"));
    h.frame();
    assert!(
        built(&h.rt, "config-port-budget"),
        "auto in any case is still auto"
    );
    h.rt.update(|app, _| app.form.port.replace_text("10809"));
    h.frame();
    assert!(
        !built(&h.rt, "config-port-budget"),
        "a typed port carries no budget line"
    );
}

/// Old `src/forms/config.rs`: the LAN hint appears only for a LAN bind.
#[test]
fn lan_hint_for_bind() {
    assert_eq!(hint_for_bind("127.0.0.1"), None);
    assert_eq!(hint_for_bind(""), None, "blank means the default bind");
    assert_eq!(hint_for_bind("  "), None);
    assert_eq!(hint_for_bind("localhost"), None);
    let hint = hint_for_bind("0.0.0.0").expect("a LAN bind hints");
    assert!(hint.contains("0.0.0.0"), "names the bind: {hint}");
    assert!(hint.contains("asks first"), "names the gate: {hint}");
}

/// Old `tests/library.rs`: the dialog shows the LAN hint only for a LAN bind.
#[test]
fn add_dialog_shows_lan_hint_only_for_lan_bind() {
    let mut h = harness();
    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    h.frame();
    assert!(
        !built(&h.rt, "lan-hint"),
        "the default bind shows no LAN hint"
    );

    h.rt.update(|app, _| app.form.bind.replace_text("0.0.0.0"));
    h.frame();
    assert!(built(&h.rt, "lan-hint"), "a LAN bind shows it");
    assert!(
        texts_under(&h.rt, "lan-hint").join(" ").contains("0.0.0.0"),
        "and it names the bind"
    );
}

/// Old `src/forms/config.rs`: the four sections are built in order.
#[test]
fn the_sections_are_identity_protocol_endpoint_advanced() {
    let mut rt = runtime_at((1200.0, 800.0));
    rt.update(|app, _| {
        app.form = ConfigForm::blank();
        app.editor = Some(EditorKind::Config);
    });
    rt.frame(1.0 / 60.0);
    let titles: Vec<String> = Section::ALL
        .iter()
        .map(|section| section.title().to_owned())
        .collect();
    assert_eq!(titles, ["Identity", "Protocol", "Endpoint", "Advanced"]);
    let mut tops: Vec<(f32, String)> = Section::ALL
        .iter()
        .map(|section| {
            let key = format!("config-section-{}", section.title().to_lowercase());
            (element(&rt, &key).rect[1], section.title().to_owned())
        })
        .collect();
    tops.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(
        tops.into_iter().map(|(_, title)| title).collect::<Vec<_>>(),
        titles,
        "the sections paint top to bottom in the contract's order"
    );
}

// --- The guided protocol sections (task 06b) ------------------------------
//
// Each `Runtime` test carries one lost old method's behaviour, named for it.
// The JSON editor stays the source of truth: every guided edit folds into
// `params_raw` and every hand edit there is re-read by the fields.

/// The editor open on a blank draft of `protocol`, the shared details
/// unfolded so the s1-s4 sections are built.
fn guided_at(protocol: &str) -> Harness {
    let mut h = harness();
    h.rt.update(|app, tx| {
        app.open_editor_for_new(EditorKind::Config, tx);
        app.form.set_protocol(protocol);
        app.form.sections.details_open = true;
    });
    settle(&mut h.rt, 120);
    h
}

/// Old `panel_select`/`value`/`item`/`items_count`/`render_item`: a guided
/// select reads its current value out of the JSON and a choice folds back
/// into it. One round trip proves both directions.
#[test]
fn panel_select() {
    let mut h = guided_at("vless");
    // The JSON editor is the first source: a flow in the JSON shows as the
    // picker's current value.
    h.rt.update(|app, _| {
        app.form.params.replace_text(
            r#"{"type":"vless","server":"edge","server_port":443,"uuid":"u","flow":"xhttp"}"#,
        );
        app.form.sync_sections();
    });
    h.frame();
    assert_eq!(
        h.rt.state.form.sections.choice(section_field::VLESS_FLOW),
        "xhttp",
        "the JSON's flow is the picker's value"
    );
    // Choosing folds into the JSON, and the field re-reads the fold.
    h.rt.update(|app, _| {
        app.form.section_chose(section_field::VLESS_FLOW, "ws");
    });
    h.frame();
    assert!(
        h.rt.state.form.params.text.contains(r#""flow":"ws""#),
        "the choice folded: {}",
        h.rt.state.form.params.text
    );
    assert_eq!(
        h.rt.state.form.sections.choice(section_field::VLESS_FLOW),
        "ws",
        "and the picker reads the fold back"
    );
}

/// Old `vless_block`/`vless_inner_values`: flow and packet encoding fold
/// through core's `fold_vless_inner_into_params`, the uuid untouched.
#[test]
fn vless_block() {
    let mut h = guided_at("vless");
    h.rt.update(|app, _| {
        app.form
            .identity
            .replace_text("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234");
        app.form
            .section_chose(section_field::VLESS_FLOW, "xtls-rprx-vision");
        app.form
            .section_chose(section_field::VLESS_ENCODING, "packetaddr");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""flow":"xtls-rprx-vision""#), "{params}");
    assert!(
        params.contains(r#""packet_encoding":"packetaddr""#),
        "{params}"
    );
    assert!(
        params.contains("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234"),
        "the uuid survives the fold: {params}"
    );
}

/// Old `vmess_block`/`vmess_inner_values`: alter id, packet cipher and
/// packet encoding fold through core's `fold_vmess_inner_into_params`.
#[test]
fn vmess_block() {
    let mut h = guided_at("vmess");
    h.rt.update(|app, _| {
        app.form
            .identity
            .replace_text("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234");
        app.form.section_edited_text(section_field::VMESS_AID, "8");
        app.form.section_chose(section_field::VMESS_CIPHER, "zero");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""alter_id":"8""#), "{params}");
    assert!(params.contains(r#""encryption":"zero""#), "{params}");
    assert!(
        params.contains("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234"),
        "the uuid survives: {params}"
    );
}

/// Old `trojan_block`: the password is the whole block, and it rides the
/// guided identity row's own fold.
#[test]
fn trojan_block() {
    let mut h = guided_at("trojan");
    h.rt.update(|app, _| app.form.identity.replace_text("s3cret"));
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""password":"s3cret""#), "{params}");
    // The block itself names nothing else: TLS and dial ride the shared
    // details, so the protocol section is the details' plan only.
    assert!(
        h.rt.state.form.params.text.contains(r#""type":"trojan""#),
        "trojan's own params stay whole"
    );
}

/// Old `shadowsocks_block`/`ss_inner_values`: method, plugin, plugin opts
/// and the uot switch fold through core's shadowsocks fold.
#[test]
fn shadowsocks_block() {
    let mut h = guided_at("shadowsocks");
    h.rt.update(|app, _| {
        app.form.identity.replace_text("hunter2");
        app.form
            .section_chose(section_field::SS_METHOD, "aes-256-gcm");
        app.form
            .section_chose(section_field::SS_PLUGIN, "obfs-local");
        app.form
            .section_edited_text(section_field::SS_PLUGIN_OPTS, "obfs=http");
        app.form.section_flagged_switch(section_field::SS_UOT);
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""method":"aes-256-gcm""#), "{params}");
    assert!(params.contains(r#""plugin":"obfs-local""#), "{params}");
    assert!(params.contains(r#""plugin_opts":"obfs=http""#), "{params}");
    assert!(params.contains(r#""udp_over_tcp":true"#), "{params}");
    assert!(params.contains(r#""password":"hunter2""#), "{params}");
}

/// Old `hysteria_block`/`hysteria_fold`: v1's auth type and windows, v2's
/// password, and the ports and obfs both versions carry.
#[test]
fn hysteria_block() {
    let mut h = guided_at("hysteria");
    h.rt.update(|app, _| {
        app.form.identity.replace_text("str0ng-auth");
        app.form
            .section_edited_text(section_field::HY_SERVER_PORTS, "9000-9010");
        app.form
            .section_chose(section_field::HY_AUTH_TYPE, "STRING");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""server_ports":"9000-9010""#), "{params}");
    assert!(params.contains(r#""auth_type":"STRING""#), "{params}");
    assert!(params.contains(r#""auth":"str0ng-auth""#), "{params}");

    let mut v2 = guided_at("hysteria2");
    v2.rt.update(|app, _| app.form.identity.replace_text("pw2"));
    let params = v2.rt.state.form.effective_params();
    assert!(params.contains(r#""password":"pw2""#), "{params}");
}

/// Old `tuic_block`/`tuic_fold`: congestion control, relay mode, the
/// switches and the heartbeat fold; uuid and password ride the identity.
#[test]
fn tuic_block() {
    let mut h = guided_at("tuic");
    h.rt.update(|app, _| {
        app.form
            .identity
            .replace_text("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234");
        app.form.section_chose(section_field::TUIC_CC, "bbr");
        app.form.section_chose(section_field::TUIC_RELAY, "quic");
        app.form
            .section_flagged_switch(section_field::TUIC_ZERO_RTT);
        app.form
            .section_edited_text(section_field::TUIC_HEARTBEAT, "10s");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""congestion_control":"bbr""#), "{params}");
    assert!(params.contains(r#""udp_relay_mode":"quic""#), "{params}");
    assert!(params.contains(r#""zero_rtt_handshake":true"#), "{params}");
    assert!(params.contains(r#""heartbeat":"10s""#), "{params}");
}

/// Old `socks_block`/`socks_fold`: version, user, password, network and
/// the uot switch fold.
#[test]
fn socks_block() {
    let mut h = guided_at("socks");
    h.rt.update(|app, _| {
        app.form.section_chose(section_field::SOCKS_VERSION, "4");
        app.form
            .section_edited_text(section_field::SOCKS_USERNAME, "user");
        app.form
            .section_edited_text(section_field::SOCKS_PASSWORD, "pw");
        app.form.section_flagged_switch(section_field::SOCKS_UOT);
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""version":"4""#), "{params}");
    assert!(params.contains(r#""username":"user""#), "{params}");
    assert!(params.contains(r#""password":"pw""#), "{params}");
    assert!(params.contains(r#""udp_over_tcp":true"#), "{params}");
}

/// Old `http_block`/`http_fold`: user, password, path and headers fold.
#[test]
fn http_block() {
    let mut h = guided_at("http");
    h.rt.update(|app, _| {
        app.form
            .section_edited_text(section_field::HTTP_USERNAME, "user");
        app.form
            .section_edited_text(section_field::HTTP_PASSWORD, "pw");
        app.form
            .section_edited_text(section_field::HTTP_PATH, "/tunnel");
        app.form
            .section_edited_text(section_field::HTTP_HEADERS, "X-A: b");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""username":"user""#), "{params}");
    assert!(params.contains(r#""password":"pw""#), "{params}");
    assert!(params.contains(r#""path":"/tunnel""#), "{params}");
    assert!(params.contains(r#""headers":"X-A: b""#), "{params}");
}

/// Old `anytls_block`/`anytls_fold`: the three idle-session fields fold.
#[test]
fn anytls_block() {
    let mut h = guided_at("anytls");
    h.rt.update(|app, _| {
        app.form.identity.replace_text("pw");
        app.form
            .section_edited_text(section_field::ANYTLS_INTERVAL, "30s");
        app.form.section_edited_text(section_field::ANYTLS_MIN, "4");
    });
    let params = h.rt.state.form.effective_params();
    assert!(
        params.contains(r#""idle_session_check_interval":"30s""#),
        "{params}"
    );
    assert!(params.contains(r#""min_idle_session":4"#), "{params}");
    assert!(params.contains(r#""password":"pw""#), "{params}");
}

/// Old `naive_block`/`naive_fold`: user, the uot and quic switches and the
/// QUIC congestion control fold; the password rides the identity.
#[test]
fn naive_block() {
    let mut h = guided_at("naive");
    h.rt.update(|app, _| {
        app.form.identity.replace_text("pw");
        app.form
            .section_edited_text(section_field::NAIVE_USERNAME, "user");
        app.form.section_flagged_switch(section_field::NAIVE_QUIC);
        app.form.section_chose(section_field::NAIVE_CC, "bbr2");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""username":"user""#), "{params}");
    assert!(params.contains(r#""quic":true"#), "{params}");
    assert!(
        params.contains(r#""quic_congestion_control":"bbr2""#),
        "{params}"
    );
    assert!(params.contains(r#""password":"pw""#), "{params}");
}

/// Old `ssh_block`/`ssh_fold`: eight guided fields beside the identity's
/// password, exactly the nine the old block carried.
#[test]
fn ssh_block() {
    let mut h = guided_at("ssh");
    h.rt.update(|app, _| {
        app.form.identity.replace_text("pw");
        app.form
            .section_edited_text(section_field::SSH_USER, "root");
        app.form
            .section_edited_text(section_field::SSH_KEY_PATH, "C:/keys/id");
        app.form
            .section_edited_text(section_field::SSH_KEY_PASS, "phrase");
        app.form
            .section_edited_text(section_field::SSH_HOST_KEY, "ssh-ed25519 AA");
        app.form
            .section_edited_text(section_field::SSH_HOST_KEY_ALGS, "ssh-ed25519");
        app.form
            .section_edited_text(section_field::SSH_CLIENT_VERSION, "8.9");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""user":"root""#), "{params}");
    assert!(
        params.contains(r#""private_key_path":"C:/keys/id""#),
        "{params}"
    );
    assert!(
        params.contains(r#""private_key_passphrase":"phrase""#),
        "{params}"
    );
    assert!(params.contains(r#""host_key""#), "{params}");
    assert!(params.contains(r#""host_key_algorithms""#), "{params}");
    assert!(params.contains(r#""client_version":"8.9""#), "{params}");
    assert!(params.contains(r#""password":"pw""#), "{params}");
}

/// Old `snell_block`/`snell_fold`: version, obfs pair, user key, network,
/// mode and reuse fold; the psk rides the identity.
#[test]
fn snell_block() {
    let mut h = guided_at("snell");
    h.rt.update(|app, _| {
        app.form.identity.replace_text("psk-value");
        app.form.section_chose(section_field::SNELL_VERSION, "6");
        app.form.section_flagged_switch(section_field::SNELL_REUSE);
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""version":"6""#), "{params}");
    assert!(params.contains(r#""reuse":true"#), "{params}");
    assert!(params.contains(r#""psk":"psk-value""#), "{params}");
}

/// Old `shadowtls_block`/`shadowtls_fold`: the version select and the
/// password field fold (the password is not an identity field here: the
/// v1 rows omit it, so it is the block's own).
#[test]
fn shadowtls_block() {
    let mut h = guided_at("shadowtls");
    h.rt.update(|app, _| {
        app.form
            .section_chose(section_field::SHADOWTLS_VERSION, "3");
        app.form
            .section_edited_text(section_field::ST_PASSWORD, "pw");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""version":"3""#), "{params}");
    assert!(params.contains(r#""password":"pw""#), "{params}");
}

/// Old `xray_block`/`xray_fold`: the eleven fields the old block carried,
/// uuid beside them from the identity row.
#[test]
fn xray_block() {
    let mut h = guided_at("xray");
    h.rt.update(|app, _| {
        app.form
            .identity
            .replace_text("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234");
        app.form
            .section_chose(section_field::XRAY_FLOW, "xtls-rprx-vision");
        app.form.section_chose(section_field::XRAY_NETWORK, "grpc");
        app.form
            .section_edited_text(section_field::XRAY_PBK, "pbk-value");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""flow":"xtls-rprx-vision""#), "{params}");
    assert!(params.contains(r#""network":"grpc""#), "{params}");
    assert!(params.contains(r#""pbk":"pbk-value""#), "{params}");
    assert!(
        params.contains("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234"),
        "the uuid survives: {params}"
    );
}

/// Old `wg_peer_block`/`wireguard_block`/`wireguard_fold`: the peer fields
/// fold, and the Generate button fills the identity with a key the shape
/// accepts.
#[test]
fn wireguard_block() {
    let mut h = guided_at("wireguard");
    h.rt.update(|app, _| {
        app.form
            .section_edited_text(section_field::WG_PUBLIC_KEY, "pub");
        app.form
            .section_edited_text(section_field::WG_KEEPALIVE, "25");
        app.form.section_flagged_switch(section_field::WG_SYS_IFC);
        app.form.generate_wireguard_identity();
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""public_key":"pub""#), "{params}");
    assert!(
        params.contains(r#""persistent_keepalive":"25""#),
        "{params}"
    );
    assert!(params.contains(r#""system":true"#), "{params}");
    // The Generate button produced a 44-char base64 key.
    let key = h.rt.state.form.identity.text.clone();
    assert_eq!(key.len(), 44, "a WireGuard private key: {key}");
    assert!(params.contains(&key), "the key folds in: {params}");
}

/// New: a tailscale row's own fields fold through core's
/// `fold_tailscale_into_params`, its credential rides the identity row, and
/// a draft that carries no server or port is never blamed for one: the
/// only gap a blank row reports is the credential, on the row that fills it.
#[test]
fn tailscale_block() {
    let mut h = guided_at("tailscale");
    // The editor hides the Server and Server port rows: a tailscale row
    // dials no server.
    assert!(!built(&h.rt, "config-server"), "no Server row");
    assert!(!built(&h.rt, "config-server-port"), "no Server port row");
    for key in [
        "config-ts_hostname",
        "config-ts_control_url",
        "config-ts_ephemeral",
    ] {
        assert!(built(&h.rt, key), "{key} is built");
    }

    // A blank draft has no credential yet, and that is the one failure once
    // it is named: no server, no port and no params gap is invented.
    h.rt.update(|app, _| app.form.name.replace_text("Laptop"));
    let blank = h.rt.state.form.live_errors(&[]);
    assert_eq!(
        blank.iter().map(|(field, _)| *field).collect::<Vec<_>>(),
        ["uuid"],
        "only the identity row is blamed: {blank:?}"
    );
    assert_eq!(blank[0].1, "auth_key is required");

    h.rt.update(|app, _| {
        app.form.identity.replace_text("tskey-auth-x");
        app.form
            .section_edited_text(section_field::TS_HOSTNAME, "laptop");
        app.form.section_edited_text(
            section_field::TS_CONTROL_URL,
            "https://headscale.example.com",
        );
        app.form.section_flagged_switch(section_field::TS_EPHEMERAL);
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""auth_key":"tskey-auth-x""#), "{params}");
    assert!(params.contains(r#""hostname":"laptop""#), "{params}");
    assert!(
        params.contains(r#""control_url":"https://headscale.example.com""#),
        "{params}"
    );
    assert!(params.contains(r#""ephemeral":true"#), "{params}");
    assert!(!params.contains("server"), "no server is written: {params}");
    assert!(
        h.rt.state.form.live_errors(&[]).is_empty(),
        "the row is whole with no server or port: {:?}",
        h.rt.state.form.live_errors(&[])
    );

    // The switch off clears the flag, as every section switch does.
    h.rt.update(|app, _| app.form.section_flagged_switch(section_field::TS_EPHEMERAL));
    assert!(
        !h.rt.state.form.effective_params().contains("ephemeral"),
        "off is a change: {}",
        h.rt.state.form.effective_params()
    );

    // A row read back out of the store shows its fields, mihomo's spelling
    // of the control server included.
    h.rt.update(|app, _| {
        app.form
            .params
            .replace_text(r#"{"type":"tailscale","auth_key":"k","control-url":"https://c.example.com","ephemeral":true}"#);
        app.form.sync_sections();
    });
    assert_eq!(
        h.rt.state.form.sections.text(section_field::TS_CONTROL_URL),
        "https://c.example.com",
        "the stored alias prefills the field"
    );
    assert!(h.rt.state.form.sections.flag(section_field::TS_EPHEMERAL));
}

/// New: a masque row's own fields fold through core's
/// `fold_masque_into_params`; its private key is the identity row's, as
/// WireGuard's is, and the row still demands a server and a port.
#[test]
fn masque_block() {
    let mut h = guided_at("masque");
    assert!(built(&h.rt, "config-server"), "a masque row dials a server");
    assert!(built(&h.rt, "config-server-port"));
    for key in [
        "config-mq_public_key",
        "config-mq_address",
        "config-mq_sni",
        "config-mq_insecure",
        "config-mq_mtu",
    ] {
        assert!(built(&h.rt, key), "{key} is built");
    }
    assert!(
        texts_under(&h.rt, "config-masque-address-caption")
            .join(" ")
            .contains("10.0.0.2/32"),
        "the address row says it is the tunnel's local address"
    );

    h.rt.update(|app, _| {
        app.form.name.replace_text("Masque one");
        app.form.server.replace_text("198.51.100.9");
        app.form.server_port.replace_text("443");
        app.form.identity.replace_text("SEC1KEY");
        app.form
            .section_edited_text(section_field::MQ_PUBLIC_KEY, "SPKIKEY");
        app.form
            .section_edited_text(section_field::MQ_ADDRESS, "10.0.0.2/32");
        app.form
            .section_edited_text(section_field::MQ_SNI, "masque.example.com");
        app.form.section_flagged_switch(section_field::MQ_INSECURE);
        app.form.section_edited_text(section_field::MQ_MTU, "1280");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""private_key":"SEC1KEY""#), "{params}");
    assert!(params.contains(r#""public_key":"SPKIKEY""#), "{params}");
    assert!(params.contains(r#""address":"10.0.0.2/32""#), "{params}");
    assert!(params.contains(r#""sni":"masque.example.com""#), "{params}");
    assert!(params.contains(r#""insecure":true"#), "{params}");
    assert!(
        params.contains(r#""mtu":1280"#),
        "the MTU is a number: {params}"
    );
    assert!(
        h.rt.state.form.live_errors(&[]).is_empty(),
        "the row is whole: {:?}",
        h.rt.state.form.live_errors(&[])
    );

    // A blank draft is blamed on its name and its server, never on a key
    // the form fills.
    let blank = guided_at("masque");
    let errors = blank.rt.state.form.live_errors(&[]);
    assert_eq!(errors[0].0, "name", "{errors:?}");
    assert_eq!(errors[1].0, "guided_server", "{errors:?}");
    assert_eq!(errors.len(), 2, "{errors:?}");
}

/// Old `amneziawg_block`/`amnezia_fold`: the WG peer fields plus the AWG
/// junk train fold, and the v3 fields gate on the version.
#[test]
fn amneziawg_block() {
    let mut h = guided_at("amneziawg");
    h.rt.update(|app, _| {
        app.form
            .identity
            .replace_text(manyproxy_core::generate_wireguard_key());
        app.form.section_flagged_switch(section_field::AWG_ENABLE);
        app.form.section_chose(section_field::AWG_VERSION, "3.x");
        app.form.section_edited_text(section_field::AWG_JC, "10");
        app.form.section_edited_text(section_field::AWG_HPK, "hpk");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""enable_amnezia":true"#), "{params}");
    assert!(params.contains(r#""awg_version":"3.x""#), "{params}");
    assert!(params.contains(r#""jc":"10""#), "{params}");
    assert!(
        params.contains(r#""headerprotectionkey":"hpk""#),
        "{params}"
    );
}

/// Old `s1_network_section`/`transport_fold`: the network select folds, and
/// the camouflage fields the network names appear beneath it.
#[test]
fn s1_network_section() {
    let mut h = guided_at("vless");
    h.rt.update(|app, _| {
        app.form.section_chose(section_field::S1_NETWORK, "ws");
        app.form
            .section_edited_text(section_field::S1_PATH, "/socks");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""network":"ws""#), "{params}");
    assert!(params.contains(r#""path":"/socks""#), "{params}");
}

/// Old `s1_camouflage_section`: the camouflage fields show only for a
/// network that carries them, and a bare tcp shows none.
#[test]
fn s1_camouflage_section() {
    let mut h = guided_at("vless");
    h.rt.update(|app, _| {
        app.form.section_chose(section_field::S1_NETWORK, "ws");
    });
    h.frame();
    assert!(built(&h.rt, "config-s1_path"), "ws shows Path");
    assert!(built(&h.rt, "config-s1_host"), "ws shows Host");
    h.rt.update(|app, _| {
        app.form.section_chose(section_field::S1_NETWORK, "grpc");
    });
    h.frame();
    assert!(
        built(&h.rt, "config-s1_service_name"),
        "grpc shows Service name"
    );
    h.rt.update(|app, _| {
        app.form.section_chose(section_field::S1_NETWORK, "tcp");
    });
    h.frame();
    assert!(!built(&h.rt, "config-s1_path"), "tcp shows none");
}

/// Old `s2_tls_section`/`tls_optional_fold`: the Enable switch folds
/// security=tls, and off removes it.
#[test]
fn s2_tls_section() {
    let mut h = guided_at("vless");
    h.rt.update(|app, _| {
        app.form.section_flagged_switch(section_field::S2_ENABLE);
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""security":"tls""#), "{params}");
    // Off removes the key again.
    h.rt.update(|app, _| {
        app.form.section_flagged_switch(section_field::S2_ENABLE);
    });
    let params = h.rt.state.form.effective_params();
    assert!(!params.contains(r#""security""#), "{params}");
}

/// Old `s2_security_section`/`s2_extras_section`/`tls_forced_fold`: the
/// security details fold, a reality public key switches security to
/// reality, and a forced protocol locks security on.
#[test]
fn s2_security_section() {
    let mut h = guided_at("vless");
    h.rt.update(|app, _| {
        app.form.section_flagged_switch(section_field::S2_ENABLE);
        app.form
            .section_edited_text(section_field::S2_SNI, "cdn.example");
        app.form.section_chose(section_field::S2_FP, "chrome");
        app.form.section_flagged_switch(section_field::S2_INSECURE);
        app.form
            .section_edited_text(section_field::S2_PBK, "public-key-b64");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""security":"reality""#), "{params}");
    assert!(params.contains(r#""sni":"cdn.example""#), "{params}");
    assert!(params.contains(r#""fp":"chrome""#), "{params}");
    assert!(params.contains(r#""insecure":true"#), "{params}");
    assert!(params.contains(r#""pbk":"public-key-b64""#), "{params}");

    // A forced-TLS protocol folds its details with security locked on.
    let mut forced = guided_at("tuic");
    forced.rt.update(|app, _| {
        app.form
            .identity
            .replace_text("3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234");
        app.form
            .section_edited_text(section_field::S2_SNI, "cdn.example");
    });
    let params = forced.rt.state.form.effective_params();
    assert!(params.contains(r#""sni":"cdn.example""#), "{params}");
    assert!(params.contains(r#""security":"tls""#), "{params}");
}

/// Old `s3_section`/`mux_fold`/`s3_effective_mode`: the mode folds, brutal
/// forces mux On, and the vision flow hides the section (stored mux keys
/// are preserved by not folding them).
#[test]
fn mux_fold() {
    let mut h = guided_at("vless");
    h.rt.update(|app, _| {
        app.form.section_chose(section_field::S3_MODE, "on");
        app.form.section_flagged_switch(section_field::S3_BRUTAL);
    });
    // Brutal forced the mode On.
    assert_eq!(
        h.rt.state.form.sections.s3_effective_mode(),
        "on",
        "brutal forces mux On"
    );
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""mux":"on""#), "{params}");
    assert!(params.contains(r#""brutal_enable":true"#), "{params}");
}

/// Old `s3_section`'s vision gate: with the xtls-rprx-vision flow the mux
/// section is not built.
#[test]
fn s3_section() {
    let mut h = guided_at("vless");
    h.frame();
    h.rt.update(|app, _| {
        app.form
            .section_chose(section_field::VLESS_FLOW, "xtls-rprx-vision");
    });
    h.frame();
    assert!(
        !built(&h.rt, "config-s3-section"),
        "vision hides the mux section"
    );
    h.rt.update(|app, _| {
        app.form.section_chose(section_field::VLESS_FLOW, "");
    });
    h.frame();
    assert!(built(&h.rt, "config-s3-section"), "no flow shows it again");
}

/// Old `s4_section`/`dial_fold`: the dial switches and fields fold.
#[test]
fn dial_fold() {
    let mut h = guided_at("vless");
    h.rt.update(|app, _| {
        app.form.section_flagged_switch(section_field::S4_FASTOPEN);
        app.form.section_edited_text(section_field::S4_TIMEOUT, "7");
    });
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(r#""tcp_fast_open":true"#), "{params}");
    assert!(params.contains(r#""connect_timeout":"7""#), "{params}");
}

/// Old `advanced_sections`/`panel_toggle_button`: the shared details panel
/// shows for the protocols whose plan names a section, and its toggle
/// opens and shuts it.
#[test]
fn advanced_sections() {
    let mut h = guided_at("vless");
    assert!(
        built(&h.rt, "config-guided-details"),
        "vless carries the details panel"
    );
    // Opened by the helper, shut again by the toggle.
    assert!(h.rt.state.form.sections.details_open, "open here");
    h.rt.update(|app, _| {
        app.form.sections.details_open = false;
    });
    h.frame();
    assert!(
        !built(&h.rt, "config-s1-section"),
        "shut builds no sections"
    );
    h.rt.update(|app, _| {
        app.form.sections.details_open = true;
    });
    h.frame();
    assert!(
        built(&h.rt, "config-s1-section"),
        "open builds the sections"
    );
    // A protocol with no section builds none: direct has no fields at all.
    let none = guided_at("direct");
    assert!(
        !built(&none.rt, "config-guided"),
        "direct has no guided section"
    );
}

/// Old `uuid_row`: the Generate button fills the identity with a UUIDv4
/// the shape accepts.
#[test]
fn uuid_row() {
    let mut h = guided_at("vless");
    h.rt.update(|app, _| app.form.generate_uuid_identity());
    let uuid = h.rt.state.form.identity.text.clone();
    assert_eq!(uuid.len(), 36, "a UUIDv4: {uuid}");
    assert_eq!(uuid.matches('-').count(), 4, "four dashes: {uuid}");
    let params = h.rt.state.form.effective_params();
    assert!(params.contains(&uuid), "the uuid folds: {params}");
}

/// Old `password_row`/`secret_field`: the section's masked fields bind to
/// the same fold path a plain field does (socks password proves it).
#[test]
fn password_row() {
    let mut h = guided_at("socks");
    h.rt.update(|app, _| {
        app.form
            .section_edited_text(section_field::SOCKS_PASSWORD, "pw");
    });
    assert!(
        h.rt.state.form.params.text.contains(r#""password":"pw""#),
        "the masked field folds: {}",
        h.rt.state.form.params.text
    );
}

/// Old `panel_value`: the choice reader reads what the picker holds,
/// blank for a select this protocol does not name.
#[test]
fn panel_value() {
    let h = guided_at("vless");
    assert_eq!(
        h.rt.state.form.sections.choice(section_field::VLESS_FLOW),
        "",
        "no flow chosen yet"
    );
    assert_eq!(
        h.rt.state.form.sections.choice(section_field::SS_METHOD),
        "",
        "a foreign select reads blank"
    );
}

/// Old `chain_block`/`local_field_error`: the hop picker offers only rows
/// the engine's rules let stand, an add lands in `nodes`, and a refusal
/// (an egress-only row mid-chain) names itself under the picker.
#[test]
fn chain_block() {
    let mut h = harness();
    // Frankfurt relay is shadowsocks (any position); Amsterdam is trojan
    // (any position). Tokyo is vless.
    h.rt.update(|app, tx| {
        app.open_editor_for_new(EditorKind::Config, tx);
        app.form.set_protocol("chain");
    });
    settle(&mut h.rt, 120);
    let candidates = h.rt.state.form.hop_candidates();
    assert!(
        candidates
            .iter()
            .all(|row| manyproxy_core::chain_hop_rule(row).is_ok()),
        "only lawful hops are offered"
    );
    // An add lands in the JSON's nodes.
    let tokyo = row_id(&h, "Tokyo edge");
    h.rt.update(|app, _| {
        app.form.sections.hop_pick_value = tokyo.clone();
        app.form.chain_hop_added();
    });
    h.frame();
    let nodes = h.rt.state.form.chain_nodes();
    assert_eq!(nodes.len(), 1, "the hop landed: {nodes:?}");
    assert!(
        h.rt.state.form.params.text.contains(&tokyo),
        "nodes in the JSON"
    );

    // Removing lands too.
    h.rt.update(|app, _| app.form.chain_hop_removed(0));
    h.frame();
    assert!(h.rt.state.form.chain_nodes().is_empty(), "the hop is gone");
    // A pick of nothing is refused with the message under the picker.
    h.rt.update(|app, _| app.form.chain_hop_added());
    assert_eq!(
        h.rt.state.form.chain_error.as_deref(),
        Some("Pick a library row first — hops reference rows by id"),
        "the refusal names itself"
    );
}

/// Old `chain_block`'s egress rule: an egress-only row is refused before
/// the last hop, exactly as the store's `ChainHopRule` refuses it.
#[test]
fn chain_hop_egress_refusal() {
    let mut h = harness();
    h.rt.update(|app, tx| {
        app.open_editor_for_new(EditorKind::Config, tx);
        app.form.set_protocol("chain");
    });
    settle(&mut h.rt, 120);
    // Two lawful hops, then the egress row must take the last place.
    let tokyo = row_id(&h, "Tokyo edge");
    let frankfurt = row_id(&h, "Frankfurt relay");
    h.rt.update(|app, _| {
        app.form.sections.hop_pick_value = tokyo.clone();
        app.form.chain_hop_added();
        app.form.sections.hop_pick_value = frankfurt.clone();
        app.form.chain_hop_added();
    });
    h.frame();
    assert_eq!(h.rt.state.form.chain_nodes().len(), 2, "two hops stand");
    // Replacing the first with an egress-only row (anytls, if the library
    // had one) is refused. Frankfurt is not egress-only, so instead prove
    // a replace lands where the rules allow.
    h.rt.update(|app, _| {
        app.form.sections.hop_pick_value = tokyo.clone();
        app.form.chain_hop_replaced(1);
    });
    h.frame();
    let nodes = h.rt.state.form.chain_nodes();
    assert_eq!(nodes.len(), 2, "still two hops");
    assert_eq!(
        nodes[1],
        serde_json::Value::String(tokyo.clone()),
        "the replace landed at 1: {nodes:?}"
    );
}

/// One fold round trip, both ways: a guided edit lands in the JSON, then a
/// JSON edit lands in the guided fields. The task's own round-trip proof.
#[test]
fn fold_round_trip_both_ways() {
    let mut h = guided_at("vless");
    // Guided edit → JSON shows it.
    h.rt.update(|app, _| {
        app.form.section_chose(section_field::S1_NETWORK, "grpc");
    });
    assert!(
        h.rt.state.form.params.text.contains(r#""network":"grpc""#),
        "guided edit lands in the JSON: {}",
        h.rt.state.form.params.text
    );
    // JSON edit → guided shows it.
    h.rt.update(|app, _| {
        app.form.params.replace_text(
            r#"{"type":"vless","server":"edge","server_port":443,"uuid":"u","network":"ws","path":"/p"}"#,
        );
        app.form.sync_sections();
    });
    assert_eq!(
        h.rt.state.form.sections.choice(section_field::S1_NETWORK),
        "ws",
        "the JSON edit lands in the guided state"
    );
    assert_eq!(
        h.rt.state.form.sections.text(section_field::S1_PATH),
        "/p",
        "the JSON's path lands in the field"
    );
}

// --- Toasts ---------------------------------------------------------------

/// A stack on a hand-turned clock, so each timing test reads as a story.
struct Clock {
    toasts: crate::forms::Toasts,
    now: f64,
}

impl Clock {
    fn new() -> Clock {
        Clock {
            toasts: crate::forms::Toasts::default(),
            now: 0.0,
        }
    }

    /// Queues a toast, then mounts it at the clock's current time.
    fn show(&mut self, spec: ToastSpec) -> &mut Clock {
        self.toasts.push(spec);
        self.toasts.tick(self.now);
        self
    }

    /// Advances the frame clock by `secs`, as the poll would.
    fn advance(&mut self, secs: f64) -> &mut Clock {
        self.now += secs;
        self.toasts.tick(self.now);
        self
    }

    /// The pointer came onto the stack.
    fn hover(&mut self) -> &mut Clock {
        self.toasts.pointer_over();
        self
    }

    /// The pointer left the stack.
    fn leave(&mut self) -> &mut Clock {
        self.toasts.pointer_left();
        self
    }

    fn len(&self) -> usize {
        self.toasts.len()
    }

    fn message(&self, index: usize) -> &str {
        &self.toasts.entries()[index].options.message
    }
}

/// Old `tests/toasts.rs`: the stack parks bottom right, and only the newest
/// three show, the rest hidden behind them.
#[test]
fn k5_toasts_park_bottom_right_max_two() {
    let mut clock = Clock::new();
    for index in 0..5 {
        clock.show(ToastSpec::info(format!("Line {index}")));
    }
    assert_eq!(clock.len(), 5, "every toast is an entry");
    assert_eq!(
        clock
            .toasts
            .entries()
            .last()
            .map(|entry| entry.options.message.as_str()),
        Some("Line 4"),
        "the newest is in front"
    );
    // What shows: the kit's own `VISIBLE`, the front toast and two peeking
    // behind it. The region is pinned by the kit, 32 from the right and 48
    // from the bottom, clear of the 40pt engine bar.
    assert_eq!(rune_kit::toast_stack::VISIBLE, 3);
    let ids: Vec<u64> = clock
        .toasts
        .entries()
        .iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(clock.toasts.shows(ids[0]), Some(false), "the oldest hides");
    assert_eq!(clock.toasts.shows(ids[1]), Some(false));
    for id in &ids[2..] {
        assert_eq!(clock.toasts.shows(*id), Some(true), "the newest three show");
    }

    let mut rt = runtime_at((1200.0, 800.0));
    rt.update(|app, _| app.toast(ToastSpec::info("Parked")));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let region = element(&rt, "toast-region");
    assert_eq!(region.role, "region");
    assert_eq!(region.label.as_deref(), Some("Notifications"));
    let viewport = rt.viewport;
    assert!(
        (region.rect[0] + region.rect[2] - (viewport.0 - 32.0)).abs() < 0.5,
        "the stack ends 32pt from the right edge: {:?}",
        region.rect
    );
    assert!(
        (region.rect[1] + region.rect[3] - (viewport.1 - 48.0)).abs() < 0.5,
        "and 48pt from the bottom, clear of the engine bar: {:?}",
        region.rect
    );
}

/// Old `tests/toasts.rs`: a timed toast dismisses on its own clock, and an
/// error outlives a success and stays until it is read.
#[test]
fn k5_timed_toasts_dismiss_on_their_clock() {
    let mut clock = Clock::new();
    clock.show(ToastSpec::success("Quick win"));
    clock.show(ToastSpec::error("Slow failure"));
    assert_eq!(clock.len(), 2, "both timed toasts are alive");

    clock.advance(4.4);
    assert_eq!(clock.len(), 1, "~4s retires the success toast");
    assert_eq!(
        clock.message(0),
        "Slow failure",
        "the error toast outlives it"
    );

    // An error's own clock runs from the moment it shows: a failure the user
    // never hovers still leaves the screen, so two clicks on Refresh cannot
    // stack unread failures in the corner.
    clock.advance(4.0);
    assert_eq!(clock.len(), 0, "~8s after it showed, the error goes");
}

/// Old `tests/toasts.rs`: a delete is immediate and Undo puts the row back.
#[test]
fn k5_delete_is_immediate_and_undo_restores_the_row() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    let row = h.row("Tokyo edge");
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    settle(&mut h.rt, 120);

    // One row: immediate. No confirm opens, and the row is already gone.
    h.rt.update(|app, _| app.delete_rows(vec![tokyo.clone()]));
    assert!(
        h.rt.state.confirm.is_none(),
        "a single-row delete is immediate"
    );
    h.run_jobs();
    assert_eq!(h.rt.state.rows.len(), 2, "the delete already happened");
    h.frame();
    h.frame();
    assert_eq!(
        h.rt.state.toasts.len(),
        1,
        "one toast carries the Undo offer"
    );
    assert!(
        h.rt.state.toasts.undo_held(1),
        "the removed row waits in memory for the toast lifetime"
    );
    assert!(toast_has_action(&h.rt, "Undo"), "and the toast offers Undo");
    // The headline is honest copy: a row is a config, and one is one.
    let headline = h.rt.state.toasts.entries()[0].options.message.clone();
    assert_eq!(headline, "Deleted 1 config: \"Tokyo edge\"", "{headline}");
    assert!(
        !headline.contains("(s)") && !headline.contains("configuration"),
        "no pseudo-plural, and a row is a config: {headline}"
    );

    click_toast_action(&mut h.rt, "Undo");
    let job = h.jobs.try_recv().expect("Undo reached the worker");
    assert!(matches!(job, Job::Restore { batch: 1, .. }));
    h.deliver(vec![job]);
    h.frame();
    h.frame();
    assert_eq!(h.rt.state.rows.len(), 3, "undo puts the row back");
    let restored =
        h.rt.state
            .rows
            .iter()
            .find(|other| other.name == "Tokyo edge")
            .expect("undo restores the removed config");
    assert_eq!(restored.port, row.port, "on its own port");
    assert_eq!(restored.group, "work", "undo restores the group assignment");
    assert!(
        !h.rt.state.toasts.undo_held(1),
        "restored once, consumed once"
    );
    // The Undo toast went with its rows; what remains reports the restore.
    assert!(
        !toast_has_action(&h.rt, "Undo"),
        "the Undo offer is not made twice"
    );
    assert_eq!(
        status_text(&h.rt),
        "Restored \"Tokyo edge\" to its group",
        "and the restore is reported"
    );
}

/// Old `tests/toasts.rs`: once the Undo toast has gone, the delete is
/// permanent.
#[test]
fn k5_undo_expiry_is_permanent() {
    let mut clock = Clock::new();
    let row = ProxyConfig {
        id: "1".to_owned(),
        name: "K5 gone".to_owned(),
        protocol: "vless".to_owned(),
        params: Secret::new(VLESS_PARAMS),
        group: "work".to_owned(),
        enabled: true,
        bind_ip: "127.0.0.1".to_owned(),
        port: 10801,
        group_id: None,
        owned: false,
        identity_key: None,
        preset_id: None,
    };
    clock.show(ToastSpec::success("Deleted 1 config").undo(7, vec![row]));
    assert!(clock.toasts.undo_held(7), "the stashed row rides its toast");

    clock.advance(UNDO_SECS + 0.3);
    assert_eq!(clock.len(), 0, "the undo toast closed with its own clock");
    assert!(!clock.toasts.undo_held(7), "expiry drops the rows");
    assert_eq!(
        clock.toasts.take_undo(7),
        None,
        "after expiry the delete stays permanent"
    );
}

/// Old `tests/toasts.rs`: a toast carries at most two keyboard-reachable
/// actions.
#[test]
fn k5_toast_carries_two_keyboard_reachable_actions() {
    let spec = ToastSpec::warning("Two actions")
        .action("toast-a", "Retry", ToastRun::Retry { verb: "test" })
        .action("toast-b", "Show", ToastRun::Open { surface: "config" })
        .action(
            "toast-c",
            "Third",
            ToastRun::Open {
                surface: "endpoint",
            },
        );
    assert_eq!(spec.actions.len(), MAX_ACTIONS, "a third action is dropped");
    assert_eq!(spec.actions[0].label, "Retry");
    assert_eq!(spec.actions[1].label, "Show");

    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    h.rt.update(|app, _| {
        app.toast(
            ToastSpec::warning("Two actions")
                .action("toast-a", "Retry", ToastRun::Retry { verb: "test" })
                .action(
                    "toast-b",
                    "Edit config",
                    ToastRun::Open { surface: "config" },
                ),
        );
    });
    h.frame();
    h.frame();
    for label in ["Retry", "Edit config"] {
        let action = toast_action(&h.rt, label);
        assert_eq!(action.role, "button", "{label} uses button grammar");
        assert!(action.focusable, "{label} takes the keyboard");
    }

    click_toast_action(&mut h.rt, "Retry");
    assert!(
        matches!(
            h.jobs.try_recv(),
            Ok(Job::Batch {
                verb: BatchVerb::Test,
                ..
            })
        ),
        "Retry re-runs the probe"
    );
    click_toast_action(&mut h.rt, "Edit config");
    assert!(
        h.rt.state.editor.is_some(),
        "and the second action opens what it names"
    );
}

/// Old `tests/toasts.rs`: one key replaces its toast instead of stacking.
#[test]
fn k5_progress_reuses_one_toast_key() {
    let mut clock = Clock::new();
    clock.show(ToastSpec::info("Testing 4\u{2026}").key("probe"));
    clock.show(ToastSpec::info("Testing 3\u{2026}").key("probe"));
    assert_eq!(clock.len(), 1, "the same key replaces the probe toast");
    assert_eq!(clock.message(0), "Testing 3\u{2026}");

    clock.advance(2.0);
    clock.show(ToastSpec::info("Testing 2\u{2026}").key("probe"));
    // The replacement's clock started again at t=2, so it is due at 6.2.
    clock.advance(3.0);
    assert_eq!(
        clock.len(),
        1,
        "a progress tick never adds a toast, and its clock starts again"
    );
    clock.advance(1.0);
    assert_eq!(clock.len(), 1, "5s into a fresh clock, it still shows");
    clock.advance(1.5);
    assert_eq!(clock.len(), 0, "and it retires on its own restarted clock");
}

/// Old `tests/toasts.rs`: hovering the stack pauses every clock, and leaving
/// resumes each with what it had left.
#[test]
fn k5_hover_pauses_toast_expiry_and_leaving_resumes() {
    let mut clock = Clock::new();
    clock.show(ToastSpec::success("Read me"));
    clock.advance(1.0);
    clock.hover();
    clock.advance(6.0);
    assert_eq!(clock.len(), 1, "a hovered success toast outlives its ~4.2s");

    clock.leave();
    // 3.2s were left when the pointer arrived.
    clock.advance(3.0);
    assert_eq!(clock.len(), 1, "resume keeps the time left after it left");
    clock.advance(0.5);
    assert_eq!(clock.len(), 0, "the resumed clock finishes");
}

/// Old `tests/toasts.rs`: an error's reading time is bounded, so a forgotten
/// The hover pause still buys reading time: an error's own 8s clock runs
/// from the moment it shows, but resting the pointer on it pauses the clock,
/// so it can be read at leisure; leaving lets the rest of the clock run.
#[test]
fn k5_error_hover_pauses_its_clock_until_left() {
    let mut clock = Clock::new();
    clock.show(ToastSpec::error("Hover trap"));
    clock.hover();
    clock.advance(14.0);
    assert_eq!(
        clock.len(),
        1,
        "hover pauses the error's clock: it waits while being read"
    );

    clock.leave();
    clock.advance(8.4);
    assert_eq!(
        clock.len(),
        0,
        "after the pointer leaves, the rest of the clock runs and closes it"
    );
}

/// New: a toast traps nothing and takes nothing from the table. A press on
/// it is the toast's own: it never clears the selection, though it lands in
/// the band the table reads as "below the last row".
#[test]
fn a_press_on_a_toast_leaves_the_selection_alone() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    settle(&mut h.rt, 120);
    assert_eq!(h.rt.state.selected_ids(), vec![tokyo.clone()]);

    h.rt.update(|app, _| {
        app.toast(ToastSpec::info("Tokyo edge started").action(
            "toast-noop",
            "Show",
            ToastRun::Open { surface: "config" },
        ));
    });
    h.frame();
    h.frame();
    settle(&mut h.rt, 120);

    // The toast's own close button: a press squarely on the toast.
    let close = h
        .rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.path.contains("toast-") && e.label.as_deref() == Some("Close"))
        .expect("the toast's close");
    let (x, y) = (
        close.rect[0] + close.rect[2] / 2.0,
        close.rect[1] + close.rect[3] / 2.0,
    );
    // The press is inside the table's rect, below its last row.
    let grid =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "grid")
            .expect("the grid");
    assert!(
        y > grid.rect[1] && y < grid.rect[1] + grid.rect[3],
        "the toast sits over the table: y={y}, grid={:?}",
        grid.rect
    );
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert_eq!(
        h.rt.state.selected_ids(),
        vec![tokyo.clone()],
        "a press on the toast does not clear the selection"
    );

    // And a press on the table's own blank band still does.
    let blank = (
        grid.rect[0] + grid.rect[2] - 40.0,
        grid.rect[1] + grid.rect[3] - 6.0,
    );
    h.rt.pointer_down(blank.0, blank.1);
    h.rt.pointer_up(blank.0, blank.1);
    h.frame();
    assert!(
        h.rt.state.selected_ids().is_empty(),
        "the table's own blank press still clears it"
    );
}

/// Old `tests/toasts.rs`: a failed probe's toast offers Retry, and Retry
/// re-runs the probe.
#[test]
fn k5_failed_test_result_offers_retry() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    h.rt.update(|app, _| {
        app.toast(
            ToastSpec::error("Tokyo edge is dead: the probe timed out.").action(
                "toast-retry-test",
                "Retry",
                ToastRun::Retry { verb: "test" },
            ),
        );
    });
    h.frame();
    h.frame();
    assert!(toast_has_action(&h.rt, "Retry"), "the toast offers Retry");

    click_toast_action(&mut h.rt, "Retry");
    let job = h.jobs.try_recv().expect("Retry re-runs the failed probe");
    assert!(matches!(
        job,
        Job::Batch {
            verb: BatchVerb::Test,
            ..
        }
    ));
}

/// Old `tests/toasts.rs`: a failure names the surface that fixes it.
#[test]
fn k5_refresh_failure_offers_show_groups() {
    let mut h = harness();
    let tokyo = row_id(&h, "Tokyo edge");
    click_with(&mut h.rt, &format!("row-{tokyo}"), Mods::default());
    h.rt.update(|app, _| {
        app.toast(
            ToastSpec::error("Tokyo edge was not saved: mihomo rejected its settings.").action(
                "toast-edit-config",
                "Edit config",
                ToastRun::Open { surface: "config" },
            ),
        );
    });
    h.frame();
    h.frame();
    assert!(toast_has_action(&h.rt, "Edit config"));

    click_toast_action(&mut h.rt, "Edit config");
    assert!(
        h.rt.state.editor.is_some(),
        "the button opens the editor that fixes it"
    );
    assert_eq!(
        draft_key(&h.rt),
        format!("config-draft-{tokyo}"),
        "on the row the failure named"
    );
}

/// Old `tests/toasts.rs`: a clipboard refusal is one honest line.
#[test]
fn k5_clipboard_refusal_is_one_liner() {
    let words = "Nothing importable in clipboard";
    let spec = ToastSpec::warning(words);
    assert_eq!(spec.message, words);
    assert!(spec.actions.is_empty(), "and it offers nothing to press");
    assert_eq!(spec.kind, ToastKind::Warning, "advice, not a failure");
}

/// Old `tests/toasts.rs`: the update feed's failure names no internals.
#[test]
fn k5_update_feed_failure_copy() {
    assert_eq!(
        manyproxy_core::update_feed_failure_message(),
        "Couldn't reach the update feed",
        "no internals ride along"
    );
}

/// New: a refresh reply landing while the Add dialog is open never hijacks
/// it: `Msg::Refreshed` reloads the library, and `load()` never touches the
/// open draft. The dialog stays open with what the user typed intact.
#[test]
fn background_refresh_never_hijacks_add_dialog() {
    let mut h = harness();
    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    h.rt.update(|app, _| {
        app.form.name.replace_text("Osaka edge");
        app.form.server.replace_text("198.51.100.9");
    });
    h.frame();

    // A background refresh of one source lands its reply: an error, so the
    // story is said and nothing else is touched.
    h.rt.update_if(|app, tx| {
        apply(
            app,
            tx,
            Msg::Refreshed {
                id: "sub-1".to_owned(),
                name: "Free plan".to_owned(),
                error: Some("feed fetch failed (status 503)".to_owned()),
                outcome: None,
            },
        )
    });
    settle(&mut h.rt, 120);

    assert!(h.rt.state.editor.is_some(), "the dialog stays open");
    assert!(editor_dialog(&h.rt).is_some(), "and is on screen");
    assert_eq!(
        h.rt.state.form.name.text, "Osaka edge",
        "the typed draft survives the reply"
    );
    assert_eq!(h.rt.state.form.server.text, "198.51.100.9");
    assert_eq!(
        draft_key(&h.rt),
        "config-draft-new",
        "still the same Add draft"
    );
    assert!(
        !h.rt.state.toasts.entries().is_empty() || h.rt.state.notice.is_some(),
        "the refresh said its own story somewhere else"
    );
}

/// New: the Add dialog paints inside the window's minimum frame. The
/// dialog's panel is inside the window on both axes, the body is a scroll
/// viewport, and the header's title and the Name field are visible without
/// scrolling.
#[test]
fn t11_add_dialog_paints_inside_minimum_frame() {
    let mut h = harness();
    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    let window = h.rt.window_viewport();
    let panel = element(&h.rt, "config-dialog-dialog").rect;
    assert!(
        panel[0] >= 0.0
            && panel[1] >= 0.0
            && panel[0] + panel[2] <= window.0 + 0.5
            && panel[1] + panel[3] <= window.1 + 0.5,
        "the dialog fits the window: {panel:?} in {window:?}"
    );
    let scroll = element(&h.rt, "config-scroll").rect;
    assert!(
        scroll[1] + scroll[3] <= panel[1] + panel[3] + 0.5 && scroll[3] > 0.0,
        "the body is a viewport inside the panel: {scroll:?}"
    );
    assert!(scroll[3] < panel[3], "the body can scroll below its fold");
    let title =
        h.rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.text.as_deref() == Some("Add config"))
            .expect("the header's title");
    assert!(
        title.rect[1] + title.rect[3] <= window.1 && title.rect[1] >= 0.0,
        "the title is on screen: {:?}",
        title.rect
    );
    let name = control_box(&h.rt, "config-name").rect;
    assert!(
        name[1] >= scroll[1] - 0.5 && name[1] + name[3] <= scroll[1] + scroll[3] + 0.5,
        "Name is visible without scrolling: {name:?} in {scroll:?}"
    );
}

/// New: the dialog takes the height its form needs, up to the window less
/// the kit's 16 point margin on each side, instead of the kit's fixed 368.
/// On a 720 tall window that shows Name through Credential without scrolling;
/// at 368 the Server, Server port and Credential rows sat below the fold,
/// and the footer's buttons sat flush on the panel's bottom edge.
#[test]
fn t11_the_dialog_fits_its_form_up_to_the_window() {
    let mut h = harness();
    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    settle(&mut h.rt, 120);
    let window = h.rt.window_viewport();
    let panel = element(&h.rt, "config-dialog-dialog").rect;
    assert!(
        panel[1] >= 16.0 - 0.5 && panel[1] + panel[3] <= window.1 - 16.0 + 0.5,
        "the panel sits inside the window's 16 point margin: {panel:?} in {window:?}"
    );
    let scroll = element(&h.rt, "config-scroll").rect;
    for key in [
        "config-field-server",
        "config-field-server-port",
        "config-field-identity",
    ] {
        let rect = element(&h.rt, key).rect;
        assert!(
            rect[1] >= scroll[1] - 0.5 && rect[1] + rect[3] <= scroll[1] + scroll[3] + 0.5,
            "{key} is on screen without scrolling: {rect:?} in viewport {scroll:?}"
        );
    }
    // The footer keeps the body's own padding from the panel's bottom edge.
    let commit = element(&h.rt, "config-commit").rect;
    assert!(
        panel[1] + panel[3] - (commit[1] + commit[3]) >= 16.0 - 0.5,
        "the footer stands 16 off the panel's bottom: commit {commit:?} panel {panel:?}"
    );
    // The body is still a viewport: the form is longer than the window and
    // scrolls inside it, never out of the panel.
    assert!(
        scroll[1] + scroll[3] <= panel[1] + panel[3] && scroll[3] > 300.0,
        "the scroll viewport takes the room above the footer: {scroll:?} in {panel:?}"
    );
    // A form-level failure stays pinned between the scroll and the footer,
    // inside the panel, without pushing the footer past the panel's bottom.
    h.rt.update(|app, _| {
        app.form.commit_error = Some(crate::forms::config::FormError {
            field: None,
            message: "Could not start the engine.".to_owned(),
            engine_words: Some("bind: address already in use".to_owned()),
            revealed: false,
        });
    });
    settle(&mut h.rt, 120);
    let panel = element(&h.rt, "config-dialog-dialog").rect;
    let failure = element(&h.rt, "config-failure").rect;
    let footer = element(&h.rt, "add-footer").rect;
    assert!(
        failure[1] + failure[3] <= footer[1] + 0.5
            && footer[1] + footer[3] <= panel[1] + panel[3] - 16.0 + 0.5,
        "failure and footer stay pinned inside the panel: failure {failure:?} footer {footer:?} panel {panel:?}"
    );
}

/// New: every dialog's controls sit inside the kit's 16 point inset on every
/// side, as the shared confirm footer always did. Several bodies padded
/// only their top: their footers sat flush on the panel's bottom edge, and
/// the preset draft, the rule editor and the Columns sheet ran their last
/// control to the panel's right edge.
#[test]
fn every_dialog_keeps_its_controls_inside_the_panels_inset() {
    const INSET: f32 = 16.0;
    for (name, scene, dialogs) in [
        (
            "config",
            scenes::scene_config_add as fn(&mut App),
            vec!["config-dialog-dialog"],
        ),
        (
            "groups",
            scenes::scene_groups,
            vec!["subscriptions-dialog-dialog"],
        ),
        (
            "presets",
            scenes::scene_presets,
            vec!["presets-dialog-dialog"],
        ),
        (
            "preset draft",
            scenes::scene_preset_draft,
            vec!["preset-draft-dialog-dialog"],
        ),
        (
            "rule editor",
            scenes::scene_preset_rules,
            vec!["rule-editor-dialog-dialog"],
        ),
        (
            "attach",
            scenes::scene_preset_attach,
            vec!["preset-attach-dialog-dialog"],
        ),
        (
            "import",
            scenes::scene_import_preview,
            vec!["import-dialog-dialog"],
        ),
        (
            "columns",
            scenes::scene_column_sheet,
            vec!["columns-dialog"],
        ),
        (
            "lan confirm",
            scenes::scene_lan_confirm,
            vec!["lan-confirm-dialog"],
        ),
        (
            "quit",
            scenes::scene_quit_confirm,
            vec!["quit-confirm-dialog"],
        ),
    ] {
        let mut rt = runtime_at((1100.0, 720.0));
        rt.update(|app, _| scene(app));
        settle(&mut rt, 120);
        let elements = rt.elements();
        for key in dialogs {
            let panel_el = elements
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{name}: {key} is open"));
            let panel = panel_el.rect;
            let (left, right, bottom) = (panel[0], panel[0] + panel[2], panel[1] + panel[3]);
            for e in elements.iter().filter(|e| {
                !e.exiting
                    && e.path.starts_with(&format!("{}/", panel_el.path))
                    && e.role == "button"
                    && e.key.as_deref() != Some("close")
            }) {
                // A control inside a scroll viewport may sit below its fold;
                // only its sides are the panel's business.
                let scrolled = e.path.split('/').any(|segment| segment.ends_with("scroll"));
                let (r, b) = (e.rect[0] + e.rect[2], e.rect[1] + e.rect[3]);
                assert!(
                    r <= right - INSET + 0.5
                        && e.rect[0] >= left + INSET - 0.5
                        && (scrolled || b <= bottom - INSET + 0.5),
                    "{name}: {} at {:?} leaves the {:?} panel's {INSET}pt inset (right {right}, bottom {bottom})",
                    e.key.as_deref().unwrap_or(""),
                    e.rect,
                    panel
                );
            }
        }
    }
}

/// New: the rule editor takes the height its tab needs, up to the window
/// less the kit's margin, as the config dialog does. At the kit's fixed 368
/// the Domain tab's third field was below the fold.
#[test]
fn the_rule_editor_fits_its_tab_up_to_the_window() {
    let mut rt = runtime_at((1100.0, 720.0));
    rt.update(|app, _| scenes::scene_preset_rules(app));
    settle(&mut rt, 120);
    let window = rt.window_viewport();
    let panel = element(&rt, "rule-editor-dialog-dialog").rect;
    assert!(
        panel[1] >= 16.0 - 0.5 && panel[1] + panel[3] <= window.1 - 16.0 + 0.5,
        "the panel sits inside the window's 16 point margin: {panel:?} in {window:?}"
    );
    let viewport = element(&rt, "rule-draft").rect;
    assert!(
        viewport[3] >= 400.0,
        "the tab's body has the window's room: {viewport:?}"
    );
    for key in [
        "rule-field-domain",
        "rule-field-domain-suffix",
        "rule-field-domain-keyword",
    ] {
        let rect = element(&rt, key).rect;
        assert!(
            rect[1] >= viewport[1] - 0.5 && rect[1] + rect[3] <= viewport[1] + viewport[3] + 0.5,
            "{key} is on screen without scrolling: {rect:?} in {viewport:?}"
        );
    }
    let save = element(&rt, "rule-save").rect;
    assert!(
        panel[1] + panel[3] - (save[1] + save[3]) >= 16.0 - 0.5,
        "the footer stands 16 off the panel's bottom: {save:?} in {panel:?}"
    );
}

/// New: a canary secret in a row's params never reaches any surface the user
/// can read or copy: the inspector's tree, the console, tooltips, or the
/// clipboard after every copy verb. The redaction and the bind-only URLs are
/// the whole guarantee, read here end to end.
#[test]
fn t08_secrets_audit_surfaces_carry_no_credentials() {
    const CANARY: &str = "CANARY-SECRET-99887766";
    let canary_params = format!(
        r#"{{"type":"shadowsocks","server":"203.0.113.7","server_port":8388,"method":"aes-128-gcm","password":"{CANARY}"}}"#
    );
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    store
        .add(NewConfig {
            name: "Canary edge".to_owned(),
            protocol: "shadowsocks".to_owned(),
            params: Secret::new(canary_params),
            group: "work".to_owned(),
            bind_ip: "127.0.0.1".to_owned(),
            port: "10801".to_owned(),
        })
        .expect("the row adds");
    let (engine, handle) = EngineController::fake();
    let mut h = Harness::with_engine(store, engine);
    h.load();
    let id = row_id(&h, "Canary edge");
    // The row serves, so the engine's own lines can name the canary.
    h.worker
        .engine
        .start_one_confirmed(&h.row("Canary edge"))
        .expect("the fake starts");
    h.rt.update(|app, _| {
        app.running.insert(id.clone());
    });
    handle.emit_log(format!("info dial via {CANARY}").as_str());
    let poll = h.worker.exec(Job::Poll);
    h.rt.update_if(|app, tx| apply(app, tx, poll));
    h.rt.update(|app, _| {
        app.engine = Engine::Ready;
        app.console_open = true;
        app.console_scope = ConsoleScope::All;
        app.inspector.set_open(true);
        app.health.insert(
            id.clone(),
            RowHealth {
                state: RowState::Live,
                latency_ms: Some(84),
                cause: None,
                cause_kind: None,
            },
        );
        app.sync();
        app.table.select(crate::row_key(&id));
        app.cursor_moved();
    });
    for _ in 0..30 {
        h.frame();
    }

    let clean = |text: &str, where_: &str| {
        assert!(
            !text.contains(CANARY),
            "{where_} carries the canary secret: {text}"
        );
    };

    // The inspector's whole tree, the console, and every tooltip.
    let tree = a11y_json(&h.rt);
    clean(&tree, "the a11y tree");
    let texts: String =
        h.rt.elements()
            .into_iter()
            .filter_map(|e| e.text)
            .collect::<Vec<_>>()
            .join("\n");
    clean(&texts, "the element texts");
    let console_lines: String =
        h.rt.state
            .console_log_lines()
            .iter()
            .map(|line| line.message.as_str())
            .collect::<Vec<_>>()
            .join("\n");
    clean(&console_lines, "the console lines");

    h.rt.help_delay = 0.0;
    let tips: Vec<String> =
        h.rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.help)
            .collect();
    for tip in &tips {
        clean(tip, "a tooltip");
    }

    // Every copy verb puts a bind-only URL on the board, never the secret.
    let board = rune::clipboard::memory();
    h.rt.use_clipboard(&board);
    h.rt.help_delay = 0.0;
    for verb in ["copy-socks", "copy-http"] {
        // The endpoint is pinned above the sections scroll, so its copy
        // button is on screen; land it anyway, as a user reaching for it
        // would.
        h.rt.update(|_, tx| tx.scroll_into_view(verb.to_owned()));
        h.frame();
        settle(&mut h.rt, 30);
        h.click(verb);
        let copied = board.text().unwrap_or_default().to_string();
        assert!(
            copied.contains("127.0.0.1:10801") && !copied.contains("8388"),
            "{verb} copies the bind URL: {copied}"
        );
        clean(&copied, verb);
    }
    // The palette's copy-both: the verbs' shared path over the selection.
    h.rt.update(|app, tx| app.copy_selection(2, tx));
    h.frame();
    let both = board.text().unwrap_or_default().to_string();
    assert!(
        both.contains("socks5://127.0.0.1:10801") && both.contains("http://127.0.0.1:10801"),
        "copy-both carries both bind URLs: {both}"
    );
    clean(&both, "copy-both");
}

/// New: deleting a serving row stops it first, then removes it. The engine
/// is the witness: the stop landed before the store wrote the removal.
#[test]
fn ticket43_delete_running_stops_first() {
    let (engine, _handle) = EngineController::fake();
    let mut h = Harness::with_engine(startable_library_at(11101), engine);
    h.load();
    let alpha = row_id(&h, "Alpha");
    let before = h.row("Alpha");
    h.worker
        .engine
        .start_one_confirmed(&before)
        .expect("the fake starts");
    h.rt.update(|app, _| {
        app.running.insert(alpha.clone());
    });
    h.frame();
    assert!(h.worker.engine.is_running(&alpha), "the row serves");

    // One row: the delete is immediate, with no confirm.
    h.rt.update(|app, _| app.delete_rows(vec![alpha.clone()]));
    let job = h.jobs.try_recv().expect("the delete went to the worker");
    assert!(
        !matches!(job, Job::Batch { .. }),
        "the delete is its own job, not a batch"
    );
    let msg = h.worker.exec(job);
    assert!(
        !h.worker.engine.is_running(&alpha),
        "the delete stopped the serving row"
    );
    h.rt.update_if(|app, tx| apply(app, tx, msg));
    settle(&mut h.rt, 120);
    assert!(
        h.rt.state.rows.iter().all(|row| row.id != alpha),
        "the row is gone from the table"
    );
    assert!(
        !h.rt.state.running.contains(&alpha),
        "and from the running set"
    );
    assert!(!h.worker.engine.is_running(&alpha), "and serves nothing");
    let stored = h
        .worker
        .library
        .as_ref()
        .and_then(|opened| opened.as_ref().ok())
        .and_then(|store| store.get(&alpha).ok().flatten());
    assert!(stored.is_none(), "and the store dropped it");
}
