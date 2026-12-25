//! ManyProxy's palette: the one file DESIGN.md allows to name a colour. The
//! kit derives every surface, border and text token from a three-colour
//! seed, then the signal tones are set per mode on top: the kit's own
//! success, warning and danger keep a neutral hue and one text tone, while
//! the contract gives each signal a fill hue that never moves and a text
//! tone per ground.
//!
//! The seed's accent is the user's: [`kit`] takes an [`Accent`], and every
//! accent-bearing token the kit derives (the primary fill, the accent ink,
//! the switch track, the focus ring unless set here) follows it. Health and
//! error colours never do: they are set here, per mode, after the kit.

use manyproxy_core::{Accent, RowPhase};
use rune::color::{hex, srgb_encode};
use rune::{Anim, Color, Curve, Easing, Spring};
use rune_kit::{Kit, PaletteSeed, StateColors};

pub use crate::appearance::{accent_fill, on_primary};

const DARK_SEED: (&str, &str) = ("#0E1014", "#E9EBEF");
const LIGHT_SEED: (&str, &str) = ("#F4F6F9", "#171A1F");

/// The contract's panel colour: nav, band, engine bar, table heads. The kit
/// has no token for it, so the shell paints it from here.
const DARK_PANEL: &str = "#14171C";
const LIGHT_PANEL: &str = "#FFFFFF";

/// The contract's hairline and row divider: the kit's `border_base`/`border_weak` are
/// alpha fills that brighten past the contract over a panel, so the two lines take the
/// table's exact values.
const DARK_HAIRLINE: &str = "#262B33";
const LIGHT_HAIRLINE: &str = "#DCE1E8";
const DARK_DIVIDER: &str = "#1C2026";
const LIGHT_DIVIDER: &str = "#E8ECF1";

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
/// The hollow mark's light stroke: the contract's grey darkened just past
/// the 3:1 floor on the paper (the tokenised value was 2.81:1).
const LIGHT_STOPPED: &str = "#7A8590";
const DARK_FAILED: &str = "#F85149";
const LIGHT_FAILED: &str = "#CF222E";
const DARK_ADVISORY: &str = "#D29922";
const LIGHT_ADVISORY: &str = "#9A6700";

/// The signal text tones, per mode: `[on paper, on the selection wash]`. A
/// tone that differs from the fill is that fill at the same hue, lightened
/// (dark) or darkened (light) until it clears 4.5:1 on its ground. The
/// contract's light advisory fill is 4.50:1 on paper and 4.21:1 on the wash,
/// short of the floor on the wash; its text tone `#956200` measures 4.82:1
/// on paper and 4.51:1 on the wash.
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

/// The focus ring: the contract's, per mode. It is chrome the user reads
/// keyboard focus by, so it never follows the accent. In light it is the
/// contract's primary, the same value.
const DARK_FOCUS: &str = "#7AA2FF";

/// The contract's `primary`: the Blue accent's resting fill, per mode, and
/// the label on it in dark. The accent presets read these as the one accent
/// whose fill is a token and not a reconstruction (`appearance.rs`).
pub(crate) const DARK_PRIMARY: &str = "#5B8CFF";
pub(crate) const LIGHT_PRIMARY: &str = "#2F63CC";
pub(crate) const DARK_ON_PRIMARY: &str = "#0B1020";

/// Everything the contract's colour table names that the kit's `Palette`
/// has no slot for. Read by the view; never a literal outside this file.
#[derive(Clone, Copy, Debug)]
pub struct Tones {
    pub panel: Color,
    pub hairline: Color,
    pub divider: Color,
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
    /// The failed text tone for the one surface that is the failed hue's own
    /// tint over the paper (the refused-write banner): the on-paper tone
    /// steps toward the ink until it clears the floor on that darker ground.
    pub failed_text_on_tint: Color,
}

/// The tones for one mode.
pub fn tones(dark: bool) -> Tones {
    let pair = |(on_paper, on_wash): (&str, &str)| [color(on_paper), color(on_wash)];
    let (panel, hairline, divider, wash, rim) = if dark {
        (DARK_PANEL, DARK_HAIRLINE, DARK_DIVIDER, DARK_WASH, DARK_RIM)
    } else {
        (
            LIGHT_PANEL,
            LIGHT_HAIRLINE,
            LIGHT_DIVIDER,
            LIGHT_WASH,
            LIGHT_RIM,
        )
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
        hairline: color(hairline),
        divider: color(divider),
        wash: color(wash),
        rim: color(rim),
        serving_fill: color(serving),
        stopped_stroke: color(stopped),
        failed_fill: color(failed),
        advisory_ring: color(advisory),
        serving_text: pair(serving_text),
        advisory_text: pair(advisory_text),
        failed_text: pair(failed_text),
        failed_text_on_tint: {
            let (paper, ink) = if dark { DARK_SEED } else { LIGHT_SEED };
            legible_on(
                color(failed_text.0),
                color(ink),
                color(paper).mix(color(failed), 0.12),
                4.5,
            )
        },
    }
}

/// The kit's seed for a mode and an accent: the paper and ink never move,
/// the accent is the preset's primary fill.
fn seed(dark: bool, accent: Accent) -> PaletteSeed {
    let (paper, ink) = if dark { DARK_SEED } else { LIGHT_SEED };
    PaletteSeed {
        bg: color(paper),
        fg: color(ink),
        accent: accent_fill(accent, dark),
    }
}

/// Builds the kit for a mode and an accent and sets the contract's tones on
/// it, so every kit component that reads `success`, `warning`, `danger` or
/// the focus ring paints the contract's hue with the on-paper text tone.
pub fn kit(dark: bool, accent: Accent) -> Kit {
    let t = tones(dark);
    let mut kit = Kit::from_palette(seed(dark, accent));
    // The shell's popovers and chrome bands take the contract's panel edge
    // and row divider, not the kit's alpha borders that brighten over a panel.
    kit.c.border_base = t.hairline;
    kit.c.border_weak = t.divider;
    kit.c.success = state(t.serving_text[0], t.serving_fill);
    kit.c.warning = state(t.advisory_text[0], t.advisory_ring);
    kit.c.danger = state(t.failed_text[0], t.failed_fill);
    kit.c.pressed = t.wash;
    kit.c.border_focus = color(if dark { DARK_FOCUS } else { LIGHT_PRIMARY });
    // The primary button: the accent's fill and the label on it.
    kit.c.bg_icon_button_contrast = kit.c.bg_accent;
    kit.c.submit_fg = on_primary(dark);
    kit.c.submit_icon = kit.c.submit_fg;
    // The accent ink tints selected text, switches and links on every ground,
    // and the kit solves it against the paper alone. Where it is under the
    // floor on the selection wash, the darkest the contract allows, it takes
    // the ink in small steps until it clears: the same hue, as far toward the
    // text colour as that ground needs and no further.
    let wash = t.wash;
    kit.c.text_accent = legible_on(kit.c.text_accent, kit.c.text_base, wash, 4.5);
    kit.c.icon_accent = legible_on(kit.c.icon_accent, kit.c.text_base, wash, 3.0);
    if !dark {
        kit.c.text_muted = color(LIGHT_MUTED_INK);
        kit.c.icon_muted = color(LIGHT_MUTED_INK);
    }
    // Snappy motion: controls and overlays land in about 0.14-0.16 s, the
    // disclosure spring stays short, and presses release on a tween instead
    // of the kit's slower default spring.
    kit.motion = kit
        .motion
        .hover_motion(Anim::INSTANT, Curve::tween(0.1, Easing::EASE_OUT))
        .press_motion(
            Curve::tween(0.06, Easing::EASE_OUT),
            Curve::tween(0.14, Easing::EASE_OUT),
        );
    kit.motion.control = Spring::new(0.14, 0.0);
    kit.motion.overlay = Spring::new(0.16, 0.0);
    kit.motion.disclosure = rune::tok::motion::SNAP;
    kit
}

/// `ink` as it must read on `ground`: itself when it already clears `floor`,
/// else `ink` mixed toward `toward` by the first of 24 equal steps that
/// does. A colour already past the floor is returned unchanged.
fn legible_on(ink: Color, toward: Color, ground: Color, floor: f32) -> Color {
    if contrast(ink, ground) >= floor {
        return ink;
    }
    (1..=24)
        .map(|step| ink.mix(toward, step as f32 / 24.0))
        .find(|mixed| contrast(*mixed, ground) >= floor)
        .unwrap_or(toward)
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

/// The tray icon's side, in pixels: 32, so Windows scales the notification
/// area's 16px draw down from a smooth double-resolution source instead of
/// up from a blurry one.
pub const TRAY_ICON_SIZE: u32 = 32;

/// The tray icon, as the row's mark drawn large on a transparent ground, so
/// the product has one state language. The square stands in the middle two
/// thirds of the icon, clear of the tray's own highlight: serving is the
/// filled square, stopped the hollow one (a ring of the same 1.25-per-10
/// stroke), failed the diamond, and starting the square with its left half
/// filled. Straight RGBA rows, as `rune::TrayIcon` takes them. Everything
/// below scales with `TRAY_ICON_SIZE`, so the 32px render is the same mark
/// at double resolution.
pub fn tray_icon(dark: bool, phase: RowPhase) -> Vec<u8> {
    let t = tones(dark);
    let side = TRAY_ICON_SIZE;
    let margin = side as f32 / 4.0;
    let square = side as f32 - 2.0 * margin;
    let stroke = square * (1.25 / 10.0);
    let (fill, shape) = match phase {
        RowPhase::Stopped => (t.stopped_stroke, Shape::Hollow),
        RowPhase::Running => (t.serving_fill, Shape::Full),
        RowPhase::Starting => (t.serving_fill, Shape::Half),
        RowPhase::Failed => (t.failed_fill, Shape::Diamond),
    };
    let channel = |c: f32| (srgb_encode(c.clamp(0.0, 1.0)) * 255.0).round() as u8;
    let mut rgba = vec![0u8; (side * side * 4) as usize];
    for y in 0..side {
        for x in 0..side {
            // The pixel's centre, measured from the square's centre.
            let (px, py) = (
                x as f32 + 0.5 - side as f32 / 2.0,
                y as f32 + 0.5 - side as f32 / 2.0,
            );
            let (px, py) = if shape == Shape::Diamond {
                // The square turned 45 degrees: measure in its own axes.
                (
                    (px + py) * std::f32::consts::FRAC_1_SQRT_2,
                    (py - px) * std::f32::consts::FRAC_1_SQRT_2,
                )
            } else {
                (px, py)
            };
            let half = square / 2.0;
            let inside_square = px.abs() <= half && py.abs() <= half;
            let lit = match shape {
                Shape::Hollow | Shape::Half => {
                    inside_square
                        && (px.abs() >= half - stroke
                            || py.abs() >= half - stroke
                            || (shape == Shape::Half && px <= 0.0))
                }
                Shape::Full | Shape::Diamond => inside_square,
            };
            if !lit {
                continue;
            }
            let at = ((y * side + x) * 4) as usize;
            rgba[at..at + 4].copy_from_slice(&[
                channel(fill.r),
                channel(fill.g),
                channel(fill.b),
                255,
            ]);
        }
    }
    rgba
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Hollow,
    Half,
    Full,
    Diamond,
}

/// WCAG 2.x contrast ratio of `a` against `b`. `Color` is linear, so its
/// own `luminance` is the relative luminance the ratio wants.
pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (a.luminance(), b.luminance());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub(crate) fn color(value: &str) -> Color {
    hex(value).unwrap_or_else(|| panic!("palette constant {value:?} is not #rrggbb"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use manyproxy_core::Accent;

    /// One measured tone: `(signal, mode, ground, ratio, passes)`.
    type Row = (&'static str, &'static str, &'static str, f32, bool);

    /// Every signal text tone the crate sets, on both its grounds, in both
    /// modes.
    fn measured() -> Vec<Row> {
        let mut rows = Vec::new();
        for dark in [true, false] {
            let mode = if dark { "dark" } else { "light" };
            let t = tones(dark);
            let paper = kit(dark, Accent::Blue).c.page;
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
            // The shell's refused-write banner is the failed hue's tint over
            // the paper, the kit's `danger.bg` (the hue at 12%), and its text
            // is the tone derived for that ground.
            let tint = paper.mix(t.failed_fill, 0.12);
            let ratio = contrast(t.failed_text_on_tint, tint);
            rows.push(("failed", mode, "danger tint", ratio, ratio >= 4.5));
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
            16,
            "three signals on two grounds, two modes, plus the failed tone on the panel and on its tint"
        );
    }

    #[test]
    fn the_kit_signal_fg_is_the_on_paper_tone() {
        for dark in [true, false] {
            let t = tones(dark);
            for accent in Accent::ALL {
                let kit = kit(dark, accent);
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
    }

    #[test]
    fn ink_muted_ink_the_rim_and_the_focus_ring_meet_the_floor() {
        for dark in [true, false] {
            let mode = if dark { "dark" } else { "light" };
            let kit = kit(dark, Accent::Blue);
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

    #[test]
    fn the_stopped_stroke_meets_the_3_to_1_floor_on_paper_in_both_modes() {
        for dark in [true, false] {
            let mode = if dark { "dark" } else { "light" };
            let t = tones(dark);
            let paper = kit(dark, Accent::Blue).c.page;
            // The stopped mark is a ring in this tone, on the row's ground:
            // the paper at rest and the selection wash under a selected row.
            for (ground, background) in [("paper", paper), ("wash", t.wash)] {
                let ratio = contrast(t.stopped_stroke, background);
                assert!(
                    ratio >= 3.0,
                    "{mode} stopped stroke on {ground} is {ratio:.2}:1, under the 3:1 floor"
                );
            }
        }
    }

    /// The contract's `primary` and `on primary`, to the value: the one
    /// accent fill that is a token and not a reconstruction is pinned here,
    /// where the token lives. The light focus ring is the same value.
    #[test]
    fn the_primary_tokens_are_the_contracts() {
        assert_eq!(color(DARK_PRIMARY), color("#5B8CFF"));
        assert_eq!(color(LIGHT_PRIMARY), color("#2F63CC"));
        assert_eq!(color(DARK_ON_PRIMARY), color("#0B1020"));
        assert_eq!(
            kit(false, Accent::Blue).c.border_focus,
            color(LIGHT_PRIMARY)
        );
    }
}
