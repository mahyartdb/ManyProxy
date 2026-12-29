//! The nav: the groups sidebar in `SplitView`'s leading pane. A management
//! list, not navigation: scopes are tabs in the title bar, and this sidebar
//! lists each group with its count, freshness, Refresh and Edit. Closed by
//! default; the title bar's Groups toggle opens it.
//!
//! Missing kit feature: `SidebarRow` takes no secondary-press handler, so
//! group rows have no right-click verbs (refresh/edit belong there). Filed
//! for when the kit ships it.

use manyproxy_core::{Group, LibraryScope};
use rune::{col, el, row, text, El, Tx};
use rune_kit::shell::ROW_HEIGHT;
use rune_kit::{IconButton, IconButtonVariant, Kit};

use crate::{palette, t, App, Job, Notice};

#[path = "nav_rows.rs"]
pub mod nav_rows;

/// The title bar's non-scope destinations. `Routing presets` opens the
/// presets manager; `Settings` is the tab that opens the Settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Presets,
    Settings,
}

/// What the shell has selected: a scope, or a destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavSelection {
    Scope(LibraryScope),
    Destination(Destination),
}

impl App {
    /// The sidebar's list: every group record by name, with its scope total.
    pub(crate) fn nav_groups(&self) -> Vec<(&Group, usize)> {
        let count_of = |id: &str| {
            self.group_counts
                .iter()
                .find(|(counted, _, _)| counted == id)
                .map_or(0, |(_, _, count)| *count)
        };
        let mut listed: Vec<(&Group, usize)> = self
            .groups
            .iter()
            .map(|group| (group, count_of(&group.id)))
            .collect();
        listed.sort_by(|(a, _), (b, _)| a.name.cmp(&b.name));
        listed
    }

    /// The row count of Ungrouped, when it holds any.
    pub(crate) fn ungrouped_count(&self) -> Option<usize> {
        self.group_counts
            .iter()
            .find(|(id, _, _)| id.is_empty())
            .map(|(_, _, count)| *count)
            .filter(|count| *count > 0)
    }

    /// The element key of a group's nav row.
    pub(crate) fn nav_group_key(id: &str) -> String {
        format!("nav-group-{id}")
    }
}

/// The groups sidebar: a header with the add-group button, then one row per
/// group with its freshness, name, count, Refresh (linked groups only) and
/// Edit. Rows manage groups; they do not switch scope.
pub fn groups_sidebar(app: &App, kit: &'static Kit) -> El {
    let mut list = col()
        .key("groups-sidebar")
        .w_full()
        .h_full()
        .gap(2.0)
        .fill(palette::tones(kit.dark).panel)
        .child(
            row()
                .key("groups-header")
                .w_full()
                .gap(6.0)
                .center_y()
                .px(8.0)
                .pt(8.0)
                .pb(4.0)
                .child(
                    text(t!("nav.groups"))
                        .font(kit.ty.small)
                        .color(kit.c.text_muted)
                        .truncate(),
                )
                .child(el().key("spacer").grow(1.0).a11y_hidden())
                .child(
                    IconButton::new(&rune_kit::glyphs::PLUS)
                        .variant(IconButtonVariant::GhostMuted)
                        .label(t!("dialog.group.add"))
                        .on_press(|app: &mut App, tx: &mut Tx| app.open_groups(None, tx))
                        .build(kit)
                        .key("groups-new"),
                ),
        );
    for (group, count) in app.nav_groups() {
        let mut actions = row().gap(2.0).center_y();
        if group.url.is_some() {
            let id = group.id.clone();
            actions = actions.child(
                IconButton::new(&nav_rows::REFRESH_ICON)
                    .variant(IconButtonVariant::GhostMuted)
                    .label(t!("nav.group.refresh"))
                    .on_press(move |app: &mut App| app.refresh_group(&id))
                    .build(kit)
                    .key(format!("group-refresh-{}", group.id)),
            );
        }
        let edited = group.clone();
        actions = actions.child(
            IconButton::new(&nav_rows::PENCIL_ICON)
                .variant(IconButtonVariant::GhostMuted)
                .label(t!("dialog.edit"))
                .on_press(move |app: &mut App| app.edit_group(&edited))
                .build(kit)
                .key(format!("group-edit-{}", group.id)),
        );
        list = list.child(
            row()
                .key(App::nav_group_key(&group.id))
                .w_full()
                .h(ROW_HEIGHT)
                .gap(6.0)
                .center_y()
                .px(8.0)
                .child(group_freshness(group, kit))
                .child(
                    text(group.name.clone())
                        .font(kit.ty.ui)
                        .color(kit.c.text_base)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    text(count.to_string())
                        .font(kit.ty.ui)
                        .color(kit.c.text_muted)
                        .truncate(),
                )
                .child(actions),
        );
    }
    list
}

/// A linked group's freshness as a dot: red after a failed refresh, amber
/// when it has never refreshed, green otherwise. The group manager reads the
/// same dot, so a group is never fresh in one and failed in the other.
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

/// A linked group's freshness as the sidebar reads it: a red mark only when
/// the last refresh failed. A green "fine" dot on every group was noise -
/// failure is the only state that needs a dot here.
pub(crate) fn group_freshness(group: &Group, kit: &'static Kit) -> El {
    if group.last_error.is_some() {
        freshness_dot(true, true, kit)
    } else {
        el().key("freshness-dot").size(0.0, 0.0).a11y_hidden()
    }
}

impl App {
    /// Refresh the one linked group a scope names.
    pub fn refresh_group(&mut self, id: &str) {
        self.refresh_groups(vec![id.to_owned()]);
    }

    /// Refresh every linked group the current scope names: one for a group,
    /// all of them for `All configs`. Ungrouped holds no link, so it refreshes
    /// nothing.
    pub fn refresh_scope(&mut self) {
        let ids: Vec<String> = self
            .groups
            .iter()
            .filter(|group| group.url.is_some())
            .filter(|group| match &self.scope {
                LibraryScope::All => true,
                LibraryScope::Group(id) => &group.id == id,
                LibraryScope::Ungrouped => false,
            })
            .map(|group| group.id.clone())
            .collect();
        self.refresh_groups(ids);
    }

    /// The one path every refresh takes, a press and the auto-refresh alike:
    /// each group is marked in flight and named once to the worker. A group
    /// already being fetched is not fetched again: the press joins the fetch
    /// that is running, and its reply lands for both.
    pub(crate) fn refresh_groups(&mut self, ids: Vec<String>) {
        let fresh: Vec<String> = ids
            .into_iter()
            .filter(|id| self.refreshing.insert(id.clone()))
            .collect();
        if fresh.is_empty() {
            if !self.refreshing.is_empty() {
                self.notice = Some(Notice::Info(t!("nav.group.refreshing").to_owned()));
            }
            return;
        }
        self.send(Job::RefreshSources { ids: fresh });
    }
}
