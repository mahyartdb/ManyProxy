//! ManyProxy's palette: the one file DESIGN.md allows to name a colour. The
//! kit derives every surface, border and text token from a three-colour
//! seed, then the signal tones are set per mode on top: the kit's own
//! success, warning and danger keep a neutral hue and one text tone, while
//! the contract gives each signal a fill hue that never moves and a text
//! tone per ground.

use rune::color::hex;
use rune::Color;
use rune_kit::{Kit, PaletteSeed, StateColors};

const DARK_SEED: (&str, &str, &str) = ("#0E1014", "#E9EBEF", "#5B8CFF");
const LIGHT_SEED: (&str, &str, &str) = ("#F4F6F9", "#171A1F", "#2F63CC");

/// The contract's panel colour: nav, band, engine bar, table heads. The kit
/// has no token for it, so the shell paints it from here.
const DARK_PANEL: &str = "#14171C";
const LIGHT_PANEL: &str = "#FFFFFF";

/// The contract's selection wash and rim: a selection is a wash and a rim,
/// never an accent fill.
const DARK_WASH: &str = "#1B2A44";
const LIGHT_WASH: &str = "#E7EFFD";
const DARK_RIM: &str = "#4A7FE0";
const LIGHT_RIM: &str = "#2F63CC";

/// The mark's tokens, per mode. A fill's hue never moves: only its text tone
/// is darkened, and only as far as its ground's contrast floor requires.
const DARK_SERVING: &str = "#3FB950";
const LIGHT_SERVING: &str = "#1A7F37";
const DARK_STOPPED: &str = "#6E7681";
const LIGHT_STOPPED: &str = "#8C959F";
const DARK_FAILED: &str = "#F85149";
const LIGHT_FAILED: &str = "#CF222E";
const DARK_ADVISORY: &str = "#D29922";
const LIGHT_ADVISORY: &str = "#9A6700";

/// The signal text tones, per mode: `[on paper, on the selection wash]`. A
/// tone that differs from the fill is that fill at the same hue, lightened
/// (dark) or darkened (light) until it clears 4.5:1 on its ground: the
/// contract's light advisory is 4.50:1 on paper and 4.21:1 on the wash.
const DARK_SERVING_TEXT: (&str, &str) = ("#3FB950", "#3FB950");
const DARK_ADVISORY_TEXT: (&str, &str) = ("#D29922", "#D29922");
const DARK_FAILED_TEXT: (&str, &str) = ("#F85149", "#FD564D");
const LIGHT_SERVING_TEXT: (&str, &str) = ("#1A7F37", "#177D35");
const LIGHT_ADVISORY_TEXT: (&str, &str) = ("#956200", "#956200");
const LIGHT_FAILED_TEXT: (&str, &str) = ("#CF222E", "#CF222E");

/// The light mode's muted ink. The kit derives it against the paper alone
/// (4.34:1 on the wash); this is the same hue a step darker, 4.5:1 on the
/// wash and 4.8:1 on paper.
const LIGHT_MUTED_INK: &str = "#696D73";

/// The focus ring: the contract's, per mode.
const DARK_FOCUS: &str = "#7AA2FF";
const LIGHT_FOCUS: &str = "#2F63CC";

/// The contract's `primary` and `on primary`: the Blue accent's primary
/// fill and the label on it, per mode. The kit's Submit variant is the
/// one primary control, so it paints these.
const DARK_ON_PRIMARY: &str = "#0B1020";
const LIGHT_ON_PRIMARY: &str = "#FFFFFF";

/// Everything the contract's colour table names that the kit's `Palette`
/// has no slot for. Read by the view; never a literal outside this file.
#[derive(Clone, Copy, Debug)]
pub struct Tones {
    pub panel: Color,
    pub wash: Color,
    pub rim: Color,
    pub serving_fill: Color,
    pub stopped_stroke: Color,
    pub failed_fill: Color,
    pub advisory_ring: Color,
    /// The signal text tones: `[on paper, on the selection wash]`.
    pub serving_text: [Color; 2],
    pub advisory_text: [Color; 2],
    pub failed_text: [Color; 2],
}

/// The tones for one mode.
pub fn tones(dark: bool) -> Tones {
    let pair = |(on_paper, on_wash): (&str, &str)| [color(on_paper), color(on_wash)];
    let (panel, wash, rim) = if dark {
        (DARK_PANEL, DARK_WASH, DARK_RIM)
    } else {
        (LIGHT_PANEL, LIGHT_WASH, LIGHT_RIM)
    };
    let (serving, stopped, failed, advisory) = if dark {
        (DARK_SERVING, DARK_STOPPED, DARK_FAILED, DARK_ADVISORY)
    } else {
        (LIGHT_SERVING, LIGHT_STOPPED, LIGHT_FAILED, LIGHT_ADVISORY)
    };
    let (serving_text, advisory_text, failed_text) = if dark {
        (DARK_SERVING_TEXT, DARK_ADVISORY_TEXT, DARK_FAILED_TEXT)
    } else {
        (LIGHT_SERVING_TEXT, LIGHT_ADVISORY_TEXT, LIGHT_FAILED_TEXT)
    };
    Tones {
        panel: color(panel),
        wash: color(wash),
        rim: color(rim),
        serving_fill: color(serving),
        stopped_stroke: color(stopped),
        failed_fill: color(failed),
        advisory_ring: color(advisory),
        serving_text: pair(serving_text),
        advisory_text: pair(advisory_text),
        failed_text: pair(failed_text),
    }
}
/// Builds the kit for a mode and sets the contract's tones on it, so every
/// kit component that reads `success`, `warning`, `danger` or the focus ring
/// paints the contract's hue with the on-paper text tone.
pub fn kit(dark: bool) -> Kit {
    let (t, seed) = (tones(dark), if dark { DARK_SEED } else { LIGHT_SEED });
    let mut kit = Kit::from_palette(PaletteSeed {
        bg: color(seed.0),
        fg: color(seed.1),
        accent: color(seed.2),
    });
    kit.c.success = state(t.serving_text[0], t.serving_fill);
    kit.c.warning = state(t.advisory_text[0], t.advisory_ring);
    kit.c.danger = state(t.failed_text[0], t.failed_fill);
    kit.c.border_focus = color(if dark { DARK_FOCUS } else { LIGHT_FOCUS });
    // The primary button: the accent's fill and the label on it.
    kit.c.bg_icon_button_contrast = kit.c.bg_accent;
    kit.c.submit_fg = color(if dark {
        DARK_ON_PRIMARY
    } else {
        LIGHT_ON_PRIMARY
    });
    kit.c.submit_icon = kit.c.submit_fg;
    if !dark {
        kit.c.text_muted = color(LIGHT_MUTED_INK);
        kit.c.icon_muted = color(LIGHT_MUTED_INK);
    }
    kit
}

fn state(fg: Color, hue: Color) -> StateColors {
    StateColors {
        bg: hue.alpha(0.12),
        border: hue.alpha(0.35),
        icon: hue,
        fg,
    }
}

pub fn serving_fill(kit: &Kit) -> Color {
    kit.c.success.icon
}

pub fn failed_fill(kit: &Kit) -> Color {
    kit.c.danger.icon
}

/// WCAG 2.x contrast ratio of `a` against `b`. `Color` is linear, so its
/// own `luminance` is the relative luminance the ratio wants.
pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (a.luminance(), b.luminance());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn color(value: &str) -> Color {
    hex(value).unwrap_or_else(|| panic!("palette constant {value:?} is not #rrggbb"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One measured tone: `(signal, mode, ground, ratio, passes)`.
    type Row = (&'static str, &'static str, &'static str, f32, bool);

    /// Every signal text tone the crate sets, on both its grounds, in both
    /// modes.
    fn measured() -> Vec<Row> {
        let mut rows = Vec::new();
        for dark in [true, false] {
            let mode = if dark { "dark" } else { "light" };
            let t = tones(dark);
            let paper = kit(dark).c.page;
            for (signal, text) in [
                ("serving", t.serving_text),
                ("advisory", t.advisory_text),
                ("failed", t.failed_text),
            ] {
                for (ground, background) in [("paper", paper), ("wash", t.wash)] {
                    let ratio = contrast(text[usize::from(ground == "wash")], background);
                    rows.push((signal, mode, ground, ratio, ratio >= 4.5));
                }
            }
            // The engine bar and the banner are panel, not paper: the failed
            // tone's on-paper variant is what they paint.
            let ratio = contrast(t.failed_text[0], t.panel);
            rows.push(("failed", mode, "panel", ratio, ratio >= 4.5));
        }
        rows
    }

    #[test]
    fn every_signal_text_tone_meets_the_floor_on_paper_wash_and_panel() {
        let rows = measured();
        for (signal, mode, ground, ratio, pass) in &rows {
            assert!(
                pass,
                "{mode} {signal} on {ground} is {ratio:.2}:1, under the 4.5:1 floor"
            );
        }
        assert_eq!(
            rows.len(),
            14,
            "three signals on two grounds, two modes, plus the failed tone on the panel"
        );
    }

    #[test]
    fn the_kit_signal_fg_is_the_on_paper_tone() {
        for dark in [true, false] {
            let kit = kit(dark);
            let t = tones(dark);
            assert_eq!(kit.c.success.fg, t.serving_text[0]);
            assert_eq!(kit.c.warning.fg, t.advisory_text[0]);
            assert_eq!(kit.c.danger.fg, t.failed_text[0]);
            assert_eq!(
                kit.c.success.icon, t.serving_fill,
                "the fill hue does not move"
            );
            assert_eq!(kit.c.danger.icon, t.failed_fill);
            assert_eq!(kit.c.warning.icon, t.advisory_ring);
            assert_eq!(kit.dark, dark);
        }
    }

    #[test]
    fn ink_muted_ink_the_rim_and_the_focus_ring_meet_the_floor() {
        for dark in [true, false] {
            let mode = if dark { "dark" } else { "light" };
            let kit = kit(dark);
            let t = tones(dark);
            let paper = kit.c.page;
            for (name, ink) in [("ink", kit.c.text_base), ("muted ink", kit.c.text_muted)] {
                for (ground, background) in [("paper", paper), ("wash", t.wash)] {
                    let ratio = contrast(ink, background);
                    assert!(ratio >= 4.5, "{mode} {name} on {ground} is {ratio:.2}:1");
                }
            }
            for (name, control, background) in [
                ("selection rim", t.rim, paper),
                ("focus ring", kit.c.border_focus, paper),
            ] {
                let ratio = contrast(control, background);
                assert!(ratio >= 3.0, "{mode} {name} on paper is {ratio:.2}:1");
            }
            // The primary's label on its fill, at rest.
            let ratio = contrast(kit.c.submit_fg, kit.c.bg_icon_button_contrast);
            assert!(
                ratio >= 4.5,
                "{mode} on primary over the accent fill is {ratio:.2}:1"
            );
        }
    }
}
