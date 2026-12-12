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

use crate::App;

/// One verb.
pub struct Verb {
    /// The verb's id among verbs: its palette option and its key segment.
    pub id: &'static str,
    /// What the palette and the Shortcuts section say.
    pub name: &'static str,
    /// The chord as `Chord` parses it: `mod` is Ctrl on Windows and Linux
    /// and ⌘ on macOS. Empty binds no key, and the verb is reached from the
    /// palette alone.
    pub chord: &'static str,
    /// What the verb needs, said in the palette under its name while it is
    /// not met. Empty needs nothing.
    pub needs: &'static str,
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
        name: "Start",
        chord: "f5",
        needs: "Select a config to start it.",
        selection: true,
        palette: true,
    },
    Verb {
        id: "stop",
        name: "Stop",
        chord: "shift+f5",
        needs: "Select a config to stop it.",
        selection: true,
        palette: true,
    },
    Verb {
        id: "test",
        name: "Test",
        chord: "mod+t",
        needs: "Select a config to test it.",
        selection: true,
        palette: true,
    },
    Verb {
        id: "copy-socks",
        name: "Copy SOCKS URL",
        chord: "mod+u",
        needs: "Select a config to copy its address.",
        selection: true,
        palette: true,
    },
    Verb {
        id: "copy-http",
        name: "Copy HTTP URL",
        chord: "",
        needs: "Select a config to copy its address.",
        selection: true,
        palette: true,
    },
    Verb {
        id: "copy-both",
        name: "Copy both",
        chord: "",
        needs: "Select a config to copy its addresses.",
        selection: true,
        palette: true,
    },
    Verb {
        id: "routing-preset",
        name: "Routing preset",
        chord: "",
        needs: "Select a config to give it a routing preset.",
        selection: true,
        palette: true,
    },
    Verb {
        id: "edit-endpoint",
        name: "Edit endpoint",
        chord: "mod+e",
        needs: "Select a config to edit its endpoint.",
        selection: true,
        palette: true,
    },
    Verb {
        id: "edit-config",
        name: "Edit config",
        chord: "mod+shift+e",
        needs: "Select a config to edit it.",
        selection: true,
        palette: true,
    },
    Verb {
        id: "delete",
        name: "Delete",
        chord: "delete",
        needs: "Select a config to delete it.",
        selection: true,
        palette: true,
    },
    Verb {
        id: "select-all",
        name: "Select every config",
        chord: "mod+a",
        needs: "",
        selection: false,
        // The kit's table takes the chord and offers no writer for a set of
        // many, so the palette cannot run it; the engine bar's all verbs are
        // the batch over every config.
        palette: false,
    },
    Verb {
        id: "clear-selection",
        name: "Clear the selection",
        chord: "escape",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "add",
        name: "Add a config",
        chord: "mod+n",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "import",
        name: "Import configs",
        chord: "mod+o",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "search",
        name: "Search the library",
        chord: "mod+f",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "refresh",
        name: "Refresh the scope",
        chord: "mod+r",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "stop-testing",
        name: "Stop testing",
        chord: "mod+.",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "inspector",
        name: "Show the inspector",
        chord: "mod+i",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "console",
        name: "Show the console",
        chord: "mod+`",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "console-logs",
        name: "Console: Logs",
        chord: "mod+1",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "console-connections",
        name: "Console: Connections",
        chord: "mod+2",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "console-traffic",
        name: "Console: Traffic",
        chord: "mod+3",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "nav",
        name: "Show the nav",
        chord: "mod+shift+b",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "columns",
        name: "Columns",
        chord: "",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "presets",
        name: "Routing presets",
        chord: "",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "subscriptions",
        name: "Subscriptions",
        chord: "",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "settings",
        name: "Settings",
        chord: "mod+comma",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "shortcuts",
        name: "Keyboard shortcuts",
        chord: "",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "larger-text",
        name: "Larger text",
        chord: "",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "comfortable",
        name: "Comfortable rows",
        chord: "",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "compact",
        name: "Compact rows",
        chord: "",
        needs: "",
        selection: false,
        palette: true,
    },
    Verb {
        id: "palette",
        name: "Command palette",
        chord: "mod+k",
        needs: "",
        selection: false,
        palette: false,
    },
];

impl Verb {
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
        let needs = (self.selection && app.table.selected_len() == 0).then_some(self.needs);
        match (needs, self.parsed()) {
            (Some(words), Some(chord)) => format!("{} \u{b7} {}", words, chord.label()),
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
        return Ran::NeedsSelection(verb.needs);
    }
    match verb.id {
        "start" => app.start_selection(),
        "stop" => app.stop_selection(),
        "test" => app.batch(crate::BatchVerb::Test),
        "copy-socks" => app.copy_selection(0, tx),
        "copy-http" => app.copy_selection(1, tx),
        "copy-both" => app.copy_selection(2, tx),
        "routing-preset" => app.attach_preset_to_selection(),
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
