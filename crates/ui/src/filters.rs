//! The filter row: search, the status and protocol facets, the long-tail
//! Filter menu, the conditional status line and Clear. It occupies the 36pt
//! slot under the band; the batch bar takes that slot back when two or more
//! rows are selected.
//!
//! Filtering is view state over the rows the view already holds. It never
//! reaches the worker and never touches the store: [`crate::App::sync`]
//! rebuilds the visible ids with core's query, and every repaint reads them.

use std::collections::BTreeSet;

use manyproxy_core::{LatencyBucket, LatencyFacet, PortPredicate, RowPhase, StatusFacet};
use rune::{col, el, row as row_el, text, El};
use rune_i18n::Key;
use rune_kit::{Button, ButtonVariant, Kit, Menu, MenuItem, TextInput};

use crate::{mark, t, tf, tk, App, Notice};

/// The status facets in the order the row shows them, with the mark's shape
/// and the word beside it. Core spells the failed phase `Dead`; the row and
/// the user say Failed. The id is the element key's segment: English and
/// stable, whatever locale is showing.
const STATUS: [(StatusFacet, Key, &str, RowPhase); 3] = [
    (
        StatusFacet::Running,
        tk!("filter.status.running"),
        "running",
        RowPhase::Running,
    ),
    (
        StatusFacet::Stopped,
        tk!("filter.status.stopped"),
        "stopped",
        RowPhase::Stopped,
    ),
    (
        StatusFacet::Dead,
        tk!("filter.status.failed"),
        "failed",
        RowPhase::Failed,
    ),
];

/// The filter row, in the slot under the band.
pub fn filter_row(app: &App, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    let status = status_label(app);
    let protocol = protocol_label(app);
    let filter = filter_label(app);
    let status_menu = Menu::new("filter-status")
        .trigger(
            Button::new(status)
                .variant(ButtonVariant::Ghost)
                .expanded(app.status_menu)
                .on_press(|app: &mut App| app.status_menu = !app.status_menu)
                .build(kit)
                .key("filter-status"),
        )
        .label(t!("filter.status.label"))
        .open(app.status_menu)
        .on_close(|app: &mut App| app.status_menu = false);
    let status_menu = STATUS
        .iter()
        .fold(status_menu, |menu, (facet, word, id, phase)| {
            let facet = *facet;
            menu.item(
                MenuItem::new(crate::i18n::text(*word))
                    .key(format!("status-{id}"))
                    .lead(mark::lamp(*phase, kit))
                    .checked(app.query.statuses.contains(&facet))
                    .on_select(move |app: &mut App| app.toggle_status(facet)),
            )
        })
        .build(kit, layer);
    let protocol_menu = Menu::new("filter-protocol")
        .trigger(
            Button::new(protocol)
                .variant(ButtonVariant::Ghost)
                .expanded(app.protocol_menu)
                .on_press(|app: &mut App| app.protocol_menu = !app.protocol_menu)
                .build(kit)
                .key("filter-protocol"),
        )
        .label(t!("filter.protocol.label"))
        .open(app.protocol_menu)
        .on_close(|app: &mut App| app.protocol_menu = false);
    // A closed menu builds no rows: its options are read only while it shows.
    let protocol_menu = if app.protocol_menu {
        app.protocol_options()
            .into_iter()
            .fold(protocol_menu, |menu, protocol| {
                let chosen = app.query.protocols.contains(&protocol);
                let choice = protocol.clone();
                menu.item(
                    MenuItem::new(protocol.clone())
                        .key(format!("protocol-{}", key_part(&protocol)))
                        .checked(chosen)
                        .on_select(move |app: &mut App| app.toggle_protocol(choice.clone())),
                )
            })
    } else {
        protocol_menu
    };
    let protocol_menu = protocol_menu.build(kit, layer);
    let filter_menu = Menu::new("filter-menu")
        .trigger(
            Button::new(filter)
                .variant(ButtonVariant::Ghost)
                .expanded(app.filter_menu)
                .on_press(|app: &mut App| app.filter_menu = !app.filter_menu)
                .build(kit)
                .key("filter-menu"),
        )
        .label(t!("filter.label"))
        .open(app.filter_menu)
        .on_close(|app: &mut App| app.filter_menu = false)
        .group_label(t!("filter.group.bind"));
    let filter_menu = if app.filter_menu {
        app.binds().into_iter().fold(filter_menu, |menu, bind| {
            let chosen = app.query.binds.contains(&bind);
            let choice = bind.clone();
            menu.item(
                MenuItem::new(bind.clone())
                    .key(format!("bind-{}", key_part(&bind)))
                    .checked(chosen)
                    .on_select(move |app: &mut App| app.toggle_bind(choice.clone())),
            )
        })
    } else {
        filter_menu
    };
    let filter_menu = if app.filter_menu {
        let filter_menu = filter_menu.group_label(t!("filter.group.group"));
        let filter_menu = app
            .groups_in_scope()
            .into_iter()
            .fold(filter_menu, |menu, group| {
                let chosen = app.group_filter.contains(&group);
                let choice = group.clone();
                menu.item(
                    MenuItem::new(group.clone())
                        .key(format!("group-filter-{}", key_part(&group)))
                        .checked(chosen)
                        .on_select(move |app: &mut App| app.toggle_group_filter(choice.clone())),
                )
            });
        let filter_menu = filter_menu.group_label(t!("filter.group.latency"));
        let filter_menu = LatencyBucket::ALL.iter().fold(filter_menu, |menu, bucket| {
            let bucket = *bucket;
            menu.item(
                MenuItem::new(crate::i18n::text(latency_key(bucket)))
                    .key(format!("latency-{}", bucket.token()))
                    .checked(app.query.latency.bucket == bucket)
                    .on_select(move |app: &mut App| app.set_latency(bucket)),
            )
        });
        let filter_menu = filter_menu.group_label(t!("filter.group.port"));
        let filter_menu = app.ports().into_iter().fold(filter_menu, |menu, port| {
            let chosen = app.query.port == Some(PortPredicate { lo: port, hi: port });
            menu.item(
                MenuItem::new(port.to_string())
                    .key(format!("port-{port}"))
                    .checked(chosen)
                    .on_select(move |app: &mut App| app.set_port(port)),
            )
        });
        filter_menu.item(
            MenuItem::new(t!("filter.port.any"))
                .key("port-any")
                .checked(app.query.port.is_none())
                .on_select(|app: &mut App| app.set_port(0)),
        )
    } else {
        filter_menu
    };
    let filter_menu = filter_menu.build(kit, layer);

    let status = status_text(app, kit);
    let has_filter = has_active_filters(app);
    // The kit draws its clear button unconditionally; a dead × on an empty
    // field reads as a control that does nothing. The app adds it only when
    // there is text to clear. Missing kit feature: `clear_button()` gated on
    // the field's text.
    let mut search_field = TextInput::new(&app.search_edit)
        .placeholder(t!("filter.search.placeholder"))
        .label(t!("filter.search.label"))
        .leading_icon(kit.glyph.search)
        // 200pt at rest, shrinking to 140pt inside the narrowest legal table (360pt, the inspector at 420).
        .width(Some(200.0))
        .height(28.0)
        .on_edit(|app: &mut App| &mut app.search_edit)
        .on_change(|app: &mut App, _| app.search_changed())
        .on_submit(|app: &mut App, _| app.search_changed())
        // The kit's clear button only raises `on_action` and never
        // touches the field's text, so the field's owner empties it.
        .on_action(|app: &mut App, _| {
            app.search_edit = rune::TextEdit::default();
            app.search_changed();
        });
    if !app.search_edit.text.is_empty() {
        search_field = search_field.clear_button();
    }
    let search_field = search_field
        .build(kit)
        .min_w(140.0)
        .shrink()
        .key("filter-search");
    let mut bar = row_el()
        .key("controls")
        .w_full()
        .h(crate::shell::SLOT)
        .px(20.0)
        .gap(8.0)
        .center_y()
        .child(search_field)
        .child(status_menu)
        .child(protocol_menu)
        .child(filter_menu)
        .child(el().key("filter-spacer").grow(1.0).a11y_hidden());
    // The filtered count appears only while a filter or a search narrows the
    // view (an unfiltered `N of N` says nothing), and only while the tab
    // shows a scope rather than a page.
    if has_filter
        && matches!(&app.nav, crate::nav::NavSelection::Scope(scope) if scope == &app.scope)
    {
        bar = bar.child(
            text(tf!(
                "filter.count",
                shown = app.visible.len(),
                total = app.scope_total()
            ))
            .key("filter-count")
            .role("status")
            .font(kit.ty.mono.features("'tnum' 1"))
            .color(kit.c.text_muted)
            .truncate(),
        );
    }
    if let Some((words, color)) = status {
        bar = bar.child(
            text(words.clone())
                .key("status-line")
                .role("status")
                .label(words.clone())
                .font(kit.ty.ui)
                .color(color)
                .truncate()
                .shrink()
                .help(words)
                .min_w(0.0)
                .max_w(240.0),
        );
    }
    if has_filter {
        bar = bar.child(
            Button::new(t!("filter.clear"))
                .variant(ButtonVariant::Ghost)
                .on_press(|app: &mut App| app.clear_filters())
                .build(kit)
                .key("filter-clear"),
        );
    }
    bar
}

/// The shell's single primary action (`Start` or `Stop`): acts on the one
/// selected row when one is selected, and wears the accent whenever no modal
/// owns it. Its width is the wider label's, so the band's other controls
/// do not shift when a config starts or stops.
pub fn primary_button(app: &App, kit: &'static Kit) -> El {
    let selected = app.single_selected();
    let action = if selected.is_some_and(|row| app.running.contains(&row.id)) {
        t!("batch.verb.stop")
    } else {
        t!("batch.verb.start")
    };
    let wider = [t!("batch.verb.stop"), t!("batch.verb.start")]
        .into_iter()
        .map(|label| rune::text::advance(label, kit.ty.ui_medium))
        .fold(0.0, f32::max);
    Button::new(action)
        // Behind a modal the shell is inert, and its Start is no
        // longer the primary on screen: the modal's commit is, and
        // only one element wears the accent.
        .variant(if app.modal_open() {
            ButtonVariant::Neutral
        } else {
            ButtonVariant::Submit
        })
        .on_press(|app: &mut App| app.primary())
        .build(kit)
        .min_w(wider + 2.0 * rune_kit::ButtonMetrics::kit(kit).regular.padding_x)
        .key("start-stop")
}

pub(crate) fn has_active_filters(app: &App) -> bool {
    app.query.is_active() || !app.group_filter.is_empty() || !app.search_edit.text.is_empty()
}

fn status_text(app: &App, kit: &Kit) -> Option<(String, rune::Color)> {
    match &app.notice {
        Some(Notice::Info(words)) => Some((words.clone(), kit.c.text_muted)),
        Some(Notice::Error(words)) => Some((words.clone(), kit.c.danger.fg)),
        None => crate::selection_text(app).map(|words| (words, kit.c.text_muted)),
    }
}

/// The no-match surface: the library has rows, the query keeps none. It is not
/// the empty library, whose fix is to add a config.
pub fn no_match(kit: &'static Kit) -> El {
    col()
        .key("no-match")
        .w_full()
        .h_full()
        .center()
        .gap(8.0)
        .child(
            text(t!("filter.no-match.title"))
                .key("no-match-title")
                .font(kit.ty.ui_medium)
                .color(kit.c.text_base),
        )
        .child(
            text(t!("filter.no-match.detail"))
                .key("no-match-detail")
                .font(kit.ty.ui)
                .color(kit.c.text_muted),
        )
        .child(
            Button::new(t!("filter.no-match.clear"))
                .variant(ButtonVariant::Contrast)
                .on_press(|app: &mut App| app.clear_filters())
                .build(kit)
                .key("no-match-clear"),
        )
}

fn status_label(app: &App) -> String {
    match app.query.statuses.len() {
        0 => t!("filter.status.label").to_owned(),
        1 => STATUS
            .iter()
            .find(|(facet, ..)| app.query.statuses.contains(facet))
            .map(|(_, word, ..)| crate::i18n::text(*word).to_owned())
            .unwrap_or_else(|| t!("filter.status.label").to_owned()),
        count => tf!("filter.status.count", count = count),
    }
}

fn protocol_label(app: &App) -> String {
    match app.query.protocols.len() {
        0 => t!("filter.protocol.label").to_owned(),
        1 => tf!(
            "filter.protocol.chosen",
            protocol = app
                .query
                .protocols
                .iter()
                .next()
                .cloned()
                .unwrap_or_default()
        ),
        count => tf!("filter.protocol.count", count = count),
    }
}

fn filter_label(app: &App) -> String {
    let count = app.query.long_tail_count() + usize::from(!app.group_filter.is_empty());
    if count == 0 {
        t!("filter.label").to_owned()
    } else {
        tf!("filter.count.active", count = count)
    }
}

/// A latency bucket's catalogue key.
fn latency_key(bucket: LatencyBucket) -> Key {
    match bucket {
        LatencyBucket::Any => tk!("filter.latency.any"),
        LatencyBucket::Ms100 => tk!("filter.latency.100"),
        LatencyBucket::Ms300 => tk!("filter.latency.300"),
        LatencyBucket::Ms1000 => tk!("filter.latency.1000"),
    }
}

/// A facet value as an element-key segment: lowercase, and anything that is
/// not a letter or digit becomes `-`.
fn key_part(raw: &str) -> String {
    let mut key = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            key.push(ch.to_ascii_lowercase());
        } else if !key.ends_with('-') {
            key.push('-');
        }
    }
    key.trim_matches('-').to_owned()
}

impl App {
    /// Whether the query keeps no row while the library has some: the
    /// no-match surface, distinct from an empty library.
    pub fn no_match(&self) -> bool {
        !self.rows.is_empty()
            && self.visible.is_empty()
            && (self.query.is_active() || !self.group_filter.is_empty())
    }

    /// The search field changed: adopt its text, apply it, repaint.
    pub fn search_changed(&mut self) {
        let text = self.search_edit.text.clone();
        self.query.set_search(text);
        self.sync();
    }

    /// Empties every facet and the search. The scope is the nav's and stays.
    pub fn clear_filters(&mut self) {
        self.query = manyproxy_core::FilterQuery::default();
        self.group_filter.clear();
        self.search_edit = rune::TextEdit::default();
        self.status_menu = false;
        self.protocol_menu = false;
        self.filter_menu = false;
        self.sync();
    }

    pub fn toggle_status(&mut self, status: StatusFacet) {
        if !self.query.statuses.remove(&status) {
            self.query.statuses.insert(status);
        }
        self.sync();
    }

    pub fn toggle_protocol(&mut self, protocol: String) {
        if !self.query.protocols.remove(&protocol) {
            self.query.protocols.insert(protocol);
        }
        self.sync();
    }

    pub fn toggle_bind(&mut self, bind: String) {
        if !self.query.binds.remove(&bind) {
            self.query.binds.insert(bind);
        }
        self.sync();
    }

    pub fn toggle_group_filter(&mut self, group: String) {
        if !self.group_filter.remove(&group) {
            self.group_filter.insert(group);
        }
        self.sync();
    }

    pub fn set_latency(&mut self, bucket: LatencyBucket) {
        self.query.latency = LatencyFacet {
            bucket,
            include_unprobed: true,
        };
        self.sync();
    }

    /// `0` clears the port facet; any other value is that exact port.
    pub fn set_port(&mut self, port: u16) {
        self.query.port = (port != 0).then_some(PortPredicate { lo: port, hi: port });
        self.sync();
    }

    /// The protocols present in the current scope, alphabetical.
    pub fn protocol_options(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|row| self.scope.contains(row))
            .map(|row| row.protocol.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// The binds present in the current scope, alphabetical.
    pub fn binds(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|row| self.scope.contains(row))
            .map(|row| row.bind_ip.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// The groups present in the current scope, alphabetical.
    pub fn groups_in_scope(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|row| self.scope.contains(row))
            .map(|row| row.group.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// The ports present in the current scope, ascending.
    pub fn ports(&self) -> Vec<u16> {
        self.rows
            .iter()
            .filter(|row| self.scope.contains(row))
            .map(|row| row.port)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// The nav's scope changed: the selection clears whole; search, status
    /// and protocol stay.
    pub fn set_scope(&mut self, scope: manyproxy_core::LibraryScope) {
        if self.scope == scope {
            // The scope is already this one, so the selection and the rows
            // stay; but the nav follows the press. From a footer destination
            // (Settings, Routing presets) `All configs` is the way back to
            // the library, and a row that does nothing there strands the page.
            self.nav = crate::nav::NavSelection::Scope(scope);
            return;
        }
        self.scope = scope.clone();
        self.nav = crate::nav::NavSelection::Scope(scope);
        self.reset_table_selection();
    }
}
