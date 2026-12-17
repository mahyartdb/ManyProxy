//! The lever lamp: the one state language of a row. A 10pt rounded square in
//! a 20pt gutter whose shape says the phase, so hue is a third channel and
//! never the only one. Hollow is out, filled is thrown. Missing kit feature: a status shape with state
//! variants (`Glyphs` has no square or lamp).

use manyproxy_core::RowPhase;
use rune::{el, Color, El};
use rune_i18n::Key;
use rune_kit::{Cell, Kit};

use crate::palette;
use crate::tk;

/// The mark's gutter: the contract's 20pt (`DESIGN.md` §The mark), not core's
/// `RowMetrics::LEAD` (24). The 4pt this returns go to Name and Endpoint.
pub const GUTTER: f32 = 20.0;

/// The lamp's square: the contract's 10pt, not core's `RowMetrics::GLYPH`
/// (14), which would touch a 20pt gutter's edges.
pub const LAMP: f32 = 10.0;

/// The lamp's corner radius.
const RADIUS: f32 = 2.0;

/// The stroke a hollow lamp is drawn with.
const STROKE: f32 = 1.25;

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

/// The lamp's element key: the phase's English id, stable across locales.
fn lamp_key(phase: RowPhase) -> &'static str {
    match phase {
        RowPhase::Stopped => "stopped",
        RowPhase::Running => "serving",
        RowPhase::Starting => "starting",
        RowPhase::Failed => "failed",
    }
}

/// The four bars of a hollow lamp, laid over the square's edges: top,
/// bottom, left and right, in the stroke. Drawn by hand because Rune's
/// `border` drops the right edge at a fractional width (1.25pt at 2x), and
/// a "C" is not a square.
fn bars(color: Color) -> [El; 4] {
    let side = LAMP - STROKE;
    [
        el().key("bar-top")
            .w(LAMP)
            .h(STROKE)
            .absolute(0.0, 0.0)
            .fill(color)
            .a11y_hidden(),
        el().key("bar-bottom")
            .w(LAMP)
            .h(STROKE)
            .absolute(0.0, side)
            .fill(color)
            .a11y_hidden(),
        el().key("bar-left")
            .w(STROKE)
            .h(LAMP)
            .absolute(0.0, 0.0)
            .fill(color)
            .a11y_hidden(),
        el().key("bar-right")
            .w(STROKE)
            .h(LAMP)
            .absolute(side, 0.0)
            .fill(color)
            .a11y_hidden(),
    ]
}

/// The square's fill from its left edge across `fraction` of it, inside
/// the bars.
fn fill(color: Color, fraction: f32) -> El {
    let inner = LAMP - 2.0 * STROKE;
    el().key("fill")
        .w(inner * fraction)
        .h(inner)
        .absolute(STROKE, STROKE)
        .fill(color)
        .a11y_hidden()
}

/// The lamp alone: the shape that says `phase`, keyed by its state so a
/// tree dump can tell the four apart.
pub fn lamp(phase: RowPhase, kit: &'static Kit) -> El {
    let tones = palette::tones(kit.dark);
    let key = format!("lamp-{}", lamp_key(phase));
    let square = || el().size(LAMP, LAMP);
    match phase {
        // Hollow: four bars, nothing inside.
        RowPhase::Stopped => square().children(bars(tones.stopped_stroke)),
        // The thrown state is the fill itself: a plain square. No notch: at
        // 10pt it ate the corner, and a paper cut showed through on a
        // hovered or selected row.
        RowPhase::Running => square().radius(RADIUS).fill(palette::serving_fill(kit)),
        // The square hollow, its left half filled inside the bars.
        RowPhase::Starting => {
            let tone = palette::serving_fill(kit).alpha(0.6);
            square().children(bars(tone)).child(fill(tone, 0.5))
        }
        RowPhase::Failed => square()
            .radius(RADIUS)
            .fill(palette::failed_fill(kit))
            .rotate(std::f32::consts::FRAC_PI_4),
    }
    .key(key)
    .a11y_hidden()
}

/// The lead gutter's mark for `phase`: the lamp, not a button. `role("img")`
/// with the phase as its label; never focusable, never a press target.
///
/// The kit wraps every cell in `TableStyle::cell_pad` on each side and clips at
/// the cell's edge. A 20pt gutter has no room left inside that padding, so the
/// mark takes it back with matching negative margins: the gutter is the whole
/// cell, and the lamp lands centred in it instead of overflowing past its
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
