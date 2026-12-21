//! The row's mark: the one state language of a row. A dot in a 20pt gutter
//! whose presence, fill and motion say the phase, so hue is a third channel
//! and never the only one: serving is the full dot, stopped the hollow ring,
//! starting the spinner, failed the full dot in the failed tone. The tray
//! icon draws the same four states as squares. Missing kit feature: a status
//! shape with state variants (`Glyphs` has no dot or lamp).

use manyproxy_core::RowPhase;
use rune::{el, Color, El};
use rune_i18n::Key;
use rune_kit::{Cell, Kit, Spinner};

use crate::palette;
use crate::tk;

/// The mark's gutter: the contract's 20pt (`DESIGN.md` §The mark), not core's
/// `RowMetrics::LEAD` (24). The 4pt this returns go to Name and Endpoint.
pub const GUTTER: f32 = 20.0;

/// The dot's diameter: 8pt inside the 20pt gutter, clear of its edges.
pub const DOT: f32 = 8.0;

/// The stopped ring's stroke: wide enough to read as a ring at 8pt and
/// thin enough to leave the hole it is read by.
const RING: f32 = 1.5;

/// The phase's catalogue key: the word the mark announces, and the lamp's
/// key suffix. The key comes from the phase, never from the word, so a
/// locale change cannot re-key an element.
pub fn phase_key(phase: RowPhase) -> Key {
    match phase {
        RowPhase::Stopped => tk!("phase.stopped"),
        RowPhase::Running => tk!("phase.serving"),
        RowPhase::Starting => tk!("phase.starting"),
        RowPhase::Failed => tk!("phase.failed"),
    }
}

/// The phase word the mark announces.
pub fn word(phase: RowPhase) -> &'static str {
    crate::i18n::text(phase_key(phase))
}

/// The dot's element key: the phase's English id, stable across locales.
fn dot_key(phase: RowPhase) -> &'static str {
    match phase {
        RowPhase::Stopped => "stopped",
        RowPhase::Running => "serving",
        RowPhase::Starting => "starting",
        RowPhase::Failed => "failed",
    }
}

/// The mark alone: the shape that says `phase`, keyed by its state so a
/// tree dump can tell the four apart. Running and Failed are the full dot
/// in their tone; Stopped a hollow ring in the stopped stroke tone, so it
/// reads as present but off on either ground where a dimmed dot read as
/// nothing; Starting the kit's Spinner in the serving tone.
pub fn lamp(phase: RowPhase, kit: &'static Kit) -> El {
    let key = format!("lamp-{}", dot_key(phase));
    let dot = |color: Color| {
        el().size(DOT, DOT)
            .radius(DOT / 2.0)
            .fill(color)
            .a11y_hidden()
    };
    match phase {
        RowPhase::Stopped => el()
            .size(DOT, DOT)
            .radius(DOT / 2.0)
            .border(RING, palette::tones(kit.dark).stopped_stroke)
            .a11y_hidden(),
        RowPhase::Running => dot(palette::serving_fill(kit)),
        RowPhase::Failed => dot(palette::failed_fill(kit)),
        RowPhase::Starting => Spinner::new()
            .size(DOT)
            .color(palette::serving_fill(kit))
            .build(kit),
    }
    .key(key)
    .a11y_hidden()
}

/// The lead gutter's mark for `phase`: the dot, not a button. `role("img")`
/// with the phase as its label; never focusable, never a press target.
///
/// The kit wraps every cell in `TableStyle::cell_pad` on each side and clips at
/// the cell's edge. A 20pt gutter has no room left inside that padding, so the
/// mark takes it back with matching negative margins: the gutter is the whole
/// cell, and the dot lands centred in it instead of overflowing past its
/// clipped right edge.
pub fn lead(phase: RowPhase, kit: &'static Kit) -> Cell {
    let pad = -crate::table_style(manyproxy_core::Density::Comfortable, kit).cell_pad;
    Cell::el(
        el().key("mark")
            .role("img")
            .label_static(word(phase))
            .focusable(false)
            .size(GUTTER, GUTTER)
            .ml(pad)
            .mr(pad)
            .center()
            .child(lamp(phase, kit)),
    )
}
