//! ManyProxy's Rune interface skeleton: the library list, its selection, and
//! the start/stop control over seeded rows.
//!
//! The rows are seeded; this crate does not read `manyproxy-core`'s store yet.

mod palette;

use std::borrow::Cow;
use std::sync::OnceLock;

use rune::{col, el, row, text, AppSpec, Cx, El};
use rune_kit::{Button, Cell, Kit, Sidebar, SidebarSection, Table, TableColumn, TableState};

/// One configuration in the library.
pub struct Row {
    pub id: String,
    pub name: String,
    pub running: bool,
}

pub struct App {
    pub rows: Vec<Row>,
    pub selected: Option<String>,
    pub table: TableState,
}

impl App {
    fn seeded() -> App {
        let rows = [
            ("ams", "Amsterdam edge", true),
            ("fra", "Frankfurt relay", false),
            ("lon", "London gateway", true),
            ("nyc", "New York primary", false),
            ("sin", "Singapore relay", true),
            ("tyo", "Tokyo edge", false),
        ]
        .into_iter()
        .map(|(id, name, running)| Row {
            id: id.into(),
            name: name.into(),
            running,
        })
        .collect();
        App {
            rows,
            selected: None,
            table: TableState::new(),
        }
    }

    fn row(&self, id: &str) -> Option<&Row> {
        self.rows.iter().find(|row| row.id == id)
    }

    fn toggle(&mut self, id: &str) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
            row.running = !row.running;
        }
    }
}

pub fn run() {
    rune::run(AppSpec {
        scenes: SCENES,
        ..AppSpec::new("ManyProxy", (1100.0, 720.0), App::seeded, view)
    });
}

type Scene = (&'static str, fn(&mut App));

pub const SCENES: &[Scene] = &[
    ("running", scene_running),
    ("empty", scene_empty),
    ("one", scene_one),
    ("many", scene_many),
    ("long-text", scene_long_text),
];

fn scene_running(_: &mut App) {}

fn scene_empty(app: &mut App) {
    app.rows.clear();
    app.selected = None;
    app.table.clear_selection();
}

fn scene_one(app: &mut App) {
    app.rows.truncate(1);
    app.selected = None;
    app.table.clear_selection();
}

fn scene_many(app: &mut App) {
    app.rows = (1..=200)
        .map(|i| Row {
            id: format!("cfg-{i:03}"),
            name: format!("Configuration {i:03}"),
            running: i % 2 == 0,
        })
        .collect();
    app.selected = None;
    app.table = TableState::new();
}

fn scene_long_text(app: &mut App) {
    let mut name =
        "Frankfurt relay, primary uplink, with failover to Amsterdam and back again ".repeat(4);
    name.truncate(200);
    if let Some(row) = app.rows.first_mut() {
        row.name = name;
    }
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
    let overlays: Vec<El> = Vec::new();

    let selected = app.selected.as_deref().and_then(|id| app.row(id));
    let status = match selected {
        Some(row) => format!(
            "{} · {}",
            row.name,
            if row.running { "Running" } else { "Stopped" }
        ),
        None => "No configuration selected".to_owned(),
    };
    let action = if selected.is_some_and(|row| row.running) {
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
                    .color(kit.c.text_muted)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
            .child(
                Button::new(action)
                    .on_press(|app: &mut App| {
                        if let Some(id) = app.selected.clone() {
                            app.toggle(&id);
                        }
                    })
                    .build(kit)
                    .key("start-stop"),
            ),
    );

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
    rune_kit::root(body, overlays)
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
            Cell::text(if row.running { "Running" } else { "Stopped" }).color(if row.running {
                kit.c.success.fg
            } else {
                kit.c.text_muted
            })
        } else {
            Cell::text(row.name.as_str())
        }
    })
    .on_select(|app: &mut App, key, _| app.selected = Some(domain_id(key).to_owned()))
    .on_open(|app: &mut App, key, _| app.toggle(domain_id(key)))
    .build(app, kit)
    .grow(1.0)
    .min_h(0.0)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use rune::{Env, Runtime};

    use super::*;

    fn runtime(scene: fn(&mut App)) -> Runtime<App> {
        let mut app = App::seeded();
        scene(&mut app);
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(app, view, (1100.0, 720.0), env);
        rt.frame(0.0);
        rt
    }

    fn click(rt: &mut Runtime<App>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is not built"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn status_text(rt: &Runtime<App>) -> String {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("status-line"))
            .and_then(|e| e.text)
            .unwrap_or_default()
    }

    fn row_texts(rt: &Runtime<App>, key: &str) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| e.path.split('/').any(|segment| segment == key))
            .filter_map(|e| e.text)
            .collect()
    }

    #[test]
    fn start_flips_a_stopped_row_and_the_status_text_changes() {
        let mut rt = runtime(scene_running);
        assert_eq!(status_text(&rt), "No configuration selected");

        click(&mut rt, "row-nyc");
        assert_eq!(status_text(&rt), "New York primary · Stopped");
        assert!(row_texts(&rt, "row-nyc")
            .iter()
            .any(|text| text == "Stopped"));

        click(&mut rt, "start-stop");
        assert_eq!(status_text(&rt), "New York primary · Running");
        let texts = row_texts(&rt, "row-nyc");
        assert!(texts.iter().any(|text| text == "Running"), "{texts:?}");
        assert!(!texts.iter().any(|text| text == "Stopped"), "{texts:?}");
    }

    #[test]
    fn stop_flips_a_running_row_and_the_status_text_changes() {
        let mut rt = runtime(scene_running);
        click(&mut rt, "row-ams");
        assert!(row_texts(&rt, "row-ams")
            .iter()
            .any(|text| text == "Running"));
        assert_eq!(status_text(&rt), "Amsterdam edge · Running");

        click(&mut rt, "start-stop");
        assert_eq!(status_text(&rt), "Amsterdam edge · Stopped");
        let texts = row_texts(&rt, "row-ams");
        assert!(texts.iter().any(|text| text == "Stopped"), "{texts:?}");
        assert!(!texts.iter().any(|text| text == "Running"), "{texts:?}");
    }

    #[test]
    fn double_clicking_a_row_flips_it_without_the_button() {
        let mut rt = runtime(scene_running);
        click(&mut rt, "row-fra");
        click(&mut rt, "row-fra");

        let texts = row_texts(&rt, "row-fra");
        assert!(texts.iter().any(|text| text == "Running"), "{texts:?}");
    }

    #[test]
    fn clicking_a_row_selects_it_in_the_tree() {
        let mut rt = runtime(scene_running);
        click(&mut rt, "row-fra");

        let selected: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| e.item_selected)
            .filter_map(|e| e.key)
            .collect();
        assert_eq!(selected, vec!["row-fra".to_owned()]);
        assert_eq!(rt.state.selected.as_deref(), Some("fra"));
    }

    #[test]
    fn empty_scene_has_no_rows_and_shows_the_empty_text() {
        let rt = runtime(scene_empty);
        let elements = rt.elements();
        assert!(
            elements
                .iter()
                .all(|e| !e.key.as_deref().is_some_and(|key| key.starts_with("row-"))),
            "no body row is built"
        );
        assert!(
            elements.iter().all(|e| e.role != "gridcell"),
            "no cell is built"
        );

        let empty = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("empty"))
            .expect("empty text");
        assert_eq!(empty.text.as_deref(), Some("No configurations yet"));
    }

    #[test]
    fn many_has_two_hundred_distinct_keys_and_reaches_the_last() {
        let mut rt = runtime(scene_many);
        let keys: HashSet<String> = rt
            .state
            .rows
            .iter()
            .map(|row| format!("row-{}", row.id))
            .collect();
        assert_eq!(keys.len(), 200);

        let last = keys
            .iter()
            .find(|key| key.ends_with("-200"))
            .expect("row 200's key")
            .clone();
        rt.update(|app, tx| app.table.reveal(last.clone(), tx));

        let mut built = None;
        for _ in 0..120 {
            rt.frame(1.0 / 60.0);
            built = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(last.as_str()));
            if built.is_some() {
                break;
            }
        }
        let last = built.expect("row 200 is built after reveal");
        assert_eq!(last.role, "row");
        assert!(last.item_selected, "reveal puts the cursor on row 200");
    }
}
