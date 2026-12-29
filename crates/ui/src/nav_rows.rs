//! Custom icons for [`crate::nav`] and the title bar's tabs.
//!
//! Missing kit features: layers, inbox, source, sliders, gear, refresh and
//! pencil glyphs in `rune_kit::glyphs`, so each is drawn here.

use rune::Icon;
use rune_kit::glyphs;

pub(crate) use crate::columns::PENCIL as PENCIL_ICON;

/// Stacked-layers icon for `All configs`. Missing kit feature: a layers/server
/// glyph in `rune_kit::glyphs`.
pub(crate) const CONFIGS_ICON: Icon = Icon {
    name: "manyproxy-configs",
    view: 16.0,
    body: concat!(
        r#"<path d="M8 2.2L13.5 5.2L8 8.2L2.5 5.2Z" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
        r#"<path d="M2.5 8.2L8 11.2L13.5 8.2" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
        r#"<path d="M2.5 11.1L8 14.1L13.5 11.1" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
    ),
};

/// Inbox-tray icon for `Ungrouped`. Missing kit feature: an inbox glyph in
/// `rune_kit::glyphs`.
pub(crate) const UNGROUPED_ICON: Icon = Icon {
    name: "manyproxy-ungrouped",
    view: 16.0,
    body: concat!(
        r#"<path d="M2.25 8.75H5.6L6.75 10.5H9.25L10.4 8.75H13.75" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>"#,
        r#"<path d="M2.5 3.75H13.5C13.9 3.75 14.25 4.1 14.25 4.5V12.5C14.25 13.05 13.8 13.5 13.25 13.5H2.75C2.2 13.5 1.75 13.05 1.75 12.5V4.5C1.75 4.1 2.1 3.75 2.5 3.75Z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/>"#,
        r#"<path d="M2.25 8.75L3.65 4.2C3.78 3.92 4.05 3.75 4.35 3.75H11.65C11.95 3.75 12.22 3.92 12.35 4.2L13.75 8.75" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>"#,
    ),
};

/// Broadcast/signal icon for an unselected linked group. Missing kit
/// feature: a radio/source glyph in `rune_kit::glyphs`.
pub(crate) const SOURCE_ICON: Icon = Icon {
    name: "manyproxy-source",
    view: 16.0,
    body: concat!(
        r#"<path d="M4.1 4.1A5.5 5.5 0 0 0 4.1 11.9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
        r#"<path d="M11.9 4.1A5.5 5.5 0 0 1 11.9 11.9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
        r#"<path d="M6.1 6.1A2.7 2.7 0 0 0 6.1 9.9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
        r#"<path d="M9.9 6.1A2.7 2.7 0 0 1 9.9 9.9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
        r#"<circle cx="8" cy="8" r="1.15" fill="currentColor"/>"#,
    ),
};

/// Broadcast/signal icon for the selected linked group, with bolder
/// stroke matching active selection weight. Missing kit feature: a
/// radio/source glyph in `rune_kit::glyphs`.
pub(crate) const SOURCE_ACTIVE_ICON: Icon = Icon {
    name: "manyproxy-source-active",
    view: 16.0,
    body: concat!(
        r#"<path d="M3.6 3.6A6.2 6.2 0 0 0 3.6 12.4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
        r#"<path d="M12.4 3.6A6.2 6.2 0 0 1 12.4 12.4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
        r#"<path d="M5.9 5.9A3 3 0 0 0 5.9 10.1" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
        r#"<path d="M10.1 5.9A3 3 0 0 1 10.1 10.1" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
        r#"<circle cx="8" cy="8" r="1.3" fill="currentColor"/>"#,
    ),
};

/// Sliders icon for `Routing presets`. Missing kit feature: a sliders/routing
/// glyph in `rune_kit::glyphs`.
pub(crate) const SLIDERS_ICON: Icon = Icon {
    name: "manyproxy-sliders",
    view: 16.0,
    body: concat!(
        r#"<path d="M2.5 4.25H6.0M9.8 4.25H13.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
        r#"<circle cx="7.9" cy="4.25" r="1.75" fill="none" stroke="currentColor" stroke-width="1.5"/>"#,
        r#"<path d="M2.5 8H4.5M8.3 8H13.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
        r#"<circle cx="6.4" cy="8" r="1.75" fill="none" stroke="currentColor" stroke-width="1.5"/>"#,
        r#"<path d="M2.5 11.75H7.7M11.5 11.75H13.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
        r#"<circle cx="9.6" cy="11.75" r="1.75" fill="none" stroke="currentColor" stroke-width="1.5"/>"#,
    ),
};

/// Settings gear icon for `Settings`. Missing kit feature: a gear glyph in
/// `rune_kit::glyphs`.
pub(crate) const GEAR_ICON: Icon = Icon {
    name: "manyproxy-gear",
    view: 16.0,
    body: concat!(
        r#"<circle cx="8" cy="8" r="2.2" fill="none" stroke="currentColor" stroke-width="1.4"/>"#,
        r#"<path d="M5.85 4.28L6.84 2.01H9.16L10.15 4.28L12.60 4.00L13.77 6.01L12.30 8.00L13.77 9.99L12.60 12.00L10.15 11.72L9.16 13.99H6.84L5.85 11.72L3.40 12.00L2.23 9.99L3.70 8.00L2.23 6.01L3.40 4.00Z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/>"#,
    ),
};

/// Circular-arrow icon for refreshing a linked group. Missing kit feature: a
/// refresh glyph in `rune_kit::glyphs`.
pub(crate) const REFRESH_ICON: Icon = Icon {
    name: "manyproxy-refresh",
    view: 16.0,
    body: concat!(
        r#"<path d="M13.4 9.8a5.8 5.8 0 1 1-1.36-6.02L15 6.5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
        r#"<path d="M15 2.5v4h-4" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
    ),
};

/// Leading icon for a group tab: open folder when selected, closed otherwise.
/// A linked group wears the broadcast glyph instead of a folder, so a feed
/// reads apart from a manual group at a glance.
pub(crate) fn group_icon(selected: bool, linked: bool) -> &'static Icon {
    match (selected, linked) {
        (true, false) => &glyphs::FOLDER_OPEN,
        (false, false) => &glyphs::FOLDER,
        (true, true) => &SOURCE_ACTIVE_ICON,
        (false, true) => &SOURCE_ICON,
    }
}
