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
            ("custom-config", "{}")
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
        let (x, y) = self
            .rt
            .find(key)
            .unwrap_or_else(|| panic!("{key} is not built"));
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
    // `All configs` carries the library total in its detail slot (the kit's
    // `SidebarRow::detail`, an element keyed `detail` inside the row).
    let row =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "listitem" && e.key.as_deref() == Some("nav-all"))
            .expect("the nav's All configs row");
    let detail =
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("detail") && e.path.starts_with(&row.path))
            .expect("the row's detail slot");
    assert_eq!(detail.text.as_deref(), Some("4"));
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
    assert!(status.contains("outbounds"), "{status}");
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
        .filter(|e| e.role == "columnheader" && !e.exiting && e.key.as_deref() != Some("lead"))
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

/// The a11y dump of the node keyed `key`, from its opening brace to the
/// start of its `children` (the kit lists states before children).
fn a11y_node(rt: &Runtime<App>, key: &str) -> String {
    let json = a11y_json(rt);
    let at = json
        .find(&format!("\"key\":\"{key}\""))
        .unwrap_or_else(|| panic!("{key} is in the a11y tree"));
    let mut depth = 0usize;
    let start = json[..at].rfind('{').unwrap_or(0);
    let body = &json[start..];
    let mut end = body.len();
    for (i, ch) in body.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = i + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    body[..end].to_owned()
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
        // The chip's address line is the port-first endpoint, under its caption.
        let text = text_keyed_under(&h.rt, &cell.path, "address").expect("the endpoint address");
        assert!(
            !text.text_cut,
            "row {} endpoint {:?} is cut short",
            row.id, text.text
        );
        texts.push(text.text.clone().unwrap_or_default());
    }
    assert_eq!(texts, [":10801", "[::1]:10801"]);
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
