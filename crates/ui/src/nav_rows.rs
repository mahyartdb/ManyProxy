//! Sidebar row visuals, custom icons, and footer framing for [`crate::nav`].
//!
//! Kept beside `nav.rs` so the nav module stays focused on scope selection and
//! source-strip wiring while icons, active-rail chrome, and section counts live
//! in one place.

use std::sync::atomic::{AtomicU8, Ordering};

use manyproxy_core::{Subscription, DEFAULT_GROUP};
use rune::{col, el, El, Icon, Tx};
use rune_kit::shell::{RowStatus, ROW_HEIGHT};
use rune_kit::{glyphs, Divider, IconButton, IconButtonVariant, Kit};

use crate::{nav, palette, App};

/// Width of the leading selection rail on an active sidebar row.
const ACTIVE_RAIL_WIDTH: f32 = 3.0;
/// Height of the leading selection rail, centred inside a 28pt `SidebarRow`.
const ACTIVE_RAIL_HEIGHT: f32 = 14.0;
/// Corner radius of the leading selection rail.
const ACTIVE_RAIL_RADIUS: f32 = 1.5;
/// Leading offset of the selection rail inside `SidebarRow`'s 8pt inset.
const ACTIVE_RAIL_LEFT: f32 = 2.0;

const OVERRIDE_UNSET: u8 = 0;
const OVERRIDE_INACTIVE: u8 = 1;
const OVERRIDE_ACTIVE: u8 = 2;

static ALL_SCOPE_OVERRIDE: AtomicU8 = AtomicU8::new(OVERRIDE_UNSET);

/// Overrides whether the `All configs` row reads as active for shells that
/// drive scope highlighting externally.
pub(super) fn set_active_scope(active: bool) {
    let state = if active {
        OVERRIDE_ACTIVE
    } else {
        OVERRIDE_INACTIVE
    };
    ALL_SCOPE_OVERRIDE.store(state, Ordering::Relaxed);
}

/// Reads the optional `All configs` active override set by [`active_scope`].
pub(super) fn all_scope_override() -> Option<bool> {
    match ALL_SCOPE_OVERRIDE.load(Ordering::Relaxed) {
        OVERRIDE_ACTIVE => Some(true),
        OVERRIDE_INACTIVE => Some(false),
        _ => None,
    }
}

/// Stacked-layers icon for `All configs`. Missing kit feature: a layers/server
/// glyph in `rune_kit::glyphs`.
pub(super) const CONFIGS_ICON: Icon = Icon {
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
pub(super) const UNGROUPED_ICON: Icon = Icon {
    name: "manyproxy-ungrouped",
    view: 16.0,
    body: concat!(
        r#"<path d="M2.25 8.75H5.6L6.75 10.5H9.25L10.4 8.75H13.75" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>"#,
        r#"<path d="M2.5 3.75H13.5C13.9 3.75 14.25 4.1 14.25 4.5V12.5C14.25 13.05 13.8 13.5 13.25 13.5H2.75C2.2 13.5 1.75 13.05 1.75 12.5V4.5C1.75 4.1 2.1 3.75 2.5 3.75Z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/>"#,
        r#"<path d="M2.25 8.75L3.65 4.2C3.78 3.92 4.05 3.75 4.35 3.75H11.65C11.95 3.75 12.22 3.92 12.35 4.2L13.75 8.75" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>"#,
    ),
};

/// Broadcast/signal icon for an unselected subscription source. Missing kit
/// feature: a radio/source glyph in `rune_kit::glyphs`.
pub(super) const SOURCE_ICON: Icon = Icon {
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

/// Broadcast/signal icon for the selected subscription source, with bolder
/// stroke matching active selection weight. Missing kit feature: a radio/source
/// glyph in `rune_kit::glyphs`.
pub(super) const SOURCE_ACTIVE_ICON: Icon = Icon {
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
pub(super) const SLIDERS_ICON: Icon = Icon {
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
pub(super) const GEAR_ICON: Icon = Icon {
    name: "manyproxy-gear",
    view: 16.0,
    body: concat!(
        r#"<circle cx="8" cy="8" r="2.2" fill="none" stroke="currentColor" stroke-width="1.4"/>"#,
        r#"<path d="M5.85 4.28L6.84 2.01H9.16L10.15 4.28L12.60 4.00L13.77 6.01L12.30 8.00L13.77 9.99L12.60 12.00L10.15 11.72L9.16 13.99H6.84L5.85 11.72L3.40 12.00L2.23 9.99L3.70 8.00L2.23 6.01L3.40 4.00Z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/>"#,
    ),
};

/// Leading icon for a group row: open folder when selected, closed otherwise.
pub(super) fn group_icon(selected: bool) -> &'static Icon {
    if selected {
        &glyphs::FOLDER_OPEN
    } else {
        &glyphs::FOLDER
    }
}

/// Leading icon for a source row.
pub(super) fn source_icon(selected: bool) -> &'static Icon {
    if selected {
        &SOURCE_ACTIVE_ICON
    } else {
        &SOURCE_ICON
    }
}

/// Status slot for a source row: spinner while refreshing, freshness dot otherwise.
pub(super) fn source_status(refreshing: bool, sub: &Subscription, kit: &'static Kit) -> RowStatus {
    if refreshing {
        RowStatus::Busy
    } else {
        RowStatus::Other(nav::source_freshness(sub, kit))
    }
}

/// Number of named (non-default) groups present in the library.
pub(super) fn named_groups_count(groups: &[(String, usize)]) -> usize {
    groups
        .iter()
        .filter(|(name, count)| name != DEFAULT_GROUP && *count > 0)
        .count()
}

/// Header count for the `Groups` section: shows the named-group count when
/// custom groups exist, and `None` when only `Ungrouped` exists so the header
/// never reports `Groups 1` for zero custom groups.
pub(super) fn groups_section_count(groups: &[(String, usize)]) -> Option<usize> {
    let named = named_groups_count(groups);
    (named > 0).then_some(named)
}

/// Applies ManyProxy's active selection wash and leading rail to a built
/// [`rune_kit::shell::SidebarRow`]. Positioned out of flow so icons stay
/// pixel-aligned across selected and unselected rows, and never touches
/// `bg_accent`.
pub(super) fn style_row(row_el: El, selected: bool, kit: &Kit) -> El {
    if !selected {
        return row_el;
    }
    let tones = palette::tones(kit.dark);
    let rail_top = (ROW_HEIGHT - ACTIVE_RAIL_HEIGHT) * 0.5;
    row_el.fill(tones.wash).child(
        el().key("active-rail")
            .absolute(ACTIVE_RAIL_LEFT, rail_top)
            .size(ACTIVE_RAIL_WIDTH, ACTIVE_RAIL_HEIGHT)
            .radius(ACTIVE_RAIL_RADIUS)
            .fill(tones.rim)
            .a11y_hidden()
            .instant_changes(),
    )
}

/// Pointer-only `+` action button for a collapsible section header.
pub(super) fn section_add_button(
    glyph: &'static Icon,
    label: &'static str,
    key: &'static str,
    on_press: impl Fn(&mut App, &mut Tx) + 'static,
    kit: &Kit,
) -> El {
    IconButton::new(glyph)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(rune_kit::ControlSize::Small)
        .label(label)
        .help(label)
        .on_press_tx(on_press)
        .build(kit)
        .key(key)
        .focusable(false)
}

/// Footer utility block: horizontal separator over `Routing presets` and
/// `Settings`, grouped as one `Sidebar::footer` child so the rule sits flush.
pub(super) fn footer_group(presets: El, settings: El, kit: &Kit) -> El {
    col()
        .key("nav-footer-group")
        .w_full()
        .child(Divider::horizontal().build(kit))
        .child(
            col()
                .w_full()
                .pt(6.0)
                .gap(2.0)
                .child(presets)
                .child(settings),
        )
}
