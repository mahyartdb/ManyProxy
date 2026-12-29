use std::sync::mpsc::Receiver;

use manyproxy_core::{
    lan_confirm_description, lan_confirm_text, EngineController, NewConfig, Secret, Store,
    LAN_CONFIRM_TITLE,
};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::*;

const SS_PARAMS: &str = r#"{"type":"shadowsocks","server":"203.0.113.7","server_port":8388,"method":"aes-128-gcm","password":"test"}"#;

/// Four rows: two loopback (Alpha, Gamma), one LAN (Beta), one the engine
/// refuses (Delta). Inserted out of name order and with distinct groups,
/// so a sort has something to do and a test cannot pass on insertion order.
///
/// A batch start probes its rows' ports on the real socket (core's
/// `start_many_additive`), so tests that start batches each take their own
/// `base`: two of them probing one port at once refuse the row.
fn library() -> Store {
    library_at(10801)
}

fn library_at(base: u16) -> Store {
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    for (name, bind, offset, group) in [
        ("Gamma", "127.0.0.1", 2, "work"),
        ("Alpha", "127.0.0.1", 0, "personal"),
        ("Delta", "127.0.0.1", 3, "work"),
        ("Beta", "0.0.0.0", 1, "personal"),
    ] {
        let (protocol, params) = if name == "Delta" {
            // One row of a different virtual kind, so the library under test
            // is not four copies of one protocol, and one that Start refuses
            // (mihomo has no juicity outbound) so the refusal paths run.
            // `custom-config` (the old seed) is no longer storable.
            ("juicity", "{\"type\":\"juicity\"}")
        } else {
            ("shadowsocks", SS_PARAMS)
        };
        store
            .add(NewConfig {
                name: name.to_owned(),
                protocol: protocol.to_owned(),
                params: Secret::new(params),
                group: group.to_owned(),
                bind_ip: bind.to_owned(),
                port: (base + offset).to_string(),
            })
            .expect("the row adds");
    }
    store
}

struct Harness {
    rt: Runtime<App>,
    jobs: Receiver<Job>,
    worker: Worker,
}

impl Harness {
    fn new(store: Store) -> Harness {
        let (engine, _) = EngineController::fake();
        Harness::with_engine(store, engine)
    }

    /// A harness over `store` whose engine a test holds the fake handle of,
    /// so it can make one Start refuse.
    fn with_engine(store: Store, engine: EngineController) -> Harness {
        let (job_tx, jobs) = mpsc::channel();
        let mut worker = Worker::new(engine);
        worker.library = Some(Ok(store));
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(App::new(job_tx), view, (1100.0, 720.0), env);
        // The window's own hooks, so a test drives what a user drives.
        rt.on_key = Some(on_key);
        rt.poll = Some(poll);
        rt.frame(0.0);
        Harness { rt, jobs, worker }
    }

    fn frame(&mut self) {
        self.rt.frame(1.0 / 60.0);
    }

    fn click(&mut self, key: &str) {
        let (x, y) = batch_tests::row_point(&self.rt, key);
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.frame();
    }

    /// Runs frames until a settled drag's save is due: past the settle window
    /// the poll waits for. Takes every job the run sent, so the caller decides
    /// which are run; [`Harness::deliver`] runs a batch of them.
    fn settle_save(&mut self) -> Vec<Job> {
        let mut jobs = Vec::new();
        for _ in 0..60 {
            self.frame();
            while let Ok(job) = self.jobs.try_recv() {
                jobs.push(job);
            }
        }
        jobs
    }

    /// Runs `jobs` on this thread, exactly as the worker does, and lands
    /// their replies.
    fn deliver(&mut self, jobs: Vec<Job>) {
        for job in jobs {
            let msg = self.worker.exec(job);
            self.rt.update_if(|app, tx| apply(app, tx, msg));
        }
        self.frame();
    }

    /// Runs every queued job on this thread, exactly as the worker does.
    fn run_jobs(&mut self) {
        while let Ok(job) = self.jobs.try_recv() {
            let msg = self.worker.exec(job);
            self.rt.update_if(|app, tx| apply(app, tx, msg));
        }
        self.frame();
    }

    fn load(&mut self) {
        self.rt.update(|app, _| app.load());
        self.run_jobs();
    }

    fn row(&self, name: &str) -> ProxyConfig {
        self.rt
            .state
            .rows
            .iter()
            .find(|row| row.name == name)
            .unwrap_or_else(|| panic!("{name} is in the library"))
            .clone()
    }

    /// The layout the store holds, read the way the worker reads it.
    fn stored_layout(&mut self) -> ColumnLayout {
        let Some(Ok(store)) = self.worker.library.as_ref() else {
            panic!("the library is open");
        };
        store.library_column_layout()
    }

    /// The panes the store holds, read the way the worker reads them.
    fn stored_panes(&mut self) -> PaneLayout {
        let Some(Ok(store)) = self.worker.library.as_ref() else {
            panic!("the library is open");
        };
        store.pane_layout()
    }

    /// A second harness over the same store, as a restart would open it.
    /// Takes the store; the first harness has no library afterwards.
    fn reopened(mut self) -> Harness {
        let library = self.worker.library.take();
        let (engine, _) = EngineController::fake();
        let mut worker = Worker::new(engine);
        worker.library = library;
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
        Harness { rt, jobs, worker }
    }
}

/// The primary modifier held, as a real keyboard holds it for a `mod+key`
/// chord: `cmd` alone on macOS, `ctrl` alone elsewhere. Sending both read as
/// two modifiers on macOS — `held()` maps `cmd` to the primary bit and `ctrl`
/// stays itself, and `Chord::matches_on` wants the same keys held, no more
/// and no fewer — so every `Ctrl+K`-style test failed only there.
fn primary_mods() -> Mods {
    primary_mods_with(false, false)
}

fn primary_mods_with(shift: bool, alt: bool) -> Mods {
    let mac = cfg!(target_os = "macos");
    Mods {
        cmd: mac,
        ctrl: !mac,
        shift,
        alt,
        ..Mods::default()
    }
}

/// The click that toggles a table row. The kit's table toggles on `mods.cmd`
/// alone (`apply_row_click`), with no platform folding, so a test click
/// carries `cmd` on every OS: on macOS that is what a user presses, and
/// elsewhere it is the kit's synthetic toggle. `primary_mods` here would
/// replace the selection instead of extending it.
fn toggle_click_mods() -> Mods {
    Mods {
        cmd: true,
        ..Mods::default()
    }
}

fn row_texts(rt: &Runtime<App>, key: &str) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| e.path.split('/').any(|segment| segment == key))
        .filter_map(|e| e.text)
        .collect()
}

/// The phase word a row's lead mark announces, read from its a11y label. The
/// kit wraps the mark's element inside the lead cell, so the `img` sits under
/// `row-{id}/lead`.
fn lead_label(rt: &Runtime<App>, id: &str) -> Option<String> {
    lead_element(rt, id).label
}

/// A row's phase as the user meets it: the lead mark's label. The old Status
/// cell is gone; the lead carries the state.
fn cell_status(rt: &Runtime<App>, id: &str) -> String {
    lead_label(rt, id).unwrap_or_else(|| panic!("row {id} has no lead mark"))
}

fn status_text(rt: &Runtime<App>) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("status-line"))
        .and_then(|e| e.text)
        .unwrap_or_default()
}

#[test]
fn the_table_shows_the_store_rows_and_the_sidebar_counts_them() {
    let mut h = Harness::new(library());
    h.load();
    h.rt.update(|app, _| app.nav_pane.set_open(true));
    h.frame();

    let rows = h.rt.state.rows.clone();
    assert_eq!(rows.len(), 4);
    for row in &rows {
        let texts = row_texts(&h.rt, &format!("row-{}", row.id));
        assert!(
            texts.iter().any(|text| text == &row.name),
            "row {} shows {} in {texts:?}",
            row.id,
            row.name
        );
    }
    // Each group's sidebar row carries its name and its scope total.
    let groups = h.rt.state.groups.clone();
    let work = groups
        .iter()
        .find(|group| group.name == "work")
        .expect("the work group");
    let personal = groups
        .iter()
        .find(|group| group.name == "personal")
        .expect("the personal group");
    for group in [work, personal] {
        let texts = row_texts(&h.rt, &App::nav_group_key(&group.id));
        assert!(
            texts.iter().any(|text| text == &group.name),
            "the sidebar names {} in {texts:?}",
            group.name
        );
        assert!(
            texts.iter().any(|text| text == "2"),
            "the sidebar counts {}'s two rows in {texts:?}",
            group.name
        );
    }
}

#[test]
fn start_on_a_loopback_row_runs_it_in_the_engine() {
    let mut h = Harness::new(library());
    h.load();
    let row = h.row("Alpha");
    h.click(&format!("row-{}", row.id));
    h.click("start-stop");
    h.run_jobs();

    assert_eq!(cell_status(&h.rt, &row.id), "Serving");
    assert!(h.worker.engine.is_running(&row.id), "the engine agrees");
    assert_eq!(status_text(&h.rt), format!("{} started", row.name));
}

#[test]
fn stop_stops_and_the_next_click_starts_again() {
    let mut h = Harness::new(library());
    h.load();
    let row = h.row("Alpha");
    h.click(&format!("row-{}", row.id));
    h.click("start-stop");
    h.run_jobs();
    assert_eq!(cell_status(&h.rt, &row.id), "Serving");

    h.click("start-stop");
    h.run_jobs();
    assert_eq!(cell_status(&h.rt, &row.id), "Stopped");
    assert!(!h.worker.engine.is_running(&row.id));

    h.click("start-stop");
    h.run_jobs();
    assert_eq!(cell_status(&h.rt, &row.id), "Serving");
    assert!(h.worker.engine.is_running(&row.id));
}

#[test]
fn a_lan_row_asks_before_it_starts() {
    let mut h = Harness::new(library());
    h.load();
    let row = h.row("Beta");
    let description = lan_confirm_text(&row.name, &row.bind_ip);
    h.click(&format!("row-{}", row.id));
    h.click("start-stop");
    assert!(
        h.jobs.try_recv().is_err(),
        "nothing starts before the answer"
    );

    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .expect("the confirm is open");
    assert_eq!(dialog.label.as_deref(), Some(LAN_CONFIRM_TITLE));
    assert_eq!(dialog.description.as_deref(), Some(description.as_str()));

    h.click("lan-confirm-cancel");
    assert!(h.rt.state.confirm.is_none(), "Cancel clears the confirm");
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.role != "dialog" || e.exiting),
        "Cancel closes it"
    );
    assert!(h.jobs.try_recv().is_err(), "Cancel starts nothing");
    assert_eq!(cell_status(&h.rt, &row.id), "Stopped");

    h.click("start-stop");
    h.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    h.frame();
    assert!(h.rt.state.confirm.is_none(), "Escape clears the confirm");
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.role != "dialog" || e.exiting),
        "Escape closes it"
    );
    assert!(h.jobs.try_recv().is_err(), "Escape starts nothing");

    h.click("start-stop");
    h.click("lan-confirm-start");
    h.run_jobs();
    assert_eq!(cell_status(&h.rt, &row.id), "Serving");
    assert!(h.worker.engine.is_running(&row.id));
}

#[test]
fn a_stale_start_reply_never_overwrites_a_later_stop() {
    let mut h = Harness::new(library());
    h.load();
    let row = h.row("Alpha");
    h.rt.update(|app, _| {
        app.start(row.clone());
        app.stop(&row.id);
    });

    let mut replies = Vec::new();
    while let Ok(job) = h.jobs.try_recv() {
        replies.push(h.worker.exec(job));
    }
    assert_eq!(replies.len(), 2, "Start and Stop both ran");
    replies.reverse();
    for reply in replies {
        h.rt.update_if(|app, tx| apply(app, tx, reply));
        h.frame();
    }

    assert_eq!(cell_status(&h.rt, &row.id), "Stopped");
    assert!(
        !h.worker.engine.is_running(&row.id),
        "the engine is stopped"
    );
}

#[test]
fn an_engine_refusal_names_the_row_and_leaves_it_stopped() {
    let mut h = Harness::new(library());
    h.load();
    let row = h.row("Delta");
    h.click(&format!("row-{}", row.id));
    h.click("start-stop");
    h.run_jobs();

    let status = status_text(&h.rt);
    assert!(status.contains("Delta"), "{status}");
    // The engine refuses a juicity row (no mihomo outbound): the status
    // carries the refusal and names the protocol.
    assert!(
        status.contains("unsupported protocol") && status.contains("juicity"),
        "{status}"
    );
    assert_eq!(cell_status(&h.rt, &row.id), "Stopped");
    assert!(!h.worker.engine.is_running(&row.id));
}

/// Header titles in the order the table shows them, without the lead
/// gutter's untitled cell. An element playing its
/// exit transition is still listed, so it is skipped, as the kit's own
/// tests do.
fn header_titles(rt: &Runtime<App>) -> Vec<String> {
    let mut headers: Vec<(f32, String)> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            e.role == "columnheader"
                && !e.exiting
                && !matches!(e.key.as_deref(), Some("lead" | "reserve"))
        })
        .map(|e| (e.rect[0], e.label.clone().unwrap_or_default()))
        .collect();
    headers.sort_by(|a, b| a.0.total_cmp(&b.0));
    headers.into_iter().map(|(_, title)| title).collect()
}

/// The `gridcell` for column `column` under the element at `path`.
fn cell_in(rt: &Runtime<App>, path: &str, column: &str) -> Option<rune::runtime::ElementInfo> {
    rt.elements().into_iter().find(|e| {
        e.role == "gridcell" && e.key.as_deref() == Some(column) && e.path.starts_with(path)
    })
}

/// The text a `text` element keyed `key` under `path` shows.
fn text_keyed_under(
    rt: &Runtime<App>,
    path: &str,
    key: &str,
) -> Option<rune::runtime::ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.role == "text" && e.key.as_deref() == Some(key) && e.path.starts_with(path))
}

/// The text a `text` element under `path` shows.
fn text_under(rt: &Runtime<App>, path: &str) -> Option<rune::runtime::ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.role == "text" && e.path.starts_with(path))
}

/// Names in the order the table shows the rows, read from the tree: the
/// row keys in `sorted` order, each resolved to the name its Name cell
/// shows. Rows spring to their slots after a sort, so this does not read
/// y positions.
fn shown_names(rt: &Runtime<App>) -> Vec<String> {
    let elements = rt.elements();
    rt.state
        .sorted
        .iter()
        .map(|id| {
            let row_path = format!("/row-{id}");
            let row = elements
                .iter()
                .find(|e| e.role == "row" && !e.exiting && e.path.contains(&row_path))
                .unwrap_or_else(|| panic!("row {id} is in the tree"));
            let cell = elements
                .iter()
                .find(|e| {
                    e.role == "gridcell"
                        && e.key.as_deref() == Some("name")
                        && e.path.starts_with(&row.path)
                })
                .unwrap_or_else(|| panic!("row {id} has a Name cell"));
            elements
                .iter()
                .find(|e| e.role == "text" && e.path.starts_with(&cell.path))
                .and_then(|e| e.text.clone())
                .unwrap_or_else(|| panic!("row {id}'s Name cell shows text"))
        })
        .collect()
}

/// Runs frames until no element is still moving, or `limit` frames.
fn settle(rt: &mut Runtime<App>, limit: usize) {
    for _ in 0..limit {
        rt.frame(1.0 / 60.0);
        if !rt.elements().iter().any(|e| e.moving) {
            return;
        }
    }
}

fn a11y_json(rt: &Runtime<App>) -> String {
    rt.accessibility_json().to_string()
}

/// The width the table's viewport paints: the element the kit's scroll_wide
/// table scrolls its content inside.
fn viewport_width(rt: &Runtime<App>) -> f32 {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("viewport") && !e.exiting)
        .expect("the table's viewport is built")
        .rect[2]
}

/// The laid-out width of the table's content: what the columns sum to.
fn content_width(rt: &Runtime<App>) -> f32 {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("content") && !e.exiting)
        .expect("the table's content is built")
        .rect[2]
}

/// The a11y node keyed `key`, serialized.
fn a11y_node(rt: &Runtime<App>, key: &str) -> String {
    let value = rune::rune_json::parse_owned(&a11y_json(rt)).expect("a11y json parses");
    fn find<'a>(node: &'a rune::rune_json::Value, key: &str) -> Option<&'a rune::rune_json::Value> {
        if node.get("key").and_then(rune::rune_json::Value::as_str) == Some(key) {
            return Some(node);
        }
        node.get("children")?
            .as_array()?
            .iter()
            .find_map(|child| find(child, key))
    }
    find(&value, key)
        .unwrap_or_else(|| panic!("{key} is in the a11y tree"))
        .to_string()
}

/// The a11y node with `role` and accessible name `name`, serialized.
pub(super) fn a11y_node_named(rt: &Runtime<App>, role: &str, name: &str) -> String {
    let value = rune::rune_json::parse_owned(&a11y_json(rt)).expect("a11y json parses");
    fn find<'a>(
        node: &'a rune::rune_json::Value,
        role: &str,
        name: &str,
    ) -> Option<&'a rune::rune_json::Value> {
        if node.get("role").and_then(rune::rune_json::Value::as_str) == Some(role)
            && node.get("name").and_then(rune::rune_json::Value::as_str) == Some(name)
        {
            return Some(node);
        }
        node.get("children")?
            .as_array()?
            .iter()
            .find_map(|child| find(child, role, name))
    }
    find(&value, role, name)
        .unwrap_or_else(|| panic!("{role} named {name} is in the a11y tree"))
        .to_string()
}

fn header_centre(rt: &Runtime<App>, id: &str) -> (f32, f32) {
    let r = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "columnheader" && e.key.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("header {id} is built"))
        .rect;
    (r[0] + 24.0, r[1] + r[3] * 0.5)
}

/// Drags the resize handle of the column titled `title` by `dx`, the way
/// the kit's own integration tests do: down, stepped moves each landed on
/// a frame, up.
fn drag_resize(rt: &mut Runtime<App>, title: &str, dx: f32) {
    let label = format!("Resize {title}");
    let handle = rt
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some(label.as_str()))
        .unwrap_or_else(|| panic!("{label} handle is built"))
        .rect;
    let (x, y) = (handle[0] + handle[2] * 0.5, handle[1] + handle[3] * 0.5);
    rt.pointer_down(x, y);
    rt.frame(0.0);
    for k in 1..=4 {
        rt.pointer_move(x + dx * k as f32 / 4.0, y);
        rt.frame(0.0);
    }
    rt.pointer_up(x + dx, y);
    rt.frame(0.0);
}

fn header_width(rt: &Runtime<App>, id: &str) -> f32 {
    rt.elements()
        .into_iter()
        .find(|e| e.role == "columnheader" && !e.exiting && e.key.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("header {id} is built"))
        .rect[2]
}

/// Whether the a11y node for `key` is in `state`: `"checked"`, not
/// `"unchecked"`, which contains it.
fn a11y_state(rt: &Runtime<App>, key: &str, state: &str) -> bool {
    let node = a11y_node(rt, key);
    let quoted = format!("\"{state}\"");
    node.split(&quoted).count() > 1
}

#[test]
fn r04_columns_sheet_toggles_and_persists() {
    let mut h = Harness::new(library());
    h.load();
    assert_eq!(
        header_titles(&h.rt),
        ["Name", "Endpoint", "Health", "Group"]
    );
    assert_eq!(
        h.rt.elements()
            .iter()
            .filter(|e| e.role == "gridcell" && e.key.as_deref() == Some("group"))
            .count(),
        4
    );

    h.click("columns-action");
    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .expect("the sheet is open");
    assert_eq!(dialog.label.as_deref(), Some("Columns"));

    h.click("columns-toggle-group");
    assert_eq!(
        header_titles(&h.rt),
        ["Name", "Endpoint", "Health"],
        "Group's header is gone"
    );
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.exiting || e.key.as_deref() != Some("group") || e.role != "gridcell"),
        "and so is every Group cell"
    );

    // Name's checkbox is disabled and Name stays.
    assert!(
        a11y_state(&h.rt, "columns-toggle-name", "disabled"),
        "Name's checkbox is disabled: {}",
        a11y_node(&h.rt, "columns-toggle-name")
    );
    assert!(
        a11y_state(&h.rt, "columns-toggle-name", "checked"),
        "and it is checked"
    );
    assert_eq!(header_titles(&h.rt)[0], "Name");

    // Reopening shows Group unchecked.
    h.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    h.frame();
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.role != "dialog" || e.exiting),
        "Escape closes the sheet"
    );
    h.click("columns-action");
    assert!(
        a11y_state(&h.rt, "columns-toggle-group", "unchecked"),
        "Group shows unchecked: {}",
        a11y_node(&h.rt, "columns-toggle-group")
    );

    // The store holds the layout: a fresh App built from the same store shows Group hidden.
    h.run_jobs();
    let stored = h.stored_layout();
    assert!(
        !stored.is_visible(ColumnId::Group),
        "the store holds Group hidden"
    );
    assert_eq!(stored, h.rt.state.layout);
    let mut fresh = h.reopened();
    fresh.load();
    assert_eq!(header_titles(&fresh.rt), ["Name", "Endpoint", "Health"]);
    assert_eq!(fresh.rt.state.layout, stored);
}

#[test]
fn columns_palette_action_opens_the_sheet() {
    let mut h = Harness::new(library());
    h.load();
    let before = header_titles(&h.rt);
    h.click("columns-action");
    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .expect("the sheet is open");
    assert_eq!(dialog.label.as_deref(), Some("Columns"));
    for label in [
        "Name", "Endpoint", "Health", "Group", "Protocol", "Upstream", "Traffic",
    ] {
        assert!(
            h.rt.elements()
                .iter()
                .any(|e| e.path.starts_with(&dialog.path)
                    && e.role == "checkbox"
                    && e.label.as_deref() == Some(label)),
            "{label} is listed"
        );
    }

    h.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    h.frame();
    assert!(!h.rt.state.sheet, "Escape closes the sheet");
    assert!(h
        .rt
        .elements()
        .iter()
        .all(|e| e.role != "dialog" || e.exiting));
    assert_eq!(header_titles(&h.rt), before, "and changes nothing");
    assert!(h.jobs.try_recv().is_err(), "Escape saves nothing");
}

#[test]
fn r01_legacy_column_seed_reads_the_default_layout() {
    let mut h = Harness::new(library());
    h.load();
    assert_eq!(
        header_titles(&h.rt),
        ["Name", "Endpoint", "Health", "Group"],
        "exactly the four visible columns"
    );
    assert_eq!(h.rt.state.layout, ColumnLayout::default());
}

#[test]
fn resize_fit_clamps_and_double_click_resets() {
    let mut h = Harness::new(library());
    h.load();
    assert_eq!(
        header_width(&h.rt, "group"),
        ColumnId::Group.default_width()
    );

    // A drag past MAX_WIDTH clamps to it in the kit. The drag alone never
    // reaches the store; the frame's poll commits it once it has rested.
    drag_resize(&mut h.rt, "Group", 2000.0);
    assert_eq!(header_width(&h.rt, "group"), ColumnId::MAX_WIDTH);
    assert!(
        h.jobs.try_recv().is_err(),
        "a drag alone never reaches the store"
    );
    let saved = h.settle_save();
    assert_eq!(
        saved.len(),
        1,
        "one save once the width rested ({} sent)",
        saved.len()
    );
    assert!(matches!(saved[0], Job::SaveLayout { .. }));
    h.deliver(saved);
    assert_eq!(
        h.rt.state.layout.width(ColumnId::Group),
        ColumnId::MAX_WIDTH
    );
    assert_eq!(
        h.stored_layout().width(ColumnId::Group),
        ColumnId::MAX_WIDTH,
        "the store holds it"
    );

    // Fit sets a width at least the widest cell plus the header, and the
    // column draws at exactly that, not at the width the drag left. The
    // sheet's own verbs save at once; only a drag waits for the poll.
    h.click("columns-action");
    h.click("columns-fit-group");
    h.run_jobs();
    settle(&mut h.rt, 120);
    let fitted = h.rt.state.layout.width(ColumnId::Group);
    assert!(
        fitted > ColumnId::Group.min_width(),
        "fit {fitted} clears the floor"
    );
    assert!(fitted < ColumnId::MAX_WIDTH);
    assert_eq!(header_width(&h.rt, "group"), fitted);
    assert_eq!(h.stored_layout().width(ColumnId::Group), fitted);

    // Double-click on the header edge resets that column's width. The kit
    // drops its own override; the frame's poll folds the reset into the
    // layout once it has rested, with nothing else pressed.
    h.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    // A full second, so the double-click is not carried on Fit's press run.
    let mut drained = Vec::new();
    for _ in 0..60 {
        h.frame();
        while let Ok(job) = h.jobs.try_recv() {
            drained.push(job);
        }
    }
    assert!(
        drained
            .iter()
            .all(|job| !matches!(job, Job::SaveLayout { .. })),
        "frames alone save nothing while the widths agree"
    );
    let handle =
        h.rt.elements()
            .into_iter()
            .find(|e| e.label.as_deref() == Some("Resize Group"))
            .expect("Group has a handle")
            .rect;
    let (x, y) = (handle[0] + handle[2] * 0.5, handle[1] + handle[3] * 0.5);
    for _ in 0..2 {
        h.rt.pointer_down(x, y);
        h.rt.pointer_up(x, y);
    }
    h.frame();
    assert_eq!(
        h.rt.state.table.column_width("group"),
        None,
        "the kit dropped its width"
    );
    let saved = h.settle_save();
    assert_eq!(
        saved.len(),
        1,
        "the reset is saved once ({} sent)",
        saved.len()
    );
    h.deliver(saved);
    settle(&mut h.rt, 120);
    assert_eq!(
        header_width(&h.rt, "group"),
        ColumnId::Group.default_width(),
        "the column is back at its default"
    );
    assert!(
        !h.rt.state.layout.is_custom(ColumnId::Group),
        "and the layout forgot the width"
    );
    assert!(
        !h.stored_layout().is_custom(ColumnId::Group),
        "and so did the store"
    );

    // Fit measures every row, not just the ones the viewport paints: the
    // widest value sits on a row the table has never mounted.
    let mut rows: Vec<ProxyConfig> = (1..=60)
        .map(|i| ProxyConfig {
            id: format!("cfg-{i:02}"),
            name: format!("Configuration {i:02}"),
            protocol: "shadowsocks".to_owned(),
            params: Secret::default(),
            group: "work".to_owned(),
            enabled: true,
            bind_ip: "127.0.0.1".to_owned(),
            port: 12000 + i as u16,
            group_id: None,
            owned: false,
            identity_key: None,
            preset_id: None,
        })
        .collect();
    rows[59].name = "Frankfurt relay, primary uplink, failover to Amsterdam".to_owned();
    h.rt.update(|app, _| seed(app, rows.clone()));
    h.frame();
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.key.as_deref() != Some("row-cfg-60")),
        "the widest row is outside the painted window"
    );

    h.click("columns-action");
    h.click("columns-fit-name");
    h.run_jobs();
    settle(&mut h.rt, 120);
    let kit = base_kit(true);
    let widest = columns::measure(&rows[59], ColumnId::Name, kit);
    let page = rows
        .iter()
        .take(59)
        .map(|row| columns::measure(row, ColumnId::Name, kit))
        .fold(0.0, f32::max);
    assert!(
        widest > page + 100.0,
        "the seeded widest row ({widest}) is far wider than anything the page paints ({page})"
    );
    let expected = (widest + FIT_CHROME)
        .clamp(ColumnId::Name.min_width(), ColumnId::MAX_WIDTH)
        .round();
    assert!(
        expected < ColumnId::MAX_WIDTH,
        "the off-screen width stays below MAX_WIDTH so the exact measurement is visible: {expected}"
    );
    let fitted = h.rt.state.layout.width(ColumnId::Name);
    assert_eq!(
        fitted, expected,
        "Fit measured the off-screen row rather than the visible page"
    );
    assert_eq!(header_width(&h.rt, "name"), fitted);
    assert_eq!(h.stored_layout().width(ColumnId::Name), fitted);
}

#[test]
fn sort_ascending_then_descending_shows_the_direction() {
    let mut h = Harness::new(library());
    h.load();
    assert_eq!(shown_names(&h.rt)[0], "Gamma", "stored order, not sorted");

    let (x, y) = header_centre(&h.rt, "name");
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert_eq!(
        shown_names(&h.rt)[0],
        "Alpha",
        "ascending puts the alphabetically first on top"
    );
    assert_eq!(shown_names(&h.rt), ["Alpha", "Beta", "Delta", "Gamma"]);
    // Rows spring to their slots; once still, the top row on screen is Alpha's.
    settle(&mut h.rt, 120);
    let top = h
        .rt
        .elements()
        .into_iter()
        .filter(|e| {
            e.role == "row" && !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("row-"))
        })
        .min_by(|a, b| a.rect[1].total_cmp(&b.rect[1]))
        .expect("a top row");
    assert_eq!(
        top.key.as_deref(),
        Some("row-2"),
        "Alpha's row is on top: {:?}",
        top.rect
    );
    assert!(
        a11y_state(&h.rt, "name", "ascending"),
        "{}",
        a11y_node(&h.rt, "name")
    );
    assert!(
        h.rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("sort") && e.path.contains("/name/")),
        "the header carries a sort glyph"
    );

    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert_eq!(shown_names(&h.rt)[0], "Gamma", "descending reverses it");
    assert_eq!(shown_names(&h.rt), ["Gamma", "Delta", "Beta", "Alpha"]);
    assert!(
        a11y_state(&h.rt, "name", "descending"),
        "{}",
        a11y_node(&h.rt, "name")
    );

    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert_eq!(
        shown_names(&h.rt)[0],
        "Gamma",
        "a third click clears the sort"
    );
    assert_eq!(
        shown_names(&h.rt),
        ["Gamma", "Alpha", "Delta", "Beta"],
        "back in stored order"
    );
    assert!(h.rt.state.table.sort().is_none());
    assert!(
        h.jobs.try_recv().is_err(),
        "sorting is view state and never reaches the worker"
    );
}

#[test]
fn endpoint_header_click_sorts_numerically_through_three_click_cycle() {
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    for (name, bind, port) in [
        ("v6", "::1", 10801u16),
        ("ten-dot", "127.0.0.10", 10801),
        ("two-b", "127.0.0.2", 10802),
        ("ten-net", "10.0.0.2", 10801),
        ("nine", "9.0.0.1", 10801),
        ("two-a", "127.0.0.2", 10800),
    ] {
        store
            .add(NewConfig {
                name: name.to_owned(),
                protocol: "shadowsocks".to_owned(),
                params: Secret::new(SS_PARAMS),
                group: "work".to_owned(),
                bind_ip: bind.to_owned(),
                port: port.to_string(),
            })
            .expect("the row adds");
    }
    let mut h = Harness::new(store);
    h.load();
    let stored: Vec<String> = h.rt.state.sorted.clone();
    let names_of = |app: &App, ids: &[String]| -> Vec<String> {
        ids.iter()
            .map(|id| app.row(id).expect("row exists").name.clone())
            .collect()
    };

    let (x, y) = header_centre(&h.rt, "endpoint");
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert_eq!(
        h.rt.state.table.sort(),
        Some(("endpoint", rune_kit::SortDir::Ascending))
    );
    assert!(
        a11y_state(&h.rt, "endpoint", "ascending"),
        "{}",
        a11y_node(&h.rt, "endpoint")
    );
    assert_eq!(
        names_of(&h.rt.state, &h.rt.state.sorted),
        ["nine", "ten-net", "two-a", "two-b", "ten-dot", "v6"],
        "first click sorts endpoints numerically ascending"
    );

    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert_eq!(
        h.rt.state.table.sort(),
        Some(("endpoint", rune_kit::SortDir::Descending))
    );
    assert!(
        a11y_state(&h.rt, "endpoint", "descending"),
        "{}",
        a11y_node(&h.rt, "endpoint")
    );
    assert_eq!(
        names_of(&h.rt.state, &h.rt.state.sorted),
        ["v6", "ten-dot", "two-b", "two-a", "ten-net", "nine"],
        "second click reverses numeric endpoint order"
    );

    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert_eq!(h.rt.state.table.sort(), None, "third click clears sort");
    assert_eq!(
        h.rt.state.sorted, stored,
        "third click restores stored order"
    );
}

#[test]
fn health_and_traffic_headers_sort_by_live_data() {
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    for (name, port) in [("low", 10801u16), ("high", 10802), ("mid", 10803)] {
        store
            .add(NewConfig {
                name: name.to_owned(),
                protocol: "shadowsocks".to_owned(),
                params: Secret::new(SS_PARAMS),
                group: "work".to_owned(),
                bind_ip: "127.0.0.1".to_owned(),
                port: port.to_string(),
            })
            .expect("the row adds");
    }
    let mut h = Harness::new(store);
    h.load();
    let id_of = |app: &App, name: &str| {
        app.rows
            .iter()
            .find(|r| r.name == name)
            .expect("row exists")
            .id
            .clone()
    };
    let (low, high, mid) = (
        id_of(&h.rt.state, "low"),
        id_of(&h.rt.state, "high"),
        id_of(&h.rt.state, "mid"),
    );
    let live = |ms: u64| RowHealth {
        state: manyproxy_core::RowState::Live,
        latency_ms: Some(ms),
        cause: None,
        cause_kind: None,
    };
    h.rt.update(|app, _| {
        app.running = [low.clone(), high.clone(), mid.clone()]
            .into_iter()
            .collect();
        app.health.insert(low.clone(), live(300));
        app.health.insert(high.clone(), live(25));
        app.health.insert(mid.clone(), live(90));
        app.traffic.insert(low.clone(), (100, 100)); // total 200
        app.traffic.insert(high.clone(), (4000, 1000)); // total 5000
        app.traffic.insert(mid.clone(), (500, 500)); // total 1000
        app.sync();
    });
    h.frame();
    let names_of = |app: &App| -> Vec<String> {
        app.sorted
            .iter()
            .map(|id| app.row(id).expect("row").name.clone())
            .collect()
    };

    let (hx, hy) = header_centre(&h.rt, "health");
    h.rt.pointer_down(hx, hy);
    h.rt.pointer_up(hx, hy);
    h.frame();
    assert_eq!(
        names_of(&h.rt.state),
        ["high", "mid", "low"],
        "Health ascending sorts by live latency"
    );
    h.rt.pointer_down(hx, hy);
    h.rt.pointer_up(hx, hy);
    h.frame();
    assert_eq!(
        names_of(&h.rt.state),
        ["low", "mid", "high"],
        "Health descending reverses live latencies"
    );
    h.rt.pointer_down(hx, hy);
    h.rt.pointer_up(hx, hy);
    h.frame();
    assert_eq!(h.rt.state.table.sort(), None, "third click clears sort");

    h.click("columns-action");
    h.click("columns-toggle-traffic");
    h.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    h.frame();
    let (tx, ty) = header_centre(&h.rt, "traffic");
    h.rt.pointer_down(tx, ty);
    h.rt.pointer_up(tx, ty);
    h.frame();
    assert_eq!(
        names_of(&h.rt.state),
        ["low", "mid", "high"],
        "Traffic ascending sorts by rx+tx total"
    );
    h.rt.pointer_down(tx, ty);
    h.rt.pointer_up(tx, ty);
    h.frame();
    assert_eq!(
        names_of(&h.rt.state),
        ["high", "mid", "low"],
        "Traffic descending reverses rx+tx total"
    );
}

#[test]
fn reorder_through_the_sheet_and_reset_order() {
    let mut h = Harness::new(library());
    h.load();
    assert_eq!(
        header_titles(&h.rt),
        ["Name", "Endpoint", "Health", "Group"]
    );

    h.click("columns-action");
    h.click("columns-down-group");
    h.run_jobs();
    let order =
        h.rt.state
            .layout
            .order()
            .iter()
            .map(|c| c.label())
            .collect::<Vec<_>>();
    assert_eq!(
        order,
        ["Name", "Endpoint", "Health", "Protocol", "Group", "Upstream", "Traffic"],
        "Group moved below Protocol"
    );

    h.click("columns-reset-order");
    h.run_jobs();
    assert_eq!(h.rt.state.layout.order(), &ColumnId::ALL);
    assert_eq!(
        header_titles(&h.rt),
        ["Name", "Endpoint", "Health", "Group"]
    );

    // Each reset touches only its own dimension, and every one of them saves.
    // Break all three dimensions first. The down-group click queues its own
    // save; run it, so the next job on the queue is the reset's and nothing
    // else's.
    h.click("columns-down-group");
    h.run_jobs();
    h.rt.update(|app, _| {
        app.layout.set_width(ColumnId::Health, 300.0);
        app.layout.set_hidden(ColumnId::Group, true);
        app.sync();
    });
    h.frame();
    let broken = h.rt.state.layout;
    assert_ne!(broken.order(), &ColumnId::ALL);
    assert!(broken.is_custom(ColumnId::Health));
    assert!(!broken.is_visible(ColumnId::Group));
    assert!(
        h.jobs.try_recv().is_err(),
        "breaking the layout by hand queues no save"
    );

    h.click("columns-reset-widths");
    let widths_reset = h.rt.state.layout;
    assert!(
        !widths_reset.is_custom(ColumnId::Health),
        "the widths reset cleared the custom width"
    );
    assert_eq!(
        widths_reset.order(),
        broken.order(),
        "reset-widths left the order alone"
    );
    assert_eq!(
        widths_reset.is_visible(ColumnId::Group),
        broken.is_visible(ColumnId::Group),
        "reset-widths left the visibility alone"
    );
    let Job::SaveLayout { layout: saved } = h.jobs.try_recv().expect("reset-widths saves") else {
        panic!("reset-widths saves the layout, and nothing else");
    };
    assert_eq!(
        saved, widths_reset,
        "the save carries the layout the app now holds"
    );
    h.deliver(vec![Job::SaveLayout { layout: saved }]);
    assert_eq!(
        h.stored_layout(),
        widths_reset,
        "the store holds the widths reset"
    );

    // Give Health a custom width before reset-visibility so the test proves
    // reset-visibility leaves custom widths and custom order intact.
    h.rt.update(|app, _| {
        app.layout.set_width(ColumnId::Health, 300.0);
        app.sync();
    });
    h.frame();
    h.click("columns-reset-visibility");
    let visibility_reset = h.rt.state.layout;
    assert!(
        visibility_reset.is_visible(ColumnId::Group),
        "reset-visibility restored the hidden column"
    );
    assert_eq!(
        visibility_reset.order(),
        widths_reset.order(),
        "reset-visibility left the order alone"
    );
    assert_eq!(
        visibility_reset.width(ColumnId::Health),
        300.0,
        "reset-visibility left the custom width alone"
    );
    let Job::SaveLayout { layout: saved } = h.jobs.try_recv().expect("reset-visibility saves")
    else {
        panic!("reset-visibility saves the layout");
    };
    assert_eq!(saved, visibility_reset);
    h.deliver(vec![Job::SaveLayout { layout: saved }]);
    assert_eq!(
        h.stored_layout(),
        visibility_reset,
        "the store holds the visibility reset"
    );

    // reset-all from a state broken in all three dimensions at once.
    h.click("columns-down-group");
    h.run_jobs();
    h.rt.update(|app, _| {
        app.layout.set_hidden(ColumnId::Group, true);
        app.sync();
    });
    h.frame();
    assert!(h.rt.state.layout.is_custom(ColumnId::Health));
    assert!(!h.rt.state.layout.is_visible(ColumnId::Group));
    assert_ne!(h.rt.state.layout.order(), &ColumnId::ALL);
    h.click("columns-reset-all");
    assert_eq!(
        h.rt.state.layout,
        ColumnLayout::default(),
        "reset-all is whole"
    );
    let Job::SaveLayout { layout: saved } = h.jobs.try_recv().expect("reset-all saves") else {
        panic!("reset-all saves the layout");
    };
    assert_eq!(saved, ColumnLayout::default());
    h.deliver(vec![Job::SaveLayout { layout: saved }]);
    assert_eq!(h.stored_layout(), ColumnLayout::default());
}

/// New: with Name's width unset, the column is as wide as the library's
/// widest nameplate and no wider, and the trailing reserve takes what is
/// left, so a row's actions sit at the table's right edge. Name used to take
/// every spare point (a 450pt column for a five-letter name), which left a
/// void before Endpoint and the actions stranded mid-window.
#[test]
fn an_unset_name_column_is_content_wide_and_the_reserve_takes_the_rest() {
    let mut h = Harness::new(library());
    h.load();
    settle(&mut h.rt, 120);
    let kit = base_kit(true);
    let nameplate = |rows: &[ProxyConfig]| {
        rows.iter()
            .map(|row| columns::measure(row, ColumnId::Name, kit))
            .fold(0.0, f32::max)
    };
    // Short names: the column sits at its floor, not at the whole leftover.
    let widest = nameplate(&h.rt.state.rows);
    let name = header_width(&h.rt, "name");
    assert_eq!(
        name,
        (widest + FIT_CHROME).max(ColumnId::Name.min_width()),
        "Name is as wide as its widest nameplate, and never under its floor"
    );
    assert!(name < 300.0, "and takes no spare width: {name}");
    // Endpoint follows Name at once, and the reserve ends where the table does
    // (less the hairline a pane beside it draws).
    let viewport = viewport_width(&h.rt);
    let viewport_x =
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("viewport") && !e.exiting)
            .expect("the viewport")
            .rect[0];
    let hairline = h.rt.state.inspector.is_open() as u8 as f32;
    let table_right = viewport_x + viewport - hairline;
    let endpoint = header_rect(&h.rt, "endpoint");
    assert!(
        (endpoint[0] - (viewport_x + mark::GUTTER + name)).abs() <= 0.5,
        "Endpoint starts where Name ends: {} vs {}",
        endpoint[0],
        viewport_x + mark::GUTTER + name
    );
    let reserve = header_rect(&h.rt, "reserve");
    assert!(
        (reserve[0] + reserve[2] - table_right).abs() <= 0.5,
        "the reserve ends at the table's right edge: {} vs {}",
        reserve[0] + reserve[2],
        table_right
    );
    assert!(
        reserve[2] > columns::RESERVE_WIDTH,
        "and it took the leftover: {}",
        reserve[2]
    );
    // The row's actions ride the reserve's end, clear of the cell's padding.
    let rows = h.rt.state.visible.clone();
    let row_path = format!("/row-{}/", rows[0]);
    let more =
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("more") && !e.exiting && e.path.contains(&row_path))
            .expect("the row's More")
            .rect;
    assert!(
        (more[0] + more[2] - (table_right - 8.0)).abs() <= 0.5,
        "More sits a cell padding off the right edge: {} vs {}",
        more[0] + more[2],
        table_right - 8.0
    );

    // A long name widens the column to hold it, and no further.
    let mut rows = h.rt.state.rows.clone();
    rows[0].name = "Frankfurt relay, primary uplink, with failover to Amsterdam".to_owned();
    let widest = nameplate(&rows);
    assert!(widest + FIT_CHROME > ColumnId::Name.min_width());
    h.rt.update(|app, _| seed(app, rows));
    settle(&mut h.rt, 120);
    let grown = header_width(&h.rt, "name");
    assert!(
        (grown - (widest + FIT_CHROME)).abs() <= 0.5,
        "Name grew to the new widest nameplate: {grown} vs {}",
        widest + FIT_CHROME
    );
    let reserve = header_rect(&h.rt, "reserve");
    assert!(
        reserve[0] > viewport_x + mark::GUTTER + widest + FIT_CHROME,
        "with the reserve still after it"
    );
}

/// The laid-out rect of the column header keyed `id`.
fn header_rect(rt: &Runtime<App>, id: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.role == "columnheader" && !e.exiting && e.key.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("{id} header"))
        .rect
}

/// New: a stored Name width past the library's widest nameplate is released
/// to auto and saved once. A Fit measured over rows since deleted, or a
/// library replaced by an import, left the column as wide as a name no row
/// has any more, and the void before Endpoint was that dead width.
#[test]
fn a_stale_name_width_past_the_widest_nameplate_is_released() {
    let mut h = Harness::new(library());
    h.load();
    settle(&mut h.rt, 120);
    let kit = base_kit(true);
    let nameplate = |rows: &[ProxyConfig]| {
        rows.iter()
            .map(|row| columns::measure(row, ColumnId::Name, kit))
            .fold(0.0, f32::max)
    };
    let auto = (nameplate(&h.rt.state.rows) + FIT_CHROME).max(ColumnId::Name.min_width());
    assert!(auto < 300.0, "the library's names are short: {auto}");

    // A width no row needs: wider than the widest nameplate.
    h.rt.update(|app, _| {
        app.layout.set_width(ColumnId::Name, auto + 170.0);
        app.sync();
    });
    settle(&mut h.rt, 120);
    assert!(
        !h.rt.state.layout.is_custom(ColumnId::Name),
        "the stale width is released to auto"
    );
    assert_eq!(
        header_width(&h.rt, "name"),
        auto,
        "and the column is its nameplate's width again"
    );
    assert!(
        matches!(h.jobs.try_recv(), Ok(Job::SaveLayout { .. })),
        "the release is saved, so it survives a restart"
    );

    // A width the user chose that the rows still use is theirs to keep.
    h.rt.update(|app, _| {
        app.layout.set_width(ColumnId::Name, auto - 20.0);
        app.sync();
    });
    h.frame();
    assert!(
        h.rt.state.layout.is_custom(ColumnId::Name),
        "a width at or under the nameplate is the user's"
    );
    assert!(h.jobs.try_recv().is_err(), "and nothing is saved for it");
}

#[test]
fn horizontal_scroll_moves_header_and_rows_together() {
    let mut h = Harness::new(library());
    h.load();
    // Wide columns push the table's content past its viewport, so the
    // scroll_wide table scrolls sideways.
    h.rt.update(|app, _| {
        for column in [ColumnId::Health, ColumnId::Group] {
            app.layout.set_width(column, ColumnId::MAX_WIDTH);
        }
        app.sync();
    });
    settle(&mut h.rt, 120);
    let content = content_width(&h.rt);
    let viewport = viewport_width(&h.rt);
    assert!(
        content > viewport,
        "the columns overflow: content {content} vs viewport {viewport}"
    );

    // Group sits after the frozen lead and Name, so it scrolls. Its header
    // and a row's Group cell are read together before and after the scroll.
    let row_id = h.rt.state.visible[0].clone();
    let group_x = |rt: &Runtime<App>| {
        let header = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "columnheader" && !e.exiting && e.key.as_deref() == Some("group"))
            .expect("the Group header is built");
        let row = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.role == "row" && !e.exiting && e.key.as_deref() == Some(&format!("row-{row_id}"))
            })
            .expect("the first row is mounted");
        let cell = cell_in(rt, &row.path, "group").expect("the row's Group cell");
        (header.rect[0], cell.rect[0])
    };
    let before = group_x(&h.rt);
    assert!(
        (before.0 - before.1).abs() <= 0.5,
        "at rest the header and the cell share an x: {before:?}"
    );

    h.rt.update(|_, tx| tx.scroll_to_instant("viewport", 240.0, 0.0));
    h.rt.frame(1.0 / 60.0);
    settle(&mut h.rt, 120);
    let after = group_x(&h.rt);
    let (header_moved, cell_moved) = (before.0 - after.0, before.1 - after.1);
    assert!(
        (header_moved - 240.0).abs() <= 1.0,
        "header moved by the 240pt horizontal scroll: {header_moved:.1}"
    );
    assert!(
        (header_moved - cell_moved).abs() <= 0.5,
        "header moved {header_moved:.1} and cell moved {cell_moved:.1}: they stay aligned"
    );
    assert!(
        (after.0 - after.1).abs() <= 0.5,
        "and still share an x afterwards: {after:?}"
    );
    // The frozen lead never moves with the scroll.
    let lead_header =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "columnheader" && !e.exiting && e.key.as_deref() == Some("lead"))
            .expect("the lead header");
    assert!(
        lead_header.rect[0] >= 0.0,
        "the frozen lead stays at the viewport's left edge: {:.1}",
        lead_header.rect[0]
    );
}

#[test]
fn long_text_truncates_in_name_and_never_widens_the_column() {
    let mut h = Harness::new(library());
    h.load();
    let long =
        "Frankfurt relay, primary uplink, with failover to Amsterdam and back again ".repeat(4);
    h.rt.update(|app, _| {
        if let Some(row) = app.rows.first_mut() {
            row.name = long.clone();
        }
        app.sync();
    });
    h.frame();
    let before = header_width(&h.rt, "name");
    let row_path =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "row" && e.key.as_deref().is_some_and(|k| k.starts_with("row-")))
            .expect("a row")
            .path;
    let cell = cell_in(&h.rt, &row_path, "name").expect("a Name cell");
    let text = text_under(&h.rt, &cell.path).expect("the name text");
    assert!(text.truncate, "Name truncates");
    assert!(text.text_cut, "the long name is cut short with an ellipsis");
    assert!(
        text.text
            .as_deref()
            .is_some_and(|t| t.starts_with("Frankfurt relay")),
        "and still carries the whole name for its tooltip"
    );
    assert_eq!(
        header_width(&h.rt, "name"),
        before,
        "and the column did not widen"
    );
    assert!(!h.rt.state.layout.is_custom(ColumnId::Name));
}

/// The lead mark of `id`'s row, as the tree reports it: the `img` keyed
/// `mark` that the kit nests inside the `lead` cell.
fn lead_element(rt: &Runtime<App>, id: &str) -> rune::runtime::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("mark") && e.path.contains(&format!("/row-{id}/lead/")))
        .unwrap_or_else(|| panic!("row {id} has a lead mark"))
}

/// The `lead` cell itself, which the kit sizes to the gutter.
fn lead_cell(rt: &Runtime<App>, id: &str) -> rune::runtime::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| {
            e.role == "gridcell"
                && e.key.as_deref() == Some("lead")
                && e.path.contains(&format!("/row-{id}/"))
        })
        .unwrap_or_else(|| panic!("row {id} has a lead cell"))
}

#[test]
fn the_lead_marks_running_and_stopped() {
    let mut h = Harness::new(library());
    h.load();
    let alpha = h.row("Alpha");
    let beta = h.row("Beta");
    assert_eq!(lead_label(&h.rt, &alpha.id).as_deref(), Some("Stopped"));

    h.click(&format!("row-{}", alpha.id));
    h.click("start-stop");
    h.run_jobs();

    let running = lead_element(&h.rt, &alpha.id);
    assert_eq!(running.label.as_deref(), Some("Serving"));
    assert_eq!(lead_label(&h.rt, &beta.id).as_deref(), Some("Stopped"));
    for id in [&alpha.id, &beta.id] {
        assert!(
            !lead_element(&h.rt, id).focusable,
            "the lead of row {id} is not focusable"
        );
    }
    // Every mark is built the same way, so the first one answers for all: a
    // mark has no click action (the kit's cells offer scroll-into-view, which
    // is navigation, not a press).
    let mark_node = a11y_node(&h.rt, "mark");
    assert!(mark_node.contains("\"role\":\"image\""), "{mark_node}");
    assert!(!mark_node.contains("\"click\""), "{mark_node}");
}

/// New: a stopped row's mark is a hollow ring in the stopped stroke tone,
/// not a dimmed serving dot: the dimmed green read as nothing on the dark
/// ground. A serving row's stays the full green dot.
#[test]
fn a_stopped_mark_is_a_hollow_ring_and_a_serving_one_a_full_dot() {
    let mut h = Harness::new(library());
    h.load();
    let alpha = h.row("Alpha");
    let tones = palette::tones(h.rt.state.kit_now(true).dark);
    let stopped =
        h.rt.elements()
            .into_iter()
            .find(|e| {
                e.key.as_deref() == Some("lamp-stopped")
                    && e.path.contains(&format!("/row-{}/", alpha.id))
            })
            .expect("a stopped lamp");
    assert_eq!(
        stopped.border_color,
        Some(tones.stopped_stroke),
        "the ring is the stopped stroke tone"
    );
    assert_eq!(
        stopped.fill.a, 0.0,
        "the ring is hollow: {:?}",
        stopped.fill
    );

    h.click(&format!("row-{}", alpha.id));
    h.click("start-stop");
    h.run_jobs();
    let serving =
        h.rt.elements()
            .into_iter()
            .find(|e| {
                e.key.as_deref() == Some("lamp-serving")
                    && e.path.contains(&format!("/row-{}/", alpha.id))
            })
            .expect("a serving lamp");
    assert_eq!(
        serving.fill,
        palette::serving_fill(h.rt.state.kit_now(true))
    );
    assert_eq!(serving.border_color, None, "the serving dot is solid");
}

#[test]
fn row_lead_reports_phase_without_being_clickable() {
    let mut h = Harness::new(library());
    h.load();
    let alpha = h.row("Alpha");
    let cell = lead_cell(&h.rt, &alpha.id);
    assert_eq!(
        cell.rect[2],
        mark::GUTTER,
        "the lead is exactly the gutter: the contract's 20pt, not core's 24"
    );
    let mark = lead_element(&h.rt, &alpha.id);
    assert_eq!(mark.role, "img", "a mark, not a button");
    assert_ne!(mark.role, "button");
    assert!(!mark.focusable);
    let node = a11y_node(&h.rt, "mark");
    assert!(node.contains("\"role\":\"image\""), "{node}");
    assert!(!node.contains("\"click\""), "no click action: {node}");

    // Pressing the mark starts nothing. The row under it still takes the
    // press as its own selection, as it does on any cell: that is the kit's
    // row contract, which R2a's row clicks rely on.
    let (x, y) = (
        cell.rect[0] + cell.rect[2] / 2.0,
        cell.rect[1] + cell.rect[3] / 2.0,
    );
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert!(
        h.jobs.try_recv().is_err(),
        "a press on the lead starts nothing"
    );
    assert_eq!(
        lead_label(&h.rt, &alpha.id).as_deref(),
        Some("Stopped"),
        "and the phase is unchanged"
    );
}

#[test]
fn a_loopback_endpoint_renders_whole() {
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    for (name, bind, port) in [("v4", "127.0.0.1", "10801"), ("v6", "::1", "10801")] {
        store
            .add(NewConfig {
                name: name.to_owned(),
                protocol: "shadowsocks".to_owned(),
                params: Secret::new(SS_PARAMS),
                group: String::new(),
                bind_ip: bind.to_owned(),
                port: port.to_owned(),
            })
            .expect("the row adds");
    }
    let mut h = Harness::new(store);
    h.load();
    let rows = h.rt.state.rows.clone();
    assert_eq!(rows.len(), 2);
    let mut texts = Vec::new();
    for row in &rows {
        let row_path =
            h.rt.elements()
                .into_iter()
                .find(|e| e.role == "row" && e.key.as_deref() == Some(&format!("row-{}", row.id)))
                .unwrap_or_else(|| panic!("row {} is in the tree", row.id))
                .path;
        let cell = cell_in(&h.rt, &row_path, "endpoint")
            .unwrap_or_else(|| panic!("row {} has an Endpoint cell", row.id));
        // The chip shows the host-first endpoint without truncation.
        let text = text_keyed_under(&h.rt, &cell.path, "address").expect("the endpoint address");
        assert!(
            !text.text_cut,
            "row {} endpoint {:?} is cut short",
            row.id, text.text
        );
        texts.push(text.text.clone().unwrap_or_default());
    }
    assert_eq!(texts, ["127.0.0.1:10801", "[::1]:10801"]);
}

fn rows_reply_with(rows: Vec<ProxyConfig>, now: i64, error: Option<String>) -> RowsReply {
    RowsReply {
        rows,
        running: HashSet::new(),
        layout: ColumnLayout::default(),
        panes: PaneLayout::default(),
        group_counts: Vec::new(),
        groups: Vec::new(),
        traffic: HashMap::new(),
        health: HashMap::new(),
        history: HashMap::new(),
        logs: HashMap::new(),
        presets: Vec::new(),
        global_preset_id: GLOBAL_PRESET_BYPASS_LAN_ID.to_owned(),
        rule_sets: Vec::new(),
        settings: Settings::default(),
        now,
        error,
        restored: None,
        unclean_exit_snapshot: None,
        upgrade_removed_rows: None,
    }
}

fn first_run_built(rt: &Runtime<App>) -> bool {
    rt.elements()
        .iter()
        .any(|e| e.key.as_deref() == Some("first-run-plate") && !e.exiting)
}

#[test]
fn a_failed_library_load_never_paints_the_first_run_plate() {
    let mut h = Harness::new(library());
    let failed = rows_reply_with(Vec::new(), 1_700_000_000, Some("db corrupt".to_owned()));
    h.rt.update_if(|app, tx| apply(app, tx, Msg::Rows(Box::new(failed))));
    h.frame();

    assert!(
        !first_run_built(&h.rt),
        "a broken library must never paint the first-run plate"
    );
    assert!(
        !h.rt
            .elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("start-all") && !e.exiting),
        "Start all is omitted when the library failed to load"
    );
    let status = status_text(&h.rt);
    assert!(
        status.contains("db corrupt"),
        "status strip surfaces the store error: {status:?}"
    );
    // Calling Start all directly still sends nothing and never claims an empty library.
    h.rt.update(|app, _| app.all(BatchVerb::Start));
    assert!(
        h.jobs.try_recv().is_err(),
        "Start all sends no batch when no rows loaded"
    );
    assert!(
        h.rt.state.batch.is_none(),
        "no batch result claims Started 0"
    );
}

#[test]
fn a_late_success_after_a_failed_load_repaints_normally() {
    let mut h = Harness::new(library());
    let failed = rows_reply_with(Vec::new(), 1_700_000_000, Some("db corrupt".to_owned()));
    h.rt.update_if(|app, tx| apply(app, tx, Msg::Rows(Box::new(failed))));
    h.frame();
    assert!(!first_run_built(&h.rt));

    let good = library();
    let rows = good.list().expect("rows");
    let ok = rows_reply_with(rows, 1_700_000_005, None);
    h.rt.update_if(|app, tx| apply(app, tx, Msg::Rows(Box::new(ok))));
    h.frame();

    assert!(!first_run_built(&h.rt), "table replaced the blank state");
    let visible_rows = h
        .rt
        .elements()
        .into_iter()
        .filter(|e| {
            e.role == "row" && !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("row-"))
        })
        .count();
    assert_eq!(visible_rows, 4, "all loaded rows repaint");
}

#[test]
fn reload_before_root_defers_the_store_error() {
    // A failed load that arrives before any successful load keeps `rows` empty
    // and `load_failed == true`: no plate, error held in notice, ready to clear
    // once a later load succeeds.
    let mut h = Harness::new(library());
    let failed = rows_reply_with(Vec::new(), 1_700_000_000, Some("disk I/O error".to_owned()));
    h.rt.update_if(|app, tx| apply(app, tx, Msg::Rows(Box::new(failed))));
    h.frame();

    assert!(h.rt.state.load_failed);
    assert!(h.rt.state.rows.is_empty());
    assert!(!first_run_built(&h.rt));
    assert!(status_text(&h.rt).contains("disk I/O error"));
}

#[test]
fn reload_after_root_delivers_the_store_error_in_the_same_turn() {
    // First load succeeds and paints the library; a subsequent failed reload
    // keeps the prior rows visible and surfaces the error in the same turn.
    let mut h = Harness::new(library());
    h.load();
    assert_eq!(h.rt.state.rows.len(), 4);
    assert!(!first_run_built(&h.rt));

    let failed = rows_reply_with(
        Vec::new(),
        1_700_000_010,
        Some("database is locked".to_owned()),
    );
    h.rt.update_if(|app, tx| apply(app, tx, Msg::Rows(Box::new(failed))));
    h.frame();

    assert!(h.rt.state.load_failed);
    assert_eq!(h.rt.state.rows.len(), 4, "existing rows are preserved");
    assert!(!first_run_built(&h.rt));
    assert!(
        status_text(&h.rt).contains("database is locked"),
        "error surfaces in the same turn: {:?}",
        status_text(&h.rt)
    );
}

// --- The folder's standing banner -------------------------------------------

/// Turns the harness's store query-only, the one refusal a store cannot
/// talk its way out of: every write answers an error, every read stands.
fn refuse_writes(h: &mut Harness) {
    h.worker
        .library
        .as_mut()
        .expect("the library is open")
        .as_mut()
        .expect("the store opens")
        .set_query_only_for_test()
        .expect("the store turns read-only");
}

/// The banner's words, as the tree shows them this frame.
fn banner_words(rt: &Runtime<App>) -> String {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.contains("banner"))
        .filter_map(|e| e.text)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Old `t08_refused_write_raises_the_banner_naming_the_folder`: one standing
/// banner of 36pt when the data folder refuses a write, naming the folder —
/// here, the geometry save, the one write every launch makes. A later
/// successful write clears it.
#[test]
fn t08_refused_write_raises_the_banner_naming_the_folder() {
    let mut h = Harness::new(library());
    h.load();
    refuse_writes(&mut h);
    h.rt.update_if(|app, tx| {
        apply(
            app,
            tx,
            Msg::GeometrySaved {
                error: Some("attempt to write a readonly database".to_owned()),
            },
        )
    });
    h.frame();
    let words = banner_words(&h.rt);
    assert!(
        words.contains("data folder"),
        "the banner names the folder: {words}"
    );
    settle(&mut h.rt, 120);
    let banner =
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("banner") && !e.exiting)
            .expect("the banner stands");
    assert_eq!(
        banner.rect[3],
        shell::BANNER,
        "the banner stands at its 36pt height"
    );
    // A later successful write clears it: the folder writes again.
    h.rt.update_if(|app, tx| apply(app, tx, Msg::GeometrySaved { error: None }));
    h.frame();
    assert_eq!(
        banner_words(&h.rt),
        "",
        "a landed write takes the banner down"
    );
}

/// Old `t08_writable_folder_shows_no_banner`: a folder that writes raises
/// nothing. The whole load, and a settled save behind it, leave the banner
/// slot empty.
#[test]
fn t08_writable_folder_shows_no_banner() {
    let mut h = Harness::new(library());
    h.load();
    assert_eq!(banner_words(&h.rt), "", "a healthy folder is quiet");
    h.rt.update_if(|app, tx| {
        apply(
            app,
            tx,
            Msg::PanesSaved {
                error: Some("attempt to write a readonly database".to_owned()),
            },
        )
    });
    h.frame();
    assert!(
        !banner_words(&h.rt).is_empty(),
        "the panes refusal still stands its banner"
    );
    h.rt.update_if(|app, tx| apply(app, tx, Msg::PanesSaved { error: None }));
    h.frame();
    assert_eq!(banner_words(&h.rt), "", "and its success clears it");
}

/// Old `t08_failed_save_raises_the_banner_instead_of_a_toast`: a refused row
/// save raises the folder's banner; the dialog's field still names the
/// failure where the user is looking. Pinned as the code stands: the field
/// message is the dialog's own words, and the banner is additive — no toast
/// fires on this path.
#[test]
fn t08_failed_save_raises_the_banner_instead_of_a_toast() {
    let mut h = Harness::new(library());
    h.load();
    let tokyo = h.row("Alpha");
    h.rt.update(|app, tx| app.open_editor_for(&tokyo.id, forms::EditorKind::Config, tx));
    h.frame();
    refuse_writes(&mut h);
    h.rt.update_if(|app, tx| {
        apply(
            app,
            tx,
            Msg::Updated {
                id: tokyo.id.clone(),
                result: Err(StoreError::Schema(
                    "attempt to write a readonly database".to_owned(),
                )),
                restart: Restart::NotServing,
            },
        )
    });
    h.frame();
    let words = banner_words(&h.rt);
    assert!(
        words.contains("data folder"),
        "the save's refusal raises the folder's banner: {words}"
    );
    assert!(
        h.rt.state
            .form
            .commit_error
            .as_ref()
            .is_some_and(|error| error.message.contains("was not saved")),
        "the dialog's field still names the failure"
    );
    assert!(
        h.rt.state.toasts.is_empty(),
        "no toast rides the refused save"
    );
}

/// The window icon `build.rs` embeds (`write_version_resource`) is a real
/// ICO file: the magic `00 00 01 00` first, and enough bytes to carry
/// images. A corrupt or empty asset would link into the exe unnoticed.
#[test]
fn exe_icon_asset_is_valid_ico() {
    // build.rs reads the asset from the bin crate's manifest dir; the test
    // walks the same path from crates/ui.
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/icon.ico");
    let bytes = std::fs::read(path).expect("the icon asset reads");
    assert!(
        bytes.len() > 1024,
        "the asset carries real images, {} bytes",
        bytes.len()
    );
    assert_eq!(
        &bytes[..4],
        &[0x00, 0x00, 0x01, 0x00],
        "the file starts with the ICO magic"
    );
}

/// Linux and macOS take the icon as image bytes (`main.rs`, `set_app_icon`)
/// instead of a Windows resource, and that is the 256 px frame of the ICO as
/// a PNG. Pinned as bytes of the ICO: a redrawn or replaced PNG would show a
/// different mark on those platforms than Windows shows.
#[test]
fn window_icon_png_is_the_icos_largest_frame() {
    let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
    let ico = std::fs::read(format!("{assets}/icon.ico")).expect("the ICO reads");
    let png = std::fs::read(format!("{assets}/icon.png")).expect("the PNG reads");
    assert_eq!(
        &png[..8],
        &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A],
        "the file starts with the PNG signature"
    );
    // The ICO directory's first entry is the largest frame. A width or
    // height byte of 0 means 256; the byte count and offset are little-endian.
    assert_eq!(ico[6], 0, "first frame is 256 px wide");
    let size = u32::from_le_bytes([ico[14], ico[15], ico[16], ico[17]]) as usize;
    let offset = u32::from_le_bytes([ico[18], ico[19], ico[20], ico[21]]) as usize;
    assert_eq!(png.len(), size, "the PNG is exactly that frame");
    assert_eq!(
        &ico[offset..offset + size],
        &png[..],
        "the PNG is the ICO's own bytes, not a second copy of the mark"
    );
}

#[path = "tests_batch.rs"]
mod batch_tests;

#[path = "tests_row.rs"]
mod row_tests;

#[path = "tests_shell.rs"]
mod shell_tests;

#[path = "tests_filters.rs"]
mod filter_tests;

#[path = "tests_inspector.rs"]
mod inspector_tests;

#[path = "tests_engine.rs"]
mod engine_tests;

#[path = "tests_dialog.rs"]
mod dialog_tests;

#[path = "tests_import.rs"]
mod import_tests;

#[path = "tests_preset.rs"]
mod preset_tests;

#[path = "tests_settings.rs"]
mod settings_tests;

#[path = "tests_lifetime.rs"]
mod lifetime_tests;

#[path = "tests_fuzz.rs"]
mod fuzz_tests;
