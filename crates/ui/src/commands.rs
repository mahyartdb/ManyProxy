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
use crate::{t, App};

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
            label: verb.name().to_owned(),
            detail: verb.detail(app),
            disabled: false,
        })
        .collect()
}

/// The palette: the band's button as its trigger, and while open the list
/// of every verb, the selection's first.
pub fn palette(app: &App, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    let trigger = Button::new(t!("palette.trigger"))
        .variant(ButtonVariant::Ghost)
        .expanded(app.palette.is_open())
        .help(t!("palette.help"))
        // The key is the kit's to draw and to announce, never a word in the
        // help: it comes from the verb table, as every chord does.
        .shortcut(verb_chord("palette"))
        // The kit's trigger press chains its own toggle; this pass only
        // closes the other menus the palette opens over.
        .on_press(|app: &mut App| app.dismiss_menus())
        .build(kit)
        .key("band-palette");
    let options = options(app);
    Combobox::new(PALETTE, &app.palette, &options, |app: &mut App| {
        &mut app.palette
    })
    .label(t!("palette.label"))
    .search_placeholder(t!("palette.placeholder"))
    .empty_message(t!("palette.empty"))
    .trigger(trigger)
    .width(480.0)
    .max_height(420.0)
    // Under the band's button, its right edge on the button's, as a
    // toolbar menu hangs; the kit's default start alignment ran the list
    // past the window's edge and clipped its border.
    .placement(rune_kit::Placement::BottomEnd)
    .on_choose(|app: &mut App, id: &str, tx: &mut Tx| {
        app.palette.close();
        app.run_palette_verb(id, tx);
    })
    .build(kit, layer)
}

/// The chord a verb's row in the table binds, as `Chord` spells it.
fn verb_chord(id: &str) -> &'static str {
    VERBS
        .iter()
        .find(|verb| verb.id == id)
        .map_or("", |verb| verb.chord)
}
