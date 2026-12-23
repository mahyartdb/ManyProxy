//! The engine bar and the console: what the bar counts, the dock's three
//! views and their scope, the slide's motion gate, and the data the table's
//! Health, Upstream and Traffic cells waited for.

use std::sync::mpsc;

use manyproxy_core::{
    LogLevel, RowHealth, RowState, Secret, StatusFacet, ENGINE_POLL_TICK_SECS,
    TRAFFIC_FAST_TICK_SECS,
};
use rune::motion_gate::AllowRow;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::*;
use batch_tests::{click_with, startable_library_at};
use shell_tests::{ctrl_backtick, element, rect, runtime_at};

/// Ctrl+1..3: the console's views, by their place in the strip.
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

/// The text a `text` element keyed `key` shows.
fn text_of(rt: &Runtime<App>, key: &str) -> String {
    element(rt, key).text.unwrap_or_default()
}

/// Whether the element keyed `key` is built and not leaving.
fn built(rt: &Runtime<App>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

/// The six-row table scene with three serving, one crashed, on `rt`.
fn engine_scene(rt: &mut Runtime<App>) {
    rt.update(|app, _| {
        scene_running(app);
        app.running = ["1", "3", "5"].iter().map(|id| (*id).to_owned()).collect();
        app.crashed = ["4"].iter().map(|id| (*id).to_owned()).collect();
        app.engine = Engine::Ready;
        app.traffic
            .insert("1".to_owned(), (340 * 1024 * 1024, 12 * 1024 * 1024));
        app.traffic
            .insert("3".to_owned(), (90 * 1024 * 1024, 4 * 1024 * 1024));
        app.sync();
    });
    rt.frame(1.0 / 60.0);
}

fn log_line(config: Option<&str>, level: LogLevel, message: &str) -> console::Line {
    console::Line {
        at: manyproxy_core::now_unix(),
        config_id: config.map(str::to_owned),
        level,
        message: message.to_owned(),
    }
}

fn conn(core: &str, id: &str, row: Option<&str>, rx: u64, tx: u64) -> console::Conn {
    console::Conn {
        core: core.to_owned(),
        id: id.to_owned(),
        dest: format!("{id}.example.com:443"),
        row_id: row.map(str::to_owned),
        rx_bytes: rx,
        tx_bytes: tx,
    }
}

/// The console open on `tab`, settled, on the engine scene.
fn console_scene(rt: &mut Runtime<App>, tab: ConsoleTab) {
    engine_scene(rt);
    rt.update(|app, _| {
        app.console_open = true;
        app.console_height = 240.0;
        app.console_tab = tab;
        app.console_scope = ConsoleScope::All;
    });
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

// --- The runtime line's clock ---------------------------------------------

/// A poll reply at `now`, from a worker that started at `started_at`.
fn polled(now: i64, started_at: i64) -> Msg {
    Msg::Polled(Box::new(PollReply {
        binary: Ok(()),
        lines: Vec::new(),
        conns: Vec::new(),
        traffic: HashMap::new(),
        crashed: HashSet::new(),
        processes: Vec::new(),
        database_bytes: None,
        now,
        started_at,
    }))
}

/// The runtime lines the Traffic tab paints, as the tree reports them.
fn runtime_texts(rt: &Runtime<App>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "listitem" && e.path.contains("console-runtime"))
        .filter_map(|e| e.label)
        .collect()
}

/// The console's uptime comes from the reply, never from a clock the view
/// reads: two replies at different times show different uptimes with no frame
/// in between, and with no reply the line is absent rather than "now".
#[test]
fn the_runtime_uptime_comes_from_the_reply_not_a_view_clock() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Traffic);

    // No reply has landed: no uptime to state, and no clock is read to make
    // one up.
    assert!(
        !runtime_texts(&rt)
            .iter()
            .any(|line| line.starts_with("Uptime")),
        "with no reply there is no uptime line: {:?}",
        runtime_texts(&rt)
    );
    assert_eq!(rt.state.now, None, "and the view holds no clock of its own");
    assert_eq!(rt.state.uptime_secs(), None);

    // A reply 90 seconds after the worker started.
    let started = 1_700_000_000;
    rt.update_if(|app, tx| apply(app, tx, polled(started + 90, started)));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.uptime_secs(), Some(90));
    let first = runtime_texts(&rt);
    assert_eq!(
        first.first().map(String::as_str),
        Some("Uptime: 1m 30s"),
        "the first reply's uptime is what the tree shows: {first:?}"
    );

    // The same state, more frames: a view is a function of state, so nothing
    // moves without a reply.
    for _ in 0..120 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        runtime_texts(&rt),
        first,
        "frames alone never change the uptime"
    );

    // A later reply carries the later uptime, and it lands at once.
    rt.update_if(|app, tx| apply(app, tx, polled(started + 3_723, started)));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.uptime_secs(), Some(3_723));
    let second = runtime_texts(&rt);
    assert_eq!(
        second.first().map(String::as_str),
        Some("Uptime: 1h 2m"),
        "the later reply's uptime shows: {second:?}"
    );
    assert_ne!(first, second, "the two replies read differently");
}

/// The inspector's and the nav's relative figures read the same reply clock:
/// with no reply they say so instead of measuring against a view's own now.
#[test]
fn the_relative_figures_need_the_reply_clock_too() {
    let mut rt = runtime_at((1100.0, 720.0));
    rt.update(|app, _| {
        scene_inspector(app);
        app.now = None;
    });
    rt.frame(1.0 / 60.0);
    assert!(
        !built(&rt, "session-since"),
        "no reply clock, so no serving-since figure"
    );
    let probe = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("value") && e.path.contains("session-last-probe"))
        .and_then(|e| e.text)
        .unwrap_or_default();
    assert_eq!(
        probe, "No probe yet",
        "and the last probe states nothing rather than reading a clock"
    );

    // One reply, and every relative figure measures from it.
    let started = manyproxy_core::now_unix();
    rt.update(|app, _| {
        app.started_at
            .insert(app.rows[0].id.clone(), started - 4_320);
    });
    rt.update_if(|app, tx| apply(app, tx, polled(started, started)));
    rt.frame(1.0 / 60.0);
    let since = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("value") && e.path.contains("session-since"))
        .and_then(|e| e.text)
        .unwrap_or_default();
    assert!(
        since.ends_with("1 h 12 m"),
        "serving since is measured from the reply's clock: {since}"
    );
}

// --- The engine bar -------------------------------------------------------

/// Old `tests/shell.rs`: the bar spans the table and the inspector and never
/// the nav, and never moves.
#[test]
fn engine_bar_spans_the_split_but_not_the_nav() {
    let mut rt = runtime_at((1100.0, 720.0));
    engine_scene(&mut rt);
    rt.update(|app, _| app.inspector.set_open(true));
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    let bar = rect(&rt, "engine-bar");
    let nav = rect(&rt, "sidebar-pane");
    assert_eq!(
        bar[0], 0.0,
        "the bar starts at the window's left edge, not the nav's"
    );
    assert_eq!(
        bar[0] + bar[2],
        1100.0,
        "and ends at the window's right edge"
    );
    assert!(nav[2] > 0.0, "the nav stands beside it");
    assert_eq!(
        bar[1] + bar[3],
        720.0,
        "the bar's bottom edge is the window's"
    );
    assert_eq!(bar[1], 720.0 - engine_bar::HEIGHT);
}

/// Old `tests/inspector.rs`: Ctrl+` opens and closes the dock, and the bar
/// stays where it was.
#[test]
fn ctrl_backtick_toggles_console_and_engine_bar_does_not_move() {
    let mut rt = runtime_at((1100.0, 720.0));
    engine_scene(&mut rt);
    let before = rect(&rt, "engine-bar");
    let table = rect(&rt, "table");

    rt.key(ctrl_backtick());
    let mut samples = Vec::new();
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
        samples.push(rect(&rt, "engine-bar"));
    }
    assert!(rt.state.console_open, "Ctrl+` opens the console");
    assert!(built(&rt, "console"), "and the dock is on screen");
    // The bar's Console button says it expanded the dock, in step with the
    // state a reader asks the button about.
    assert!(
        a11y_state(&rt, "console-toggle", "expanded"),
        "the open dock is announced expanded: {}",
        a11y_node(&rt, "console-toggle")
    );
    for (frame, r) in samples.iter().enumerate() {
        assert_eq!(*r, before, "frame {frame}: the bar moved with the console");
    }
    assert_eq!(
        table[3] - rect(&rt, "table")[3],
        240.0,
        "the console takes exactly its 240pt from the rows"
    );

    rt.key(ctrl_backtick());
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rect(&rt, "engine-bar"),
            before,
            "closing never moves the bar"
        );
    }
    assert!(!rt.state.console_open);
    assert!(
        a11y_state(&rt, "console-toggle", "collapsed"),
        "the closed dock is announced collapsed: {}",
        a11y_node(&rt, "console-toggle")
    );
    assert_eq!(
        rect(&rt, "table")[3],
        table[3],
        "closing gives the rows their height back"
    );
}

/// Old `tests/inspector.rs`: a launch starts collapsed on Logs at scope All,
/// with no filter and no pause.
#[test]
fn console_starts_collapsed_and_launch_defaults_are_logs_all() {
    let (jobs, _queue) = mpsc::channel();
    let app = App::new(jobs);
    assert!(!app.console_open, "the console starts collapsed");
    assert_eq!(app.console_tab, ConsoleTab::Logs);
    assert_eq!(app.console_scope, ConsoleScope::All);
    assert_eq!(app.console_level, None, "no level filter");
    assert!(app.console_frozen.is_none(), "and no pause");

    let mut rt = runtime_at((1100.0, 720.0));
    engine_scene(&mut rt);
    assert!(
        !built(&rt, "console-tabs"),
        "a collapsed dock builds no tabs"
    );
    rt.key(ctrl_backtick());
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    for (key, label, on) in [
        ("t-logs", "Logs", true),
        ("t-connections", "Connections", false),
        ("t-traffic", "Traffic", false),
    ] {
        assert!(built(&rt, key), "{key} is in the strip");
        let node = a11y_node_named(&rt, "tab", label);
        let state = if on { "selected" } else { "unselected" };
        assert!(
            node.contains(&format!("\"{state}\"")),
            "{label} should be {state}: {node}"
        );
    }
    for (key, on) in [
        ("console-scope-all", true),
        ("console-scope-selected", false),
    ] {
        assert!(built(&rt, key), "{key} is in the strip");
        let node = a11y_node(&rt, key);
        let state = if on { "expanded" } else { "collapsed" };
        assert!(
            node.contains(&format!("\"{state}\"")),
            "{key} should be {state}: {node}"
        );
    }
}

/// New: the one number is how many are serving, and the tray tooltip carries
/// the same string.
#[test]
fn the_one_number_is_how_many_are_serving() {
    let mut rt = runtime_at((1100.0, 720.0));
    engine_scene(&mut rt);
    let serving = element(&rt, "serving");
    assert_eq!(serving.role, "status", "the count is a status, not a label");
    assert_eq!(serving.label.as_deref(), Some("3 serving"));
    assert_eq!(element(&rt, "serving-count").text.as_deref(), Some("3"));
    assert_eq!(
        engine_bar::serving_string(&rt.state),
        "3 serving",
        "the tray tooltip reads the same string"
    );

    // Stopping a row moves the count and nothing else.
    rt.update(|app, _| {
        app.running.remove("3");
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(element(&rt, "serving").label.as_deref(), Some("2 serving"));
    assert_eq!(
        engine_bar::serving_string(&rt.state),
        "2 serving",
        "and the tray follows"
    );
    assert_eq!(
        engine_bar::serving_string(&rt.state),
        element(&rt, "serving").label.unwrap_or_default(),
        "the two strings are one"
    );
}

/// New: nothing beside the count moves when it grows.
#[test]
fn nothing_beside_the_serving_count_moves_when_it_grows() {
    let mut rt = runtime_at((1100.0, 720.0));
    // Twelve rows, nine serving and one failing: the count is one digit.
    rt.update(|app, _| {
        seed(
            app,
            (1..=12)
                .map(|i| ProxyConfig {
                    id: i.to_string(),
                    name: format!("Configuration {i:02}"),
                    protocol: "shadowsocks".to_owned(),
                    params: Secret::default(),
                    group: "work".to_owned(),
                    enabled: true,
                    bind_ip: "127.0.0.1".to_owned(),
                    port: 10800 + i as u16,
                    subscription_id: None,
                    identity_key: None,
                    preset_id: None,
                })
                .collect(),
        );
        app.engine = Engine::Ready;
        app.running = (1..=9).map(|i| i.to_string()).collect();
        app.crashed = ["12"].iter().map(|id| (*id).to_owned()).collect();
        app.sync();
    });
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    // What must not move when the count grows: the bar itself, the failing
    // chip beside the count, and the chrome after the spacer. The all-verbs
    // legitimately change: one more row serving is one fewer to start, so
    // `Start all 2` becomes `Start all 1` and its own width changes with it.
    let beside = ["console-toggle", "test", "engine-help"];
    let before: Vec<[f32; 4]> = beside.iter().map(|key| rect(&rt, key)).collect();
    let bar = rect(&rt, "engine-bar");
    let failing_before = rect(&rt, "failing");
    let count_before = rect(&rt, "serving-count");
    assert_eq!(element(&rt, "serving-count").text.as_deref(), Some("9"));
    // The tenth row starts serving: the count grows from one digit to two,
    // and the failing chip beside it stays as it was.
    rt.update(|app, _| {
        app.running.insert("10".to_owned());
    });
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        element(&rt, "serving-count").text.as_deref(),
        Some("10"),
        "ten of twelve are serving"
    );
    assert!(
        rect(&rt, "serving-count")[2] > count_before[2],
        "the count did widen, so the test has something to prove"
    );
    assert_eq!(
        rect(&rt, "failing"),
        failing_before,
        "the chip beside it stays"
    );
    for (key, was) in beside.iter().zip(&before) {
        // Within half a point: `Start all N`'s own label changed width in the
        // same commit, and its sub-pixel change reaches the controls after it.
        // A count that pushed them would move them by a whole digit.
        assert!(
            (rect(&rt, key)[0] - was[0]).abs() <= 0.5
                && rect(&rt, key)[2] == was[2]
                && rect(&rt, key)[3] == was[3],
            "{key} moved when the serving count grew: {:?} was {was:?}",
            rect(&rt, key)
        );
    }
    assert_eq!(rect(&rt, "engine-bar"), bar, "and the bar stayed");
}

/// New: `N failing` in the signal-stop tone, omitted at zero, and a press
/// filters to Status=Failed.
#[test]
fn the_failing_count_names_the_failed_rows_and_filters_to_them() {
    let mut rt = runtime_at((1100.0, 720.0));
    engine_scene(&mut rt);
    let failing = element(&rt, "failing");
    assert_eq!(failing.role, "button", "the failing count is a control");
    let label = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "text" && e.path.contains("/failing/"))
        .expect("the failing label's own text");
    assert_eq!(label.text.as_deref(), Some("1 failing"));
    let tone = palette::tones(true).failed_text[0];
    assert_eq!(
        label.text_color,
        Some(tone),
        "1 failing wears the signal-stop text tone"
    );

    let (x, y) = rt.find("failing").expect("the failing button");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.query.statuses,
        [StatusFacet::Dead].into_iter().collect(),
        "the press filters to Status=Failed"
    );
    assert_eq!(rt.state.visible, ["4"], "and shows exactly that row");

    rt.update(|app, _| app.crashed.clear());
    rt.frame(1.0 / 60.0);
    assert!(!built(&rt, "failing"), "omitted at zero");
}

/// New: while the binary is missing the bar is the standing banner.
#[test]
fn the_missing_engine_banner_names_the_folder_and_two_actions() {
    let mut rt = runtime_at((1100.0, 720.0));
    rt.update(|app, _| {
        app.engine = Engine::Missing {
            binary: "mihomo.exe".to_owned(),
            searched: "C:\\Tools\\ManyProxy\\".to_owned(),
        };
    });
    rt.frame(1.0 / 60.0);
    let bar = element(&rt, "engine-bar");
    assert_eq!(bar.role, "toolbar");
    assert_eq!(bar.label.as_deref(), Some("Engine"));
    assert_eq!(
        rect(&rt, "engine-bar"),
        [0.0, 720.0 - engine_bar::HEIGHT, 1100.0, engine_bar::HEIGHT],
        "the banner is the bar, at its own rect"
    );
    let words = element(&rt, "engine-missing").label.unwrap_or_default();
    assert!(
        words.starts_with("ManyProxy cannot start any config: mihomo.exe is not beside the app."),
        "the first sentence says what did not happen: {words}"
    );
    assert!(
        words.contains("C:\\Tools\\ManyProxy\\"),
        "the second names the folder it looked in: {words}"
    );
    assert!(
        words.contains("never downloads an engine on its own"),
        "and says ManyProxy fetches nothing: {words}"
    );
    for key in ["engine-open-folder", "engine-how-to"] {
        assert!(built(&rt, key), "{key} is the banner's button");
    }
    // The whole sentence shows at the window's minimum: a cut one does not
    // say why, and the bar's one line is all there is.
    let message = element(&rt, "engine-missing");
    assert!(
        !message.text_cut,
        "the banner is cut at 1100: {:?}",
        message.rect
    );
    assert_eq!(message.label.as_deref(), Some(words.as_str()));
    for key in ["serving", "start-all", "stop-all", "console-toggle", "test"] {
        assert!(
            !built(&rt, key),
            "{key} is gone while the engine is missing"
        );
    }

    // The two actions go where they say: the folder opens, the page opens.
    let (x, y) = rt.find("engine-open-folder").expect("Open app folder");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    let requests = rt.take_path_requests();
    assert_eq!(requests.len(), 1, "one folder request");
    assert_eq!(
        requests[0].path.to_string_lossy(),
        "C:\\Tools\\ManyProxy\\",
        "to the folder it named"
    );
}

/// New: `Test ▾` carries the three verbs, and Clear results runs the
/// existing confirm.
#[test]
fn engine_bar_test_menu_carries_the_three_verbs() {
    let mut rt = runtime_at((1100.0, 720.0));
    engine_scene(&mut rt);
    let (x, y) = rt.find("test").expect("Test ▾");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    for key in [
        "engine-test-all",
        "engine-stop-testing",
        "engine-clear-results",
    ] {
        assert!(built(&rt, key), "{key} is in the menu");
    }
    assert_eq!(
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.role == "menuitem")
            .filter_map(|e| e.label.or(e.text))
            .collect::<Vec<_>>(),
        ["Test all", "Stop testing", "Clear results"],
        "in the contract's order"
    );
}

/// Old `tests/inspector.rs`: Clear results opens the existing confirm and
/// clears.
#[test]
fn engine_bar_clear_test_results_opens_the_existing_confirm_and_clears() {
    let mut h = Harness::new(library());
    h.load();
    let row = h.row("Alpha");
    h.rt.update(|app, _| {
        app.engine = Engine::Ready;
        app.health.insert(
            row.id.clone(),
            RowHealth {
                state: RowState::Dead,
                latency_ms: None,
                cause: Some("timeout".to_owned()),
                cause_kind: None,
            },
        );
        app.history.insert(row.id.clone(), Vec::new());
    });
    h.frame();

    h.click("test");
    h.click("engine-clear-results");
    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .expect("the existing clear-health confirm opens");
    assert_eq!(dialog.label.as_deref(), Some("Clear test results"));
    assert!(
        h.rt.state.health.contains_key(&row.id),
        "nothing is cleared before the answer"
    );

    h.click("clear-health-cancel");
    assert!(h.rt.state.confirm.is_none(), "Cancel clears the confirm");
    assert!(
        h.rt.state.health.contains_key(&row.id),
        "and clears nothing"
    );

    h.click("test");
    h.click("engine-clear-results");
    h.click("clear-health-clear");
    h.run_jobs();
    assert!(
        !h.rt.state.health.contains_key(&row.id),
        "confirming clears the health evidence"
    );
    assert!(
        h.rt.state.history.get(&row.id).is_none_or(Vec::is_empty),
        "and the history with it"
    );
}

/// Old `tests/shell.rs`: the bar's verbs use the same confirmations as the
/// retired Tools menu.
#[test]
fn engine_bar_actions_use_the_existing_confirmations() {
    let mut h = Harness::new(library());
    h.load();
    h.rt.update(|app, _| app.engine = Engine::Ready);
    h.frame();

    // Start all keeps the LAN confirmation: Beta binds 0.0.0.0.
    h.click("start-all");
    assert!(
        h.jobs.try_recv().is_err(),
        "nothing starts before the answer"
    );
    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .expect("Start all asks before a LAN bind");
    assert_eq!(
        dialog.description.as_deref(),
        Some(
            manyproxy_core::lan_confirm_description(&[("Beta".to_owned(), "0.0.0.0".to_owned())])
                .as_str()
        )
    );
    assert_eq!(
        h.rt.state.running.len(),
        0,
        "nothing serves before the confirmation"
    );
    h.click("lan-confirm-cancel");
    assert!(h.rt.state.confirm.is_none());

    // Start all on loopback rows sends the batch at once.
    let jobs = {
        h.rt.update(|app, _| {
            app.scope = manyproxy_core::LibraryScope::Group("work".to_owned());
            app.sync();
        });
        h.frame();
        h.click("start-all");
        let mut sent = Vec::new();
        while let Ok(job) = h.jobs.try_recv() {
            sent.push(job);
        }
        sent
    };
    assert_eq!(jobs.len(), 1, "one batch job");
    assert!(matches!(
        jobs[0],
        Job::Batch {
            verb: BatchVerb::Start,
            ..
        }
    ));

    // Stop all keeps the running-row confirmation, and names the count.
    h.rt.update(|app, _| {
        app.scope = manyproxy_core::LibraryScope::All;
        app.running.insert(app.rows[0].id.clone());
        app.running.insert(app.rows[2].id.clone());
        app.sync();
    });
    h.frame();
    h.click("stop-all");
    assert!(
        h.jobs.try_recv().is_err(),
        "Stop all asks before it stops anything"
    );
    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .expect("Stop all asks before it kills");
    assert_eq!(dialog.label.as_deref(), Some("Stop all endpoints"));
    let description = dialog.description.unwrap_or_default();
    assert!(
        description.contains("2 running endpoints:"),
        "{description}"
    );
    assert_eq!(
        h.rt.state.running.len(),
        2,
        "the endpoints serve until the confirmation"
    );
    h.click("stop-all-cancel");
    assert!(h.jobs.try_recv().is_err(), "Cancel stops nothing");

    h.click("stop-all");
    h.click("stop-all-stop");
    let job = h
        .jobs
        .try_recv()
        .expect("the confirmed Stop all sends one job");
    assert!(matches!(
        job,
        Job::Batch {
            verb: BatchVerb::Stop,
            ..
        }
    ));
}

/// Old `tests/engine.rs`: `Stop all` names the rows it stops, and Stop testing
/// rides the same menu.
#[test]
fn ticket43_stop_all_confirms_naming_count() {
    let mut h = Harness::new(library());
    h.load();
    h.rt.update(|app, _| {
        app.engine = Engine::Ready;
        app.running = app.rows.iter().map(|row| row.id.clone()).collect();
        app.sync();
    });
    h.frame();
    h.click("stop-all");
    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .expect("the confirm opens");
    let description = dialog.description.unwrap_or_default();
    assert!(
        description.contains("4 running endpoints:"),
        "the confirm names the count: {description}"
    );
    for row in &h.rt.state.rows {
        assert!(
            !description.contains(&row.name),
            "a four-row set is named by count alone, not {}: {description}",
            row.name
        );
    }
    assert_eq!(h.rt.state.running.len(), 4, "nothing stopped yet");

    // Test all and Stop testing ride the menu.
    h.click("stop-all-cancel");
    h.click("test");
    h.click("engine-test-all");
    let job = h.jobs.try_recv().expect("Test all sends one batch");
    assert!(matches!(
        job,
        Job::Batch {
            verb: BatchVerb::Test,
            ..
        }
    ));
    assert!(h.rt.state.testing, "the batch is in flight");
    h.click("test");
    h.click("engine-stop-testing");
    assert!(matches!(
        h.jobs.try_recv().expect("Stop testing reaches the worker"),
        Job::StopTests
    ));
}

/// Old `tests/engine.rs`: Start all starts every row in the scope, and Stop
/// all appears once something serves.
#[test]
fn t02_engine_bar_start_all_starts_every_row() {
    let mut h = Harness::new(startable_library_at(10951));
    h.load();
    h.rt.update(|app, _| app.engine = Engine::Ready);
    h.frame();
    assert_eq!(
        element(&h.rt, "start-all").label.as_deref(),
        Some("Start all 4"),
        "the verb names how many it will act on"
    );
    assert!(
        !built(&h.rt, "stop-all"),
        "nothing serves, so Stop all has nothing to stop"
    );

    h.click("start-all");
    h.run_jobs();
    assert_eq!(
        h.worker.engine.running_count(),
        4,
        "global Start starts every endpoint"
    );
    assert_eq!(
        element(&h.rt, "stop-all").label.as_deref(),
        Some("Stop all 4")
    );
    assert!(
        !built(&h.rt, "start-all"),
        "with every row serving, Start all has nothing left to do"
    );
}

/// Old `tests/engine.rs`: a Start all with nothing to start says so instead of
/// sending a job.
#[test]
fn t02_engine_bar_start_all_toasts_honestly_when_empty() {
    let mut h = Harness::new(Store::open_in_memory().expect("in-memory store opens"));
    h.load();
    h.rt.update(|app, _| app.engine = Engine::Ready);
    h.frame();
    assert!(
        !built(&h.rt, "start-all"),
        "with no rows there is no Start all to press"
    );
    assert!(h.jobs.try_recv().is_err(), "and nothing to send");

    let mut h = Harness::new(library());
    h.load();
    h.rt.update(|app, _| {
        app.engine = Engine::Ready;
        app.running = app.rows.iter().map(|row| row.id.clone()).collect();
        app.sync();
    });
    h.frame();
    assert!(
        !built(&h.rt, "start-all"),
        "with every row serving, Start all has nothing to do and is omitted"
    );
    assert!(
        manyproxy_core::start_all_message(0).contains("Nothing to start"),
        "core's own words for an empty start"
    );
}

// --- The console ----------------------------------------------------------

/// Old `src/app/console.rs`: the dock's height is the density's, 240 and 220.
#[test]
fn console_height() {
    // The dock's own clamp is the contract's 160 to 480, and the default the
    // pane opens at is 240.
    assert_eq!(shell::CONSOLE_MIN, 160.0);
    assert_eq!(shell::CONSOLE_MAX, 480.0);
    assert_eq!(App::new(mpsc::channel().0).console_height, 240.0);
    let at_240 = shell::console_height(516.0, shell::console_ratio(516.0, 240.0));
    assert!(
        (at_240 - 240.0).abs() < 0.01,
        "a 516pt split shows the console at its 240: {at_240}"
    );
    assert_eq!(
        shell::console_height(516.0, 1.0),
        shell::CONSOLE_MIN,
        "and a ratio of 1 clamps to its floor"
    );
}

/// Old `src/app/console.rs`: a collapsed dock is no element at all, so the
/// engine bar never moves because nothing above it changed height.
#[test]
fn render_console_slot() {
    let mut rt = runtime_at((1100.0, 720.0));
    engine_scene(&mut rt);
    let bar = rect(&rt, "engine-bar");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("console")),
        "one element is mounted for the dock whether or not it stands"
    );
    assert!(!built(&rt, "console-tabs"), "closed, it builds no strip");
    rt.key(ctrl_backtick());
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(built(&rt, "console-tabs"), "open, it does");
    assert_eq!(rect(&rt, "engine-bar"), bar, "and the bar never moved");
}

/// Old `src/app/console.rs`: the dock is one element holding the strip and
/// the active tab's body.
#[test]
fn render_console() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Logs);
    for key in [
        "console",
        "console-content",
        "console-stack",
        "console-strip",
        "console-logs",
    ] {
        assert!(built(&rt, key), "{key} is built");
    }
    let dock = rect(&rt, "console");
    assert_eq!(dock[3], 240.0, "the dock stands at its height: {dock:?}");
    let content = rect(&rt, "console-content");
    assert_eq!(
        content[3], 240.0,
        "and its content is laid out at that height"
    );
    assert!(
        content[1] + content[3] <= dock[1] + dock[3] + 0.5,
        "pinned to the pane's bottom edge"
    );
}

/// Old `src/app/console.rs`: tabs left, scope chips at the right.
#[test]
fn render_console_header() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Logs);
    let strip = rect(&rt, "console-strip");
    for key in [
        "console-tabs",
        "console-scope-all",
        "console-scope-selected",
    ] {
        assert!(built(&rt, key), "{key} is in the strip");
    }
    // The three tabs show, with width: a strip given no room collapses them.
    for (key, title) in [
        ("t-logs", "Logs"),
        ("t-connections", "Connections"),
        ("t-traffic", "Traffic"),
    ] {
        let tab = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.role == "tab"
                    && e.label.as_deref() == Some(title)
                    && e.path.contains(&format!("/{key}/"))
            })
            .unwrap_or_else(|| panic!("{key} is a tab"));
        assert!(tab.rect[2] > 20.0, "{key} has width: {:?}", tab.rect);
    }
    let tabs = element(&rt, "console-tabs");
    let all = element(&rt, "console-scope-all");
    assert!(tabs.rect[0] >= strip[0], "the tabs are at the strip's left");
    assert!(
        all.rect[0] > tabs.rect[0] + tabs.rect[2],
        "the scope chips sit after the tabs"
    );
    assert!(
        element(&rt, "console-scope-selected").rect[0]
            + element(&rt, "console-scope-selected").rect[2]
            <= strip[0] + strip[2] + 0.5,
        "and reach the strip's right edge"
    );
    // Pause/Clear and the level filter are Logs' verbs, and stay mounted on
    // the other tabs so the strip never reflows.
    rt.key(ctrl_digit('2'));
    rt.frame(1.0 / 60.0);
    for key in ["console-pause", "console-clear", "console-level"] {
        assert!(built(&rt, key), "{key} stays mounted off Logs");
    }
}

/// Old `src/app/console.rs`: the scope's empty state is one honest line, and
/// the scope never bounces back to All.
#[test]
fn render_scope_empty() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Logs);
    rt.update(|app, _| app.set_console_scope(ConsoleScope::Selected));
    rt.frame(1.0 / 60.0);
    assert!(built(&rt, "console-scope-empty"));
    assert_eq!(
        text_of(&rt, "console-empty-selected"),
        "Select a config to scope this console."
    );
    assert!(
        !built(&rt, "console-logs"),
        "no tab body paints over the empty state"
    );
    assert_eq!(
        rt.state.console_scope,
        ConsoleScope::Selected,
        "the scope stays where the user put it"
    );
    // With one row selected the body comes back.
    click_with(&mut rt, "row-1", Mods::default());
    assert!(built(&rt, "console-logs"));
}

/// Old `src/app/console.rs`: the Logs tab is a ring of lines, tagged by level.
#[test]
fn render_console_logs() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Logs);
    rt.update(|app, _| {
        app.console_ring = vec![
            log_line(Some("1"), LogLevel::Info, "inbound listening"),
            log_line(Some("2"), LogLevel::Warn, "handshake timed out"),
            log_line(Some("3"), LogLevel::Error, "shard exited"),
        ];
    });
    rt.frame(1.0 / 60.0);
    assert!(built(&rt, "console-logs"));
    assert!(built(&rt, "console-log-list"));
    for index in 0..3 {
        assert!(built(&rt, &format!("console-log-line-{index}")));
    }
    let tags: Vec<String> = [
        "console-log-line-0",
        "console-log-line-1",
        "console-log-line-2",
    ]
    .iter()
    .map(|key| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("tag") && e.path.contains(key))
            .and_then(|e| e.text)
            .unwrap_or_default()
    })
    .collect();
    assert_eq!(
        tags,
        ["[info]", "[warn]", "[error]"],
        "each line carries its level"
    );
    assert_eq!(
        text_of(&rt, "console-log-line-2"),
        "",
        "the line itself is its two parts"
    );
    let error_tag = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("tag") && e.path.contains("console-log-line-2"))
        .expect("the error line's tag");
    assert_eq!(
        error_tag.text_color,
        Some(palette::tones(true).failed_text[0]),
        "severity tones the tag, not the whole line"
    );

    // The level filter narrows the ring.
    rt.update(|app, _| app.console_level = Some(LogLevel::Error));
    rt.frame(1.0 / 60.0);
    assert!(built(&rt, "console-log-line-0"), "the error line stays");
    assert!(!built(&rt, "console-log-line-1"), "and the others go");
    assert_eq!(rt.state.ring_lines().len(), 1, "one line at that level");
}

/// Old `tests/inspector.rs`: Selected keeps the whole selection's lines and
/// drops the global lines that belong to no config.
#[test]
fn console_logs_selected_scope_uses_the_whole_selection() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Logs);
    rt.update(|app, _| {
        app.console_ring = vec![
            log_line(Some("1"), LogLevel::Info, "alpha connected"),
            log_line(Some("2"), LogLevel::Warn, "bravo retried"),
            log_line(Some("3"), LogLevel::Error, "charlie refused"),
            log_line(None, LogLevel::Info, "engine started"),
        ];
    });
    click_with(&mut rt, "row-1", Mods::default());
    click_with(
        &mut rt,
        "row-2",
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    rt.update(|app, _| app.set_console_scope(ConsoleScope::Selected));
    rt.frame(1.0 / 60.0);
    let lines = rt.state.console_log_lines();
    assert_eq!(lines.len(), 2, "both selected configs keep their lines");
    assert_eq!(lines[0].message, "alpha connected");
    assert_eq!(lines[1].message, "bravo retried");
    assert!(built(&rt, "console-log-line-0"));
    assert!(built(&rt, "console-log-line-1"));
    assert!(
        !built(&rt, "console-log-line-2"),
        "an unselected row's line is gone"
    );
    assert!(
        !lines.iter().any(|line| line.message == "engine started"),
        "and so is the global engine line"
    );
}

/// Old `tests/inspector.rs`: Selected keeps every flow claimed by any
/// selected row, and nothing else.
#[test]
fn console_connections_selected_scope_uses_the_whole_selection() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Connections);
    rt.update(|app, _| {
        app.console_conns = vec![
            conn("mihomo", "conn-a", Some("1"), 1000, 10),
            conn("mihomo", "conn-b", Some("2"), 2000, 20),
            conn("mihomo", "conn-c", None, 9000, 90),
        ];
    });
    click_with(&mut rt, "row-1", Mods::default());
    click_with(
        &mut rt,
        "row-2",
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    rt.update(|app, _| app.set_console_scope(ConsoleScope::Selected));
    rt.frame(1.0 / 60.0);
    assert!(built(&rt, "console-connections"));
    let rows = rt.state.console_conn_rows();
    assert_eq!(rows.len(), 2, "both selected rows' flows stay");
    assert_eq!(
        rows[0].id, "conn-b",
        "the heavier selected flow paints first"
    );
    assert_eq!(rows[1].id, "conn-a");
    let dests: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.key.as_deref() == Some("console-conn-dest"))
        .filter_map(|e| e.label.or(e.text))
        .collect();
    assert_eq!(
        dests,
        ["conn-b.example.com:443", "conn-a.example.com:443"],
        "and the unclaimed flow is gone"
    );
}

/// Old `tests/inspector.rs`: the Traffic tab totals the scope and carries the
/// runtime lines in the same scroll.
#[test]
fn console_traffic_scope_totals_and_runtime_lines() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Traffic);
    rt.update(|app, _| {
        app.traffic.clear();
        app.traffic.insert("1".to_owned(), (1000, 10));
        app.traffic.insert("2".to_owned(), (2000, 20));
        app.traffic.insert("3".to_owned(), (4000, 40));
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(text_of(&rt, "console-traffic-rx"), "Session RX: 6.8 KB");
    assert_eq!(text_of(&rt, "console-traffic-tx"), "Session TX: 70 B");
    assert_eq!(text_of(&rt, "console-traffic-rows"), "Visible rows: 3");
    for id in ["1", "2", "3"] {
        assert!(built(&rt, &format!("console-traffic-exit-{id}")));
    }
    for key in [
        "console-runtime",
        "console-runtime-title",
        "console-runtime-stat-0",
    ] {
        assert!(
            built(&rt, key),
            "{key} paints in the console's Runtime group"
        );
    }

    click_with(&mut rt, "row-1", Mods::default());
    click_with(
        &mut rt,
        "row-2",
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    rt.update(|app, _| app.set_console_scope(ConsoleScope::Selected));
    rt.frame(1.0 / 60.0);
    assert_eq!(text_of(&rt, "console-traffic-rx"), "Session RX: 2.9 KB");
    assert_eq!(text_of(&rt, "console-traffic-tx"), "Session TX: 30 B");
    assert_eq!(text_of(&rt, "console-traffic-rows"), "Visible rows: 2");
    assert!(!built(&rt, "console-traffic-exit-3"));
}

/// Old `tests/inspector.rs`: Pause freezes the painted rows through new
/// records; Resume recomputes; Clear empties the ring.
#[test]
fn console_pause_freezes_rows_and_clear_empties_the_ring() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Logs);
    rt.update(|app, _| {
        app.console_ring = vec![log_line(None, LogLevel::Info, "first line")];
    });
    rt.frame(1.0 / 60.0);
    assert!(built(&rt, "console-log-line-0"));

    let (x, y) = rt.find("console-pause").expect("Pause");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(built(&rt, "console-paused-badge"), "the freeze says so");
    rt.update(|app, _| {
        app.console_ring
            .push(log_line(None, LogLevel::Warn, "second line"));
    });
    rt.frame(1.0 / 60.0);
    assert!(
        !built(&rt, "console-log-line-1"),
        "a new record does not reach the frozen rows"
    );

    // The frozen snapshot and its scroll position survive a tab away and back:
    // pause freezes enough lines to scroll, scroll away from the bottom, switch
    // tabs while more records arrive, and assert both the frozen rows and the
    // scroll offset hold when Logs returns.
    rt.update(|app, _| {
        app.console_ring = (0..30)
            .map(|i| log_line(None, LogLevel::Info, &format!("frozen line {i}")))
            .collect();
    });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let list = rect(&rt, "console-log-list");
    let (lx, ly) = (list[0] + list[2] * 0.5, list[1] + list[3] * 0.5);
    // Scroll up from the bottom so the list is no longer stuck at the tail.
    rt.wheel(lx, ly, 300.0);
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
    }
    let before_y = rect(&rt, "console-log-line-0")[1];
    let at_rest_top = {
        let mut probe = runtime_at((1100.0, 720.0));
        console_scene(&mut probe, ConsoleTab::Logs);
        probe.update(|app, _| {
            app.console_ring = (0..30)
                .map(|i| log_line(None, LogLevel::Info, &format!("frozen line {i}")))
                .collect();
        });
        probe.frame(1.0 / 60.0);
        probe.frame(1.0 / 60.0);
        rect(&probe, "console-log-line-0")[1]
    };
    assert!(
        before_y > at_rest_top + 5.0,
        "wheel scrolled away from the bottom: {before_y} vs {at_rest_top}"
    );

    rt.update(|app, _| app.set_console_tab("connections"));
    rt.frame(1.0 / 60.0);
    assert!(built(&rt, "console-connections"), "the other tab shows");
    assert!(
        rt.state.console_paused(),
        "the pause survives the tab change"
    );
    rt.update(|app, _| {
        app.console_ring
            .push(log_line(None, LogLevel::Error, "arrived while away"));
    });
    rt.frame(1.0 / 60.0);
    rt.update(|app, _| app.set_console_tab("logs"));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.console_paused(),
        "back on Logs the freeze still holds"
    );
    assert_eq!(
        rect(&rt, "console-log-line-0")[1],
        before_y,
        "the scroll position survived the tab round-trip"
    );
    let painted: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.key.as_deref() == Some("message"))
        .filter_map(|e| e.text)
        .collect();
    assert!(
        painted.iter().any(|m| m == "first line")
            && !painted.iter().any(|m| m == "arrived while away"),
        "the frozen rows held and new arrivals stayed out: {painted:?}"
    );

    // Resume reads the ring again (including any record pushed after the freeze).
    rt.update(|app, _| {
        app.console_ring
            .push(log_line(None, LogLevel::Warn, "second line"));
    });
    rt.frame(1.0 / 60.0);

    let (x, y) = rt.find("console-pause").expect("Resume");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(!built(&rt, "console-paused-badge"));
    assert!(
        built(&rt, "console-log-line-1"),
        "Resume reads the ring again"
    );

    let (x, y) = rt.find("console-clear").expect("Clear");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(built(&rt, "console-empty-logs"));
    assert!(
        rt.state.console_ring.is_empty(),
        "Clear empties the log ring"
    );
}

/// New: the console's figures are tabular and never animate.
#[test]
fn traffic_digits_are_tabular_and_never_animate() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Traffic);
    // Every figure wears the mono face. The tabular feature is a source fact
    // the resolved style does not carry, so it is read where it is written.
    let mono_family = element(&rt, "console-traffic-rx")
        .text_style
        .and_then(|style| style.family);
    for key in [
        "console-traffic-rx",
        "console-traffic-tx",
        "console-traffic-rows",
        "console-traffic-exit-bytes",
        "throughput",
    ] {
        let style = element(&rt, key)
            .text_style
            .unwrap_or_else(|| panic!("{key} names its face"));
        assert_eq!(
            style.family, mono_family,
            "{key} is the mono face the figures share"
        );
    }
    let source = [include_str!("console.rs"), include_str!("engine_bar.rs")].join("\n");
    let figures: Vec<&str> = source
        .lines()
        .filter(|line| line.contains("'tnum' 1"))
        .map(str::trim)
        .collect();
    assert!(
        !figures.is_empty(),
        "the figures' face is written with tabular figures"
    );
    // A figure changes with the data and lands at once.
    let before = rect(&rt, "console-traffic-rx");
    rt.update(|app, tx| {
        app.traffic
            .insert("1".to_owned(), (900 * 1024 * 1024, 12 * 1024 * 1024));
        tx.instant();
    });
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
        let now = rect(&rt, "console-traffic-rx");
        assert_eq!(
            now[0], before[0],
            "a figure's position never moves as it changes"
        );
        assert!(
            !rt.elements().iter().any(|e| e.moving),
            "nothing in the console animates"
        );
    }
    assert_eq!(
        text_of(&rt, "console-traffic-rx"),
        "Session RX: 990.0 MB",
        "and the figure is the new one"
    );
}

/// New: the console's slide is gated; the allowlist names the dock and
/// nothing else.
#[test]
fn the_console_slide_is_gated() {
    let cells: Vec<(String, rune::motion_gate::Job)> = vec![(
        "console/slide".into(),
        Box::new(|| {
            let mut r = rune::motion_gate::Run::new(runtime_at((1100.0, 720.0)), 120.0);
            r.rt.update(|app, _| scene_running(app));
            r.rt.update(|app, _| app.engine = Engine::Ready);
            r.idle(0.5);
            r.step();
            r.act("Ctrl+` opens the console", |rt| rt.key(ctrl_backtick()));
            r.play(1.0);
            r.quiet();
            r.play(0.5);
            r.rec
        }) as rune::motion_gate::Job,
    )];
    // Only the split under the table, and the table in it, may move: the
    // dock's content is laid out once at its own height and pinned, so its
    // lines never rewrap mid-flight. The engine bar is allowed nothing.
    let allow: &[AllowRow] = &[
        AllowRow::new(
            "",
            "console",
            "console/slide",
            "the dock's own panes slide on GLIDE; its content rides them",
        ),
        AllowRow::new(
            "",
            "table",
            "console/slide",
            "the table gives up the dock's height on the same spring",
        ),
        AllowRow::new(
            "",
            "split",
            "console/slide",
            "the split's slots are the two things that change size",
        ),
    ];
    rune::motion_gate::gate_rows(cells, allow);
}

/// New: the dock's content keeps its height while the pane grows.
#[test]
fn the_console_content_keeps_its_height_mid_flight() {
    let mut rt = runtime_at((1100.0, 720.0));
    engine_scene(&mut rt);
    rt.key(ctrl_backtick());
    // Mid-flight: the first frames of the glide, while the pane is short.
    let mut heights = Vec::new();
    let mut pane_heights = Vec::new();
    for _ in 0..8 {
        rt.frame(1.0 / 60.0);
        heights.push(rect(&rt, "console-content")[3]);
        pane_heights.push(rect(&rt, "console")[3]);
    }
    assert!(
        pane_heights.iter().any(|h| *h < 240.0),
        "the pane is still growing: {pane_heights:?}"
    );
    for (frame, h) in heights.iter().enumerate() {
        assert_eq!(*h, 240.0, "frame {frame}: the content reflowed mid-flight");
    }
    // At rest the content's bottom edge is the pane's.
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let (pane, content) = (rect(&rt, "console"), rect(&rt, "console-content"));
    assert_eq!(content[3], 240.0, "the content stands at the dock's height");
    assert!(
        (content[1] + content[3] - (pane[1] + pane[3])).abs() <= 0.5,
        "and its bottom edge is the pane's: {content:?} in {pane:?}"
    );
    assert_eq!(content[1], pane[1], "from the pane's top edge down");
    // The pane clips it: the content's visible part is never taller than the
    // pane, on any frame of the glide.
    let mut rt = runtime_at((1100.0, 720.0));
    engine_scene(&mut rt);
    rt.key(ctrl_backtick());
    for frame in 0..8 {
        rt.frame(1.0 / 60.0);
        let visible = element(&rt, "console-content").visible;
        let pane = rect(&rt, "console");
        assert!(
            visible[3] <= pane[3] + 0.5,
            "frame {frame}: the content shows {visible:?} in a {pane:?} pane"
        );
    }
}

/// New: the table keeps five rows whatever the dock's height.
#[test]
fn the_console_never_leaves_fewer_than_five_rows() {
    let style = rune_kit::TableStyle::from_kit(base_kit(true));
    let floor = style.header_height + 5.0 * style.row_height;
    for size in [(1100.0, 640.0), (1100.0, 720.0), (1400.0, 900.0)] {
        for height in [160.0, 240.0, 480.0] {
            let mut rt = runtime_at(size);
            engine_scene(&mut rt);
            rt.update(|app, _| {
                app.console_open = true;
                app.console_height = height;
            });
            for _ in 0..60 {
                rt.frame(1.0 / 60.0);
            }
            let table = rect(&rt, "table");
            assert!(
                table[3] >= floor,
                "at {size:?} with the dock at {height}: the grid is {:.1}pt, under {floor:.1}",
                table[3]
            );
            let dock = rect(&rt, "console");
            assert!(
                (shell::CONSOLE_MIN..=shell::CONSOLE_MAX).contains(&dock[3]),
                "the dock is {:.1}pt at {size:?}",
                dock[3]
            );
        }
    }
}

// --- Connections' copy key -----------------------------------------------

/// Old `src/app/console.rs`: the marker keys the connection, not the row.
#[test]
fn copy_key_follows_the_connection_not_its_row_position() {
    assert_eq!(
        console::conn_copy_key("mihomo", "flow-0"),
        console::conn_copy_key("mihomo", "flow-0"),
        "the same connection keeps its marker across renders"
    );
    assert_ne!(
        console::conn_copy_key("mihomo", "flow-0"),
        console::conn_copy_key("mihomo", "flow-1"),
        "a neighbouring row never inherits the marker"
    );
    assert_ne!(
        console::conn_copy_key("mihomo", "flow-0"),
        console::conn_copy_key("extra-x", "flow-0"),
        "connection ids are namespaced by core"
    );
}

/// Old `src/app/console.rs` (`conn_copy_key`): a sort flip moves rows and the
/// marker stays with its connection.
#[test]
fn conn_copy_key() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Connections);
    rt.update(|app, _| {
        app.console_conns = vec![
            conn("mihomo", "flow-0", Some("1"), 100, 1),
            conn("mihomo", "flow-1", Some("3"), 900, 9),
        ];
    });
    rt.frame(1.0 / 60.0);
    // A press on the meta text changes no clipboard and sets no marker: the
    // cell is plain text, and only the destination button copies.
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    let meta = element(&rt, "console-conn-meta");
    let (x, y) = (
        meta.rect[0] + meta.rect[2] / 2.0,
        meta.rect[1] + meta.rect[3] / 2.0,
    );
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(
        board.text().is_none(),
        "a press on the meta copies nothing: {:?}",
        board.text().map(|text| text.to_string())
    );
    assert_eq!(
        rt.state.console_copied, None,
        "and no marker is set on any row"
    );
    assert!(
        !built(&rt, "console-conn-copied-dest"),
        "no Copied marker is painted"
    );
    // Copy the heavier flow's destination, which paints first.
    let (x, y) = rt.find("console-conn-dest").expect("a destination");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.console_copied,
        Some(console::conn_copy_key("mihomo", "flow-1")),
        "the press copies the heavier flow's key"
    );
    // The traffic flips: the rows swap places and the marker stays with its
    // connection, wherever it now sits.
    rt.update(|app, _| {
        app.console_conns = vec![
            conn("mihomo", "flow-0", Some("1"), 9000, 90),
            conn("mihomo", "flow-1", Some("3"), 1, 1),
        ];
    });
    rt.frame(1.0 / 60.0);
    assert!(
        built(&rt, "console-conn-copied-dest"),
        "the marker is still painted"
    );
    assert_eq!(
        rt.state.console_copied,
        Some(console::conn_copy_key("mihomo", "flow-1")),
        "and still names the same connection"
    );
    // It sits on the row keyed by that connection, not on the first row.
    let marked = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("console-conn-copied-dest"))
        .expect("the marker");
    assert_eq!(marked.text.as_deref(), Some("Copied"));
    assert!(
        marked.path.contains(&format!(
            "console-conn-{}",
            console::conn_copy_key("mihomo", "flow-1")
        )),
        "the marker is on its connection's row: {}",
        marked.path
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| e.key.as_deref() == Some("console-conn-copied-dest"))
            .count(),
        1,
        "one marker, on one row"
    );
}

// --- Reduced motion -------------------------------------------------------

/// Reduced motion reaches the console: the dock's slide snaps to its end
/// state in one frame — no spring, no intermediate position — and the state
/// change stays perceivable: the dock is open, at its height, on screen.
#[test]
fn t09_reduce_motion_state_changes_stay_perceivable() {
    let mut rt = runtime_at((1100.0, 720.0));
    rt.set_system_reduced_motion(true);
    engine_scene(&mut rt);
    rt.key(ctrl_backtick());
    // The first frame after the chord: the glide's whole flight lands at once.
    rt.frame(1.0 / 60.0);
    let pane = rect(&rt, "console");
    assert_eq!(
        pane[3], 240.0,
        "the dock is fully open on the first frame: {pane:?}"
    );
    let content = rect(&rt, "console-content");
    assert_eq!(content[3], 240.0, "the content stands at the dock's height");
    // No intermediate position on any frame: the slide is one jump, not a
    // spring. (A short presence fade may still run; the layout never drifts.)
    for frame in 1..8 {
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rect(&rt, "console")[3],
            240.0,
            "frame {frame}: the dock is fully open, never mid-flight"
        );
        assert_eq!(
            rect(&rt, "console-content")[3],
            240.0,
            "frame {frame}: the content keeps the dock's height"
        );
    }
}

// --- Connections' endpoint copy -------------------------------------------

/// The endpoint cell carries the `Copy endpoint` help, so its press copies
/// that row's endpoint URL — only it, and nothing else on the row copies.
#[test]
fn t74_click_endpoint_copies_endpoint_only() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Connections);
    rt.update(|app, _| {
        app.console_conns = vec![
            conn("mihomo", "flow-0", Some("1"), 100, 1),
            conn("mihomo", "flow-1", Some("3"), 900, 9),
        ];
    });
    rt.frame(1.0 / 60.0);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    // Press the endpoint cell of the heavier flow, which paints first.
    let (x, y) = rt.find("console-conn-endpoint").expect("an endpoint");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        board.text().as_deref().map(String::as_str),
        Some("127.0.0.1:10803"),
        "the clipboard holds that connection's endpoint"
    );
    assert_eq!(
        rt.state.console_copied,
        Some(console::conn_copy_key("mihomo", "flow-1")),
        "the copied marker names the connection"
    );
    let marked = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("console-conn-copied-dest"))
        .expect("the marker");
    assert!(
        marked.path.contains(&format!(
            "console-conn-{}",
            console::conn_copy_key("mihomo", "flow-1")
        )),
        "the marker sits on its connection's row: {}",
        marked.path
    );
    // The destination was never copied: only the endpoint the cell shows.
    assert!(
        !board
            .text()
            .is_some_and(|text| text.contains("flow-1.example.com")),
        "the destination did not ride along: {:?}",
        board.text().map(|text| text.to_string())
    );
    // A press on the bytes cell copies nothing: plain text stays plain.
    let bytes = element(&rt, "console-conn-bytes");
    let (x, y) = (
        bytes.rect[0] + bytes.rect[2] / 2.0,
        bytes.rect[1] + bytes.rect[3] / 2.0,
    );
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        board.text().as_deref().map(String::as_str),
        Some("127.0.0.1:10803"),
        "a press on the bytes cell copies nothing new"
    );
    assert_eq!(
        rt.state.console_copied,
        Some(console::conn_copy_key("mihomo", "flow-1")),
        "and sets no marker of its own"
    );
}

// --- The table's three columns -------------------------------------------

/// New: Health, Upstream and Traffic read the engine instead of a dash.
#[test]
fn the_table_shows_health_upstream_and_traffic_from_the_engine() {
    let mut h = Harness::new(library());
    h.load();
    let alpha = h.row("Alpha");
    h.rt.update(|app, _| {
        app.engine = Engine::Ready;
        app.running.insert(alpha.id.clone());
        app.health.insert(
            alpha.id.clone(),
            RowHealth {
                state: RowState::Live,
                latency_ms: Some(84),
                cause: None,
                cause_kind: None,
            },
        );
        app.traffic
            .insert(alpha.id.clone(), (340 * 1024 * 1024, 12 * 1024 * 1024));
        app.layout.set_hidden(ColumnId::Upstream, false);
        app.layout.set_hidden(ColumnId::Traffic, false);
        app.sync();
    });
    h.frame();

    let cell_text = |rt: &Runtime<App>, column: &str, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| {
                e.role == "text"
                    && e.key.as_deref() == Some(key)
                    && e.path.contains(&format!("/row-{}/{}", alpha.id, column))
            })
            .and_then(|e| e.text)
            .unwrap_or_else(|| panic!("{column}'s {key}"))
    };
    assert_eq!(
        cell_text(&h.rt, "health", "health-text"),
        "84 ms",
        "Health is the probe's verdict"
    );
    assert_eq!(
        cell_text(&h.rt, "upstream", "upstream-text"),
        "203.0.113.7:8388",
        "Upstream is server:port from the row's params"
    );
    assert_eq!(
        cell_text(&h.rt, "traffic", "traffic-text"),
        "TX 12.0 MB \u{b7} RX 340.0 MB",
        "Traffic is the stored totals"
    );
    for column in ["health", "upstream", "traffic"] {
        let texts: Vec<String> =
            h.rt.elements()
                .into_iter()
                .filter(|e| {
                    e.role == "text" && e.path.contains(&format!("/row-{}/{column}/", alpha.id))
                })
                .filter_map(|e| e.text)
                .collect();
        assert!(
            !texts.iter().any(|t| t == "\u{2014}"),
            "{column} still shows a dash: {texts:?}"
        );
    }

    // A stopped row's Traffic shows the labelled zeros, never a dash.
    h.rt.update(|app, _| {
        app.running.remove(&alpha.id);
    });
    h.frame();
    assert_eq!(
        cell_text(&h.rt, "traffic", "traffic-text"),
        "TX 0 B \u{b7} RX 0 B",
        "Traffic reads as data on a stopped row too"
    );
}

/// New: a chain's Upstream is its exit hop's, and the cell is not parsed per
/// frame.
#[test]
fn a_chains_upstream_is_its_exit_hops() {
    let rows = vec![
        ProxyConfig {
            id: "1".to_owned(),
            name: "Alpha".to_owned(),
            protocol: "shadowsocks".to_owned(),
            params: Secret::new(SS_PARAMS),
            group: "work".to_owned(),
            enabled: true,
            bind_ip: "127.0.0.1".to_owned(),
            port: 10801,
            subscription_id: None,
            identity_key: None,
            preset_id: None,
        },
        ProxyConfig {
            id: "2".to_owned(),
            name: "Chain".to_owned(),
            protocol: "chain".to_owned(),
            params: Secret::new(r#"{"nodes":["1"]}"#),
            group: "work".to_owned(),
            enabled: true,
            bind_ip: "127.0.0.1".to_owned(),
            port: 10802,
            subscription_id: None,
            identity_key: None,
            preset_id: None,
        },
    ];
    let upstreams = columns::upstreams(&rows);
    assert_eq!(
        upstreams.get("1").map(String::as_str),
        Some("203.0.113.7:8388")
    );
    assert_eq!(
        upstreams.get("2").map(String::as_str),
        Some("203.0.113.7:8388"),
        "the chain shows its exit hop's upstream"
    );
}

/// New: the poll's cadence follows the console's tab, and a poll's reply
/// lands what the console and the table show.
#[test]
fn a_poll_lands_lines_connections_traffic_and_the_engine_state() {
    // The fake engine's handle writes the lines a poll drains.
    let store = library();
    let (engine, handle) = EngineController::fake();
    let mut worker = Worker::new(engine);
    worker.library = Some(Ok(store));
    let (job_tx, jobs) = mpsc::channel();
    let mut rt = Runtime::new(
        App::new(job_tx),
        view,
        (1100.0, 720.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(on_key);
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.update(|app, _| app.load());
    let loaded = jobs.try_recv().expect("the load");
    rt.update_if(|app, tx| apply(app, tx, worker.exec(loaded)));
    let alpha = rt.state.rows[0].clone();
    worker
        .engine
        .start_one_confirmed(&alpha)
        .expect("the fake starts");
    handle.emit_log("info engine started");
    rt.update(|app, _| {
        app.console_open = true;
        app.console_tab = ConsoleTab::Connections;
    });
    rt.frame(1.0 / 60.0);

    let msg = worker.exec(Job::Poll);
    rt.update_if(|app, tx| apply(app, tx, msg));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.console_ring.len(),
        1,
        "the poll's lines land in the ring"
    );
    assert_eq!(
        rt.state.console_ring[0].message, "info engine started",
        "the engine's own line, verbatim and redacted"
    );
    assert!(
        !matches!(rt.state.engine, Engine::Loading),
        "the first poll settles the engine's state"
    );
    assert_eq!(
        rt.state.traffic.get(&alpha.id).copied(),
        Some((0, 0)),
        "nothing has moved, so the store holds zeros"
    );
    // The worker's read is the store's own.
    worker
        .library
        .as_mut()
        .and_then(|library| library.as_mut().ok())
        .expect("the library is open")
        .add_traffic(&alpha.id, 1024, 512)
        .expect("the totals add");
    let msg = worker.exec(Job::Poll);
    rt.update_if(|app, tx| apply(app, tx, msg));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.traffic.get(&alpha.id).copied(),
        Some((1024, 512)),
        "the next poll carries them"
    );

    // The cadence: a second on Connections, five on Logs, and a tab change
    // that asks for a faster cadence pulls the next visit in.
    assert_eq!(TRAFFIC_FAST_TICK_SECS, 1);
    assert_eq!(ENGINE_POLL_TICK_SECS, 5);
    let mut rt = runtime_at((1100.0, 720.0));
    engine_scene(&mut rt);
    rt.update(|app, _| {
        app.polling = true;
        app.console_open = true;
        app.console_tab = ConsoleTab::Logs;
    });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let on_logs = rt.state.poll_due.unwrap_or_default();
    rt.update(|app, _| app.console_tab = ConsoleTab::Connections);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let on_conns = rt.state.poll_due.unwrap_or_default();
    assert!(
        on_logs - on_conns > 3.0,
        "Connections pulls the next visit in: {on_logs} then {on_conns}"
    );
}

/// Old `tests/dialogs.rs`: the level filter reads past the ring cap. More
/// than `RING` lines are pushed through `Msg::Polled`, the cap keeps the
/// newest, and the filter shows only its level from whatever survived.
#[test]
fn t81_filters_unaffected_by_cap() {
    let mut rt = runtime_at((1100.0, 720.0));
    console_scene(&mut rt, ConsoleTab::Logs);
    // 300 mixed lines pushed through the real poll reply path: 150 info, 150
    // warn. `Msg::Polled` drains `console_ring` to the newest `RING` (200).
    let lines: Vec<console::Line> = (0..300)
        .map(|index| {
            if index % 2 == 0 {
                log_line(None, LogLevel::Info, &format!("info line {index}"))
            } else {
                log_line(None, LogLevel::Warn, &format!("warn line {index}"))
            }
        })
        .collect();
    rt.update_if(|app, tx| {
        apply(
            app,
            tx,
            Msg::Polled(Box::new(PollReply {
                binary: Ok(()),
                lines,
                conns: Vec::new(),
                traffic: HashMap::new(),
                crashed: HashSet::new(),
                processes: Vec::new(),
                database_bytes: None,
                now: manyproxy_core::now_unix(),
                started_at: manyproxy_core::now_unix(),
            })),
        )
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.console_ring.len(),
        console::RING,
        "the poll reply capped the ring at RING"
    );
    assert_eq!(
        rt.state.console_ring[0].message, "info line 100",
        "the oldest survivor is the 101st line pushed"
    );
    assert_eq!(
        rt.state.console_ring[199].message, "warn line 299",
        "and the newest is the last one pushed"
    );

    // The Warn filter shows only the warns among the survivors, oldest
    // first, and nothing else.
    rt.update(|app, _| app.console_level = Some(LogLevel::Warn));
    rt.frame(1.0 / 60.0);
    let shown = rt.state.console_log_lines();
    assert_eq!(shown.len(), 100, "half the survivors are warns");
    assert!(
        shown
            .iter()
            .all(|line| line.level == LogLevel::Warn && line.message.starts_with("warn line ")),
        "every shown line is a warn"
    );
    assert_eq!(
        shown.first().map(|line| line.message.as_str()),
        Some("warn line 101"),
        "the oldest warn among the survivors"
    );
    assert_eq!(
        shown.last().map(|line| line.message.as_str()),
        Some("warn line 299"),
        "the newest survived the cap"
    );

    // The tree agrees: the strip's filter says Warn and the list holds only
    // warn lines.
    assert_eq!(element(&rt, "console-level").label.as_deref(), Some("Warn"));
    let tags: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.key.as_deref() == Some("tag"))
        .filter_map(|e| e.text)
        .collect();
    assert!(
        !tags.is_empty() && tags.iter().all(|tag| tag == "[warn]"),
        "only warn tags paint: {:?}",
        &tags[..tags.len().min(4)]
    );
}

/// Old `tests/engine.rs`: a Test all pressed while one is running is refused
/// in words, and no second batch goes out to the worker.
#[test]
fn probe_dedupe_second_request_warns() {
    let mut h = Harness::new(library());
    h.load();
    let alpha = h.row("Alpha");
    // One serving row so `test_all` passes the empty-running gate and reaches
    // the `self.testing` dedupe check.
    h.rt.update(|app, _| {
        app.running.insert(alpha.id.clone());
        app.testing = true;
    });
    h.frame();

    // Drain any prior jobs before triggering Test all again.
    while h.jobs.try_recv().is_ok() {}

    h.rt.update(|app, _| app.test_all());
    h.frame();
    let notice = match &h.rt.state.notice {
        Some(Notice::Info(text)) => text.clone(),
        Some(Notice::Error(text)) => panic!("expected info notice, got error: {text}"),
        None => panic!("the second Test all says so: no notice"),
    };
    assert_eq!(
        notice, "A health test is already running",
        "the refusal, in the words the contract names"
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "no second probe batch was dispatched to the worker"
    );
    assert!(
        h.rt.state.batch.is_none(),
        "no fresh batch was opened for the refused press"
    );
}

struct RecordingProber {
    probed: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    result: Result<manyproxy_core::ProbeSuccess, String>,
}

impl manyproxy_core::HealthProber for RecordingProber {
    fn url_test(
        &self,
        config: &ProxyConfig,
        _bind: &str,
        _port: u16,
        _url: &str,
    ) -> Result<manyproxy_core::ProbeSuccess, String> {
        self.probed
            .lock()
            .expect("prober mutex")
            .push(config.id.clone());
        self.result.clone()
    }

    fn tcp_ping(
        &self,
        _config: &ProxyConfig,
        _bind: &str,
        _port: u16,
    ) -> Result<manyproxy_core::ProbeSuccess, String> {
        Err("tcp ping unused in reprobe".to_owned())
    }

    fn clone_box(&self) -> Box<dyn manyproxy_core::HealthProber + Send + Sync> {
        Box::new(Self {
            probed: self.probed.clone(),
            result: self.result.clone(),
        })
    }
}

fn reprobe_harness(
    base: u16,
    result: Result<manyproxy_core::ProbeSuccess, String>,
) -> (
    Harness,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    manyproxy_core::FakeHandle,
) {
    let store = startable_library_at(base);
    let (engine, handle) = EngineController::fake();
    let (job_tx, jobs) = mpsc::channel();
    let mut worker = Worker::new(engine);
    worker.library = Some(Ok(store));
    let probed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    worker.test_prober = Some(Box::new(RecordingProber {
        probed: probed.clone(),
        result,
    }));
    let mut rt = Runtime::new(
        App::new(job_tx),
        view,
        (1100.0, 720.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(on_key);
    rt.poll = Some(poll);
    rt.frame(0.0);
    let mut h = Harness { rt, jobs, worker };
    h.load();
    h.rt.update(|app, _| {
        app.polling = true;
        app.engine = Engine::Ready;
    });
    (h, probed, handle)
}

#[test]
fn tick_reprobe_running_records_and_persists() {
    let (mut h, probed, _handle) = reprobe_harness(
        12801,
        Ok(manyproxy_core::ProbeSuccess {
            latency_ms: 42,
            bytes_rx: 128,
            bytes_tx: 64,
        }),
    );
    let rows = h.rt.state.rows.clone();
    let a = rows[0].id.clone();
    let b = rows[1].id.clone();
    h.worker
        .engine
        .start_one_confirmed(&rows[0])
        .expect("row 0 starts");
    h.worker
        .engine
        .start_one_confirmed(&rows[1])
        .expect("row 1 starts");
    h.rt.update(|app, _| {
        app.running = [a.clone(), b.clone()].into_iter().collect();
    });
    // Arm the initial reprobe schedule at t = 1.0.
    h.rt.update(|app, tx| {
        app.poll_reprobe(1.0, tx);
    });
    assert!(
        h.jobs.try_recv().is_err(),
        "initial poll arms cadence without firing immediately"
    );

    // Advance past REPROBE_TICK_SECS.
    let due = 1.0 + manyproxy_core::REPROBE_TICK_SECS as f64 + 1.0;
    h.rt.update(|app, tx| {
        app.poll_reprobe(due, tx);
    });
    let job = h.jobs.try_recv().expect("reprobe job issued after cadence");
    let Job::Reprobe { ref ids } = job else {
        panic!("expected Job::Reprobe, got another job");
    };
    let id_set: HashSet<String> = ids.iter().cloned().collect();
    assert_eq!(id_set.len(), 2);
    assert!(id_set.contains(&a));
    assert!(id_set.contains(&b));

    // Execute the job on the worker and land the reply.
    let msg = h.worker.exec(job);
    h.rt.update_if(|app, tx| apply(app, tx, msg));
    h.frame();

    assert!(
        !h.rt.state.testing,
        "background reprobe never flips testing"
    );
    let called: HashSet<String> = probed
        .lock()
        .expect("prober mutex")
        .iter()
        .cloned()
        .collect();
    assert_eq!(called, [a.clone(), b.clone()].into_iter().collect());
    for id in [&a, &b] {
        assert_eq!(
            h.rt.state.health.get(id).and_then(|h| h.latency_ms),
            Some(42),
            "verdict landed in app.health for {id}"
        );
    }
    let store = h
        .worker
        .library
        .as_ref()
        .and_then(|l| l.as_ref().ok())
        .expect("store open");
    for id in [&a, &b] {
        let saved = store.load_health_snapshots().expect("snapshots");
        assert!(
            saved
                .iter()
                .any(|s| &s.config_id == id && s.latency_ms == Some(42)),
            "snapshot persisted to store for {id}"
        );
    }
}

#[test]
fn tick_reprobe_skips_rows_on_crashed_shards() {
    let (mut h, probed, _handle) = reprobe_harness(
        12851,
        Ok(manyproxy_core::ProbeSuccess {
            latency_ms: 35,
            bytes_rx: 0,
            bytes_tx: 0,
        }),
    );
    let rows = h.rt.state.rows.clone();
    let healthy = rows[0].id.clone();
    let crashed = rows[1].id.clone();
    h.worker
        .engine
        .start_one_confirmed(&rows[0])
        .expect("healthy row starts");
    h.worker
        .engine
        .start_one_confirmed(&rows[1])
        .expect("crashed-shard row starts");
    h.rt.update(|app, _| {
        app.running = [healthy.clone(), crashed.clone()].into_iter().collect();
        app.crashed = [crashed.clone()].into_iter().collect();
    });
    h.rt.update(|app, tx| {
        app.poll_reprobe(1.0, tx);
    });
    let due = 1.0 + manyproxy_core::REPROBE_TICK_SECS as f64 + 1.0;
    h.rt.update(|app, tx| {
        app.poll_reprobe(due, tx);
    });

    let job = h
        .jobs
        .try_recv()
        .expect("reprobe job issued for healthy row");
    let Job::Reprobe { ref ids } = job else {
        panic!("expected Job::Reprobe");
    };
    assert_eq!(ids, &vec![healthy.clone()], "crashed row omitted");

    let msg = h.worker.exec(job);
    h.rt.update_if(|app, tx| apply(app, tx, msg));
    let called = probed.lock().expect("prober mutex").clone();
    assert_eq!(called, vec![healthy]);
    assert!(!called.contains(&crashed));
}

#[test]
fn tick_reprobe_does_not_run_while_a_user_probe_is_in_flight() {
    let (mut h, _probed, _handle) = reprobe_harness(
        12901,
        Ok(manyproxy_core::ProbeSuccess {
            latency_ms: 20,
            bytes_rx: 0,
            bytes_tx: 0,
        }),
    );
    let id = h.rt.state.rows[0].id.clone();
    h.rt.update(|app, _| {
        app.running.insert(id);
        app.testing = true;
    });
    h.rt.update(|app, tx| {
        app.poll_reprobe(1.0, tx);
    });
    let due = 1.0 + manyproxy_core::REPROBE_TICK_SECS as f64 + 1.0;
    h.rt.update(|app, tx| {
        app.poll_reprobe(due, tx);
    });

    assert!(
        h.jobs.try_recv().is_err(),
        "no reprobe job issued while user test batch is in flight"
    );
    assert!(h.rt.state.testing, "user testing flag stays set");
}

#[test]
fn tick_reprobe_waits_for_the_cadence() {
    let (mut h, _probed, _handle) = reprobe_harness(
        12951,
        Ok(manyproxy_core::ProbeSuccess {
            latency_ms: 20,
            bytes_rx: 0,
            bytes_tx: 0,
        }),
    );
    let id = h.rt.state.rows[0].id.clone();
    h.rt.update(|app, _| {
        app.running.insert(id);
    });
    h.rt.update(|app, tx| {
        app.poll_reprobe(10.0, tx);
    });
    let before = 10.0 + manyproxy_core::REPROBE_TICK_SECS as f64 - 1.0;
    h.rt.update(|app, tx| {
        app.poll_reprobe(before, tx);
    });

    assert!(
        h.jobs.try_recv().is_err(),
        "no reprobe issued before REPROBE_TICK_SECS elapses"
    );
}
