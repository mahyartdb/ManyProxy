//! ManyProxy's palette: the one file DESIGN.md allows to name a colour. The
//! kit derives every surface, border and text token from these three seeds.

use rune::color::hex;
use rune::Color;
use rune_kit::PaletteSeed;

const DARK: (&str, &str, &str) = ("#0E1014", "#E9EBEF", "#5B8CFF");
const LIGHT: (&str, &str, &str) = ("#F4F6F9", "#171A1F", "#2F63CC");

pub fn dark() -> PaletteSeed {
    seed(DARK)
}

pub fn light() -> PaletteSeed {
    seed(LIGHT)
}

fn seed((bg, fg, accent): (&str, &str, &str)) -> PaletteSeed {
    PaletteSeed {
        bg: color(bg),
        fg: color(fg),
        accent: color(accent),
    }
}

fn color(value: &str) -> Color {
    hex(value).expect("palette constants are #rrggbb")
}
