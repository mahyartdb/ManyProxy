//! The headless tooling's named states: each one is the initial state with
//! a setup applied, so a scene can be rendered and read back. `SCENES` is
//! what `--list-scenes` prints and `--scene` selects.

use manyproxy_core::{
    now_unix, ColumnId, ColumnLayout, Group, HealthHistoryEntry, LogLevel, ProxyConfig, RowHealth,
    RowState, Secret, DEFAULT_AUTO_REFRESH_SECS,
};
use rune_kit::TableState;

use crate::{tf, App, Confirm};

pub type Scene = (&'static str, fn(&mut App));

pub const SCENES: &[Scene] = &[
    ("running", scene_running),
    ("empty", scene_empty),
    ("one", scene_one),
    ("many", scene_many),
    ("long-text", scene_long_text),
    ("lan-confirm", scene_lan_confirm),
    ("columns", scene_columns),
    ("column-sheet", scene_column_sheet),
    ("batch", scene_batch),
    ("filters", scene_filters),
    ("filters-no-match", scene_filters_no_match),
    ("filters-group", scene_filters_group),
    ("hover", scene_hover),
    ("shell", scene_shell),
    ("shell-console", scene_shell_console),
    ("shell-inspector", scene_shell_inspector),
    ("shell-minimum", scene_shell_minimum),
    ("shell-banner", scene_shell_banner),
    ("groups-sidebar", scene_groups_sidebar),
    ("table", scene_table),
    ("table-compact", scene_table_compact),
    ("table-context-menu", scene_table_context_menu),
    ("inspector", scene_inspector),
    ("inspector-stopped", scene_inspector_stopped),
    ("inspector-aggregate", scene_inspector_aggregate),
    ("inspector-resting", scene_inspector_resting),
    ("engine-bar", scene_engine_bar),
    ("console-logs", scene_console_logs),
    ("console-connections", scene_console_connections),
    ("console-traffic", scene_console_traffic),
    ("engine-missing", scene_engine_missing),
    ("config-add", scene_config_add),
    ("config-edit", scene_config_edit),
    ("config-error", scene_config_error),
    ("toast-failure", scene_toast_failure),
    ("toast-success", scene_toast_success),
    ("first-run", scene_first_run),
    ("first-run-no-engine", scene_first_run_no_engine),
    ("emptied", scene_emptied),
    ("import-preview", scene_import_preview),
    ("subscriptions", scene_groups),
    ("presets", scene_presets),
    ("preset-draft", scene_preset_draft),
    ("preset-rules", scene_preset_rules),
    ("preset-attach", scene_preset_attach),
    ("settings", scene_settings),
    ("settings-behaviour", scene_settings_behaviour),
    ("settings-shortcuts", scene_settings_shortcuts),
    ("palette", scene_palette),
    ("quit-confirm", scene_quit_confirm),
];

/// Settings on Appearance, over the table scene's library: the nav's
/// `Settings` selected, every section open. The appearance is `System`, so
/// the render's `--theme` picks the mode as Windows would, and the segment
/// reads `System`; the accent is Teal, so the swatches and the chosen one's
/// ring are seen against the paper.
///
/// The text cards' fields are seeded from the stored values, as a window
/// whose load reply has landed shows them: the scene stands in for that
/// reply, or the fields would read empty.
fn scene_settings(app: &mut App) {
    scene_table(app);
    app.now = Some(now_unix());
    app.engine = crate::Engine::Ready;
    app.settings.appearance = crate::appearance::Appearance::System;
    app.settings.accent = manyproxy_core::Accent::Teal;
    let stored = app.settings.clone();
    app.settings_page.take_stored(&stored);
    app.show_settings(crate::settings::Section::Appearance, "appearance");
}

/// Settings on Behaviour, with the tray icon off: the Close button card is
/// indented under Show tray icon, disabled, and says why. Appearance is
/// folded shut, and the page opens with Behaviour's header at the top of
/// its scroll, as opening on a section does (the `Runtime` tests prove
/// that path by a press and by a link).
fn scene_settings_behaviour(app: &mut App) {
    scene_settings(app);
    app.settings.show_tray_icon = false;
    app.fold_settings_section(crate::settings::Section::Appearance);
    app.show_settings(crate::settings::Section::Behaviour, "tray-icon");
}

/// Settings on Shortcuts: every verb beside its key. The sections above it
/// are folded shut, as a user who wants Shortcuts at the top of the page
/// leaves them, so the still shows the list and not the page's head.
fn scene_settings_shortcuts(app: &mut App) {
    scene_settings(app);
    for section in crate::settings::Section::ALL {
        if section != crate::settings::Section::Shortcuts {
            app.fold_settings_section(section);
        }
    }
    app.show_settings_section(crate::settings::Section::Shortcuts);
}

/// The quit confirm over the table, three serving and named: the dialog
/// the close button opens with the tray off, and the tray's Quit with
/// anything serving. Its focus is on Cancel. The appearance is `System`,
/// so the render's `--theme` picks the mode as Windows would.
pub(crate) fn scene_quit_confirm(app: &mut App) {
    scene_table(app);
    app.engine = crate::Engine::Ready;
    app.settings.appearance = crate::appearance::Appearance::System;
    // The three serving rows of the table scene: Amsterdam edge, London
    // gateway and Singapore relay.
    app.confirm = Some(Confirm::Quit {
        names: crate::lifetime::serving_names(app),
    });
}

/// The command palette open over the table, with one row selected so the
/// selection's verbs come first and say what they do instead of what they
/// need. (One row: the kit's `TableState` has a writer for a single
/// selection and none for a set.)
fn scene_palette(app: &mut App) {
    scene_table(app);
    app.now = Some(now_unix());
    app.engine = crate::Engine::Ready;
    app.settings.appearance = crate::appearance::Appearance::System;
    let id = app.rows[0].id.clone();
    select_one(app, &id);
    app.open_palette();
}

/// First run: a library that has never held a config, and the engine beside
/// the app. The plate carries the lesson and the paste field.
pub(crate) fn scene_first_run(app: &mut App) {
    scene_empty(app);
    app.engine = crate::Engine::Ready;
    // The plate stands only once the worker has read the library: the reply's
    // clock is what says so, so the scene seeds one, as every scene that
    // shows a relative figure does.
    app.now = Some(now_unix());
}

/// The same plate with the engine missing: the engine line is the stop tone
/// and names the folder, with the one action that fixes it.
fn scene_first_run_no_engine(app: &mut App) {
    scene_empty(app);
    app.now = Some(now_unix());
    app.engine = crate::Engine::Missing {
        binary: "mihomo.exe".to_owned(),
        searched: "C:\\Tools\\ManyProxy\\".to_owned(),
    };
}

/// Emptied: the user deleted their last config in this session. The same
/// plate without the lesson, the promise or the hint.
fn scene_emptied(app: &mut App) {
    scene_first_run(app);
    app.ever_had_configs = true;
}

/// The import preview over the table: two picked files and a typed link, one
/// line that did not parse. The files are named by their basenames.
pub(crate) fn scene_import_preview(app: &mut App) {
    use crate::forms::import::{Intake, Preview};
    scene_table(app);
    app.engine = crate::Engine::Ready;
    app.preview = Some(Preview::read(Intake {
        text: "vless://11111111-2222-4333-8444-555555555555@a.example.com:443#typed\nopenvpn://user:pw@vpn.example.com".to_owned(),
        files: vec![
            std::path::PathBuf::from("C:\\Users\\ada\\Downloads\\home.conf"),
            std::path::PathBuf::from("team-links.txt"),
        ],
    }));
}

/// The group manager over the table: a blank draft on top, three groups under
/// it. One is fresh, one has never refreshed, one failed.
pub(crate) fn scene_groups(app: &mut App) {
    scene_table(app);
    app.engine = crate::Engine::Ready;
    app.now = Some(now_unix());
    let now = now_unix();
    let group = |id: &str,
                 name: &str,
                 url: &str,
                 last: Option<i64>,
                 error: Option<&str>,
                 auto: bool,
                 every: i64| {
        Group {
            id: id.to_owned(),
            name: name.to_owned(),
            url: (!url.is_empty()).then(|| Secret::new(url)),
            auto_refresh: auto,
            last_refresh_at: last,
            last_error: error.map(str::to_owned),
            failures: Vec::new(),
            interval_secs: every,
            quota_used: None,
            quota_total: None,
            quota_expire: None,
        }
    };
    // The failed group carries the transport's own words for an `https://`
    // link, built the way the worker builds them, so the scene shows what the
    // product really says and not a hand-written stand-in.
    let refused = crate::update::FetchError::Unsupported("https".to_owned()).message();
    app.groups = vec![
        group(
            "1",
            "Northwind",
            "https://northwind.example.com/sub?token=SECRET-1",
            Some(now - 3_600),
            None,
            true,
            86_400,
        ),
        group(
            "2",
            "Contoso",
            "",
            None,
            None,
            false,
            DEFAULT_AUTO_REFRESH_SECS,
        ),
        group(
            "3",
            "Fabrikam",
            "https://fabrikam.example.org/list.txt",
            Some(now - 90_000),
            Some(&refused),
            false,
            604_800,
        ),
    ];
    // The counts the manager and the nav read, in the store's shape.
    app.group_counts = vec![
        ("1".to_owned(), "Northwind".to_owned(), 3),
        ("2".to_owned(), "Contoso".to_owned(), 0),
        ("3".to_owned(), "Fabrikam".to_owned(), 0),
    ];
    for row in app.rows.iter_mut().take(3) {
        row.group_id = Some("1".to_owned());
        row.owned = true;
    }
    app.group_form = crate::forms::GroupForm::blank();
    app.groups_open = true;
    app.sync();
}

/// Three presets the manager lists, as the store would hand them back: each
/// is built from rules core's own parser accepts, so the scene shows rules
/// the store would really hold. A rule core refuses leaves that preset out.
fn preset_rows() -> Vec<manyproxy_core::RoutePreset> {
    let preset = |id: &str, name: &str, rules: serde_json::Value, locked: bool| {
        let parsed = manyproxy_core::preset::parse_preset_json(
            &serde_json::json!({"name": name, "rules": rules}).to_string(),
            "",
        )
        .ok()?;
        Some(manyproxy_core::RoutePreset {
            id: id.to_owned(),
            name: parsed.name,
            source: "manual".to_owned(),
            source_url: None,
            rules_json: serde_json::Value::Array(parsed.rules).to_string(),
            updated_at: None,
            description: None,
            is_builtin: false,
            last_used_at: None,
            locked,
        })
    };
    [
        preset(
            "1",
            "Office exit",
            serde_json::json!([
                {"action": "route", "name": "Office exit", "domain_suffix": ["corp.example"], "source_ip_cidr": ["10.0.0.0/8"]},
                {"action": "direct", "domain_suffix": ["lan"]},
            ]),
            false,
        ),
        preset(
            "2",
            "Block ads",
            serde_json::json!([
                {"action": "reject", "domain_keyword": ["ads", "tracker"]},
                {"action": "block", "domain_suffix": ["doubleclick.net"]},
                {"action": "reject", "method": "drop", "network": "udp", "port": [443]},
            ]),
            false,
        ),
        preset(
            "3",
            "Streaming direct",
            serde_json::json!([{"action": "direct", "rule_set": ["streaming"]}]),
            true,
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The manager over the table: the global default, then the three presets with
/// their rule counts and what is attached. Two configs use the first, and the
/// third is locked, so the rows say different things and its Edit is
/// unavailable. No draft is composed: the list is what the manager opens on.
pub(crate) fn scene_presets(app: &mut App) {
    scene_table(app);
    app.now = Some(now_unix());
    app.set_presets(preset_rows());
    // Two configs use Office exit, so the row says "attached to 2 configs".
    for row in app.rows.iter_mut().take(2) {
        row.preset_id = Some("1".to_owned());
    }
    app.preset_form = crate::forms::PresetForm::blank();
    app.presets_open = true;
    app.sync();
}

/// The draft dialog over the manager, as New preset opens it: the name, the
/// quick-fill starters, the rules section, and the import door open on its
/// paste field. The manager's list stays behind the draft, never inside it.
pub(crate) fn scene_preset_draft(app: &mut App) {
    scene_presets(app);
    app.preset_form = crate::forms::PresetForm {
        composing: true,
        ..crate::forms::PresetForm::blank()
    };
    app.preset_import_open = false;
}

/// The rule editor over the manager, on a rule that has several attribute
/// tabs: it opens on the first tab after Action, as it does for a user. The
/// draft is read back out of the rule the way the editor reads it.
pub(crate) fn scene_preset_rules(app: &mut App) {
    scene_presets(app);
    let preset = app.presets[0].clone();
    let Ok(mut rules) = preset.rules() else {
        return;
    };
    let rule = rules.remove(0);
    app.preset_form = crate::forms::PresetForm::prefilled(&preset);
    app.rule_draft = crate::forms::RuleDraft::of(Some(0), &rule);
    app.rule_editor = true;
}

/// The attach picker, from a config that uses a preset: the guide, built-in
/// Proxy all (no bypass), then every custom preset with Attach, or Detach on
/// the one the config already uses.
pub(crate) fn scene_preset_attach(app: &mut App) {
    scene_table(app);
    app.now = Some(now_unix());
    app.set_presets(preset_rows());
    // Amsterdam edge uses Office exit: its row offers Detach.
    let first = app.rows[0].id.clone();
    for row in app.rows.iter_mut().take(2) {
        row.preset_id = Some("1".to_owned());
    }
    app.sync();
    app.attaching = Some(first);
}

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
        group_id: None,
        owned: false,
        identity_key: None,
        preset_id: None,
    }
}

/// Replaces the library and re-derives what the table reads from it. A scene
/// speaks names, not record ids, so every distinct `group` name becomes a
/// record whose id is the name, and each row's `group_id` is set to match —
/// the way the store files a row under the group it names.
pub(crate) fn seed(app: &mut App, rows: Vec<ProxyConfig>) {
    app.rows = rows;
    app.health.clear();
    app.history.clear();
    app.logs.clear();
    app.started_at.clear();
    app.traffic.clear();
    let mut counts = std::collections::BTreeMap::new();
    for row in &mut app.rows {
        if row.group_id.is_none() && row.group != "default" {
            row.group_id = Some(row.group.clone());
            row.owned = false;
        }
        let slot = counts
            .entry(row.group_id.clone().unwrap_or_default())
            .or_insert_with(|| (row.group.clone(), 0usize));
        slot.1 += 1;
    }
    app.groups = counts
        .iter()
        .filter(|(id, _)| !id.is_empty())
        .map(|(id, (name, _))| Group {
            id: id.clone(),
            name: name.clone(),
            url: None,
            auto_refresh: false,
            last_refresh_at: None,
            last_error: None,
            failures: Vec::new(),
            interval_secs: DEFAULT_AUTO_REFRESH_SECS,
            quota_used: None,
            quota_total: None,
            quota_expire: None,
        })
        .collect();
    app.group_counts = counts
        .into_iter()
        .map(|(id, (name, count))| (id, name, count))
        .collect();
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

pub(crate) fn scene_running(app: &mut App) {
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
    reset_app_selection(app);
}

/// Nothing selected, no cursor, no open menu: the table as a fresh launch
/// shows it. The kit's state is rebuilt whole, so the layout goes back in after.
fn reset_app_selection(app: &mut App) {
    app.table = TableState::new().multi_select(true);
    app.batch = None;
    app.row_menu = None;
    app.sync();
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
    reset_app_selection(app);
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
    reset_app_selection(app);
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

pub(crate) fn scene_lan_confirm(app: &mut App) {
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
    app.confirm = app.rows.first().map(|config| Confirm::One {
        config: config.clone(),
    });
}

/// Three rows ready for a batch. The selection itself comes from the script
/// that drives the scene: the kit's set is written only by its own input
/// path, so a scene cannot seed three selected rows.
fn scene_batch(app: &mut App) {
    scene_columns(app);
}

/// Forty-one rows, a search and two facets: seven remain. The first seven
/// are the relay rows, running and vless; the rest are stopped shadowsocks
/// nodes.
fn scene_filters(app: &mut App) {
    let mut rows = Vec::new();
    for i in 1..=41 {
        let relay = i <= 7;
        let mut row = demo(
            i.to_string(),
            if relay {
                format!("Relay {i:02}")
            } else {
                format!("Node {i:02}")
            },
            "127.0.0.1",
            10800 + i as u16,
        );
        row.protocol = if relay { "vless" } else { "shadowsocks" }.to_owned();
        row.group = if i % 2 == 0 { "personal" } else { "work" }.to_owned();
        rows.push(row);
    }
    seed(app, rows);
    app.running = (1..=7).map(|i| i.to_string()).collect();
    app.query = manyproxy_core::FilterQuery::default();
    app.query.set_search("relay");
    app.query
        .statuses
        .insert(manyproxy_core::StatusFacet::Running);
    app.query.protocols.insert("vless".to_owned());
    app.search_edit.text = "relay".to_owned();
    app.settings.appearance = crate::appearance::Appearance::System;
    app.sync();
}

/// The same library with a search that keeps no row: the no-match surface,
/// not the empty library.
fn scene_filters_no_match(app: &mut App) {
    scene_filters(app);
    app.query = manyproxy_core::FilterQuery::default();
    app.query.set_search("nothing matches this");
    app.search_edit.text = "nothing matches this".to_owned();
    app.sync();
}

/// A linked group's scope: the nav lists it with its freshness dot, its
/// rows, and the group strip under them with freshness, quota and traffic.
fn scene_filters_group(app: &mut App) {
    scene_filters(app);
    let now = now_unix();
    app.groups = vec![Group {
        id: "feed-1".to_owned(),
        name: "Team feed".to_owned(),
        url: Some(Secret::new("https://team.example.com/sub.txt")),
        auto_refresh: true,
        last_refresh_at: Some(now - 3_600),
        last_error: None,
        failures: Vec::new(),
        interval_secs: 86_400,
        quota_used: Some(12 * 1024 * 1024 * 1024),
        quota_total: Some(50 * 1024 * 1024 * 1024),
        quota_expire: Some(now + 86_400 * 20),
    }];
    app.group_counts = vec![("feed-1".to_owned(), "Team feed".to_owned(), 7)];
    for row in &mut app.rows[..7] {
        row.group = "Team feed".to_owned();
        row.group_id = Some("feed-1".to_owned());
        row.owned = true;
    }
    for row in &app.rows[..7] {
        app.traffic
            .insert(row.id.clone(), (3 * 1024 * 1024, 12 * 1024 * 1024));
    }
    app.set_scope(manyproxy_core::LibraryScope::Group("feed-1".to_owned()));
}

/// One row hovered, so its reserve shows Start and More. The hover itself
/// comes from the script's pointer: the runtime reports the real pointer
/// position on its first frame, so a scene cannot seed it. The default four
/// columns fit the viewport, which puts the row's trailing reserve on
/// screen; a wider table scrolls it out to the right.
fn scene_hover(app: &mut App) {
    scene_running(app);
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
pub(crate) fn scene_column_sheet(app: &mut App) {
    scene_columns(app);
    app.sheet = true;
}

/// The shell with both docks closed: the nav open at its default, the
/// inspector and the console shut.
fn scene_shell(app: &mut App) {
    scene_running(app);
}

/// The console open at 240pt over the shell scene.
fn scene_shell_console(app: &mut App) {
    scene_shell(app);
    app.console_open = true;
    app.console_height = 240.0;
}

/// The inspector open at its default 300pt.
fn scene_shell_inspector(app: &mut App) {
    scene_shell(app);
    app.inspector.set_open(true);
}

/// The shell at the window's minimum. A scene cannot set the viewport; the
/// render passes `--size 1100x640` beside this scene.
fn scene_shell_minimum(app: &mut App) {
    scene_shell(app);
}

/// The shell with the standing banner: the data folder refused a write.
fn scene_shell_banner(app: &mut App) {
    scene_shell(app);
    app.banner = Some(tf!(
        "notice.store.write-failed",
        error = "attempt to write a readonly database"
    ));
}

/// The groups sidebar open over the table scene: a fresh linked group, a
/// failed one, and a manual one, each with its count, Refresh (linked only)
/// and Edit. Closed by default; the title bar's Groups toggle opens it.
fn scene_groups_sidebar(app: &mut App) {
    scene_groups(app);
    app.groups_open = false;
    app.nav_pane.set_open(true);
}

/// The table scene the contract's row anatomy describes: six rows on the
/// default layout, three serving, one long name, one LAN row and one chain
/// whose first hop is the row above it.
///
/// The appearance is `System`, so the render's `--theme` picks the mode as
/// Windows would. Left at its default (`Dark`), `--theme light` still
/// painted a dark file.
fn scene_table(app: &mut App) {
    app.settings.appearance = crate::appearance::Appearance::System;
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
        demo(
            "3".to_owned(),
            "London gateway".to_owned(),
            "127.0.0.1",
            10803,
        ),
        demo(
            "4".to_owned(),
            "New York primary".to_owned(),
            "127.0.0.1",
            10804,
        ),
        demo(
            "5".to_owned(),
            "Singapore relay".to_owned(),
            "127.0.0.1",
            10805,
        ),
        demo("6".to_owned(), "Tokyo edge".to_owned(), "127.0.0.1", 10806),
    ];
    rows[0].protocol = "vless".to_owned();
    rows[0].group = "work".to_owned();
    rows[1].protocol = "trojan".to_owned();
    rows[1].group = "personal".to_owned();
    for row in &mut rows[2..5] {
        row.group = "work".to_owned();
    }
    rows[5].protocol = "chain".to_owned();
    rows[5].group = "work".to_owned();
    rows[5].params = Secret::new(r#"{"nodes":["1"]}"#);
    seed(app, rows);
    app.running = ["1", "3", "5"].iter().map(|id| (*id).to_owned()).collect();
    reset_app_selection(app);
}

/// The same table at the compact pitch.
fn scene_table_compact(app: &mut App) {
    scene_table(app);
    app.density = manyproxy_core::Density::Compact;
}

/// The same table with a row's menu open where the row was right-clicked.
/// The kit's `TableState` has no writer for a set of rows, and the menu
/// here opened on an unselected row, which it takes into the set.
fn scene_table_context_menu(app: &mut App) {
    scene_table(app);
    app.open_row_menu("4", rune::PointerPress { x: 620.0, y: 260.0 });
}

/// Probe history for a scene, one a minute, oldest first.
fn probes(id: &str, latencies: &[u64]) -> Vec<HealthHistoryEntry> {
    let now = now_unix();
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

fn select_one(app: &mut App, id: &str) {
    app.table.select(crate::row_key(id));
    app.cursor_moved();
}

/// One row serving with a live probe, its history, traffic and five log
/// lines: the inspector's full stack.
pub(crate) fn scene_inspector(app: &mut App) {
    scene_running(app);
    let id = app.rows[0].id.clone();
    app.running.clear();
    app.running.insert(id.clone());
    // A scene is seeded state and may read a clock: the relative figures a
    // view paints are measured from the reply's `now`, so a scene that shows
    // them seeds one.
    app.now = Some(now_unix());
    app.started_at.insert(id.clone(), now_unix() - 4_320);
    app.health.insert(
        id.clone(),
        RowHealth {
            state: RowState::Live,
            latency_ms: Some(84),
            cause: None,
            cause_kind: None,
        },
    );
    app.history.insert(
        id.clone(),
        probes(&id, &[96, 91, 104, 88, 79, 86, 92, 84, 81, 84]),
    );
    app.traffic
        .insert(id.clone(), (340 * 1024 * 1024, 12 * 1024 * 1024));
    app.logs.insert(
        id.clone(),
        vec![
            "time=\"12:00:01\" level=info msg=\"inbound listening\"".to_owned(),
            "time=\"12:00:02\" level=info msg=\"start initial provider\"".to_owned(),
            "time=\"12:00:03\" level=info msg=\"tunnel connected\"".to_owned(),
            "time=\"12:00:04\" level=info msg=\"probe ok\"".to_owned(),
            "time=\"12:00:05\" level=info msg=\"dns cache warm\"".to_owned(),
        ],
    );
    select_one(app, &id);
    app.inspector.set_open(true);
}

/// The same row stopped: Endpoint, Operate, Route and Source, nothing else.
pub(crate) fn scene_inspector_stopped(app: &mut App) {
    scene_running(app);
    app.running.clear();
    let id = app.rows[0].id.clone();
    select_one(app, &id);
    app.inspector.set_open(true);
}

/// Three rows with distinct protocols and groups, for the aggregate. The
/// selection itself comes from the script that drives the scene.
pub(crate) fn scene_inspector_aggregate(app: &mut App) {
    scene_columns(app);
    app.table.reset_selection();
    app.inspector.set_open(true);
}

/// No selection: the resting card.
pub(crate) fn scene_inspector_resting(app: &mut App) {
    scene_running(app);
    app.table.reset_selection();
    app.inspector.set_open(true);
}

/// The engine bar with something to say: three serving, one failing, a
/// throughput figure and both all-verbs.
fn scene_engine_bar(app: &mut App) {
    scene_table(app);
    app.engine = crate::Engine::Ready;
    app.crashed = ["4"].iter().map(|id| (*id).to_owned()).collect();
    app.traffic
        .insert("1".to_owned(), (340 * 1024 * 1024, 12 * 1024 * 1024));
    app.traffic
        .insert("3".to_owned(), (90 * 1024 * 1024, 4 * 1024 * 1024));
    app.sync();
}

/// The console on Logs: a ring of engine lines across three levels, the dock
/// open at its default height.
fn scene_console_logs(app: &mut App) {
    scene_engine_bar(app);
    app.console_open = true;
    app.console_height = 240.0;
    app.console_tab = crate::ConsoleTab::Logs;
    app.console_scope = crate::ConsoleScope::All;
    let now = now_unix();
    app.console_ring = [
        (Some("1"), LogLevel::Info, "inbound listening on :10801"),
        (Some("2"), LogLevel::Warn, "handshake timed out, retrying"),
        (Some("3"), LogLevel::Info, "tunnel connected"),
        (Some("4"), LogLevel::Error, "shard exited: port 10804 taken"),
        (None, LogLevel::Info, "engine started"),
    ]
    .iter()
    .enumerate()
    .map(|(index, (config, level, message))| crate::console::Line {
        at: now - (5 - index as i64) * 2,
        config_id: config.map(str::to_owned),
        level: *level,
        message: (*message).to_owned(),
    })
    .collect();
}

/// The console on Connections: three flows, two claimed by rows.
fn scene_console_connections(app: &mut App) {
    scene_engine_bar(app);
    app.console_open = true;
    app.console_height = 240.0;
    app.console_tab = crate::ConsoleTab::Connections;
    app.console_conns = [
        (
            "mihomo",
            "flow-0",
            "203.0.113.7:443",
            Some("1"),
            340 * 1024,
            12 * 1024,
        ),
        (
            "mihomo",
            "flow-1",
            "198.51.100.2:443",
            Some("3"),
            90 * 1024,
            4 * 1024,
        ),
        (
            "mihomo",
            "flow-2",
            "example.net:80",
            None,
            8 * 1024,
            2 * 1024,
        ),
    ]
    .iter()
    .map(|(core, id, dest, row_id, rx, tx)| crate::console::Conn {
        core: (*core).to_owned(),
        id: (*id).to_owned(),
        dest: (*dest).to_owned(),
        row_id: row_id.map(str::to_owned),
        rx_bytes: *rx,
        tx_bytes: *tx,
    })
    .collect();
}

/// The console on Traffic: the per-row totals and the runtime lines.
fn scene_console_traffic(app: &mut App) {
    scene_console_connections(app);
    app.console_tab = crate::ConsoleTab::Traffic;
    app.database_bytes = Some(2 * 1024 * 1024);
    app.engine_processes = vec![
        ("mihomo".to_owned(), Some((4.0, 48.0))),
        ("xray-1".to_owned(), None),
    ];
}

/// The engine bar as the standing banner, while `mihomo.exe` is not beside
/// the app.
fn scene_engine_missing(app: &mut App) {
    scene_table(app);
    app.engine = crate::Engine::Missing {
        binary: "mihomo.exe".to_owned(),
        searched: "C:\\Tools\\ManyProxy\\".to_owned(),
    };
}

/// The Add dialog over the table scene: a blank draft, Advanced folded, the
/// keyboard on Name.
pub(crate) fn scene_config_add(app: &mut App) {
    scene_table(app);
    app.form = crate::forms::ConfigForm::blank();
    app.editor = Some(crate::EditorKind::Config);
    app.form.name.focused = true;
}

/// The Edit dialog on a VLESS row: every guided field read back out of the
/// stored params, the protocol locked.
fn scene_config_edit(app: &mut App) {
    scene_table(app);
    let mut row = demo(
        "1".to_owned(),
        "Amsterdam edge".to_owned(),
        "127.0.0.1",
        10801,
    );
    row.protocol = "vless".to_owned();
    row.group = "work".to_owned();
    row.params = Secret::new(
        r#"{"type":"vless","server":"edge.example.net","server_port":443,"uuid":"3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234"}"#,
    );
    app.form = crate::forms::ConfigForm::prefilled(&row);
    app.editor = Some(crate::EditorKind::Config);
    app.form.name.focused = true;
}

/// The Edit dialog with a port that collides: the user has typed the port, the
/// field has the keyboard, and the message names the row that already serves
/// that address. 10803 is London gateway's, on the same loopback bind.
fn scene_config_error(app: &mut App) {
    scene_config_edit(app);
    app.form.port.replace_text("10803");
    app.form.touch("port");
    app.form.port.focused = true;
    app.form.name.focused = false;
}

/// A failure toast, its engine words behind the button that asks for them,
/// over a table whose row the failure names. It is queued, and the frame's
/// first poll mounts it on the frame's clock. Built the way a refused Start
/// builds it, so the scene shows the product's own words.
fn scene_toast_failure(app: &mut App) {
    scene_table(app);
    app.engine = crate::Engine::Ready;
    let row = app
        .rows
        .iter()
        .find(|row| row.name == "Tokyo edge")
        .cloned()
        .expect("the table scene holds Tokyo edge");
    app.toast(crate::start_failure(
        &row,
        &manyproxy_core::EngineError::CheckFailed {
            detail: "engine config check failed (parse proxy 0: invalid uuid)".to_owned(),
        },
        None,
    ));
}

/// A success toast, which times out on its own clock: a delete that can be
/// undone, in the words a delete's toast says, with the removed row riding
/// it.
fn scene_toast_success(app: &mut App) {
    scene_table(app);
    app.engine = crate::Engine::Ready;
    let row = app
        .rows
        .iter()
        .find(|row| row.name == "Tokyo edge")
        .cloned()
        .expect("the table scene holds Tokyo edge");
    app.toast(
        crate::ToastSpec::success(crate::delete_words(std::slice::from_ref(&row.name), &[]))
            .undo(1, vec![row]),
    );
}
