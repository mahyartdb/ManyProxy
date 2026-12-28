//! The nav: the kit's `Sidebar` in `SplitView`'s leading pane. A scope list
//! that must be summoned is a list nobody switches, so it is a dock, never
//! an overlay, and it collapses only when the user says so.
//!
//! Missing kit feature: `SidebarRow` takes no secondary-press handler, so nav
//! rows have no right-click verbs (refresh/manage belong there). Filed for
//! when the kit ships it.
//!
//! The counts are scope totals measured before search and facets, so a filter
//! never moves the nav. A source scope adds the source strip under its row:
//! freshness, the count, quota and traffic, Refresh, and Manage (which waits
//! for the subscription manager in the import task).

use manyproxy_core::{
    format_bytes, format_expire, format_last_refresh, LibraryScope, Subscription, DEFAULT_GROUP,
};
use rune::{col, el, row, text, El, Tx};
use rune_kit::shell::{Sidebar, SidebarRow, SidebarSection};
use rune_kit::{glyphs, Button, ButtonVariant, Kit, Progress};

use crate::{palette, t, tf, tk, tpf, App, Job, Notice};

#[path = "nav_rows.rs"]
pub mod nav_rows;

/// Overrides whether the `All configs` row reads as active for the current
/// shell view pass.
pub fn active_scope(active: bool) {
    nav_rows::set_active_scope(active);
}

/// The footer's destinations. `Routing presets` opens the presets manager;
/// `Settings` opens the Settings page. Each is keyed and selectable, so the row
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

/// Collapsible fold state for the nav's `Groups` and `Sources` sections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavFold {
    pub groups_collapsed: bool,
    pub sources_collapsed: bool,
}

/// The nav's content: `All configs` carrying the library total, collapsible
/// `Groups` and `Sources` sections with indented child rows, and a visually
/// separated footer holding `Routing presets` and `Settings`. The list's
/// accessible name is "Scopes".
pub fn sidebar_with_fold(app: &App, fold: NavFold, kit: &'static Kit) -> El {
    let all_selected = match (
        nav_rows::all_scope_override(),
        app.nav == NavSelection::Scope(LibraryScope::All),
    ) {
        (Some(explicit), true) => explicit,
        (None, true) => app.scope == LibraryScope::All,
        _ => false,
    };
    let all = nav_rows::style_row(
        SidebarRow::new(t!("nav.all"))
            .icon(&nav_rows::CONFIGS_ICON)
            .title_style(kit.ty.ui_medium)
            .detail(app.rows.len().to_string())
            .selected(all_selected)
            .on_select(|app: &mut App, _| app.set_scope(LibraryScope::All))
            .build(kit)
            .key("nav-all"),
        all_selected,
        kit,
    );

    let mut sidebar = Sidebar::new()
        .label(t!("nav.scopes"))
        .row_gap(2.0)
        .child(all);

    let named: Vec<&(String, usize)> = app
        .groups
        .iter()
        .filter(|(name, count)| name != DEFAULT_GROUP && *count > 0)
        .collect();
    let ungrouped = app
        .groups
        .iter()
        .find(|(name, count)| name == DEFAULT_GROUP && *count > 0);

    if !named.is_empty() || ungrouped.is_some() {
        let mut sorted = named;
        sorted.sort_by(|a, b| a.0.cmp(&b.0));
        let mut groups = SidebarSection::new(t!("nav.groups"))
            .key("nav-groups-header")
            .collapsed(fold.groups_collapsed)
            .on_toggle(|app: &mut App, _| {
                app.nav_fold.groups_collapsed = !app.nav_fold.groups_collapsed;
            })
            .action(nav_rows::section_add_button(
                &glyphs::PLUS,
                t!("dialog.config.add"),
                "nav-groups-add",
                |app: &mut App, tx: &mut Tx| {
                    app.open_editor_for_new(crate::EditorKind::Config, tx);
                },
                kit,
            ));
        if let Some(count) = nav_rows::groups_section_count(&app.groups) {
            groups = groups.count(count);
        }
        for (group_index, (name, count)) in sorted.into_iter().enumerate() {
            let scope = LibraryScope::Group(name.clone());
            let selected = app.scope == scope;
            groups = groups.row(nav_rows::style_row(
                SidebarRow::new(name.clone())
                    .icon(nav_rows::group_icon(selected))
                    .depth(1)
                    .detail(count.to_string())
                    .selected(selected)
                    .on_select(move |app: &mut App, _| {
                        // Clicking the active scope again returns to All, the
                        // same way a browser tab or a filter chip toggles off:
                        // a scope is a lens, not a one-way door.
                        if app.scope == scope {
                            app.set_scope(LibraryScope::All);
                        } else {
                            app.set_scope(scope.clone());
                        }
                    })
                    .build(kit)
                    .key(format!("nav-group-{group_index}")),
                selected,
                kit,
            ));
        }
        if let Some((_, count)) = ungrouped {
            let selected = app.scope == LibraryScope::Ungrouped;
            groups = groups.row(nav_rows::style_row(
                SidebarRow::new(t!("nav.ungrouped"))
                    .icon(&nav_rows::UNGROUPED_ICON)
                    .depth(1)
                    .detail(count.to_string())
                    .selected(selected)
                    .on_select(|app: &mut App, _| {
                        if app.scope == LibraryScope::Ungrouped {
                            app.set_scope(LibraryScope::All);
                        } else {
                            app.set_scope(LibraryScope::Ungrouped);
                        }
                    })
                    .build(kit)
                    .key("nav-ungrouped"),
                selected,
                kit,
            ));
        }
        sidebar = sidebar.section(groups);
    }

    if !app.subscriptions.is_empty() {
        let mut sources = SidebarSection::new(t!("nav.sources"))
            .key("nav-sources-header")
            .count(app.subscriptions.len())
            .collapsed(fold.sources_collapsed)
            .on_toggle(|app: &mut App, _| {
                app.nav_fold.sources_collapsed = !app.nav_fold.sources_collapsed;
            })
            .action(nav_rows::section_add_button(
                &glyphs::PLUS,
                t!("dialog.sub.add"),
                "nav-sources-add",
                |app: &mut App, tx: &mut Tx| {
                    app.open_subscriptions(None, tx);
                },
                kit,
            ));
        for (index, sub) in app.subscriptions.iter().enumerate() {
            let scope = LibraryScope::Source(sub.id.clone());
            let selected = app.scope == scope;
            let count = app
                .rows
                .iter()
                .filter(|row| row.subscription_id.as_deref() == Some(sub.id.as_str()))
                .count();
            sources = sources.row(nav_rows::style_row(
                SidebarRow::new(sub.label.clone())
                    .icon(nav_rows::source_icon(selected))
                    .depth(1)
                    .detail(count.to_string())
                    .status(nav_rows::source_status(
                        app.refreshing.contains(&sub.id),
                        sub,
                        kit,
                    ))
                    .selected(selected)
                    .on_select(move |app: &mut App, _| {
                        if app.scope == scope {
                            app.set_scope(LibraryScope::All);
                        } else {
                            app.set_scope(scope.clone());
                        }
                    })
                    .build(kit)
                    .key(format!("nav-source-{index}")),
                selected,
                kit,
            ));
        }
        sidebar = sidebar.section(sources);
    }

    if !fold.sources_collapsed {
        if let Some(strip) = source_strip(app, kit) {
            sidebar = sidebar.child(strip);
        }
    }

    sidebar
        .footer(nav_rows::footer_group(
            destination(Destination::Presets, app, kit),
            destination(Destination::Settings, app, kit),
            kit,
        ))
        .build(kit)
        .fill(palette::tones(kit.dark).panel)
}

fn destination(destination: Destination, app: &App, kit: &'static Kit) -> El {
    let selected = !nav_rows::all_scope_override().unwrap_or(false)
        && app.nav == NavSelection::Destination(destination);
    let (glyph, action): (&'static rune::Icon, fn(&mut App, &mut Tx)) = match destination {
        Destination::Presets => (&nav_rows::SLIDERS_ICON, |app: &mut App, tx: &mut Tx| {
            app.nav = NavSelection::Destination(Destination::Presets);
            app.open_presets(tx);
        }),
        Destination::Settings => (&nav_rows::GEAR_ICON, |app: &mut App, tx: &mut Tx| {
            app.open_settings(crate::settings::Section::Appearance, "appearance", tx);
        }),
    };
    let row = SidebarRow::new(crate::i18n::text(destination.name()))
        .icon(glyph)
        .title_style(kit.ty.ui_medium)
        .selected(selected)
        .on_select(action)
        .build(kit)
        .key(destination.key());
    nav_rows::style_row(row, selected, kit)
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

/// A source's freshness as the nav reads it: a red mark only when the last
/// refresh failed. A green "fine" dot on every source was noise - failure is
/// the only state that needs a dot here, and the strip under the selected
/// source already says when it last refreshed and its quota.
pub(crate) fn source_freshness(sub: &Subscription, kit: &'static Kit) -> El {
    if sub.last_error.is_some() {
        freshness_dot(true, true, kit)
    } else {
        el().key("freshness-dot").size(0.0, 0.0).a11y_hidden()
    }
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
        (Some(used), Some(total)) if total > 0 => {
            let fraction = (used.max(0) as f32 / total as f32).clamp(0.0, 1.0);
            Some((
                fraction,
                tf!(
                    "nav.source.quota.of",
                    used = format_bytes(used.max(0) as u64),
                    total = format_bytes(total.max(0) as u64)
                ),
            ))
        }
        _ => None,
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
                text(tpf!("nav.source.counts", rows.len()))
                    .key("source-counts")
                    .font(kit.ty.small)
                    .color(kit.c.text_muted)
                    .truncate(),
            )
            .child(match quota {
                Some((fraction, caption)) => Progress::new(Some(fraction))
                    .label(caption)
                    .build(kit)
                    .key("source-quota"),
                None => text(t!("nav.source.quota.none"))
                    .key("source-quota")
                    .font(kit.ty.small)
                    .color(kit.c.text_muted)
                    .truncate(),
            })
            .child(
                text(expire)
                    .key("source-expire")
                    .font(kit.ty.small)
                    .color(kit.c.text_muted)
                    .truncate(),
            )
            .child(
                text(traffic)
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
                            .on_press(move |app: &mut App, tx: &mut Tx| {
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
