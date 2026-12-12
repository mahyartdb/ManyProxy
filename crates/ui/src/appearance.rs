//! The window's appearance: which of the two modes shows, the accent that
//! tints the kit's chrome, and the text size the kit's type resolves against.
//!
//! Belongs: the accent presets and their resting fill per mode, the label on
//! an accent fill, the text-size stops and the scaled kit. Not here: the
//! signal tones and every other colour literal ([`crate::palette`]), or the
//! Settings cards that change these (`crate::settings`).
//!
//! Health and error colours never follow the accent: they are set on the kit
//! in [`crate::palette::kit`] after the accent is read, and the contrast test
//! pins both.

use manyproxy_core::{Accent, TextSize};
use rune::{Color, TextStyle};
use rune_kit::{Kit, Type};

use crate::palette::{self, color};

/// The seven presets: `(hue, dark lightness, light lightness)`. The values
/// are the signed skin's, carried from the previous interface: at one
/// lightness for every hue a blue-violet fill is dim and a yellow-green one
/// is bright, so each accent carries its own pair. Hover and pressed step
/// away from the resting lightness and only gain contrast with the label.
///
/// Blue is the contract's own `primary` in each mode, so its fill is that
/// token and not a reconstruction of it; the other six are built at their
/// hue and lightness.
const PRESETS: [(Accent, f32, f32, f32); 7] = [
    (Accent::Blue, 0.61, 0.62, 0.48),
    (Accent::Indigo, 0.66, 0.68, 0.48),
    (Accent::Violet, 0.75, 0.66, 0.48),
    (Accent::Magenta, 0.86, 0.62, 0.45),
    (Accent::Rose, 0.95, 0.62, 0.48),
    (Accent::Teal, 0.47, 0.62, 0.28),
    (Accent::Amber, 0.10, 0.62, 0.34),
];

/// The fill's saturation per mode, as the signed skin built it.
const DARK_SATURATION: f32 = 0.62;
const LIGHT_SATURATION: f32 = 0.72;

/// How far the hovered and pressed fills step from the resting lightness:
/// toward the label, so they only gain contrast.
const HOVER_STEP: f32 = 0.06;
const PRESSED_STEP: f32 = 0.11;

/// The three states a primary fill is seen in. Only `Rest` paints: the kit
/// draws a button's hover and press from its own tokens, so the other two
/// exist for the contrast test, which measures the label on each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum FillState {
    Rest,
    Hover,
    Pressed,
}

fn preset(accent: Accent) -> (f32, f32, f32) {
    PRESETS
        .iter()
        .find(|(preset, ..)| *preset == accent)
        .map(|(_, hue, dark, light)| (*hue, *dark, *light))
        // Every accent is listed; Blue is the one a corrupt or missing
        // stored value reads as, so an unlisted accent reads as Blue too.
        .unwrap_or((0.61, 0.62, 0.48))
}

/// The label on an accent fill: the paper colour in dark, white in light.
/// Never the ink colour, and never a signal tone on its own hue's fill.
pub fn on_primary(dark: bool) -> Color {
    if dark {
        color(palette::DARK_ON_PRIMARY)
    } else {
        Color::WHITE
    }
}

/// An HSL triple as a colour: hue in turns, saturation and lightness in
/// `0..=1`. Rune has no HSL, and the signed skin's fills are written in it.
fn hsl(hue: f32, saturation: f32, lightness: f32) -> Color {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let hp = (hue * 6.0).rem_euclid(6.0);
    let x = chroma * (1.0 - (hp.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = lightness - chroma / 2.0;
    let enc = |c: f32| ((c + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    color(&format!("#{:02x}{:02x}{:02x}", enc(r), enc(g), enc(b)))
}

/// The accent's primary fill in `state`, for the mode. The one accent fill
/// on screen at rest is the primary button's.
pub fn accent_fill(accent: Accent, dark: bool) -> Color {
    accent_fill_in(accent, dark, FillState::Rest)
}

/// [`accent_fill`] at a named state.
pub fn accent_fill_in(accent: Accent, dark: bool, state: FillState) -> Color {
    let (hue, dark_l, light_l) = preset(accent);
    let (saturation, rest) = if dark {
        (DARK_SATURATION, dark_l)
    } else {
        (LIGHT_SATURATION, light_l)
    };
    // Dark fills are light on a dark ground: hover and pressed lighten. Light
    // fills are dark on a light ground: they darken.
    let step = if dark { 1.0 } else { -1.0 };
    let lightness = match state {
        FillState::Rest => rest,
        FillState::Hover => rest + step * HOVER_STEP,
        FillState::Pressed => rest + step * PRESSED_STEP,
    };
    if accent == Accent::Blue && state == FillState::Rest {
        return color(if dark {
            palette::DARK_PRIMARY
        } else {
            palette::LIGHT_PRIMARY
        });
    }
    hsl(hue, saturation, lightness)
}

/// The colour a Settings swatch paints: the accent's resting fill.
pub fn accent_swatch(accent: Accent, dark: bool) -> Color {
    accent_fill(accent, dark)
}

/// The two appearances a window shows, and `System`, which resolves to one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    /// The value the store holds.
    pub fn stored(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    /// Reads a stored value. Anything else reads as `System`: a legacy
    /// library with no row keeps the mode it shipped with, which followed
    /// nothing and was dark.
    pub fn from_stored(value: &str) -> Appearance {
        match value {
            "light" => Appearance::Light,
            "dark" => Appearance::Dark,
            _ => Appearance::System,
        }
    }

    /// The label the Settings segment shows.
    pub fn label(self) -> &'static str {
        match self {
            Appearance::System => "System",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }

    /// The mode this appearance shows: `System` follows Windows.
    pub fn dark(self, system_dark: bool) -> bool {
        match self {
            Appearance::System => system_dark,
            Appearance::Light => false,
            Appearance::Dark => true,
        }
    }
}

/// Scales the kit's type to `size`: every role's point size and line height,
/// and the metrics a component gives its own type. The roles keep their
/// relationship; only the base they resolve against moves.
pub fn scaled(mut kit: Kit, size: TextSize) -> Kit {
    let scale = size.scale();
    if scale == 1.0 {
        return kit;
    }
    let style = |style: TextStyle| TextStyle {
        size: style.size * scale,
        line_height: style.line_height * scale,
        tracking: style.tracking * scale,
        ..style
    };
    kit.ty = Type {
        ui: style(kit.ty.ui),
        ui_medium: style(kit.ty.ui_medium),
        ui_compact: style(kit.ty.ui_compact),
        small: style(kit.ty.small),
        small_medium: style(kit.ty.small_medium),
        body: style(kit.ty.body),
        body_medium: style(kit.ty.body_medium),
        text_small: style(kit.ty.text_small),
        text_small_medium: style(kit.ty.text_small_medium),
        text_xsmall: style(kit.ty.text_xsmall),
        text_xsmall_medium: style(kit.ty.text_xsmall_medium),
        mono: style(kit.ty.mono),
    };
    if let Some(area) = kit.metrics.text_area.as_mut() {
        area.style = style(area.style);
    }
    if let Some(keybind) = kit.metrics.keybind.as_mut() {
        keybind.label = style(keybind.label);
    }
    if let Some(title) = kit
        .metrics
        .dialog
        .as_mut()
        .and_then(|dialog| dialog.title.as_mut())
    {
        *title = style(*title);
    }
    kit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::contrast;
    use crate::settings::Settings;

    /// Every accent's label on its fill at rest, hovered and pressed, in both
    /// modes, clears WCAG AA; and the accent ink the kit derives (the tint
    /// on selection, switches and links) clears it on paper, on the selection
    /// wash and on the panel, where a control boundary clears 3:1.
    #[test]
    fn every_accent_keeps_its_label_legible_in_both_modes() {
        let mut failures = Vec::new();
        for dark in [true, false] {
            let mode = if dark { "dark" } else { "light" };
            let t = crate::palette::tones(dark);
            let grounds = [
                ("paper", crate::palette::kit(dark, Accent::Blue).c.page),
                ("wash", t.wash),
                ("panel", t.panel),
            ];
            for accent in Accent::ALL {
                let kit = crate::palette::kit(dark, accent);
                for (state, fill_state) in [
                    ("rest", FillState::Rest),
                    ("hovered", FillState::Hover),
                    ("pressed", FillState::Pressed),
                ] {
                    let fill = accent_fill_in(accent, dark, fill_state);
                    let ratio = contrast(on_primary(dark), fill);
                    if ratio < 4.5 {
                        failures.push(format!(
                            "{accent:?} in {mode}: the label on the {state} fill is {ratio:.2}:1"
                        ));
                    }
                }
                // The resting fill is the kit's accent: the primary button
                // paints `bg_icon_button_contrast`, set to it in the palette.
                assert_eq!(kit.c.bg_icon_button_contrast, accent_fill(accent, dark));
                assert_eq!(kit.c.bg_accent, accent_fill(accent, dark));
                // The kit's accent-bearing tokens on each ground. Text needs
                // 4.5:1; a control's own boundary (the switch track, the
                // focus ring) needs 3:1.
                for (name, ink, floor) in [
                    ("accent ink", kit.c.text_accent, 4.5),
                    ("accent icon", kit.c.icon_accent, 3.0),
                    ("primary fill", kit.c.bg_accent, 3.0),
                ] {
                    for (ground, background) in grounds {
                        let ratio = contrast(ink, background);
                        if ratio < floor {
                            failures.push(format!(
                                "{accent:?} in {mode}: {name} on {ground} is {ratio:.2}:1"
                            ));
                        }
                    }
                }
                assert_eq!(
                    (kit.c.success.icon, kit.c.danger.icon, kit.c.warning.icon),
                    (t.serving_fill, t.failed_fill, t.advisory_ring),
                    "{accent:?} in {mode}: signal hues never follow the accent"
                );
                assert_eq!(kit.c.success.fg, t.serving_text[0]);
                assert_eq!(kit.c.danger.fg, t.failed_text[0]);
                assert_eq!(kit.c.warning.fg, t.advisory_text[0]);
            }
        }
        assert!(
            failures.is_empty(),
            "below the contrast floor: {}",
            failures.join("; ")
        );
    }

    #[test]
    fn blue_is_the_signed_skin_and_the_default() {
        assert_eq!(Accent::default(), Accent::Blue);
        // Blue's fill is the palette's `primary` token itself, not a
        // reconstruction: the token's own value is pinned beside it, in
        // `palette.rs`.
        assert_eq!(
            accent_fill(Accent::Blue, true),
            color(palette::DARK_PRIMARY)
        );
        assert_eq!(
            accent_fill(Accent::Blue, false),
            color(palette::LIGHT_PRIMARY)
        );
    }

    #[test]
    fn system_follows_windows_and_an_unknown_value_reads_as_system() {
        assert!(Appearance::System.dark(true));
        assert!(!Appearance::System.dark(false));
        assert!(
            Appearance::Dark.dark(false),
            "Dark is dark whatever Windows says"
        );
        assert!(!Appearance::Light.dark(true), "and Light is light");
        // A stored value this build does not know, or none, is System, and a
        // library with no row shows Dark: the mode every library shipped with.
        assert_eq!(Appearance::from_stored("bogus"), Appearance::System);
        assert_eq!(Appearance::from_stored(""), Appearance::System);
        assert_eq!(Settings::default().appearance, Appearance::Dark);
        for appearance in Appearance::ALL {
            assert_eq!(Appearance::from_stored(appearance.stored()), appearance);
        }
    }

    #[test]
    fn a_scaled_kit_scales_every_role_and_keeps_the_relationship() {
        let kit = crate::palette::kit(true, Accent::Blue);
        let big = scaled(kit.clone(), TextSize::from_percent(150));
        for (name, before, after) in [
            ("ui", kit.ty.ui, big.ty.ui),
            ("small", kit.ty.small, big.ty.small),
            ("mono", kit.ty.mono, big.ty.mono),
            ("body", kit.ty.body, big.ty.body),
        ] {
            assert_eq!(after.size, before.size * 1.5, "{name} scales");
            assert_eq!(
                after.line_height,
                before.line_height * 1.5,
                "{name}'s line scales"
            );
            assert_eq!((after.weight, after.family), (before.weight, before.family));
        }
        assert_eq!(
            big.ty.ui_medium.size, big.ty.ui.size,
            "medium stays ui's size"
        );
        assert_eq!(
            scaled(kit.clone(), TextSize::DEFAULT).ty.ui,
            kit.ty.ui,
            "100% is the kit itself"
        );
        assert_eq!(big.c.page, kit.c.page, "colours do not scale");
    }
}
