//! The nav: the kit's `Sidebar` in `SplitView`'s leading pane. A scope list
//! that must be summoned is a list nobody switches, so it is a dock, never
//! an overlay, and it collapses only when the user says so.

use rune::El;
use rune_kit::{Kit, Sidebar, SidebarRow, SidebarSection};

use crate::App;

/// The nav's scope: what the table lists. One row in this task; Groups and
/// Sources arrive with the filter task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
}

impl Scope {
    fn name(self) -> &'static str {
        match self {
            Scope::All => "All configs",
        }
    }
}

/// The footer's destinations. Each opens nothing yet; each is keyed and
/// selectable, so the row exists before the surface it will open does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Presets,
    Settings,
}

impl Destination {
    fn name(self) -> &'static str {
        match self {
            Destination::Presets => "Routing presets",
            Destination::Settings => "Settings",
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavSelection {
    Scope(Scope),
    Destination(Destination),
}

/// The nav's content: `All configs` carrying the library total, and the
/// footer's two destinations. The list's accessible name is "Scopes".
pub fn sidebar(app: &App, kit: &'static Kit) -> El {
    let all = SidebarRow::new(Scope::All.name())
        .detail(app.rows.len().to_string())
        .selected(matches!(app.nav, NavSelection::Scope(_)))
        .on_select(|app: &mut App, _| app.nav = NavSelection::Scope(Scope::All))
        .build(kit)
        .key("nav-all");
    let footer = |destination: Destination| {
        SidebarRow::new(destination.name())
            .selected(app.nav == NavSelection::Destination(destination))
            .on_select(move |app: &mut App, _| app.nav = NavSelection::Destination(destination))
            .build(kit)
            .key(destination.key())
    };
    Sidebar::new()
        .label("Scopes")
        .section(
            SidebarSection::new("Library")
                .count(app.rows.len())
                .row(all),
        )
        .footer(footer(Destination::Presets))
        .footer(footer(Destination::Settings))
        .build(kit)
}
