//! The console: one dock under the table, 160 to 480, its height persisted.
//! Three tabs (`Logs | Connections | Traffic`), the level filter with pause
//! and clear on Logs, and the scope chips `All | Selected` at the strip's
//! right.
//!
//! Belongs: the dock's chrome and its three bodies, the log ring the Logs tab
//! reads, the connection rows and the traffic totals. Not here: the engine
//! calls (the worker, in `lib.rs`), the split that sizes the dock
//! (`shell.rs`) or the engine bar (`engine_bar.rs`).

use manyproxy_core::{
    conn_exit_of, format_bytes, format_uptime, redact_secrets, strip_ansi_codes, ClashConn,
    ExitTraffic, LogLevel, LogRecord,
};
use rune::{col, el, row, text, El, ScrollSpec, Tx};
use rune_kit::shell::{TabItem, TabOrientation, TabStrip};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Menu, MenuItem};

use crate::{palette, t, tf, tk, tpf, App, ConsoleScope, ConsoleTab};

/// The strip's height: the kit's horizontal tabs are 28pt.
const STRIP: f32 = 28.0;

/// How many lines the Logs tab keeps on screen. The ring holds more; the
/// console is evidence, not an export surface.
pub const RING: usize = 200;

/// A log line as the console keeps it: the engine's words, redacted, tagged
/// with the config it names and the level core read from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub at: i64,
    pub config_id: Option<String>,
    pub level: LogLevel,
    pub message: String,
}

/// One connection the engine reported, with the exit it was claimed by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conn {
    pub core: String,
    pub id: String,
    pub dest: String,
    pub row_id: Option<String>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

impl Conn {
    fn total(&self) -> u64 {
        self.rx_bytes.saturating_add(self.tx_bytes)
    }
}

/// The Connections tab's `Copied` marker outlives the render that set it, so
/// the row it sits on keys the connection's stable `(core, id)` identity, not
/// its place in the per-frame row list. A poll, a sort flip or a scope change
/// then cannot move the marker to a different row.
pub fn conn_copy_key(core: &str, id: &str) -> usize {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    core.hash(&mut hasher);
    id.hash(&mut hasher);
    hasher.finish() as usize
}

/// The three tabs in the strip's order, with the id each carries.
const TABS: [(ConsoleTab, &str, rune_i18n::Key); 3] = [
    (ConsoleTab::Logs, "logs", tk!("console.tab.logs")),
    (
        ConsoleTab::Connections,
        "connections",
        tk!("console.tab.connections"),
    ),
    (ConsoleTab::Traffic, "traffic", tk!("console.tab.traffic")),
];

/// The two scope chips, in the strip's order.
const SCOPES: [(ConsoleScope, &str, rune_i18n::Key); 2] = [
    (ConsoleScope::All, "all", tk!("console.scope.all")),
    (
        ConsoleScope::Selected,
        "selected",
        tk!("console.scope.selected"),
    ),
];

/// The level filter's choices, in the menu's order. `None` is every level.
const LEVELS: [Option<LogLevel>; 5] = [
    None,
    Some(LogLevel::Debug),
    Some(LogLevel::Info),
    Some(LogLevel::Warn),
    Some(LogLevel::Error),
];

fn level_word(level: Option<LogLevel>) -> &'static str {
    match level {
        None => t!("console.level.all"),
        Some(LogLevel::Debug) => t!("console.level.debug"),
        Some(LogLevel::Info) => t!("console.level.info"),
        Some(LogLevel::Warn) => t!("console.level.warn"),
        Some(LogLevel::Error) => t!("console.level.error"),
    }
}

fn level_key(level: Option<LogLevel>) -> &'static str {
    match level {
        None => "all",
        Some(LogLevel::Debug) => "debug",
        Some(LogLevel::Info) => "info",
        Some(LogLevel::Warn) => "warn",
        Some(LogLevel::Error) => "error",
    }
}

/// A log line's level tag in its tone: severity colours the tag only, so an
/// error burst reads as text with red tags and not a solid red block.
fn level_tone(level: LogLevel, kit: &Kit) -> rune::Color {
    let tones = palette::tones(kit.dark);
    match level {
        LogLevel::Error => tones.failed_text[0],
        LogLevel::Warn => tones.advisory_text[0],
        LogLevel::Debug | LogLevel::Info => kit.c.text_muted,
    }
}

/// The figure style every number in the console wears: the kit's mono face
/// with tabular figures, so a digit never shifts as it changes. Nothing on
/// these elements animates.
fn figures(kit: &Kit) -> rune::TextStyle {
    kit.ty.mono.features("'tnum' 1")
}

/// `\u{2193} rx \u{00b7} \u{2191} tx`: one row's two totals.
fn bytes(rx: u64, tx: u64) -> String {
    format!(
        "\u{2193} {} \u{b7} \u{2191} {}",
        format_bytes(rx),
        format_bytes(tx)
    )
}

/// The engine bar's throughput: the stored totals over the current scope, in
/// the bar's tabular mono. Empty until traffic arrives; always mounted, so
/// nothing beside the serving count moves when it does.
pub fn throughput_text(app: &App) -> String {
    let (rx, tx) = app.rows.iter().filter(|row| app.scope.contains(row)).fold(
        (0u64, 0u64),
        |(rx, tx), row| {
            let (row_rx, row_tx) = app.traffic.get(&row.id).copied().unwrap_or_default();
            (rx.saturating_add(row_rx), tx.saturating_add(row_tx))
        },
    );
    if rx == 0 && tx == 0 {
        String::new()
    } else {
        bytes(rx, tx)
    }
}

impl App {
    /// The strip named a tab.
    pub fn set_console_tab(&mut self, id: &str) {
        if let Some((tab, ..)) = TABS.iter().find(|(_, key, _)| *key == id) {
            self.console_tab = *tab;
        }
    }

    /// The dock, or the empty element the closed split mounts in its place.
    ///
    /// One element under one key whether the dock stands or not, so opening
    /// and closing is a height change on it and never an unmount beside a
    /// mount. The content is laid out at the dock's own height once and pinned
    /// to the pane's bottom; the pane clips it. While the split glides, the
    /// content keeps its height and slides up from under the table instead of
    /// reflowing a frame at a time.
    pub fn console(&self, kit: &'static Kit, layer: &mut Vec<El>) -> El {
        if !self.console_open {
            return el().key("console").a11y_hidden();
        }
        let height = self
            .console_height
            .clamp(crate::shell::CONSOLE_MIN, crate::shell::CONSOLE_MAX);
        let body = self.console_content(kit, layer);
        // The pane is the clip. Its child keeps `height` whatever the pane is
        // this frame: an auto height would follow the pane down the glide and
        // rewrap every line on every frame. The pane is shorter than the
        // content while the dock is still sliding in, and the content rides
        // its top edge with its bottom cut by the pane's clip, so the dock
        // appears from its strip down. At rest the two heights are equal and
        // the content's bottom edge is the pane's.
        //
        // Rune clamps a child to its parent's top: a child cannot overflow
        // upward, so no offset can pin a taller child to the parent's bottom
        // edge. The height is what must not move, and it does not.
        col()
            .key("console")
            .w_full()
            .h_full()
            .min_h(0.0)
            .clip_soft(0.0)
            .child(col().key("console-content").w_full().h(height).child(body))
    }

    /// The dock's content: the strip, then the active tab's body.
    fn console_content(&self, kit: &'static Kit, layer: &mut Vec<El>) -> El {
        let body = match self.console_tab {
            ConsoleTab::Logs => self.console_logs(kit),
            ConsoleTab::Connections => self.console_connections(kit),
            ConsoleTab::Traffic => self.console_traffic(kit),
        };
        // Every tab shares the one scope empty state; Connections and Traffic
        // read the scope's rows, Logs its lines.
        let scope_empty =
            self.console_scope == ConsoleScope::Selected && self.table.selected_len() == 0;
        col()
            .key("console-stack")
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(self.console_strip(kit, layer))
            .child(if scope_empty {
                Self::scope_empty(kit)
            } else {
                body
            })
    }

    /// The strip: the three tabs, a spacer, the level filter and pause/clear
    /// on Logs, and the two scope chips at the right.
    fn console_strip(&self, kit: &'static Kit, layer: &mut Vec<El>) -> El {
        let active = TABS
            .iter()
            .find(|(tab, ..)| *tab == self.console_tab)
            .map_or("logs", |(_, id, _)| *id);
        let tabs = TabStrip::new("console-tabs", TabOrientation::Horizontal)
            .tabs(TABS.iter().copied().map(|(_, id, title)| {
                TabItem::<App>::new(id, crate::i18n::text(title))
                    // Missing kit feature: a tab with no leading slot. With
                    // neither avatar nor icon the kit draws a bordered 16pt
                    // box, so each tab takes an empty avatar in its place.
                    .avatar(el())
                    .closable(false)
            }))
            .active(Some(active))
            .label(t!("console.views"))
            // The kit sizes a horizontal strip's tabs to equal shares up to
            // 224pt; a view switcher is as wide as its words.
            .intrinsic_widths(true)
            .on_select(|app: &mut App, id: &str, _| app.set_console_tab(id))
            .build(kit)
            // The strip grows into the room the row leaves it: with no width
            // its tabs collapse and only the action buttons show.
            .grow(1.0)
            .min_w(0.0)
            .h(STRIP);
        let mut strip = row()
            .key("console-strip")
            .w_full()
            .h(STRIP)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .fill(palette::tones(kit.dark).panel)
            .border_sides([1.0, 0.0, 0.0, 0.0], palette::tones(kit.dark).hairline)
            .child(tabs);
        let logs = self.console_tab == ConsoleTab::Logs;
        // Pause, Clear and the level filter are Logs' verbs. They stay
        // mounted on the other tabs and disabled, so the strip never reflows
        // between tabs; a session paused on Logs stays paused across a tab
        // change, and Resume must stay operable or the freeze has no way out.
        strip = strip
            .child(self.level_menu(kit, layer, logs))
            .child(
                Button::new(if self.console_paused() {
                    t!("console.resume")
                } else {
                    t!("console.pause")
                })
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .expanded(self.console_paused())
                .disabled(!logs && !self.console_paused())
                .help(if self.console_paused() {
                    t!("console.resume-help")
                } else {
                    t!("console.pause-help")
                })
                .on_press(|app: &mut App| app.toggle_console_pause())
                .build(kit)
                .key("console-pause"),
            )
            .child(
                Button::new(t!("filter.clear"))
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .disabled(!logs)
                    .help(t!("console.clear-help"))
                    .on_press(|app: &mut App| app.clear_console_logs())
                    .build(kit)
                    .key("console-clear"),
            );
        if self.console_paused() {
            strip = strip.child(
                text(t!("console.paused-badge"))
                    .key("console-paused-badge")
                    .role("status")
                    .font(kit.ty.small)
                    .color(kit.c.text_muted)
                    .shrink(),
            );
        }
        strip.child(row().key("console-scope").gap(2.0).center_y().children(
            SCOPES.iter().copied().map(|(scope, key, title)| {
                Button::new(crate::i18n::text(title))
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .expanded(self.console_scope == scope)
                    .help(t!("console.scope-help"))
                    .on_press(move |app: &mut App| app.set_console_scope(scope))
                    .build(kit)
                    .key(format!("console-scope-{key}"))
            }),
        ))
    }

    /// The level filter: one menu over the four levels plus All. Disabled off
    /// Logs, where it has nothing to filter, and never unmounted.
    fn level_menu(&self, kit: &'static Kit, layer: &mut Vec<El>, enabled: bool) -> El {
        let current = self.console_level;
        let mut menu = Menu::new("console-level")
            .trigger(
                Button::new(level_word(current))
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .expanded(self.console_level_menu)
                    .help(t!("console.level-help"))
                    .disabled(!enabled)
                    .on_press(|app: &mut App| app.console_level_menu = !app.console_level_menu)
                    .build(kit)
                    .key("console-level"),
            )
            .label(t!("console.level.label"))
            .open(self.console_level_menu && enabled)
            .on_close(|app: &mut App| app.console_level_menu = false);
        for level in LEVELS {
            menu = menu.item(
                MenuItem::new(level_word(level))
                    .key(format!("console-level-{}", level_key(level)))
                    .checked(current == level)
                    .on_select(move |app: &mut App| {
                        app.console_level_menu = false;
                        app.console_level = level;
                    }),
            );
        }
        menu.build(kit, layer)
    }

    /// The scope's empty state, every tab's: one honest line. The scope
    /// never bounces back to All on its own; the user chooses the way out.
    fn scope_empty(kit: &'static Kit) -> El {
        col()
            .key("console-scope-empty")
            .w_full()
            .h_full()
            .padding(12.0)
            .child(
                text(t!("console.scope-empty"))
                    .key("console-empty-selected")
                    .font(kit.ty.ui)
                    .color(kit.c.text_muted),
            )
    }

    /// The Logs tab: the ring's lines, oldest first, following its end.
    fn console_logs(&self, kit: &'static Kit) -> El {
        let lines = self.console_log_lines();
        if lines.is_empty() {
            // One reason per empty state. A frozen snapshot may be empty while
            // new lines stream in, so "No log lines yet." would be a lie.
            let words = if self.console_paused() {
                "No lines in the paused view. Resume to see new lines."
            } else if self.console_level.is_some() {
                "No lines at this level."
            } else {
                "No log lines yet."
            };
            return col()
                .key("console-logs")
                .w_full()
                .h_full()
                .padding(12.0)
                .child(
                    text(words)
                        .key("console-empty-logs")
                        .font(kit.ty.ui)
                        .color(kit.c.text_muted),
                );
        }
        let mut list = col()
            .key("console-log-list")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::stick_bottom());
        for (index, line) in lines.iter().enumerate() {
            let tag = format!("[{}]", line.level.as_str());
            list = list.child(
                row()
                    .key(format!("console-log-line-{index}"))
                    .w_full()
                    .h(20.0)
                    .gap(6.0)
                    .center_y()
                    .child(
                        text(tag)
                            .key("tag")
                            .font(figures(kit))
                            .color(level_tone(line.level, kit))
                            .shrink(),
                    )
                    .child(
                        text(line.message.clone())
                            .key("message")
                            .grow(1.0)
                            .min_w(0.0)
                            .font(figures(kit))
                            .color(kit.c.text_base)
                            .truncate()
                            .help(line.message.clone()),
                    ),
            );
        }
        col()
            .key("console-logs")
            .w_full()
            .h_full()
            .min_h(0.0)
            .px(8.0)
            .child(list)
    }

    /// The Connections tab: the live flows through the scope, heaviest first,
    /// each destination a copy that follows the connection.
    fn console_connections(&self, kit: &'static Kit) -> El {
        let rows = self.console_conn_rows();
        if rows.is_empty() {
            return col()
                .key("console-connections")
                .w_full()
                .h_full()
                .padding(12.0)
                .child(
                    text(t!("console.empty-connections"))
                        .key("console-empty-connections")
                        .font(kit.ty.ui)
                        .color(kit.c.text_muted),
                );
        }
        let mut list = col()
            .key("console-conn-list")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(Default::default());
        for conn in &rows {
            let key = conn_copy_key(&conn.core, &conn.id);
            let (name, bind, protocol) = conn_exit_of(&self.rows, conn.row_id.as_deref());
            let dest = if conn.dest.is_empty() {
                "(no destination)".to_owned()
            } else {
                redact_secrets(&conn.dest)
            };
            let dest_value = dest.clone();
            // The endpoint cell carries the `Copy endpoint` help, so its press
            // copies that URL; the help's promise is kept on the same copy
            // path and copied-marker the destination button uses.
            let endpoint_value = bind.clone();
            let copied = self.console_copied == Some(key);
            let mut line = row()
                .key(format!("console-conn-{key}"))
                .w_full()
                .h(24.0)
                .gap(8.0)
                .center_y()
                .child(
                    Button::new(dest)
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .help(t!("console.copy-destination"))
                        .on_press(move |app: &mut App, tx: &mut Tx| {
                            app.console_copied = Some(key);
                            tx.copy(dest_value.clone());
                        })
                        .build(kit)
                        .key("console-conn-dest"),
                );
            // The marker exists only while this connection is the copied one,
            // so a tree dump never finds an empty one on another row.
            if copied {
                line = line.child(
                    text(t!("console.copied"))
                        .key("console-conn-copied-dest")
                        .font(kit.ty.small)
                        .color(kit.c.text_muted)
                        .shrink(),
                );
            }
            list = list.child(
                line.child(
                    text(format!("{name} \u{b7} {protocol}"))
                        .key("console-conn-meta")
                        .grow(1.0)
                        .min_w(0.0)
                        .font(kit.ty.small)
                        .color(kit.c.text_muted)
                        .truncate(),
                )
                .child(
                    text(bind.clone())
                        .key("console-conn-endpoint")
                        .font(figures(kit))
                        .color(kit.c.text_base)
                        .shrink()
                        .help(t!("console.copy-endpoint"))
                        .on_press(move |app: &mut App, tx: &mut Tx| {
                            app.console_copied = Some(key);
                            tx.copy(endpoint_value.clone());
                        }),
                )
                .child(
                    text(bytes(conn.rx_bytes, conn.tx_bytes))
                        .key("console-conn-bytes")
                        .font(figures(kit))
                        .color(kit.c.text_base)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
            );
        }
        col()
            .key("console-connections")
            .w_full()
            .h_full()
            .min_h(0.0)
            .px(8.0)
            .child(list)
    }

    /// The Traffic tab: the scope's session totals, one line per row, then
    /// the runtime lines. Tabular figures, and nothing here animates.
    fn console_traffic(&self, kit: &'static Kit) -> El {
        let exits = self.console_traffic_exits();
        let (rx, tx) = exits.iter().fold((0u64, 0u64), |(rx, tx), exit| {
            (
                rx.saturating_add(exit.rx_bytes),
                tx.saturating_add(exit.tx_bytes),
            )
        });
        let mut body = col()
            .key("console-traffic")
            .w_full()
            .h_full()
            .min_h(0.0)
            .scroll(Default::default())
            .px(8.0)
            .py(6.0)
            .gap(4.0)
            .child(
                row()
                    .key("console-traffic-summary")
                    .w_full()
                    .gap(12.0)
                    .center_y()
                    .child(
                        text(tf!("console.session-rx", bytes = format_bytes(rx)))
                            .key("console-traffic-rx")
                            .role("status")
                            .label(tf!("console.session-rx", bytes = format_bytes(rx)))
                            .font(figures(kit))
                            .color(kit.c.text_base),
                    )
                    .child(
                        text(tf!("console.session-tx", bytes = format_bytes(tx)))
                            .key("console-traffic-tx")
                            .role("status")
                            .label(tf!("console.session-tx", bytes = format_bytes(tx)))
                            .font(figures(kit))
                            .color(kit.c.text_base),
                    )
                    .child(
                        text(tf!(
                            "console.visible-rows",
                            rows = exits.iter().filter(|exit| exit.total() > 0).count()
                        ))
                        .key("console-traffic-rows")
                        .role("status")
                        .font(figures(kit))
                        .color(kit.c.text_muted),
                    ),
            );
        if exits.is_empty() {
            body = body.child(
                text(t!("console.empty-traffic"))
                    .key("console-empty-traffic")
                    .font(kit.ty.ui)
                    .color(kit.c.text_muted),
            );
        }
        for exit in &exits {
            body = body.child(
                row()
                    .key(format!("console-traffic-exit-{}", exit.row_id))
                    .w_full()
                    .h(20.0)
                    .gap(8.0)
                    .center_y()
                    .child(
                        text(tf!("console.exit", name = exit.name, bind = exit.bind))
                            .key("exit")
                            .grow(1.0)
                            .min_w(0.0)
                            .font(kit.ty.small)
                            .color(kit.c.text_base)
                            .truncate(),
                    )
                    .child(
                        text(bytes(exit.rx_bytes, exit.tx_bytes))
                            .key("console-traffic-exit-bytes")
                            .font(figures(kit))
                            .color(kit.c.text_base)
                            .shrink(),
                    ),
            );
        }
        body.child(self.console_runtime(kit))
    }

    /// The old `Runtime stats` dialog's lines, in the same order, under the
    /// exits: uptime, endpoints, the serving binds, connections, the session
    /// delta, subscriptions, database, the selected row and the processes.
    fn console_runtime(&self, kit: &'static Kit) -> El {
        let mut stats = col()
            .key("console-runtime-stats")
            .w_full()
            .gap(2.0)
            .role("list");
        for (index, line) in self.runtime_lines().into_iter().enumerate() {
            stats = stats.child(
                text(line.clone())
                    .key(format!("console-runtime-stat-{index}"))
                    .role("listitem")
                    .label(line)
                    .font(kit.ty.small)
                    .color(kit.c.text_muted),
            );
        }
        col()
            .key("console-runtime")
            .w_full()
            .gap(4.0)
            .mt(8.0)
            .pt(8.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], kit.c.border_muted)
            .child(
                text(t!("console.runtime.title"))
                    .key("console-runtime-title")
                    .font(kit.ty.small_medium)
                    .color(kit.c.text_base),
            )
            .child(stats)
            .child(
                text(t!("console.runtime.shards"))
                    .key("console-runtime-shards")
                    .font(kit.ty.small)
                    .color(kit.c.text_muted),
            )
    }

    /// The runtime lines, each `Label: value`, in the old dialog's order.
    pub fn runtime_lines(&self) -> Vec<String> {
        let binds: Vec<String> = self
            .sorted
            .iter()
            .filter(|id| self.running.contains(*id))
            .filter_map(|id| self.row(id))
            .map(|row| format!("{}:{}", row.bind_ip, row.port))
            .collect();
        let (delta_rx, delta_tx) =
            self.console_conn_rows()
                .iter()
                .fold((0u64, 0u64), |(rx, tx), conn| {
                    (
                        rx.saturating_add(conn.rx_bytes),
                        tx.saturating_add(conn.tx_bytes),
                    )
                });
        let subs_auto = self.subscriptions.iter().all(|sub| sub.auto_refresh);
        let subs_line = tpf!(
            "console.subs-line",
            self.subscriptions.len(),
            auto = crate::i18n::text(if subs_auto {
                tk!("console.on")
            } else {
                tk!("console.off")
            })
        );
        let selected_line = match self.single_selected() {
            Some(row) => {
                let health = self
                    .health
                    .get(&row.id)
                    .map(|health| health.summary())
                    .unwrap_or_default();
                if health.trim().is_empty() {
                    tf!("console.selected.no-probes", name = row.name)
                } else {
                    tf!("console.selected", name = row.name, health = health)
                }
            }
            None => t!("console.selected.none").to_owned(),
        };
        // The engine's one shard is named `mihomo`; one line a shard, its
        // CPU and memory once the worker's sample carries them.
        let shards: Vec<String> = self
            .engine_processes
            .iter()
            .map(|(shard, sample)| match sample {
                Some((cpu, ram)) => tf!(
                    "console.shard",
                    shard = shard,
                    cpu = format!("{cpu:.0}"),
                    ram = ram
                ),
                None => tf!("console.shard.none", shard = shard),
            })
            .collect();
        let mut lines = Vec::with_capacity(9);
        // Absent until a reply has carried the worker's clock: a view reads
        // no clock of its own, so there is no honest figure before one.
        if let Some(uptime) = self.uptime_secs() {
            lines.push(tf!("console.uptime", uptime = format_uptime(uptime)));
        }
        lines.extend([
            tf!(
                "console.endpoints",
                running = self.running.len(),
                stored = self.rows.len()
            ),
            format!(
                "{}: {}",
                t!("console.running.label"),
                if binds.is_empty() {
                    "\u{2014}".to_owned()
                } else {
                    binds.join(", ")
                }
            ),
            tf!("console.connections", live = self.console_conns.len()),
            // The live flows' bytes, not the stored totals the exits above
            // show: the old dialog's delta, and the only figure that is a
            // session's.
            tf!("console.live-flows", flows = bytes(delta_rx, delta_tx)),
            tf!("console.subscriptions", subs = subs_line),
            tf!("console.database", size = self.database_size()),
            tf!("console.selected-line", selected = selected_line),
            format!(
                "{}: {}",
                t!("console.processes.label"),
                if shards.is_empty() {
                    "\u{2014}".to_owned()
                } else {
                    shards.join(", ")
                }
            ),
        ]);
        lines
    }
}

/// The ring's line from an engine record: the level core read, the message
/// core redacted.
pub fn line_of(record: &LogRecord) -> Line {
    Line {
        at: record.at,
        config_id: record.config_id.clone(),
        level: record.level,
        message: redact_secrets(&strip_ansi_codes(&record.message)),
    }
}

/// One connection from the engine's snapshot, as the console keeps it.
pub fn conn_of(core: &str, entry: &ClashConn) -> Conn {
    Conn {
        core: core.to_owned(),
        id: entry.id.clone(),
        dest: entry.dest.clone(),
        row_id: entry.row_id.clone(),
        rx_bytes: entry.rx_bytes,
        tx_bytes: entry.tx_bytes,
    }
}

impl App {
    /// Whether the Logs tab is frozen.
    pub fn console_paused(&self) -> bool {
        self.console_frozen.is_some()
    }

    /// The lines the Logs tab shows: the frozen snapshot while paused, else
    /// the ring in the scope at the level, oldest first.
    pub fn console_log_lines(&self) -> Vec<Line> {
        match &self.console_frozen {
            Some(frozen) => frozen.clone(),
            None => self.ring_lines(),
        }
    }

    /// The ring's lines for the current scope and level, oldest first, capped
    /// at the newest [`RING`].
    pub fn ring_lines(&self) -> Vec<Line> {
        let selected = self.selected_ids();
        let scoped = self.console_scope == ConsoleScope::Selected;
        let mut lines: Vec<Line> = self
            .console_ring
            .iter()
            .filter(|line| match (scoped, line.config_id.as_deref()) {
                // Global engine lines belong to no config: `All`-only.
                (true, Some(id)) => selected.iter().any(|row| row == id),
                (true, None) => false,
                (false, _) => true,
            })
            .filter(|line| self.console_level.is_none_or(|want| line.level == want))
            .cloned()
            .collect();
        if lines.len() > RING {
            lines.drain(..lines.len() - RING);
        }
        lines
    }

    /// The Connections tab's rows: the scope's flows, heaviest first, ties
    /// broken by identity so a poll never swaps two rows of one size.
    pub fn console_conn_rows(&self) -> Vec<Conn> {
        let selected = self.selected_ids();
        let scoped = self.console_scope == ConsoleScope::Selected;
        let mut rows: Vec<Conn> = self
            .console_conns
            .iter()
            .filter(|conn| match (scoped, conn.row_id.as_deref()) {
                (true, Some(id)) => selected.iter().any(|row| row == id),
                (true, None) => false,
                (false, _) => true,
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            b.total()
                .cmp(&a.total())
                .then_with(|| a.core.cmp(&b.core))
                .then_with(|| a.id.cmp(&b.id))
        });
        rows
    }

    /// The Traffic tab's per-row totals in the scope, heaviest first. A row
    /// with no traffic yet is absent, not a zero: the stored totals are
    /// history, and a stopped row shows no dash for them.
    pub fn console_traffic_exits(&self) -> Vec<ExitTraffic> {
        let selected = self.selected_ids();
        let mut exits: Vec<ExitTraffic> = self
            .rows
            .iter()
            .filter(|row| self.console_scope == ConsoleScope::All || selected.contains(&row.id))
            .filter_map(|row| {
                let (rx_bytes, tx_bytes) = self.traffic.get(&row.id).copied()?;
                (rx_bytes > 0 || tx_bytes > 0).then(|| ExitTraffic {
                    row_id: row.id.clone(),
                    name: row.name.clone(),
                    bind: format!("{}:{}", row.bind_ip, row.port),
                    rx_bytes,
                    tx_bytes,
                })
            })
            .collect();
        exits.sort_by(manyproxy_core::exit_traffic_order);
        exits
    }

    /// `Ctrl+1..3`: the console's three views, by their place in the strip.
    pub fn select_console_tab(&mut self, index: usize) {
        if let Some((tab, ..)) = TABS.get(index) {
            self.console_tab = *tab;
        }
    }

    /// The scope changed: the copy marker and a frozen snapshot both belong
    /// to the rows the last scope named, so neither survives it.
    pub fn set_console_scope(&mut self, scope: ConsoleScope) {
        self.console_scope = scope;
        self.console_copied = None;
        self.console_frozen = None;
    }

    /// Pause freezes the lines the Logs tab shows; Resume drops the snapshot
    /// and reads the ring again. Connections and Traffic keep updating: only
    /// Logs is frozen.
    pub fn toggle_console_pause(&mut self) {
        self.console_frozen = if self.console_frozen.is_some() {
            None
        } else {
            Some(self.ring_lines())
        };
    }

    /// The console's Clear: empty the ring in place. Logs are session
    /// evidence, so no confirm guards it.
    pub fn clear_console_logs(&mut self) {
        self.console_ring.clear();
        self.console_frozen = None;
    }

    /// How long the app has run, for the runtime line, measured from the
    /// worker's clock as the last reply carried it. `None` until a reply
    /// lands: the view never reads a clock of its own, so before the first
    /// one there is no honest figure to show.
    pub fn uptime_secs(&self) -> Option<u64> {
        let (now, at) = (self.now?, self.launched_at?);
        Some(now.saturating_sub(at).max(0) as u64)
    }

    /// The library file's size, when the worker read it; `unknown` else.
    pub fn database_size(&self) -> String {
        self.database_bytes
            .map_or_else(|| "unknown".to_owned(), format_bytes)
    }
}
