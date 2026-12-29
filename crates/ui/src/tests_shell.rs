//! The shell: the engine bar that never moves, the panes that are the
//! user's, the mark's four shapes, and the one accent fill.

use manyproxy_core::{RowPhase, WindowGeometry};
use rune::motion_gate::AllowRow;
use rune::{row, Cx, Key, KeyEvent, Mods, Runtime};

use super::*;
use dialog_tests::built;

/// Ctrl+I (Cmd on macOS): the inspector's chord.
fn ctrl_i() -> KeyEvent {
    KeyEvent {
        key: Key::Command('i'),
        mods: primary_mods(),
    }
}

/// `` Ctrl+` ``: the console's chord.
pub(super) fn ctrl_backtick() -> KeyEvent {
    KeyEvent {
        key: Key::Command('`'),
        mods: primary_mods(),
    }
}

/// A runtime over `size`, on the dark appearance, with the window's own
/// `poll` and `on_key` hooks, after its first frame.
pub(super) fn runtime_at(size: (f32, f32)) -> Runtime<App> {
    let (job_tx, _jobs) = mpsc::channel();
    let mut rt = Runtime::new(
        App::new(job_tx),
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

pub(super) fn rect(rt: &Runtime<App>, key: &str) -> [f32; 4] {
    element(rt, key).rect
}

/// Steps `rt` one frame at a time for `frames`, returning the engine bar's
/// rect on every frame, so a caller asserts per frame and never at rest.
fn bar_per_frame(rt: &mut Runtime<App>, frames: usize) -> Vec<[f32; 4]> {
    (0..frames)
        .map(|_| {
            rt.frame(1.0 / 60.0);
            rect(rt, "engine-bar")
        })
        .collect()
}

fn assert_fixed(samples: &[[f32; 4]], size: (f32, f32), scenario: &str) {
    let expected = [0.0, size.1 - engine_bar::HEIGHT, size.0, engine_bar::HEIGHT];
    assert!(!samples.is_empty(), "{scenario} sampled no frames");
    for (frame, r) in samples.iter().enumerate() {
        assert_eq!(
            *r, expected,
            "{scenario}, frame {frame}: the engine bar moved"
        );
    }
}

/// The running scene's six rows, three serving, on `rt`'s state.
fn seed_running(rt: &mut Runtime<App>) {
    rt.update(|app, _| scene_running(app));
}

#[test]
fn the_engine_bar_rect_is_fixed_on_every_frame() {
    for size in [(1100.0, 600.0), (1100.0, 640.0)] {
        // A console slide: Ctrl+` opens the dock and the split's panes
        // travel for well past the kit's 0.32 s glide.
        let mut rt = runtime_at(size);
        seed_running(&mut rt);
        let before = rect(&rt, "engine-bar");
        rt.key(ctrl_backtick());
        let samples = bar_per_frame(&mut rt, 45);
        assert!(rt.state.console_open, "the console opened");
        assert_fixed(&samples, size, &format!("the console slide at {size:?}"));
        assert_eq!(samples[0], before, "and the bar was there before the slide");

        // The banner: it takes 36pt from the table and none from the bar.
        let mut rt = runtime_at(size);
        seed_running(&mut rt);
        rt.update(|app, tx| {
            app.banner = Some("ManyProxy cannot save your panes.".to_owned());
            tx.instant();
        });
        let samples = bar_per_frame(&mut rt, 6);
        assert_fixed(&samples, size, &format!("the banner at {size:?}"));
        let (table, banner) = (rect(&rt, "table"), rect(&rt, "banner"));
        assert_eq!(banner[3], shell::BANNER, "the banner stands at its height");
        assert_eq!(
            table[1] - banner[1],
            shell::BANNER + shell::SLOT,
            "the banner is above the slot, never over it"
        );

        // The column sheet: a modal over everything but the bar.
        let mut rt = runtime_at(size);
        seed_running(&mut rt);
        let (x, y) = rt.find("columns-action").expect("the band's Columns");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        let samples = bar_per_frame(&mut rt, 30);
        assert!(rt.state.sheet, "the sheet is open");
        assert_fixed(&samples, size, &format!("the column sheet at {size:?}"));
    }
}

/// The banner's one line holds the whole sentence the slot carries, at the
/// window's minimum and on the darkest read: a cut sentence drops its second
/// half, which is the one that says what is not being saved.
#[test]
fn the_banner_holds_the_store_refusal_whole_at_the_minimum_window() {
    let mut rt = runtime_at((WindowGeometry::MIN_WIDTH, WindowGeometry::MIN_HEIGHT));
    seed_running(&mut rt);
    let words = tf!(
        "notice.store.write-failed",
        error = "attempt to write a readonly database"
    );
    rt.update(|app, tx| {
        app.banner = Some(words.clone());
        tx.instant();
    });
    rt.frame(1.0 / 60.0);
    let line = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.path.contains("/banner/") && e.text.is_some())
        .expect("the banner's words");
    assert_eq!(line.text.as_deref(), Some(words.as_str()));
    assert!(
        !line.text_cut,
        "the refusal is cut at the minimum window: {:?}",
        line.rect
    );
}

#[test]
fn the_table_keeps_five_rows_with_the_console_open() {
    let mut rt = runtime_at((1100.0, 640.0));
    seed_running(&mut rt);
    rt.key(ctrl_backtick());
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let style = rune_kit::TableStyle::from_kit(base_kit(true));
    let floor = style.header_height + 5.0 * style.row_height;
    let (table, console) = (rect(&rt, "table"), rect(&rt, "console"));
    assert!(
        table[3] >= floor,
        "the grid is {:.1}pt tall, under the header plus five pitches ({floor:.1})",
        table[3]
    );
    assert!(
        (shell::CONSOLE_MIN..=shell::CONSOLE_MAX).contains(&console[3]),
        "the console is {:.1}pt, outside {}..={}",
        console[3],
        shell::CONSOLE_MIN,
        shell::CONSOLE_MAX
    );
}

#[test]
fn name_and_endpoint_stay_on_screen_at_the_worst_legal_width() {
    let mut rt = runtime_at((1100.0, 640.0));
    seed_running(&mut rt);
    rt.update(|app, _| {
        app.nav_pane.set_width(320.0);
        app.nav_pane.set_open(true);
        app.inspector.set_width(420.0);
        app.inspector.set_open(true);
    });
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let elements = rt.elements();
    let header = |id: &str| {
        elements
            .iter()
            .find(|e| e.role == "columnheader" && e.key.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("the {id} header"))
            .rect
    };
    // The table's scroll viewport: the grid's own rect is its visible part.
    let viewport = elements
        .iter()
        .find(|e| e.role == "grid")
        .expect("the grid")
        .rect;
    let (endpoint, name) = (header("endpoint"), header("name"));
    assert!(
        endpoint[0] + endpoint[2] <= viewport[0] + viewport[2] + 0.5,
        "the Endpoint header ends at {:.1}, past the table's right edge {:.1}",
        endpoint[0] + endpoint[2],
        viewport[0] + viewport[2]
    );
    assert!(name[0] >= viewport[0], "Name starts inside the table");
}

#[test]
fn the_window_minimum_is_cores() {
    assert_eq!(
        spec().min_size,
        Some((WindowGeometry::MIN_WIDTH, WindowGeometry::MIN_HEIGHT))
    );
}

#[test]
fn the_work_area_clamp() {
    // A display's work area is physical pixels at its scale; the minimum is
    // in points.
    assert_eq!(
        minimum_for(1200, 2.0),
        (1100.0, 600.0),
        "a 600pt work area clamps the height to it"
    );
    assert_eq!(
        minimum_for(1600, 2.0),
        (1100.0, 640.0),
        "an 800pt work area keeps the minimum"
    );
    assert_eq!(
        minimum_for(1000, 2.0),
        (1100.0, 500.0),
        "a 500pt work area clamps the height to it"
    );
    assert_eq!(
        minimum_for(600, 1.0),
        (1100.0, 600.0),
        "a 600pt work area at 1x clamps to 600"
    );
    assert_eq!(
        minimum_for(800, 1.0),
        (1100.0, 640.0),
        "an 800pt work area at 1x keeps 640"
    );
    assert_eq!(
        minimum_for(0, 2.0).1,
        1.0,
        "no work area still gives a window"
    );
}

#[test]
fn opening_the_console_keeps_the_saved_height() {
    let mut rt = runtime_at((1100.0, 720.0));
    seed_running(&mut rt);
    rt.key(ctrl_backtick());
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.console_open, "the console opened");
    assert_eq!(
        rt.state.console_height, 240.0,
        "the split's first change is its own clamp, not a drag: the saved height stands"
    );
    let console = rect(&rt, "console");
    assert_eq!(
        console[3], 240.0,
        "and the dock stands at that height: {}",
        console[3]
    );
}

#[test]
fn dragging_the_console_divider_still_saves_its_height() {
    let mut rt = runtime_at((1100.0, 720.0));
    seed_running(&mut rt);
    rt.key(ctrl_backtick());
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let handle = element(&rt, "console-split-handle").rect;
    let (x, y) = (handle[0] + handle[2] / 2.0, handle[1] + handle[3] / 2.0);
    rt.pointer_down(x, y);
    for k in 1..=4 {
        rt.pointer_move(x, y - 12.0 * k as f32);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x, y - 48.0);
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    assert!(
        rt.state.console_height > 240.0,
        "a drag after the open is the user's: {}",
        rt.state.console_height
    );
}

#[test]
fn ctrl_i_toggles_the_inspector_and_never_the_console() {
    let mut rt = runtime_at((1100.0, 720.0));
    seed_running(&mut rt);
    assert!(
        !rt.state.inspector.is_open(),
        "the inspector starts collapsed"
    );
    assert!(!rt.state.console_open, "and the console closed");
    rt.key(ctrl_i());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.inspector.is_open(), "Ctrl+I opens the inspector");
    assert!(!rt.state.console_open, "and leaves the console alone");
    rt.key(ctrl_i());
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.inspector.is_open(), "and closes it again");
}

#[test]
fn ctrl_backtick_toggles_the_console_and_never_the_inspector() {
    let mut rt = runtime_at((1100.0, 720.0));
    seed_running(&mut rt);
    rt.key(ctrl_backtick());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.console_open, "Ctrl+` opens the console");
    assert!(
        !rt.state.inspector.is_open(),
        "and leaves the inspector alone"
    );
    rt.key(ctrl_backtick());
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.console_open, "and closes it again");
}

/// What the tree shows of one mark besides its hue: its rect and turn,
/// whether it is filled, the fill's strength, the ring it wears (the
/// stopped mark is a hollow ring), and which shape children it has (the
/// Spinner's dots for Starting).
#[derive(Debug, PartialEq)]
struct MarkShape {
    lamp: [f32; 4],
    role: String,
    label: Option<String>,
    rotation: f32,
    filled: bool,
    fill_alpha: f32,
    ring: Option<rune::Color>,
    children: Vec<String>,
}

/// The view the six-pair test mounts: the four marks side by side, each
/// keyed by its state, so the tree reports all four alike.
fn lamps(_: &(), _: &mut Cx<()>) -> El {
    let kit = base_kit(true);
    row()
        .key("lamps")
        .gap(20.0)
        .padding(20.0)
        .child(mark::lamp(RowPhase::Stopped, kit))
        .child(mark::lamp(RowPhase::Starting, kit))
        .child(mark::lamp(RowPhase::Running, kit))
        .child(mark::lamp(RowPhase::Failed, kit))
}

fn mark_shape(rt: &Runtime<()>, key: &str) -> MarkShape {
    let lamp = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("{key} is built"));
    let children = rt
        .elements()
        .iter()
        .filter(|e| e.path.starts_with(&lamp.path) && e.path != lamp.path && e.key.is_some())
        .filter_map(|e| e.key.clone())
        .collect();
    MarkShape {
        lamp: lamp.rect,
        role: lamp.role.to_owned(),
        label: lamp.label.clone(),
        rotation: rt.presented_pose(key).map_or(0.0, |pose| pose.rotation()),
        filled: lamp.fill.a > 0.0,
        fill_alpha: lamp.fill.a,
        ring: lamp.border_color,
        children,
    }
}

#[test]
fn the_mark_differs_in_shape_for_every_pair_of_states() {
    let mut rt = Runtime::new(
        (),
        lamps,
        (400.0, 80.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.frame(0.0);
    let states = [
        ("Stopped", "lamp-stopped"),
        ("Starting", "lamp-starting"),
        ("Serving", "lamp-serving"),
        ("Failed", "lamp-failed"),
    ];
    let shapes: Vec<(&str, MarkShape)> = states
        .iter()
        .map(|(name, key)| (*name, mark_shape(&rt, key)))
        .collect();
    let shape = |name: &str| {
        shapes
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| s)
            .unwrap_or_else(|| panic!("{name} has a shape"))
    };
    let (stopped, starting, serving, failed) = (
        shape("Stopped"),
        shape("Starting"),
        shape("Serving"),
        shape("Failed"),
    );

    // Six pairs, and the fact that tells each apart. Under the dot
    // contract the owner set, five pairs are told apart by structure:
    // the hollow ring (Stopped), the Spinner's children (Starting), the
    // diamond's turn (gone - every plain dot stands upright). The one
    // exception is Serving/Failed: both are the full 8pt dot, and the
    // owner-specified design makes tone their paint channel and the
    // announced phase word their reader channel. The tree-visible facts
    // below pin every structural pair; tone alone is allowed for that
    // one pair and named here, not hidden.
    let mut pairs = 0;
    for (i, (a_name, a)) in shapes.iter().enumerate() {
        for (b_name, b) in shapes.iter().skip(i + 1) {
            pairs += 1;
            let structural = a.filled != b.filled
                || a.role != b.role
                || a.children != b.children
                || a.rotation != b.rotation
                || a.fill_alpha != b.fill_alpha
                || a.ring != b.ring;
            let tone_only = (a_name == &"Serving" && b_name == &"Failed")
                || (a_name == &"Failed" && b_name == &"Serving");
            assert!(
                structural || tone_only,
                "{a_name} and {b_name} differ by nothing at all"
            );
        }
    }
    assert_eq!(pairs, 6, "four states, six pairs");

    // Each pair is told apart by the fact the amended contract names. The
    // Serving and Failed dots are 8pt circles, upright, filled, childless
    // and ringless. The Stopped mark is the same 8pt circle worn as a
    // hollow ring in the stopped stroke tone: the dimmed green dot it
    // replaced read as nothing on the dark ground.
    for (name, dot) in [("Serving", serving), ("Failed", failed)] {
        assert_eq!(dot.lamp[2], mark::DOT, "{name} is the contract's 8pt dot");
        assert_eq!(dot.lamp[3], mark::DOT, "{name} is a circle");
        assert_eq!(dot.rotation, 0.0, "{name} stands upright");
        assert!(dot.filled, "{name} is a filled dot");
        assert!(
            (dot.fill_alpha - 1.0).abs() < 1e-3,
            "{name} wears its fill strength: {dot:?}"
        );
        assert_eq!(dot.ring, None, "{name} wears no ring: {dot:?}");
        assert!(dot.children.is_empty(), "{name} is one shape: {dot:?}");
    }
    assert_eq!(
        stopped.lamp[2],
        mark::DOT,
        "Stopped is the contract's 8pt dot"
    );
    assert_eq!(stopped.lamp[3], mark::DOT, "Stopped is a circle");
    assert_eq!(stopped.rotation, 0.0, "Stopped stands upright");
    assert!(!stopped.filled, "Stopped is hollow: {stopped:?}");
    assert_eq!(
        stopped.ring,
        Some(palette::tones(true).stopped_stroke),
        "Stopped is a ring in the stopped stroke tone: {stopped:?}"
    );
    assert!(
        stopped.children.is_empty(),
        "Stopped is one shape: {stopped:?}"
    );
    // Starting is the kit's Spinner: a progressbar whose dots paint through
    // the runtime's dot cycle, so it has no child shapes and no fill.
    assert_eq!(starting.role, "progressbar", "Starting is the Spinner");
    assert_eq!(
        starting.label.as_deref(),
        Some("Loading"),
        "Starting carries the Spinner's own label: {starting:?}"
    );
    assert_eq!(
        starting.lamp[2],
        mark::DOT,
        "Starting is the activity spinner's size: {starting:?}"
    );
    assert!(
        !starting.filled && starting.ring.is_none(),
        "Starting is the Spinner's dots, not a dot or ring: {starting:?}"
    );
}

/// New: the band's primary Start/Stop button keeps one width across both
/// labels, so toggling a config never shifts Import, Add, Columns and
/// Palette sideways.
#[test]
fn the_primary_button_keeps_its_width_between_start_and_stop() {
    let mut rt = runtime_at((1100.0, 720.0));
    seed_running(&mut rt);
    let id = rt.state.rows[0].id.clone();
    rt.update(|app, _| {
        app.running.remove(&id);
        app.table.select(format!("row-{id}"));
    });
    rt.frame(1.0 / 60.0);
    let start_btn = element(&rt, "start-stop").rect;
    let import_before = element(&rt, "import-action").rect[0];
    assert_eq!(element(&rt, "start-stop").label.as_deref(), Some("Start"));

    rt.update(|app, _| {
        app.running.insert(id.clone());
    });
    rt.frame(1.0 / 60.0);
    let stop_btn = element(&rt, "start-stop").rect;
    let import_after = element(&rt, "import-action").rect[0];
    assert_eq!(element(&rt, "start-stop").label.as_deref(), Some("Stop"));
    assert!(
        (start_btn[2] - stop_btn[2]).abs() < 0.01,
        "the button holds one width: Start {} vs Stop {}",
        start_btn[2],
        stop_btn[2]
    );
    assert!(
        (import_before - import_after).abs() < 0.5,
        "its neighbours do not shift: Import {import_before} vs {import_after}"
    );
}

/// The `filter-count` appears only while a filter or a search narrows the
/// view: an unfiltered `6 of 6` carried no information, so the filter row
/// stays quiet at rest and shows `N of M` beside the search once a filter is
/// on.
#[test]
fn the_band_shows_the_library_total() {
    let mut rt = runtime_at((1100.0, 720.0));
    seed_running(&mut rt);
    rt.frame(1.0 / 60.0);
    assert!(
        !built(&rt, "filter-count"),
        "the filter row stays quiet while unfiltered"
    );
    assert!(
        !built(&rt, "shown-count"),
        "the duplicate band count is gone"
    );
    assert!(
        !rt.elements().iter().any(|e| !e.exiting
            && e.path.contains("/titlebar")
            && e.text.as_deref() == Some("ManyProxy")),
        "the title bar does not duplicate the OS window title"
    );
    assert!(
        built(&rt, "band-divider"),
        "the title bar groups config actions apart from workspace tools"
    );
    rt.update(|app, _| {
        app.query.set_search("a");
        app.search_edit.text = "a".to_owned();
        app.sync();
    });
    rt.frame(1.0 / 60.0);
    let count = element(&rt, "filter-count");
    assert!(
        count.path.contains("/controls"),
        "the count lives in the filter row: {}",
        count.path
    );
    rt.update(|app, _| {
        seed(app, vec![app.rows[0].clone()]);
    });
    rt.frame(1.0 / 60.0);
    let count = element(&rt, "filter-count").text;
    assert_eq!(count.as_deref(), Some("1 of 1"), "and tracks scope changes");
}

#[test]
fn exactly_one_element_is_filled_with_the_accent() {
    let mut rt = runtime_at((1100.0, 720.0));
    seed_running(&mut rt);
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    let accent = base_kit(true).c.bg_accent;
    let accent_filled = |rt: &Runtime<App>| -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.fill.a >= 0.999
                    && e.fill.r == accent.r
                    && e.fill.g == accent.g
                    && e.fill.b == accent.b
            })
            .map(|e| e.key.clone().unwrap_or_else(|| e.path.clone()))
            .collect()
    };
    let filled = accent_filled(&rt);
    assert_eq!(
        filled.len(),
        1,
        "exactly one element is filled with the accent: {filled:?}"
    );
    assert_eq!(
        filled[0], "start-stop",
        "and it is the one primary on screen"
    );

    // Two or more selected rows swap in the batch bar: the band hides its
    // single Start so nothing competes for the accent.
    rt.update(|app, _| {
        app.table.select(crate::row_key("1"));
        app.cursor_moved();
    });
    rt.frame(1.0 / 60.0);
    batch_tests::click_with(&mut rt, "row-2", toggle_click_mods());
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.table.selected_len(), 2);
    assert!(
        !built(&rt, "start-stop"),
        "single Start hides when the batch bar takes over"
    );
    assert!(
        accent_filled(&rt).is_empty(),
        "and no element holds the accent during multi-select"
    );

    // A dialog's commit is the primary on screen. The shell behind a modal is
    // inert, and its Start must not keep the accent under it.
    let mut rt = runtime_at((1100.0, 720.0));
    seed_running(&mut rt);
    rt.update(|app, tx| app.open_editor_for_new(crate::EditorKind::Config, tx));
    for _ in 0..8 {
        rt.frame(1.0 / 60.0);
    }
    let filled = accent_filled(&rt);
    assert_eq!(
        filled,
        ["config-commit"],
        "with a dialog open its commit is the one accent fill: {filled:?}"
    );
}

#[test]
fn nav_collapse_is_the_users_and_never_automatic() {
    let mut rt = runtime_at((1200.0, 720.0));
    seed_running(&mut rt);
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    assert!(
        !rt.state.nav_pane.is_open(),
        "the groups sidebar starts closed"
    );
    rt.update(|app, _| app.nav_pane.set_open(true));
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
    let mut widths = Vec::new();
    for width in [1200.0, 1199.0, 1100.0, 1400.0, 1200.0] {
        rt.set_viewport((width, 720.0), 2.0);
        for _ in 0..3 {
            rt.frame(1.0 / 60.0);
        }
        widths.push(rect(&rt, "sidebar-pane")[2]);
    }
    assert!(
        widths.iter().all(|w| *w == 220.0),
        "the sidebar's width changed with the window: {widths:?}"
    );
    assert!(rt.state.nav_pane.is_open(), "and it stayed open");
}

#[test]
fn a_collapsed_nav_peeks_with_every_entry_and_its_count() {
    let mut rt = runtime_at((1100.0, 720.0));
    seed_running(&mut rt);
    rt.update(|app, _| {
        app.groups = vec![Group {
            id: "g".to_owned(),
            name: "Work".to_owned(),
            url: None,
            auto_refresh: false,
            last_refresh_at: None,
            last_error: None,
            failures: Vec::new(),
            interval_secs: manyproxy_core::DEFAULT_AUTO_REFRESH_SECS,
            quota_used: None,
            quota_total: None,
            quota_expire: None,
        }];
        app.group_counts = vec![("g".to_owned(), "Work".to_owned(), 6)];
    });
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(
        !rt.state.nav_pane.is_open(),
        "the groups sidebar starts closed"
    );
    // A collapsed nav is width 0 in the layout, and its content is slid a
    // whole width out of the window: nothing of it shows.
    assert_eq!(
        rect(&rt, "sidebar-pane")[2],
        0.0,
        "a collapsed nav is width 0"
    );
    let list = element(&rt, "groups-sidebar");
    assert_eq!(list.visible[2], 0.0, "and nothing of its rows shows");
    let main = rect(&rt, "main");
    assert_eq!(main[0], 0.0, "the main column takes the whole width");
    assert!(!built(&rt, "nav-all"), "scopes are tabs now, not nav rows");

    // The pointer rests on the leading edge: the kit peeks after 50 ms, and
    // the nav slides in over the main column without moving the layout.
    let edge = element(&rt, "sidebar-peek-edge").rect;
    rt.pointer_move(edge[0] + edge[2] / 2.0, edge[1] + edge[3] / 2.0);
    let mut shown = false;
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
        if rt.state.nav_pane.is_peeking() {
            shown = true;
            break;
        }
    }
    assert!(shown, "the pointer resting on the edge peeks");
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
    let content = element(&rt, "pane-content");
    assert!(
        content.rect[0].abs() < 1.0 && content.rect[2] >= 200.0,
        "the peeking nav rests over the window's edge: {:?}",
        content.rect
    );
    assert_eq!(
        rect(&rt, "sidebar-pane")[2],
        0.0,
        "and the layout did not move"
    );
    assert_eq!(rect(&rt, "main"), main, "nor the main column");
    let texts = row_texts(&rt, "nav-group-g");
    assert!(
        texts.iter().any(|t| t == "Work"),
        "the peek names the group: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "6"),
        "the peek carries the count: {texts:?}"
    );
    for key in ["nav-group-g", "groups-new", "group-edit-g"] {
        let e = element(&rt, key);
        assert!(!e.inert, "{key} is reachable in the peek");
        assert!(
            e.visible[2] > 0.0 && e.visible[2] >= e.rect[2] - 1.0,
            "{key} shows whole in the peek: visible {:?} of {:?}",
            e.visible,
            e.rect
        );
    }
    assert!(
        !rt.state.nav_pane.is_open(),
        "a peek is not a dock: the nav is still closed"
    );
}

#[test]
fn pane_widths_and_open_states_persist() {
    let mut h = Harness::new(library());
    h.load();
    assert!(
        !h.rt.state.nav_pane.is_open(),
        "the groups sidebar starts closed"
    );
    h.rt.update(|app, _| app.nav_pane.set_open(true));
    for _ in 0..40 {
        h.frame();
    }
    // Opening the sidebar is itself a pane change: its save lands first.
    while let Ok(job) = h.jobs.try_recv() {
        let msg = h.worker.exec(job);
        h.rt.update_if(|app, tx| apply(app, tx, msg));
    }
    h.frame();
    // A drag on the nav's grip changes its width many times a second.
    let (x, y) = h.rt.find("sidebar-grip").expect("the nav's grip");
    h.rt.pointer_down(x, y);
    for k in 1..=8 {
        h.rt.pointer_move(x + 8.0 * k as f32, y);
        h.frame();
    }
    h.rt.pointer_up(x + 64.0, y);
    assert!(
        h.jobs.try_recv().is_err(),
        "a drag alone never reaches the store"
    );
    let width = h.rt.state.nav_pane.width();
    assert!(width > 220.0, "the drag widened the nav: {width}");

    // The panes hold still 300 ms; then one save lands, and no second one.
    let mut saves = Vec::new();
    for _ in 0..60 {
        h.frame();
        while let Ok(job) = h.jobs.try_recv() {
            saves.push(job);
        }
    }
    assert_eq!(
        saves.len(),
        1,
        "one save per settled width ({} sent)",
        saves.len()
    );
    assert!(
        matches!(saves[0], Job::SavePanes { .. }),
        "and it is the panes' save"
    );
    let msg = h.worker.exec(saves.remove(0));
    h.rt.update_if(|app, tx| apply(app, tx, msg));
    let stored = h.stored_panes();
    assert_eq!(stored.nav_width, width, "the store holds the dragged width");
    assert!(stored.nav_open && !stored.inspector_open && !stored.console_open);

    // The inspector opens and the console with it: saved too, once each
    // change settles.
    h.rt.update(|app, _| app.inspector.set_open(true));
    h.rt.key(ctrl_backtick());
    let mut saves = Vec::new();
    for _ in 0..60 {
        h.frame();
        while let Ok(job) = h.jobs.try_recv() {
            saves.push(job);
        }
    }
    assert_eq!(
        saves.len(),
        1,
        "the open states are saved once ({} sent)",
        saves.len()
    );
    let msg = h.worker.exec(saves.remove(0));
    h.rt.update_if(|app, tx| apply(app, tx, msg));
    let stored = h.stored_panes();
    assert!(
        stored.inspector_open && stored.console_open,
        "both open in the store"
    );

    // A fresh App over the same store finds every pane as it was left.
    let mut fresh = h.reopened();
    fresh.load();
    let app = &fresh.rt.state;
    assert_eq!(app.nav_pane.width(), width);
    assert!(app.nav_pane.is_open());
    assert!(app.inspector.is_open());
    assert!(app.console_open);
}

/// The motion gate: the console slide and the banner, each with an allow
/// row naming only its intended motion. The engine bar is allowed nothing.
#[test]
fn the_console_slide_and_the_banner_pass_the_motion_gate() {
    let cells: Vec<(String, rune::motion_gate::Job)> = vec![
        (
            "shell/console-slide".into(),
            Box::new(|| {
                let mut r = rune::motion_gate::Run::new(runtime_at((1100.0, 720.0)), 120.0);
                r.rt.update(|app, _| scene_running(app));
                r.idle(0.5);
                r.step();
                r.act("Ctrl+` opens the console", |rt| rt.key(ctrl_backtick()));
                r.play(1.0);
                r.quiet();
                r.play(0.5);
                r.rec
            }) as rune::motion_gate::Job,
        ),
        (
            "shell/banner".into(),
            Box::new(|| {
                let mut r = rune::motion_gate::Run::new(runtime_at((1100.0, 720.0)), 120.0);
                r.rt.update(|app, _| scene_running(app));
                r.idle(0.5);
                r.step();
                r.act("the banner stands", |rt| {
                    rt.update(|app, tx| {
                        app.banner = Some("ManyProxy cannot save your panes.".to_owned());
                        tx.instant();
                    })
                });
                r.play(0.6);
                r.quiet();
                r.play(0.4);
                r.rec
            }) as rune::motion_gate::Job,
        ),
    ];
    // The console slide passes with nothing allowed: the one split moves
    // its panes on GLIDE and nothing else so much as flickers. The banner
    // lands at once, so the split and the table in it shrink by exactly its
    // 36pt in one frame, and the banner's own text mounts without a
    // transition. Nothing else is allowed here.
    let allow: &[AllowRow] = &[
        // Every jump is the one fact: the split under the table, and the
        // table in it, give up the banner's 36pt at once. "split" matches
        // the split and its slots, and nothing outside it.
        AllowRow::new(
            "jump",
            "split",
            "banner",
            "the split under the table shrinks by exactly the banner's height, at once",
        )
        .max(8),
        AllowRow::new(
            "jump",
            "table/viewport",
            "banner",
            "the table's viewport shrinks with the table, at once",
        )
        .max(1),
        AllowRow::new(
            "pop-in",
            "banner/banner-icon",
            "banner",
            "the banner's mark lands at once, with no transition",
        )
        .max(1),
        AllowRow::new(
            "pop-in",
            "main/banner/#",
            "banner",
            "the banner's words land at once, with no transition",
        )
        .max(1),
    ];
    rune::motion_gate::gate_rows(cells, allow);
}

/// The contract names every curve the shell may move on: the kit's own
/// disclosure spring (through `SplitView::pane_motion`), `GLIDE` for the
/// console and `RollingText::SPRING` for the serving count. A `tx.motion`
/// or `.motion(` in the crate that names anything else is a curve nobody
/// chose.
#[test]
fn every_spring_the_crate_names_is_one_of_the_contracts() {
    let source = [
        include_str!("lib.rs"),
        include_str!("shell.rs"),
        include_str!("engine_bar.rs"),
        include_str!("nav.rs"),
        include_str!("mark.rs"),
    ]
    .join("\n");
    let named: Vec<&str> = source
        .lines()
        .filter(|line| line.contains(".motion(") || line.contains("tx.motion("))
        .map(|line| line.trim())
        .collect();
    for line in &named {
        assert!(
            line.contains("tok::motion::GLIDE") || line.contains("RollingText::SPRING"),
            "a curve the contract does not name: {line}"
        );
    }
    assert!(!named.is_empty(), "the console's toggle names its curve");
}

/// New: pressing Tab walks the shell in the contract's order: the title bar
/// (tabs, then actions), then the filter row, then the table, then the open
/// inspector, then the engine bar. The endpoint chip opts out of focus
/// (`columns.rs:281`) so rows never multiply Tab stops per cell.
#[test]
fn focus_order_follows_the_shell() {
    let mut rt = runtime_at((1200.0, 800.0));
    seed_running(&mut rt);
    rt.update(|app, _| {
        app.table.select(crate::row_key("1"));
        app.cursor_moved();
        app.inspector.set_open(true);
        app.engine = Engine::Ready;
    });
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(
        !rt.state.nav_pane.is_open(),
        "the groups sidebar stays closed, out of the Tab order"
    );

    let tab = KeyEvent {
        key: Key::Tab,
        mods: Mods::default(),
    };
    let mut visited: Vec<String> = Vec::new();
    let mut saw_table = false;
    let mut saw_inspector = false;
    let mut saw_engine_bar = false;

    for _ in 0..80 {
        rt.key(tab.clone());
        rt.frame(1.0 / 60.0);
        let Some(focused) = rt.elements().into_iter().find(|e| e.focused && !e.exiting) else {
            continue;
        };
        let zone = if focused.path.contains("/titlebar")
            || focused
                .key
                .as_deref()
                .is_some_and(|key| key.starts_with("t-"))
        {
            "titlebar"
        } else if focused.path.contains("/controls")
            || focused.path.contains("/filter-")
            || focused.path.contains("/palette")
        {
            "controls"
        } else if focused.path.contains("/table") || focused.path.contains("/row-") {
            "table"
        } else if focused.path.contains("/inspector")
            || focused.path.contains("/copy-socks")
            || focused.path.contains("/copy-http")
            || focused.path.contains("/endpoint-")
        {
            "inspector"
        } else if focused.path.contains("/engine-bar") {
            "engine-bar"
        } else {
            panic!(
                "unclassified focused element: key={:?} path={}",
                focused.key, focused.path
            );
        };
        if visited.last().map(String::as_str) != Some(zone) {
            visited.push(zone.to_owned());
        }
        match zone {
            "table" => saw_table = true,
            "inspector" => saw_inspector = true,
            "engine-bar" => saw_engine_bar = true,
            _ => {}
        }
        if visited.len() >= 12 && saw_table && saw_inspector && saw_engine_bar {
            break;
        }
    }

    // Every zone appeared in order: titlebar -> controls -> table ->
    // inspector -> engine-bar.
    let pos = |name: &str| {
        visited
            .iter()
            .position(|z| z == name)
            .unwrap_or_else(|| panic!("{name} was never visited; visited={visited:?}"))
    };
    let titlebar_at = pos("titlebar");
    let controls_at = pos("controls");
    let table_at = pos("table");
    let inspector_at = pos("inspector");
    let bar_at = pos("engine-bar");
    assert!(
        titlebar_at < controls_at
            && controls_at < table_at
            && table_at < inspector_at
            && inspector_at < bar_at,
        "Tab order must follow titlebar -> controls -> table -> inspector -> engine-bar; visited={visited:?}"
    );
    // Every row's endpoint chip opts out of Tab order (`focusable(false)`).
    assert!(
        rt.elements()
            .iter()
            .filter(|e| !e.exiting && e.key.as_deref() == Some("endpoint-chip"))
            .all(|e| !e.focusable),
        "no row endpoint chip is a Tab stop"
    );
}
