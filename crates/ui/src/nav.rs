//! The nav: the kit's `Sidebar` in `SplitView`'s leading pane. A scope list
//! that must be summoned is a list nobody switches, so it is a dock, never
//! an overlay, and it collapses only when the user says so.
//!
//! The counts are scope totals measured before search and facets, so a filter
//! never moves the nav. A source scope adds the source strip under its row:
//! freshness, the count, quota and traffic, Refresh, and Manage (which waits
//! for the subscription manager in the import task).

use manyproxy_core::{
    format_bytes, format_expire, format_last_refresh, LibraryScope, Subscription, DEFAULT_GROUP,
};
use rune::{col, el, row, text, El, Tx};
use rune_kit::shell::{RowStatus, Sidebar, SidebarRow, SidebarSection};
use rune_kit::{Button, ButtonVariant, Kit};

use crate::{t, tf, tk, tpf, App, Job, Notice};

/// The footer's destinations. `Routing presets` opens the presets manager;
/// `Settings` opens nothing yet. Each is keyed and selectable, so the row
/// exists before the surface it will open does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Presets,
    Settings,
}

impl Destination {
    fn name(self) -> rune_i18n::Key {
        match self {
            Destination::Presets => tk!("nav.presets"),
            Destination::Settings => tk!("nav.settings"),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Destination::Presets => "nav-presets",
            Destination::Settings => "nav-settings",
        }
    }
}

/// What the nav has selected: a scope, or a footer destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavSelection {
    Scope(LibraryScope),
    Destination(Destination),
}

/// The nav's content: `All configs` carrying the library total, every group
/// with its count, every source with a freshness dot, and the footer's two
/// destinations. The list's accessible name is "Scopes".
pub fn sidebar(app: &App, kit: &'static Kit) -> El {
    let all = SidebarRow::new(t!("nav.all"))
        .detail(app.rows.len().to_string())
        .selected(app.scope == LibraryScope::All)
        .on_select(|app: &mut App, _| app.set_scope(LibraryScope::All))
        .build(kit)
        .key("nav-all");

    let mut groups = SidebarSection::new(t!("nav.groups")).count(app.groups.len());
    let mut named: Vec<&(String, usize)> = app
        .groups
        .iter()
        .filter(|(name, _)| name != DEFAULT_GROUP)
        .collect();
    named.sort_by(|a, b| a.0.cmp(&b.0));
    for (group_index, (name, count)) in named.into_iter().enumerate() {
        let scope = LibraryScope::Group(name.clone());
        groups = groups.row(
            SidebarRow::new(name.clone())
                .detail(count.to_string())
                .selected(app.scope == scope)
                .on_select(move |app: &mut App, _| app.set_scope(scope.clone()))
                .build(kit)
                .key(format!("nav-group-{group_index}")),
        );
    }
    if let Some((_, count)) = app.groups.iter().find(|(name, _)| name == DEFAULT_GROUP) {
        groups = groups.row(
            SidebarRow::new(t!("nav.ungrouped"))
                .detail(count.to_string())
                .selected(app.scope == LibraryScope::Ungrouped)
                .on_select(|app: &mut App, _| app.set_scope(LibraryScope::Ungrouped))
                .build(kit)
                .key("nav-ungrouped"),
        );
    }

    let mut sidebar = Sidebar::new()
        .label(t!("nav.scopes"))
        .section(SidebarSection::new(t!("nav.library")).row(all));
    if !app.groups.is_empty() {
        sidebar = sidebar.section(groups);
    }
    if !app.subscriptions.is_empty() {
        let mut sources = SidebarSection::new(t!("nav.sources")).count(app.subscriptions.len());
        for (index, sub) in app.subscriptions.iter().enumerate() {
            let scope = LibraryScope::Source(sub.id.clone());
            let count = app
                .rows
                .iter()
                .filter(|row| row.subscription_id.as_deref() == Some(sub.id.as_str()))
                .count();
            sources = sources.row(
                SidebarRow::new(sub.label.clone())
                    .detail(count.to_string())
                    .status(RowStatus::Other(source_freshness(sub, kit)))
                    .selected(app.scope == scope)
                    .on_select(move |app: &mut App, _| app.set_scope(scope.clone()))
                    .build(kit)
                    .key(format!("nav-source-{index}")),
            );
        }
        sidebar = sidebar.section(sources);
    }
    if let Some(strip) = source_strip(app, kit) {
        sidebar = sidebar.child(strip);
    }
    sidebar
        .footer(destination(Destination::Presets, app, kit))
        .footer(destination(Destination::Settings, app, kit))
        .build(kit)
}

fn destination(destination: Destination, app: &App, kit: &'static Kit) -> El {
    let row = SidebarRow::new(crate::i18n::text(destination.name()))
        .selected(app.nav == NavSelection::Destination(destination));
    let row = match destination {
        Destination::Presets => row.on_select(|app: &mut App, tx: &mut Tx| {
            app.nav = NavSelection::Destination(Destination::Presets);
            app.open_presets(tx);
        }),
        Destination::Settings => row.on_select(|app: &mut App, tx: &mut Tx| {
            app.open_settings(crate::settings::Section::Appearance, "appearance", tx);
        }),
    };
    row.build(kit).key(destination.key())
}

/// A source's freshness as a dot: red after a failed refresh, amber when it
/// has never refreshed, green otherwise. The nav and the subscription
/// manager read the same dot, so a source is never fresh in one and failed
/// in the other.
pub(crate) fn freshness_dot(failed: bool, refreshed: bool, kit: &'static Kit) -> El {
    let tone = if failed {
        kit.c.danger.icon
    } else if !refreshed {
        kit.c.warning.icon
    } else {
        kit.c.success.icon
    };
    el().key("freshness-dot")
        .size(6.0, 6.0)
        .radius(3.0)
        .fill(tone)
        .a11y_hidden()
}

/// A source's freshness as the nav reads it, from the store's two facts.
pub(crate) fn source_freshness(sub: &Subscription, kit: &'static Kit) -> El {
    freshness_dot(sub.last_error.is_some(), sub.last_refresh_at.is_some(), kit)
}

/// The strip under a source scope: its label and freshness, the rows it holds,
/// quota and traffic, Refresh, and Manage.
fn source_strip(app: &App, kit: &'static Kit) -> Option<El> {
    let LibraryScope::Source(id) = &app.scope else {
        return None;
    };
    let sub = app.subscriptions.iter().find(|sub| &sub.id == id)?;
    let rows: Vec<_> = app
        .rows
        .iter()
        .filter(|row| row.subscription_id.as_deref() == Some(id.as_str()))
        .collect();
    let (mut rx, mut tx) = (0u64, 0u64);
    for row in &rows {
        if let Some((row_rx, row_tx)) = app.traffic.get(&row.id) {
            rx = rx.saturating_add(*row_rx);
            tx = tx.saturating_add(*row_tx);
        }
    }
    // Freshness and expiry are relative to the worker's clock as the last
    // reply carried it: a view reads no clock of its own.
    let (freshness, expire) = match app.now {
        Some(now) => (
            format_last_refresh(sub.last_refresh_at, now),
            sub.quota_expire
                .map(|expire| tf!("nav.source.expires", expire = format_expire(expire, now)))
                .unwrap_or_default(),
        ),
        None => (t!("nav.source.freshness.unknown").to_owned(), String::new()),
    };
    let quota = match (sub.quota_used, sub.quota_total) {
        (Some(used), Some(total)) => tf!(
            "nav.source.quota.of",
            used = format_bytes(used.max(0) as u64),
            total = format_bytes(total.max(0) as u64)
        ),
        (Some(used), None) => format_bytes(used.max(0) as u64),
        _ => t!("nav.source.quota.none").to_owned(),
    };
    let traffic = if rx == 0 && tx == 0 {
        t!("nav.source.traffic.none").to_owned()
    } else {
        tf!(
            "nav.source.traffic",
            up = format_bytes(tx),
            down = format_bytes(rx)
        )
    };
    let label = sub.label.clone();
    let refresh_id = sub.id.clone();
    Some(
        col()
            .key("source-strip")
            .w_full()
            .gap(2.0)
            .px(8.0)
            .py(6.0)
            .child(
                text(tf!(
                    "nav.source.freshness",
                    label = label,
                    freshness = freshness
                ))
                .key("source-freshness")
                .font(kit.ty.small_medium)
                .color(kit.c.text_base)
                .truncate(),
            )
            .child(
                text(tpf!("nav.source.counts", rows.len(), quota = quota))
                    .key("source-counts")
                    .font(kit.ty.small)
                    .color(kit.c.text_muted)
                    .truncate(),
            )
            .child(
                text(tf!(
                    "nav.source.traffic.expire",
                    traffic = traffic,
                    expire = expire
                ))
                .key("source-traffic")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .truncate(),
            )
            .child(
                row()
                    .key("source-actions")
                    .gap(4.0)
                    .child(
                        Button::new(t!("nav.source.refresh"))
                            .variant(ButtonVariant::Ghost)
                            .control_size(rune_kit::ControlSize::Small)
                            .on_press(move |app: &mut App| app.refresh_source(&refresh_id))
                            .build(kit)
                            .key("source-refresh"),
                    )
                    .child(
                        Button::new(t!("nav.source.manage"))
                            .variant(ButtonVariant::Ghost)
                            .control_size(rune_kit::ControlSize::Small)
                            .on_press_tx(move |app: &mut App, tx: &mut Tx| {
                                app.open_subscriptions(None, tx);
                            })
                            .build(kit)
                            .key("source-manage"),
                    ),
            ),
    )
}

impl App {
    /// Refresh the one source a source scope names.
    pub fn refresh_source(&mut self, id: &str) {
        self.refresh_sources(vec![id.to_owned()]);
    }

    /// Refresh every source the current scope names: one for a source, every
    /// subscription in a group, all of them for `All configs`.
    pub fn refresh_scope(&mut self) {
        let ids: Vec<String> = self
            .subscriptions
            .iter()
            .filter(|sub| match &self.scope {
                LibraryScope::All => true,
                LibraryScope::Group(group) => &sub.group == group,
                LibraryScope::Ungrouped => sub.group == DEFAULT_GROUP,
                LibraryScope::Source(id) => &sub.id == id,
            })
            .map(|sub| sub.id.clone())
            .collect();
        self.refresh_sources(ids);
    }

    /// The one path every refresh takes, a press and the auto-refresh alike:
    /// each source is marked in flight and named once to the worker. A source
    /// already being fetched is not fetched again: the press joins the fetch
    /// that is running, and its reply lands for both.
    pub(crate) fn refresh_sources(&mut self, ids: Vec<String>) {
        let fresh: Vec<String> = ids
            .into_iter()
            .filter(|id| self.refreshing.insert(id.clone()))
            .collect();
        if fresh.is_empty() {
            if !self.refreshing.is_empty() {
                self.notice = Some(Notice::Info(t!("nav.source.refreshing").to_owned()));
            }
            return;
        }
        self.send(Job::RefreshSources { ids: fresh });
    }
}
