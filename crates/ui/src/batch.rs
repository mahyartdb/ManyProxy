//! The batch bar, the row's menu and everything that acts on rows other than,
//! or besides, the one the keyboard is on.
//!
//! Belongs: the snapshot a batch acts on, the bar that replaces the status
//! line while two or more rows are selected, and the menu a row's More and a
//! right-click open. Not here: the selection itself ([`crate::selection`]),
//! the reserve's buttons ([`crate::columns`]) or the engine calls (the
//! worker, in `lib.rs`).

use std::collections::HashMap;

use crate::{row_key, App, Confirm, Notice};
use manyproxy_core::requires_lan_confirm;
use rune::{row, text, El, PointerPress};
use rune_kit::{Button, ButtonVariant, Kit, Menu, MenuItem};

/// What a batch does to the rows it snapshotted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchVerb {
    Start,
    Stop,
}

impl BatchVerb {
    fn word(self) -> &'static str {
        match self {
            BatchVerb::Start => "Start",
            BatchVerb::Stop => "Stop",
        }
    }

    /// The past tense the status line reports a finished batch in.
    fn reported(self) -> &'static str {
        match self {
            BatchVerb::Start => "Started",
            BatchVerb::Stop => "Stopped",
        }
    }
}

/// One batch: the ids it acts on, snapshotted at invocation, and its result.
/// Transient: it lives until the selection changes or the user clears it.
#[derive(Debug, Clone)]
pub struct BatchRun {
    pub verb: BatchVerb,
    /// The ids the batch acts on, snapshotted at invocation. A selection
    /// change mid-flight never changes this list.
    pub ids: Vec<String>,
    /// The rows the engine applied the verb to.
    pub applied: Vec<String>,
    /// The rows the engine refused, by name.
    pub failed: Vec<String>,
    /// Set once the worker's reply has landed.
    pub finished: bool,
}

impl BatchRun {
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// "Started 3", or "Started 2, 1 failed: Delta" naming every failed row.
    pub fn result(&self) -> String {
        let mut result = format!("{} {}", self.verb.reported(), self.applied.len());
        if !self.failed.is_empty() {
            result.push_str(&format!(
                ", {} failed: {}",
                self.failed.len(),
                self.failed.join(", ")
            ));
        }
        result
    }
}

impl App {
    /// Starts or stops the snapshot of the selection. A Start leaves a row
    /// that is already serving out of the snapshot: skipped, not restarted,
    /// and its fence generation untouched. A Stop acts on the serving rows; a
    /// selected row already stopped has nothing to stop. A non-loopback bind
    /// among the rows to start asks first, and nothing starts before the
    /// answer, loopback rows included.
    pub fn batch(&mut self, verb: BatchVerb) {
        let serving = |id: &String| self.running.contains(id);
        let ids: Vec<String> = match verb {
            BatchVerb::Start => self
                .selected_ids()
                .into_iter()
                .filter(|id| !serving(id))
                .collect(),
            BatchVerb::Stop => self.selected_ids().into_iter().filter(serving).collect(),
        };
        self.batch_over(verb, ids);
    }

    /// A batch over `ids`, already narrowed to the rows the verb can act on:
    /// a non-loopback bind among a Start's rows asks first, and nothing
    /// starts before the answer, loopback rows included.
    pub fn batch_over(&mut self, verb: BatchVerb, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        if verb == BatchVerb::Start {
            let lan: Vec<(String, String)> = ids
                .iter()
                .filter_map(|id| self.row(id))
                .filter(|row| requires_lan_confirm(&row.bind_ip))
                .map(|row| (row.name.clone(), row.bind_ip.clone()))
                .collect();
            if !lan.is_empty() {
                self.confirm = Some(Confirm::Batch { ids, lan });
                return;
            }
        }
        self.send_batch(verb, ids);
    }

    /// Snapshots `ids` and sends the one job that acts on all of them.
    pub fn send_batch(&mut self, verb: BatchVerb, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let generations: HashMap<String, u64> = ids
            .iter()
            .map(|id| (id.clone(), self.next_generation(id)))
            .collect();
        let job = crate::Job::Batch {
            verb,
            ids: ids.clone(),
            generations,
        };
        self.batch = Some(BatchRun {
            verb,
            ids,
            applied: Vec::new(),
            failed: Vec::new(),
            finished: false,
        });
        self.send(job);
    }

    /// The batch bar's text: the count, and the last batch's result once it
    /// has landed and the selection has not changed since.
    fn batch_status(&self) -> String {
        match &self.batch {
            Some(batch) if batch.is_finished() => {
                format!(
                    "{} selected · {}",
                    self.table.selected_len(),
                    batch.result()
                )
            }
            _ => format!("{} selected", self.table.selected_len()),
        }
    }
}

/// The bar that replaces the status line and the single Start while two or
/// more rows are selected: the count, then Start, Stop and More. Same row as
/// the single-row controls, so the table above it never moves. More holds the
/// row actions whose verb exists: Start and Stop. Items for verbs that do not
/// exist yet are left out, not shown disabled.
pub fn bar(app: &App, kit: &Kit, layer: &mut Vec<El>) -> El {
    let (status, color) = match &app.notice {
        Some(Notice::Info(text)) => (text.clone(), kit.c.text_muted),
        Some(Notice::Error(text)) => (text.clone(), kit.c.danger.fg),
        None => (app.batch_status(), kit.c.text_muted),
    };
    let more = Menu::new("batch-more")
        .trigger(
            Button::new("More")
                .variant(ButtonVariant::Ghost)
                .expanded(app.more)
                .on_press(|app: &mut App| app.more = !app.more)
                .build(kit),
        )
        .label("Batch actions")
        .item(
            MenuItem::new("Start")
                .key("batch-more-start")
                .on_select(|app: &mut App| {
                    app.more = false;
                    app.batch(BatchVerb::Start);
                }),
        )
        .item(
            MenuItem::new("Stop")
                .key("batch-more-stop")
                .on_select(|app: &mut App| {
                    app.more = false;
                    app.batch(BatchVerb::Stop);
                }),
        )
        .open(app.more)
        .on_close(|app: &mut App| app.more = false)
        .build(kit, layer);
    row()
        .key("batch-bar")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            text(status.clone())
                .key("status-line")
                .role("status")
                .label(status)
                .font(kit.ty.ui)
                .color(color)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(
            Button::new("Start")
                .on_press(|app: &mut App| app.batch(BatchVerb::Start))
                .build(kit)
                .key("batch-start"),
        )
        .child(
            Button::new("Stop")
                .on_press(|app: &mut App| app.batch(BatchVerb::Stop))
                .build(kit)
                .key("batch-stop"),
        )
        .child(more)
}

/// The row's More menu, open at the point it was asked for: its More button,
/// or the right-click on the row. Carries every row verb that exists, in the
/// contract's order, with the row's own Start or Stop first as the lever
/// itself. Items for verbs that do not exist yet are left out, not shown
/// disabled; Delete arrives last behind a rule when it lands. Built in the
/// view, where the overlay layer is in reach.
pub fn row_menu(app: &App, id: &str, point: PointerPress, kit: &Kit, layer: &mut Vec<El>) {
    let verb = if app.running.contains(id) {
        BatchVerb::Stop
    } else {
        BatchVerb::Start
    };
    let copy = |scheme: &'static str, which: usize| {
        let id = id.to_owned();
        MenuItem::new(format!("Copy {scheme} URL"))
            .key(format!("row-menu-{id}-copy-{which}"))
            .on_select_tx(move |app: &mut App, tx: &mut rune::Tx| {
                app.row_menu = None;
                app.copy_url(&id, tx, which);
            })
    };
    let both = {
        let id = id.to_owned();
        MenuItem::new("Copy both")
            .key(format!("row-menu-{id}-copy-both"))
            .on_select_tx(move |app: &mut App, tx: &mut rune::Tx| {
                app.row_menu = None;
                app.copy_url(&id, tx, 2);
            })
    };
    let item = |verb: BatchVerb| {
        let id = id.to_owned();
        MenuItem::new(verb.word())
            .key(format!("row-menu-{id}-{}", verb.word().to_lowercase()))
            .on_select(move |app: &mut App| {
                app.row_menu = None;
                app.row_action(id.clone(), verb);
            })
    };
    Menu::new(format!("row-menu-{id}"))
        .label("Row actions")
        .item(item(verb))
        .item(copy("SOCKS", 0))
        .item(copy("HTTP", 1))
        .item(both)
        .open(true)
        .at(point.x, point.y)
        .on_close(|app: &mut App| app.row_menu = None)
        .build(kit, layer);
}

impl App {
    /// Opens the row's menu at `point`. The row joins the set only if it is
    /// not already in it, so a right-click inside a multi-selection keeps the
    /// selection; a right-click on an unselected row makes it the set, as a
    /// click would.
    pub fn open_row_menu(&mut self, id: &str, point: PointerPress) {
        let key = row_key(id);
        if !self.table.is_selected(key.as_str()) {
            self.table.select(key);
            self.cursor_moved();
        }
        self.row_menu = Some((id.to_owned(), point));
    }

    /// Puts one of a row's URLs on the clipboard: `0` the SOCKS URL, `1` the
    /// HTTP URL, `2` both, one a line.
    fn copy_url(&mut self, id: &str, tx: &mut rune::Tx, which: usize) {
        let Some(row) = self.row(id) else {
            return;
        };
        let (socks, http) = manyproxy_core::proxy_urls(&row.bind_ip, row.port);
        let copied = match which {
            0 => socks,
            1 => http,
            _ => format!("{socks}\n{http}"),
        };
        tx.copy(copied);
    }

    /// One row's Start or Stop: the same path the single Start button takes,
    /// so a LAN bind still asks first and the fence still applies.
    pub fn row_action(&mut self, id: String, verb: BatchVerb) {
        let Some(config) = self.row(&id).cloned() else {
            return;
        };
        match verb {
            BatchVerb::Stop => self.stop(&id),
            BatchVerb::Start if requires_lan_confirm(&config.bind_ip) => {
                self.confirm = Some(Confirm::One { config });
            }
            BatchVerb::Start => self.start(config),
        }
    }
}
