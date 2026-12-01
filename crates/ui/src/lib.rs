//! ManyProxy's Rune interface: the library list, its selection, and Start and
//! Stop against the real engine.
//!
//! One dedicated thread owns the engine and touches the database, because
//! `EngineController` is not `Send` and the frame loop must not block.

mod palette;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Sender};
use std::sync::OnceLock;

#[cfg(not(test))]
use manyproxy_core::production_startup_reap;
use manyproxy_core::{
    lan_confirm_text, requires_lan_confirm, EngineController, ProxyConfig, Secret, Store,
    LAN_CONFIRM_TITLE,
};
use rune::{col, el, row, text, AppSpec, Cx, El, Tx};
use rune_kit::{
    root, Button, ButtonVariant, Cell, Dialog, Kit, Sidebar, SidebarSection, Table, TableColumn,
    TableState,
};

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
}

/// A worker's reply; applied on the UI thread by [`apply`].
enum Msg {
    Rows {
        rows: Vec<ProxyConfig>,
        running: HashSet<String>,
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
        }
    }

    fn rows(&mut self) -> Msg {
        let listed = self
            .library
            .get_or_insert_with(|| {
                Store::open_file(&Store::default_path()).map_err(|error| error.to_string())
            })
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|store| store.list().map_err(|error| error.to_string()));
        match listed {
            Ok(rows) => {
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
                    error: None,
                }
            }
            Err(error) => Msg::Rows {
                rows: Vec::new(),
                running: HashSet::new(),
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
            notice: None,
            confirm: None,
            fence: HashMap::new(),
            jobs,
        }
    }

    fn load(&mut self) {
        self.send(Job::Load);
    }

    fn send(&mut self, job: Job) {
        if self.jobs.send(job).is_err() {
            self.notice = Some(Notice::Error(
                "The engine stopped accepting work; restart ManyProxy.".to_owned(),
            ));
        }
    }

    fn row(&self, id: &str) -> Option<&ProxyConfig> {
        self.rows.iter().find(|row| row.id == id)
    }

    /// Start or stop the selected row; a non-loopback bind asks first.
    fn primary(&mut self) {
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

const DEMO_NAMES: [&str; 6] = [
    "Amsterdam edge",
    "Frankfurt relay",
    "London gateway",
    "New York primary",
    "Singapore relay",
    "Tokyo edge",
];

fn scene_running(app: &mut App) {
    app.rows = DEMO_NAMES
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
        .collect();
    app.running = app
        .rows
        .iter()
        .step_by(2)
        .map(|row| row.id.clone())
        .collect();
}

fn scene_empty(app: &mut App) {
    app.rows.clear();
    app.running.clear();
    app.selected = None;
    app.table.clear_selection();
}

fn scene_one(app: &mut App) {
    app.rows = vec![demo(
        "1".to_owned(),
        "Amsterdam edge".to_owned(),
        "127.0.0.1",
        10801,
    )];
    app.running.clear();
    app.selected = None;
    app.table.clear_selection();
}

fn scene_many(app: &mut App) {
    app.rows = (1..=200)
        .map(|i| {
            demo(
                format!("cfg-{i:03}"),
                format!("Configuration {i:03}"),
                "127.0.0.1",
                10801 + (i % 199) as u16,
            )
        })
        .collect();
    app.running = (1..=200)
        .filter(|i| i % 2 == 0)
        .map(|i| format!("cfg-{i:03}"))
        .collect();
    app.selected = None;
    app.table = TableState::new();
}

fn scene_long_text(app: &mut App) {
    scene_running(app);
    let mut name =
        "Frankfurt relay, primary uplink, with failover to Amsterdam and back again ".repeat(4);
    name.truncate(200);
    if let Some(row) = app.rows.first_mut() {
        row.name = name;
    }
}

fn scene_lan_confirm(app: &mut App) {
    app.rows = vec![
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
    ];
    app.running.clear();
    app.confirm = app.rows.first().cloned();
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
            text("Configurations")
                .font(kit.ty.ui_medium)
                .color(kit.c.text_base),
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

    if let Some(config) = &app.confirm {
        let description = lan_confirm_text(&config.name, &config.bind_ip);
        Dialog::new("lan-confirm", LAN_CONFIRM_TITLE)
            .open(true)
            .description(description)
            .fit()
            .on_close(|app: &mut App| app.confirm = None)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .child(
                        Button::new("Cancel")
                            .on_press(|app: &mut App| app.confirm = None)
                            .build(kit)
                            .key("lan-confirm-cancel"),
                    )
                    .child(
                        Button::new("Start")
                            .variant(ButtonVariant::Contrast)
                            .on_press(|app: &mut App| {
                                if let Some(config) = app.confirm.take() {
                                    app.start(config);
                                }
                            })
                            .build(kit)
                            .key("lan-confirm-start"),
                    ),
            )
            .build(kit, &mut overlays);
    }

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
            error,
        } => {
            app.rows = rows;
            app.running = running;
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
    Table::new(
        |app: &App| &app.table,
        |app: &mut App| &mut app.table,
        |app: &App| app.rows.len(),
        |app: &App, i| Cow::Owned(format!("row-{}", app.rows[i].id)),
    )
    .column(TableColumn::new("name", "Name"))
    .column(
        TableColumn::new("status", "Status")
            .width(110.0)
            .resizable(false),
    )
    .cell(|app: &App, i, column| {
        let row = &app.rows[i];
        if column == "status" {
            let running = app.running.contains(&row.id);
            Cell::text(if running { "Running" } else { "Stopped" }).color(if running {
                kit.c.success.fg
            } else {
                kit.c.text_muted
            })
        } else {
            Cell::text(row.name.as_str())
        }
    })
    .on_select(|app: &mut App, key, _| {
        app.selected = Some(domain_id(key).to_owned());
        app.notice = None;
    })
    .on_open(|app: &mut App, key, _| {
        app.selected = Some(domain_id(key).to_owned());
        app.primary();
    })
    .build(app, kit)
    .grow(1.0)
    .min_h(0.0)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use manyproxy_core::{EngineController, NewConfig, Secret, Store};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    use super::*;

    const SS_PARAMS: &str = r#"{"type":"shadowsocks","server":"203.0.113.7","server_port":8388,"method":"aes-128-gcm","password":"test"}"#;

    /// Four rows: two loopback (Alpha, Gamma), one LAN (Beta), one the engine refuses (Delta).
    fn library() -> Store {
        let mut store = Store::open_in_memory().expect("in-memory store opens");
        for (name, bind, port) in [
            ("Alpha", "127.0.0.1", "10801"),
            ("Beta", "0.0.0.0", "10802"),
            ("Gamma", "127.0.0.1", "10803"),
            ("Delta", "127.0.0.1", "10804"),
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
                    group: String::new(),
                    bind_ip: bind.to_owned(),
                    port: port.to_owned(),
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
            let (job_tx, jobs) = mpsc::channel();
            let (engine, _) = EngineController::fake();
            let mut worker = Worker::new(engine);
            worker.library = Some(Ok(store));
            let env = Env {
                system_dark: true,
                scale: 2.0,
            };
            let mut rt = Runtime::new(App::new(job_tx), view, (1100.0, 720.0), env);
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
    }

    fn row_texts(rt: &Runtime<App>, key: &str) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| e.path.split('/').any(|segment| segment == key))
            .filter_map(|e| e.text)
            .collect()
    }

    fn cell_status(rt: &Runtime<App>, id: &str) -> String {
        let texts = row_texts(rt, &format!("row-{id}"));
        if texts.iter().any(|cell| cell == "Running") {
            "Running".to_owned()
        } else if texts.iter().any(|cell| cell == "Stopped") {
            "Stopped".to_owned()
        } else {
            panic!("row {id} has no status cell: {texts:?}");
        }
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
        let count =
            h.rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("count"))
                .and_then(|e| e.text);
        assert_eq!(count.as_deref(), Some("4"));
    }

    #[test]
    fn start_on_a_loopback_row_runs_it_in_the_engine() {
        let mut h = Harness::new(library());
        h.load();
        let row = h.row("Alpha");
        h.click(&format!("row-{}", row.id));
        h.click("start-stop");
        h.run_jobs();

        assert_eq!(cell_status(&h.rt, &row.id), "Running");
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
        assert_eq!(cell_status(&h.rt, &row.id), "Running");

        h.click("start-stop");
        h.run_jobs();
        assert_eq!(cell_status(&h.rt, &row.id), "Stopped");
        assert!(!h.worker.engine.is_running(&row.id));

        h.click("start-stop");
        h.run_jobs();
        assert_eq!(cell_status(&h.rt, &row.id), "Running");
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
        assert_eq!(cell_status(&h.rt, &row.id), "Running");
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
}
