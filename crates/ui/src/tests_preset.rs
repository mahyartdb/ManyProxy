//! Routing presets, end to end: the manager from the nav, global default
//! persistence + engine sync, one-click starter templates, the rule editor
//! over the manager, the attach picker from a config, and chain safety refusal
//! when a direct-emitting preset applies.
//!
//! The old interface kept its preset tests in `tests/filters.rs`,
//! `tests/nav.rs`, `tests/engine.rs` and `tests/library.rs`; the old
//! `src/forms/preset.rs`, `src/forms/rules.rs` and `src/preset/mod.rs` held
//! none. Those names are re-earned here, each on the tree and on what the
//! store holds.

use std::sync::mpsc;

use manyproxy_core::preset::{
    builtin_starter_templates, GLOBAL_PRESET_BYPASS_LAN_ID, GLOBAL_PRESET_PROXY_ALL_ID,
};
use manyproxy_core::{FakeHandle, NewConfig, RoutePreset, Secret, Store};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::*;
use dialog_tests::{built, dialogs, element, texts_under, toast_words};

/// Three rows, no preset attached.
fn library() -> Store {
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    for (name, port) in [("Work", "10801"), ("Home", "10802"), ("Spare", "10803")] {
        store
            .add(NewConfig {
                name: name.to_owned(),
                protocol: "shadowsocks".to_owned(),
                params: Secret::new(crate::tests::SS_PARAMS),
                group: "work".to_owned(),
                bind_ip: "127.0.0.1".to_owned(),
                port: port.to_owned(),
            })
            .expect("the row adds");
    }
    store
}

/// A preset in the store, the way the store holds one: its rules judged by
/// core on the way in.
fn add_preset(store: &mut Store, name: &str, rules: serde_json::Value) -> RoutePreset {
    store
        .create_preset(
            name,
            "manual",
            None,
            rules.as_array().expect("rules are an array"),
        )
        .expect("the preset is added")
}

/// The office preset's two rules: one that routes a domain suffix and a
/// source range, one that goes direct.
fn office_rules() -> serde_json::Value {
    serde_json::json!([
        {"action": "route", "name": "Office exit", "domain_suffix": ["corp.example"], "source_ip_cidr": ["10.0.0.0/8"]},
        {"action": "direct"},
    ])
}

fn harness(store: Store) -> Harness {
    let mut h = Harness::new(store);
    h.load();
    h
}

/// Runs every job until the queue is quiet.
fn drain(h: &mut Harness) {
    for _ in 0..8 {
        h.run_jobs();
        if h.jobs.try_recv().is_err() {
            return;
        }
    }
    panic!("the job queue never went quiet");
}

/// A runtime over the window's own hooks, after its first frame.
fn runtime_at(size: (f32, f32), dark: bool) -> Runtime<App> {
    let (jobs, _queue) = mpsc::channel();
    let mut rt = Runtime::new(
        App::new(jobs),
        view,
        size,
        Env {
            system_dark: dark,
            scale: 2.0,
        },
    );
    rt.on_key = Some(on_key);
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt
}

/// Seeds `rt` with the running library and `presets`, as a reply would.
fn seed(rt: &mut Runtime<App>, presets: Vec<RoutePreset>) {
    scenes::scene_running(&mut rt.state);
    rt.state.set_presets(presets);
    rt.frame(1.0 / 60.0);
}

fn escape(rt: &mut Runtime<App>) {
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    settle(&mut *rt, 120);
}

/// The a11y dump of the node keyed `key`, from its opening brace to the
/// start of its `children`: the kit lists a node's states before them.
fn a11y_node(rt: &Runtime<App>, key: &str) -> String {
    let json = rt.accessibility_json().to_string();
    let at = json
        .find(&format!("\"key\":\"{key}\""))
        .unwrap_or_else(|| panic!("{key} is in the a11y tree"));
    let start = json[..at].rfind('{').unwrap_or(0);
    let node = &json[start..];
    let end = node.find("\"children\"").unwrap_or(node.len());
    node[..end].to_owned()
}

/// Whether the a11y node keyed `key` is in `state`: `"checked"`, not
/// `"unchecked"`, which contains it; `"disabled"` as its own word.
fn a11y_state(rt: &Runtime<App>, key: &str, state: &str) -> bool {
    let node = a11y_node(rt, key);
    match state {
        "checked" => {
            node.contains("\"checked\"") && !node.contains("\"unchecked\"")
                || node.contains("\"mixed\"")
        }
        other => node.contains(&format!("\"{other}\"")),
    }
}

/// Scrolls the manager's body until the control keyed `key` is inside its
/// viewport, the way a user reaches a control below the fold: a press lands
/// only on what is in view. `preset-scroll` is the manager's scroll.
fn reveal(h: &mut Harness, key: &str) {
    h.rt.update(|_, tx| tx.scroll_into_view(key.to_owned()));
    h.rt.frame(1.0 / 60.0);
    settle(&mut h.rt, 120);
    let viewport = element(&h.rt, "preset-scroll").rect;
    let rect = element(&h.rt, key).rect;
    assert!(
        rect[1] >= viewport[1] - 0.5 && rect[1] + rect[3] <= viewport[1] + viewport[3] + 0.5,
        "{key} is scrolled into view: {rect:?} in {viewport:?}"
    );
}

/// The texts under the element keyed `key`, joined: one line of copy.
fn words_under(rt: &Runtime<App>, key: &str) -> String {
    texts_under(rt, key).join(" ")
}

/// The preset the store holds under `name`, as the worker would read it.
fn stored(h: &mut Harness, name: &str) -> RoutePreset {
    let Some(Ok(store)) = h.worker.library.as_ref() else {
        panic!("the library is open");
    };
    store
        .list_presets()
        .expect("presets list")
        .into_iter()
        .find(|preset| preset.name == name)
        .unwrap_or_else(|| panic!("{name} is in the store"))
}

/// The preset a stored row uses, by its id.
fn row_preset(h: &mut Harness, name: &str) -> Option<String> {
    let Some(Ok(store)) = h.worker.library.as_ref() else {
        panic!("the library is open");
    };
    store
        .list()
        .expect("rows list")
        .into_iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("{name} is in the store"))
        .preset_id
}

// --- The manager ------------------------------------------------------------

/// Old `tests/nav.rs`: the nav's pinned `Routing presets` opens the presets
/// sheet. It opens as a dialog, carries its own footer, and says the note.
#[test]
fn routing_presets_utility_opens_the_presets_sheet() {
    let mut store = library();
    add_preset(&mut store, "Office", office_rules());
    let mut h = harness(store);
    assert!(!built(&h.rt, "presets-dialog-dialog"), "closed until asked");
    h.click("nav-presets");
    settle(&mut h.rt, 120);
    assert!(
        built(&h.rt, "presets-dialog-dialog"),
        "the nav opens the manager"
    );
    assert_eq!(dialogs(&h.rt), 1);
    assert_eq!(
        element(&h.rt, "presets-dialog-dialog").label.as_deref(),
        Some("Routing presets")
    );
    // The header close and Escape dismiss the manager, so no duplicate Close
    // button crowds the scrollable body.
    assert!(!built(&h.rt, "preset-close"), "no duplicate Close footer");
    assert!(!built(&h.rt, "preset-commit"), "nothing to commit at rest");
    assert!(
        !built(&h.rt, "preset-not-applied-note"),
        "presets are live now; no stale not-applied note"
    );
    assert!(
        built(&h.rt, "preset-global-bypass") && built(&h.rt, "preset-global-proxy-all"),
        "global default options stand at the top"
    );
    // Escape closes it, and the manager keeps nothing.
    escape(&mut h.rt);
    assert_eq!(dialogs(&h.rt), 0, "Escape closes the manager");
    assert!(!h.rt.state.presets_open);
}

/// Old `tests/filters.rs`: the presets dialog opens on its footer, and the
/// list carries each preset's rule count.
#[test]
fn presets_dialog_opens_with_footer() {
    let mut store = library();
    add_preset(&mut store, "Office", office_rules());
    add_preset(
        &mut store,
        "Block ads",
        serde_json::json!([{"action": "reject", "domain_keyword": ["ads"]}]),
    );
    let mut h = harness(store);
    h.rt.update(|app, tx| app.open_presets(tx));
    settle(&mut h.rt, 120);
    assert!(built(&h.rt, "presets-dialog-dialog"));
    assert!(!built(&h.rt, "preset-close"), "header close dismisses it");
    let rows: Vec<String> =
        h.rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.key.as_deref() == Some("preset-row-detail"))
            .filter_map(|e| e.text.clone())
            .collect();
    assert_eq!(
        rows,
        ["2 rules \u{b7} not attached", "1 rule \u{b7} not attached"],
        "each preset's rule count, in the store's order"
    );
}

/// Old `tests/library.rs`: the manager's footer adds a preset, end to end:
/// one press, one write, the draft goes, and the list reads it back.
#[test]
fn honest_footers_add_creates_preset() {
    let mut h = harness(library());
    h.rt.update(|app, tx| app.open_presets(tx));
    settle(&mut h.rt, 120);
    assert!(built(&h.rt, "preset-list-empty"), "no preset yet");
    h.click("preset-new");
    settle(&mut h.rt, 120);
    assert!(built(&h.rt, "preset-name"), "the draft stands");
    assert_eq!(
        element(&h.rt, "preset-commit").label.as_deref(),
        Some("Add preset")
    );
    // A draft with no name cannot be written: the commit says so by being
    // unavailable, and the name field does not blame the user yet.
    assert!(
        a11y_state(&h.rt, "preset-commit", "disabled"),
        "{}",
        a11y_node(&h.rt, "preset-commit")
    );
    assert!(
        !texts_under(&h.rt, "preset-field-name")
            .join(" ")
            .contains("needs a name"),
        "a fresh draft opens clean"
    );
    h.rt.update(|app, _| app.preset_form.name.replace_text("Office"));
    h.frame();
    assert!(
        h.rt.state.preset_form.can_commit(),
        "named: it can be added"
    );
    h.click("preset-commit");
    drain(&mut h);
    assert_eq!(
        h.worker_stored_names(),
        ["Office"],
        "one press writes one preset"
    );
    assert!(built(&h.rt, "presets-dialog-dialog"), "the manager stays");
    assert!(!built(&h.rt, "preset-name"), "and the draft is gone");
    // A new preset is "added", and a preset with no rules says so, as the
    // manager's row does: never a bare count of zero.
    assert!(
        toast_words(&h.rt).contains("\"Office\" added \u{b7} no rules"),
        "{}",
        toast_words(&h.rt)
    );
    let row = stored(&mut h, "Office");
    assert!(
        row.rules().expect("rules").is_empty(),
        "a preset with no rules yet"
    );
}

/// A preset's rules are written with it: two rules added in the editor land
/// in the store as the two rules the draft held, in order, byte for byte.
#[test]
fn a_presets_rules_are_written_with_it() {
    let mut h = harness(library());
    h.rt.update(|app, tx| {
        app.open_presets(tx);
        app.new_preset(tx);
        app.preset_form.name.replace_text("Office");
        app.open_rule_editor(None);
    });
    settle(&mut h.rt, 120);
    // The editor opens on Action: the action is chosen, the rule is named.
    assert_eq!(tabs(&h.rt), ["Action"]);
    h.rt.update(|app, _| {
        app.rule_draft.name.replace_text("Office exit");
        // The combobox's choice, as the kit's choose makes it: the action,
        // then the draft is touched.
        app.rule_draft.action = "route".to_owned();
        app.rule_draft.touch();
        // A field is set where the editor sets it: the field's own place in
        // the draft, which `ATTRIBUTES` fixes.
        for (key, value) in [
            ("domain_suffix", "corp.example"),
            ("source_ip_cidr", "10.0.0.0/8"),
        ] {
            let index = crate::forms::preset::ATTRIBUTES
                .iter()
                .position(|attribute| attribute.key == key)
                .expect("the attribute is one the editor offers");
            app.rule_draft.fields[index].value.replace_text(value);
        }
        app.rule_draft.touch();
    });
    h.frame();
    // Typed in, the rule has Domain and Source beside Action, in core's order.
    assert_eq!(tabs(&h.rt), ["Action", "Domain", "Source"]);
    h.click("rule-save");
    settle(&mut h.rt, 120);
    assert_eq!(
        dialogs(&h.rt),
        2,
        "Save rule returns to the draft dialog over the manager"
    );
    // A named rule reads as its name, then what it matches.
    assert_eq!(
        texts_under(&h.rt, "preset-rule-summary"),
        ["Office exit \u{b7} domain_suffix corp.example, source_ip_cidr 10.0.0.0/8"]
    );
    h.click("preset-commit");
    drain(&mut h);
    let rules = stored(&mut h, "Office").rules().expect("rules");
    assert_eq!(rules.len(), 1, "one rule stored");
    assert_eq!(
        rules[0],
        serde_json::json!({
            "action": "route",
            "name": "Office exit",
            "domain_suffix": ["corp.example"],
            "source_ip_cidr": ["10.0.0.0/8"],
        })
    );
}

/// Old `tests/filters.rs`: the advanced rule ops rewrite the rules: an action
/// changes, a rule is removed, a rule is added. Here on the draft, which is
/// written when the preset is saved.
#[test]
fn t10_advanced_rule_ops_rewrite_rules_box() {
    let mut store = library();
    add_preset(
        &mut store,
        "Office",
        serde_json::json!([{"action": "direct"}, {"action": "route", "outbound": "tag"}]),
    );
    let mut h = harness(store);
    h.rt.update(|app, tx| {
        app.open_presets(tx);
        let preset = app.presets[0].clone();
        app.edit_preset(&preset, tx);
    });
    settle(&mut h.rt, 120);
    assert_eq!(
        texts_under(&h.rt, "preset-rule-summary"),
        [
            "Rule 1 \u{b7} direct",
            "Rule 2 \u{b7} route \u{b7} outbound tag",
        ]
    );
    // The action changes through the rule editor, and the exit an action may
    // not carry goes with it, as core's `set_rule_action` has it.
    // Edit on the second rule opens the editor on it.
    reveal(&mut h, "preset-rule-edit-1");
    h.click("preset-rule-edit-1");
    settle(&mut h.rt, 120);
    assert_eq!(h.rt.state.rule_draft.action, "route");
    assert_eq!(
        tabs(&h.rt),
        ["Action"],
        "a route with only an exit has Action alone"
    );
    h.rt.update(|app, _| {
        app.rule_draft.action = "direct".to_owned();
        app.rule_draft.touch();
    });
    h.click("rule-save");
    settle(&mut h.rt, 120);
    assert_eq!(
        texts_under(&h.rt, "preset-rule-summary"),
        ["Rule 1 \u{b7} direct", "Rule 2 \u{b7} direct"]
    );
    // Delete drops a rule; Add rule appends a direct one.
    reveal(&mut h, "preset-rule-delete-0");
    h.click("preset-rule-delete-0");
    assert_eq!(
        texts_under(&h.rt, "preset-rule-summary"),
        ["Rule 1 \u{b7} direct"]
    );
    reveal(&mut h, "preset-rule-add");
    h.click("preset-rule-add");
    settle(&mut h.rt, 120);
    assert_eq!(
        dialogs(&h.rt),
        3,
        "Add rule opens the editor over the draft dialog, over the manager"
    );
    h.click("rule-save");
    settle(&mut h.rt, 120);
    assert_eq!(
        texts_under(&h.rt, "preset-rule-summary"),
        ["Rule 1 \u{b7} direct", "Rule 2 \u{b7} direct"]
    );
    // The footer is pinned under the scroll, never inside it: a press on it
    // needs no scroll.
    h.click("preset-commit");
    drain(&mut h);
    assert_eq!(
        stored(&mut h, "Office").rules().expect("rules"),
        vec![
            serde_json::json!({"action": "direct"}),
            serde_json::json!({"action": "direct"}),
        ]
    );
}

/// Old `tests/engine.rs`: a preset is edited and the store holds the new
/// name and the new rules, under the same id.
#[test]
fn ticket43_preset_edit_and_duplicate() {
    let mut store = library();
    let preset = add_preset(
        &mut store,
        "Base",
        serde_json::json!([{"action": "direct"}]),
    );
    let mut h = harness(store);
    h.rt.update(|app, tx| {
        app.open_presets(tx);
        let preset = app.presets[0].clone();
        app.edit_preset(&preset, tx);
        app.preset_form.name.replace_text("Renamed");
    });
    settle(&mut h.rt, 120);
    assert_eq!(
        element(&h.rt, "preset-commit").label.as_deref(),
        Some("Save")
    );
    h.click("preset-commit");
    drain(&mut h);
    let renamed = stored(&mut h, "Renamed");
    assert_eq!(renamed.id, preset.id, "the same preset");
    assert_eq!(renamed.rules().expect("rules").len(), 1);
    assert_eq!(h.worker_stored_names(), ["Renamed"], "no second preset");
    // Cancel on a draft that edits puts the blank draft back.
    h.click(&format!("preset-edit-{}", preset.id));
    settle(&mut h.rt, 120);
    assert_eq!(h.rt.state.preset_form.effective_name(), "Renamed");
    h.click("preset-cancel");
    assert!(!built(&h.rt, "preset-name"), "Cancel takes the draft away");
    assert!(
        built(&h.rt, "presets-dialog-dialog"),
        "and the manager stays"
    );
}

/// Old `tests/filters.rs`: a locked preset renders read-only. Its Edit is
/// unavailable and says why; its rules stay as they are.
#[test]
fn t60_locked_preset_renders_readonly() {
    let mut store = library();
    let preset = add_preset(&mut store, "Locked", office_rules());
    store
        .set_preset_locked(&preset.id, true)
        .expect("lock seeds");
    let mut h = harness(store);
    h.rt.update(|app, tx| app.open_presets(tx));
    settle(&mut h.rt, 120);
    let edit = format!("preset-edit-{}", preset.id);
    assert!(
        a11y_state(&h.rt, &edit, "disabled"),
        "a locked preset's Edit is unavailable: {}",
        a11y_node(&h.rt, &edit)
    );
    assert!(
        !a11y_state(&h.rt, &format!("preset-remove-{}", preset.id), "disabled"),
        "and its Remove is not"
    );
    assert!(
        words_under(&h.rt, &format!("preset-row-{}", preset.id)).contains("locked"),
        "the row says so"
    );
    // The backstop: a caller that asks anyway is refused, and no draft opens.
    let locked = h.rt.state.presets[0].clone();
    h.rt.update(|app, tx| app.edit_preset(&locked, tx));
    settle(&mut h.rt, 120);
    assert!(!built(&h.rt, "preset-name"), "no draft for a locked preset");
    assert!(
        status_text(&h.rt).contains("\"Locked\" is locked"),
        "{}",
        status_text(&h.rt)
    );
    assert_eq!(
        stored(&mut h, "Locked").rules().expect("rules"),
        office_rules().as_array().unwrap().clone(),
        "its rules are as they were"
    );
}

/// Remove confirms with the preset's name and how many configs still use it,
/// on the safe answer; only the confirm's Remove deletes, and it detaches
/// the configs that used it.
#[test]
fn removing_a_preset_confirms_on_the_safe_answer_and_detaches() {
    let mut store = library();
    let preset = add_preset(&mut store, "Office", office_rules());
    let work = h_row_id(&store, "Work");
    let home = h_row_id(&store, "Home");
    store
        .set_config_preset(&work, Some(&preset.id))
        .expect("attach");
    store
        .set_config_preset(&home, Some(&preset.id))
        .expect("attach");
    let mut h = harness(store);
    h.rt.update(|app, tx| app.open_presets(tx));
    settle(&mut h.rt, 120);
    assert!(
        words_under(&h.rt, "preset-row-1").contains("2 rules \u{b7} attached to 2 configs"),
        "{}",
        words_under(&h.rt, "preset-row-1")
    );
    h.click("preset-remove-1");
    settle(&mut h.rt, 120);
    let confirm = element(&h.rt, "remove-preset-confirm-dialog");
    assert_eq!(confirm.label.as_deref(), Some("Remove routing preset"));
    let words = texts_under(&h.rt, "remove-preset-confirm-dialog").join(" ");
    assert!(
        words.contains("Remove routing preset \"Office\"? 2 configs still use it"),
        "{words}"
    );
    assert!(words.contains("Its rules go with it."), "{words}");
    assert!(
        h.rt.state.confirm.is_some(),
        "the store is asked only by the confirm"
    );
    assert!(h.jobs.try_recv().is_err(), "Remove sent nothing yet");
    // Cancel removes nothing, and the row is still attached.
    h.click("remove-preset-cancel");
    settle(&mut h.rt, 120);
    assert_eq!(dialogs(&h.rt), 1, "the confirm is gone, the manager stays");
    assert_eq!(
        row_preset(&mut h, "Work").as_deref(),
        Some(preset.id.as_str())
    );
    // The confirm's Remove detaches both and deletes the preset.
    h.click("preset-remove-1");
    settle(&mut h.rt, 120);
    h.click("remove-preset-remove");
    drain(&mut h);
    assert!(h.worker_stored_names().is_empty(), "the preset is gone");
    assert_eq!(row_preset(&mut h, "Work"), None, "detached");
    assert_eq!(row_preset(&mut h, "Home"), None, "detached");
    assert!(
        toast_words(&h.rt).contains("\"Office\" removed"),
        "{}",
        toast_words(&h.rt)
    );
}

// --- The rule editor --------------------------------------------------------

/// The action control as a reader meets it: the combobox named `Action` on
/// the Action tab. Found by its role and accessible name, not by the kit's
/// own key for its parts.
fn action_control(rt: &Runtime<App>) -> rune::runtime::ElementInfo {
    let tab = element(rt, "rule-tab-action");
    rt.elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.role == "combobox"
                && e.label.as_deref() == Some("Action")
                && e.path.starts_with(&format!("{}/", tab.path))
        })
        .unwrap_or_else(|| panic!("the Action tab has a combobox named Action"))
}

/// Presses the action control's field, as a user would.
fn press_action_control(rt: &mut Runtime<App>) {
    let control = action_control(rt);
    let (x, y) = (
        control.rect[0] + control.rect[2] / 2.0,
        control.rect[1] + control.rect[3] / 2.0,
    );
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

/// The tab labels the rule editor's strip shows, in order.
fn tabs(rt: &Runtime<App>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "tab" && e.path.contains("rule-editor-dialog"))
        .filter_map(|e| e.label.clone())
        .collect()
}

/// Core's `t59_tabs_surface_source_group`, kept honest against
/// `rule_attribute_tabs`: the tabs the editor shows are the tabs core gives
/// the rule as the draft stands, and the keys core groups under Source are
/// the fields on the Source tab.
#[test]
fn t59_tabs_surface_source_group() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    seed(&mut rt, Vec::new());
    rt.update(|app, tx| {
        app.open_presets(tx);
        app.new_preset(tx);
        app.open_rule_editor(None);
    });
    settle(&mut rt, 120);
    // A new rule is a bare `direct`: Action alone, and it is the tab shown.
    assert_eq!(tabs(&rt), ["Action"]);
    assert_eq!(rt.state.rule_draft.tab, 0);
    assert!(built(&rt, "rule-tab-action"), "the Action tab's body");
    let action = action_control(&rt);
    assert_eq!(action.role, "combobox");
    assert!(
        action.focusable,
        "the action control takes the keyboard: {action:?}"
    );
    assert!(built(&rt, "rule-name"), "the rule's name");
    for rule in [
        serde_json::json!({
            "action": "route",
            "source_ip_cidr": ["10.0.0.0/8"],
            "source_ip_is_private": true,
            "source_port": 8080,
            "source_port_range": "1000:2000",
        }),
        serde_json::json!({
            "action": "direct",
            "domain_suffix": ["cn"],
            "source_ip_is_private": true,
        }),
        serde_json::json!({
            "action": "direct",
            "ip_is_private": true,
            "source_port": 8080,
        }),
    ] {
        // The editor's tabs are core's, read from the rule as the draft
        // makes it, and never a list of the editor's own.
        let expected = manyproxy_core::preset::rule_attribute_tabs(&rule);
        rt.update(|app, _| {
            app.rule_draft = crate::forms::RuleDraft::of(Some(0), &rule);
            app.rule_editor = true;
        });
        rt.frame(1.0 / 60.0);
        settle(&mut rt, 60);
        assert_eq!(tabs(&rt), expected, "{rule}");
        // The draft opens on the first tab after Action.
        assert_eq!(rt.state.rule_draft.tab, usize::from(expected.len() > 1));
    }
    // The Source tab holds one typed field for each of core's four keys.
    rt.update(|app, _| {
        app.rule_draft = crate::forms::RuleDraft::of(
            Some(0),
            &serde_json::json!({"action": "route", "source_port": 8080}),
        );
        app.rule_draft.tab = 1;
    });
    rt.frame(1.0 / 60.0);
    let tab = element(&rt, "rule-tab-source");
    let on_source: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.starts_with(&format!("{}/", tab.path)))
        .filter_map(|e| e.key.clone().map(|key| format!("{key} ({})", e.role)))
        .collect();
    for key in [
        "rule-source-ip-cidr",
        "rule-source-ip-is-private",
        "rule-source-port",
        "rule-source-port-range",
    ] {
        assert!(
            built(&rt, key),
            "{key} is a field on Source; on Source: {on_source:?}"
        );
    }
    assert_eq!(
        words_under(&rt, "rule-source-port"),
        "8080",
        "a source port reads back as the number the rule holds"
    );
    // The strip is the kit's tab semantic, named for what it chooses.
    let strip = element(&rt, "rule-tabs");
    let tablist = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting && e.role == "tablist" && e.path.starts_with(&format!("{}/", strip.path))
        })
        .expect("the strip wraps a tablist");
    assert_eq!(tablist.label.as_deref(), Some("Rule attributes"));
}

/// Old `tests/filters.rs`: the editor renders every key core files under a
/// tab as a typed field, and a bare rule renders none.
#[test]
fn t59_editor_folds_render_new_keys() {
    let mut store = library();
    add_preset(
        &mut store,
        "t59-folds",
        serde_json::json!([
            {"action": "route", "source_ip_cidr": ["10.0.0.0/8"], "source_port": 8080},
            {
                "action": "direct",
                "source_ip_is_private": true,
                "source_port_range": "1000:2000",
                "ip_version": 6,
                "invert": true,
                "process_path_regex": "thm\\.exe$",
            },
            {"action": "direct"},
        ]),
    );
    let mut h = harness(store);
    h.rt.update(|app, tx| {
        app.open_presets(tx);
        let preset = app.presets[0].clone();
        app.edit_preset(&preset, tx);
    });
    settle(&mut h.rt, 120);
    assert_eq!(
        tabs_of_rule(&mut h, 1),
        ["Action", "IP", "Process", "Invert", "Source"],
        "core's tab order, not the editor's"
    );
    assert_eq!(
        texts_under(&h.rt, "preset-rule-summary"),
        [
            "Rule 1 \u{b7} route \u{b7} source_ip_cidr 10.0.0.0/8, source_port 8080",
            "Rule 2 \u{b7} direct \u{b7} source_ip_is_private true, source_port_range 1000:2000, ip_version 6, invert true, process_path_regex thm\\.exe$",
            "Rule 3 \u{b7} direct",
        ],
        "a value reads the same whether it is a string or a number, a list or one"
    );
    // Rule 2's tab bodies carry its typed fields, read back. Its Edit is
    // pressed, as a user reaches it, and each tab is picked in turn.
    let edit = "preset-rule-edit-1";
    reveal(&mut h, edit);
    h.click(edit);
    settle(&mut h.rt, 120);
    for (tab, keys) in [
        (
            "Source",
            vec!["rule-source-ip-is-private", "rule-source-port-range"],
        ),
        ("IP", vec!["rule-ip-version"]),
        ("Process", vec!["rule-process-path-regex"]),
        ("Invert", vec!["rule-invert"]),
    ] {
        let index = tabs(&h.rt).iter().position(|t| t == tab).expect("the tab");
        h.click(&format!("rule-tabs/segments/segment{index}"));
        h.frame();
        for key in keys {
            assert!(built(&h.rt, key), "{key} is on {tab}");
        }
    }
    h.click("rule-cancel");
    settle(&mut h.rt, 120);
    // The bare rule has Action alone, and its tab has no attribute field.
    assert_eq!(tabs_of_rule(&mut h, 2), ["Action"]);
}

/// Opens the rule editor on rule `index` and reads its tabs.
fn tabs_of_rule(h: &mut Harness, index: usize) -> Vec<String> {
    let key = format!("preset-rule-edit-{index}");
    reveal(h, &key);
    h.click(&key);
    settle(&mut h.rt, 120);
    let shown = tabs(&h.rt);
    h.click("rule-cancel");
    settle(&mut h.rt, 120);
    shown
}

/// A rule with an action ManyProxy does not serve is refused at intake with
/// core's own error: the editor will not save it, the words are core's, and
/// nothing reaches the preset.
#[test]
fn a_rule_with_an_unknown_action_is_refused_with_cores_error() {
    let mut h = harness(library());
    h.rt.update(|app, tx| {
        app.open_presets(tx);
        app.new_preset(tx);
        app.preset_form.name.replace_text("Office");
        // A preset that came in with an action the store has since dropped.
        app.preset_form.rules = vec![serde_json::json!({"action": "nope"})];
        app.open_rule_editor(Some(0));
    });
    settle(&mut h.rt, 120);
    // The action control says the action is not one it offers.
    assert!(
        words_under(&h.rt, "rule-field-action").contains("does not serve"),
        "{}",
        words_under(&h.rt, "rule-field-action")
    );
    assert_eq!(
        h.rt.state.rule_draft.action, "nope",
        "the draft holds the rule's action as it came"
    );
    h.click("rule-save");
    settle(&mut h.rt, 120);
    assert!(
        built(&h.rt, "rule-editor-dialog-dialog"),
        "the editor stays open on a refusal"
    );
    assert_eq!(dialogs(&h.rt), 3);
    let refusal = words_under(&h.rt, "rule-failure");
    // Core's own sentence, without its `rule N:` prefix: the editor is about
    // one rule.
    let core =
        manyproxy_core::preset::validate_preset_rules(&[serde_json::json!({"action": "nope"})])
            .expect_err("core refuses it")
            .message;
    assert!(
        refusal.contains(&crate::forms::preset::rule_error_words(&core)),
        "{refusal}"
    );
    assert!(refusal.contains("must be one of"), "{refusal}");
    for action in manyproxy_core::preset::VALID_PRESET_ACTIONS {
        assert!(refusal.contains(action), "names {action}: {refusal}");
    }
    assert!(refusal.starts_with("The rule was not saved:"), "{refusal}");
    assert!(
        h.rt.state.preset_form.rules == vec![serde_json::json!({"action": "nope"})],
        "nothing reached the preset: {:?}",
        h.rt.state.preset_form.rules
    );
    // Choosing a served action clears the refusal's cause, and it saves.
    h.rt.update(|app, _| {
        app.rule_draft.action = "direct".to_owned();
        app.rule_draft.touch();
    });
    h.frame();
    assert!(
        !built(&h.rt, "rule-failure"),
        "the refusal goes with the edit"
    );
    h.click("rule-save");
    settle(&mut h.rt, 120);
    assert_eq!(dialogs(&h.rt), 2, "the editor closes onto the draft dialog");
    assert_eq!(
        h.rt.state.preset_form.rules,
        vec![serde_json::json!({"action": "direct"})]
    );
}

/// The action control is constrained to core's list: it offers exactly
/// `VALID_PRESET_ACTIONS`, in core's order, and the DNS-hijack action the
/// t58 scan bans is not among them.
#[test]
fn the_action_control_offers_only_cores_actions() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    seed(&mut rt, Vec::new());
    rt.update(|app, tx| {
        app.open_presets(tx);
        app.new_preset(tx);
        app.open_rule_editor(None);
    });
    settle(&mut rt, 120);
    let options = crate::forms::rules::action_options();
    assert_eq!(
        options
            .iter()
            .map(|option| option.label.as_str())
            .collect::<Vec<_>>(),
        manyproxy_core::preset::VALID_PRESET_ACTIONS,
        "the control's list is core's list"
    );
    // Open the picker and read what it lists.
    press_action_control(&mut rt);
    settle(&mut rt, 120);
    settle(&mut rt, 120);
    let listed: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "option")
        .filter_map(|e| e.label.clone())
        .collect();
    assert_eq!(listed, manyproxy_core::preset::VALID_PRESET_ACTIONS);
    let banned: String = ["hijack", "-dns"].concat();
    assert!(!listed.contains(&banned), "{listed:?}");
}

/// What the action control shows as its chosen action: the text it draws.
fn action_shown(rt: &Runtime<App>) -> String {
    let control = action_control(rt);
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.starts_with(&format!("{}/", control.path)))
        .filter_map(|e| e.text.clone())
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned()
}

/// Choosing an action on the control writes the draft: the option a user
/// picks is the action the rule gets, and the editor's tabs follow it.
#[test]
fn choosing_an_action_on_the_control_changes_the_rule() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    seed(&mut rt, Vec::new());
    rt.update(|app, tx| {
        app.open_presets(tx);
        app.new_preset(tx);
        app.open_rule_editor(None);
    });
    settle(&mut rt, 120);
    assert_eq!(rt.state.rule_draft.action, "direct", "a new rule is direct");
    // The control shows the action the rule has.
    assert_eq!(action_shown(&rt), "direct");
    for action in ["reject", "route", "sniff"] {
        press_action_control(&mut rt);
        settle(&mut rt, 120);
        let option = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.role == "option" && e.label.as_deref() == Some(action))
            .unwrap_or_else(|| panic!("{action} is an option"));
        let (x, y) = (
            option.rect[0] + option.rect[2] / 2.0,
            option.rect[1] + option.rect[3] / 2.0,
        );
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        settle(&mut rt, 120);
        assert_eq!(
            rt.state.rule_draft.action, action,
            "picking {action} writes it"
        );
        assert_eq!(action_shown(&rt), action, "and the control shows it");
        // The picker closed on the pick.
        assert!(
            !rt.state.rule_draft.action_picker.is_open(),
            "{action}: the picker closed"
        );
    }
    assert_eq!(
        rt.state.preset_form.rules.len(),
        0,
        "nothing reaches the preset until Save rule"
    );
}

/// The rule editor keeps what it does not show: an edit through the Action
/// tab leaves an `outbound`, a reject's `method` and an unknown key on the
/// rule.
#[test]
fn an_edit_keeps_the_keys_the_editor_does_not_show() {
    let rule = serde_json::json!({
        "action": "reject",
        "method": "drop",
        "no_drop": true,
        "custom_key": 1,
        "domain_suffix": ["ads.example"],
    });
    let mut draft = crate::forms::RuleDraft::of(Some(0), &rule);
    assert_eq!(draft.tabs(), ["Action", "Domain", "Other"]);
    draft.name.replace_text("Block ads");
    draft.action = "reject".to_owned();
    assert_eq!(draft.to_rule().expect("sound"), {
        let mut kept = rule.clone();
        kept["name"] = serde_json::json!("Block ads");
        kept
    });
    // An action that may not carry an exit loses it, through core.
    draft.action = "direct".to_owned();
    let direct = draft.to_rule().expect("sound");
    assert_eq!(direct["action"], "direct");
    assert_eq!(direct["custom_key"], 1, "an unknown key survives");
    assert_eq!(direct["method"], "drop");
}

// --- Rule sets --------------------------------------------------------------

/// The rule sets a preset references are listed with whether they are
/// staged, and Remove takes the reference out of every rule that names it.
#[test]
fn rule_sets_a_preset_references_are_listed_and_removable() {
    let mut store = library();
    add_preset(
        &mut store,
        "Streaming",
        serde_json::json!([
            {"action": "direct", "rule_set": ["streaming", "ads"]},
            {"action": "reject", "rule_set": ["ads"]},
        ]),
    );
    let mut h = harness(store);
    h.rt.update(|app, tx| {
        app.open_presets(tx);
        let preset = app.presets[0].clone();
        app.edit_preset(&preset, tx);
    });
    settle(&mut h.rt, 120);
    assert_eq!(words_under(&h.rt, "preset-rule-sets-title"), "Rule sets");
    for name in ["streaming", "ads"] {
        assert!(
            built(&h.rt, &format!("preset-rule-set-{name}")),
            "{name} is listed"
        );
        assert!(
            words_under(&h.rt, &format!("preset-rule-set-{name}")).contains("Not staged yet"),
            "{}",
            words_under(&h.rt, &format!("preset-rule-set-{name}"))
        );
    }
    // Taken out of both rules.
    reveal(&mut h, "preset-rule-set-remove-ads");
    h.click("preset-rule-set-remove-ads");
    assert_eq!(
        h.rt.state.preset_form.rule_set_refs(),
        ["streaming"],
        "taken out of both rules"
    );
    assert!(!built(&h.rt, "preset-rule-set-ads"));
    assert_eq!(
        h.rt.state.preset_form.rules,
        vec![
            serde_json::json!({"action": "direct", "rule_set": ["streaming"]}),
            serde_json::json!({"action": "reject"}),
        ],
        "a rule left with no set loses the key"
    );
    // A staged set reads as staged, with who uses it.
    h.rt.update(|app, _| {
        app.rule_sets = vec![manyproxy_core::RuleSetRow {
            id: "7".to_owned(),
            name: "streaming".to_owned(),
            url: "https://rules.example.com/streaming.srs?token=SECRET".to_owned(),
            file_name: "streaming.srs".to_owned(),
            bytes: 2048,
            downloaded_at: 1_700_000_000,
        }];
    });
    h.frame();
    let staged = words_under(&h.rt, "preset-rule-set-streaming");
    assert!(staged.contains("Staged"), "{staged}");
    assert!(staged.contains("2.0 KB"), "{staged}");
    assert!(!staged.contains("SECRET"), "the URL is redacted: {staged}");
}

// --- The attach flow --------------------------------------------------------

/// Old `tests/filters.rs`: attaching and detaching commit to the store, and
/// the attach dialog detaches inline with the rule count.
#[test]
fn preset_attach_and_detach_commit() {
    let mut store = library();
    let preset = add_preset(&mut store, "Office", office_rules());
    let mut h = harness(store);
    let work = h.row("Work").id.clone();
    h.rt.update(|app, _| app.open_attach(&work));
    settle(&mut h.rt, 120);
    assert!(built(&h.rt, "preset-attach-dialog-dialog"));
    assert_eq!(
        element(&h.rt, "preset-attach-dialog-dialog")
            .label
            .as_deref(),
        Some("Routing preset for \"Work\"")
    );
    assert!(
        built(&h.rt, &format!("preset-attach-{}", preset.id)),
        "an unattached preset offers Attach"
    );
    assert!(
        !built(&h.rt, "preset-detach"),
        "no Detach before the attach"
    );
    h.click(&format!("preset-attach-{}", preset.id));
    drain(&mut h);
    assert_eq!(
        row_preset(&mut h, "Work").as_deref(),
        Some(preset.id.as_str())
    );
    assert!(
        built(&h.rt, "preset-detach"),
        "the attached preset offers Detach"
    );
    assert!(
        !built(&h.rt, &format!("preset-attach-{}", preset.id)),
        "and no Attach on it"
    );
    h.click("preset-detach");
    drain(&mut h);
    assert_eq!(row_preset(&mut h, "Work"), None, "inline detach clears");
    assert!(
        built(&h.rt, &format!("preset-attach-{}", preset.id)),
        "Attach is offered again"
    );
    // Detach never touches the preset itself: its rule count survives.
    assert_eq!(stored(&mut h, "Office").rules().expect("rules").len(), 2);
    escape(&mut h.rt);
    assert_eq!(dialogs(&h.rt), 0, "Escape closes the picker");
}

/// Presets are live: manager shows global default, custom presets, collapsible
/// starters, and zero stale "not applied" warnings across manager, attach
/// picker, and inspector.
#[test]
fn preset_manager_shows_global_default_starters_and_no_not_applied_note() {
    let mut store = library();
    let preset = add_preset(&mut store, "Office", office_rules());
    let work = h_row_id(&store, "Work");
    store
        .set_config_preset(&work, Some(&preset.id))
        .expect("attach");
    let mut h = harness(store);
    // The manager.
    h.rt.update(|app, tx| app.open_presets(tx));
    settle(&mut h.rt, 120);
    assert!(
        !built(&h.rt, "preset-not-applied-note"),
        "no stale not-applied note in the manager"
    );
    assert!(built(&h.rt, "preset-global-bypass"));
    assert!(built(&h.rt, "preset-global-proxy-all"));
    assert!(
        a11y_state(&h.rt, "preset-global-bypass", "checked"),
        "Bypass LAN is the default global selection"
    );
    assert!(
        built(&h.rt, "preset-guide-rules") && built(&h.rt, "preset-guide-tip"),
        "compact guide stands at the bottom"
    );
    // Starters open on toggle and show all 5 built-in templates.
    reveal(&mut h, "preset-starters-toggle");
    h.click("preset-starters-toggle");
    settle(&mut h.rt, 120);
    for template in builtin_starter_templates() {
        assert!(
            built(&h.rt, &format!("preset-starter-add-{}", template.id)),
            "starter {} is offered",
            template.id
        );
    }
    h.rt.update(|app, _| app.close_presets());
    h.frame();
    // The attach picker.
    h.rt.update(|app, _| app.open_attach(&work));
    settle(&mut h.rt, 120);
    assert!(
        !built(&h.rt, "preset-not-applied-note"),
        "no stale not-applied note in attach picker"
    );
    assert!(built(&h.rt, "preset-attach-guide"));
    assert!(built(&h.rt, "preset-attach-proxy-all"));
    assert!(built(&h.rt, "preset-attach-proxy-all-btn"));
    h.rt.update(|app, _| app.close_attach());
    h.frame();
    // The inspector's route line shows effective active routing cleanly.
    h.rt.update(|app, _| {
        app.inspector.set_open(true);
        app.select_config(&work);
    });
    h.frame();
    settle(&mut h.rt, 60);
    assert_eq!(
        words_under(&h.rt, "route-preset-text"),
        "Preset \u{b7} Office",
        "attached custom preset reads without stale not-applied suffix"
    );
    let spare = h.row("Spare").id.clone();
    h.rt.update(|app, _| app.select_config(&spare));
    h.frame();
    assert_eq!(
        words_under(&h.rt, "route-preset-text"),
        "Global default (Bypass LAN & localhost)",
        "unattached config shows the active global default"
    );
}

/// Clicking Proxy all in the manager persists the global default in the store
/// and syncs it into `EngineController`.
#[test]
fn switching_global_default_persists_and_syncs_engine() {
    let mut h = harness(library());
    assert_eq!(
        h.worker.engine.global_preset_id(),
        GLOBAL_PRESET_BYPASS_LAN_ID,
        "load syncs BypassLan into engine"
    );
    h.rt.update(|app, tx| app.open_presets(tx));
    settle(&mut h.rt, 120);
    h.click("preset-global-proxy-all");
    drain(&mut h);
    let Some(Ok(store)) = h.worker.library.as_ref() else {
        panic!("the library is open");
    };
    assert_eq!(
        store.global_preset_id().expect("stored global preset"),
        GLOBAL_PRESET_PROXY_ALL_ID,
        "persisted to store"
    );
    assert_eq!(
        h.worker.engine.global_preset_id(),
        GLOBAL_PRESET_PROXY_ALL_ID,
        "synced into EngineController"
    );
    assert_eq!(
        h.rt.state.global_preset_id, GLOBAL_PRESET_PROXY_ALL_ID,
        "reflected on App"
    );
    assert!(
        a11y_state(&h.rt, "preset-global-proxy-all", "checked"),
        "Proxy all card is now selected"
    );
}

/// One-click starter creates a ready-to-use preset with 7 domain-suffix rules
/// and disables its Add button so no duplicate is created.
#[test]
fn one_click_starter_creates_preset_and_attaches() {
    let mut h = harness(library());
    h.rt.update(|app, tx| app.open_presets(tx));
    settle(&mut h.rt, 120);
    reveal(&mut h, "preset-starters-toggle");
    h.click("preset-starters-toggle");
    settle(&mut h.rt, 120);
    reveal(&mut h, "preset-starter-add-ai-dev");
    h.click("preset-starter-add-ai-dev");
    drain(&mut h);
    let created = stored(&mut h, "AI & Dev Tools");
    let rules = created.rules().expect("rules parse");
    assert_eq!(rules.len(), 1, "one starter rule block");
    assert_eq!(rules[0]["action"], "route");
    assert_eq!(
        rules[0]["domain_suffix"]
            .as_array()
            .expect("domain_suffix array")
            .len(),
        7,
        "7 AI & Dev domains"
    );
    reveal(&mut h, "preset-starter-add-ai-dev");
    assert!(
        a11y_state(&h.rt, "preset-starter-add-ai-dev", "disabled"),
        "Add button disables as Added once created"
    );
    assert_eq!(
        element(&h.rt, "preset-starter-add-ai-dev").label.as_deref(),
        Some("Added")
    );
    // Clicking again does not create a duplicate even if forced.
    h.rt.update(|app, _| {
        let template = builtin_starter_templates()
            .iter()
            .find(|t| t.id == "ai-dev")
            .expect("ai-dev starter");
        app.add_starter_preset(template);
    });
    drain(&mut h);
    assert_eq!(
        h.worker_stored_names(),
        ["AI & Dev Tools"],
        "no duplicate starter created"
    );
    // Quick-fill chip in New preset populates Name + Rules and omits empty rule-sets noise.
    h.click("preset-new");
    settle(&mut h.rt, 120);
    assert!(built(&h.rt, "preset-draft-starters"));
    assert!(built(&h.rt, "preset-rules-guide"));
    assert!(
        !built(&h.rt, "preset-rule-sets"),
        "empty rule sets stay hidden on a clean draft"
    );
    h.click("preset-draft-starter-ai-dev");
    settle(&mut h.rt, 120);
    assert_eq!(h.rt.state.preset_form.effective_name(), "AI & Dev Tools");
    assert_eq!(h.rt.state.preset_form.rules.len(), 1);
    assert!(h.rt.state.preset_form.can_commit());
    h.click("preset-cancel");
    settle(&mut h.rt, 120);
    // Promoting a custom preset to global shows Active global + Reset to Bypass LAN.
    reveal(&mut h, "preset-set-global-1");
    h.click("preset-set-global-1");
    drain(&mut h);
    assert!(built(&h.rt, "preset-global-custom-note"));
    assert!(words_under(&h.rt, "preset-global-custom-note").contains("AI & Dev Tools"));
    reveal(&mut h, "preset-global-reset");
    h.click("preset-global-reset");
    drain(&mut h);
    assert_eq!(h.rt.state.global_preset_id, GLOBAL_PRESET_BYPASS_LAN_ID);
    assert!(!built(&h.rt, "preset-global-custom-note"));
}

/// Starting a chain row whose effective preset emits DIRECT (default BypassLan)
/// refuses fast before spawn with clear guidance; attaching Proxy all lets it
/// start cleanly.
#[test]
fn chain_with_bypass_lan_refuses_start_with_clear_guidance() {
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    let chain = store
        .add(NewConfig {
            name: "Tokyo Chain".to_owned(),
            protocol: "chain".to_owned(),
            params: Secret::new(
                r#"{"nodes":[{"type":"shadowsocks","server":"198.51.100.9","server_port":8388,"method":"aes-128-gcm","password":"hop1"}]}"#,
            ),
            group: "work".to_owned(),
            bind_ip: "127.0.0.1".to_owned(),
            port: "10902".to_owned(),
        })
        .expect("chain adds");
    let mut h = harness(store);
    h.click(&format!("row-{}", chain.id));
    h.click("start-stop");
    // Fails fast on UI thread before queuing any engine job.
    assert!(
        h.jobs.try_recv().is_err(),
        "chain with BypassLan fails fast before sending Job::Start"
    );
    assert!(!h.worker.engine.is_running(&chain.id));
    let status = status_text(&h.rt);
    assert!(
        status.contains("Tokyo Chain") && status.contains("Proxy all (no bypass)"),
        "actionable guidance names chain and Proxy all: {status}"
    );
    // Attach Proxy all (no bypass) in 1 click and start succeeds.
    h.rt.update(|app, _| app.open_attach(&chain.id));
    settle(&mut h.rt, 120);
    h.click("preset-attach-proxy-all-btn");
    drain(&mut h);
    assert_eq!(
        row_preset(&mut h, "Tokyo Chain").as_deref(),
        Some(GLOBAL_PRESET_PROXY_ALL_ID)
    );
    escape(&mut h.rt);
    h.click("start-stop");
    drain(&mut h);
    assert!(
        h.worker.engine.is_running(&chain.id),
        "chain starts cleanly once set to Proxy all: {}",
        status_text(&h.rt)
    );
}

/// The inspector's `Preset · none` line opens the same picker the row's More
/// opens: one door, two ways to it, and both write the same store fact.
#[test]
fn the_inspector_and_the_row_menu_open_the_same_attach_picker() {
    let mut store = library();
    let preset = add_preset(&mut store, "Office", office_rules());
    let mut h = harness(store);
    let work = h.row("Work").id.clone();
    // From the inspector.
    h.rt.update(|app, _| {
        app.inspector.set_open(true);
        app.select_config(&work);
    });
    h.frame();
    settle(&mut h.rt, 60);
    assert_eq!(
        element(&h.rt, "route-preset-attach").label.as_deref(),
        Some("Attach")
    );
    h.click("route-preset-attach");
    settle(&mut h.rt, 120);
    assert!(built(&h.rt, "preset-attach-dialog-dialog"));
    h.click(&format!("preset-attach-{}", preset.id));
    drain(&mut h);
    assert_eq!(
        row_preset(&mut h, "Work").as_deref(),
        Some(preset.id.as_str())
    );
    assert_eq!(
        element(&h.rt, "route-preset-attach").label.as_deref(),
        Some("Change"),
        "an attached config's door reads Change"
    );
    escape(&mut h.rt);
    // From the row's More.
    let point = rune::PointerPress { x: 400.0, y: 260.0 };
    h.rt.update(|app, _| app.open_row_menu(&work, point));
    h.frame();
    settle(&mut h.rt, 60);
    h.click(&format!("row-menu-{work}-preset"));
    settle(&mut h.rt, 120);
    assert!(built(&h.rt, "preset-attach-dialog-dialog"));
    assert!(
        built(&h.rt, "preset-detach"),
        "opened attached, it offers Detach"
    );
}

/// New: attaching a preset shows it in the inspector and changes nothing the
/// config serves on: its endpoint, its protocol, its running state.
#[test]
fn attaching_a_preset_shows_it_in_the_inspector_without_changing_the_route() {
    let mut store = library();
    let preset = add_preset(&mut store, "Office", office_rules());
    let mut h = harness(store);
    let work = h.row("Work").id.clone();
    h.rt.update(|app, _| {
        app.inspector.set_open(true);
        app.select_config(&work);
    });
    h.frame();
    settle(&mut h.rt, 60);
    let before = route_facts(&h.rt);
    assert!(
        before.contains(&"Global default (Bypass LAN & localhost)".to_owned()),
        "{before:?}"
    );
    let (socks_before, running_before) = (before[1].clone(), h.rt.state.running.clone());
    h.rt.update(|app, _| app.open_attach(&work));
    settle(&mut h.rt, 120);
    h.click(&format!("preset-attach-{}", preset.id));
    drain(&mut h);
    escape(&mut h.rt);
    let after = route_facts(&h.rt);
    assert!(
        after.contains(&"Preset \u{b7} Office".to_owned()),
        "{after:?}"
    );
    // The route the config serves is what it was: the attach wrote one field
    // of the row and the engine is not asked for anything.
    assert_eq!(
        after[1], socks_before,
        "the endpoint is what it was: {after:?}"
    );
    assert_eq!(
        h.rt.state.running, running_before,
        "nothing started or stopped"
    );
    assert!(
        h.rt.state.rows.iter().all(|row| row.name != "Work"
            || (row.preset_id.as_deref() == Some(preset.id.as_str())
                && row.protocol == "shadowsocks")),
        "only the row's preset changed: {:?}",
        h.rt.state.rows
    );
    // The manager's count agrees with the inspector.
    h.rt.update(|app, tx| app.open_presets(tx));
    settle(&mut h.rt, 120);
    assert!(
        words_under(&h.rt, "preset-row-1").contains("attached to 1 config"),
        "{}",
        words_under(&h.rt, "preset-row-1")
    );
}

/// The route section's facts as the tree shows them: protocol, endpoint,
/// preset.
fn route_facts(rt: &Runtime<App>) -> Vec<String> {
    ["route-protocol", "endpoint-socks", "route-preset-text"]
        .iter()
        .map(|key| words_under(rt, key))
        .collect()
}

// --- A preset change reaches the rows that serve ----------------------------

/// Starts `names` through the window, as a user does, and lands the jobs:
/// the worker syncs the presets before each start, so what serves is
/// compiled from the store as it stands.
fn serve(h: &mut Harness, names: &[&str]) {
    for name in names {
        let id = h.row(name).id.clone();
        h.rt.update(|app, _| app.select_config(&id));
        h.click("start-stop");
        h.run_jobs();
        assert!(
            h.worker.engine.is_running(&id),
            "{name} serves: {}",
            status_text(&h.rt)
        );
    }
}

/// The document the engine last handed its main shard, as JSON.
fn served_document(handle: &FakeHandle) -> serde_json::Value {
    serde_json::from_str(
        &handle
            .last_config()
            .expect("the engine was handed a document"),
    )
    .expect("the document is JSON")
}

/// The rules compiled for `port`'s listener: every rule scoped to it.
fn rules_for_port(document: &serde_json::Value, port: u16) -> Vec<String> {
    document["rules"]
        .as_array()
        .expect("rules")
        .iter()
        .filter_map(serde_json::Value::as_str)
        .filter(|rule| rule.contains(&format!("IN-PORT,{port}")))
        .map(str::to_owned)
        .collect()
}

/// A preset edit reaches the rows that serve with it: the two serving rows
/// are re-applied on the new rules, the stopped one is left alone, and one
/// notice counts the rows that moved.
#[test]
fn editing_a_preset_reapplies_to_its_serving_rows() {
    let (engine, handle) = EngineController::fake();
    let mut store = library();
    let preset = add_preset(&mut store, "Office", office_rules());
    for name in ["Work", "Home", "Spare"] {
        let id = h_row_id(&store, name);
        store
            .set_config_preset(&id, Some(&preset.id))
            .expect("attach");
    }
    let mut h = Harness::with_engine(store, engine);
    h.load();
    serve(&mut h, &["Work", "Home"]);
    let spare = h.row("Spare").id;
    let before = rules_for_port(&served_document(&handle), 10801);
    assert!(
        before
            .iter()
            .any(|rule| rule.contains("DOMAIN-SUFFIX,corp.example")),
        "the old rules serve: {before:?}"
    );

    h.rt.update(|app, tx| {
        app.open_presets(tx);
        let preset = app.presets[0].clone();
        app.edit_preset(&preset, tx);
        app.preset_form.rules =
            vec![serde_json::json!({"action": "reject", "domain_suffix": ["ads.example"]})];
    });
    settle(&mut h.rt, 120);
    let checks_before = handle.check_calls();
    h.click("preset-commit");
    drain(&mut h);

    // One re-apply per serving row: each hands the engine a regenerated
    // document, and mihomo's check runs on each.
    assert_eq!(
        handle.check_calls(),
        checks_before + 2,
        "the two serving rows were re-applied"
    );
    let after = rules_for_port(&served_document(&handle), 10801);
    assert!(
        after
            .iter()
            .any(|rule| rule.contains("DOMAIN-SUFFIX,ads.example")),
        "the new rules serve: {after:?}"
    );
    assert!(
        !after.iter().any(|rule| rule.contains("corp.example")),
        "the old rule is gone: {after:?}"
    );
    for name in ["Work", "Home"] {
        let id = h.row(name).id;
        assert!(h.worker.engine.is_running(&id), "{name} keeps serving");
        assert!(
            h.rt.state.running.contains(&id),
            "{name} reads serving: {:?}",
            status_text(&h.rt)
        );
    }
    assert!(
        !h.worker.engine.is_running(&spare),
        "the stopped row was not started"
    );
    assert_eq!(
        status_text(&h.rt),
        "2 serving configs now use the new rules.",
        "{}",
        toast_words(&h.rt)
    );
    assert_eq!(h.rt.state.toasts.len(), 1, "one toast, not one per row");
}

/// The global default moves: only the rows that inherit it are re-applied.
/// A row with its own preset compiles the same rules as before.
#[test]
fn changing_the_global_default_reapplies_only_to_inheriting_rows() {
    let (engine, handle) = EngineController::fake();
    let mut store = library();
    let preset = add_preset(&mut store, "Office", office_rules());
    let home = h_row_id(&store, "Home");
    store
        .set_config_preset(&home, Some(&preset.id))
        .expect("attach");
    let mut h = Harness::with_engine(store, engine);
    h.load();
    serve(&mut h, &["Work", "Home"]);
    let (alpha, beta) = (h.row("Work").id, h.row("Home").id);
    let beta_before = rules_for_port(&served_document(&handle), 10802);

    h.rt.update(|app, tx| app.open_presets(tx));
    settle(&mut h.rt, 120);
    let checks_before = handle.check_calls();
    h.click("preset-global-proxy-all");
    drain(&mut h);

    assert_eq!(
        handle.check_calls(),
        checks_before + 1,
        "one re-apply: the inheriting row alone"
    );
    let document = served_document(&handle);
    // Proxy all pins the listener to its proxy and scopes no rules to it.
    let alpha_listener = document["listeners"]
        .as_array()
        .expect("listeners")
        .iter()
        .find(|listener| listener["port"] == serde_json::json!(10801))
        .expect("the inheriting row's listener");
    assert!(
        !alpha_listener["proxy"].is_null(),
        "the inheriting row is pinned to its proxy now: {alpha_listener}"
    );
    assert_eq!(
        rules_for_port(&document, 10802),
        beta_before,
        "the row with its own preset is untouched"
    );
    for id in [&alpha, &beta] {
        assert!(h.worker.engine.is_running(id), "{id} keeps serving");
    }
    assert_eq!(
        status_text(&h.rt),
        "1 serving config now uses the new rules.",
        "{}",
        toast_words(&h.rt)
    );
}

/// A chain cannot serve a preset that goes direct. When an edit makes the
/// preset a serving chain row uses direct-only, the engine refuses the
/// re-apply, the row keeps its previous rules, and one error notice says
/// so by name.
#[test]
fn a_refused_reapply_keeps_the_previous_rules() {
    let (engine, handle) = EngineController::fake();
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    let chain = store
        .add(NewConfig {
            name: "Tokyo Chain".to_owned(),
            protocol: "chain".to_owned(),
            params: Secret::new(CHAIN_PARAMS),
            group: "work".to_owned(),
            bind_ip: "127.0.0.1".to_owned(),
            port: "10902".to_owned(),
        })
        .expect("chain adds");
    let preset = add_preset(&mut store, "No bypass", office_rules());
    // A chain may not serve `direct` rules, so the preset starts without
    // them: a route-only preset.
    store
        .set_preset_rules(
            &preset.id,
            &[serde_json::json!({"action": "route", "domain_suffix": ["corp.example"]})],
        )
        .expect("route-only rules");
    store
        .set_config_preset(&chain.id, Some(&preset.id))
        .expect("attach");
    let mut h = Harness::with_engine(store, engine);
    h.load();
    serve(&mut h, &["Tokyo Chain"]);
    let before = rules_for_port(&served_document(&handle), 10902);
    assert!(
        before.iter().any(|rule| rule.contains("corp.example")),
        "the chain serves the route-only preset: {before:?}"
    );

    h.rt.update(|app, tx| {
        app.open_presets(tx);
        let preset = app.presets[0].clone();
        app.edit_preset(&preset, tx);
        app.preset_form.rules = vec![serde_json::json!({"action": "direct"})];
    });
    settle(&mut h.rt, 120);
    h.click("preset-commit");
    drain(&mut h);

    assert!(
        h.worker.engine.is_running(&chain.id),
        "the chain still serves"
    );
    assert!(
        h.rt.state.running.contains(&chain.id),
        "and reads serving: {:?}",
        status_text(&h.rt)
    );
    let after = rules_for_port(&served_document(&handle), 10902);
    assert_eq!(after, before, "it serves its previous rules");
    let status = status_text(&h.rt);
    assert!(
        status.starts_with("Tokyo Chain keeps its previous rules: "),
        "the notice names the row and what it kept: {status}"
    );
    assert!(
        status.contains("cannot use \"direct\" rules"),
        "and the engine's refusal: {status}"
    );
    assert_eq!(
        status.matches("Tokyo Chain").count(),
        1,
        "the row is named once, not again inside the engine's envelope: {status}"
    );
    assert_eq!(h.rt.state.toasts.len(), 1, "one error toast");
}

/// Removing a preset detaches its rows, and a detached row that serves is
/// re-applied on the global default it inherits now.
#[test]
fn removing_a_preset_reapplies_its_detached_serving_rows() {
    let (engine, handle) = EngineController::fake();
    let mut store = library();
    let preset = add_preset(&mut store, "Office", office_rules());
    for name in ["Work", "Home"] {
        let id = h_row_id(&store, name);
        store
            .set_config_preset(&id, Some(&preset.id))
            .expect("attach");
    }
    let mut h = Harness::with_engine(store, engine);
    h.load();
    serve(&mut h, &["Work"]);
    let work = h.row("Work").id;
    let before = rules_for_port(&served_document(&handle), 10801);

    h.rt.update(|app, tx| app.open_presets(tx));
    settle(&mut h.rt, 120);
    let checks_before = handle.check_calls();
    h.click(&format!("preset-remove-{}", preset.id));
    settle(&mut h.rt, 120);
    h.click("remove-preset-remove");
    drain(&mut h);

    assert_eq!(row_preset(&mut h, "Work"), None, "detached");
    assert_eq!(row_preset(&mut h, "Home"), None, "detached");
    assert_eq!(
        handle.check_calls(),
        checks_before + 1,
        "the serving row alone is re-applied: the stopped one never served"
    );
    let after = rules_for_port(&served_document(&handle), 10801);
    assert_ne!(after, before, "it serves the global default's rules now");
    assert!(
        after
            .iter()
            .any(|rule| rule.contains("IP-CIDR,127.0.0.0/8")),
        "Bypass LAN, the default: {after:?}"
    );
    assert!(h.worker.engine.is_running(&work), "and keeps serving");
    assert_eq!(
        status_text(&h.rt),
        "1 serving config now uses the new rules.",
        "{}",
        toast_words(&h.rt)
    );
}

/// Attaching a preset to a row that serves applies it at once: the store
/// write lands and the engine re-applies the row on the new rules, with no
/// Stop and Start.
#[test]
fn attaching_a_preset_to_a_serving_row_applies_at_once() {
    let (engine, handle) = EngineController::fake();
    let mut store = library();
    let preset = add_preset(&mut store, "Office", office_rules());
    let mut h = Harness::with_engine(store, engine);
    h.load();
    serve(&mut h, &["Work"]);
    let work = h.row("Work").id;
    let checks_before = handle.check_calls();

    h.rt.update(|app, _| app.open_attach(&work));
    settle(&mut h.rt, 120);
    h.click(&format!("preset-attach-{}", preset.id));
    drain(&mut h);

    assert_eq!(
        row_preset(&mut h, "Work").as_deref(),
        Some(preset.id.as_str()),
        "attached"
    );
    assert_eq!(
        handle.check_calls(),
        checks_before + 1,
        "the engine re-applied the row"
    );
    let after = rules_for_port(&served_document(&handle), 10801);
    assert!(
        after
            .iter()
            .any(|rule| rule.contains("DOMAIN-SUFFIX,corp.example")),
        "the preset's rules serve: {after:?}"
    );
    assert!(
        !after
            .iter()
            .any(|rule| rule.contains("IP-CIDR,127.0.0.0/8")),
        "the global default's direct rule is gone from this port: {after:?}"
    );
    assert!(h.worker.engine.is_running(&work), "still serving");
    assert_eq!(
        status_text(&h.rt),
        "1 serving config now uses the new rules.",
        "{}",
        toast_words(&h.rt)
    );
}

/// The chain a row may serve: two hops, as the editor writes them.
const CHAIN_PARAMS: &str = r#"{"nodes":[{"type":"shadowsocks","server":"198.51.100.9","server_port":8388,"method":"aes-128-gcm","password":"hop1"}]}"#;

// --- The scan ---------------------------------------------------------------

/// New: the t58 scan covers the new preset code. Core's
/// `t58_no_hijack_concept_no_mapping_no_guidance` scans its own sources and
/// the interface's rule editor and draft; this fails if either of those two
/// files is dropped from the list, or if the banned action's name reaches
/// any of the interface's preset code.
#[test]
fn the_t58_scan_covers_the_new_preset_code() {
    // Core's own scan, read as text: the files it includes are the contract.
    // `include_str!` resolves against the file it is written in, so each
    // listed path is taken from `crates/core/src/preset/`.
    let core_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/src/preset");
    let scan = include_str!("../../core/src/preset/mod.rs");
    let scanned: Vec<&str> = scan
        .lines()
        .filter(|line| line.trim_start().starts_with("include_str!("))
        .map(str::trim)
        .collect();
    for file in [
        "include_str!(\"../../../ui/src/forms/rules.rs\"),",
        "include_str!(\"../../../ui/src/forms/preset.rs\"),",
    ] {
        assert!(
            scanned.contains(&file),
            "the t58 scan covers {file}: {scanned:?}"
        );
        // A path on the list that resolves to nothing would not compile
        // core's test at all; said here too, so the reason is on this side.
        let relative = file
            .trim_start_matches("include_str!(\"")
            .trim_end_matches("\"),");
        let path = core_dir.join(relative);
        assert!(
            path.is_file(),
            "the scan names a file that exists: {}",
            path.display()
        );
    }
    // And the scan's own banned name, built as core builds it so this file
    // does not name it either, reaches none of the interface's preset code.
    let banned: String = ["hijack", "-dns"].concat();
    for (name, source) in [
        ("rules.rs", include_str!("forms/rules.rs")),
        ("preset.rs", include_str!("forms/preset.rs")),
        ("sheet.rs", include_str!("sheet.rs")),
    ] {
        assert!(
            !source.contains(&banned),
            "no code path in {name} names the banned DNS action"
        );
    }
    // The guard is a guard because the list is the contract: dropping a file
    // from it is caught above, and core's own test then scans nothing there.
    assert!(
        scanned.len() >= 4,
        "core's own two sources and the interface's two: {scanned:?}"
    );
}

/// The id of the stored row named `name`, read from the store itself.
fn h_row_id(store: &Store, name: &str) -> String {
    store
        .list()
        .expect("rows list")
        .into_iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("{name} is in the store"))
        .id
}

impl Harness {
    /// The names of the presets the store holds, in the store's order.
    fn worker_stored_names(&mut self) -> Vec<String> {
        let Some(Ok(store)) = self.worker.library.as_ref() else {
            panic!("the library is open");
        };
        store
            .list_presets()
            .expect("presets list")
            .into_iter()
            .map(|preset| preset.name)
            .collect()
    }
}
