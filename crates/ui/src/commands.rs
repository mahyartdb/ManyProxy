//! The command palette: `Ctrl+K` opens the kit's `Combobox` listing every
//! verb, and choosing one runs it.
//!
//! The palette is a `Combobox` and not a `PopupList`: the list takes no focus
//! and leaves its keys to the app, while the combobox has the whole contract
//! built in, looping arrows, IME-safe Enter, Escape and subsequence ranking.
//! It is modal while open, and it opens over no dialog.
//!
//! Belongs: the palette's element tree, its options and what choosing one
//! does. Not here: the verbs themselves ([`crate::verbs`]) or the band's
//! button (`crate::shell`).

use rune::{El, Tx};
use rune_kit::{Button, ButtonVariant, Combobox, ComboboxOption, Kit};

use crate::verbs::VERBS;
use crate::App;

/// The palette's key: its trigger, scrim and content hang off it.
pub const PALETTE: &str = "palette";

/// The palette's options, in the order the palette lists them: every verb
/// the table gives the palette, the selection's first while something is
/// selected. Pure, so the completeness test can read the whole list: the
/// combobox builds only the rows its window shows.
pub fn options(app: &App) -> Vec<ComboboxOption> {
    let has_selection = app.table.selected_len() > 0;
    // The selection's verbs come first while something is selected; with
    // nothing selected they keep the table's order and say what they need.
    let mut verbs: Vec<&crate::verbs::Verb> = VERBS.iter().filter(|verb| verb.palette).collect();
    if has_selection {
        verbs.sort_by_key(|verb| !verb.selection);
    }
    verbs
        .iter()
        .map(|verb| ComboboxOption {
            id: verb.id.to_owned(),
            label: verb.name.to_owned(),
            detail: verb.detail(app),
            disabled: false,
        })
        .collect()
}

/// The palette: the band's button as its trigger, and while open the list
/// of every verb, the selection's first.
pub fn palette(app: &App, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    let trigger = Button::new("Palette")
        .variant(ButtonVariant::Ghost)
        .expanded(app.palette.is_open())
        .help(format!("Run a command ({})", palette_chord()))
        .on_press(|app: &mut App| app.toggle_palette())
        .build(kit)
        .key("band-palette");
    let options = options(app);
    Combobox::new(PALETTE, &app.palette, &options, |app: &mut App| {
        &mut app.palette
    })
    .label("Command palette")
    .search_placeholder("Run a command")
    .empty_message("No command matches.")
    .trigger(trigger)
    .width(480.0)
    .max_height(420.0)
    .on_choose(|app: &mut App, id: &str, tx: &mut Tx| {
        app.palette.close();
        app.run_palette_verb(id, tx);
    })
    .build(kit, layer)
}

/// The palette's chord as the band's tooltip shows it.
fn palette_chord() -> String {
    VERBS
        .iter()
        .find(|verb| verb.id == "palette")
        .map(|verb| verb.label())
        .unwrap_or_default()
}
