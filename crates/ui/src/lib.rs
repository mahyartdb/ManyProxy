//! ManyProxy's Rune interface: the library list, its selection, and Start and
//! Stop against the real engine.
//!
//! One dedicated thread owns the engine and touches the database, because
//! `EngineController` is not `Send` and the frame loop must not block.

mod columns;
mod palette;
mod sheet;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Sender};
use std::sync::OnceLock;

#[cfg(not(test))]
use manyproxy_core::production_startup_reap;
use manyproxy_core::{
    requires_lan_confirm, ColumnId, ColumnLayout, EngineController, ProxyConfig, RowMetrics,
    RowPhase, Secret, Store,
};
use rune::{col, el, row, text, AppSpec, Cx, El, Tx};
use rune_kit::{
    root, Button, ButtonVariant, Cell, Kit, Sidebar, SidebarSection, SortDir, Table, TableColumn,
    TableState,
};

/// The lead gutter's column id. Not a `ColumnId`: the gutter is not the
/// user's to hide, move or resize, so the layout never lists it.
const LEAD: &str = "lead";

/// The longest direction marker a sorted header shows, so a fitted column
/// never truncates its own name when it is the sort column.
const SORT_MARKER: &str = "\u{25be}";

/// The breathing room a fitted column keeps beyond its widest text: the kit's
/// cell padding both sides, plus the header's sort glyph.
const FIT_CHROME: f32 = 34.0;

/// A message for the status line, and how it should read.
enum Notice {
    Info(String),
    Error(String),
}

/// What the worker runs, one job at a time.
enum Job {
    Load,
    Start {
        config: ProxyConfig,
        generation: u64,
    },
    Stop {
        id: String,
        generation: u64,
    },
    SaveLayout {
        layout: ColumnLayout,
    },
}

/// A worker's reply; applied on the UI thread by [`apply`].
enum Msg {
    Rows {
        rows: Vec<ProxyConfig>,
        running: HashSet<String>,
        layout: ColumnLayout,
        error: Option<String>,
    },
    Started {
        id: String,
        generation: u64,
        result: Result<(), String>,
        running: bool,
    },
    Stopped {
        id: String,
        generation: u64,
        running: bool,
        error: Option<String>,
    },
    LayoutSaved {
        error: Option<String>,
    },
}

/// The engine and the library, reachable only from the worker thread.
struct Worker {
    engine: EngineController,
    /// Opened on the first read, so a headless run never creates the database.
    library: Option<Result<Store, String>>,
    #[cfg(not(test))]
    reaped: bool,
}

impl Worker {
    fn new(engine: EngineController) -> Worker {
        Worker {
            engine,
            library: None,
            #[cfg(not(test))]
            reaped: false,
        }
    }

    fn exec(&mut self, job: Job) -> Msg {
        match job {
            Job::Load => self.rows(),
            Job::Start { config, generation } => {
                let result = self
                    .engine
                    .start_one_confirmed(&config)
                    .map_err(|error| error.to_string());
                Msg::Started {
                    running: self.engine.is_running(&config.id),
                    id: config.id,
                    generation,
                    result,
                }
            }
            Job::Stop { id, generation } => {
                let (_, error) = self.engine.stop_one_result(&id);
                Msg::Stopped {
                    running: self.engine.is_running(&id),
                    id,
                    generation,
                    error: error.map(|error| error.to_string()),
                }
            }
            Job::SaveLayout { layout } => {
                let saved = self
                    .library
                    .get_or_insert_with(|| {
                        Store::open_file(&Store::default_path()).map_err(|error| error.to_string())
                    })
                    .as_mut()
                    .map_err(|error| error.clone())
                    .and_then(|store| {
                        store
                            .set_library_column_layout(layout)
                            .map_err(|error| error.to_string())
                    });
                Msg::LayoutSaved { error: saved.err() }
            }
        }
    }

    fn rows(&mut self) -> Msg {
        let listed = self
            .library
            .get_or_insert_with(|| {
                Store::open_file(&Store::default_path()).map_err(|error| error.to_string())
            })
            .as_mut()
            .map_err(|error| error.clone())
            .and_then(|store| {
                let layout = store.library_column_layout();
                store
                    .list()
                    .map(|rows| (rows, layout))
                    .map_err(|error| error.to_string())
            });
        match listed {
            Ok((rows, layout)) => {
                // The sweep shells out to netstat; the test suite proves nothing
                // by reaping the runner's process table.
                #[cfg(not(test))]
                if !self.reaped {
                    self.reaped = true;
                    let ports: Vec<u16> = rows.iter().map(|row| row.port).collect();
                    production_startup_reap(&ports);
                }
                let running = rows
                    .iter()
                    .filter(|row| self.engine.is_running(&row.id))
                    .map(|row| row.id.clone())
                    .collect();
                Msg::Rows {
                    rows,
                    running,
                    layout,
                    error: None,
                }
            }
            Err(error) => Msg::Rows {
                rows: Vec::new(),
                running: HashSet::new(),
                layout: ColumnLayout::default(),
                error: Some(error),
            },
        }
    }
}

/// The window's state: the library as last read, and what the engine said last.
pub struct App {
    rows: Vec<ProxyConfig>,
    running: HashSet<String>,
    selected: Option<String>,
    table: TableState,
    /// The one column layout: order, visibility and widths. Everything the
    /// table shows about its columns is derived from this on every view.
    layout: ColumnLayout,
    /// Row ids in the order the table shows them: the store's order, sorted by
    /// the header's sort. Rebuilt by [`App::sync`] whenever rows or sort change.
    sorted: Vec<String>,
    /// The column whose header last sorted descending, so the next click on
    /// it can clear the sort instead of restarting the kit's flip.
    sort_descending_on: Option<ColumnId>,
    /// The Columns sheet is open.
    sheet: bool,
    notice: Option<Notice>,
    confirm: Option<ProxyConfig>,
    /// Latest request generation per row id. A reply carries the generation it
    /// was sent with, and an older one loses: Start then Stop must end Stopped.
    fence: HashMap<String, u64>,
    jobs: Sender<Job>,
}

impl App {
    fn new(jobs: Sender<Job>) -> App {
        App {
            rows: Vec::new(),
            running: HashSet::new(),
            selected: None,
            table: TableState::new(),
            layout: ColumnLayout::default(),
            sorted: Vec::new(),
            sort_descending_on: None,
            sheet: false,
            notice: None,
            confirm: None,
            fence: HashMap::new(),
            jobs,
        }
    }

    fn load(&mut self) {
        self.send(Job::Load);
    }

    /// Re-derives what the table reads from state: the kit's column order and
    /// visibility from the layout, and the shown row order from the sort. Runs
    /// after every change to rows, sort or layout, never per cell.
    fn sync(&mut self) {
        columns::reconcile(&mut self.table, &self.layout);
        let mut sorted = self.rows.clone();
        if let Some((column, direction)) = self.table.sort() {
            if let Some(column) = ColumnId::from_id(column) {
                columns::sort_rows(&mut sorted, column, direction);
            }
        }
        self.sorted = sorted.into_iter().map(|row| row.id).collect();
    }

    /// The row with `id`, if it is still in the library.
    fn row(&self, id: &str) -> Option<&ProxyConfig> {
        self.rows.iter().find(|row| row.id == id)
    }

    /// Row `i` as the table shows it: the `i`-th in sorted order.
    fn shown(&self, i: usize) -> Option<&ProxyConfig> {
        self.row(self.sorted.get(i)?)
    }

    /// Applies `edit` to the layout and saves the result. Every sheet verb and
    /// every finished drag goes through here, so nothing reaches the store
    /// without first changing the one layout.
    fn edit_layout(&mut self, edit: impl FnOnce(&mut ColumnLayout)) {
        self.commit_dragged_widths();
        edit(&mut self.layout);
        self.sync();
        self.send(Job::SaveLayout {
            layout: self.layout,
        });
    }

    /// Folds the width a finished resize drag left in the kit's state into the
    /// layout, and saves it.
    ///
    /// Missing kit feature: `TableState` has no resize-ended hook and no public
    /// "resizing" predicate, `Tx` does not say whether the pointer is held, and
    /// an ancestor's `on_drag` never hears a child handle's drag. So the commit
    /// runs from the first app-owned handler after the release: a header click,
    /// a row press, Start or Stop, or a sheet verb. It never runs per drag pixel.
    fn commit_dragged_widths(&mut self) {
        let dragged = columns::dragged_widths(&self.table, &self.layout);
        if dragged.is_empty() {
            return;
        }
        for (column, width) in dragged {
            match width {
                Some(width) => self.layout.set_width(column, width),
                None => self.layout.reset_width(column),
            }
        }
        self.sync();
        self.send(Job::SaveLayout {
            layout: self.layout,
        });
    }

    /// A header click: the kit has already flipped its sort. Ascending, then
    /// descending, then clear: the kit answers a third click on the same
    /// column with Ascending again, so the app remembers the descending sort
    /// and turns that flip into a clear.
    fn sort(&mut self, column: Option<ColumnId>, direction: SortDir) {
        let Some(column) = column else {
            return;
        };
        self.commit_dragged_widths();
        if direction == SortDir::Ascending && self.sort_descending_on == Some(column) {
            self.table.clear_sort();
            self.sort_descending_on = None;
        } else {
            self.sort_descending_on = (direction == SortDir::Descending).then_some(column);
        }
        self.sync();
    }

    fn set_column_visible(&mut self, column: ColumnId, visible: bool) {
        self.edit_layout(|layout| {
            layout.set_hidden(column, !visible);
        });
    }

    fn move_column(&mut self, column: ColumnId, up: bool) {
        self.edit_layout(|layout| {
            let order = *layout.order();
            let Some(index) = order.iter().position(|candidate| *candidate == column) else {
                return;
            };
            if up {
                if index > 0 {
                    layout.move_column(column, order[index - 1], false);
                }
            } else if let Some(next) = order.get(index + 1) {
                layout.move_column(column, *next, true);
            }
        });
    }

    fn reset_columns(&mut self, verb: fn(&mut ColumnLayout)) {
        self.edit_layout(verb);
    }

    /// Sizes `column` to its widest cell plus the header, as the sheet's Fit
    /// button and a double-click on a header edge ask. Name stops flexing the
    /// moment it has a width, which is the signed behaviour.
    fn fit_column(&mut self, column: ColumnId) {
        let kit = kit(true);
        let header = format!("{}{}", column.label(), SORT_MARKER);
        let mut widest = rune::text::advance(&header, kit.ty.text_small_medium);
        for row in &self.rows {
            widest = widest.max(columns::measure(row, column, kit));
        }
        let measured = widest + FIT_CHROME;
        self.edit_layout(|layout| layout.fit(column, measured));
    }

    fn send(&mut self, job: Job) {
        if self.jobs.send(job).is_err() {
            self.notice = Some(Notice::Error(
                "The engine stopped accepting work; restart ManyProxy.".to_owned(),
            ));
        }
    }

    /// Start or stop the selected row; a non-loopback bind asks first.
    fn primary(&mut self) {
        self.commit_dragged_widths();
        let Some(id) = self.selected.clone() else {
            return;
        };
        let Some(config) = self.row(&id).cloned() else {
            return;
        };
        if self.running.contains(&id) {
            self.stop(&id);
        } else if requires_lan_confirm(&config.bind_ip) {
            self.confirm = Some(config);
        } else {
            self.start(config);
        }
    }

    fn start(&mut self, config: ProxyConfig) {
        let generation = self.next_generation(&config.id);
        // `start_one` is `#[cfg(any(test, feature = "test-support"))]` in core;
        // the interface always takes the confirmed entry point.
        self.send(Job::Start { config, generation });
    }

    fn stop(&mut self, id: &str) {
        let generation = self.next_generation(id);
        self.send(Job::Stop {
            id: id.to_owned(),
            generation,
        });
    }

    fn next_generation(&mut self, id: &str) -> u64 {
        let generation = self.fence.entry(id.to_owned()).or_default();
        *generation += 1;
        *generation
    }
}

/// Runs the engine off the UI thread and posts each reply back with `deliver`.
fn spawn_worker(deliver: impl Fn(Msg) + Send + 'static) -> Sender<Job> {
    let (jobs, queue) = mpsc::channel::<Job>();
    std::thread::spawn(move || {
        let mut worker = Worker::new(EngineController::production());
        while let Ok(job) = queue.recv() {
            deliver(worker.exec(job));
        }
    });
    jobs
}

pub fn run() {
    let spec = AppSpec {
        scenes: SCENES,
        ..AppSpec::new("ManyProxy", (1100.0, 720.0), || unreachable!(), view)
    };
    let app = rune::App::new(spec);
    let handle = app.handle();
    let jobs = {
        let handle = handle.clone();
        spawn_worker(move |msg| {
            handle.update_if(move |app, tx| apply(app, tx, msg));
        })
    };
    // Headless scenes skip `on_ready`; the load must start from it, not `init`,
    // so a scene keeps the rows it seeded.
    app.init(move || App::new(jobs))
        .on_ready(move |_| handle.update(|app, _| app.load()))
        .run();
}

type Scene = (&'static str, fn(&mut App));

pub const SCENES: &[Scene] = &[
    ("running", scene_running),
    ("empty", scene_empty),
    ("one", scene_one),
    ("many", scene_many),
    ("long-text", scene_long_text),
    ("lan-confirm", scene_lan_confirm),
    ("columns", scene_columns),
    ("column-sheet", scene_column_sheet),
];

fn demo(id: String, name: String, bind: &str, port: u16) -> ProxyConfig {
    ProxyConfig {
        id,
        name,
        protocol: "shadowsocks".to_owned(),
        params: Secret::default(),
        group: "default".to_owned(),
        enabled: true,
        bind_ip: bind.to_owned(),
        port,
        subscription_id: None,
        identity_key: None,
        preset_id: None,
    }
}

/// Replaces the library and re-derives what the table reads from it.
fn seed(app: &mut App, rows: Vec<ProxyConfig>) {
    app.rows = rows;
    app.sync();
}

const DEMO_NAMES: [&str; 6] = [
    "Amsterdam edge",
    "Frankfurt relay",
    "London gateway",
    "New York primary",
    "Singapore relay",
    "Tokyo edge",
];

fn scene_running(app: &mut App) {
    seed(
        app,
        DEMO_NAMES
            .iter()
            .enumerate()
            .map(|(i, name)| {
                demo(
                    (i + 1).to_string(),
                    (*name).to_owned(),
                    "127.0.0.1",
                    10801 + i as u16,
                )
            })
            .collect(),
    );
    app.running = app
        .rows
        .iter()
        .step_by(2)
        .map(|row| row.id.clone())
        .collect();
}

fn scene_empty(app: &mut App) {
    seed(app, Vec::new());
    app.running.clear();
    app.selected = None;
    app.table.clear_selection();
}

fn scene_one(app: &mut App) {
    seed(
        app,
        vec![demo(
            "1".to_owned(),
            "Amsterdam edge".to_owned(),
            "127.0.0.1",
            10801,
        )],
    );
    app.running.clear();
    app.selected = None;
    app.table.clear_selection();
}

fn scene_many(app: &mut App) {
    seed(
        app,
        (1..=200)
            .map(|i| {
                demo(
                    format!("cfg-{i:03}"),
                    format!("Configuration {i:03}"),
                    "127.0.0.1",
                    10801 + (i % 199) as u16,
                )
            })
            .collect(),
    );
    app.running = (1..=200)
        .filter(|i| i % 2 == 0)
        .map(|i| format!("cfg-{i:03}"))
        .collect();
    app.selected = None;
    app.table = TableState::new();
    app.sync();
}

fn scene_long_text(app: &mut App) {
    scene_running(app);
    let mut name =
        "Frankfurt relay, primary uplink, with failover to Amsterdam and back again ".repeat(4);
    name.truncate(200);
    if let Some(row) = app.rows.first_mut() {
        row.name = name;
    }
    app.sync();
}

fn scene_lan_confirm(app: &mut App) {
    seed(
        app,
        vec![
            demo(
                "1".to_owned(),
                "Amsterdam edge".to_owned(),
                "0.0.0.0",
                10801,
            ),
            demo(
                "2".to_owned(),
                "Frankfurt relay".to_owned(),
                "127.0.0.1",
                10802,
            ),
        ],
    );
    app.running.clear();
    app.confirm = app.rows.first().cloned();
}

/// All seven columns, three rows with varied names, groups and protocols, one
/// long name that truncates in Name.
fn scene_columns(app: &mut App) {
    let mut rows = vec![
        demo(
            "1".to_owned(),
            "Amsterdam edge".to_owned(),
            "127.0.0.1",
            10801,
        ),
        demo(
            "2".to_owned(),
            "Frankfurt relay, primary uplink, with failover to Amsterdam and back again".to_owned(),
            "0.0.0.0",
            10802,
        ),
        demo("3".to_owned(), "Tokyo edge".to_owned(), "127.0.0.1", 10803),
    ];
    rows[0].protocol = "vless".to_owned();
    rows[0].group = "work".to_owned();
    rows[1].protocol = "trojan".to_owned();
    rows[1].group = "personal".to_owned();
    rows[2].protocol = "shadowsocks".to_owned();
    rows[2].group = "work".to_owned();
    seed(app, rows);
    app.running.clear();
    let mut layout = ColumnLayout::default();
    for column in [ColumnId::Protocol, ColumnId::Upstream, ColumnId::Traffic] {
        layout.set_hidden(column, false);
    }
    app.layout = layout;
    app.sync();
}

/// The Columns sheet over the `columns` scene.
fn scene_column_sheet(app: &mut App) {
    scene_columns(app);
    app.sheet = true;
}

fn kit(dark: bool) -> &'static Kit {
    static DARK: OnceLock<Kit> = OnceLock::new();
    static LIGHT: OnceLock<Kit> = OnceLock::new();
    if dark {
        DARK.get_or_init(|| Kit::from_palette(palette::dark()))
    } else {
        LIGHT.get_or_init(|| Kit::from_palette(palette::light()))
    }
}

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let kit = kit(cx.system_dark());
    let mut overlays: Vec<El> = Vec::new();

    let selected = app.selected.as_deref().and_then(|id| app.row(id));
    let (status, status_color) = match &app.notice {
        Some(Notice::Info(text)) => (text.clone(), kit.c.text_muted),
        Some(Notice::Error(text)) => (text.clone(), kit.c.danger.fg),
        None => (selection_text(app), kit.c.text_muted),
    };
    let action = if selected.is_some_and(|row| app.running.contains(&row.id)) {
        "Stop"
    } else {
        "Start"
    };

    let mut main = col()
        .key("main")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_w(0.0)
        .gap(12.0)
        .px(20.0)
        .py(16.0)
        .child(
            row()
                .key("title-row")
                .w_full()
                .center_y()
                .child(
                    text("Configurations")
                        .font(kit.ty.ui_medium)
                        .color(kit.c.text_base)
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    Button::new("Columns")
                        .variant(ButtonVariant::Ghost)
                        .expanded(app.sheet)
                        .on_press(|app: &mut App| {
                            app.commit_dragged_widths();
                            app.sheet = true;
                        })
                        .build(kit)
                        .key("columns-action"),
                ),
        )
        .child(table(app, kit));
    if app.rows.is_empty() {
        main = main.child(
            text("No configurations yet")
                .key("empty")
                .font(kit.ty.ui)
                .color(kit.c.text_muted),
        );
    }
    main = main.child(
        row()
            .key("controls")
            .w_full()
            .gap(12.0)
            .center_y()
            .child(
                text(status.clone())
                    .key("status-line")
                    .role("status")
                    .label(status)
                    .font(kit.ty.ui)
                    .color(status_color)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
            .child(
                Button::new(action)
                    .on_press(|app: &mut App| app.primary())
                    .build(kit)
                    .key("start-stop"),
            ),
    );

    sheet::overlays(app, kit, &mut overlays);

    let sidebar = Sidebar::new()
        .section(SidebarSection::new("Library").count(app.rows.len()))
        .build(kit);
    let body = row()
        .w_full()
        .h_full()
        .fill(kit.c.page)
        .child(
            col()
                .key("nav")
                .w(240.0)
                .h_full()
                .fill(kit.c.bg_base)
                .child(sidebar),
        )
        .child(
            el().key("nav-edge")
                .w(1.0)
                .h_full()
                .fill(kit.c.border_base)
                .a11y_hidden(),
        )
        .child(main);
    root(body, overlays)
}

fn selection_text(app: &App) -> String {
    match app.selected.as_deref().and_then(|id| app.row(id)) {
        Some(row) => format!(
            "{} · {}",
            row.name,
            if app.running.contains(&row.id) {
                "Running"
            } else {
                "Stopped"
            }
        ),
        None => "No configuration selected".to_owned(),
    }
}

/// The one place a worker reply changes `App`; the window and the tests share it.
fn apply(app: &mut App, _tx: &mut Tx, msg: Msg) -> bool {
    match msg {
        Msg::Rows {
            rows,
            running,
            layout,
            error,
        } => {
            app.rows = rows;
            app.running = running;
            app.layout = layout;
            app.sync();
            if let Some(error) = error {
                app.notice = Some(Notice::Error(format!(
                    "Could not read the library: {error}"
                )));
            }
            if app
                .selected
                .as_deref()
                .is_some_and(|id| app.row(id).is_none())
            {
                app.selected = None;
                app.table.clear_selection();
            }
            true
        }
        Msg::Started {
            id,
            generation,
            result,
            running,
        } => {
            if app.fence.get(&id) != Some(&generation) {
                return false;
            }
            let name = app
                .row(&id)
                .map_or_else(|| id.clone(), |row| row.name.clone());
            app.notice = Some(match result {
                Ok(()) => Notice::Info(format!("{name} started")),
                Err(error) => Notice::Error(format!("{name}: {error}")),
            });
            set_running(app, &id, running);
            true
        }
        Msg::Stopped {
            id,
            generation,
            running,
            error,
        } => {
            if app.fence.get(&id) != Some(&generation) {
                return false;
            }
            let name = app
                .row(&id)
                .map_or_else(|| id.clone(), |row| row.name.clone());
            app.notice = Some(match error {
                Some(error) => Notice::Error(format!("{name}: {error}")),
                None => Notice::Info(format!("{name} stopped")),
            });
            set_running(app, &id, running);
            true
        }
        Msg::LayoutSaved { error } => {
            if let Some(error) = error {
                app.notice = Some(Notice::Error(format!(
                    "Could not save the column layout: {error}"
                )));
            }
            true
        }
    }
}

fn set_running(app: &mut App, id: &str, running: bool) {
    if running {
        app.running.insert(id.to_owned());
    } else {
        app.running.remove(id);
    }
}

/// Table callbacks receive the element key, which is `row-{id}`; state tracks the domain id.
fn domain_id(key: &str) -> &str {
    key.strip_prefix("row-").unwrap_or(key)
}

fn table(app: &App, kit: &'static Kit) -> El {
    let mut table = Table::new(
        |app: &App| &app.table,
        |app: &mut App| &mut app.table,
        |app: &App| app.sorted.len(),
        |app: &App, i| Cow::Owned(format!("row-{}", app.sorted[i])),
    )
    .name("Configurations")
    .scroll_wide(true)
    .frozen_columns(1);
    // The lead gutter is a column, so header and body stay aligned under the
    // kit's own layout: fixed at core's `RowMetrics::LEAD`, never sorted or
    // dragged, titled empty. It is not in the layout; the layout's order is
    // the user's and the gutter is not the user's to move.
    table = table.column(
        TableColumn::new(LEAD, "")
            .width(RowMetrics::LEAD)
            .min(RowMetrics::LEAD)
            .max(RowMetrics::LEAD)
            .resizable(false),
    );
    for column in columns::table_columns(&app.layout) {
        table = table.column(column);
    }
    table
        .row(|_app: &App, _i, row| {
            // The trailing reserve hover actions will fill, always present so
            // adding them never shifts the grid (`RowMetrics::ACTIONS`).
            row.child(el().key("reserve").size(RowMetrics::ACTIONS, 0.0))
        })
        .cell(move |app: &App, i, column| {
            // The kit indexes rows by position; `sorted` says which row that is.
            let row = app.shown(i);
            if column == LEAD {
                return match row {
                    // Starting and Failed need facts R2a does not track yet;
                    // they arrive with the engine-status task.
                    Some(row) => columns::lead(
                        RowPhase::of(app.running.contains(&row.id), false, false),
                        kit,
                    ),
                    None => Cell::text(""),
                };
            }
            let Some(column) = ColumnId::from_id(column) else {
                return Cell::text("");
            };
            match row {
                Some(row) => columns::cell(row, column),
                None => Cell::text(""),
            }
        })
        .on_select(|app: &mut App, key, _| {
            app.commit_dragged_widths();
            app.selected = Some(domain_id(key).to_owned());
            app.notice = None;
        })
        .on_open(|app: &mut App, key, _| {
            app.selected = Some(domain_id(key).to_owned());
            app.primary();
        })
        .on_sort(|app: &mut App, column, direction, _| {
            app.sort(ColumnId::from_id(column), direction)
        })
        // No `on_reorder` either: header drag-reorder would write the kit's
        // order behind the layout's back. Order changes through the sheet.
        // No `on_column_fit`: the kit's own double-click on a header edge then
        // resets the column, which is the gesture the old table had. Fit is
        // the sheet's button.
        .build(app, kit)
        .grow(1.0)
        .min_h(0.0)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
