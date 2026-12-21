//! The inspector: three states, the pinned endpoint and operate row, the
//! health evidence, the aggregate, the console link and the focus it returns.

use std::sync::mpsc;

use manyproxy_core::{HealthCause, HealthHistoryEntry, RowHealth, RowState, Secret};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::*;
use batch_tests::{click_with, selected_rows};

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

fn element(rt: &Runtime<App>, key: &str) -> rune::runtime::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("{key} is built"))
}

fn built(rt: &Runtime<App>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

/// Scrolls the inspector's section viewport to its bottom and lands it, so a
/// control below the fold can be pressed.
fn reveal_bottom(rt: &mut Runtime<App>) {
    rt.update(|_, tx| tx.scroll_to_bottom_instant("inspector-sections"));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

fn text_of(rt: &Runtime<App>, key: &str) -> String {
    let element = element(rt, key);
    element.text.or(element.label).unwrap_or_default()
}

/// A field row's value: the `value` child under the field's own key.
fn field_value(rt: &Runtime<App>, key: &str) -> String {
    rt.elements()
        .into_iter()
        .find(|e| {
            e.key.as_deref() == Some("value")
                && e.path.split('/').any(|segment| segment == key)
                && !e.exiting
        })
        .and_then(|e| e.text)
        .unwrap_or_else(|| panic!("{key} has a value"))
}

/// The texts under an element key, in tree order.
fn texts_under(rt: &Runtime<App>, key: &str) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.split('/').any(|segment| segment == key))
        .filter_map(|e| e.text)
        .collect()
}

fn live(ms: u64) -> RowHealth {
    RowHealth {
        state: RowState::Live,
        latency_ms: Some(ms),
        cause: None,
        cause_kind: None,
    }
}

fn dead(cause: &str) -> RowHealth {
    RowHealth {
        state: RowState::Dead,
        latency_ms: None,
        cause: Some(cause.to_owned()),
        cause_kind: Some(HealthCause::Egress),
    }
}

fn probes(id: &str, latencies: &[u64]) -> Vec<HealthHistoryEntry> {
    let now = manyproxy_core::now_unix();
    let count = latencies.len() as i64;
    latencies
        .iter()
        .enumerate()
        .map(|(index, ms)| HealthHistoryEntry {
            config_id: id.to_owned(),
            at: now - (count - index as i64) * 60,
            kind: "url-test".to_owned(),
            latency_ms: Some(*ms),
            error: None,
        })
        .collect()
}

fn ctrl_i() -> KeyEvent {
    KeyEvent {
        key: Key::Command('i'),
        mods: Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    }
}

fn ctrl_backtick() -> KeyEvent {
    KeyEvent {
        key: Key::Command('`'),
        mods: Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    }
}

fn ctrl_digit(digit: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(digit),
        mods: Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    }
}

/// The status line's text, where the acting row's name is spoken.
fn status_line(rt: &Runtime<App>) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("status-line") && !e.exiting)
        .and_then(|e| e.text)
        .unwrap_or_default()
}

/// One selected, serving row with live health, history, traffic and logs.
fn serving_row(rt: &mut Runtime<App>) {
    rt.update(|app, _| {
        scene_inspector(app);
    });
    rt.frame(1.0 / 60.0);
}

/// Runs the pane's opening spring out, so controls inside the inspector are
/// at their final rects before a test presses them.
fn settle(rt: &mut Runtime<App>) {
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
}

/// The `label` and `value` texts under the field row keyed `key`, as the
/// tree reports them.
fn field_parts(
    rt: &Runtime<App>,
    key: &str,
) -> (rune::runtime::ElementInfo, rune::runtime::ElementInfo) {
    let row = element(rt, key);
    let under = |part: &str| {
        rt.elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.key.as_deref() == Some(part)
                    && e.path.starts_with(&format!("{}/", row.path))
            })
            .unwrap_or_else(|| panic!("{key} has a {part}"))
    };
    (under("label"), under("value"))
}

/// New: a field's label never runs into its value, at every text size, and
/// the labels line up as one column. The label column used to be a fixed
/// 76pt, which `Restore on launch` overflows at 100% and every label
/// overflows at 150%.
#[test]
fn a_field_label_never_touches_its_value_at_any_text_size() {
    for percent in [100, 150] {
        let mut rt = runtime_at((1200.0, 800.0), true);
        rt.update(|app, _| {
            let _ = app.set_setting(crate::settings::Setting::TextSize(TextSize::from_percent(
                percent,
            )));
            scene_inspector(app);
        });
        settle(&mut rt);
        let rows: Vec<rune::runtime::ElementInfo> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("value")
                    && e.path.contains("/inspector-one/")
                    && (e.path.contains("/route-body/") || e.path.contains("/session-body/"))
            })
            .collect();
        assert!(
            rows.len() >= 4,
            "the route and session fields are built: {}",
            rows.len()
        );
        let label_style = rt.state.kit_now(true).ty.small;
        let mut lefts = Vec::new();
        for value in &rows {
            let (label, value) = field_parts(&rt, &parent_key(&value.path));
            let text = label.text.clone().unwrap_or_default();
            let ink = rune::text::advance(&text, label_style);
            assert!(
                ink <= label.rect[2] + 0.5,
                "{percent}% {}: {text:?} draws {ink:.1}pt in a {:.1}pt label box",
                parent_key(&label.path),
                label.rect[2]
            );
            assert!(
                label.rect[0] + label.rect[2] + 4.0 <= value.rect[0],
                "{percent}% {}: label {:?} runs into value {:?}",
                parent_key(&label.path),
                label.rect,
                value.rect
            );
            lefts.push(value.rect[0]);
        }
        assert!(
            lefts.windows(2).all(|pair| pair[0] == pair[1]),
            "{percent}%: the values start on one edge: {lefts:?}"
        );
    }
}

/// The key of an element's parent segment in its path.
fn parent_key(path: &str) -> String {
    path.rsplit('/').nth(1).unwrap_or_default().to_owned()
}

/// New: with a pane open beside the table, every row stops one point short
/// of the table's right edge, so a selected row's rim lands beside the
/// split's 1pt hairline instead of on it, where it read as the selection
/// bleeding into the inspector. With no pane there, the row runs to the
/// edge as before.
#[test]
fn a_selected_rows_rim_leaves_the_divider_to_the_pane() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    settle(&mut rt);
    let wash = palette::tones(true).wash;
    let rows: Vec<rune::runtime::ElementInfo> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            !e.exiting && e.role == "row" && e.key.as_deref().is_some_and(|k| k.starts_with("row-"))
        })
        .collect();
    assert!(rows.len() >= 2, "rows are built");
    assert!(
        rows.iter().any(|e| e.fill == wash),
        "one of them is selected: {:?}",
        rows.iter().map(|e| e.fill).collect::<Vec<_>>()
    );
    let pane = element(&rt, "inspector-pane").rect;
    for row in &rows {
        assert!(
            row.rect[0] + row.rect[2] <= pane[0] - 1.0 + 0.01,
            "the row ends a hairline short of the pane: right {} vs pane left {}",
            row.rect[0] + row.rect[2],
            pane[0]
        );
    }
}

#[test]
fn inspector_stacked_sections_replace_the_five_tabs() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);

    for key in [
        "inspector-endpoint",
        "inspector-operate",
        "inspector-health",
        "inspector-route",
        "inspector-session",
        "inspector-log",
        "inspector-source",
    ] {
        assert!(built(&rt, key), "{key} is one of the stacked sections");
    }
    for key in ["inspector-tabs", "inspector-tab-bar", "inspector-drawer"] {
        assert!(!built(&rt, key), "{key} retired with the five tabs");
    }
}

#[test]
fn inspector_console_link_opens_logs_scoped_to_the_selection() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    settle(&mut rt);
    reveal_bottom(&mut rt);

    let (x, y) = rt.find("inspector-open-console").expect("the console link");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);

    assert!(rt.state.console_open, "the link opens the console");
    assert_eq!(rt.state.console_tab, ConsoleTab::Logs, "it lands on Logs");
    assert_eq!(
        rt.state.console_scope,
        ConsoleScope::Selected,
        "and scopes the dock to the selection"
    );
    assert!(built(&rt, "console"), "the dock is on screen");
}

#[test]
fn inspector_follows_one_row_and_aggregates_two_or_more() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    rt.update(|app, _| scene_inspector_aggregate(app));
    rt.frame(1.0 / 60.0);

    click_with(&mut rt, "row-1", Mods::default());
    assert!(
        built(&rt, "inspector-endpoint"),
        "one row shows its endpoint"
    );
    assert!(
        !built(&rt, "inspector-aggregate"),
        "one row is not an aggregate"
    );

    click_with(
        &mut rt,
        "row-2",
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    click_with(
        &mut rt,
        "row-3",
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert!(built(&rt, "inspector-aggregate"), "three rows aggregate");
    assert_eq!(
        text_of(&rt, "aggregate-count"),
        "3 selected \u{b7} 0 serving \u{b7} 0 dead"
    );
    assert!(
        built(&rt, "inspector-operate"),
        "the aggregate keeps the verbs"
    );
    assert!(
        !built(&rt, "inspector-endpoint"),
        "and no one row's endpoint"
    );
}

#[test]
fn inspector_multi_selection_hidden_count_clears_filters() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    rt.update(|app, _| scene_inspector_aggregate(app));
    rt.frame(1.0 / 60.0);
    settle(&mut rt);
    click_with(&mut rt, "row-1", Mods::default());
    click_with(
        &mut rt,
        "row-2",
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    click_with(
        &mut rt,
        "row-3",
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    rt.update(|app, _| {
        app.query.protocols.insert("vless".to_owned());
        app.sync();
    });
    rt.frame(1.0 / 60.0);
    settle(&mut rt);

    assert_eq!(rt.state.visible.len(), 1, "the filter keeps one row");
    assert_eq!(rt.state.selection_hidden_count(), 2);
    assert!(built(&rt, "aggregate-hidden"));
    assert_eq!(text_of(&rt, "aggregate-hidden"), "2 hidden");

    let (x, y) = rt.find("aggregate-hidden").expect("the hidden count");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.state.visible.len(), 3, "the count clears the filters");
    assert_eq!(rt.state.selected_ids().len(), 3, "and keeps the selection");
    assert!(!built(&rt, "aggregate-hidden"), "the count goes away");
}

#[test]
fn ctrl_i_toggles_inspector_without_moving_focus_off_the_table() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    rt.update(|_, tx| tx.focus("table", true));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.presented_focus_key(), Some("table"));

    rt.key(ctrl_i());
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.state.inspector.is_open(),
        "the chord closes the inspector"
    );
    assert_eq!(
        rt.presented_focus_key(),
        Some("table"),
        "closing returns focus to the table"
    );

    rt.key(ctrl_i());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.inspector.is_open(), "and opens it again");
    assert_eq!(
        rt.presented_focus_key(),
        Some("table"),
        "opening never takes the keyboard off the table"
    );
}

#[test]
fn console_close_and_inspector_close_return_focus_to_the_table() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    settle(&mut rt);
    reveal_bottom(&mut rt);

    let (x, y) = rt.find("inspector-open-console").expect("the console link");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.console_open);

    rt.key(ctrl_backtick());
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.console_open, "the chord closes the console");
    assert_eq!(
        rt.presented_focus_key(),
        Some("table"),
        "closing the console lands focus on the table"
    );

    // A control inside the inspector takes the keyboard. The Edit button now
    // opens a modal, which owns every key, so Test stands in as the control:
    // it sends a probe and leaves the pane as it is.
    let (x, y) = rt
        .find("inspector-test")
        .expect("a control in the inspector");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.editor.is_none(), "no modal opened");
    rt.key(ctrl_i());
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.inspector.is_open());
    assert_eq!(
        rt.presented_focus_key(),
        Some("table"),
        "closing the inspector lands focus on the table"
    );
}

#[test]
fn inspector_history_cache_follows_writes() {
    let mut h = Harness::new(library());
    h.load();
    let row = h.row("Alpha");
    h.rt.update(|app, _| {
        let id = row.id.clone();
        app.running.insert(id.clone());
        app.started_at
            .insert(id.clone(), manyproxy_core::now_unix() - 60);
        app.health.insert(id.clone(), live(84));
        app.history.insert(id.clone(), probes(&id, &[96, 84]));
        app.logs.insert(
            id.clone(),
            vec!["time=\"12:00:01\" level=info msg=\"up\"".to_owned()],
        );
        app.table.select(crate::row_key(&id));
        app.cursor_moved();
        app.inspector.set_open(true);
    });
    h.frame();
    assert!(built(&h.rt, "probe-1"), "two probes are listed");
    assert!(!built(&h.rt, "probe-2"));

    h.rt.update(|app, _| {
        let id = row.id.clone();
        app.history.insert(id.clone(), probes(&id, &[96, 84, 90]));
    });
    h.frame();
    assert!(built(&h.rt, "probe-2"), "a later write is drawn at once");
    assert_eq!(text_of(&h.rt, "health-verdict"), "Live \u{b7} 84 ms");

    h.rt.update_if(|app, tx| apply(app, tx, Msg::HealthCleared { error: None }));
    h.frame();
    assert_eq!(text_of(&h.rt, "health-verdict"), "Not tested");
    assert!(
        !built(&h.rt, "health-probes"),
        "Clear test results retires the history"
    );
    assert!(!built(&h.rt, "health-sparkline"));

    // A Test's reply carries the fresh verdict and history through the worker.
    h.rt.update(|app, _| {
        app.batch_over(BatchVerb::Test, vec![row.id.clone()]);
    });
    h.run_jobs();
    assert!(
        h.rt.state
            .health
            .get(&row.id)
            .is_some_and(RowHealth::is_dead),
        "a probe against a closed loopback port is dead"
    );
    assert!(
        !h.rt.state.history.get(&row.id).is_none_or(Vec::is_empty),
        "and the worker's read brings its sample back"
    );
    h.rt.update(|app, _| {
        app.running.insert(row.id.clone());
    });
    h.frame();
    assert!(built(&h.rt, "probe-0"), "the inspector draws it");
}

#[test]
fn inspector_width_persists_across_reopen() {
    let mut h = Harness::new(library());
    h.load();
    let row = h.row("Alpha");
    h.rt.update(|app, _| {
        app.inspector.set_open(true);
        app.table.select(crate::row_key(&row.id));
        app.cursor_moved();
    });
    h.frame();
    let (x, y) = h.rt.find("inspector-grip").expect("the inspector's grip");
    h.rt.pointer_down(x, y);
    for step in 1..=8 {
        h.rt.pointer_move(x - 5.0 * step as f32, y);
        h.frame();
    }
    h.rt.pointer_up(x - 40.0, y);
    let jobs = h.settle_save();
    assert_eq!(jobs.len(), 1, "one settled width, one save");
    h.deliver(jobs);
    let width = h.stored_panes().inspector_width;
    assert!(width > 300.0, "the drag widened the inspector: {width}");

    let mut fresh = h.reopened();
    fresh.load();
    assert!(
        (fresh.rt.state.inspector.width() - width).abs() <= 1.0,
        "a restart restores the dragged width"
    );
}

#[test]
fn old_tab_actions_shortcuts_and_status_strip_are_gone() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    let before = (rt.state.inspector.is_open(), rt.state.console_tab);
    for digit in ['4', '5', '6'] {
        rt.key(ctrl_digit(digit));
        rt.frame(1.0 / 60.0);
        assert_eq!(
            (rt.state.inspector.is_open(), rt.state.console_tab),
            before,
            "Ctrl+{digit} is retired"
        );
    }
    for key in [
        "status-bar",
        "inspector-tabs",
        "runtime-stats",
        "traffic-stats",
    ] {
        assert!(!built(&rt, key), "{key} is gone");
    }
    rt.key(ctrl_backtick());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.console_open, "Ctrl+` is the console's chord");
}

#[test]
fn render_inspector_identity() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    assert_eq!(field_value(&rt, "route-protocol"), "shadowsocks");
    assert_eq!(field_value(&rt, "route-upstream"), "No upstream");
    assert_eq!(field_value(&rt, "route-auto-start"), "On");
    assert_eq!(text_of(&rt, "source-label"), "Manual");
    // The header names the row it acts on: the status line beside the
    // inspector carries the acting row's own name (selection_text), and the
    // inspector's fields are that row's, not another's.
    let acting = rt.state.rows[0].name.clone();
    assert_eq!(status_line(&rt), format!("{acting} · Serving"));
    // Switch the acting row: the identity follows the selection.
    let second = rt.state.rows[1].id.clone();
    rt.update(|app, _| app.select_config(&second));
    rt.frame(1.0 / 60.0);
    assert_eq!(status_line(&rt), "Frankfurt relay · Stopped");
}

#[test]
fn render_inspector_endpoint() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    let urls: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            e.key.as_deref() == Some("url")
                && e.path
                    .split('/')
                    .any(|segment| segment == "inspector-endpoint")
        })
        .filter_map(|e| e.text)
        .collect();
    assert_eq!(
        urls,
        ["socks5://127.0.0.1:10801", "http://127.0.0.1:10801"],
        "both full URLs, in order"
    );
    assert!(built(&rt, "copy-socks") && built(&rt, "copy-http"));
}

#[test]
fn render_inspector_health_section() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    assert_eq!(text_of(&rt, "health-verdict"), "Live \u{b7} 84 ms");
    assert!(built(&rt, "health-sparkline"));
    assert_eq!(
        texts_under(&rt, "probe-9").last().map(String::as_str),
        Some("84 ms")
    );
    assert!(built(&rt, "inspector-test-url"));
    assert!(built(&rt, "inspector-clear-health"));

    rt.update(|app, _| {
        let id = app.rows[0].id.clone();
        app.health.insert(
            id.clone(),
            dead("url test via 127.0.0.1:10801: timed out waiting for response headers"),
        );
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(text_of(&rt, "health-verdict"), "Dead \u{b7} timeout");
    assert_eq!(field_value(&rt, "health-cause"), "Egress");
    assert!(built(&rt, "health-cause-detail"));
}

#[test]
fn render_inspector_actions() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    assert_eq!(text_of(&rt, "inspector-start"), "Stop");
    for key in [
        "inspector-test",
        "inspector-edit-endpoint",
        "inspector-more",
    ] {
        assert!(built(&rt, key), "{key} is in the operate row");
    }

    rt.update(|app, _| {
        app.running.clear();
        let id = app.rows[0].id.clone();
        app.health.insert(id, dead("connection refused"));
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(
        text_of(&rt, "inspector-start"),
        "Retry",
        "a failed row's first verb is Retry"
    );
}

#[test]
fn render_inspector_console_link() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    settle(&mut rt);
    reveal_bottom(&mut rt);
    assert_eq!(text_of(&rt, "inspector-open-console"), "Open console");
    let (x, y) = rt.find("inspector-open-console").expect("the link");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.console_open);
    assert_eq!(rt.state.console_scope, ConsoleScope::Selected);
}

#[test]
fn render_inspector_aggregate() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    rt.update(|app, _| scene_inspector_aggregate(app));
    rt.frame(1.0 / 60.0);
    click_with(&mut rt, "row-1", Mods::default());
    click_with(
        &mut rt,
        "row-2",
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        text_of(&rt, "aggregate-count"),
        "2 selected \u{b7} 0 serving \u{b7} 0 dead"
    );
    assert!(built(&rt, "inspector-operate"));
}

#[test]
fn render_detail_usage() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    assert_eq!(
        field_value(&rt, "session-traffic"),
        "TX 12.0 MB \u{b7} RX 340.0 MB"
    );
    assert!(built(&rt, "session-since"));
    assert!(built(&rt, "session-last-probe"));
}

#[test]
fn render_detail_history() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    assert!(built(&rt, "probe-9"), "ten probes are listed");
    assert!(!built(&rt, "probe-10"), "the eleventh is not");

    rt.update(|app, _| {
        let id = app.rows[0].id.clone();
        app.history.insert(
            id.clone(),
            probes(&id, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
        );
    });
    rt.frame(1.0 / 60.0);
    assert!(built(&rt, "probe-9"));
    assert!(!built(&rt, "probe-10"), "the table keeps the newest ten");
}

#[test]
fn latency_sparkline() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    let spark = element(&rt, "health-sparkline");
    assert!(
        spark.rect[2] > 200.0,
        "the inspector's sparkline takes width"
    );
    assert!(built(&rt, "sparkline"), "the row's Health cell shares it");
}

#[test]
fn only_auto_start_carries_the_state_note() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    assert!(built(&rt, "session-note"));
    let notes = rt
        .elements()
        .iter()
        .filter(|e| e.key.as_deref() == Some("session-note") && !e.exiting)
        .count();
    assert_eq!(notes, 1, "one note, in Session");

    rt.update(|app, _| {
        let id = app.rows[0].id.clone();
        if let Some(row) = app.rows.iter_mut().find(|row| row.id == id) {
            row.enabled = false;
        }
    });
    rt.frame(1.0 / 60.0);
    assert!(!built(&rt, "session-note"), "off writes no note");
}

#[test]
fn the_endpoint_is_pinned_and_inside_the_inspector_on_the_first_frame() {
    // The contract's size, and the window's minimum: the endpoint stays
    // pinned and inside the inspector at both.
    for size in [(1200.0, 800.0), (1100.0, 640.0)] {
        for dark in [true, false] {
            let mut rt = runtime_at(size, dark);
            serving_row(&mut rt);
            let inspector = element(&rt, "inspector").rect;
            let endpoint = element(&rt, "inspector-endpoint").rect;
            assert!(
                endpoint[0] >= inspector[0] - 0.5
                    && endpoint[1] >= inspector[1] - 0.5
                    && endpoint[0] + endpoint[2] <= inspector[0] + inspector[2] + 0.5
                    && endpoint[1] + endpoint[3] <= inspector[1] + inspector[3] + 0.5,
                "the endpoint is inside the inspector: {endpoint:?} in {inspector:?}"
            );
            let sections = element(&rt, "inspector-sections").rect;
            assert!(
                endpoint[1] + endpoint[3] <= sections[1] + 0.5,
                "the endpoint stands above the scroll, not in it"
            );
        }
    }
}

#[test]
fn the_operate_row_is_inside_the_inspector_on_the_first_frame() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    let inspector = element(&rt, "inspector").rect;
    let operate = element(&rt, "inspector-operate").rect;
    assert!(
        operate[0] >= inspector[0] - 0.5
            && operate[1] >= inspector[1] - 0.5
            && operate[0] + operate[2] <= inspector[0] + inspector[2] + 0.5
            && operate[1] + operate[3] <= inspector[1] + inspector[3] + 0.5,
        "the operate row is inside the inspector: {operate:?} in {inspector:?}"
    );
}

#[test]
fn the_resting_card_names_what_the_inspector_shows() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    rt.update(|app, _| scene_inspector_resting(app));
    rt.frame(1.0 / 60.0);
    assert!(built(&rt, "inspector-resting"));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref()
                == Some("Select a config to see its endpoint, health and log.")),
        "the card says what the inspector shows"
    );
    assert!(!built(&rt, "inspector-endpoint"));
}

#[test]
fn the_aggregate_lists_only_the_fields_that_vary() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    rt.update(|app, _| scene_inspector_aggregate(app));
    rt.frame(1.0 / 60.0);
    click_with(&mut rt, "row-1", Mods::default());
    click_with(
        &mut rt,
        "row-2",
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert!(built(&rt, "aggregate-protocol"), "the protocols differ");
    assert!(built(&rt, "aggregate-group"), "the groups differ");
    assert!(!built(&rt, "aggregate-upstream"), "the upstream is shared");
    assert!(
        !built(&rt, "aggregate-auto-start"),
        "the launch setting is shared"
    );

    click_with(&mut rt, "row-1", Mods::default());
    click_with(
        &mut rt,
        "row-3",
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    assert!(built(&rt, "aggregate-protocol"));
    assert!(!built(&rt, "aggregate-group"), "both rows are in work");
}

#[test]
fn a_stopped_row_shows_no_health_and_no_session() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    rt.update(|app, _| scene_inspector_stopped(app));
    rt.frame(1.0 / 60.0);
    for key in [
        "inspector-endpoint",
        "inspector-operate",
        "inspector-route",
        "inspector-source",
    ] {
        assert!(built(&rt, key), "{key} is shown on a stopped row");
    }
    for key in ["inspector-health", "inspector-session", "inspector-log"] {
        assert!(!built(&rt, key), "{key} is omitted on a stopped row");
    }
}

#[test]
fn a_chain_lists_its_hops_and_each_hop_selects_its_config() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    rt.update(|app, _| {
        scene_running(app);
        let mut chain = app.rows[0].clone();
        chain.id = "chain".to_owned();
        chain.name = "Chain to Frankfurt".to_owned();
        chain.protocol = "chain".to_owned();
        chain.params = Secret::new(r#"{"nodes":["1","2"]}"#);
        app.rows.push(chain);
        app.sync();
        app.table.select(crate::row_key("chain"));
        app.cursor_moved();
        app.inspector.set_open(true);
    });
    rt.frame(1.0 / 60.0);
    settle(&mut rt);
    assert_eq!(text_of(&rt, "route-hop-0"), "Amsterdam edge");
    assert_eq!(text_of(&rt, "route-hop-1"), "Frankfurt relay");

    let (x, y) = rt.find("route-hop-1").expect("the second hop");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(selected_rows(&rt), ["2"], "a hop selects its config");
}

#[test]
fn the_inspector_takes_width_and_the_engine_bar_does_not_move() {
    let size = (1200.0, 800.0);
    let mut rt = runtime_at(size, true);
    serving_row(&mut rt);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    let bar = element(&rt, "engine-bar").rect;
    let table_before = element(&rt, "table").rect;

    rt.key(ctrl_i());
    let samples: Vec<[f32; 4]> = (0..30)
        .map(|_| {
            rt.frame(1.0 / 60.0);
            element(&rt, "engine-bar").rect
        })
        .collect();
    assert!(!rt.state.inspector.is_open());
    let table_after = element(&rt, "table").rect;
    assert_eq!(
        table_after[3], table_before[3],
        "the inspector never takes height"
    );
    assert!(
        table_after[2] > table_before[2],
        "closing the inspector gives the table its width back"
    );
    for (frame, rect) in samples.iter().enumerate() {
        assert_eq!(
            *rect, bar,
            "frame {frame}: the engine bar did not move with the inspector"
        );
    }

    rt.key(ctrl_i());
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.inspector.is_open());
    let table_open = element(&rt, "table").rect;
    assert!(
        (table_before[2] - table_open[2]).abs() <= 1.0,
        "opening takes width from the table again"
    );
    assert_eq!(table_open[3], table_before[3], "and no height");
}

/// New: the sections scroll reaches its last section, and reopening starts
/// clamped at the top. The scroll is a viewport the user drives; its clamp
/// is what keeps the first frame honest after a deep scroll.
#[test]
fn inspector_body_scrolls_to_reach_below_fold_sections() {
    let mut rt = runtime_at((1100.0, 640.0), true);
    serving_row(&mut rt);
    let viewport = element(&rt, "inspector-sections").rect;

    // The last section starts below the fold at the minimum height: the
    // source section is the last one built.
    let last = element(&rt, "inspector-source").rect;
    assert!(
        last[1] + last[3] > viewport[1] + viewport[3],
        "the last section is below the fold before the scroll: {last:?} in {viewport:?}"
    );

    // Scroll the body to its bottom: the last section comes inside.
    reveal_bottom(&mut rt);
    let viewport = element(&rt, "inspector-sections").rect;
    let last = element(&rt, "inspector-source").rect;
    assert!(
        last[1] + last[3] <= viewport[1] + viewport[3] + 0.5,
        "the last section is inside the viewport at the bottom: {last:?} in {viewport:?}"
    );
    assert!(
        last[1] >= viewport[1] - 0.5,
        "and its top has not been scrolled past the top edge: {last:?} in {viewport:?}"
    );

    // Rebuilding from a fresh state clamps at the top: the first section's
    // top edge is at the viewport's, never partway down.
    let mut rt = runtime_at((1100.0, 640.0), true);
    serving_row(&mut rt);
    let viewport = element(&rt, "inspector-sections").rect;
    let first = element(&rt, "inspector-health").rect;
    assert!(
        (first[1] - viewport[1]).abs() <= 1.0,
        "a fresh open clamps at the top: {first:?} in {viewport:?}"
    );
}

/// Old `tests/inspector.rs`: the endpoint's Copy buttons put the row's own
/// URLs on the clipboard, in full, bind-only.
#[test]
fn t06_endpoint_copy_copies_the_rows_urls() {
    let mut rt = runtime_at((1200.0, 800.0), true);
    serving_row(&mut rt);
    // The pane's opening spring runs out, so the buttons sit at their final
    // rects before a press.
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);

    let press = |rt: &mut Runtime<App>, key: &str| {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is built"));
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
    };
    press(&mut rt, "copy-socks");
    assert_eq!(
        board.text().map(|text| text.to_string()).as_deref(),
        Some("socks5://127.0.0.1:10801"),
        "copy-socks puts the SOCKS URL on the board"
    );
    press(&mut rt, "copy-http");
    assert_eq!(
        board.text().map(|text| text.to_string()).as_deref(),
        Some("http://127.0.0.1:10801"),
        "copy-http puts the HTTP URL on the board"
    );
}
