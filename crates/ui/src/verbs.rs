//! The verbs: every thing the keyboard does, in one table.
//!
//! `VERBS` is the one table. It drives the command palette (every verb is
//! listed, the selection's first), the Shortcuts section of Settings (every
//! verb beside its key), and the completeness test (a chord and its click
//! path reach the same state). No shortcut is written by hand anywhere: a
//! chord string here is parsed once and the kit draws it.
//!
//! Belongs: the table, the chord each verb names, and how a verb runs. Not
//! here: the palette's element tree (`crate::commands`) or a verb's own
//! effect (each is a method on `App`, beside the surface that owns it).

use rune::{Chord, KeyEvent, KeyPlatform};

use crate::{tf, tk, App};

/// One verb.
pub struct Verb {
    /// The verb's id among verbs: its palette option and its key segment.
    pub id: &'static str,
    /// What the palette and the Shortcuts section say. A catalogue key,
    /// resolved when it is read: the table is a const, built before any
    /// locale is known.
    pub name: rune_i18n::Key,
    /// The chord as `Chord` parses it: `mod` is Ctrl on Windows and Linux
    /// and ⌘ on macOS. Empty binds no key, and the verb is reached from the
    /// palette alone.
    pub chord: &'static str,
    /// What the verb needs, said in the palette under its name while it is
    /// not met. Empty needs nothing. A catalogue key, as `name` is.
    pub needs: rune_i18n::Key,
    /// The verb acts on the selection: the palette lists it first, and it
    /// says what it needs while nothing is selected.
    pub selection: bool,
    /// The palette lists it. A chord the table owns and the palette does not
    /// offer (Ctrl+A: the kit's table takes it, and the engine bar's all
    /// verbs are the batch over every config) is false, and the completeness
    /// test counts it on the other side.
    pub palette: bool,
}

/// The table, in the order the Shortcuts section lists it: the row verbs,
/// then the library's, then the window's.
pub const VERBS: &[Verb] = &[
    Verb {
        id: "start",
        name: tk!("verb.start.name"),
        chord: "f5",
        needs: tk!("verb.start.needs"),
        selection: true,
        palette: true,
    },
    Verb {
        id: "stop",
        name: tk!("verb.stop.name"),
        chord: "shift+f5",
        needs: tk!("verb.stop.needs"),
        selection: true,
        palette: true,
    },
    Verb {
        id: "test",
        name: tk!("verb.test.name"),
        chord: "mod+t",
        needs: tk!("verb.test.needs"),
        selection: true,
        palette: true,
    },
    Verb {
        id: "copy-socks",
        name: tk!("verb.copy-socks.name"),
        chord: "mod+u",
        needs: tk!("verb.copy-socks.needs"),
        selection: true,
        palette: true,
    },
    Verb {
        id: "copy-http",
        name: tk!("verb.copy-http.name"),
        chord: "",
        needs: tk!("verb.copy-http.needs"),
        selection: true,
        palette: true,
    },
    Verb {
        id: "copy-both",
        name: tk!("verb.copy-both.name"),
        chord: "",
        needs: tk!("verb.copy-both.needs"),
        selection: true,
        palette: true,
    },
    Verb {
        id: "routing-preset",
        name: tk!("verb.routing-preset.name"),
        chord: "",
        needs: tk!("verb.routing-preset.needs"),
        selection: true,
        palette: true,
    },
    Verb {
        id: "move-to-group",
        name: tk!("verb.move-to-group.name"),
        chord: "",
        needs: tk!("verb.move-to-group.needs"),
        selection: true,
        palette: true,
    },
    Verb {
        id: "edit-endpoint",
        name: tk!("verb.edit-endpoint.name"),
        chord: "mod+e",
        needs: tk!("verb.edit-endpoint.needs"),
        selection: true,
        palette: true,
    },
    Verb {
        id: "edit-config",
        name: tk!("verb.edit-config.name"),
        chord: "mod+shift+e",
        needs: tk!("verb.edit-config.needs"),
        selection: true,
        palette: true,
    },
    Verb {
        id: "delete",
        name: tk!("verb.delete.name"),
        chord: "delete",
        needs: tk!("verb.delete.needs"),
        selection: true,
        palette: true,
    },
    Verb {
        id: "select-all",
        name: tk!("verb.select-all.name"),
        chord: "mod+a",
        needs: tk!("verb.select-all.needs"),
        selection: false,
        // The kit's table takes the chord and offers no writer for a set of
        // many, so the palette cannot run it; the engine bar's all verbs are
        // the batch over every config.
        palette: false,
    },
    Verb {
        id: "clear-selection",
        name: tk!("verb.clear-selection.name"),
        chord: "escape",
        needs: tk!("verb.clear-selection.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "add",
        name: tk!("verb.add.name"),
        chord: "mod+n",
        needs: tk!("verb.add.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "import",
        name: tk!("verb.import.name"),
        chord: "mod+o",
        needs: tk!("verb.import.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "search",
        name: tk!("verb.search.name"),
        chord: "mod+f",
        needs: tk!("verb.search.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "refresh",
        name: tk!("verb.refresh.name"),
        chord: "mod+r",
        needs: tk!("verb.refresh.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "stop-testing",
        name: tk!("verb.stop-testing.name"),
        chord: "mod+.",
        needs: tk!("verb.stop-testing.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "inspector",
        name: tk!("verb.inspector.name"),
        chord: "mod+i",
        needs: tk!("verb.inspector.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "console",
        name: tk!("verb.console.name"),
        chord: "mod+`",
        needs: tk!("verb.console.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "console-logs",
        name: tk!("verb.console-logs.name"),
        chord: "mod+1",
        needs: tk!("verb.console-logs.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "console-connections",
        name: tk!("verb.console-connections.name"),
        chord: "mod+2",
        needs: tk!("verb.console-connections.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "console-traffic",
        name: tk!("verb.console-traffic.name"),
        chord: "mod+3",
        needs: tk!("verb.console-traffic.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "nav",
        name: tk!("verb.nav.name"),
        chord: "mod+shift+b",
        needs: tk!("verb.nav.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "columns",
        name: tk!("verb.columns.name"),
        chord: "",
        needs: tk!("verb.columns.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "presets",
        name: tk!("verb.presets.name"),
        chord: "",
        needs: tk!("verb.presets.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "subscriptions",
        name: tk!("verb.subscriptions.name"),
        chord: "",
        needs: tk!("verb.subscriptions.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "settings",
        name: tk!("verb.settings.name"),
        chord: "mod+comma",
        needs: tk!("verb.settings.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "shortcuts",
        name: tk!("verb.shortcuts.name"),
        chord: "",
        needs: tk!("verb.shortcuts.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "larger-text",
        name: tk!("verb.larger-text.name"),
        chord: "",
        needs: tk!("verb.larger-text.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "comfortable",
        name: tk!("verb.comfortable.name"),
        chord: "",
        needs: tk!("verb.comfortable.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "compact",
        name: tk!("verb.compact.name"),
        chord: "",
        needs: tk!("verb.compact.needs"),
        selection: false,
        palette: true,
    },
    Verb {
        id: "palette",
        name: tk!("verb.palette.name"),
        chord: "mod+k",
        needs: tk!("verb.palette.needs"),
        selection: false,
        palette: false,
    },
];

impl Verb {
    /// The verb's name, in the current locale.
    pub fn name(&self) -> &'static str {
        crate::i18n::text(self.name)
    }

    /// What it needs, in the current locale. Empty needs nothing.
    pub fn needs(&self) -> &'static str {
        crate::i18n::text(self.needs)
    }

    /// The chord, parsed. Every chord in the table parses, or the row binds
    /// nothing while the Shortcuts section shows it; the completeness test
    /// refuses that.
    pub fn parsed(&self) -> Option<Chord> {
        if self.chord.is_empty() {
            return None;
        }
        self.chord.parse::<Chord>().ok()
    }

    /// The key as the kit's `Keybind` chip draws it: one label per key,
    /// modifiers first. Empty for a verb with no chord.
    pub fn keycaps(&self) -> Vec<String> {
        self.parsed()
            .map(|chord| chord.keycaps_on(KeyPlatform::current()))
            .unwrap_or_default()
    }

    /// The key as a menu or a tooltip shows it ("Ctrl+Shift+E"), empty for a
    /// verb with no chord.
    pub fn label(&self) -> String {
        self.parsed().map(|chord| chord.label()).unwrap_or_default()
    }

    /// Whether `ev` is this verb's chord.
    pub fn matches(&self, ev: &KeyEvent) -> bool {
        self.parsed().is_some_and(|chord| chord.matches(ev))
    }

    /// The palette's second line for this verb: what it needs while that is
    /// not met, and its key. A verb that needs a selection is never
    /// disabled; it says so here, and chosen with nothing selected the
    /// status line names the next step.
    pub fn detail(&self, app: &App) -> String {
        let needs = (self.selection && app.table.selected_len() == 0).then_some(self.needs());
        match (needs, self.parsed()) {
            (Some(words), Some(chord)) => {
                tf!("verb.detail.needs-key", needs = words, key = chord.label())
            }
            (Some(words), None) => words.to_owned(),
            (None, Some(chord)) => chord.label(),
            (None, None) => String::new(),
        }
    }
}

/// The verb a key event is, if the table binds one. Checked in table order,
/// so where two chords share a key the one with more modifiers comes first
/// (`Shift+F5` before `F5`).
pub fn verb_for(ev: &KeyEvent) -> Option<&'static Verb> {
    VERBS.iter().find(|verb| verb.matches(ev))
}

/// What running a verb found, for the status line.
pub enum Ran {
    /// It ran.
    Done,
    /// It needs a selection and there is none: the status line names the
    /// next step.
    NeedsSelection(&'static str),
}

/// Runs `verb`. The palette row and the chord both land here, so a verb does
/// the same thing however it was reached.
pub fn run(app: &mut App, verb: &Verb, tx: &mut rune::Tx) -> Ran {
    if verb.selection && app.table.selected_len() == 0 {
        return Ran::NeedsSelection(verb.needs());
    }
    match verb.id {
        "start" => app.start_selection(),
        "stop" => app.stop_selection(),
        "test" => app.batch(crate::BatchVerb::Test),
        "copy-socks" => app.copy_selection(0, tx),
        "copy-http" => app.copy_selection(1, tx),
        "copy-both" => app.copy_selection(2, tx),
        "routing-preset" => app.attach_preset_to_selection(),
        "move-to-group" => app.move_selection_to_group(),
        "edit-endpoint" => app.open_editor(crate::EditorKind::Endpoint, tx),
        "edit-config" => app.open_editor(crate::EditorKind::Config, tx),
        "delete" => app.confirm_delete(),
        "clear-selection" => app.clear_selection(),
        "add" => app.open_editor_for_new(crate::EditorKind::Config, tx),
        "import" => app.browse_for_import(tx),
        "search" => tx.focus("filter-search", true),
        "refresh" => app.refresh_scope(),
        "stop-testing" => app.stop_testing(),
        "inspector" => app.inspector.toggle(),
        "console" => app.toggle_console(tx),
        "console-logs" => app.select_console_tab(0),
        "console-connections" => app.select_console_tab(1),
        "console-traffic" => app.select_console_tab(2),
        "nav" => app.nav_pane.toggle(),
        "columns" => app.sheet = true,
        "presets" => app.open_presets(tx),
        "subscriptions" => app.open_subscriptions(None, tx),
        "settings" => app.open_settings(crate::settings::Section::Appearance, "appearance", tx),
        "shortcuts" => app.open_settings_section(crate::settings::Section::Shortcuts, tx),
        "larger-text" => app.toggle_large_text(),
        "comfortable" => app.set_density_setting(manyproxy_core::Density::Comfortable),
        "compact" => app.set_density_setting(manyproxy_core::Density::Compact),
        "palette" => app.toggle_palette(),
        // A row added to the table without an arm here would bind a key
        // and list a palette row that do nothing and say they ran.
        other => {
            debug_assert!(
                !VERBS.iter().any(|verb| verb.id == other && verb.palette),
                "verb {other} is in the table and has no arm in run"
            );
        }
    }
    Ran::Done
}
