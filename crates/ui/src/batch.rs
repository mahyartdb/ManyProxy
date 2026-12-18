//! The batch bar, the row's menu and everything that acts on rows other than,
//! or besides, the one the keyboard is on.
//!
//! Belongs: the snapshot a batch acts on, the bar that replaces the status
//! line while two or more rows are selected, and the menu a row's More and a
//! right-click open. Not here: the selection itself ([`crate::selection`]),
//! the reserve's buttons ([`crate::columns`]) or the engine calls (the
//! worker, in `lib.rs`).

use std::collections::HashMap;

use crate::{row_key, t, tf, App, Confirm, Notice};
use manyproxy_core::{requires_lan_confirm, ProxyConfig};
use rune::{row, text, El, PointerPress, Tx};
use rune_kit::{Button, ButtonVariant, Kit, Menu, MenuItem};

/// What a batch does to the rows it snapshotted. `Delete` never joins a
/// batch: it exists for the row menu, whose single delete is immediate with
/// Undo, and `batch`/`batch_over` refuse it rather than inventing a bulk
/// destructive path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchVerb {
    Start,
    Stop,
    Test,
    Delete,
}

impl BatchVerb {
    /// The verb's word on a button or a menu row.
    pub(crate) fn word(self) -> &'static str {
        match self {
            BatchVerb::Start => t!("batch.verb.start"),
            BatchVerb::Stop => t!("batch.verb.stop"),
            BatchVerb::Test => t!("batch.verb.test"),
            BatchVerb::Delete => t!("verb.delete.name"),
        }
    }

    /// The verb's id in element keys: English and stable, whatever locale
    /// is showing, so a locale change never re-keys an element.
    pub(crate) fn id(self) -> &'static str {
        match self {
            BatchVerb::Start => "start",
            BatchVerb::Stop => "stop",
            BatchVerb::Test => "test",
            BatchVerb::Delete => "delete",
        }
    }

    /// The past tense the status line reports a finished batch in.
    fn reported(self) -> &'static str {
        match self {
            BatchVerb::Start => t!("batch.reported.start"),
            BatchVerb::Stop => t!("batch.reported.stop"),
            BatchVerb::Test => t!("batch.reported.test"),
            BatchVerb::Delete => t!("verb.delete.name"),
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

    /// "Started 3", or "Started 2 of 3. 1 failed: Delta" naming every failed
    /// row. The plain success form is the old status line's exact words.
    pub fn result(&self) -> String {
        if self.failed.is_empty() {
            return tf!(
                "batch.result",
                verb = self.verb.reported(),
                count = self.applied.len()
            );
        }
        tf!(
            "batch.result.failed",
            verb = self.verb.reported(),
            applied = self.applied.len(),
            total = self.ids.len(),
            failed = self.failed.len(),
            names = self.failed.join(", ")
        )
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
            BatchVerb::Test => self.selected_ids(),
            // Delete never joins a batch: the enum carries it for the row
            // menu alone, whose delete is a single immediate `Job::Delete`.
            BatchVerb::Delete => Vec::new(),
        };
        self.batch_over(verb, ids);
    }

    /// Opens the destructive confirm for the selected set. The dialog names
    /// every row and the count; Cancel removes none.
    /// The batch bar's Delete. Two or more rows confirm, naming every one;
    /// one row is immediate, with Undo on the toast the reply shows.
    pub fn confirm_delete(&mut self) {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        if ids.len() == 1 {
            self.delete_rows(ids);
            return;
        }
        let names: Vec<String> = ids
            .iter()
            .filter_map(|id| self.row(id))
            .map(|row| row.name.clone())
            .collect();
        self.confirm = Some(Confirm::Delete { ids, names });
    }

    /// Sends the confirmed delete. The worker stops a running row first, then
    /// removes it.
    pub fn delete_rows(&mut self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        self.send(crate::Job::Delete { ids });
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
        if verb == BatchVerb::Test {
            self.testing = true;
        }
        self.send(job);
    }

    /// The batch bar's text: the count, and the last batch's result once it
    /// has landed and the selection has not changed since.
    fn batch_status(&self) -> String {
        let selected = self.table.selected_len();
        match &self.batch {
            Some(batch) if batch.is_finished() => tf!(
                "batch.status.with-result",
                selected = selected,
                result = batch.result()
            ),
            _ => {
                let serving = self
                    .selected_ids()
                    .iter()
                    .filter(|id| self.running.contains(*id))
                    .count();
                if serving == 0 {
                    tf!("batch.status", selected = selected)
                } else {
                    tf!(
                        "batch.status.serving",
                        selected = selected,
                        serving = serving
                    )
                }
            }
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
            Button::new(t!("batch.more"))
                .variant(ButtonVariant::Ghost)
                .expanded(app.more)
                .on_press(|app: &mut App| app.more = !app.more)
                .build(kit),
        )
        .label(t!("batch.more.label"))
        .item(
            MenuItem::new(t!("batch.verb.start"))
                .key("batch-more-start")
                .on_select(|app: &mut App| {
                    app.more = false;
                    app.batch(BatchVerb::Start);
                }),
        )
        .item(
            MenuItem::new(t!("batch.verb.stop"))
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
            Button::new(t!("batch.verb.start"))
                .on_press(|app: &mut App| app.batch(BatchVerb::Start))
                .build(kit)
                .key("batch-start"),
        )
        .child(
            Button::new(t!("batch.verb.stop"))
                .on_press(|app: &mut App| app.batch(BatchVerb::Stop))
                .build(kit)
                .key("batch-stop"),
        )
        .child(
            Button::new(t!("batch.verb.test"))
                .variant(ButtonVariant::Ghost)
                .on_press(|app: &mut App| app.batch(BatchVerb::Test))
                .build(kit)
                .key("batch-test"),
        )
        .child(
            Button::new(t!("batch.delete"))
                .variant(ButtonVariant::Danger)
                .on_press(|app: &mut App| app.confirm_delete())
                .build(kit)
                .key("batch-delete"),
        )
        .child(more)
}

/// The row's More menu, open at the point it was asked for: its More button,
/// or the right-click on the row. Carries every row verb that exists, in the
/// contract's order, with the row's own Start or Stop first as the lever
/// itself. Items for verbs that do not exist yet are left out, not shown
/// disabled; Delete arrives last behind a rule when it lands. Built in the
/// view, where the overlay layer is in reach.
///
/// The verbs act on the acting set: the whole selection when the clicked row
/// is in it, the row alone otherwise (`open_row_menu` keeps a right-click
/// inside a multi-selection intact). The labels stay singular either way.
pub fn row_menu(app: &App, id: &str, point: PointerPress, kit: &Kit, layer: &mut Vec<El>) {
    let acting = app.acting_set(id);
    let set = acting.len() > 1;
    let verb = if app.running.contains(id) {
        BatchVerb::Stop
    } else {
        BatchVerb::Start
    };
    let copy = |scheme: &'static str, which: usize| {
        let ids = acting.clone();
        MenuItem::new(tf!("batch.row.copy-url", scheme = scheme))
            .key(format!("row-menu-{id}-copy-{which}"))
            .on_select_tx(move |app: &mut App, tx: &mut rune::Tx| {
                app.row_menu = None;
                app.copy_set_urls(&ids, tx, which);
            })
    };
    let both = {
        let ids = acting.clone();
        MenuItem::new(t!("batch.row.copy-both"))
            .key(format!("row-menu-{id}-copy-both"))
            .on_select_tx(move |app: &mut App, tx: &mut rune::Tx| {
                app.row_menu = None;
                app.copy_set_urls(&ids, tx, 2);
            })
    };
    let preset = {
        let id = id.to_owned();
        MenuItem::new(t!("batch.row.routing-preset"))
            .key(format!("row-menu-{id}-preset"))
            .on_select(move |app: &mut App| {
                app.row_menu = None;
                app.open_attach(&id);
            })
    };
    let move_to_group = {
        let id = id.to_owned();
        MenuItem::new(t!("batch.row.move-to-group"))
            .key(format!("row-menu-{id}-move"))
            .on_select(move |app: &mut App| {
                app.row_menu = None;
                app.open_move(&id);
            })
    };
    let item = |verb: BatchVerb| {
        let ids = acting.clone();
        MenuItem::new(verb.word())
            .key(format!("row-menu-{id}-{}", verb.id()))
            .on_select(move |app: &mut App| {
                app.row_menu = None;
                app.set_action(ids.clone(), verb);
            })
    };
    // The menu's shortcut is the verb table's chord, read from it like every
    // drawn chord. A verb with no chord binds none.
    let with_shortcut = |item: MenuItem, verb_id: &str| match crate::verbs::VERBS
        .iter()
        .find(|verb| verb.id == verb_id)
        .and_then(|verb| verb.parsed())
    {
        Some(chord) => item.shortcut(chord.label()),
        None => item,
    };
    let delete = {
        let ids = acting.clone();
        MenuItem::new(t!("verb.delete.name"))
            .key(format!("row-menu-{id}-delete"))
            .on_select(move |app: &mut App| {
                app.row_menu = None;
                app.set_action(ids.clone(), BatchVerb::Delete);
            })
    };
    let edit = {
        let id = id.to_owned();
        MenuItem::new(t!("verb.edit-endpoint.name"))
            .key(format!("row-menu-{id}-edit"))
            .on_select_tx(move |app: &mut App, tx: &mut rune::Tx| {
                app.row_menu = None;
                app.open_editor_for(&id, crate::EditorKind::Endpoint, tx);
            })
    };
    let test = {
        let ids = acting.clone();
        MenuItem::new(BatchVerb::Test.word())
            .key(format!("row-menu-{id}-test"))
            .on_select(move |app: &mut App| {
                app.row_menu = None;
                app.set_action(ids.clone(), BatchVerb::Test);
            })
    };
    // The kit glyphs what it has: the lever's play triangle and the copy
    // mark. Missing kit feature: a stop square, a pencil and a trash in
    // `Glyphs`; those items keep their labels alone rather than invent art.
    let lever = if app.running.contains(id) {
        item(verb)
    } else {
        item(verb).icon(kit.glyph.triangle_right)
    };
    Menu::new(format!("row-menu-{id}"))
        .label(if set {
            tf!("batch.row.actions.with-count", count = acting.len())
        } else {
            t!("batch.row.actions").to_string()
        })
        .item(lever)
        .item(test)
        .separator_keyed("sep-serve")
        .item(with_shortcut(edit, "edit-endpoint"))
        .item(preset)
        .item(move_to_group)
        .separator_keyed("sep-edit")
        .item(with_shortcut(
            copy("SOCKS", 0).icon(kit.glyph.copy),
            "copy-socks",
        ))
        .item(copy("HTTP", 1))
        .item(both)
        .separator_keyed("sep-copy")
        .item(with_shortcut(delete.danger(true), "delete"))
        .open(true)
        .at(point.x, point.y)
        .on_close(|app: &mut App| app.row_menu = None)
        .build(kit, layer);
}

impl App {
    /// The set the row menu's verbs act on: the whole selection when the
    /// clicked row is in it, the row alone when it is not, in the order the
    /// table shows.
    fn acting_set(&self, id: &str) -> Vec<String> {
        let selected = self.selected_ids();
        if selected.iter().any(|selected| selected == id) {
            selected
        } else {
            vec![id.to_owned()]
        }
    }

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

    /// The row menu's verbs over the acting set: Start and Stop and Test
    /// through the batch path, Delete through the batch bar's confirm, so a
    /// set confirms before it deletes and a lone row keeps its immediate
    /// delete with Undo. The clicked row drives the lever's Start or Stop;
    /// the set only widens what the verb lands on.
    pub fn set_action(&mut self, ids: Vec<String>, verb: BatchVerb) {
        if let [id] = ids.as_slice() {
            self.row_action(id.clone(), verb);
            return;
        }
        if ids.is_empty() {
            return;
        }
        match verb {
            // The batch bar's path: the confirm names every row, Cancel
            // removes none.
            BatchVerb::Delete => self.confirm_delete(),
            verb => self.batch_over(verb, ids),
        }
    }

    /// Puts one of row `id`'s URLs on the clipboard: `0` the SOCKS URL, `1`
    /// the HTTP URL, `2` both, one a line. The row's menu and the copy verbs
    /// share it, so the two never copy different things.
    pub fn copy_row_url(&mut self, id: &str, tx: &mut Tx, which: usize) {
        let Some(row) = self.row(id).cloned() else {
            return;
        };
        self.copy_urls_of(&row, tx, which);
    }

    /// [`App::copy_row_url`] over a set: every row's URLs, one row after the
    /// other in the order given. A single row is today's format exactly.
    pub fn copy_set_urls(&mut self, ids: &[String], tx: &mut Tx, which: usize) {
        let rows: Vec<ProxyConfig> = ids.iter().filter_map(|id| self.row(id)).cloned().collect();
        if rows.len() == 1 {
            let row = &rows[0];
            self.copy_urls_of(row, tx, which);
            return;
        }
        let text = rows
            .iter()
            .map(|row| match which {
                0 => {
                    let (socks, _) = manyproxy_core::proxy_urls(&row.bind_ip, row.port);
                    socks
                }
                1 => {
                    let (_, http) = manyproxy_core::proxy_urls(&row.bind_ip, row.port);
                    http
                }
                _ => {
                    let (socks, http) = manyproxy_core::proxy_urls(&row.bind_ip, row.port);
                    format!("{socks}\n{http}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        tx.copy(text);
    }

    /// [`App::copy_row_url`] for a row in hand.
    pub(crate) fn copy_urls_of(&mut self, row: &ProxyConfig, tx: &mut Tx, which: usize) {
        let (socks, http) = manyproxy_core::proxy_urls(&row.bind_ip, row.port);
        tx.copy(match which {
            0 => socks,
            1 => http,
            _ => format!("{socks}\n{http}"),
        });
    }

    /// One row's verb from its menu or its reserve: the same path the
    /// matching single-row surface takes, so a LAN bind still asks first and
    /// the fence still applies.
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
            BatchVerb::Test => self.test_row(id),
            BatchVerb::Delete => self.delete_rows(vec![id]),
        }
    }
}
