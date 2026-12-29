//! ManyProxy's Rune interface: the shell, the library list, its selection,
//! and Start and Stop against the real engine.
//!
//! One dedicated thread owns the engine and touches the database, because
//! `EngineController` is not `Send` and the frame loop must not block.

mod appearance;
mod batch;
mod columns;
mod commands;
mod console;
mod dialog;
mod engine_bar;
mod filters;
mod first_run;
mod forms;
mod i18n;
mod inspector;
mod lifetime;
mod mark;
mod nav;
mod notify;
mod palette;
mod scenes;
mod selection;
mod settings;
mod sheet;
mod shell;
mod tray;
mod update;
mod verbs;
#[cfg(test)]
pub(crate) use scenes::{
    scene_inspector, scene_inspector_aggregate, scene_inspector_resting, scene_inspector_stopped,
    scene_running, seed,
};
pub use scenes::{Scene, SCENES};

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use manyproxy_core::preset::{
    starter_preset_rules, DefaultPreset, StarterTemplate, GLOBAL_PRESET_BYPASS_LAN_ID,
    GLOBAL_PRESET_PROXY_ALL_ID,
};
use manyproxy_core::{
    is_chain_protocol, Accent, ColumnId, ColumnLayout, ConfigPatch, Density, EngineController,
    EngineError, FilterQuery, Group, HealthHistoryEntry, HealthSnapshot, HealthStore, LibraryScope,
    LogStore, LogTagIndex, NewConfig, PaneLayout, ProxyConfig, RoutePreset, RowHealth, RowPhase,
    RowSearchIndex, RuleSetRow, Store, StoreError, TextSize, WindowGeometry, DEFAULT_GROUP,
    DEFAULT_TEST_URL,
};
use rune::{AppSpec, Cx, El, KeyEvent, TextEdit, Tx};
use rune_kit::shell::PaneState;
use rune_kit::{
    root, Cell, ComboboxState, Kit, SortDir, Table, TableColumn, TableState, TableStyle,
};

use settings::{CardId, Setting, Settings, CARDS};

pub use batch::{BatchRun, BatchVerb};
pub use console::{conn_copy_key, Conn, Line};
pub use dialog::{
    accessible_label, dialog_field, dialog_footer, field_error_target, footer_commit_label,
    plain_dialog_footer, required_label, secret_state_caption, sheet_footer,
};
pub use engine_bar::{Engine, HEIGHT as ENGINE_BAR_HEIGHT};
pub use forms::{
    delete_words, dialog_protocol_choices, engine_words, lan_hint_for_bind, restore_words,
    start_failure, ConfigForm, EditorKind, FormError, ProtocolChoice, Section, ToastAction,
    ToastKind, ToastRun, ToastSpec, Toasts, ERROR_HARD_CAP_SECS, ERROR_SECS, MAX_ACTIONS,
    SUCCESS_SECS, UNDO_SECS,
};
pub use lifetime::{partition_restore, Close, CloseAnswer};
pub use notify::Event as NoticeEvent;
pub use palette::contrast;

#[cfg(not(test))]
use manyproxy_core::production_startup_reap;

use nav::NavSelection;

use crate::i18n::text_named;

/// The lead gutter's column id. Not a `ColumnId`: the gutter is not the
/// user's to hide, move or resize, so the layout never lists it.
const LEAD: &str = "lead";

/// The longest direction marker a sorted header shows, so a fitted column
/// never truncates its own name when it is the sort column.
const SORT_MARKER: &str = "\u{25be}";

/// The breathing room a fitted column keeps beyond its widest text: the kit's
/// cell padding both sides, plus the header's sort glyph.
const FIT_CHROME: f32 = 34.0;

/// How long a pane, or a column's width, must hold still after a drag before
/// it is saved. A drag followed by a quit inside this window loses the new
/// value: the worker saves nothing on quit, so the store keeps the previous one.
const PANE_SETTLE: Duration = Duration::from_millis(300);

/// The table's metrics at one density and text size: the one source of the
/// row pitch and the header height. The kit's `TableStyle`, the press test
/// that decides whether a click landed on the header or below the last row,
/// and the table's minimum height all read these two numbers.
///
/// The pitch is core's, scaled by the kit's type: the text-size setting
/// scales every word, and the row height follows, so nothing overlaps at a
/// larger size. Core owns the pitch at 100% and has no text size; the scale
/// is read off the kit, the one place the setting reaches, so there is no
/// second copy of it here.
pub fn table_style(density: Density, kit: &Kit) -> TableStyle {
    let scale = kit.ty.ui.size / crate::base_kit(kit.dark).ty.ui.size;
    TableStyle {
        row_height: (density.pitch() * scale).round(),
        header_height: (density.header_height() * scale).round(),
        cell_pad: 8.0,
        rule: palette::tones(kit.dark).hairline,
        ..TableStyle::from_kit(kit)
    }
}

/// A message for the status line, and how it should read.
#[derive(Debug)]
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
    Batch {
        verb: BatchVerb,
        ids: Vec<String>,
        /// Each id's fence generation, sent back with the reply so the UI
        /// can tell a verdict a later Start or Stop outran.
        generations: HashMap<String, u64>,
    },
    /// One row's health probe. The row menu's Test: it runs beside a
    /// `test_all`'s state instead of owning it, so it never touches
    /// `stop_tests` (a `Stop testing` pressed for the batch must not stop a
    /// probe the row asked for alone).
    Test {
        id: String,
        generation: u64,
    },
    SaveLayout {
        layout: ColumnLayout,
    },
    SavePanes {
        panes: PaneLayout,
    },
    /// Remove every id, stopping a running row first.
    Delete {
        ids: Vec<String>,
    },
    /// Ask the sources named to refresh: each is fetched off this thread and
    /// its body comes back as an [`Job::ApplyRefresh`], so a slow or silent
    /// host never holds a Start, a Stop or the engine poll behind it.
    /// `expected` is the URL each was fetched from, and `running` the rows the
    /// engine held when the user asked: see [`Job::ApplyRefresh`].
    RefreshSources {
        ids: Vec<String>,
    },
    /// A fetched body, for the worker to apply. The fetch itself ran on a
    /// thread of its own; only this write touches the store and the engine.
    ApplyRefresh {
        /// The source the body was fetched for.
        id: String,
        /// The URL it was fetched from. A different current URL means the
        /// source was edited while the fetch was in flight, and the body
        /// belongs to the old address: it is dropped, never applied.
        url: String,
        /// The body, or the reason there is none.
        fetched: Result<update::Fetched, String>,
    },
    /// Delete every stored probe result, for the inspector's Clear test
    /// results and the engine bar's menu.
    ClearHealth,
    /// One visit to the engine: probe the binary, drain its log lines, poll
    /// the controllers for connections, read the stored traffic totals. Sent
    /// on a cadence from the frame's poll, only while something shows it.
    Poll,
    /// Periodic background re-probe of serving rows on healthy shards. Runs the
    /// same URL-test path as `BatchVerb::Test` without flipping `app.testing`.
    Reprobe {
        ids: Vec<String>,
    },
    /// Ask the running probe batch to stop at its next row.
    StopTests,
    /// Write what an intake parses to: the text and the files, read again at
    /// the commit so what lands is what is on disk now. The reply carries the
    /// store's own counts: a link that names a config the library already
    /// has is a duplicate there, and never counted as imported.
    Import {
        intake: forms::import::Intake,
    },
    /// Add a group, unless the library already follows that link.
    AddGroup {
        name: String,
        /// `None` makes a manual group.
        url: Option<String>,
        auto_refresh: bool,
        interval_secs: i64,
    },
    /// Write a group's name and link, then its switch and interval.
    UpdateGroup {
        id: String,
        name: String,
        url: Option<String>,
        auto_refresh: bool,
        interval_secs: i64,
    },
    /// Remove a group's link. Its configs stay in the group, no longer owned.
    RemoveGroupLink {
        id: String,
    },
    /// Delete an empty, unlinked group record. Refused while it holds rows or a link.
    DeleteGroup {
        id: String,
    },
    /// Add a routing preset: its name and its rules, judged by the store.
    AddPreset {
        name: String,
        rules: Vec<serde_json::Value>,
    },
    /// Write a preset's name and rules.
    UpdatePreset {
        id: String,
        name: String,
        rules: Vec<serde_json::Value>,
    },
    /// Remove a preset, detaching every config that used it. Sent only after
    /// the confirm that names them.
    RemovePreset {
        id: String,
    },
    /// Attach a preset to one config, or detach it with `None`.
    AttachPreset {
        config: String,
        preset: Option<String>,
    },
    /// Set the global default routing preset (built-in or custom preset id).
    SetGlobalPreset {
        id: String,
    },
    /// Write one new config. The reply carries the row the store made.
    Add {
        input: NewConfig,
    },
    /// Write one patch over an existing row. The reply says whether the row
    /// was still there.
    Update {
        id: String,
        patch: ConfigPatch,
    },
    /// Put a delete's rows back, by the batch its Undo named.
    Restore {
        batch: u64,
        rows: Vec<ProxyConfig>,
    },
    /// Save one setting the Settings page changed. The reply carries every
    /// setting back as the store holds them.
    SaveSetting {
        setting: Setting,
    },
    /// Write the window's settled shape to the store's meta, so the next
    /// launch opens at it. Sent from the frame's poll once the placement has
    /// held still, never per move.
    SaveGeometry {
        geometry: WindowGeometry,
    },
    /// Move one row to the group the Move-to-group picker chose. The reply
    /// carries the row as the store holds it.
    MoveToGroup {
        id: String,
        /// The group record's id, or `DEFAULT_GROUP` for Ungrouped.
        group: String,
    },
    /// Move one row to a free port and start it there: `Use <port> instead`
    /// on a toast. One job, so the write and the Start land or fail together.
    UsePort {
        id: String,
        port: u16,
    },
    /// Stop every endpoint and write what serves as nothing: the one job a
    /// quit is, so nothing serves after the reply lands.
    Quit,
}

/// One library read: every fact a repaint needs, in one reply.
struct RowsReply {
    rows: Vec<ProxyConfig>,
    running: HashSet<String>,
    layout: ColumnLayout,
    panes: PaneLayout,
    group_counts: Vec<(String, String, usize)>,
    groups: Vec<Group>,
    traffic: HashMap<String, (u64, u64)>,
    health: HashMap<String, RowHealth>,
    history: HashMap<String, Vec<HealthHistoryEntry>>,
    logs: HashMap<String, Vec<String>>,
    presets: Vec<RoutePreset>,
    /// The active global default routing preset id.
    global_preset_id: String,
    /// The rule sets staged, for whether a rule set a preset names is
    /// there yet.
    rule_sets: Vec<RuleSetRow>,
    /// The stored settings, as the store holds them.
    settings: Settings,
    /// What the first list's launch restore did, and `None` on every later
    /// reply: the configs it started, the ones it could not, and the LAN
    /// ones waiting for their confirm.
    restored: Option<Box<LaunchRestore>>,
    /// How many configs the running snapshot still named at boot, when the
    /// previous exit was not clean. `None` when there is nothing to say:
    /// a clean exit, or a later list.
    unclean_exit_snapshot: Option<usize>,
    /// What the v8 migration removed, when its meta note is still there to
    /// be read: the number of configs and the backup's path. `None` on every
    /// later list, and when the note holds nothing a user should hear: the
    /// key is cleared on the first read, so the notice is shown once.
    upgrade_removed_rows: Option<(usize, String)>,
    /// The worker's clock when it read the library, in Unix seconds.
    now: i64,
    error: Option<String>,
}

/// What one launch restore did.
#[derive(Debug)]
struct LaunchRestore {
    started: Vec<String>,
    failed: Vec<String>,
    /// The configs bound beyond the machine, which ask before they start.
    gated: Vec<ProxyConfig>,
}

/// A worker's reply; applied on the UI thread by [`apply`].
enum Msg {
    Rows(Box<RowsReply>),
    /// One row's Start. A refusal keeps its type, so §Copy's words come from
    /// what actually went wrong and not from reading the engine's sentence
    /// back.
    Started {
        id: String,
        generation: u64,
        result: Result<(), EngineError>,
        running: bool,
        /// A free port on the row's bind, for `Use <port> instead`.
        next_port: Option<u16>,
        /// The row as the store holds it after the switch was turned on,
        /// for the inspector's `Auto-start` line. `None` when the engine
        /// refused the start or the store refused the write.
        switched: Option<ProxyConfig>,
    },
    Stopped {
        id: String,
        generation: u64,
        running: bool,
        error: Option<String>,
        /// The row as the store holds it after the switch was turned off.
        switched: Option<ProxyConfig>,
    },
    Batch {
        verb: BatchVerb,
        applied: Vec<String>,
        /// The rows the engine refused, by id, with the engine's reason.
        failed: Vec<(String, String)>,
        /// The generations the job was sent with; fences the reply.
        generations: HashMap<String, u64>,
        running: HashSet<String>,
        /// A Test's fresh verdicts and history, for the inspector.
        health: HashMap<String, RowHealth>,
        history: HashMap<String, Vec<HealthHistoryEntry>>,
    },
    LayoutSaved {
        error: Option<String>,
    },
    PanesSaved {
        error: Option<String>,
    },
    Deleted {
        removed_ids: Vec<String>,
        removed_names: Vec<String>,
        failed: Vec<String>,
    },
    /// The groups asked to refresh are being fetched; each one's own reply
    /// follows with its body.
    RefreshesStarted,
    /// The groups a refresh finished for, and what each became. A group the
    /// fetch could not reach keeps its last error, and the reply says why.
    Refreshed {
        /// Each group's outcome, by id. The worker fetched them one at a time
        /// on threads of their own; the replies land as each body is applied.
        id: String,
        name: String,
        /// `None` when the refresh landed; otherwise the reason, at the
        /// user's level.
        error: Option<String>,
        /// What the refresh changed, when it landed.
        outcome: Option<forms::sub::RefreshSummary>,
    },
    /// An intake landed, or the store refused it. The counts are the store's:
    /// a link that names a config the library already has is a duplicate.
    Imported {
        result: Result<ImportSummary, String>,
    },
    /// A group was added, or why it was not.
    GroupAdded {
        result: Result<Group, String>,
        /// A group already follows the same link: nothing was added, and this
        /// is the name it already goes by.
        existing: Option<String>,
    },
    /// A group was written, or why it was not.
    GroupUpdated {
        result: Result<Group, String>,
    },
    /// A group's link was removed, or why it was not. `removed` is false when
    /// there was no link left.
    GroupLinkRemoved {
        id: String,
        name: String,
        result: Result<bool, String>,
    },
    /// An empty, unlinked group was deleted, or why it was not.
    GroupDeleted {
        id: String,
        name: String,
        result: Result<(), String>,
    },
    /// A preset was added, written, or why it was not. `reapplied` says what
    /// the write did to each row that was serving on the preset's rules.
    PresetSaved {
        /// `Some` when the draft edited an existing preset.
        id: Option<String>,
        result: Result<RoutePreset, StoreError>,
        reapplied: Vec<(String, Restart)>,
    },
    /// A preset was removed, or why it was not. `removed` is false when it was
    /// already gone. `reapplied` says what the removal did to each row that
    /// was serving on the preset and now inherits the global default.
    PresetRemoved {
        id: String,
        name: String,
        result: Result<bool, String>,
        reapplied: Vec<(String, Restart)>,
    },
    /// A preset was attached to a config, or detached from it, or why not.
    /// `reapplied` says whether a row that was serving took the new rules.
    PresetAttached {
        config: String,
        preset: Option<String>,
        result: Result<ProxyConfig, StoreError>,
        reapplied: Vec<(String, Restart)>,
    },
    /// The global default preset was updated, or why it was not. `reapplied`
    /// says what the change did to each row that was serving on the old one.
    GlobalPresetSaved {
        id: String,
        result: Result<String, StoreError>,
        reapplied: Vec<(String, Restart)>,
    },
    HealthCleared {
        error: Option<String>,
    },
    /// The engine's answer to a poll: its binary, the lines it wrote since
    /// the last visit, the live connections, and the stored traffic totals.
    Polled(Box<PollReply>),
    /// Fresh verdicts and history from a periodic background re-probe.
    Reprobed {
        health: HashMap<String, RowHealth>,
        history: HashMap<String, Vec<HealthHistoryEntry>>,
    },
    /// The probe batch was asked to stop.
    TestsStopped,
    /// One row's probe came back: the verdict and history for the row menu's
    /// Test, fenced by the generation it was sent with.
    Tested {
        id: String,
        generation: u64,
        result: Result<RowHealth, String>,
        history: Vec<HealthHistoryEntry>,
    },
    /// One new config landed, or the store refused it.
    Added {
        result: Result<ProxyConfig, StoreError>,
        /// Whether the draft's bind reaches beyond this machine.
        lan: bool,
    },
    /// One patch landed, or the store refused it. `restart` says what became
    /// of the serving it would interrupt.
    Updated {
        id: String,
        result: Result<ProxyConfig, StoreError>,
        restart: Restart,
    },
    /// An Undo put its rows back, or the store refused them. The batch is the
    /// one its toast offered, so the reply can close that toast.
    Restored {
        batch: u64,
        result: Result<Vec<ProxyConfig>, StoreError>,
    },
    /// `Use <port> instead` moved the row and started it, or the store
    /// refused the move.
    PortChanged {
        id: String,
        result: Result<ProxyConfig, StoreError>,
    },
    /// A setting was written, or why it was not. Either way `held` is every
    /// stored setting as the store holds it after the write, read back: the
    /// window lands on the store's truth and never on a value it only hoped
    /// for. A refusal names the setting that was not saved.
    SettingsSaved {
        result: Result<Box<Settings>, (Setting, String)>,
    },
    /// The quit's job is done: every endpoint the worker could stop is
    /// stopped. `serving` holds any the engine refused to stop, which stay
    /// recorded in the snapshot and shown serving until the app ends.
    /// `snapshot_refused` is the store's refusal of the snapshot write, when
    /// it refused: the last thing the session says, and the folder's banner.
    Quitting {
        serving: Vec<String>,
        snapshot_refused: Option<String>,
    },
    /// The window's settled shape was written to the store's meta, or the
    /// store refused it. A refusal raises the folder's standing banner: the
    /// geometry is the one write every launch makes, so a folder that has
    /// turned read-only says so here first.
    GeometrySaved {
        error: Option<String>,
    },
    /// One row moved to a group, or the store refused it.
    RowMoved {
        id: String,
        result: Result<ProxyConfig, StoreError>,
    },
}

/// What a save did to a row that was serving. The restart is part of the
/// save's own job, so no Stop and Start can race and nothing is left
/// between the two.
#[derive(Debug)]
enum Restart {
    /// The row was not serving, or the save was refused: nothing to restart.
    NotServing,
    /// The row serves the new settings.
    Restarted,
    /// The engine refused the new settings, and the row serves the previous
    /// ones again: the store went back to what served.
    RolledBack(EngineError),
    /// The engine refused the new settings, and the previous ones could not
    /// be put back either. The first error is the refusal; `rollback` says
    /// which step of putting them back failed, so the user is told what the
    /// store holds and whether anything serves.
    Stranded {
        refused: EngineError,
        rollback: RollbackFailure,
    },
}

/// Which presets moved, so the rows whose effective rules changed can be
/// found: the global default, one preset's rules, one config's own
/// attachment, or the named rows, whose preset was just removed.
enum PresetChange {
    GlobalDefault,
    Preset(String),
    Config(String),
    Detached(Vec<String>),
}

/// Which step of a rollback failed, when the previous settings could not be
/// put back whole.
#[derive(Debug)]
enum RollbackFailure {
    /// The store still holds the new settings: writing the previous ones
    /// back was refused, and they were not started.
    NotWritten(String),
    /// The store holds the previous settings, and the engine refused to
    /// start them: the row is as it was, and nothing serves.
    WrittenNotStarted(String),
}

struct ProbeOutcome {
    health: HashMap<String, RowHealth>,
    history: HashMap<String, Vec<HealthHistoryEntry>>,
    applied: Vec<String>,
    failed: Vec<(String, String)>,
}

/// What one import wrote, as the store counted it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    /// The rows the store wrote.
    pub imported: usize,
    /// The ids of the rows the store wrote, so the table can show the first.
    pub imported_ids: Vec<String>,
    /// The links that named a config the library already had.
    pub duplicates: usize,
    /// The links that did not parse: the first reason, at the user's level,
    /// and how many there were.
    pub refused: Option<String>,
    pub failed: usize,
}

/// What one poll brought back.
struct PollReply {
    /// `Err` when the engine binary is not beside the app: the file name and
    /// the folder that was looked in.
    binary: Result<(), (String, String)>,
    /// The engine's lines since the last poll, redacted, tagged with the
    /// config each names.
    lines: Vec<console::Line>,
    /// The live connections, each with the core that reported it.
    conns: Vec<console::Conn>,
    /// Per-row stored traffic totals.
    traffic: HashMap<String, (u64, u64)>,
    /// The ids on a crashed shard, so a row can read Failed.
    crashed: HashSet<String>,
    /// The engine's shards and each one's CPU and memory sample, if any.
    processes: Vec<(String, Option<(f32, f32)>)>,
    /// The library file's size, when the worker could stat it.
    database_bytes: Option<u64>,
    /// The worker's clock when it made this visit, in Unix seconds. Every
    /// relative figure the view paints is measured from this, so no view
    /// reads a clock of its own.
    now: i64,
    /// When the worker thread started, in Unix seconds: the origin the
    /// console's uptime is measured from.
    started_at: i64,
}

/// The console's three views, in the strip's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConsoleTab {
    #[default]
    Logs,
    Connections,
    Traffic,
}

/// What the console's rows cover: every config, or the table's selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConsoleScope {
    #[default]
    All,
    Selected,
}

/// The confirm shown before a bind reaches beyond the loopback: one row, or
/// the batch whose snapshot holds at least one such row.
pub enum Confirm {
    One {
        config: ProxyConfig,
    },
    /// The rows to start, every one of them: the loopback rows go with the
    /// LAN rows only once the user answers. `lan` holds the `(name, bind)`
    /// pairs the dialog lists.
    Batch {
        ids: Vec<String>,
        lan: Vec<(String, String)>,
    },
    /// Deleting a set: the dialog names every row, and Cancel removes none.
    Delete {
        ids: Vec<String>,
        names: Vec<String>,
    },
    /// Clear test results: one dialog for the whole library, since the
    /// history is not per selection.
    ClearHealth,
    /// Stop all: the dialog names every serving row it will stop, and Cancel
    /// stops none.
    StopAll {
        ids: Vec<String>,
        names: Vec<String>,
    },
    /// The editor's draft binds beyond the loopback: the same LAN confirm, and
    /// Cancel commits nothing.
    LanCommit {
        name: String,
        bind: String,
    },
    /// Removing a routing preset: the dialog names it and how many configs
    /// still use it, and Cancel removes nothing.
    RemovePreset {
        id: String,
        name: String,
        attached: usize,
    },
    /// Quitting while configs serve: the dialog names every one, and Cancel
    /// stops nothing. The same confirm for the close button and the tray.
    Quit {
        names: Vec<String>,
    },
}

/// The engine and the library, reachable only from the worker thread.
struct Worker {
    engine: EngineController,
    /// Opened on the first read, so a headless run never creates the database.
    library: Option<Result<Store, String>>,
    /// The verdicts and probe traffic the probes wrote, kept in memory so a
    /// read never has to reconstruct them from the history table.
    health: HealthStore,
    /// The engine's lines, tagged with the config each names, for the
    /// inspector's log section and the console's ring.
    logs: LogStore,
    /// Whether the stored snapshots have been folded into `health`.
    hydrated: bool,
    /// The flag a running probe batch reads between rows; `Stop testing`
    /// sets it.
    stop_tests: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The per-shard CPU and memory rings and their baselines, one sample a
    /// poll, as the old engine tick kept them.
    rings: std::collections::BTreeMap<String, manyproxy_core::ShardRing>,
    baselines: std::collections::BTreeMap<
        String,
        (u32, manyproxy_core::ProcessSample, std::time::Instant),
    >,
    /// When this thread started, in Unix seconds: the origin the console's
    /// uptime is measured from. Read once, here, never in a view.
    started_at: i64,
    /// The worker's own queue, so a fetch that ran on a thread of its own
    /// hands its body back as a job. `None` in a test that drives `exec`
    /// itself: there the test sends [`Job::ApplyRefresh`] by hand.
    jobs: Option<Sender<Job>>,
    /// Whether the first list's launch restore ran, so it runs once.
    restored: bool,
    #[cfg(test)]
    test_prober: Option<Box<dyn manyproxy_core::HealthProber + Send + Sync>>,
    #[cfg(not(test))]
    reaped: bool,
}

impl Worker {
    fn new(engine: EngineController) -> Worker {
        Worker {
            engine,
            library: None,
            health: HealthStore::default(),
            logs: LogStore::default(),
            hydrated: false,
            stop_tests: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            rings: std::collections::BTreeMap::new(),
            baselines: std::collections::BTreeMap::new(),
            started_at: manyproxy_core::now_unix(),
            jobs: None,
            restored: false,
            #[cfg(test)]
            test_prober: None,
            #[cfg(not(test))]
            reaped: false,
        }
    }

    fn exec(&mut self, job: Job) -> Msg {
        match job {
            Job::Load => self.rows(),
            Job::Poll => self.poll(),
            Job::Reprobe { ids } => self.reprobe(ids),
            Job::StopTests => {
                self.stop_tests
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                Msg::TestsStopped
            }
            Job::Add { input } => {
                let lan = manyproxy_core::requires_lan_confirm(&input.bind_ip);
                let result = self.store_typed().and_then(|store| store.add(input));
                Msg::Added { result, lan }
            }
            Job::Update { id, patch } => {
                self.sync_engine_presets();
                let was_running = self.engine.is_running(&id);
                let before = self
                    .store_typed()
                    .and_then(|store| store.get(&id))
                    .ok()
                    .flatten();
                let result = self
                    .store_typed()
                    .and_then(|store| store.update(&id, patch));
                // A row that was not serving is only saved: nothing starts a
                // lever the user did not pull.
                let restart = match (result.as_ref(), was_running, before.as_ref()) {
                    (Ok(updated), true, Some(before)) => self.restart_saved(&id, updated, before),
                    _ => Restart::NotServing,
                };
                Msg::Updated {
                    id,
                    result,
                    restart,
                }
            }
            Job::Restore { batch, rows } => {
                // As the old interface did: the rows come back through
                // `add_batch`, disabled, exactly as a manual re-add would
                // make them, and never restarting an engine.
                let inputs: Vec<NewConfig> = rows
                    .iter()
                    .map(|row| NewConfig {
                        name: row.name.clone(),
                        protocol: row.protocol.clone(),
                        params: row.params.clone(),
                        group: row.group.clone(),
                        bind_ip: row.bind_ip.clone(),
                        // The original port unless another row took it
                        // meanwhile: an auto port beats a silent conflict.
                        port: row.port.to_string(),
                    })
                    .collect();
                let result = self.store_typed().and_then(|store| store.add_batch(inputs));
                self.sync_engine_presets();
                Msg::Restored { batch, result }
            }
            Job::UsePort { id, port } => {
                let result = self.store_typed().and_then(|store| {
                    store.update(
                        &id,
                        ConfigPatch {
                            port: Some(port.to_string()),
                            ..ConfigPatch::default()
                        },
                    )
                });
                Msg::PortChanged { id, result }
            }
            Job::Batch {
                verb,
                ids,
                generations,
            } => self.batch(verb, ids, generations),
            Job::Test { id, generation } => {
                let now = manyproxy_core::now_unix();
                // The lone probe runs core's non-stoppable path: it never
                // reads `stop_tests`, so `Stop testing` aimed at a batch
                // cannot stop it, and a stop aimed at it cannot stop a batch.
                let open = |library: &mut Option<Result<Store, String>>| {
                    library
                        .get_or_insert_with(|| {
                            Store::open_file(&Store::default_path())
                                .map_err(|error| error.to_string())
                        })
                        .as_mut()
                        .map_err(|error| error.clone())
                        .and_then(|store| store.list().map_err(|error| error.to_string()))
                };
                let result = match open(&mut self.library) {
                    Err(error) => Err(error),
                    Ok(rows) => match rows.iter().find(|row| row.id == id) {
                        None => Err(t!("notice.probe.no-answer").to_owned()),
                        Some(config) => {
                            let test_url = self
                                .store_mut()
                                .ok()
                                .and_then(|store| store.test_url())
                                .unwrap_or_else(|| DEFAULT_TEST_URL.to_owned());
                            let outcomes = manyproxy_core::test_all(
                                std::slice::from_ref(config),
                                &test_url,
                                self.prober().as_ref(),
                            );
                            for outcome in &outcomes {
                                self.health.record_outcome(outcome);
                            }
                            // A store that refuses the history keeps this
                            // session's verdict: the probe did run.
                            let snapshots: Vec<HealthSnapshot> = outcomes
                                .iter()
                                .map(|outcome| HealthSnapshot {
                                    config_id: outcome.sample.config_id.clone(),
                                    at: outcome.sample.at,
                                    kind: outcome.sample.kind.as_str().to_owned(),
                                    latency_ms: outcome.sample.latency_ms,
                                    error: outcome.sample.error.clone(),
                                })
                                .collect();
                            if let Ok(store) = self.store_mut() {
                                let _ = store.save_health_snapshots(&snapshots);
                            }
                            Ok(self.health.status(&id))
                        }
                    },
                };
                let since = now.saturating_sub(90 * 86_400);
                let history = self
                    .store_mut()
                    .ok()
                    .and_then(|store| store.load_health_history(&id, Some(since)).ok())
                    .unwrap_or_default();
                Msg::Tested {
                    id,
                    generation,
                    result,
                    history,
                }
            }
            Job::Start { config, generation } => {
                self.sync_engine_presets();
                let result = match self.chain_direct_error(&config) {
                    Some(words) => Err(EngineError::BadPreset {
                        name: config.name.clone(),
                        detail: words,
                    }),
                    None => self.engine.start_one_confirmed(&config),
                };
                // A port another program holds has a way out only if a free
                // port on the same bind exists; the worker looks, so the
                // suggestion is always one the store would accept.
                let next_port = match &result {
                    Err(manyproxy_core::EngineError::RowPortUnavailable { bind, .. }) => {
                        let rows = self.list().unwrap_or_default();
                        manyproxy_core::next_free_port(
                            &rows,
                            &config.id,
                            bind,
                            config.port.saturating_add(1),
                        )
                        .filter(|port| *port != config.port)
                    }
                    _ => None,
                };
                // A row that serves is switched on for launch: the flag
                // records what the user means to keep serving.
                let switched = result
                    .as_ref()
                    .is_ok()
                    .then(|| self.set_switch(&config.id, true))
                    .flatten();
                Msg::Started {
                    running: self.engine.is_running(&config.id),
                    id: config.id,
                    generation,
                    result,
                    next_port,
                    switched,
                }
            }
            Job::Stop { id, generation } => {
                let (_, error) = self.engine.stop_one_result(&id);
                // Stopping a row switches it off for launch, as starting
                // switched it on: the flag records what the user means to
                // keep serving, so a restore never brings back a stopped row.
                let switched = self.set_switch(&id, false);
                Msg::Stopped {
                    running: self.engine.is_running(&id),
                    id,
                    generation,
                    error: error.map(|error| error.to_string()),
                    switched,
                }
            }
            Job::Quit => {
                // One job, so nothing can start between the stop and the
                // snapshot. A stop the engine refused leaves endpoints
                // serving, and the snapshot then says so rather than
                // nothing: the app ends with what still serves recorded,
                // as a killed process leaves it.
                let stopped = self.engine.stop_all_result().is_none();
                let serving = if stopped {
                    Vec::new()
                } else {
                    self.engine.active_ids()
                };
                let snapshot = self.snapshot_running(&serving);
                // The clean-exit mark rides the same job: every engine
                // stopped, so the session reached an orderly exit. A kill
                // or crash never gets here, and the next boot reads the
                // mark dirty. The store's meta carries it — the old
                // `running.marker` sibling file is gone, and nothing else
                // writes a file for this.
                if stopped {
                    if let Ok(store) = self.store_mut() {
                        let _ = store.set_last_clean_exit(true);
                    }
                }
                Msg::Quitting {
                    serving,
                    snapshot_refused: snapshot.err().map(|error| error.to_string()),
                }
            }
            Job::SaveLayout { layout } => {
                let saved = self.store_mut().and_then(|store| {
                    store
                        .set_library_column_layout(layout)
                        .map_err(|error| error.to_string())
                });
                Msg::LayoutSaved { error: saved.err() }
            }
            Job::SavePanes { panes } => {
                let saved = self.store_mut().and_then(|store| {
                    store
                        .set_pane_layout(panes)
                        .map_err(|error| error.to_string())
                });
                Msg::PanesSaved { error: saved.err() }
            }
            Job::SaveGeometry { geometry } => {
                let saved = self.store_mut().and_then(|store| {
                    store
                        .set_window_geometry(geometry)
                        .map_err(|error| error.to_string())
                });
                Msg::GeometrySaved { error: saved.err() }
            }
            Job::MoveToGroup { id, group } => {
                let result = self
                    .store_typed()
                    .and_then(|store| store.move_to_group(std::slice::from_ref(&id), &group))
                    .and_then(|_| {
                        // The row as the store holds it now. A move that wrote
                        // nothing (the row's own group) reads the row back all
                        // the same: the reply's shape does not branch.
                        self.store_typed()
                            .and_then(|store| store.get(&id))
                            .and_then(|row| row.ok_or_else(|| StoreError::NotFound(id.clone())))
                    });
                Msg::RowMoved { id, result }
            }
            Job::Delete { ids } => {
                let mut removed_ids = Vec::new();
                let mut removed_names = Vec::new();
                let mut failed = Vec::new();
                let library = self.library.get_or_insert_with(|| {
                    Store::open_file(&Store::default_path()).map_err(|error| error.to_string())
                });
                match library {
                    Err(_) => failed.extend(ids.iter().cloned()),
                    Ok(store) => {
                        for id in ids {
                            let name = store
                                .get(&id)
                                .ok()
                                .flatten()
                                .map_or_else(|| id.clone(), |row| row.name);
                            // A stop the engine refuses leaves the row
                            // serving, so it must not be removed: the delete
                            // names it in `failed` and the row stays intact
                            // for the user to see the refusal and retry.
                            if self.engine.is_running(&id)
                                && self.engine.stop_one_result(&id).1.is_some()
                            {
                                failed.push(name);
                                continue;
                            }
                            match store.remove(&id) {
                                Ok(true) => {
                                    removed_ids.push(id);
                                    removed_names.push(name);
                                }
                                Ok(false) => {}
                                Err(_) => failed.push(name),
                            }
                        }
                    }
                }
                Msg::Deleted {
                    removed_ids,
                    removed_names,
                    failed,
                }
            }
            // Each of these is a method of its own: a refresh spans two jobs
            // and a thread, and a group write is three store calls.
            Job::RefreshSources { ids } => self.start_refreshes(ids),
            Job::ApplyRefresh { id, url, fetched } => self.apply_refresh(&id, &url, fetched),
            Job::Import { intake } => self.import(intake),
            Job::AddGroup {
                name,
                url,
                auto_refresh,
                interval_secs,
            } => self.add_group(&name, url.as_deref(), auto_refresh, interval_secs),
            Job::UpdateGroup {
                id,
                name,
                url,
                auto_refresh,
                interval_secs,
            } => self.update_group(&id, &name, url.as_deref(), auto_refresh, interval_secs),
            Job::RemoveGroupLink { id } => self.remove_group_link(&id),
            Job::DeleteGroup { id } => self.delete_group(&id),
            Job::AddPreset { name, rules } => self.add_preset(&name, &rules),
            Job::UpdatePreset { id, name, rules } => self.update_preset(&id, &name, &rules),
            Job::RemovePreset { id } => self.remove_preset(&id),
            Job::AttachPreset { config, preset } => self.attach_preset(&config, preset.as_deref()),
            Job::SetGlobalPreset { id } => self.set_global_preset(&id),
            Job::SaveSetting { setting } => {
                // What the store holds afterwards is the answer, written or
                // not: the window lands on the store's truth either way.
                let result = self
                    .store_mut()
                    .map_err(|error| (setting.clone(), error))
                    .and_then(|store| {
                        settings::write(store, &setting)
                            .map_err(|error| (setting, error.to_string()))
                            .map(|()| Box::new(Settings::read(store)))
                    });
                Msg::SettingsSaved { result }
            }
            Job::ClearHealth => {
                let cleared = self.store_mut().and_then(|store| {
                    store
                        .clear_health_snapshots()
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                });
                if cleared.is_ok() {
                    self.health = HealthStore::default();
                }
                Msg::HealthCleared {
                    error: cleared.err(),
                }
            }
        }
    }

    /// The library, opened on first use: a headless run that never reads or
    /// writes it never creates the database.
    fn store_mut(&mut self) -> Result<&mut Store, String> {
        self.library
            .get_or_insert_with(|| {
                Store::open_file(&Store::default_path()).map_err(|error| error.to_string())
            })
            .as_mut()
            .map_err(|error| error.clone())
    }

    /// The same library with the store's own typed error, for the dialog's
    /// commit: the reply must say which field the store refused.
    fn store_typed(&mut self) -> Result<&mut Store, StoreError> {
        match self.store_mut() {
            Ok(store) => Ok(store),
            Err(error) => Err(StoreError::Schema(error)),
        }
    }

    /// Switches one config on or off for launch, and hands back the row as
    /// the store holds it afterwards. The flag is the overlay's
    /// (`auto-start`): starting a row turns it on and stopping turns it
    /// off, so it records which configs the user means to keep serving. A
    /// store that refuses the write keeps the engine's answer: the row
    /// serves or stops as asked, and only the flag is stale.
    fn set_switch(&mut self, id: &str, on: bool) -> Option<ProxyConfig> {
        match self.store_mut() {
            Ok(store) => store.set_enabled(id, on).ok(),
            Err(_) => None,
        }
    }

    /// Writes what the engine serves now, as the next launch's restore
    /// reads it. A store that refuses keeps the last snapshot: a killed
    /// process keeps it too, and restore's own tolerance covers both.
    fn snapshot_running(&mut self, ids: &[String]) -> Result<(), StoreError> {
        match self.store_mut() {
            Ok(store) => store.save_running_snapshot(ids),
            Err(error) => Err(StoreError::Schema(error)),
        }
    }

    /// The rows the engine holds, so a refresh leaves each one exactly as it
    /// is: a serving row's params must not change under the engine's copy.
    /// The engine already knows them; no store read is needed.
    fn engine_running(&self) -> HashSet<String> {
        self.engine.active_ids().into_iter().collect()
    }

    /// Starts a fetch for each linked group named, on a thread of its own. The
    /// fetch takes up to the resolve deadline and the request timeout, and
    /// it never runs on this thread: this thread owns the engine, and a Start
    /// pressed while a host hangs must still land at once. Each body comes
    /// back as an `ApplyRefresh` job. A group that cannot be read is answered
    /// the same way, with the reason, so the others still go.
    fn start_refreshes(&mut self, ids: Vec<String>) -> Msg {
        for id in ids {
            let fetched = match self
                .store_mut()
                .and_then(|store| store.get_group(&id).map_err(|error| error.to_string()))
            {
                Ok(Some(group)) => match group.url.as_ref() {
                    Some(url) => Ok(url.expose().to_owned()),
                    None => Err(tf!("notice.group.no-link", name = group.name)),
                },
                Ok(None) => Err(t!("notice.group.gone").to_owned()),
                Err(error) => Err(tf!("notice.group.read-failed", error = error)),
            };
            let jobs = self.jobs.clone();
            match fetched {
                Ok(url) => std::thread::spawn(move || {
                    let fetched = update::fetch_subscription(&url).map_err(|error| error.message());
                    if let Some(jobs) = jobs {
                        let _ = jobs.send(Job::ApplyRefresh { id, url, fetched });
                    }
                }),
                Err(reason) => std::thread::spawn(move || {
                    if let Some(jobs) = jobs {
                        let _ = jobs.send(Job::ApplyRefresh {
                            id,
                            url: String::new(),
                            fetched: Err(reason),
                        });
                    }
                }),
            };
        }
        Msg::RefreshesStarted
    }

    /// Applies a fetched body to its group. A body fetched for one link is
    /// never applied to a group whose link has changed since: the fetch
    /// belonged to the old address. A failed fetch records the reason on the
    /// group and leaves its members as they are.
    fn apply_refresh(
        &mut self,
        id: &str,
        url: &str,
        fetched: Result<update::Fetched, String>,
    ) -> Msg {
        let name = self
            .store_mut()
            .ok()
            .and_then(|store| store.get_group(id).ok().flatten())
            .map_or_else(|| id.to_owned(), |group| group.name);
        let refused = |error: String| Msg::Refreshed {
            id: id.to_owned(),
            name: name.clone(),
            error: Some(error),
            outcome: None,
        };
        let now = manyproxy_core::now_unix();
        let store = match self.store_mut() {
            Ok(store) => store,
            Err(error) => return refused(error),
        };
        let current = match store.get_group(id) {
            Ok(Some(group)) => group,
            Ok(None) => return refused(t!("notice.group.gone").to_owned()),
            Err(error) => return refused(tf!("notice.group.read-failed", error = error)),
        };
        if current.url.as_ref().map(|u| u.expose()) != Some(url) {
            return refused(t!("notice.group.url-changed").to_owned());
        }
        let fetched = match fetched {
            Ok(fetched) => fetched,
            Err(error) => {
                let _ = store.record_group_error(id, &error);
                return refused(error);
            }
        };
        let running = self.engine_running();
        let store = match self.store_mut() {
            Ok(store) => store,
            Err(error) => return refused(error),
        };
        match store.refresh_with_body_running(id, &fetched.body, now, &running) {
            Ok(outcome) => {
                if let Some(error) = outcome.error {
                    return refused(error);
                }
                if let Err(error) = store.set_group_quota(id, fetched.quota) {
                    return refused(tf!("notice.quota.save-failed", error = error));
                }
                Msg::Refreshed {
                    id: id.to_owned(),
                    name,
                    error: None,
                    outcome: Some(forms::sub::RefreshSummary {
                        added: outcome.added,
                        updated: outcome.updated,
                        removed: outcome.removed,
                        failed: outcome.failures.len(),
                    }),
                }
            }
            Err(error) => refused(tf!("notice.refresh.write-failed", error = error)),
        }
    }

    /// Writes what an intake parses to. The files are read here, at the
    /// commit, so what lands is what is on disk now. The counts are the
    /// store's: a link that names a config the library already has is a
    /// duplicate, and never counted as imported.
    fn import(&mut self, intake: forms::import::Intake) -> Msg {
        let (batch, unreadable) = forms::import::parse(&intake);
        let lines = forms::import::source_lines(&intake.text);
        let refused = batch
            .failures
            .first()
            .map(|failure| forms::import::refusal_reason(failure, &lines))
            .or_else(|| {
                unreadable
                    .first()
                    .map(|name| tf!("notice.import.unreadable", name = name))
            });
        let failed = batch.failures.len() + unreadable.len();
        let outcome = self
            .store_typed()
            .and_then(|store| manyproxy_core::commit_batch(store, batch, ""));
        if outcome.is_ok() {
            self.sync_engine_presets();
        }
        Msg::Imported {
            result: match outcome {
                Ok(outcome) => Ok(ImportSummary {
                    imported: outcome.imported,
                    imported_ids: outcome.imported_ids,
                    duplicates: outcome.duplicates,
                    refused,
                    failed,
                }),
                Err(error) => Err(format!(
                    "The configs were not imported: {}.",
                    store_words(&error)
                )),
            },
        }
    }

    /// Adds a group. A link the library already follows is not added twice:
    /// the reply names the group it already goes by.
    fn add_group(
        &mut self,
        name: &str,
        url: Option<&str>,
        auto_refresh: bool,
        interval_secs: i64,
    ) -> Msg {
        if let Some(url) = url {
            match self
                .store_typed()
                .and_then(|store| store.find_group_by_url(url))
            {
                Ok(Some(existing)) => {
                    return Msg::GroupAdded {
                        result: Err(String::new()),
                        existing: Some(existing.name),
                    };
                }
                Ok(None) => {}
                Err(error) => {
                    return Msg::GroupAdded {
                        result: Err(store_words(&error)),
                        existing: None,
                    };
                }
            }
        }
        let added = self.store_typed().and_then(|store| {
            let group = store.add_group(name, url, auto_refresh && url.is_some())?;
            store.set_group_interval(&group.id, interval_secs)
        });
        Msg::GroupAdded {
            result: added.map_err(|error| store_words(&error)),
            existing: None,
        }
    }

    /// Writes a group. The name and link are one store write; the switch and
    /// the interval are the store's own two, in that order. A group without a
    /// link never refreshes on its own.
    fn update_group(
        &mut self,
        id: &str,
        name: &str,
        url: Option<&str>,
        auto_refresh: bool,
        interval_secs: i64,
    ) -> Msg {
        let result = self.store_typed().and_then(|store| {
            store.update_group(id, name, url)?;
            store.set_group_auto_refresh(id, auto_refresh && url.is_some())?;
            store.set_group_interval(id, interval_secs)
        });
        Msg::GroupUpdated {
            result: result.map_err(|error| store_words(&error)),
        }
    }

    /// Removes a group's link. Its configs stay in the group, no longer owned.
    fn remove_group_link(&mut self, id: &str) -> Msg {
        let name = self
            .store_mut()
            .ok()
            .and_then(|store| store.get_group(id).ok().flatten())
            .map_or_else(|| id.to_owned(), |group| group.name);
        let result = self
            .store_typed()
            .and_then(|store| store.remove_group_link(id));
        Msg::GroupLinkRemoved {
            id: id.to_owned(),
            name,
            result: result.map_err(|error| store_words(&error)),
        }
    }

    /// Deletes an empty, unlinked group record. The store refuses one that
    /// still holds rows or a link, and the refusal says which.
    fn delete_group(&mut self, id: &str) -> Msg {
        let name = self
            .store_mut()
            .ok()
            .and_then(|store| store.get_group(id).ok().flatten())
            .map_or_else(|| id.to_owned(), |group| group.name);
        let result = self.store_typed().and_then(|store| store.delete_group(id));
        Msg::GroupDeleted {
            id: id.to_owned(),
            name,
            result: result.map_err(|error| store_words(&error)),
        }
    }

    /// Syncs the store's routing presets and active global default into the
    /// engine controller so mihomo compiles live rules on start/reload.
    fn sync_engine_presets(&mut self) {
        let Ok(store) = self.store_mut() else {
            return;
        };
        let gid = store
            .global_preset_id()
            .unwrap_or_else(|_| GLOBAL_PRESET_BYPASS_LAN_ID.to_owned());
        let presets = store.list_presets().unwrap_or_default();
        let mut map = HashMap::with_capacity(presets.len() + 1);
        for preset in &presets {
            if let Ok(rules) = preset.rules() {
                map.insert(preset.id.clone(), rules);
            }
        }
        let global_rules = if let Some(default) = DefaultPreset::from_id(&gid) {
            default.rules()
        } else {
            map.get(&gid).cloned().unwrap_or_default()
        };
        self.engine.set_preset_rules(map);
        self.engine.set_global_preset(gid, global_rules);
    }

    /// Checks whether starting `config` as a chain would emit DIRECT bypass
    /// rules under its effective preset, returning an actionable refusal notice.
    fn chain_direct_error(&mut self, config: &ProxyConfig) -> Option<String> {
        if !is_chain_protocol(&config.protocol) {
            return None;
        }
        let effective_id = config
            .preset_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| self.engine.global_preset_id().trim())
            .to_owned();
        if effective_id == GLOBAL_PRESET_PROXY_ALL_ID {
            return None;
        }
        let has_direct = if effective_id == GLOBAL_PRESET_BYPASS_LAN_ID {
            true
        } else {
            self.store_mut()
                .ok()
                .and_then(|store| store.get_preset(&effective_id).ok().flatten())
                .and_then(|preset| preset.rules().ok())
                .is_some_and(|rules| rules_contain_direct(&rules))
        };
        has_direct.then(|| tf!("notice.chain.bypass-lan", name = config.name))
    }

    /// Adds a routing preset. The store judges the name and the rules, and
    /// its typed error says which field it refused.
    fn add_preset(&mut self, name: &str, rules: &[serde_json::Value]) -> Msg {
        let result = self
            .store_typed()
            .and_then(|store| store.create_preset(name, "manual", None, rules));
        if result.is_ok() {
            self.sync_engine_presets();
        }
        Msg::PresetSaved {
            id: None,
            result,
            reapplied: Vec::new(),
        }
    }

    /// Writes a preset. The rules are judged before the store is touched, and
    /// the name goes before the rules: a name the store refuses (another
    /// preset has it) then leaves nothing written, and the rules, already
    /// judged, are the last write.
    fn update_preset(&mut self, id: &str, name: &str, rules: &[serde_json::Value]) -> Msg {
        let result = manyproxy_core::preset::validate_preset_rules(rules)
            .map_err(|error| StoreError::Preset(error.message))
            .and_then(|()| {
                self.store_typed()
                    .and_then(|store| store.rename_preset(id, name))
            })
            .and_then(|_| {
                self.store_typed()
                    .and_then(|store| store.set_preset_rules(id, rules))
            });
        if result.is_ok() {
            self.sync_engine_presets();
            let reapplied = self.reapply_presets(PresetChange::Preset(id.to_owned()));
            return Msg::PresetSaved {
                id: Some(id.to_owned()),
                result,
                reapplied,
            };
        }
        Msg::PresetSaved {
            id: Some(id.to_owned()),
            result,
            reapplied: Vec::new(),
        }
    }

    /// Removes a preset, detaching the configs that used it. Its rules go
    /// with it.
    fn remove_preset(&mut self, id: &str) -> Msg {
        let name = self
            .store_mut()
            .ok()
            .and_then(|store| store.get_preset(id).ok().flatten())
            .map_or_else(|| id.to_owned(), |preset| preset.name);
        // Read before the delete detaches them: these rows inherit the
        // global default after it, whose rules may differ. When the preset
        // was the global default, the store resets the default to Bypass
        // LAN, so every row that inherited it moves too.
        let was_attached = self.list().unwrap_or_default();
        let was_global = self
            .store_mut()
            .ok()
            .and_then(|store| store.global_preset_id().ok())
            .is_some_and(|global| global == id);
        let result = self
            .store_typed()
            .and_then(|store| store.delete_preset_detaching(id))
            .map_err(|error| error.to_string());
        let reapplied = if result.is_ok() {
            self.sync_engine_presets();
            let moved: Vec<String> = was_attached
                .iter()
                .filter(|row| {
                    row.preset_id.as_deref() == Some(id) || (was_global && row.preset_id.is_none())
                })
                .map(|row| row.id.clone())
                .collect();
            self.reapply_presets(PresetChange::Detached(moved))
        } else {
            Vec::new()
        };
        Msg::PresetRemoved {
            id: id.to_owned(),
            name,
            result,
            reapplied,
        }
    }

    /// Attaches a preset to a config, or detaches it. The store judges the
    /// attachment: a preset with no rules, or one whose rules name a rule set
    /// that is not staged, is refused with its own words.
    fn attach_preset(&mut self, config: &str, preset: Option<&str>) -> Msg {
        let result = self
            .store_typed()
            .and_then(|store| store.set_config_preset(config, preset));
        // The engine's presets did not move, but the row's effective rules
        // did: it reads a different preset now.
        let reapplied = if result.is_ok() {
            self.reapply_presets(PresetChange::Config(config.to_owned()))
        } else {
            Vec::new()
        };
        Msg::PresetAttached {
            config: config.to_owned(),
            preset: preset.map(str::to_owned),
            result,
            reapplied,
        }
    }

    /// Persists the global default routing preset and syncs it into the engine.
    fn set_global_preset(&mut self, id: &str) -> Msg {
        let result = self.store_typed().and_then(|store| {
            store
                .set_global_preset_id(id)
                .map(|()| id.trim().to_owned())
        });
        if result.is_ok() {
            self.sync_engine_presets();
            let reapplied = self.reapply_presets(PresetChange::GlobalDefault);
            return Msg::GlobalPresetSaved {
                id: id.to_owned(),
                result,
                reapplied,
            };
        }
        Msg::GlobalPresetSaved {
            id: id.to_owned(),
            result,
            reapplied: Vec::new(),
        }
    }

    /// The preset a row's rules come from: its own, or the global default
    /// when it has none. A blank id is no id.
    fn effective_preset_id(row: &ProxyConfig, global: &str) -> String {
        row.preset_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .unwrap_or(global.trim())
            .to_owned()
    }

    /// Puts the rows a preset change reaches back on the rules that serve
    /// now. The engine's own state is all that moves: a row's stored config
    /// is the same before and after, so there is no store write to undo. One
    /// start is the re-apply: the engine regenerates its document with the
    /// rules compiled from the presets as just synced, and on a refusal puts
    /// its own state back, so the row keeps serving its previous rules.
    /// [`sync_engine_presets`](Self::sync_engine_presets) must run first.
    fn reapply_presets(&mut self, changed: PresetChange) -> Vec<(String, Restart)> {
        let global = self.engine.global_preset_id().to_owned();
        let rows = self.list().unwrap_or_default();
        let reaches = |row: &ProxyConfig| match &changed {
            PresetChange::GlobalDefault => row.preset_id.is_none(),
            PresetChange::Preset(id) => Self::effective_preset_id(row, &global) == *id,
            PresetChange::Config(id) => row.id == *id,
            PresetChange::Detached(ids) => ids.contains(&row.id),
        };
        let mut reapplied = Vec::new();
        for row in rows.iter().filter(|row| reaches(row)) {
            if !self.engine.is_running(&row.id) {
                continue;
            }
            let restart = match self.engine.start_one_confirmed(row) {
                Ok(()) => Restart::Restarted,
                Err(refused) => Restart::RolledBack(refused),
            };
            reapplied.push((row.id.clone(), restart));
        }
        reapplied
    }

    /// Restarts a serving row on the settings just saved. One start is the
    /// restart: the engine replaces the row's slot and re-applies, and on a
    /// refusal puts its own state back, so only the store has to be rolled
    /// back, to `before`.
    fn restart_saved(&mut self, id: &str, saved: &ProxyConfig, before: &ProxyConfig) -> Restart {
        let Err(refused) = self.engine.start_one_confirmed(saved) else {
            return Restart::Restarted;
        };
        let rollback = self
            .store_typed()
            .and_then(|store| store.update(id, patch_of(before)))
            .map_err(|error| RollbackFailure::NotWritten(error.to_string()))
            .and_then(|restored| {
                self.engine
                    .start_one_confirmed(&restored)
                    .map_err(|error| RollbackFailure::WrittenNotStarted(error.to_string()))
            });
        match rollback {
            Ok(()) => Restart::RolledBack(refused),
            Err(rollback) => Restart::Stranded { refused, rollback },
        }
    }

    /// The rows as the store lists them, or the error that stopped the read.
    fn list(&mut self) -> Result<Vec<ProxyConfig>, String> {
        self.store_mut()
            .and_then(|store| store.list().map_err(|error| error.to_string()))
    }

    /// Drains the engine's lines into the log store, each tagged with the
    /// config it names, and hands back the same lines as the console keeps
    /// them: only what this visit brought, so the ring grows by the delta.
    fn ingest_logs(&mut self, rows: &[ProxyConfig]) -> Vec<console::Line> {
        let lines = self.engine.drain_log_lines();
        if lines.is_empty() {
            return Vec::new();
        }
        let tags = LogTagIndex::build(rows);
        // The store may evict a line as it takes one, so what it holds is not
        // what arrived; a scratch ring of the visit's own size is.
        let mut fresh = LogStore::with_capacity(lines.len());
        for line in &lines {
            self.logs.push_raw(line, &tags);
            fresh.push_raw(line, &tags);
        }
        fresh.all().iter().map(console::line_of).collect()
    }

    /// One visit to the engine, on the poll's cadence: is the binary there,
    /// what did it write, who is connected, what has moved, and how are its
    /// processes. Each read is bounded and off the UI thread.
    fn poll(&mut self) -> Msg {
        let binary =
            manyproxy_core::resolve_engine_binary()
                .map(|_| ())
                .map_err(|error| match error {
                    manyproxy_core::EngineError::MissingBinary { binary, searched } => {
                        (binary, searched)
                    }
                    // Any other refusal names the same file and the folder looked in.
                    other => {
                        let searched = manyproxy_core::current_app_dir().map_or_else(
                            || t!("notice.engine.no-app-dir").to_owned(),
                            |dir| dir.display().to_string(),
                        );
                        (
                            manyproxy_core::engine_binary_file_name(),
                            tf!(
                                "notice.engine.other-error",
                                searched = searched,
                                other = other
                            ),
                        )
                    }
                });
        let crashed: HashSet<String> = self.engine.ids_on_crashed_shards().into_iter().collect();
        let rows = self.list().unwrap_or_default();
        let lines = self.ingest_logs(&rows);
        // The controllers poll over loopback, two seconds each, eight for the
        // lot; a serving engine has at least one.
        let mut conns: Vec<console::Conn> = Vec::new();
        for (target, result) in manyproxy_core::poll_clash_targets(
            &self.engine.live_clash_targets(),
            manyproxy_core::CLASH_PER_CORE_TIMEOUT,
            manyproxy_core::CLASH_TOTAL_DEADLINE,
        ) {
            if let Ok(entries) = result {
                conns.extend(
                    entries
                        .iter()
                        .map(|entry| console::conn_of(&target.core, entry)),
                );
            }
        }
        let traffic = self
            .store_mut()
            .ok()
            .and_then(|store| store.traffic_totals().ok())
            .unwrap_or_default();
        // One sample a poll, over the engine's own children only.
        let live: Vec<(String, u32)> = self
            .engine
            .shard_processes()
            .into_iter()
            .filter_map(|(label, pid)| pid.map(|pid| (label, pid)))
            .collect();
        manyproxy_core::fold_shard_samples(
            &mut self.rings,
            &mut self.baselines,
            &live,
            &manyproxy_core::win32_process_sample,
            std::time::Instant::now(),
        );
        let processes: Vec<(String, Option<(f32, f32)>)> = self
            .engine
            .shard_processes()
            .into_iter()
            .map(|(label, _)| {
                let ring = self.rings.get(&label);
                let sample = ring.map(|ring| {
                    (
                        ring.cpu.last().copied().unwrap_or(0.0),
                        ring.ram.last().copied().unwrap_or(0.0),
                    )
                });
                (label, sample)
            })
            .collect();
        // The library file's size. A test's library is in memory, so a test
        // never reads the machine's own file.
        let database_bytes = if cfg!(test) {
            None
        } else {
            std::fs::metadata(Store::default_path())
                .ok()
                .map(|meta| meta.len())
        };
        Msg::Polled(Box::new(PollReply {
            binary,
            lines,
            conns,
            traffic,
            crashed,
            processes,
            database_bytes,
            now: manyproxy_core::now_unix(),
            started_at: self.started_at,
        }))
    }

    /// One batch, in one visit to the engine. A Start hands core's additive
    /// path only the rows that are not serving yet, so a running row is
    /// skipped rather than re-applied, and reports the rows the engine
    /// applied; the rest are named as failed. A Stop goes row by row through
    /// the one stop core offers for a set: `stop_all_result` would also stop
    /// the rows the user did not select. Every snapshotted row no longer
    /// serving counts as stopped, running or not before.
    fn batch(
        &mut self,
        verb: BatchVerb,
        ids: Vec<String>,
        generations: HashMap<String, u64>,
    ) -> Msg {
        let now = manyproxy_core::now_unix();
        let open = |library: &mut Option<Result<Store, String>>| {
            library
                .get_or_insert_with(|| {
                    Store::open_file(&Store::default_path()).map_err(|error| error.to_string())
                })
                .as_mut()
                .map_err(|error| error.clone())
                .and_then(|store| store.list().map_err(|error| error.to_string()))
        };
        let (applied, failed): (Vec<String>, Vec<(String, String)>) = match verb {
            // Delete never joins a batch: the enum carries it for the row
            // menu alone, whose delete is a single immediate `Job::Delete`.
            BatchVerb::Delete => (Vec::new(), Vec::new()),
            BatchVerb::Start => match open(&mut self.library) {
                Err(error) => (
                    Vec::new(),
                    ids.iter().map(|id| (id.clone(), error.clone())).collect(),
                ),
                Ok(rows) => {
                    self.sync_engine_presets();
                    let configs: Vec<ProxyConfig> = ids
                        .iter()
                        .filter_map(|id| rows.iter().find(|row| &row.id == id).cloned())
                        .collect();
                    let mut allowed = Vec::with_capacity(configs.len());
                    let mut blocked = Vec::new();
                    for config in &configs {
                        if let Some(words) = self.chain_direct_error(config) {
                            blocked.push((
                                config.id.clone(),
                                EngineError::BadPreset {
                                    name: config.name.clone(),
                                    detail: words,
                                },
                            ));
                        } else {
                            allowed.push(config.clone());
                        }
                    }
                    let mut outcome = self.engine.start_many_additive(&allowed, true);
                    outcome.failed.extend(blocked);
                    let id_of = |name: &str| {
                        configs
                            .iter()
                            .find(|row| row.name == name)
                            .map_or(name, |row| row.id.as_str())
                            .to_owned()
                    };
                    match outcome.error {
                        // An engine-level refusal names no row: every row the
                        // engine did not apply is refused, for that reason.
                        Some(error) => (
                            outcome.applied.clone(),
                            ids.iter()
                                .filter(|id| !outcome.applied.contains(id))
                                .map(|id| (id.clone(), error.to_string()))
                                .collect(),
                        ),
                        None => (
                            outcome.applied.clone(),
                            outcome
                                .failed
                                .iter()
                                .map(|(name, error)| (id_of(name), error.to_string()))
                                .collect(),
                        ),
                    }
                }
            },
            BatchVerb::Stop => {
                let mut applied = Vec::new();
                let mut failed = Vec::new();
                for id in &ids {
                    let (_, error) = self.engine.stop_one_result(id);
                    match error {
                        // A refusal that left the row serving is a failure;
                        // one against a row already stopped is still stopped.
                        Some(error) if self.engine.is_running(id) => {
                            failed.push((id.clone(), error.to_string()));
                        }
                        Some(_) | None => applied.push(id.clone()),
                    }
                }
                (applied, failed)
            }
            BatchVerb::Test => {
                let outcome = self.probe_ids(&ids, now, true);
                return Msg::Batch {
                    verb,
                    applied: outcome.applied,
                    failed: outcome.failed,
                    generations,
                    running: ids
                        .iter()
                        .filter(|id| self.engine.is_running(id))
                        .cloned()
                        .collect(),
                    health: outcome.health,
                    history: outcome.history,
                };
            }
        };
        Msg::Batch {
            verb,
            applied,
            failed,
            generations,
            running: ids
                .iter()
                .filter(|id| self.engine.is_running(id))
                .cloned()
                .collect(),
            health: HashMap::new(),
            history: HashMap::new(),
        }
    }

    /// Runs URL-test probes for `ids`, records outcomes in memory and in the
    /// store, and returns fresh verdicts and history for each requested id.
    /// `stoppable` is the batch Test's `true`: it resets and reads
    /// [`Worker::stop_tests`], so `Stop testing` ends it between rows. A
    /// caller that owns no batch state (the background reprobe, the lone row
    /// probe) passes `false` and leaves the shared flag alone.
    fn probe_ids(&mut self, ids: &[String], now: i64, stoppable: bool) -> ProbeOutcome {
        let open = |library: &mut Option<Result<Store, String>>| {
            library
                .get_or_insert_with(|| {
                    Store::open_file(&Store::default_path()).map_err(|error| error.to_string())
                })
                .as_mut()
                .map_err(|error| error.clone())
                .and_then(|store| store.list().map_err(|error| error.to_string()))
        };
        let (applied, failed) = match open(&mut self.library) {
            Err(error) => (
                Vec::new(),
                ids.iter().map(|id| (id.clone(), error.clone())).collect(),
            ),
            Ok(rows) => {
                let configs: Vec<ProxyConfig> = ids
                    .iter()
                    .filter_map(|id| rows.iter().find(|row| &row.id == id).cloned())
                    .collect();
                let test_url = self
                    .store_mut()
                    .ok()
                    .and_then(|store| store.test_url())
                    .unwrap_or_else(|| DEFAULT_TEST_URL.to_owned());
                // A fresh batch clears the flag a last one left, so Stop
                // testing stops the batch it was pressed in and none after.
                if stoppable {
                    self.stop_tests
                        .store(false, std::sync::atomic::Ordering::SeqCst);
                }
                let prober = self.prober();
                let outcomes = if stoppable {
                    manyproxy_core::test_all_stoppable(
                        &configs,
                        &test_url,
                        prober.as_ref(),
                        &self.stop_tests,
                    )
                } else {
                    manyproxy_core::test_all(&configs, &test_url, prober.as_ref())
                };
                let mut applied = Vec::new();
                let mut failed = Vec::new();
                for outcome in &outcomes {
                    self.health.record_outcome(outcome);
                    let id = outcome.sample.config_id.clone();
                    match outcome.success {
                        Some(_) => applied.push(id),
                        None => failed.push((
                            id,
                            outcome
                                .sample
                                .error
                                .clone()
                                .unwrap_or_else(|| t!("notice.probe.no-answer").to_owned()),
                        )),
                    }
                }
                // A store that refuses the history keeps this session's
                // verdict: the probe did run, and the inspector may say so.
                let snapshots: Vec<HealthSnapshot> = outcomes
                    .iter()
                    .map(|outcome| HealthSnapshot {
                        config_id: outcome.sample.config_id.clone(),
                        at: outcome.sample.at,
                        kind: outcome.sample.kind.as_str().to_owned(),
                        latency_ms: outcome.sample.latency_ms,
                        error: outcome.sample.error.clone(),
                    })
                    .collect();
                if let Ok(store) = self.store_mut() {
                    let _ = store.save_health_snapshots(&snapshots);
                }
                (applied, failed)
            }
        };
        let health = ids
            .iter()
            .map(|id| (id.clone(), self.health.status(id)))
            .collect();
        let since = now.saturating_sub(90 * 86_400);
        let history = ids
            .iter()
            .map(|id| {
                let entries = self
                    .store_mut()
                    .ok()
                    .and_then(|store| store.load_health_history(id, Some(since)).ok())
                    .unwrap_or_default();
                (id.clone(), entries)
            })
            .collect();
        ProbeOutcome {
            health,
            history,
            applied,
            failed,
        }
    }

    fn reprobe(&mut self, ids: Vec<String>) -> Msg {
        let now = manyproxy_core::now_unix();
        let crashed: HashSet<String> = self.engine.ids_on_crashed_shards().into_iter().collect();
        let live_ids: Vec<String> = ids
            .into_iter()
            .filter(|id| self.engine.is_running(id) && !crashed.contains(id))
            .collect();
        if live_ids.is_empty() {
            return Msg::Reprobed {
                health: HashMap::new(),
                history: HashMap::new(),
            };
        }
        let outcome = self.probe_ids(&live_ids, now, false);
        Msg::Reprobed {
            health: outcome.health,
            history: outcome.history,
        }
    }

    #[cfg(not(test))]
    fn prober(&self) -> Box<dyn manyproxy_core::HealthProber + Send + Sync> {
        Box::new(manyproxy_core::RealHealthProber::default())
    }

    #[cfg(test)]
    fn prober(&self) -> Box<dyn manyproxy_core::HealthProber + Send + Sync> {
        self.test_prober
            .as_ref()
            .map(|prober| prober.clone_box())
            .unwrap_or_else(|| Box::new(manyproxy_core::RealHealthProber::default()))
    }

    /// Brings back what was serving at the last exit, once, on the first
    /// list. A config comes back only with the app-wide `Restore on launch`
    /// setting on and its own switch on; one bound beyond the machine waits
    /// for its confirm and starts nothing yet. A row the engine refuses is
    /// named, never counted as started, and never switched. Returns too
    /// how many configs the snapshot still named, for the unclean-exit
    /// notice: the last exit was not an orderly one, so the snapshot may
    /// name processes that never stopped.
    fn restore(&mut self, rows: &[ProxyConfig], settings: &Settings) -> (LaunchRestore, usize) {
        let mut restored = LaunchRestore {
            started: Vec::new(),
            failed: Vec::new(),
            gated: Vec::new(),
        };
        // The snapshot is read whatever the setting says: the unclean-exit
        // notice counts what the last exit left marked, restore or not.
        let snapshot = match self.store_mut() {
            Ok(store) => store.load_running_snapshot(),
            Err(_) => return (restored, 0),
        };
        let snapshotted = snapshot.len();
        if !settings.restore_running {
            return (restored, snapshotted);
        }
        let (now, gated) = partition_restore(rows, &snapshot);
        restored.gated = gated;
        for row in now {
            let started = self.engine.start_one_confirmed(&row).is_ok();
            // The switch is already on, or the row would not be here: a
            // restore never turns one back on (the fix at `2b226cc`).
            if started {
                restored.started.push(row.id.clone());
            } else {
                restored.failed.push(row.name.clone());
            }
        }
        (restored, snapshotted)
    }

    fn rows(&mut self) -> Msg {
        let now = manyproxy_core::now_unix();
        let since = now.saturating_sub(90 * 86_400);
        let listed = self.store_mut().and_then(|store| {
            let (layout, panes) = (store.library_column_layout(), store.pane_layout());
            let group_counts = store.group_counts().unwrap_or_default();
            let groups = store.list_groups().unwrap_or_default();
            let traffic = store.traffic_totals().unwrap_or_default();
            let presets = store.list_presets().unwrap_or_default();
            let global_preset_id = store
                .global_preset_id()
                .unwrap_or_else(|_| GLOBAL_PRESET_BYPASS_LAN_ID.to_owned());
            let rule_sets = store.list_rule_sets().unwrap_or_default();
            let snapshots = store.load_health_snapshots().unwrap_or_default();
            let settings = Settings::read(store);
            // Read here, where the library is already open: an absent key is
            // dirty, so a fresh store boots assuming the last exit was not
            // an orderly one.
            let clean_exit = store.last_clean_exit();
            // The migration's note is spent on this read. There is no public
            // meta delete, so the key is emptied: the notice is shown once
            // per library, whatever a later boot reads.
            let upgrade_removed_rows = store
                .get_meta(Store::META_UPGRADE_REMOVED_ROWS_V8)
                .ok()
                .flatten()
                .and_then(|raw| upgrade_removed_rows(&raw));
            if upgrade_removed_rows.is_some() {
                let _ = store.set_meta(Store::META_UPGRADE_REMOVED_ROWS_V8, "");
            }
            store
                .list()
                .map(|rows| {
                    let history = rows
                        .iter()
                        .map(|row| {
                            (
                                row.id.clone(),
                                store
                                    .load_health_history(&row.id, Some(since))
                                    .unwrap_or_default(),
                            )
                        })
                        .collect();
                    (
                        rows,
                        layout,
                        panes,
                        group_counts,
                        groups,
                        traffic,
                        presets,
                        global_preset_id,
                        rule_sets,
                        snapshots,
                        settings,
                        history,
                        clean_exit,
                        upgrade_removed_rows,
                    )
                })
                .map_err(|error| error.to_string())
        });
        match listed {
            Ok((
                rows,
                layout,
                panes,
                group_counts,
                groups,
                traffic,
                presets,
                global_preset_id,
                rule_sets,
                snapshots,
                settings,
                history,
                clean_exit,
                upgrade_removed_rows,
            )) => {
                // The sweep shells out to netstat; the test suite proves nothing
                // by reaping the runner's process table.
                #[cfg(not(test))]
                if !self.reaped {
                    self.reaped = true;
                    let ports: Vec<u16> = rows.iter().map(|row| row.port).collect();
                    // The report is dropped, as the old interface dropped
                    // it: the reap acts on its own and says nothing. Showing
                    // what it closed is work for a later task.
                    production_startup_reap(&ports);
                }
                if !self.hydrated {
                    self.health.hydrate(&snapshots);
                    self.hydrated = true;
                }
                self.ingest_logs(&rows);
                self.sync_engine_presets();
                // Once, on the first list: bring back what was serving at
                // the last exit, behind both switches. With the exit before
                // it not clean, the snapshot's count rides the reply for
                // the boot's one unclean-exit notice.
                let (restored, snapshotted) = if self.restored {
                    (None, 0)
                } else {
                    self.restored = true;
                    let (restored, snapshotted) = self.restore(&rows, &settings);
                    (Some(Box::new(restored)), snapshotted)
                };
                let unclean_exit_snapshot = if restored.is_some() && !clean_exit {
                    snapshotted
                } else {
                    0
                };
                let health = rows
                    .iter()
                    .map(|row| (row.id.clone(), self.health.status(&row.id)))
                    .collect();
                let logs = rows
                    .iter()
                    .map(|row| {
                        let mut records = self.logs.for_config(&row.id);
                        let tail = records.split_off(records.len().saturating_sub(5));
                        (
                            row.id.clone(),
                            tail.into_iter()
                                .map(|record| record.message.clone())
                                .collect(),
                        )
                    })
                    .collect();
                let running = rows
                    .iter()
                    .filter(|row| self.engine.is_running(&row.id))
                    .map(|row| row.id.clone())
                    .collect();
                Msg::Rows(Box::new(RowsReply {
                    rows,
                    running,
                    layout,
                    panes,
                    group_counts,
                    groups,
                    traffic,
                    health,
                    history,
                    logs,
                    presets,
                    global_preset_id,
                    rule_sets,
                    settings,
                    now,
                    error: None,
                    restored,
                    unclean_exit_snapshot: (unclean_exit_snapshot > 0)
                        .then_some(unclean_exit_snapshot),
                    upgrade_removed_rows,
                }))
            }
            Err(error) => Msg::Rows(Box::new(RowsReply {
                rows: Vec::new(),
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
                error: Some(error),
                restored: None,
                unclean_exit_snapshot: None,
                upgrade_removed_rows: None,
            })),
        }
    }
}

/// The window's state: the library as last read, and what the engine said last.
pub struct App {
    rows: Vec<ProxyConfig>,
    running: HashSet<String>,
    /// The set, the anchor and the focus, as the kit keeps them: the set and
    /// the anchor in `selected`, the focus in `cursor`.
    table: TableState,
    /// The one column layout: order, visibility and widths. Everything the
    /// table shows about its columns is derived from this on every view.
    layout: ColumnLayout,
    /// Row ids in the order the table shows them: the store's order, sorted by
    /// the header's sort. Rebuilt by [`App::sync`] whenever rows or sort change.
    /// The selection's order, and never narrowed by a filter: a hidden
    /// selected row still counts and still acts.
    sorted: Vec<String>,
    /// The row ids the filter keeps, in `sorted` order. The table shows these.
    visible: Vec<String>,
    /// The search haystack, rebuilt with the rows: every documented field and
    /// never a credential.
    search_index: Vec<RowSearchIndex>,
    /// The filter row's query. View state over the rows; it never reaches the
    /// worker.
    query: FilterQuery,
    /// The Filter menu's group facet. Core's query has no group set (the nav
    /// owns the scope), so this narrows within the scope beside it.
    group_filter: std::collections::BTreeSet<String>,
    /// The search field's text, kept beside the query so the caret survives a
    /// repaint.
    search_edit: TextEdit,
    /// The nav's scope, and what the nav has selected: a scope, or a footer
    /// destination.
    scope: LibraryScope,
    /// Every group record, manual and linked alike, as the worker last read
    /// them: the nav's one list, the group strip and the manager's list.
    pub(crate) groups: Vec<Group>,
    /// Each group's row count by id, oldest id first, then the reserved
    /// Ungrouped bucket (`id ""`) when it holds rows.
    group_counts: Vec<(String, String, usize)>,
    /// Per-row traffic totals, for the group strip and the inspector's
    /// session section.
    traffic: HashMap<String, (u64, u64)>,
    /// The latest probe verdict per row, from the worker.
    health: HashMap<String, RowHealth>,
    /// Each row's probe history, oldest first, as the worker read it.
    history: HashMap<String, Vec<HealthHistoryEntry>>,
    /// The last five engine lines per row.
    logs: HashMap<String, Vec<String>>,
    /// When a serving row started, in Unix seconds, so the session section can
    /// say since when and for how long.
    started_at: HashMap<String, i64>,
    /// Preset names by id, for the route section and the search index.
    /// Derived from `presets` whenever a reply lands.
    preset_names: HashMap<String, String>,
    /// The routing presets, as the worker last read them: the manager's list.
    pub(crate) presets: Vec<RoutePreset>,
    /// The active global default routing preset id (built-in or custom).
    pub(crate) global_preset_id: String,
    /// The rule sets staged, as the worker last read them.
    pub(crate) rule_sets: Vec<RuleSetRow>,
    /// The inspector sections the user folded shut.
    inspector_closed: HashSet<&'static str>,
    /// The inspector's More menu is open.
    inspector_more: bool,
    /// The console's view and scope. The console task fills the dock; the
    /// inspector's console link sets both before it opens.
    console_scope: ConsoleScope,
    console_tab: ConsoleTab,
    status_menu: bool,
    protocol_menu: bool,
    filter_menu: bool,
    /// Each chain row's first hop, by name, keyed by row id. Rebuilt by
    /// [`App::sync`] with the rows, so a cell never parses params. A chain is
    /// as live as its exit, and the exit's own health arrives with the poll;
    /// until then the chain's own row gives its phase.
    via: HashMap<String, String>,
    /// Each row's upstream as the Upstream column shows it, keyed by row id.
    /// Rebuilt by [`App::sync`], so a cell never parses params.
    upstreams: HashMap<String, String>,
    /// The width an unset Name column lays out at: the library's widest
    /// nameplate. Measured by [`App::sync`], never by the frame.
    name_width: f32,
    /// The column whose header last sorted descending, so the next click on
    /// it can clear the sort instead of restarting the kit's flip.
    sort_descending_on: Option<ColumnId>,
    /// The Columns sheet is open.
    sheet: bool,
    notice: Option<Notice>,
    confirm: Option<Confirm>,
    /// The last batch: in flight until its reply lands, then its result,
    /// until the selection changes.
    batch: Option<BatchRun>,
    /// The batch bar's More menu is open.
    more: bool,
    /// The row whose More menu is open, and the point it was opened at: its
    /// own More button, or the right-click on the row.
    row_menu: Option<(String, rune::PointerPress)>,
    /// Latest request generation per row id. A reply carries the generation it
    /// was sent with, and an older one loses: Start then Stop must end Stopped.
    fence: HashMap<String, u64>,
    /// The nav's open state and width, and the inspector's. The user's, and
    /// persisted.
    nav_pane: PaneState,
    inspector: PaneState,
    /// What the nav has selected.
    nav: NavSelection,
    /// Whether the console stands open, and how tall.
    console_open: bool,
    console_height: f32,
    /// The split's last laid-out height, for the divider's changes.
    console_span: Option<f32>,
    /// The console's log ring, oldest first, capped at the newest
    /// [`console::RING`]; `console_frozen` is the snapshot Pause took.
    console_ring: Vec<console::Line>,
    console_frozen: Option<Vec<console::Line>>,
    /// The Logs tab's level filter; `None` is every level.
    console_level: Option<manyproxy_core::LogLevel>,
    console_level_menu: bool,
    /// The live connections the last poll brought.
    console_conns: Vec<console::Conn>,
    /// The connection whose destination was last copied, by its copy key.
    console_copied: Option<usize>,
    /// The engine's state as the bar reads it. It starts `Loading` and the
    /// first poll settles it; a scene seeds the state it shows.
    engine: Engine,
    /// The rows on a crashed shard, from the last poll: the fact that makes a
    /// row Failed.
    crashed: HashSet<String>,
    /// The engine's shards and each one's last CPU and memory sample.
    engine_processes: Vec<(String, Option<(f32, f32)>)>,
    database_bytes: Option<u64>,
    /// A probe batch is in flight; `Stop testing` is live.
    testing: bool,
    test_menu: bool,
    /// The worker's clock as of the last reply that carried one, in Unix
    /// seconds. Every relative figure a view paints is measured from this:
    /// the console's uptime, the inspector's serving-since and last-probe, the
    /// nav's freshness. `None` before the first reply, and then a view says so
    /// rather than reading a clock of its own.
    now: Option<i64>,
    /// When the app opened, for the runtime line's uptime.
    launched_at: Option<i64>,
    /// When the next engine poll is due, in seconds since start; `None`
    /// when nothing is scheduled.
    poll_due: Option<f64>,
    /// When the next periodic serving-row re-probe is due, in seconds since
    /// start; `None` until polling starts.
    reprobe_due: Option<f64>,
    /// Whether the app polls the engine at all. `run()` arms it once the
    /// window is ready; a harness or a scene never does, so a test's job
    /// queue holds exactly the jobs the test sent.
    polling: bool,
    /// A standing banner between the band and the slot, when the data folder
    /// refused a write.
    banner: Option<String>,
    /// The pane layout last seen by [`App::poll_panes`], so a change arms
    /// the settle deadline once and a drag that keeps moving re-arms it,
    /// while the frames between moves leave it running down.
    seen_panes: PaneLayout,
    /// The pane layout last sent to the worker.
    saved_panes: PaneLayout,
    /// When the unsettled pane layout is due to be saved, in seconds since
    /// start; `None` when nothing is pending.
    panes_due: Option<f64>,
    /// The row pitch: comfortable or compact, from the Settings card and the
    /// palette.
    pub(crate) density: Density,
    /// The stored settings, as the worker last read them: the window's
    /// appearance among them. Until the first reply these are the store's
    /// own defaults.
    pub(crate) settings: Settings,
    /// The settings the store holds as of the last reply, so the poll can
    /// tell a text size the user is still dragging from a saved one.
    saved_settings: Settings,
    /// The text size the poll last saw, and when an unsettled one is due to
    /// be saved; `None` when nothing is pending. As `seen_panes` and
    /// `panes_due` are for the panes.
    settings_seen: TextSize,
    settings_due: Option<f64>,
    /// The Settings page: what the user folded, typed and searched, and the
    /// refusal a card shows until its next write lands.
    pub(crate) settings_page: settings::Page,
    /// The command palette: the kit's `Combobox` state, open or closed with
    /// its search and highlight.
    pub(crate) palette: ComboboxState,
    /// The kit's widths that disagree with the layout as last read by
    /// [`App::poll_columns`], so a drag that keeps moving re-arms the deadline
    /// while the frames between moves leave it running down.
    widths_dragged: Option<Vec<(usize, Option<f32>)>>,
    /// When the unsettled column widths are due to be saved, in seconds since
    /// start; `None` when nothing is pending.
    widths_due: Option<f64>,
    /// The Add and Edit dialog's draft. It lives here whether or not a dialog
    /// is open, so a field's `on_edit` accessor is always valid.
    form: forms::ConfigForm,
    /// Which surface opened the editor, and `None` when no editor is open.
    editor: Option<forms::EditorKind>,
    /// A commit is in flight; the dialog stays open until its reply lands.
    committing: bool,
    /// The first-run plate: its paste field, and what the last paste became.
    pub(crate) plate: first_run::Plate,
    /// Whether the library has held a config in this session. The first-run
    /// lesson shows only until one exists; after that an empty library is the
    /// emptied plate. Nothing persists this across launches: the store does
    /// not say whether a library has ever held a config.
    ever_had_configs: bool,
    /// Whether the plate has asked for the keyboard. It asks once, on the
    /// first empty reply, so a later read never pulls it back.
    plate_focus_asked: bool,
    /// Whether the latest library load failed. Suppresses the first-run plate
    /// until a subsequent load succeeds so a broken DB never looks empty.
    load_failed: bool,
    /// The import preview: the intake waiting for its commit, and what it
    /// parses to. `None` when no preview is open.
    pub(crate) preview: Option<forms::import::Preview>,
    /// An import is on its way to the worker; a second press sends nothing.
    importing: bool,
    /// The group manager's draft. It lives here whether or not the dialog
    /// is open, like the config form.
    pub(crate) group_form: forms::GroupForm,
    /// The group manager is open.
    pub(crate) groups_open: bool,
    /// A group write is in flight.
    group_committing: bool,
    /// The preset manager's draft: the preset being added or edited, with its
    /// rules. It lives here whether or not the manager is open.
    pub(crate) preset_form: forms::PresetForm,
    /// The rule editor's draft. It lives here whether or not the editor is
    /// open, like the config form, so a field's accessor is always valid.
    pub(crate) rule_draft: forms::RuleDraft,
    /// The preset manager is open.
    pub(crate) presets_open: bool,
    /// The rule editor is open, over the manager.
    pub(crate) rule_editor: bool,
    /// The draft dialog's import door is open: the paste field shows.
    pub(crate) preset_import_open: bool,
    /// The manager's Quick Starters collapsible is open.
    pub(crate) preset_starters_open: bool,
    /// A preset write is in flight.
    preset_committing: bool,
    /// The attach dialog: the config it attaches a preset to. `None` when it
    /// is closed.
    pub(crate) attaching: Option<String>,
    /// The Move-to-group picker: the row it moves. `None` when it is closed.
    pub(crate) moving: Option<String>,
    /// Each group's share of the batch in flight, until the last one lands
    /// and the batch is said in one toast.
    pub(crate) refresh_results: Vec<forms::sub::RefreshResult>,
    /// The ids of the groups with a refresh in flight, so a second press on
    /// the same group joins the fetch that is running.
    pub(crate) refreshing: HashSet<String>,
    /// When the next due-group check runs, in seconds since start.
    /// Only armed while the app polls: a scene or a test never auto-fetches.
    due_check_at: Option<f64>,
    /// The toasts: what just happened, and what each one still offers.
    toasts: Toasts,
    /// Set by the toast region's press observer, which runs before the
    /// table's, and taken by the table's: a press on a toast never clears the
    /// selection.
    press_on_toast: bool,
    /// The tray's thread, when `run` made one: a headless run and the tests
    /// have none, and the tray is a real window's to prove.
    tray_tx: Option<Sender<tray::ToTray>>,
    /// What was last sent to the tray, so a frame at rest sends nothing.
    tray_sent: Option<tray::ToTray>,
    /// What the taskbar button last said, for the same reason.
    taskbar_sent: Option<tray::TaskbarState>,
    /// The window's own handle, for bringing it forward from the frame:
    /// a handler or a poll holds none, and the kit's `Tx` cannot show a
    /// hidden window.
    window: Option<rune::WindowHandle>,
    /// The window placement last seen by [`App::poll_geometry`], so a move
    /// or a resize arms the settle deadline once and a drag that keeps
    /// moving re-arms it, while the frames between moves leave it running
    /// down.
    seen_placement: Option<rune::WindowPlacement>,
    /// When the unsettled window placement is due to be saved, in seconds
    /// since start; `None` when nothing is pending.
    geometry_due: Option<f64>,
    /// The geometry last sent to the worker, so a settled shape is saved
    /// once and the idle frames after it send nothing.
    saved_geometry: Option<WindowGeometry>,
    /// Set when a handler asked for the window to come forward; the frame's
    /// poll calls the handle and clears it.
    show_window: bool,
    /// The appearance the window last painted in, for the tray's icon,
    /// which is drawn off the frame and reads no `Cx`.
    dark: bool,
    /// Why there is no tray on this platform, once the tray's thread said
    /// so: closing has nothing to hide to, and the reason is shown.
    tray_missing: Option<String>,
    /// The notifications this run decided on, newest last. No run has a
    /// notification area in this build, so the decision lands here.
    posted: notify::Posted,
    jobs: Sender<Job>,
}

impl App {
    fn new(jobs: Sender<Job>) -> App {
        App {
            rows: Vec::new(),
            running: HashSet::new(),
            table: TableState::new().multi_select(true),
            layout: ColumnLayout::default(),
            sorted: Vec::new(),
            visible: Vec::new(),
            search_index: Vec::new(),
            query: FilterQuery::default(),
            group_filter: std::collections::BTreeSet::new(),
            search_edit: TextEdit::default(),
            scope: LibraryScope::All,
            groups: Vec::new(),
            group_counts: Vec::new(),
            traffic: HashMap::new(),
            health: HashMap::new(),
            history: HashMap::new(),
            logs: HashMap::new(),
            started_at: HashMap::new(),
            preset_names: HashMap::new(),
            presets: Vec::new(),
            global_preset_id: GLOBAL_PRESET_BYPASS_LAN_ID.to_owned(),
            rule_sets: Vec::new(),
            inspector_closed: HashSet::new(),
            inspector_more: false,
            console_scope: ConsoleScope::All,
            console_tab: ConsoleTab::Logs,
            status_menu: false,
            protocol_menu: false,
            filter_menu: false,
            via: HashMap::new(),
            upstreams: HashMap::new(),
            name_width: ColumnId::Name.min_width(),
            sort_descending_on: None,
            sheet: false,
            notice: None,
            confirm: None,
            batch: None,
            more: false,
            row_menu: None,
            fence: HashMap::new(),
            nav_pane: PaneState::new(220.0).range(176.0, 320.0).collapsed(),
            inspector: PaneState::new(300.0).range(260.0, 420.0).collapsed(),
            nav: NavSelection::Scope(LibraryScope::All),
            console_open: false,
            console_height: 240.0,
            console_span: None,
            console_ring: Vec::new(),
            console_frozen: None,
            console_level: None,
            console_level_menu: false,
            console_conns: Vec::new(),
            console_copied: None,
            engine: Engine::Loading,
            crashed: HashSet::new(),
            engine_processes: Vec::new(),
            database_bytes: None,
            testing: false,
            test_menu: false,
            launched_at: None,
            now: None,
            poll_due: None,
            reprobe_due: None,
            polling: false,
            banner: None,
            seen_panes: PaneLayout::default(),
            saved_panes: PaneLayout::default(),
            panes_due: None,
            density: Density::default(),
            settings: Settings::default(),
            saved_settings: Settings::default(),
            settings_seen: TextSize::default(),
            settings_due: None,
            settings_page: settings::Page::default(),
            palette: ComboboxState::default(),
            widths_dragged: None,
            widths_due: None,
            form: forms::ConfigForm::blank(),
            editor: None,
            committing: false,
            plate: first_run::Plate::default(),
            ever_had_configs: false,
            plate_focus_asked: false,
            load_failed: false,
            preview: None,
            importing: false,
            group_form: forms::GroupForm::blank(),
            groups_open: false,
            group_committing: false,
            preset_form: forms::PresetForm::blank(),
            rule_draft: forms::RuleDraft::default(),
            presets_open: false,
            rule_editor: false,
            preset_import_open: false,
            preset_starters_open: false,
            preset_committing: false,
            attaching: None,
            moving: None,
            refresh_results: Vec::new(),
            refreshing: HashSet::new(),
            due_check_at: None,
            toasts: Toasts::default(),
            press_on_toast: false,
            tray_tx: None,
            tray_sent: None,
            taskbar_sent: None,
            window: None,
            seen_placement: None,
            geometry_due: None,
            saved_geometry: None,
            show_window: false,
            dark: true,
            tray_missing: None,
            posted: notify::Posted::default(),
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
        self.name_width = self.measure_name_column();
        // A stored Name width past the library's widest nameplate is dead
        // space: a Fit measured over rows since deleted, or a library
        // replaced by an import. Released to auto, which is the width the
        // rows need; a width at or under the nameplate is the user's and stays.
        if self.layout.is_custom(ColumnId::Name)
            && self.layout.width(ColumnId::Name) > self.name_width + 0.5
        {
            self.layout.reset_width(ColumnId::Name);
            self.send(Job::SaveLayout {
                layout: self.layout,
            });
        }
        columns::reconcile(&mut self.table, &self.layout);
        self.via = columns::first_hops(&self.rows);
        self.upstreams = columns::upstreams(&self.rows);
        let mut sorted = self.rows.clone();
        if let Some((column, direction)) = self.table.sort() {
            if let Some(column) = ColumnId::from_id(column) {
                let (empty_pairs, empty_text) = (HashMap::new(), HashMap::new());
                let context = manyproxy_core::SortContext {
                    health: &self.health,
                    data_traffic: &empty_pairs,
                    totals: &self.traffic,
                    out_ips: &empty_text,
                    upstreams: &self.upstreams,
                };
                columns::sort_rows(&mut sorted, column, direction, &context, &self.running);
            }
        }
        self.sorted = sorted.into_iter().map(|row| row.id).collect();
        self.reindex();
        self.visible = self.visible_ids();
    }

    /// The width an unset Name column lays out at: the library's widest
    /// nameplate, name and caption both, with the cell's padding and a
    /// little air. Measured over every row, as Fit measures, so a filter
    /// never makes the column jump; kept to the column's floor and ceiling.
    fn measure_name_column(&self) -> f32 {
        let kit = scaled_kit(false, self.settings.text_size);
        let fold = columns::Fold::of(&self.layout, self.density);
        let widest = self
            .rows
            .iter()
            .map(|row| {
                let caption = fold
                    .caption(row, self.via(&row.id))
                    .map(|caption| rune::text::advance(&caption, columns::caption_style(kit)))
                    .unwrap_or(0.0);
                rune::text::advance(&row.name, columns::name_style(kit)).max(caption)
            })
            .fold(0.0, f32::max);
        (widest + FIT_CHROME).clamp(ColumnId::Name.min_width(), ColumnId::MAX_WIDTH)
    }

    /// Rebuilds the search haystack. A secret in params is not a field the
    /// index carries, so typing its bytes never matches a row.
    fn reindex(&mut self) {
        let group_names: HashMap<String, String> = self
            .groups
            .iter()
            .map(|group| (group.id.clone(), group.name.clone()))
            .collect();
        self.search_index = self.rows.iter().map(RowSearchIndex::of).collect();
        for (index, row) in self.rows.iter().enumerate() {
            self.search_index[index].enrich(
                row,
                &group_names,
                &self.preset_names,
                &self.running,
                &self.health,
            );
        }
    }

    /// The ids the query keeps, in table order. The query reads the same
    /// facts the rows paint from, so `Status=Failed` keeps exactly the rows
    /// the engine bar counted.
    fn visible_ids(&self) -> Vec<String> {
        // No latency mirror exists yet, so the Latency facet sees none: an
        // empty map costs no allocation.
        let empty_latency = HashMap::new();
        let facts = manyproxy_core::QueryFacts {
            running: &self.running,
            health: &self.health,
            crashed: &self.crashed,
            latency: &empty_latency,
        };
        let kept: HashSet<&str> = manyproxy_core::filter(
            &self.rows,
            &self.search_index,
            &facts,
            &self.scope,
            &self.query,
        )
        .into_iter()
        .filter_map(|index| self.rows.get(index))
        .filter(|row| {
            self.group_filter.is_empty() || self.group_filter.contains(row.group.as_str())
        })
        .map(|row| row.id.as_str())
        .collect();
        self.sorted
            .iter()
            .filter(|id| kept.contains(id.as_str()))
            .cloned()
            .collect()
    }

    /// The scope's total before search and facets: `M`.
    fn scope_total(&self) -> usize {
        manyproxy_core::scope_total(&self.rows, &self.scope)
    }

    /// The row with `id`, if it is still in the library.
    fn row(&self, id: &str) -> Option<&ProxyConfig> {
        self.rows.iter().find(|row| row.id == id)
    }

    /// The name a chain row's nameplate ends with: its first hop's row name,
    /// or the hop's own label when it is inline. `None` for a row that is not
    /// a chain, and for one whose nodes core refuses.
    fn via(&self, id: &str) -> Option<&str> {
        self.via.get(id).map(String::as_str)
    }

    /// A row's phase as the table reads it. Failed needs the crashed-shard
    /// fact, which the poll carries; Starting needs one no reply carries yet,
    /// so a row goes from Stopped to Serving on the engine's answer. The mark
    /// and the reserve both read this, so a row can never say one thing and
    /// show another.
    fn phase(&self, id: &str) -> RowPhase {
        RowPhase::of(self.running.contains(id), false, self.crashed.contains(id))
    }

    /// Row `i` as the table shows it: the `i`-th in sorted order.
    fn shown(&self, i: usize) -> Option<&ProxyConfig> {
        self.row(self.visible.get(i)?)
    }

    /// Applies `edit` to the layout and saves the result. Every sheet verb
    /// and every header drag goes through here, so nothing reaches the store
    /// without first changing the one layout. The reconcile in `sync` then
    /// overwrites whatever width the kit held from an earlier drag, so a sheet
    /// verb's width never loses to a stale one.
    fn edit_layout(&mut self, edit: impl FnOnce(&mut ColumnLayout)) {
        edit(&mut self.layout);
        self.sync();
        self.send(Job::SaveLayout {
            layout: self.layout,
        });
    }

    /// Folds the widths the kit holds into the layout and saves the result.
    /// Called from [`App::poll_columns`] once they have held still since the
    /// last change for `PANE_SETTLE`; never from a handler, so no gesture has
    /// to remember to commit a drag that ended somewhere else.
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
        let kit = base_kit(true);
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

    /// Start or stop the one selected row; a non-loopback bind asks first.
    /// This is the single Start button's path. With nothing selected the
    /// button has no row to act on, even if the keyboard cursor still sits
    /// on one: the set and the focus are independent reads.
    fn primary(&mut self) {
        if self.table.selected_len() != 1 {
            return;
        }
        let Some(id) = self.focus() else {
            return;
        };
        let verb = if self.running.contains(&id) {
            BatchVerb::Stop
        } else {
            BatchVerb::Start
        };
        self.row_action(id, verb);
    }

    /// Fails fast before sending `Job::Start` when a chain row's effective
    /// routing preset contains a `direct` rule, because DIRECT would bypass
    /// downstream chain hops.
    fn chain_direct_refusal(&self, config: &ProxyConfig) -> Option<String> {
        if !is_chain_protocol(&config.protocol) {
            return None;
        }
        let effective_id = config
            .preset_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .unwrap_or(self.global_preset_id.trim());
        if effective_id == GLOBAL_PRESET_PROXY_ALL_ID {
            return None;
        }
        let has_direct = if effective_id == GLOBAL_PRESET_BYPASS_LAN_ID {
            true
        } else {
            self.presets
                .iter()
                .find(|preset| preset.id == effective_id)
                .and_then(|preset| preset.rules().ok())
                .is_some_and(|rules| rules_contain_direct(&rules))
        };
        has_direct.then(|| tf!("notice.chain.bypass-lan", name = config.name))
    }

    fn start(&mut self, config: ProxyConfig) {
        if let Some(words) = self.chain_direct_refusal(&config) {
            self.notice = Some(Notice::Error(words.clone()));
            self.toast(ToastSpec::error(words).action(
                "toast-change-preset",
                t!("verb.routing-preset.name"),
                ToastRun::Open {
                    surface: "preset-attach",
                },
            ));
            return;
        }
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

    /// The panes as they stand: widths and open states, and the console's.
    fn pane_layout(&self) -> PaneLayout {
        PaneLayout {
            nav_width: self.nav_pane.width(),
            nav_open: self.nav_pane.is_open(),
            inspector_width: self.inspector.width(),
            inspector_open: self.inspector.is_open(),
            console_open: self.console_open,
            console_height: self.console_height,
        }
    }

    /// The panes as the store held them. A closed pane keeps its width.
    fn restore_panes(&mut self, panes: PaneLayout) {
        let mut nav = PaneState::new(220.0)
            .range(176.0, 320.0)
            .with_width(panes.nav_width);
        nav.set_open(panes.nav_open);
        self.nav_pane = nav;
        let mut inspector = PaneState::new(300.0)
            .range(260.0, 420.0)
            .with_width(panes.inspector_width);
        inspector.set_open(panes.inspector_open);
        self.inspector = inspector;
        self.console_open = panes.console_open;
        self.console_height = panes.console_height;
        self.seen_panes = self.pane_layout();
        self.saved_panes = self.seen_panes;
    }

    /// Raises the data folder's one standing banner. The second refusal
    /// replaces the first's words: one banner stands, saying what is wrong
    /// now. Lands at once, as every banner arrival does.
    fn raise_banner(&mut self, words: String) {
        self.banner = Some(words);
    }

    /// Clears the standing banner: a store write landed, so the folder
    /// writes again. The panes banner's own clear path rides the same field.
    fn clear_banner(&mut self) {
        self.banner = None;
    }

    /// `Test all`: one batch over the rows in the current scope that are
    /// serving, since a probe through a stopped row has nothing to answer.
    /// A scope with no serving row says so and sends nothing.
    pub fn test_all(&mut self) {
        let ids: Vec<String> = self
            .sorted
            .iter()
            .filter(|id| {
                self.running.contains(*id)
                    && self.row(id).is_some_and(|row| self.scope.contains(row))
            })
            .cloned()
            .collect();
        if ids.is_empty() {
            self.notice = Some(Notice::Info("No running endpoints to test".to_owned()));
            return;
        }
        if self.testing {
            self.notice = Some(Notice::Info("A health test is already running".to_owned()));
            return;
        }
        self.batch_over(BatchVerb::Test, ids);
    }

    /// The row menu's Test: one row's probe, beside whatever `test_all` is
    /// doing. A batch test in flight keeps its lever (`Stop testing` live,
    /// the status line its own), so the lone probe waits rather than joining
    /// or racing it: the same words `test_all` refuses with.
    pub fn test_row(&mut self, id: String) {
        if self.testing {
            self.notice = Some(Notice::Info("A health test is already running".to_owned()));
            return;
        }
        let generation = self.next_generation(&id);
        self.send(Job::Test { id, generation });
    }

    /// `Stop testing`: the worker sets the flag the running probe batch reads
    /// between rows. With nothing running it says so.
    pub fn stop_testing(&mut self) {
        if !self.testing {
            self.notice = Some(Notice::Info("No group test is running".to_owned()));
            return;
        }
        self.send(Job::StopTests);
    }

    /// Opens or closes the console on the contract's `GLIDE` curve: the
    /// dock slides, and the table above lands its rows in place each frame.
    pub fn toggle_console(&mut self, tx: &mut Tx) {
        self.console_open = !self.console_open;
        tx.motion(rune::tok::motion::GLIDE);
    }

    /// The split laid itself out `span` points tall: remembered for the
    /// divider's next change, because a handler cannot read the view's
    /// memo (it is `None` outside a build).
    pub fn console_laid_out(&mut self, span: f32) {
        self.console_span = Some(span);
    }

    /// The console's divider moved: the height it stands at, clamped.
    pub fn console_resized(&mut self, ratio: f32) {
        let Some(span) = self.console_span else {
            return;
        };
        self.console_height = shell::console_height(span, ratio);
    }

    /// The frame's poll: save the panes once they have held still since the
    /// last change for `PANE_SETTLE`. A drag changes a width many times a
    /// second; each change re-arms one deadline, and one job is sent when
    /// it passes, so a settled width is saved once and never per pixel.
    pub fn poll_panes(&mut self, now: f64, tx: &mut Tx) -> bool {
        let current = self.pane_layout();
        if current != self.seen_panes {
            self.seen_panes = current;
            self.panes_due = Some(now + PANE_SETTLE.as_secs_f64());
        }
        let Some(due) = self.panes_due else {
            return false;
        };
        if now < due {
            tx.wake_after(Duration::from_secs_f64(due - now));
            return false;
        }
        self.panes_due = None;
        if self.saved_panes == current {
            return false;
        }
        self.saved_panes = current;
        self.send(Job::SavePanes { panes: current });
        false
    }

    /// The frame's poll: save the window's shape once it has held still since
    /// the last move for `PANE_SETTLE`. A drag changes a placement many times
    /// a second; each change re-arms one deadline, and one job is sent when
    /// it passes, so a settled shape is saved once and never per pixel. The
    /// placement arrives on the frame thread from `App::on_placement`, which
    /// is why the poll and not the hook sends the job.
    pub fn poll_geometry(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(placement) = self.seen_placement else {
            return false;
        };
        if placement.maximized || placement.minimized || placement.full_screen {
            // A maximized or hidden window's frame is not the shape the user
            // chose: writing the frame would shrink the next launch to it.
            // The restore rect is the system's own record and not ours to
            // second-guess.
            return false;
        }
        let Some(scale) =
            (placement.scale > 0.0 && placement.scale.is_finite()).then_some(placement.scale)
        else {
            return false;
        };
        let geometry = WindowGeometry {
            x: placement.position.0 as f32 / scale as f32,
            y: placement.position.1 as f32 / scale as f32,
            width: placement.content_size.0 as f32 / scale as f32,
            height: placement.content_size.1 as f32 / scale as f32,
        };
        if self.saved_geometry == Some(geometry) {
            return false;
        }
        let due = *self
            .geometry_due
            .get_or_insert(now + PANE_SETTLE.as_secs_f64());
        if now < due {
            tx.wake_after(Duration::from_secs_f64(due - now));
            return false;
        }
        self.geometry_due = None;
        self.saved_geometry = Some(geometry);
        self.send(Job::SaveGeometry { geometry });
        false
    }

    /// The frame's poll for a column the user resized: the kit writes its own
    /// width on every move of the drag and offers no drag-ended hook, so the
    /// layout is compared with the kit's widths here and saved once they have
    /// held still since the last change for `PANE_SETTLE`. A drag re-arms the
    /// deadline on every move, so one job is sent when it rests, never per
    /// pixel, and a drag released on nothing at all still lands.
    ///
    /// Missing kit feature: `TableState` has no resize-ended hook and no public
    /// "resizing" predicate, and `Tx` does not say whether the pointer is held.
    pub fn poll_columns(&mut self, now: f64, tx: &mut Tx) -> bool {
        let dragged: Vec<(usize, Option<f32>)> = columns::dragged_widths(&self.table, &self.layout)
            .into_iter()
            .map(|(column, width)| (column.index(), width))
            .collect();
        if dragged.is_empty() {
            self.widths_dragged = None;
            self.widths_due = None;
            return false;
        }
        if self.widths_dragged.as_deref() != Some(dragged.as_slice()) {
            self.widths_dragged = Some(dragged);
            self.widths_due = Some(now + PANE_SETTLE.as_secs_f64());
        }
        let Some(due) = self.widths_due else {
            return false;
        };
        if now < due {
            tx.wake_after(Duration::from_secs_f64(due - now));
            return false;
        }
        self.widths_due = None;
        self.widths_dragged = None;
        self.commit_dragged_widths();
        false
    }

    /// The frame's poll for the engine: one visit when it is due. The cadence
    /// is the old one: a second while the console stands on Connections or
    /// Traffic, five seconds otherwise. Nothing is sent until `run` arms the
    /// poll, so a scene or a test keeps the state it seeded.
    pub fn poll_engine(&mut self, now: f64, tx: &mut Tx) -> bool {
        if !self.polling {
            return false;
        }
        let fast = self.console_open
            && matches!(
                self.console_tab,
                ConsoleTab::Connections | ConsoleTab::Traffic
            );
        let cadence = if fast {
            manyproxy_core::TRAFFIC_FAST_TICK_SECS
        } else {
            manyproxy_core::ENGINE_POLL_TICK_SECS
        } as f64;
        let due = *self.poll_due.get_or_insert(now);
        if now < due {
            // A tab change that asks for a faster cadence pulls the next
            // visit in; the slow one never postpones a visit already due.
            let soonest = now + cadence;
            if due > soonest {
                self.poll_due = Some(soonest);
                tx.wake_after(Duration::from_secs_f64(cadence));
            } else {
                tx.wake_after(Duration::from_secs_f64(due - now));
            }
            return false;
        }
        self.poll_due = Some(now + cadence);
        self.send(Job::Poll);
        self.poll_reprobe(now, tx);
        false
    }

    /// Periodic background re-probe of serving rows on healthy shards. Rides
    /// the engine poll's visibility and Ready gates; skips while a user probe
    /// batch is in flight so it never collides with `Stop testing`.
    pub fn poll_reprobe(&mut self, now: f64, tx: &mut Tx) -> bool {
        if !self.polling || !tx.window_visible() || self.engine != Engine::Ready {
            return false;
        }
        let cadence = manyproxy_core::REPROBE_TICK_SECS as f64;
        let due = *self.reprobe_due.get_or_insert(now + cadence);
        if now < due {
            tx.wake_after(Duration::from_secs_f64(due - now));
            return false;
        }
        if self.testing {
            // Re-arm one cadence ahead without firing while a user batch runs.
            self.reprobe_due = Some(now + cadence);
            tx.wake_after(Duration::from_secs_f64(cadence));
            return false;
        }
        self.reprobe_due = Some(now + cadence);
        let ids: Vec<String> = self
            .running
            .iter()
            .filter(|id| !self.crashed.contains(*id))
            .cloned()
            .collect();
        if !ids.is_empty() {
            self.send(Job::Reprobe { ids });
        }
        tx.wake_after(Duration::from_secs_f64(cadence));
        false
    }

    /// The frame's poll for the toasts: their clocks run only while the stack
    /// is collapsed and the window shows, so a pointer resting on a toast buys
    /// reading time, up to each read error's hard cap. Wakes at the next due
    /// timer and closes what ran out.
    pub fn poll_toasts(&mut self, now: f64, tx: &mut Tx) -> bool {
        if self.toasts.is_empty() {
            return false;
        }
        let before = self.toasts.len();
        let mut changed = false;
        for effect in self.toasts.tick(now) {
            match effect {
                rune_kit::ToastEffect::WakeAt(due) => tx.wake_at(due),
                rune_kit::ToastEffect::Closed(_) | rune_kit::ToastEffect::Pulse(_) => {
                    changed = true
                }
            }
        }
        // A queued toast mounted this tick, so the view must run to show it.
        changed |= self.toasts.len() != before;
        // A queued toast, or a read error's cap, is the app's own timer: the
        // kit knows of neither, so their wakes are asked for here. At rest a
        // toast asks for nothing: the window draws no frame for a toast that
        // is only standing there.
        if let Some(due) = self.toasts.next_due() {
            tx.wake_at(due);
        }
        changed
    }

    /// Opens the editor on `kind` for the row the keyboard is on, or on a new
    /// draft. One editor per surface: the pencil, the inspector's Edit and
    /// `Ctrl+E` all land here, so they open the same draft. The keyboard goes
    /// to Name, the first field, and not to the header's close.
    pub fn open_editor(&mut self, kind: forms::EditorKind, tx: &mut Tx) {
        match self.single_selected().cloned() {
            Some(row) => self.open_editor_for(&row.id, kind, tx),
            None => self.open_editor_for_new(kind, tx),
        }
    }

    /// Opens the editor on a blank draft: Add, whatever is selected.
    pub fn open_editor_for_new(&mut self, kind: forms::EditorKind, tx: &mut Tx) {
        self.form = forms::ConfigForm::blank();
        self.form.rows_snapshot = self.rows.clone();
        self.editor = Some(kind);
        self.committing = false;
        self.row_menu = None;
        self.inspector_more = false;
        forms::ConfigForm::focus_field("name", tx);
    }

    /// Opens the editor for one named row, whichever surface asked.
    pub fn open_editor_for(&mut self, id: &str, kind: forms::EditorKind, tx: &mut Tx) {
        let Some(row) = self.row(id).cloned() else {
            return;
        };
        self.form = forms::ConfigForm::prefilled(&row);
        // The hop picker's candidates are the rows the library held when the
        // dialog opened, less the draft's own: a chain cannot hop through
        // itself. A stale snapshot is the same trade the editor already
        // makes with `baseline`.
        self.form.rows_snapshot = self
            .rows
            .iter()
            .filter(|candidate| candidate.id != row.id)
            .cloned()
            .collect();
        self.editor = Some(kind);
        self.committing = false;
        self.row_menu = None;
        self.inspector_more = false;
        forms::ConfigForm::focus_field("name", tx);
    }

    /// Whether a modal dialog is open: the editor, a confirm, the sheet, or
    /// any preset surface. Everything behind one is inert, so nothing back
    /// there may wear the one accent fill: the modal's own primary is the
    /// primary on screen.
    ///
    /// shortcut removed: import preview and group manager are modals
    /// too and now count, so the shell's primary never keeps the accent under
    /// them. See `chord_blocked` for the same set plus the chord gate.
    pub fn modal_open(&self) -> bool {
        self.editor.is_some()
            || self.confirm.is_some()
            || self.sheet
            || self.presets_open
            || self.attaching.is_some()
            || self.moving.is_some()
            || self.preview.is_some()
            || self.groups_open
    }

    /// Whether a key the app binds must be left alone: a modal is open and
    /// would have the window behind it change under it. Every modal, the
    /// two `modal_open` leaves out as well: the import preview, which is
    /// `preview` and not the `importing` flag (that one is a paste on its
    /// way to the worker), and the group manager. The chord is the
    /// app's own hook, which the kit's trap does not stop.
    pub(crate) fn chord_blocked(&self) -> bool {
        self.modal_open() || self.preview.is_some() || self.groups_open
    }

    /// Closes the editor without committing. Nothing was written, so nothing
    /// is said: the library is exactly as it was.
    pub fn close_editor(&mut self) {
        self.editor = None;
        self.committing = false;
        self.form.commit_error = None;
    }

    /// The dialog's commit: the draft goes to the worker, and the dialog
    /// closes only when the reply says the write landed.
    pub fn commit_editor(&mut self) {
        if self.committing {
            return;
        }
        let lan = manyproxy_core::requires_lan_confirm(self.form.bind.text.trim());
        if lan {
            // The same confirm every other LAN path uses: it names the config
            // and the address, and Cancel commits nothing.
            let name = if self.form.name.text.trim().is_empty() {
                "This config".to_owned()
            } else {
                self.form.name.text.trim().to_owned()
            };
            self.confirm = Some(Confirm::LanCommit {
                name,
                bind: self.form.bind.text.trim().to_owned(),
            });
            return;
        }
        self.send_commit();
    }

    /// Sends the draft to the worker. The reply decides whether the dialog
    /// closes.
    pub fn send_commit(&mut self) {
        if self.committing {
            return;
        }
        self.committing = true;
        self.form.commit_error = None;
        match self.form.baseline.clone() {
            Some(baseline) => {
                let patch = self.form.as_patch_vs(&baseline);
                self.send(Job::Update {
                    id: baseline.id,
                    patch,
                });
            }
            None => self.send(Job::Add {
                input: self.form.as_new(),
            }),
        }
    }

    /// Shows or hides the engine's own words behind the button that asks.
    pub fn toggle_engine_words(&mut self) {
        if let Some(error) = &mut self.form.commit_error {
            error.revealed = !error.revealed;
        }
    }

    /// Shows one toast. A `ToastSpec` with a key replaces the toast holding
    /// it, so a repeated story is one line and not a stack. A toast queues
    /// here and mounts on the stack when the frame's clock next polls, so
    /// every timer runs on the one clock.
    pub fn toast(&mut self, spec: ToastSpec) {
        self.toasts.push(spec);
    }

    /// Closes one toast, by the id the stack gave it.
    pub fn dismiss_toast(&mut self, id: u64) {
        self.toasts.dismiss(id);
    }

    /// Shows or hides the engine's own words on one toast, behind the button
    /// that asked for them.
    pub fn toggle_toast_engine_words(&mut self, id: u64) {
        if self.toasts.is_revealed(id) {
            self.toasts.conceal(id);
        } else {
            self.toasts.reveal(id);
        }
    }

    /// Runs one toast action. Undo puts its rows back and the toast that
    /// offered it goes with its rows; the rest name a verb the app already
    /// has. `key` is the action's own id, so a test can name the control.
    pub fn run_toast_action(&mut self, run: forms::ToastRun, tx: &mut Tx) {
        match run {
            forms::ToastRun::Undo { batch } => {
                if let Some(rows) = self.toasts.take_undo(batch) {
                    self.send(Job::Restore { batch, rows });
                }
            }
            forms::ToastRun::UsePort { id, port } => {
                self.send(Job::UsePort { id, port });
            }
            forms::ToastRun::Retry { verb } => {
                self.retry_verb(verb);
                tx.request_poll();
            }
            forms::ToastRun::Open { surface } => {
                self.open_surface(surface, tx);
            }
        }
    }

    /// Re-runs a verb a failed toast offered to retry.
    fn retry_verb(&mut self, verb: &'static str) {
        match verb {
            "test" => self.batch(BatchVerb::Test),
            "start" => self.batch(BatchVerb::Start),
            _ => {}
        }
    }

    /// Opens the surface a failed toast named.
    fn open_surface(&mut self, surface: &'static str, tx: &mut Tx) {
        match surface {
            "endpoint" => self.open_editor(forms::EditorKind::Endpoint, tx),
            "config" => self.open_editor(forms::EditorKind::Config, tx),
            "groups" => self.open_groups(None, tx),
            "preset-attach" => self.attach_preset_to_selection(),
            _ => {}
        }
    }
}

/// The stored settings: what the window shows, and how a change reaches the
/// store. A setter changes what the window shows and asks the worker to
/// write it; no handler touches the store.
impl App {
    /// Takes every stored setting a reply brought. The stored settings are
    /// the store's truth; the shown ones become them, and a refusal that a
    /// later write cleared goes with it.
    ///
    /// The text cards' fields take the store's values. A field holding
    /// words the store does not have is typing the user has not committed,
    /// and stays theirs.
    fn take_settings(&mut self, settings: Settings) {
        self.settings = settings.clone();
        self.saved_settings = settings;
        self.settings_page.take_stored(&self.settings);
        self.settings_page.failure = None;
    }

    /// The kit this frame paints with: the appearance in effect, at the
    /// stored text size.
    pub(crate) fn kit_now(&self, system_dark: bool) -> &'static Kit {
        kit(
            self.settings.appearance.dark(system_dark),
            self.settings.accent,
            self.settings.text_size,
        )
    }

    /// Changes one stored setting. The window shows the new value at once;
    /// the write goes through the worker. A setting a control fires often,
    /// the text-size slider on every stop of a drag, is shown now and saved
    /// by [`App::poll_settings`] once its value has rested. A text setting
    /// is judged first: a refused value is returned for the card to show,
    /// and nothing is shown or sent.
    pub fn set_setting(&mut self, setting: Setting) -> Result<(), String> {
        let setting = setting.judge()?;
        self.apply_setting(&setting);
        if !setting.debounced() {
            self.send(Job::SaveSetting { setting });
        }
        Ok(())
    }

    /// Shows `setting` in the window without saving it.
    fn apply_setting(&mut self, setting: &Setting) {
        match setting {
            Setting::Appearance(appearance) => self.settings.appearance = *appearance,
            Setting::Accent(accent) => self.settings.accent = *accent,
            Setting::TextSize(size) => self.settings.text_size = *size,
            Setting::Density(density) => {
                self.density = *density;
                self.settings.density = *density;
            }
            Setting::RestoreRunning(on) => self.settings.restore_running = *on,
            Setting::CloseAction(action) => self.settings.close_action = *action,
            Setting::ShowTrayIcon(show) => self.settings.show_tray_icon = *show,
            Setting::ProbeTimeout(secs) => self.settings.probe_timeout_secs = *secs,
            Setting::LogMaxLines(cap) => self.settings.log_max_lines = *cap,
            Setting::TestUrl(url) => url.clone_into(&mut self.settings.test_url),
        }
        // The nameplate is measured in the type and the pitch the table
        // paints with, so an unset Name column follows either of them.
        self.name_width = self.measure_name_column();
    }

    /// Opens Settings: the nav's `Settings` destination is selected, the
    /// page opens on `section`, and the keyboard goes to `card`. The one
    /// way in for the nav's row, the inspector's `Change` and the palette.
    /// The way out is any other nav row, and it leaves the scope and the
    /// selection as they were: leaving a page is not a scope change the
    /// user made.
    ///
    /// The scroll and the focus are the page's own mount doing, and over a
    /// page already showing this handler's: a `Tx` ask sent with the change
    /// that first builds the page finds no element to act on.
    pub fn open_settings(&mut self, section: settings::Section, card: CardId, tx: &mut Tx) {
        let showing = self.nav == NavSelection::Destination(nav::Destination::Settings);
        self.show_settings(section, card);
        if showing {
            self.settings_page.on_show(tx);
        }
    }

    /// Opens Settings on a section with no card to land on: Shortcuts, whose
    /// rows are verbs. The section's own header takes the keyboard.
    pub fn open_settings_section(&mut self, section: settings::Section, tx: &mut Tx) {
        let showing = self.nav == NavSelection::Destination(nav::Destination::Settings);
        self.show_settings_section(section);
        if showing {
            self.settings_page.on_show(tx);
        }
    }

    /// The state [`App::open_settings`] changes; the page's own mount then
    /// scrolls and takes the keyboard. A scene sets this alone, with no
    /// `Tx`, and the mount acts on it the same way.
    pub(crate) fn show_settings(&mut self, section: settings::Section, card: CardId) {
        self.nav = NavSelection::Destination(nav::Destination::Settings);
        self.settings_page.at = Some(section);
        self.settings_page.folded.remove(&section);
        self.settings_page.focus = Some(card);
    }

    /// The state [`App::open_settings_section`] changes, as
    /// [`App::show_settings`] is for a section with a card.
    pub(crate) fn show_settings_section(&mut self, section: settings::Section) {
        self.nav = NavSelection::Destination(nav::Destination::Settings);
        self.settings_page.at = Some(section);
        self.settings_page.folded.remove(&section);
        self.settings_page.focus = None;
    }

    /// Opens the command palette: the kit's `Combobox` listing every verb.
    /// Any open menu goes first, as the contract asks: the palette opens
    /// over no dialog.
    pub fn open_palette(&mut self) {
        self.dismiss_menus();
        self.palette
            .step(rune_kit::ComboboxEvent::Toggle { current: None });
    }

    /// Closes every popup menu; the palette's own trigger toggles the
    /// palette itself through the kit, so it uses this to clear the rest.
    pub fn dismiss_menus(&mut self) {
        self.row_menu = None;
        self.inspector_more = false;
        self.more = false;
        self.status_menu = false;
        self.protocol_menu = false;
        self.filter_menu = false;
        self.test_menu = false;
        self.console_level_menu = false;
    }

    /// Closes the palette.
    pub fn close_palette(&mut self) {
        self.palette.close();
    }

    /// Opens the palette, or closes it when it is open: `Ctrl+K`.
    pub fn toggle_palette(&mut self) {
        if self.palette.is_open() {
            self.close_palette();
        } else {
            self.open_palette();
        }
    }

    /// Runs the palette verb `id`, the one a `Combobox` row names. A verb
    /// that needs a selection, chosen with none, says so in the status line
    /// and is never disabled: the kit drops a disabled row's handler, and a
    /// verb the user cannot choose cannot tell them what it needs.
    pub fn run_palette_verb(&mut self, id: &str, tx: &mut Tx) {
        let Some(verb) = verbs::VERBS.iter().find(|verb| verb.id == id) else {
            return;
        };
        match verbs::run(self, verb, tx) {
            verbs::Ran::Done => {}
            verbs::Ran::NeedsSelection(words) => {
                self.notice = Some(Notice::Info(tf!(
                    "verbs.needs-selection",
                    verb = verb.name(),
                    needs = words
                )));
            }
        }
    }

    /// Folds one section shut, as its header's press does.
    pub(crate) fn fold_settings_section(&mut self, section: settings::Section) {
        self.settings_page.folded.insert(section);
    }

    /// The frame's poll for the text size, which a slider drag changes many
    /// times a second: saved once it has held still since the last change
    /// for `PANE_SETTLE`, so a drag across the band sends one job and never
    /// one per stop. The stored size is what the last reply said; a
    /// difference from the shown one arms the deadline, and a change while
    /// it runs re-arms it.
    pub fn poll_settings(&mut self, now: f64, tx: &mut Tx) -> bool {
        let shown = self.settings.text_size;
        if shown == self.saved_settings.text_size {
            self.settings_due = None;
            return false;
        }
        if shown != self.settings_seen {
            self.settings_seen = shown;
            self.settings_due = Some(now + PANE_SETTLE.as_secs_f64());
        }
        let Some(due) = self.settings_due else {
            return false;
        };
        if now < due {
            tx.wake_after(Duration::from_secs_f64(due - now));
            return false;
        }
        self.settings_due = None;
        // The reply's stored size settles the difference; until it lands the
        // shown size is what the window keeps.
        self.saved_settings.text_size = shown;
        self.send(Job::SaveSetting {
            setting: Setting::TextSize(shown),
        });
        false
    }
}

/// Verbs that act on the selection, as the palette and the chords reach
/// them. Each is the one row's own path or the batch's, so a verb never
/// starts a lever the single Start button would have asked about first.
impl App {
    /// Start the selected rows. One row is the single Start, which asks
    /// before a LAN bind; two or more are the batch bar's Start.
    pub fn start_selection(&mut self) {
        if self.table.selected_len() == 1 {
            self.primary();
        } else {
            self.batch(BatchVerb::Start);
        }
    }

    /// Stop the selected rows, as Start above.
    pub fn stop_selection(&mut self) {
        if self.table.selected_len() == 1 {
            self.primary();
        } else {
            self.batch(BatchVerb::Stop);
        }
    }

    /// Copy the one selected row's URL: `0` the SOCKS URL, `1` the HTTP
    /// URL, `2` both, one a line. The same choice the row's More menu
    /// offers, and the status line names the row.
    pub fn copy_selection(&mut self, which: usize, tx: &mut Tx) {
        let Some(row) = self.single_selected().cloned() else {
            return;
        };
        self.copy_urls_of(&row, tx, which);
        self.notice = Some(Notice::Info(tf!("notice.copied-url", name = row.name)));
    }

    /// Open the routing preset picker for the one selected row.
    pub fn attach_preset_to_selection(&mut self) {
        if let Some(row) = self.single_selected() {
            let id = row.id.clone();
            self.open_attach(&id);
        }
    }

    /// Move-to-group from the palette or the keyboard: the picker on the one
    /// selected row, the same surface the row's More menu opens. A multi
    /// selection has no picker yet: the picker names one row, so nothing is
    /// sent and nothing pretends.
    pub fn move_selection_to_group(&mut self) {
        if let Some(row) = self.single_selected() {
            let id = row.id.clone();
            self.open_move(&id);
        }
    }

    /// Clear the whole selection: the set, the anchor and the focus, as
    /// Escape does with the table focused.
    pub fn clear_selection(&mut self) {
        self.table.reset_selection();
        self.selection_changed();
    }

    /// The text size toggles between 100% and the 125% stop, as the old
    /// palette's "Toggle large text" did. The poll saves it once it rests.
    pub fn toggle_large_text(&mut self) {
        let next = if self.settings.text_size == TextSize::DEFAULT {
            TextSize::LARGE
        } else {
            TextSize::DEFAULT
        };
        let _ = self.set_setting(Setting::TextSize(next));
    }

    /// The row density, from the palette and the Settings card.
    pub fn set_density_setting(&mut self, density: Density) {
        let _ = self.set_setting(Setting::Density(density));
    }
}

/// Every way in for configs that already exist somewhere else: a paste, a
/// picked file, a dropped file, and the sources that bring them back.
impl App {
    /// The one door every import goes through. It reads the intake once to
    /// decide what it is, and then does only that: a clean paste is written
    /// at once, a file or a mixed paste opens the preview, a group link
    /// address opens the manager with the link filled in, and anything
    /// else is refused with its reason. It never asks Add or Import.
    pub fn intake(&mut self, intake: forms::import::Intake, tx: &mut Tx) {
        use forms::import::Verdict;
        if self.importing {
            return;
        }
        match forms::import::decide(&intake) {
            Verdict::Direct => self.send_import(intake),
            Verdict::Preview => {
                self.preview = Some(forms::import::Preview::read(intake));
                tx.focus("import-commit", true);
            }
            Verdict::GroupLink { url } => self.open_groups(Some(url), tx),
            Verdict::Refused { words } => {
                let words = trim_sentence(&words).to_owned();
                self.notice = Some(Notice::Error(words.clone()));
                // The plate says what the paste did where the user is looking:
                // the same sentence the toast carries, and it clears with the
                // next keystroke.
                self.plate.report = Some(first_run::Report {
                    imported: 0,
                    duplicates: 0,
                    refused: Some(tf!("notice.import.refused-sentence", words = words)),
                });
                self.toast(ToastSpec::error(words));
            }
        }
    }

    /// A paste or a commit on its way to the worker.
    fn send_import(&mut self, intake: forms::import::Intake) {
        self.importing = true;
        self.send(Job::Import { intake });
    }

    /// `Import a file or group link`, the band's Import, and `Ctrl+O`: the
    /// file picker. Its answer is an intake like any other, so a picked file
    /// goes through the preview and never lands unseen.
    pub fn browse_for_import(&mut self, tx: &mut Tx) {
        tx.open_files(
            rune::FileDialogOptions {
                title: "Import configs".to_owned(),
                ..Default::default()
            },
            |app: &mut App, answer, tx| match answer {
                Ok(Some(paths)) if !paths.is_empty() => {
                    app.intake(forms::import::Intake::files(paths), tx)
                }
                // Cancelled: nothing was picked, so nothing is said.
                Ok(_) => {}
                Err(error) => {
                    let words = tf!("notice.file-picker", error = error);
                    app.notice = Some(Notice::Error(words.clone()));
                    app.toast(ToastSpec::error(words));
                }
            },
        );
    }

    /// Cancel on the preview: it closes and no row is written.
    pub fn close_import_preview(&mut self) {
        self.preview = None;
    }

    /// Import on the preview. The intake goes to the worker and the dialog
    /// stays until the reply: rows landed, so it closes; nothing did, so it
    /// stays with the reason. A second press while one is on its way sends
    /// nothing.
    pub fn commit_import_preview(&mut self) {
        if self.importing {
            return;
        }
        let Some(preview) = &self.preview else {
            return;
        };
        let intake = preview.intake.clone();
        self.send_import(intake);
    }

    /// The group manager: the draft as it stands, or a blank one on the
    /// first open of a session; with a `url`, the draft starts on that
    /// link, as a paste of one asks. A close keeps the draft (only the
    /// commit error is cleared), so a reopen puts the user back where they
    /// were.
    pub fn open_groups(&mut self, url: Option<String>, tx: &mut Tx) {
        if let Some(url) = url {
            // A link was pasted in: the draft starts on it, whatever a
            // previous draft held.
            self.group_form = forms::GroupForm::blank();
            self.group_form.url.replace_text(url);
            // The link came from the user's paste, so it is theirs to see
            // judged: a link the policy refuses says so at once, not after a
            // keystroke that never comes.
            self.group_form.touched = true;
        }
        self.groups_open = true;
        self.group_committing = false;
        self.row_menu = None;
        self.inspector_more = false;
        forms::sub::focus_field(tx);
    }

    /// The manager on one group: its fields read back from it.
    pub fn edit_group(&mut self, group: &Group) {
        self.group_form = forms::GroupForm::prefilled(group);
        self.groups_open = true;
        self.group_committing = false;
    }

    pub fn close_groups(&mut self) {
        self.groups_open = false;
        self.group_committing = false;
        self.group_form.commit_error = None;
    }

    /// Add on the manager, or Save on one: the draft goes to the worker, and
    /// the dialog closes only when the reply says the write landed.
    pub fn commit_group(&mut self) {
        if self.group_committing || !self.group_form.can_commit() {
            return;
        }
        self.group_committing = true;
        self.group_form.commit_error = None;
        let form = &self.group_form;
        let name = form.effective_name();
        let url = form.effective_url();
        let auto_refresh = form.auto_refresh;
        let interval_secs = form.interval_secs;
        match &form.baseline {
            Some(group) => self.send(Job::UpdateGroup {
                id: group.id.clone(),
                name,
                url,
                auto_refresh,
                interval_secs,
            }),
            None => self.send(Job::AddGroup {
                name,
                url,
                auto_refresh,
                interval_secs,
            }),
        }
    }

    /// Remove link on the manager: the group keeps its configs, now no
    /// longer owned, so this is not a delete and asks nothing.
    pub fn remove_group_link(&mut self, id: &str) {
        self.send(Job::RemoveGroupLink { id: id.to_owned() });
    }

    /// Delete on the manager, for an empty group that holds no link.
    pub fn delete_group(&mut self, id: &str) {
        self.send(Job::DeleteGroup { id: id.to_owned() });
    }

    /// The frame's poll for groups that refresh themselves. Only a linked
    /// group whose auto-refresh is on is ever fetched without a press, and
    /// only while the app polls: a scene or a test never auto-fetches.
    pub fn poll_groups(&mut self, now: f64, tx: &mut Tx) -> bool {
        if !self.polling {
            return false;
        }
        let due = *self.due_check_at.get_or_insert(now);
        if now < due {
            tx.wake_after(Duration::from_secs_f64(due - now));
            return false;
        }
        // Core's own cadence for the due check.
        self.due_check_at = Some(now + manyproxy_core::DUE_SUBSCRIPTION_TICK_SECS as f64);
        // Due-ness is judged on the worker's clock, the one the last refresh
        // was stamped with. Before the first reply there is no such clock, so
        // nothing is judged due, and nothing fetches.
        let Some(now_unix) = self.now else {
            tx.wake_after(Duration::from_secs(
                manyproxy_core::DUE_SUBSCRIPTION_TICK_SECS,
            ));
            return false;
        };
        let ids: Vec<String> = self
            .groups
            .iter()
            .filter(|group| manyproxy_core::due_for_refresh_for(group, now_unix))
            .map(|group| group.id.clone())
            .collect();
        if ids.is_empty() {
            tx.wake_after(Duration::from_secs(
                manyproxy_core::DUE_SUBSCRIPTION_TICK_SECS,
            ));
            return false;
        }
        self.refresh_groups(ids);
        true
    }
}

/// Whether any rule in `rules` routes traffic `direct`.
fn rules_contain_direct(rules: &[serde_json::Value]) -> bool {
    rules.iter().any(|rule| {
        rule.get("action")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|action| action.eq_ignore_ascii_case("direct"))
    })
}

/// Routing presets: the manager from the nav, the preset and rule editors
/// over it, and the attach picker from a config.
impl App {
    /// Takes the presets a reply brought: the list, and the names by id that
    /// the route line and the search index read, derived together so the two
    /// never disagree.
    pub(crate) fn set_presets(&mut self, presets: Vec<RoutePreset>) {
        self.preset_names = presets
            .iter()
            .map(|preset| (preset.id.clone(), preset.name.clone()))
            .collect();
        self.presets = presets;
    }

    /// The name of the preset with `id`, if it is still in the library.
    pub fn preset_name(&self, id: &str) -> Option<&str> {
        self.preset_names.get(id).map(String::as_str)
    }

    /// Human-readable name for any preset id: built-in default, custom preset,
    /// or the raw id as fallback.
    pub fn preset_display_name<'a>(&'a self, id: &'a str) -> &'a str {
        if id == GLOBAL_PRESET_BYPASS_LAN_ID {
            t!("preset.bypass-lan.title")
        } else if id == GLOBAL_PRESET_PROXY_ALL_ID {
            t!("inspector.preset.proxy-all")
        } else {
            self.preset_name(id).unwrap_or(id)
        }
    }

    /// Persists a new global default routing preset.
    pub fn set_global_preset(&mut self, id: String) {
        if self.global_preset_id == id {
            return;
        }
        self.send(Job::SetGlobalPreset { id });
    }

    /// Creates a custom preset from a built-in starter template in one click,
    /// skipping if a preset with the same name already exists.
    pub fn add_starter_preset(&mut self, template: &'static StarterTemplate) {
        let name = forms::preset::starter_name(template.id);
        if self.presets.iter().any(|preset| preset.name == name) {
            self.notice = Some(Notice::Info(tf!(
                "notice.preset.starter-exists",
                name = name
            )));
            return;
        }
        self.send(Job::AddPreset {
            name: name.to_owned(),
            rules: starter_preset_rules(template),
        });
    }

    /// Fills the open new-preset draft from a built-in starter template.
    pub fn fill_preset_from_starter(&mut self, template: &'static StarterTemplate) {
        self.preset_form.apply_starter(template);
    }

    /// How many configs in the library use preset `id`.
    pub fn preset_attachments(&self, id: &str) -> usize {
        self.rows
            .iter()
            .filter(|row| row.preset_id.as_deref() == Some(id))
            .count()
    }

    /// The preset manager, from the nav's `Routing presets`: the list. The
    /// keyboard goes to New preset.
    pub fn open_presets(&mut self, tx: &mut Tx) {
        self.preset_form = forms::PresetForm::blank();
        self.presets_open = true;
        self.rule_editor = false;
        self.preset_committing = false;
        self.row_menu = None;
        self.inspector_more = false;
        forms::preset::focus_name(false, tx);
    }

    pub fn close_presets(&mut self) {
        self.presets_open = false;
        self.rule_editor = false;
        self.preset_committing = false;
        self.preset_form.commit_error = None;
    }

    /// New preset on the manager: a blank, clean draft being composed in its
    /// own dialog, with the keyboard on its name. The import door starts
    /// open: a paste is the quickest way in, and closing it is one press.
    pub fn new_preset(&mut self, tx: &mut Tx) {
        self.preset_form = forms::PresetForm {
            composing: true,
            ..forms::PresetForm::blank()
        };
        self.rule_editor = false;
        self.preset_import_open = true;
        self.preset_committing = false;
        forms::preset::focus_name(true, tx);
    }

    /// Edit on the manager: the draft becomes `preset`, every field read
    /// back from it. A locked preset's rules are not edited: its Edit is
    /// unavailable and says why; this is the backstop for any other caller.
    pub fn edit_preset(&mut self, preset: &RoutePreset, tx: &mut Tx) {
        if preset.locked {
            self.notice = Some(Notice::Info(tf!(
                "notice.preset.locked",
                name = preset.name
            )));
            return;
        }
        self.preset_form = forms::PresetForm::prefilled(preset);
        self.rule_editor = false;
        self.preset_import_open = false;
        self.preset_committing = false;
        forms::preset::focus_name(true, tx);
    }

    /// Cancel on a draft: back to no draft, so the manager stays open and
    /// nothing of the edit is kept.
    pub fn edit_preset_to_new(&mut self) {
        self.preset_form = forms::PresetForm::blank();
        self.rule_editor = false;
        self.preset_import_open = false;
    }

    /// Takes a rule set out of every rule of the draft that names it.
    pub fn drop_rule_set(&mut self, name: &str) {
        self.preset_form.drop_rule_set(name);
    }

    /// Takes the pasted intake into the draft, or says why it was refused, at
    /// the draft's foot beside the intake.
    pub fn take_preset_intake(&mut self) {
        if let Err(error) = self.preset_form.take_intake() {
            self.preset_form.commit_error = Some(error);
        }
    }

    /// Save on the editor, or Add: the draft goes to the worker, and the
    /// editor closes only when the reply says the write landed. A draft that
    /// cannot be written is not sent.
    pub fn commit_preset(&mut self) {
        if self.preset_committing || self.preset_form.live_error().is_some() {
            return;
        }
        self.preset_committing = true;
        self.preset_form.commit_error = None;
        let name = self.preset_form.effective_name();
        let rules = self.preset_form.rules.clone();
        match &self.preset_form.baseline {
            Some(preset) => self.send(Job::UpdatePreset {
                id: preset.id.clone(),
                name,
                rules,
            }),
            None => self.send(Job::AddPreset { name, rules }),
        }
    }

    /// Remove on the manager: the confirm that names the preset and how many
    /// configs still use it. Nothing is removed until the answer.
    pub fn remove_preset(&mut self, id: &str) {
        let Some(name) = self.preset_name(id).map(str::to_owned) else {
            return;
        };
        self.confirm = Some(Confirm::RemovePreset {
            id: id.to_owned(),
            name,
            attached: self.preset_attachments(id),
        });
    }

    /// The confirm's Remove: the preset goes, and the configs that used it
    /// are detached.
    pub fn confirm_remove_preset(&mut self) {
        let Some(Confirm::RemovePreset { id, .. }) = self.confirm.take() else {
            return;
        };
        self.send(Job::RemovePreset { id });
    }

    /// Opens the rule editor on rule `index` of the preset draft, or on a new
    /// rule. The draft is read back out of the rule.
    pub fn open_rule_editor(&mut self, index: Option<usize>) {
        let Some(rule) = self.preset_form.rule_at(index) else {
            return;
        };
        self.rule_draft = forms::RuleDraft::of(index, &rule);
        self.rule_editor = true;
    }

    /// Closes the rule editor and keeps nothing of its draft.
    pub fn close_rule_editor(&mut self) {
        self.rule_editor = false;
    }

    /// Save rule: the draft becomes the rule at its index, or a new rule at
    /// the end. A rule core refuses stays in the editor: `RuleDraft::save`
    /// has put core's reason on the draft.
    pub fn save_rule(&mut self) {
        let Ok(rule) = self.rule_draft.save() else {
            return;
        };
        let index = self.rule_draft.index;
        self.preset_form.take_rule(index, rule);
        self.rule_editor = false;
    }

    /// Delete rule on the draft: the rule leaves it. Nothing is written until
    /// the preset is saved.
    pub fn remove_rule(&mut self, index: usize) {
        self.preset_form.remove_rule(index);
    }

    /// Routing preset… on a config: the picker, with the config's own preset
    /// marked. With no preset in the library it says where presets come from.
    pub fn open_attach(&mut self, config: &str) {
        if self.row(config).is_none() {
            return;
        }
        self.attaching = Some(config.to_owned());
        self.row_menu = None;
        self.inspector_more = false;
    }

    pub fn close_attach(&mut self) {
        self.attaching = None;
    }

    /// Attach or Detach in the picker: the config's preset is written, and
    /// the picker stays open until the reply so the line reads back true.
    pub fn attach_preset(&mut self, preset: Option<String>) {
        let Some(config) = self.attaching.clone() else {
            return;
        };
        self.send(Job::AttachPreset { config, preset });
    }

    /// Opens the Move-to-group picker on one row. The row joins nothing: the
    /// picker only names it, and the group chosen acts on it alone.
    pub fn open_move(&mut self, id: &str) {
        if self.row(id).is_none() {
            return;
        }
        self.moving = Some(id.to_owned());
        self.row_menu = None;
        self.inspector_more = false;
    }

    pub fn close_move(&mut self) {
        self.moving = None;
    }

    /// A group chosen in the picker: the row moves through the store's
    /// `move_to_group`, and the picker stays open until the reply lands. The
    /// `group` is the record's id, or `DEFAULT_GROUP` for Ungrouped. The
    /// row's own group is a no-op here: nothing is sent, so the store never
    /// writes and nothing is said.
    pub fn move_to_group(&mut self, group: &str) {
        let Some(id) = self.moving.clone() else {
            return;
        };
        if self
            .row(&id)
            .is_some_and(|row| row.group_id.as_deref().unwrap_or(DEFAULT_GROUP) == group)
        {
            return;
        }
        self.send(Job::MoveToGroup {
            id,
            group: group.to_owned(),
        });
    }
}

/// Core's sentence without its trailing full stop, so the caller's sentence
/// can end it once.
fn trim_sentence(words: &str) -> &str {
    words.trim().trim_end_matches('.')
}

/// The kit for an appearance, built once per `(mode, accent, text size)`:
/// the palette's tones set on the kit's own tokens, then its type scaled.
/// At most two modes times seven accents times eleven text sizes are ever
/// built, and only the ones a user reaches.
fn kit(dark: bool, accent: Accent, size: TextSize) -> &'static Kit {
    type Slot = std::sync::Mutex<Vec<((bool, Accent, u32), &'static Kit)>>;
    static KITS: std::sync::OnceLock<Slot> = std::sync::OnceLock::new();
    let kits = KITS.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    let key = (dark, accent, size.percent());
    // A poisoned lock still holds a sound table: every kit is immutable once
    // pushed, so a panic elsewhere left nothing half-built behind it.
    let mut kits = kits
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, kit)) = kits.iter().find(|(have, _)| *have == key) {
        return kit;
    }
    let built: &'static Kit = Box::leak(Box::new(appearance::scaled(
        palette::kit(dark, accent),
        size,
    )));
    kits.push((key, built));
    built
}

/// The base kit for a mode: the Blue accent at 100%. For a measurement of
/// colours or of type at the base size, which the user's accent and text
/// size must not move. A view paints with [`kit`].
pub(crate) fn base_kit(dark: bool) -> &'static Kit {
    kit(dark, Accent::Blue, TextSize::DEFAULT)
}

/// The Blue kit for a mode at the user's text size: for a measurement that
/// moves with the text size and not with the accent, the press test's pitch
/// and the table's floor, which agree with the painted table at every size.
pub(crate) fn scaled_kit(dark: bool, size: TextSize) -> &'static Kit {
    kit(dark, Accent::Blue, size)
}

/// Runs the engine off the UI thread and posts each reply back with `deliver`.
fn spawn_worker(deliver: impl Fn(Msg) + Send + 'static) -> Sender<Job> {
    let (jobs, queue) = mpsc::channel::<Job>();
    // The worker's own handle on its queue: a fetch thread posts the body
    // back through it, so the worker thread applies it between other jobs.
    let own = jobs.clone();
    std::thread::spawn(move || {
        let mut worker = Worker::new(EngineController::production());
        worker.jobs = Some(own);
        while let Ok(job) = queue.recv() {
            deliver(worker.exec(job));
        }
    });
    jobs
}

/// The poll hook `AppSpec` runs at the start of every frame.
fn poll(app: &mut App, now: f64, tx: &mut Tx) -> bool {
    let panes = app.poll_panes(now, tx);
    let columns = app.poll_columns(now, tx);
    let geometry = app.poll_geometry(now, tx);
    let engine = app.poll_engine(now, tx);
    let groups = app.poll_groups(now, tx);
    let settings = app.poll_settings(now, tx);
    let toasts = app.poll_toasts(now, tx);
    app.poll_lifetime(tx);
    panes || columns || geometry || engine || groups || settings || toasts
}

/// Keys the focused control did not take. Every chord is the verb table's:
/// `VERBS` says which chord does what, and this asks the table, so a chord
/// cannot be bound here and missing from the Shortcuts section or the
/// palette. Bare keys (`Delete`, `Escape`, `F5`) are chords the table names
/// too; a focused field or the kit's table took theirs already, which is why
/// this runs after them.
///
/// A chord stops at a modal. The kit's own trap keeps a modal's keys from
/// the controls behind it, but this hook is the app's and the runtime calls
/// it either way: without the gate, Ctrl+N behind the open palette would
/// open the editor under it.
fn on_key(app: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(verb) = verbs::verb_for(ev) else {
        return false;
    };
    // Chords stop at a modal: the palette while it is open (its own chord
    // toggles it), and every modal dialog.
    if (app.palette.is_open() && verb.id != "palette") || app.chord_blocked() {
        return false;
    }
    match verb.id {
        // A toggle's way out returns the keyboard to the table, as closing
        // the dock by its button does.
        "inspector" if app.inspector.is_open() => {
            app.inspector.toggle();
            tx.focus("table", false);
        }
        "console" if app.console_open => {
            app.console_open = false;
            tx.focus("table", false);
        }
        _ => {
            verbs::run(app, verb, tx);
        }
    }
    true
}

/// The spec `run` opens and the headless tooling renders: the minimum is
/// core's, with no second copy of the two numbers.
pub fn spec() -> AppSpec<App> {
    AppSpec {
        scenes: SCENES,
        min_size: Some((WindowGeometry::MIN_WIDTH, WindowGeometry::MIN_HEIGHT)),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new(
            manyproxy_core::APP_TITLE,
            (1100.0, 720.0),
            || unreachable!(),
            view,
        )
    }
}

/// The window's minimum height: `min(640, work-area height in points)`, so
/// a window taller than the display can never be asked for.
pub fn clamped_minimum_height(work_area_height: f32) -> f32 {
    WindowGeometry::MIN_HEIGHT.min(work_area_height.max(1.0))
}

/// The shape the window opens at, from the store's meta: the stored
/// rectangle clamped to core's minimums, or `None` when there is none, when
/// it cannot be read, or when it cannot be made sane — each of which keeps
/// the spec's own default. `meta` is read before the store opens
/// (`Store::peek_meta_readonly`), so a corrupt or locked library never
/// blocks the launch.
pub fn seed_geometry(meta: Option<String>) -> Option<WindowGeometry> {
    meta.and_then(|raw| WindowGeometry::from_json(&raw))
}

/// The smallest window the user can resize to on a display whose work area
/// is `work_area` physical pixels tall at `scale` pixels a point: core's
/// width, and core's height clamped to the work area.
pub fn minimum_for(work_area: u32, scale: f64) -> (f32, f32) {
    let points = if scale.is_finite() && scale > 0.0 {
        work_area as f64 / scale
    } else {
        f64::from(work_area)
    };
    (
        WindowGeometry::MIN_WIDTH,
        clamped_minimum_height(points as f32),
    )
}

/// Clamps the open window's minimum to its display's work area. The spec's
/// minimum holds until the window exists, so a headless render keeps core's;
/// here the real work area is known, in physical pixels at the display's
/// scale.
fn clamp_to_display(window: &rune::WindowHandle) {
    let Some(display) = window.display() else {
        return;
    };
    let ((_, _), (_, height)) = display.work_area();
    window.set_size_limits(Some(minimum_for(height, display.scale)), None);
}

pub fn run() {
    // Only arguments on the app's own scheme are links, so a flag's URL
    // value never reaches `on_open_url`; a second launch then hands its
    // arguments to this process and exits instead of opening a second
    // library. Both before any window, as the kit asks.
    rune::url_schemes([lifetime::LINK_SCHEME]);
    // A headless render shares the desktop's single-instance name with a
    // running copy: claiming it would hand the flags to that copy and exit.
    if !rune::is_headless() && !rune::single_instance(lifetime::APP_ID) {
        return;
    }
    let spec = spec();
    // The stored shape, read before the store opens: a locked or corrupt
    // library reads as none, and the spec's own default stands. The seed
    // rides the App-level placement so it re-applies across window
    // recreation, the way `window_placement` is meant to be set.
    let seed = seed_geometry(Store::peek_meta_readonly(
        &Store::default_path(),
        Store::META_GEOMETRY,
    ))
    .map(|geometry| rune::WindowPlacement {
        // Rune takes physical desktop pixels at the primary scale on Windows;
        // core stores the rectangle in points, so the seed assumes scale 1
        // and lets the runtime clamp what lands.
        position: (geometry.x.round() as i32, geometry.y.round() as i32),
        content_size: (
            geometry.width.round() as u32,
            geometry.height.round() as u32,
        ),
        scale: 1.0,
        ..rune::WindowPlacement::default()
    });
    let mut app = rune::App::new(spec);
    app = app.titlebar(rune::Titlebar::new(44.0));
    if let Some(placement) = seed {
        app = app.window_placement(placement);
    }
    let handle = app.handle();
    let jobs = {
        let handle = handle.clone();
        spawn_worker(move |msg| {
            handle.update_if(move |app, tx| apply(app, tx, msg));
        })
    };
    // The tray's thread is told when the platform has none. Then closing
    // has nothing to hide to, and the reason is said where the user looks.
    let no_tray = handle.clone();
    let tray = tray::start(handle.clone(), move |reason| {
        no_tray.update(|app, _| app.tray_missing = Some(reason));
    });
    // Each hook that keeps running takes its own clone of the handle.
    let (for_window, for_ready) = (handle.clone(), handle);
    // Headless scenes skip `on_ready`; the load must start from it, not
    // `init`, so a scene keeps the rows it seeded. The tray's thread is
    // already running: its sender is the app's from the first state on.
    app.init(move || {
        let mut app = App::new(jobs);
        app.tray_tx = Some(tray);
        app
    })
    .on_placement(
        move |app: &mut App, placement: rune::WindowPlacement, _tx: &mut Tx| {
            // The placement rides into state for the frame's poll to settle and
            // save; the hook itself runs per event-loop turn and sends nothing.
            let changed = app.seen_placement != Some(placement);
            app.seen_placement = Some(placement);
            changed
        },
    )
    .on_window(move |window| {
        clamp_to_display(window);
        let window = window.clone();
        for_window.update(|app, _| app.window = Some(window));
    })
    .on_close_request(|app, _| match lifetime::on_close(app) {
        // The window closes and `keep_running` keeps the app and every
        // endpoint behind it: that is close to tray.
        CloseAnswer::Hidden => rune::CloseResponse::Close,
        // The confirm is open on its safe answer; the window stays.
        CloseAnswer::Asks => rune::CloseResponse::Defer,
        // Nothing serves. The worker stops what is left and the reply
        // quits the app; the window stays until then.
        CloseAnswer::Quit => {
            app.send(Job::Quit);
            rune::CloseResponse::Defer
        }
    })
    .on_reopen(lifetime::on_reopen)
    .on_open_url(lifetime::on_open_url)
    .keep_running()
    .on_ready(move |_| {
        for_ready.update(|app, _| {
            app.polling = true;
            app.load();
        })
    })
    .run();
}

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    // The locale is resolved here and nowhere else per frame: the store's
    // choice, else the system's, else English. Both inputs are cached
    // slices, so this reads no store and asks the OS nothing; `set_locale`
    // runs only on the frame a change lands.
    i18n::set_locale(&i18n::resolve_locale(
        Some(&app.settings.locale),
        cx.system_languages(),
    ));
    let dark = cx.system_dark();
    let kit = app.kit_now(dark);
    let mut overlays: Vec<El> = Vec::new();
    let window = shell::window(app, cx, kit, &mut overlays);
    sheet::overlays(app, kit, &mut overlays);
    // The tray's one element, mounted only when what it shows changed.
    overlays.extend(lifetime::tray_sync_element(app, dark));
    root(window, overlays)
}
/// The status line for one selected row: the row's name and its phase, or
/// `None` when nothing is selected. A lingering keyboard cursor with an empty
/// set reads as nothing selected.
pub(crate) fn selection_text(app: &App) -> Option<String> {
    app.single_selected().map(|row| {
        format!(
            "{} · {}",
            row.name,
            if app.running.contains(&row.id) {
                "Serving"
            } else {
                "Stopped"
            }
        )
    })
}

/// The v8 migration's note, as the one notice it raises: how many configs
/// it removed and where the backup is. `None` for anything a user should
/// not hear: an unreadable note, or one that removed nothing.
fn upgrade_removed_rows(raw: &str) -> Option<(usize, String)> {
    let note: serde_json::Value = serde_json::from_str(raw).ok()?;
    let count = |key: &str| note.get(key)?.as_u64();
    let removed = count("custom-config")? + count("extra-core")?;
    let backup = note
        .get("backup")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    (removed > 0).then_some((removed as usize, backup))
}

/// The upgrade's one removal notice, as a warning toast: what was removed
/// and, when the migration took one, where the backup is.
fn upgrade_notice(removed: (usize, String)) -> ToastSpec {
    let (count, backup) = removed;
    let mut message = tpf!("notice.upgrade.removed-rows", count);
    if !backup.is_empty() {
        message.push(' ');
        message.push_str(&tf!("notice.upgrade.removed-rows.backup", path = backup));
    }
    ToastSpec::warning(message).key("upgrade-removed-rows")
}

/// The one place a worker reply changes `App`; the window and the tests share it.
fn apply(app: &mut App, _tx: &mut Tx, msg: Msg) -> bool {
    match msg {
        Msg::Rows(reply) => {
            let RowsReply {
                rows,
                running,
                layout,
                panes,
                group_counts,
                groups,
                traffic,
                health,
                history,
                logs,
                presets,
                global_preset_id,
                rule_sets,
                settings,
                now,
                error,
                restored,
                unclean_exit_snapshot,
                upgrade_removed_rows,
            } = *reply;
            if let Some(error) = error {
                app.load_failed = true;
                app.now = Some(now);
                app.notice = Some(Notice::Error(tf!(
                    "notice.library.read-failed",
                    error = error
                )));
                // The folder-level refusal names the folder: one standing
                // banner, beside the notice, saying the library cannot be
                // read until the folder lets it.
                app.raise_banner(t!("notice.library.banner").to_owned());
                _tx.instant();
                if let Some(count) = unclean_exit_snapshot {
                    if count > 0 {
                        app.toast(
                            ToastSpec::warning(tpf!("notice.quit.unclean-exit", count))
                                .key("unclean-exit"),
                        );
                    }
                }
                if let Some(removed) = upgrade_removed_rows {
                    app.toast(upgrade_notice(removed));
                }
                return true;
            }
            app.load_failed = false;
            app.rows = rows;
            // A load that lands means the folder reads; a refused write may
            // still stand, but a refused read that has healed clears the
            // folder's banner with it.
            app.clear_banner();
            app.running = running;
            app.layout = layout;
            app.group_counts = group_counts;
            app.groups = groups;
            app.traffic = traffic;
            app.health = health;
            app.history = history;
            app.logs = logs;
            app.take_settings(settings);
            app.density = app.settings.density;
            app.set_presets(presets);
            app.global_preset_id = global_preset_id;
            app.rule_sets = rule_sets;
            app.now = Some(now);
            // Once a reply has brought a row, an empty library is one the
            // user emptied, not a first run: the lesson does not show again.
            // Nothing persists this across launches, because nothing in the
            // store says whether a library has ever held a config.
            if !app.rows.is_empty() {
                app.ever_had_configs = true;
            } else if !app.plate_focus_asked {
                // The paste field has the keyboard when the plate opens: the
                // first thing a new user does is paste, and the field is where
                // the paste lands. Asked once, on the first empty reply, so a
                // later read never pulls the keyboard back from the table.
                app.plate_focus_asked = true;
                _tx.focus("first-run-paste", false);
            }
            app.restore_panes(panes);
            app.sync();
            // A reply lands whole: the sparkline draws, it never animates.
            _tx.instant();
            // The first list's launch restore: the LAN rows wait for their
            // confirm, which lands with the rows it names. It is the same
            // confirm a Start all opens, and Cancel starts none of them.
            if let Some(restored) = restored {
                if !restored.gated.is_empty() {
                    app.confirm = Some(Confirm::Batch {
                        lan: restored
                            .gated
                            .iter()
                            .map(|row| (row.name.clone(), row.bind_ip.clone()))
                            .collect(),
                        ids: restored.gated.iter().map(|row| row.id.clone()).collect(),
                    });
                }
                if !restored.failed.is_empty() {
                    app.notice = Some(Notice::Error(tf!(
                        "notice.restore.failed",
                        names = restored.failed.join(", ")
                    )));
                }
            }
            // The boot's one unclean-exit notice: the previous session did
            // not reach an orderly exit and its snapshot still names
            // configs. It rides the first list's reply, so it is per-boot
            // by construction and nothing persists the having-been-shown.
            if let Some(count) = unclean_exit_snapshot {
                if count > 0 {
                    app.toast(
                        ToastSpec::warning(tpf!("notice.quit.unclean-exit", count))
                            .key("unclean-exit"),
                    );
                }
            }
            // The migration's one removal notice. The worker spent the note
            // before the reply left, so a later list can never raise it.
            if let Some(removed) = upgrade_removed_rows {
                app.toast(upgrade_notice(removed));
            }
            // The kit's set is cleared whole: a removed selected row takes
            // the rest with it, as a reload cannot leave ids that are gone.
            let stale = app
                .table
                .selected()
                .any(|key| app.row(domain_id(key)).is_none())
                || app.focus().is_some_and(|id| app.row(&id).is_none());
            if stale {
                app.table.reset_selection();
                app.selection_changed();
            }
            // A menu open on a row that is gone has nothing left to act on.
            if app
                .row_menu
                .as_ref()
                .is_some_and(|(id, _)| app.row(id).is_none())
            {
                app.row_menu = None;
            }
            true
        }
        Msg::Batch {
            verb,
            applied,
            failed,
            generations,
            running,
            health,
            history,
        } => {
            let Some(mut batch) = app.batch.take().filter(|batch| batch.verb == verb) else {
                return false;
            };
            // A row a later single Start or Stop outran reports for an older
            // request: its verdict is not this batch's to count.
            let fence = app.fence.clone();
            let fresh = |id: &String| generations.get(id) == fence.get(id);
            let applied: Vec<String> = applied.into_iter().filter(fresh).collect();
            let failed: Vec<String> = failed
                .into_iter()
                .filter(|(id, _)| fresh(id))
                .map(|(id, _)| app.row(&id).map_or(id, |row| row.name.clone()))
                .collect();
            batch.applied = applied;
            batch.failed = failed;
            batch.finished = true;
            if verb == BatchVerb::Test {
                app.testing = false;
            }
            for id in &running {
                set_running(app, id, true);
            }
            for id in batch.ids.iter().filter(|id| !running.contains(*id)) {
                set_running(app, id, false);
            }
            for (id, verdict) in health {
                if fresh(&id) {
                    app.health.insert(id, verdict);
                }
            }
            for (id, entries) in history {
                if fresh(&id) {
                    app.history.insert(id, entries);
                }
            }
            app.batch = Some(batch);
            app.sync();
            // A batch's result, while the window is out of sight: the same
            // words the status line holds, recorded as one notification.
            // Nothing reaches the notification area in this build.
            if verb == BatchVerb::Start {
                let result = app
                    .batch
                    .as_ref()
                    .map(|batch| batch.result())
                    .unwrap_or_default();
                notify::consider(
                    app,
                    notify::Event::BatchResult,
                    result,
                    _tx.window_visible(),
                );
            }
            true
        }
        Msg::Started {
            id,
            generation,
            result,
            running,
            next_port,
            switched,
        } => {
            if app.fence.get(&id) != Some(&generation) {
                return false;
            }
            // The row as the store holds it, so the inspector's `Auto-start`
            // line says what a restore would do and not what it last read.
            if let Some(row) = switched {
                if let Some(slot) = app.rows.iter_mut().find(|other| other.id == id) {
                    *slot = row;
                }
            }
            let name = app
                .row(&id)
                .map_or_else(|| id.clone(), |row| row.name.clone());
            app.notice = Some(match &result {
                Ok(()) => Notice::Info(tf!("notice.row.started", name = name)),
                // The status line keeps the engine's words for the reader
                // who wants them; the toast is where §Copy's shape lives.
                Err(error) => Notice::Error(tf!("notice.row.error", name = name, error = error)),
            });
            // A start that lands is the mark's colour and nothing louder: no
            // toast on success. A refusal speaks once, and stays to be read.
            if let (Err(error), Some(row)) = (&result, app.row(&id).cloned()) {
                if let EngineError::BadPreset { detail, .. } = error {
                    let words = detail.clone();
                    app.notice = Some(Notice::Error(tf!(
                        "notice.row.error",
                        name = name,
                        error = words
                    )));
                    app.toast(ToastSpec::error(words).action(
                        "toast-change-preset",
                        t!("verb.routing-preset.name"),
                        ToastRun::Open {
                            surface: "preset-attach",
                        },
                    ));
                } else {
                    let spec = start_failure(&row, error, next_port);
                    notify::consider(
                        app,
                        notify::Event::FailedConfig,
                        spec.message.clone(),
                        _tx.window_visible(),
                    );
                    app.toast(spec);
                }
            }
            set_running(app, &id, running);
            app.sync();
            true
        }
        Msg::Stopped {
            id,
            generation,
            running,
            error,
            switched,
        } => {
            if app.fence.get(&id) != Some(&generation) {
                return false;
            }
            if let Some(row) = switched {
                if let Some(slot) = app.rows.iter_mut().find(|other| other.id == id) {
                    *slot = row;
                }
            }
            let name = app
                .row(&id)
                .map_or_else(|| id.clone(), |row| row.name.clone());
            app.notice = Some(match error {
                Some(error) => Notice::Error(tf!("notice.row.error", name = name, error = error)),
                None => Notice::Info(tf!("notice.row.stopped", name = name)),
            });
            set_running(app, &id, running);
            app.sync();
            true
        }
        Msg::LayoutSaved { error } => {
            match error {
                Some(error) => {
                    app.notice = Some(Notice::Error(tf!(
                        "notice.layout.save-failed",
                        error = error
                    )));
                    // The layout lives in the same folder as everything else:
                    // the refusal is the folder's, so the standing banner
                    // says it once and stays.
                    app.raise_banner(tf!("notice.store.write-failed", error = error));
                }
                None => app.clear_banner(),
            }
            true
        }
        Msg::PanesSaved { error } => {
            match error {
                Some(error) => {
                    app.raise_banner(tf!("notice.panes.save-failed", error = error));
                    // A banner lands at once: an animated one keeps its old
                    // height a few frames, and the slot under it overlaps.
                    _tx.instant();
                }
                None => app.clear_banner(),
            }
            true
        }
        Msg::GeometrySaved { error } => {
            match error {
                Some(error) => {
                    app.raise_banner(tf!("notice.store.write-failed", error = error));
                }
                None => app.clear_banner(),
            }
            true
        }
        Msg::RowMoved { id, result } => match result {
            Ok(row) => {
                if let Some(slot) = app.rows.iter_mut().find(|other| other.id == id) {
                    *slot = row;
                }
                app.sync();
                true
            }
            Err(error) => {
                let words = store_words(&error);
                app.notice = Some(Notice::Error(tf!("notice.row.move-failed", error = words)));
                false
            }
        },
        Msg::Deleted {
            removed_ids,
            removed_names,
            failed,
        } => {
            let gone: HashSet<&str> = removed_ids.iter().map(String::as_str).collect();
            let selected_removed = app
                .selected_ids()
                .iter()
                .any(|id| gone.contains(id.as_str()));
            // The rows as they were, for the Undo: taken before they go.
            let removed_rows: Vec<ProxyConfig> = app
                .rows
                .iter()
                .filter(|row| gone.contains(row.id.as_str()))
                .cloned()
                .collect();
            app.rows.retain(|row| !gone.contains(row.id.as_str()));
            for id in &removed_ids {
                app.running.remove(id);
            }
            if selected_removed {
                app.reset_table_selection();
            }
            // The status line keeps core's own sentence; the toast is the
            // product speaking, so it says the count in the catalogue's
            // voice. A delete is immediate, and one that can be undone says
            // so: the removed rows ride the toast for exactly its lifetime.
            app.notice = Some(Notice::Info(manyproxy_core::bulk_delete_result_message(
                &removed_names,
                &failed,
            )));
            let spec = if removed_rows.is_empty() {
                ToastSpec::error(delete_words(&removed_names, &failed))
            } else {
                let batch = app.toasts.next_batch();
                ToastSpec::success(delete_words(&removed_names, &failed)).undo(batch, removed_rows)
            };
            app.toast(spec);
            app.sync();
            true
        }
        Msg::RefreshesStarted => {
            // Nothing changed on screen yet: each group's own reply is
            // what shows. The poll keeps running so the body's job lands.
            false
        }
        Msg::Refreshed {
            id,
            name,
            error,
            outcome,
        } => {
            app.refreshing.remove(&id);
            // One refresh, one story: a batch over several groups is said
            // once, when the last of them lands, and never one toast each.
            app.refresh_results.push(forms::sub::RefreshResult {
                name,
                error,
                outcome,
            });
            if app.refreshing.is_empty() {
                // The store moved: its rows and the groups' own facts are
                // read again, whole, the way every other write lands. One
                // read for the batch, not one per group.
                app.load();
                let results = std::mem::take(&mut app.refresh_results);
                let words = forms::sub::refresh_words(&results);
                // The status line is a single 240pt slot: give it the whole
                // headline ("roasters" did not refresh), not the full cause
                // that only fits in the toast beside it. Truncating a long
                // reason mid-word at the top right was a clipping bug.
                let status_words = if words.failed {
                    words
                        .words
                        .split_once(": ")
                        .map_or(words.words.clone(), |(head, _)| head.to_owned())
                } else {
                    words.words.clone()
                };
                app.notice = Some(if words.failed {
                    Notice::Error(status_words)
                } else {
                    Notice::Info(status_words)
                });
                let spec = if words.failed {
                    ToastSpec::error(words.words)
                        .key("group-refresh-error")
                        .action(
                            "toast-show-groups",
                            t!("verb.groups.name"),
                            forms::ToastRun::Open { surface: "groups" },
                        )
                } else {
                    ToastSpec::success(words.words).key("group-refresh-ok")
                };
                app.toast(spec);
            }
            true
        }
        Msg::Imported { result } => {
            app.importing = false;
            match result {
                Ok(summary) => {
                    // What landed is the store's count, never the parse's: a
                    // link that names a config the library already had is
                    // said as a duplicate, and not as imported.
                    if !summary.imported_ids.is_empty() {
                        app.load();
                    }
                    // The refusal's sentence is built once: the toast and the
                    // plate say the same words. `reason` is the first
                    // refusal's cause, a clause with no full stop of its own;
                    // with more than one line refused it is the first of them.
                    let refusal = summary
                        .refused
                        .clone()
                        .filter(|_| summary.imported == 0)
                        .map(|reason| {
                            if summary.failed > 1 {
                                tf!(
                                    "notice.import.nothing.more",
                                    reason = reason,
                                    failed = summary.failed - 1
                                )
                            } else {
                                tf!("notice.import.nothing", reason = reason)
                            }
                        });
                    app.plate.report = Some(first_run::Report {
                        imported: summary.imported,
                        duplicates: summary.duplicates,
                        refused: refusal.clone(),
                    });
                    // The preview closes when something landed. With nothing
                    // imported it stays open, so the line that did not parse
                    // and the reason stay in front of the user.
                    if summary.imported > 0 && app.preview.take().is_some() {
                        app.plate.edit = rune::TextEdit::default();
                    }
                    if let Some(words) = refusal {
                        app.notice = Some(Notice::Error(words.clone()));
                        app.toast(ToastSpec::error(words));
                    } else {
                        // The voice: the count first, then what did not
                        // happen as its own sentence. Never a clause hung
                        // off a dot, and never a count the store did not
                        // write.
                        let mut words = forms::import::imported_words(summary.imported);
                        words.push('.');
                        if summary.duplicates > 0 {
                            words.push_str(&tf!(
                                "notice.import.duplicates",
                                counted = forms::import::counted(summary.duplicates, "was", "were")
                            ));
                        }
                        if summary.refused.is_some() {
                            words.push_str(&tf!(
                                "notice.import.did-not-import",
                                counted = forms::import::counted(summary.failed, "item", "items")
                            ));
                        }
                        app.notice = Some(Notice::Info(words.clone()));
                        // Some lines landed and some did not: a warning, so
                        // it stays to be read rather than timing out.
                        app.toast(if summary.failed > 0 {
                            ToastSpec::warning(words)
                        } else {
                            ToastSpec::success(words)
                        });
                    }
                }
                Err(error) => {
                    app.notice = Some(Notice::Error(error.clone()));
                    app.toast(ToastSpec::error(error));
                }
            }
            true
        }
        Msg::GroupAdded { result, existing } => {
            app.group_committing = false;
            match (result, existing) {
                (_, Some(name)) => {
                    app.group_form.commit_error = Some(tf!("notice.group.duplicate", name = name));
                }
                (Ok(group), None) => {
                    let name = group.name.clone();
                    let linked = group.url.is_some();
                    app.group_form = forms::GroupForm::blank();
                    app.load();
                    // Adding a linked group is a request: the first fetch is
                    // the user's. A manual group has nothing to fetch.
                    if linked {
                        app.refresh_group(&group.id);
                    }
                    let status = if linked {
                        tf!("notice.group.added.fetching", name = name)
                    } else {
                        tf!("notice.group.added", name = name)
                    };
                    app.notice = Some(Notice::Info(status));
                    app.toast(ToastSpec::success(tf!("notice.group.added", name = name)));
                }
                (Err(error), None) => {
                    app.group_form.commit_error = Some(tf!(
                        "notice.group.add-failed",
                        error = trim_sentence(&error)
                    ));
                }
            }
            true
        }
        Msg::GroupUpdated { result } => {
            app.group_committing = false;
            match result {
                Ok(group) => {
                    app.group_form = forms::GroupForm::blank();
                    app.load();
                    let words = tf!("notice.group.saved", name = group.name);
                    app.notice = Some(Notice::Info(words.clone()));
                    app.toast(ToastSpec::success(words));
                }
                Err(error) => {
                    app.group_form.commit_error = Some(tf!(
                        "notice.group.save-failed",
                        error = trim_sentence(&error)
                    ));
                }
            }
            true
        }
        Msg::GroupLinkRemoved { id, name, result } => {
            match result {
                Ok(true) => {
                    if app
                        .group_form
                        .baseline
                        .as_ref()
                        .is_some_and(|group| group.id == id)
                    {
                        app.group_form = forms::GroupForm::blank();
                    }
                    app.load();
                    app.notice = Some(Notice::Info(tf!(
                        "notice.group.link-removed.stay",
                        name = name
                    )));
                    app.toast(ToastSpec::success(tf!(
                        "notice.group.link-removed.stay-sentence",
                        name = name
                    )));
                }
                Ok(false) => {
                    app.notice = Some(Notice::Info(tf!(
                        "notice.group.link-already-removed",
                        name = name
                    )));
                    app.toast(ToastSpec::warning(tf!(
                        "notice.group.link-already-removed.sentence",
                        name = name
                    )));
                }
                Err(error) => {
                    app.notice = Some(Notice::Error(tf!(
                        "notice.group.link-remove-failed",
                        name = name,
                        error = trim_sentence(&error)
                    )));
                    app.toast(ToastSpec::error(tf!(
                        "notice.group.link-remove-failed.sentence",
                        name = name,
                        error = trim_sentence(&error)
                    )));
                }
            }
            true
        }
        Msg::GroupDeleted { id, name, result } => {
            match result {
                Ok(()) => {
                    if app
                        .group_form
                        .baseline
                        .as_ref()
                        .is_some_and(|group| group.id == id)
                    {
                        app.group_form = forms::GroupForm::blank();
                    }
                    // A scope whose group is gone is a scope with no rows:
                    // the nav returns to All rather than show an empty lens
                    // with no way back.
                    if app.scope == LibraryScope::Group(id.clone()) {
                        app.set_scope(LibraryScope::All);
                    }
                    app.load();
                    app.notice = Some(Notice::Info(tf!("notice.group.deleted", name = name)));
                    app.toast(ToastSpec::success(tf!(
                        "notice.group.deleted.sentence",
                        name = name
                    )));
                }
                Err(error) => {
                    let words = tf!(
                        "notice.group.delete-failed",
                        name = name,
                        error = trim_sentence(&error)
                    );
                    app.notice = Some(Notice::Error(words.clone()));
                    app.toast(ToastSpec::error(words));
                }
            }
            true
        }
        Msg::PresetSaved {
            id,
            result,
            reapplied,
        } => {
            app.preset_committing = false;
            match result {
                Ok(preset) => {
                    app.preset_form = forms::PresetForm::blank();
                    app.load();
                    // The manager's own success words stand down when rows
                    // were put on the new rules: that count is the story.
                    if !report_reapplies(app, &reapplied) {
                        let rules = forms::preset::rules_words(
                            preset.rules().map(|rules| rules.len()).unwrap_or(0),
                        );
                        let words = tf!(
                            "notice.preset.saved",
                            name = preset.name,
                            verb = text_named(if id.is_some() {
                                "notice.preset.verb.saved"
                            } else {
                                "notice.preset.verb.added"
                            }),
                            rules = rules
                        );
                        app.notice = Some(Notice::Info(words.clone()));
                        app.toast(ToastSpec::success(words));
                    }
                }
                Err(error) => {
                    let what = text_named(if id.is_some() {
                        "notice.preset.verb.saved"
                    } else {
                        "notice.preset.verb.added"
                    });
                    let words = store_words(&error);
                    app.preset_form.commit_error = Some(tf!(
                        "notice.preset.save-failed",
                        what = what,
                        error = trim_sentence(&words)
                    ));
                }
            }
            true
        }
        Msg::PresetRemoved {
            id,
            name,
            result,
            reapplied,
        } => {
            match result {
                Ok(true) => {
                    // The draft was on the preset that is gone: it is a blank
                    // draft now, and the rule editor over it closes with it.
                    if app
                        .preset_form
                        .baseline
                        .as_ref()
                        .is_some_and(|preset| preset.id == id)
                    {
                        app.preset_form = forms::PresetForm::blank();
                        app.rule_editor = false;
                    }
                    app.load();
                    // The removal's own success words stand down when rows
                    // were put on the default's rules: that count is the story.
                    if !report_reapplies(app, &reapplied) {
                        let words = tf!("notice.preset.removed", name = name);
                        app.notice = Some(Notice::Info(words.clone()));
                        app.toast(ToastSpec::success(words));
                    }
                }
                Ok(false) => {
                    let words = tf!("notice.preset.already-removed", name = name);
                    app.notice = Some(Notice::Info(words.clone()));
                    app.toast(ToastSpec::warning(tf!(
                        "notice.preset.already-removed.sentence",
                        name = name
                    )));
                }
                Err(error) => {
                    let words = tf!(
                        "notice.preset.remove-failed",
                        name = name,
                        error = trim_sentence(&error)
                    );
                    app.notice = Some(Notice::Error(words.clone()));
                    app.toast(ToastSpec::error(tf!(
                        "notice.preset.remove-failed.sentence",
                        name = name,
                        error = trim_sentence(&error)
                    )));
                }
            }
            true
        }
        Msg::PresetAttached {
            config,
            preset,
            result,
            reapplied,
        } => {
            match result {
                Ok(row) => {
                    let name = row.name.clone();
                    if let Some(slot) = app.rows.iter_mut().find(|other| other.id == config) {
                        *slot = row;
                    }
                    app.sync();
                    // The attach's own words stand down when the row took the
                    // new rules as it served: that is the story.
                    if !report_reapplies(app, &reapplied) {
                        let words = match preset.as_deref() {
                            Some(id) => tf!(
                                "notice.preset.attached",
                                name = name,
                                preset = app.preset_display_name(id)
                            ),
                            None => tf!("notice.preset.detached", name = name),
                        };
                        app.notice = Some(Notice::Info(words));
                    }
                    // The engine may have re-applied the row: `running` is
                    // the engine's word, read back whole.
                    app.load();
                }
                Err(error) => {
                    let name = app.row(&config).map_or(config, |row| row.name.clone());
                    let words = store_words(&error);
                    app.notice = Some(Notice::Error(tf!(
                        "notice.preset.attach-failed",
                        name = name,
                        error = trim_sentence(&words)
                    )));
                }
            }
            true
        }
        Msg::GlobalPresetSaved {
            id,
            result,
            reapplied,
        } => {
            match result {
                Ok(saved_id) => {
                    app.global_preset_id = saved_id;
                    // The change's own success words stand down when rows
                    // were put on the new default: that count is the story.
                    if !report_reapplies(app, &reapplied) {
                        let label = app.preset_display_name(&app.global_preset_id).to_owned();
                        let words = tf!("form.preset.global.updated", name = label);
                        app.notice = Some(Notice::Info(words.clone()));
                        app.toast(ToastSpec::success(words));
                    }
                    app.load();
                }
                Err(error) => {
                    let words = store_words(&error);
                    app.notice = Some(Notice::Error(tf!(
                        "form.preset.global.set-failed",
                        error = trim_sentence(&words)
                    )));
                    app.toast(ToastSpec::error(tf!(
                        "form.preset.global.set-failed",
                        error = trim_sentence(&words)
                    )));
                }
            }
            let _ = id;
            true
        }
        Msg::HealthCleared { error } => {
            match error {
                Some(error) => {
                    app.notice = Some(Notice::Error(tf!(
                        "notice.health.clear-failed",
                        error = error
                    )));
                }
                None => {
                    app.health.clear();
                    app.history.clear();
                    app.notice = Some(Notice::Info(t!("notice.health.cleared").to_owned()));
                }
            }
            _tx.instant();
            app.sync();
            true
        }
        Msg::Polled(reply) => {
            let PollReply {
                binary,
                lines,
                conns,
                traffic,
                crashed,
                processes,
                database_bytes,
                now,
                started_at,
            } = *reply;
            app.engine = match binary {
                Ok(()) => Engine::Ready,
                Err((binary, searched)) => Engine::Missing { binary, searched },
            };
            app.console_ring.extend(lines);
            if app.console_ring.len() > console::RING {
                let over = app.console_ring.len() - console::RING;
                app.console_ring.drain(..over);
            }
            app.console_conns = conns;
            app.traffic = traffic;
            app.crashed = crashed;
            app.engine_processes = processes;
            app.database_bytes = database_bytes;
            app.now = Some(now);
            app.launched_at = Some(started_at);
            // Data arriving changes text and mark in place: a reply lands at
            // once, and no row animates on it.
            _tx.instant();
            app.sync();
            true
        }
        Msg::Reprobed { health, history } => {
            for (id, verdict) in health {
                app.health.insert(id, verdict);
            }
            for (id, entries) in history {
                app.history.insert(id, entries);
            }
            _tx.instant();
            app.sync();
            true
        }
        Msg::TestsStopped => {
            app.testing = false;
            app.notice = Some(Notice::Info(t!("notice.tests.stopping").to_owned()));
            true
        }
        Msg::Tested {
            id,
            generation,
            result,
            history,
        } => {
            // A later request on the row outran this probe: its verdict is
            // stale, exactly as a Start or Stop reply loses to its successor.
            if app.fence.get(&id) != Some(&generation) {
                return false;
            }
            match result {
                Ok(verdict) => {
                    let name = app
                        .row(&id)
                        .map_or_else(|| id.clone(), |row| row.name.clone());
                    let summary = verdict.summary();
                    app.health.insert(id.clone(), verdict);
                    app.history.insert(id.clone(), history);
                    app.notice = Some(Notice::Info(tf!(
                        "notice.row.tested",
                        name = name,
                        health = summary
                    )));
                }
                Err(words) => {
                    let name = app
                        .row(&id)
                        .map_or_else(|| id.clone(), |row| row.name.clone());
                    app.notice = Some(Notice::Error(tf!(
                        "notice.row.error",
                        name = name,
                        error = words
                    )));
                }
            }
            _tx.instant();
            app.sync();
            true
        }
        Msg::Added { result, lan } => {
            app.committing = false;
            match result {
                Ok(row) => {
                    let name = row.name.clone();
                    app.editor = None;
                    app.rows.push(row.clone());
                    app.sync();
                    app.table.select(row_key(&row.id));
                    app.cursor_moved();
                    let words = if lan {
                        tf!("notice.row.added.lan", name = name)
                    } else {
                        tf!("notice.row.added", name = name)
                    };
                    app.notice = Some(Notice::Info(words.clone()));
                    app.toast(ToastSpec::success(words));
                    true
                }
                Err(error) => {
                    // The dialog stays open with the failure on its field.
                    let words = store_words(&error);
                    app.form.commit_error = Some(forms::FormError {
                        field: field_of(&error),
                        message: tf!("notice.config.add-failed", error = words),
                        engine_words: Some(error.to_string()),
                        revealed: false,
                    });
                    // A store refusal is the folder's, whatever the draft's
                    // field says: the banner names it and stands.
                    app.raise_banner(tf!("notice.store.write-failed", error = words));
                    true
                }
            }
        }
        Msg::Updated {
            id,
            result,
            restart,
        } => {
            app.committing = false;
            match result {
                Ok(row) => {
                    app.editor = None;
                    // The table shows what the store holds. A rolled-back
                    // restart put the previous row back, and so does a
                    // stranded one whose rollback reached the store; only a
                    // rollback the store refused leaves the new row stored.
                    let stored = match restart {
                        Restart::RolledBack(_)
                        | Restart::Stranded {
                            rollback: RollbackFailure::WrittenNotStarted(_),
                            ..
                        } => app.row(&id).cloned(),
                        _ => None,
                    }
                    .unwrap_or(row);
                    let name = stored.name.clone();
                    if let Some(slot) = app.rows.iter_mut().find(|other| other.id == id) {
                        *slot = stored.clone();
                    }
                    app.sync();
                    match restart {
                        // The row was not serving, and is not now: the save
                        // is the whole story.
                        Restart::NotServing => {
                            let words = tf!("notice.config.saved", name = name);
                            app.notice = Some(Notice::Info(words.clone()));
                            app.toast(ToastSpec::success(words));
                        }
                        Restart::Restarted => {
                            set_running(app, &id, true);
                            let words = tf!("notice.config.saved-restarted", name = name);
                            app.notice = Some(Notice::Info(words.clone()));
                            app.toast(ToastSpec::success(words));
                        }
                        // The engine refused the new settings; the previous
                        // ones are back in the store and serving again.
                        Restart::RolledBack(refused) => {
                            set_running(app, &id, true);
                            let words = crate::forms::engine_words(&refused);
                            let head = tf!("notice.config.rollback.head", name = name);
                            app.notice = Some(Notice::Error(head));
                            app.toast(
                                ToastSpec::error(tf!(
                                    "notice.config.rollback.serving",
                                    name = name
                                ))
                                .detail(words)
                                .action(
                                    "toast-edit-config",
                                    t!("toast.edit-config"),
                                    forms::ToastRun::Open { surface: "config" },
                                ),
                            );
                        }
                        // The new settings did not start, and neither did
                        // the previous ones: the store holds the settings
                        // that worked, and nothing serves.
                        Restart::Stranded {
                            refused,
                            rollback: RollbackFailure::WrittenNotStarted(error),
                        } => {
                            set_running(app, &id, false);
                            let words = crate::forms::engine_words(&refused);
                            let head = tf!("notice.config.rollback.head", name = name);
                            app.notice = Some(Notice::Error(head));
                            app.toast(
                                ToastSpec::error(tf!(
                                    "notice.config.rollback.stranded",
                                    name = name,
                                    error = error
                                ))
                                .detail(words)
                                .action(
                                    "toast-edit-config",
                                    t!("toast.edit-config"),
                                    forms::ToastRun::Open { surface: "config" },
                                ),
                            );
                        }
                        // The new settings did not start, and the previous
                        // ones could not be written back: the store holds the
                        // new settings, and nothing serves.
                        Restart::Stranded {
                            refused,
                            rollback: RollbackFailure::NotWritten(error),
                        } => {
                            set_running(app, &id, false);
                            let words = crate::forms::engine_words(&refused);
                            let head = tf!("notice.config.rollback.head", name = name);
                            app.notice = Some(Notice::Error(head));
                            app.toast(
                                ToastSpec::error(tf!(
                                    "notice.config.rollback.not-written",
                                    name = name,
                                    error = error
                                ))
                                .detail(words)
                                .action(
                                    "toast-edit-config",
                                    t!("toast.edit-config"),
                                    forms::ToastRun::Open { surface: "config" },
                                ),
                            );
                        }
                    }
                    true
                }
                Err(error) => {
                    let name = app
                        .row(&id)
                        .map_or_else(|| "The config".to_owned(), |row| row.name.clone());
                    let words = store_words(&error);
                    app.form.commit_error = Some(forms::FormError {
                        field: field_of(&error),
                        message: format!("{name} was not saved: {words}."),
                        engine_words: Some(error.to_string()),
                        revealed: false,
                    });
                    // The save lives in the folder: its refusal raises the
                    // folder's banner beside the field's own words.
                    app.raise_banner(tf!("notice.store.write-failed", error = words));
                    true
                }
            }
        }
        Msg::Restored { batch, result } => {
            // The offer is spent whichever way the write went: its toast goes.
            app.toasts.close_undo(batch);
            match result {
                Ok(rows) => {
                    let names: Vec<String> = rows.iter().map(|row| row.name.clone()).collect();
                    app.rows.extend(rows);
                    app.sync();
                    let words = restore_words(&names, names.len());
                    app.notice = Some(Notice::Info(words.clone()));
                    app.toast(ToastSpec::success(words));
                }
                Err(error) => {
                    app.toast(
                        ToastSpec::error(tf!(
                            "notice.delete.undo-failed",
                            error = store_words(&error)
                        ))
                        .detail(error.to_string()),
                    );
                }
            }
            true
        }
        Msg::SettingsSaved { result } => {
            match result {
                // The store's truth, whatever the window showed meanwhile.
                Ok(settings) => app.take_settings(*settings),
                Err((setting, error)) => {
                    // The card that asked says so, where the user is looking;
                    // the status line says it too, for a card scrolled away.
                    let name = CARDS
                        .iter()
                        .find(|card| card.id == setting.card())
                        .map(|card| card.name());
                    app.notice = Some(Notice::Error(tf!(
                        "notice.setting.save-failed",
                        name = name.unwrap_or_else(|| t!("notice.setting.unnamed")),
                        error = trim_sentence(&error)
                    )));
                    app.settings_page.failure = Some((setting.card(), error));
                }
            }
            true
        }
        Msg::PortChanged { id, result } => {
            match result {
                Ok(row) => {
                    let name = row.name.clone();
                    let port = row.port;
                    if let Some(slot) = app.rows.iter_mut().find(|other| other.id == id) {
                        *slot = row.clone();
                    }
                    app.sync();
                    // The row was stopped when the port was found taken, so
                    // the move is not a restart: it is the start that was
                    // asked for, on the port that is free.
                    app.notice = Some(Notice::Info(tf!(
                        "notice.port.moved",
                        name = name,
                        port = port
                    )));
                    app.start(row);
                }
                Err(error) => {
                    app.toast(
                        ToastSpec::error(tf!(
                            "notice.port.change-failed",
                            error = store_words(&error)
                        ))
                        .detail(error.to_string()),
                    );
                }
            }
            true
        }
        Msg::Quitting {
            serving,
            snapshot_refused,
        } => {
            // The quit's job is done. The app ends here; the worker wrote
            // the snapshot in the same job, holding anything it could not
            // stop, as a killed process leaves it. What still serves is
            // shown serving until the window goes, never as stopped.
            let kept: HashSet<String> = serving.into_iter().collect();
            app.running.retain(|id| kept.contains(id));
            app.started_at.retain(|id, _| kept.contains(id));
            app.sync();
            if let Some(error) = snapshot_refused {
                // The window is about to go; the banner is what the tray's
                // reopen reads on the next boot's stale state. Raise it all
                // the same: the contract is one banner per refused write.
                app.raise_banner(tf!("notice.store.write-failed", error = error));
            }
            _tx.quit();
            true
        }
    }
}

fn set_running(app: &mut App, id: &str, running: bool) {
    if running {
        if app.running.insert(id.to_owned()) {
            // The reply's own clock, so "Serving since" is measured from the
            // same instant every other relative figure is.
            if let Some(now) = app.now {
                app.started_at.entry(id.to_owned()).or_insert(now);
            }
        }
    } else {
        app.running.remove(id);
        app.started_at.remove(id);
    }
}

/// What a preset change's re-applies say, said once: every refusal is its
/// own error notice and toast naming the row and why it kept its previous
/// rules. Returns whether anything was said: then the caller's own success
/// words stand down, so one action never stacks two success toasts and a
/// refusal is never covered by a success line.
fn report_reapplies(app: &mut App, reapplied: &[(String, Restart)]) -> bool {
    let mut refused = false;
    for (id, restart) in reapplied {
        if let Restart::RolledBack(why) = restart {
            refused = true;
            let name = app
                .row(id)
                .map_or_else(|| id.clone(), |row| row.name.clone());
            // The engine names the row inside its own preset refusal; the
            // notice already does, so the envelope is not said twice.
            let words = match why {
                EngineError::BadPreset { detail, .. } => detail.clone(),
                other => crate::forms::engine_words(other),
            };
            let error = tf!(
                "notice.preset.reapply-failed",
                name = name,
                error = trim_sentence(&words)
            );
            app.notice = Some(Notice::Error(error.clone()));
            app.toast(ToastSpec::error(error));
        }
    }
    let moved = reapplied
        .iter()
        .filter(|(_, restart)| matches!(restart, Restart::Restarted))
        .count();
    if moved > 0 {
        let words = tp!("notice.preset.reapplied", moved);
        app.toast(ToastSpec::success(words.clone()));
        if !refused {
            app.notice = Some(Notice::Info(words));
        }
    }
    moved > 0 || refused
}

/// The kit keys a row by its element key, `row-{id}`; state tracks the domain id.
fn row_key(id: &str) -> String {
    format!("row-{id}")
}

/// The whole of `row` as a patch: what a rolled-back restart writes back.
fn patch_of(row: &ProxyConfig) -> ConfigPatch {
    ConfigPatch {
        name: Some(row.name.clone()),
        protocol: Some(row.protocol.clone()),
        params: Some(row.params.clone()),
        group: Some(row.group.clone()),
        bind_ip: Some(row.bind_ip.clone()),
        port: Some(row.port.to_string()),
    }
}

/// The field a failed write names, so the dialog can put the message on
/// it. A failure that belongs to no field reads as `None` and the dialog
/// shows it at its foot.
fn field_of(error: &StoreError) -> Option<&'static str> {
    crate::dialog::field_error_target(error).map(|(field, _)| field)
}

/// The store's failure at the user's level: the first clause, without the
/// field prefix the store prints for a log.
fn store_words(error: &StoreError) -> String {
    match error {
        StoreError::Invalid(errors) => errors
            .first()
            .map(|first| first.message.clone())
            .unwrap_or_else(|| "the store refused it".to_owned()),
        other => other.to_string(),
    }
}

fn domain_id(key: &str) -> &str {
    key.strip_prefix("row-").unwrap_or(key)
}

fn table(app: &App, kit: &'static Kit, overlays: &mut Vec<El>) -> El {
    // A selection is a wash and a rim, never an accent fill: the kit's own
    // selection tint follows the accent, so the table takes the contract's.
    // The pitch and the header height are the density's, from the one source
    // the press test and the table's floor read too.
    let mut table = Table::new(
        |app: &App| &app.table,
        |app: &mut App| &mut app.table,
        |app: &App| app.visible.len(),
        |app: &App, i| Cow::Owned(format!("row-{}", app.visible[i])),
    )
    .name("Configurations")
    .scroll_wide(true)
    .frozen_columns(2)
    .style(TableStyle {
        selected: palette::tones(kit.dark).wash,
        ..table_style(app.density, kit)
    });
    // The lead gutter is a column, so header and body stay aligned under the
    // kit's own layout: fixed at the contract's gutter, never sorted or
    // dragged, titled empty. It is not in the layout; the layout's order is
    // the user's and the gutter is not the user's to move.
    table = table.column(
        TableColumn::new(LEAD, "")
            .width(mark::GUTTER)
            .min(mark::GUTTER)
            .max(mark::GUTTER)
            .resizable(false),
    );
    // An unset Name is as wide as the library's widest nameplate, or as the
    // room the kit's last laid out viewport leaves (nothing on the first
    // frame); the reserve takes what the named columns leave.
    let viewport = rune::memo::layout_with("table/viewport", |r| r[2]).unwrap_or(1280.0);
    let name_width = columns::unset_name_width(&app.layout, viewport, app.name_width);
    for column in columns::table_columns(&app.layout, name_width) {
        table = table.column(column);
    }
    table = table.column(columns::reserve_column());
    // The row's More menu opens at the point it was asked for, so it is built
    // here, where the overlay layer is in reach; the row hook has none.
    if let Some((id, point)) = &app.row_menu {
        batch::row_menu(app, id, *point, kit, overlays);
    }
    table
        .row(move |app: &App, i, row| {
            let id = app.visible.get(i).cloned();
            // A selected row wears the contract's rim inside its own edge. The
            // kit mixes its hover from the selection colour, which here is an
            // opaque wash, so the row takes the kit's own hover token instead:
            // a hovered row is a tint, never a grey band.
            let selected = id
                .as_deref()
                .is_some_and(|id| app.table.is_selected(row_key(id).as_str()));
            let row = if selected {
                row.outline(1.0, -1.0, palette::tones(kit.dark).rim)
            } else {
                row
            };
            row.hover(kit.c.hover)
                .hover_group()
                .border_sides([0.0, 0.0, 1.0, 0.0], palette::tones(kit.dark).divider)
                // The second path to every row verb: the right-click opens the
                // full menu, and takes the row into the set only when it is
                // not already there, so a multi-selection survives it.
                .on_secondary_press(move |app: &mut App, point, _| {
                    // The row element is keyed by this id, so the handler
                    // belongs to this row wherever it sits.
                    if let Some(id) = id.clone() {
                        app.open_row_menu(&id, point);
                    }
                })
        })
        .cell(move |app: &App, i, column| {
            // The kit indexes rows by position; `sorted` says which row that is.
            let row = app.shown(i);
            if column == LEAD {
                return match row {
                    // Starting and Failed need facts R2a does not track yet;
                    // they arrive with the engine-status task. A chain's mark
                    // is its last hop's health, which arrives with task 05.
                    Some(row) => mark::lead(app.phase(&row.id), kit),
                    None => Cell::text(""),
                };
            }
            if column == columns::RESERVE {
                return columns::reserve_cell(
                    row.map(|r| r.id.as_str()),
                    kit,
                    row.is_some_and(|r| app.running.contains(&r.id)),
                    row.map_or("", |r| r.name.as_str()),
                    row.is_some_and(|r| columns::keeps_actions(app.phase(&r.id))),
                );
            }
            let Some(column) = ColumnId::from_id(column) else {
                return Cell::text("");
            };
            match row {
                Some(row) => columns::cell_for_density(
                    row,
                    column,
                    kit,
                    app.density,
                    columns::RowFacts {
                        fold: &columns::Fold::of(&app.layout, app.density),
                        via: app.via(&row.id),
                        health: app.health.get(&row.id),
                        history: app.history.get(&row.id).map(Vec::as_slice),
                        upstream: app.upstreams.get(&row.id).map(String::as_str),
                        traffic: app.traffic.get(&row.id).copied(),
                        serving: app.running.contains(&row.id),
                    },
                ),
                None => Cell::text(""),
            }
        })
        .on_select(|app: &mut App, _key, _| app.cursor_moved())
        // Enter and a double-click act on the row they land on; the set stays.
        .on_open(|app: &mut App, key, _| {
            let id = domain_id(key).to_owned();
            if app.row(&id).is_some() {
                let verb = if app.running.contains(&id) {
                    BatchVerb::Stop
                } else {
                    BatchVerb::Start
                };
                app.row_action(id, verb);
            }
        })
        .on_sort(|app: &mut App, column, direction, _| {
            app.sort(ColumnId::from_id(column), direction)
        })
        // The kit has already moved its own column; the layout takes the same
        // move, and the reconcile puts the kit back in step with it.
        .on_reorder(|app: &mut App, from, to, _| {
            app.edit_layout(|layout| columns::move_visible(layout, from, to));
        })
        // No `on_column_fit`: the kit's own double-click on a header edge then
        // resets the column, which is the gesture the old table had. Fit is
        // the sheet's button.
        // The kit's root is keyed `table` and its viewport grows into a
        // bounded parent: the split's slot, or the column that stands in for
        // it while the console is closed, gives it the height.
        .build(app, kit)
        .on_any_press(|app: &mut App, button, press, _| app.clear_on_chrome_press(&press, button))
        .w_full()
        .h_full()
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
