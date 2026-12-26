//! Settings, the shortcuts list and the command palette: one page of cards
//! that each say why, one verb table behind the list and the palette, and
//! the stored settings reached through the worker.
//!
//! The old interface kept its settings tests in `src/app/settings.rs`,
//! `src/appearance.rs` and `tests/`' dialogs and library binaries; those
//! names are re-earned here, each on the tree and on what the store holds.
//! The appearance tests proper (the accent fills, the contrast floor) are
//! in `appearance.rs` and `palette.rs`, beside the code they pin.

use std::sync::mpsc;

use manyproxy_core::{Secret, Store, TextSize};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::*;
use dialog_tests::{built, element, texts_under};
use settings::{effective_close_action, effective_test_url, normalize_test_url};

/// The store's own version string, as the footer must read it.
const VERSION: &str = manyproxy_core::APP_VERSION;

/// A runtime over `size` on `dark`, with the window's own hooks, after its
/// first frame.
fn runtime_at(size: (f32, f32), dark: bool) -> Runtime<App> {
    let (jobs, _queue) = mpsc::channel();
    let mut rt = Runtime::new(
        App::new(jobs),
        view,
        size,
        Env {
            system_dark: dark,
            scale: 2.0,
        },
    );
    rt.on_key = Some(on_key);
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt
}

/// A harness over `store`, loaded, with Settings open on `section`.
fn settings(store: Store, section: settings::Section) -> Harness {
    let mut h = Harness::new(store);
    h.load();
    h.rt.update(|app, tx| app.open_settings(section, "appearance", tx));
    h.frame();
    settle(&mut h.rt, 30);
    h
}

/// A library of three loopback rows in one group: the smallest library
/// with a selection to act on, and no LAN bind for a start to ask about.
fn library() -> Store {
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    for (name, port) in [("Alpha", "10801"), ("Beta", "10802"), ("Gamma", "10803")] {
        store
            .add(manyproxy_core::NewConfig {
                name: name.to_owned(),
                protocol: "shadowsocks".to_owned(),
                params: Secret::new(crate::tests::SS_PARAMS),
                group: "work".to_owned(),
                bind_ip: "127.0.0.1".to_owned(),
                port: port.to_owned(),
            })
            .expect("the row adds");
    }
    store
}

/// Every card on screen, as the tree builds it: the `group` keyed
/// `settings-<id>` for an id in the table of cards. A section, the page and
/// its scroll viewport are groups keyed `settings-…` too, and are not cards.
fn cards_on_screen(rt: &Runtime<App>) -> Vec<rune::runtime::ElementInfo> {
    let ids: Vec<String> = settings::CARDS
        .iter()
        .map(|card| format!("settings-{}", card.id))
        .collect();
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && ids.iter().any(|id| e.key.as_deref() == Some(id)))
        .collect()
}

/// The `settings-card-why` under the card on `path`.
fn why_of(rt: &Runtime<App>, card_path: &str) -> Option<rune::runtime::ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("settings-card-why") && e.path.starts_with(card_path))
}

fn escape(rt: &mut Runtime<App>) {
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    settle(rt, 30);
}

/// A Ctrl chord as a keyboard sends it.
fn ctrl(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: primary_mods(),
    }
}

/// Ctrl+Shift and a key.
fn ctrl_shift(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: primary_mods_with(true, false),
    }
}

#[test]
fn ctrl_shift_e_opens_the_config_editor_and_ctrl_e_the_endpoint_editor() {
    // Ctrl+E and Ctrl+Shift+E are two rows of the table that share a key:
    // the one with Shift is listed first, so the bare chord never takes it.
    let mut rt = runtime_at((1100.0, 720.0), true);
    scenes::scene_running(&mut rt.state);
    rt.frame(1.0 / 60.0);
    press(&mut rt, "row-1");
    rt.key(ctrl('e'));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.editor, Some(crate::EditorKind::Endpoint));
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    rt.key(ctrl_shift('e'));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.editor, Some(crate::EditorKind::Config));
}

/// A press on `key`, at the centre of its laid-out rect.
fn press(rt: &mut Runtime<App>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is built"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

/// Scrolls the page so `key` is in view, and lands it: a press on a card
/// below the fold lands on nothing.
fn reveal(rt: &mut Runtime<App>, key: &str) {
    rt.update(|_, tx| tx.scroll_into_view(key.to_owned()));
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
    }
}

/// Presses the control `key`, wherever on the page it is.
fn press_in_view(rt: &mut Runtime<App>, key: &str) {
    reveal(rt, key);
    press(rt, key);
}

#[test]
fn settings_opens_from_the_nav_and_the_way_out_is_another_nav_row() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    scenes::scene_running(&mut rt.state);
    rt.frame(1.0 / 60.0);
    assert!(!built(&rt, "settings"), "Settings is closed on the table");
    assert!(built(&rt, "table"), "the table stands");

    press_in_view(&mut rt, "nav-settings");
    // The keyboard lands once the page is built and its mount has asked:
    // a frame or two after the press, as the other page changes settle.
    settle(&mut rt, 30);
    assert!(built(&rt, "settings"), "the nav's Settings opens the page");
    assert!(
        !built(&rt, "table"),
        "the page stands where the table stood"
    );
    assert_eq!(
        rt.state.nav,
        NavSelection::Destination(nav::Destination::Settings)
    );
    let focused = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.focused)
        .map(|e| e.path.clone());
    assert!(
        focus_within(&rt, "settings-appearance"),
        "the keyboard lands in the first card's control; it is on {focused:?}"
    );
    assert_eq!(
        section_top(&rt, settings::Section::Appearance),
        0.0,
        "the page opens with the Appearance header at the top of its scroll"
    );

    press(&mut rt, "nav-all");
    assert!(!built(&rt, "settings"), "another nav row leaves the page");
    assert!(built(&rt, "table"), "and the table is back");
    assert_eq!(rt.state.scope, LibraryScope::All);
}

/// Old `nav_links_into_the_presets_manager`'s sibling and the inventory's
/// `open_settings_dialog`: the dialog is a page now, and every way in opens
/// the same one.
#[test]
fn open_settings_dialog() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    scenes::scene_running(&mut rt.state);
    rt.frame(1.0 / 60.0);

    press(&mut rt, "nav-settings");
    let from_nav = a11y_json_of(&rt, "settings");
    press(&mut rt, "nav-all");

    rt.key(ctrl('k'));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.palette.is_open(), "Ctrl+K opens the palette");
    choose(&mut rt, "settings");
    assert!(!rt.state.palette.is_open(), "choosing a verb closes it");
    let from_palette = a11y_json_of(&rt, "settings");
    assert_eq!(
        from_nav, from_palette,
        "the palette opens the same page the nav opens"
    );

    press(&mut rt, "nav-all");
    press(&mut rt, "engine-help");
    settle(&mut rt, 30);
    assert!(
        built(&rt, "settings-shortcut-start"),
        "the engine bar's ? opens the page on Shortcuts"
    );
    assert_eq!(
        section_top(&rt, settings::Section::Shortcuts),
        0.0,
        "and Shortcuts is the section it opened on"
    );
}

/// The a11y node keyed `key`, without its children: the node's own name,
/// role and state, so two ways to one page can be compared for the page
/// they opened.
fn a11y_json_of(rt: &Runtime<App>, key: &str) -> rune::rune_json::Value {
    fn find(node: &rune::rune_json::Value, key: &str) -> Option<rune::rune_json::Value> {
        if node.get("key").and_then(rune::rune_json::Value::as_str) == Some(key) {
            let mut own = node.clone();
            own.remove("children");
            return Some(own);
        }
        node.get("children")?
            .as_array()?
            .iter()
            .find_map(|child| find(child, key))
    }
    find(&rt.accessibility_json(), key).unwrap_or_else(|| panic!("{key} is in the a11y tree"))
}

/// The two choices of a card's segmented control: the kit's `radio`
/// segments, found under the card they belong to. Every control in the kit
/// keys its segments alike, so the card is what tells them apart.
fn segments_of(rt: &Runtime<App>, card: &str) -> Vec<rune::runtime::ElementInfo> {
    let card_path = format!("/settings-{card}/");
    rt.elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.role == "radio"
                && e.key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("segment"))
                && e.path.contains(&card_path)
        })
        .collect()
}

/// The options the open palette lists, in its order.
fn palette_options(rt: &Runtime<App>) -> Vec<rune::runtime::ElementInfo> {
    rt.elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.role == "option"
                && e.key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("palette-option-"))
        })
        .collect()
}

/// Whether the element with the keyboard sits inside the element keyed
/// `key`: the kit reports a focused leaf's own key, and a control's first
/// part is what takes the keyboard.
fn focus_within(rt: &Runtime<App>, key: &str) -> bool {
    let Some(focused) = rt.presented_focus_key() else {
        return false;
    };
    let owner = element(rt, key).path;
    rt.elements()
        .into_iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(focused) && e.path.starts_with(&owner))
}

/// Chooses the palette row for verb `id`: its filter typed, then Enter.
fn choose(rt: &mut Runtime<App>, id: &str) {
    let verb = verbs::VERBS
        .iter()
        .find(|verb| verb.id == id)
        .unwrap_or_else(|| panic!("{id} is a verb"));
    rt.paste(verb.name().to_owned());
    rt.frame(1.0 / 60.0);
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    settle(rt, 30);
}

/// New: every card has a description, and none starts with Enable, Allow
/// or Configure. The line is the consequence, not a restatement.
#[test]
fn a_setting_says_why() {
    let h = settings(library(), settings::Section::Appearance);
    // Every card in the table has a line, and the line is not its name.
    for card in settings::CARDS {
        assert!(!card.why().trim().is_empty(), "{} has no line", card.name());
        assert_ne!(
            card.why(),
            card.name(),
            "{}'s line restates its name",
            card.name()
        );
        for word in ["Enable", "Allow", "Configure"] {
            assert!(
                !card.why().trim_start().starts_with(word),
                "{}'s line opens with {word}: {}",
                card.name(),
                card.why()
            );
        }
    }
    // And the page carries each line to the reader: every card is on the
    // page under its name, and the text under the name is the table's line,
    // whole.
    let cards = cards_on_screen(&h.rt);
    assert_eq!(
        cards.len(),
        settings::CARDS.len(),
        "every card is on the page"
    );
    for card in &cards {
        let id = card
            .key
            .as_deref()
            .unwrap_or_default()
            .trim_start_matches("settings-");
        let row = settings::CARDS
            .iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("{id} is a card"));
        assert_eq!(card.label.as_deref(), Some(row.name()), "the card is named");
        let why =
            why_of(&h.rt, &card.path).unwrap_or_else(|| panic!("{} shows its line", row.name()));
        assert_eq!(
            why.text.as_deref(),
            Some(row.why()),
            "{}'s line is the table's",
            row.name()
        );
        assert!(
            !why.truncate,
            "{}'s line is not set to cut short",
            row.name()
        );
    }
}

/// New: at the minimum width, no card's description is cut short.
#[test]
fn a_setting_line_wraps_and_never_truncates() {
    for width in [1100.0, 1600.0] {
        let mut rt = runtime_at((width, 900.0), true);
        scenes::scene_running(&mut rt.state);
        rt.frame(1.0 / 60.0);
        rt.update(|app, tx| app.open_settings(settings::Section::Appearance, "appearance", tx));
        rt.frame(1.0 / 60.0);
        settle(&mut rt, 30);
        let line_height = rt.state.kit_now(true).ty.ui.line_height;
        let cards = cards_on_screen(&rt);
        let mut wrapped = 0;
        let mut lines = 0;
        for element in rt.elements() {
            if element.key.as_deref() != Some("settings-card-why") || element.exiting {
                continue;
            }
            lines += 1;
            assert!(
                !element.text_cut,
                "{width}: a card's line is cut short: {:?}",
                element.text
            );
            assert!(
                !element.truncate,
                "{width}: a card's line is set to truncate"
            );
            assert!(element.wrap, "{width}: a card's line is not set to wrap");
            if element.rect[3] > line_height * 1.5 {
                wrapped += 1;
            }
            // The line's right edge is inside its card: a wrapped line does
            // not run past the card and under the window's edge.
            let card = cards
                .iter()
                .find(|card| element.path.starts_with(&card.path))
                .expect("the line's card");
            assert!(
                element.rect[0] + element.rect[2] <= card.rect[0] + card.rect[2] + 0.5,
                "{width}: a card's line ends at {}, past its card's edge {}",
                element.rect[0] + element.rect[2],
                card.rect[0] + card.rect[2]
            );
        }
        assert_eq!(
            lines,
            settings::CARDS.len(),
            "{width}: every card shows its line"
        );
        // Every line that is longer than its card wraps: at the minimum
        // width the longer ones take two lines. At 1600 each fits on one,
        // which is the wrap having nothing to do, not a line cut short.
        if width == 1100.0 {
            assert!(
                wrapped >= 2,
                "{width}: the longer lines wrap to two ({wrapped} did)"
            );
        } else {
            assert_eq!(wrapped, 0, "{width}: at 1600 every line fits on one");
        }
    }
}

/// New: a count chip appears only on a section with five or more rows. Old
/// `k9_settings_nav_labels_are_stable`: every section is titled by its
/// name.
#[test]
fn a_count_chip_appears_only_on_a_section_with_five_or_more_rows() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    scenes::scene_running(&mut rt.state);
    rt.frame(1.0 / 60.0);
    rt.update(|app, tx| app.open_settings(settings::Section::Appearance, "appearance", tx));
    rt.frame(1.0 / 60.0);
    settle(&mut rt, 30);
    for section in settings::Section::ALL {
        // The section is titled by its name: its trigger is a button that
        // says the title and whether the section is open.
        let trigger = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.role == "button"
                    && e.path.starts_with(&element(&rt, section.key()).path)
            })
            .unwrap_or_else(|| panic!("{} has a trigger", crate::i18n::text(section.title())));
        assert_eq!(
            trigger.label.as_deref(),
            Some(crate::i18n::text(section.title())),
            "the trigger says the section's name"
        );
        assert_eq!(
            trigger.expanded,
            Some(true),
            "{} starts open",
            crate::i18n::text(section.title())
        );
        let rows = if section == settings::Section::Shortcuts {
            verbs::VERBS.len()
        } else {
            settings::cards_in(section).count()
        };
        let chips: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("settings-count-chip")
                    && e.path.contains(&format!("/{}", section.key()))
            })
            .collect();
        if rows >= settings::COUNT_CHIP_FROM {
            assert_eq!(
                chips.len(),
                1,
                "{} has {rows} rows and shows one chip",
                crate::i18n::text(section.title())
            );
            assert_eq!(chips[0].label.as_deref(), Some(rows.to_string().as_str()));
        } else {
            assert!(
                chips.is_empty(),
                "{} has {rows} rows and no chip: a number the user does not need",
                crate::i18n::text(section.title())
            );
        }
    }
    // The rule bit both ways: at least one section has five or more rows and
    // shows a chip, and at least one has fewer and shows none. Otherwise the
    // loop above proved only one branch.
    let small = settings::Section::ALL
        .iter()
        .filter(|section| settings::cards_in(**section).count() < settings::COUNT_CHIP_FROM)
        .count();
    assert!(
        verbs::VERBS.len() >= settings::COUNT_CHIP_FROM,
        "Shortcuts carries the chip"
    );
    assert!(small >= 2, "{small} sections have fewer than five rows");

    // The titles are five different words: the nav reads by them.
    let titles: std::collections::HashSet<&str> = settings::Section::ALL
        .iter()
        .map(|section| crate::i18n::text(section.title()))
        .collect();
    assert_eq!(
        titles.len(),
        settings::Section::ALL.len(),
        "no two sections share a title"
    );
}

/// New: the Shortcuts section lists every verb from the table, beside the
/// key the table gives it.
#[test]
fn the_shortcuts_section_lists_every_verb_from_the_table() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    scenes::scene_running(&mut rt.state);
    rt.frame(1.0 / 60.0);
    rt.update(|app, tx| app.open_settings_section(settings::Section::Shortcuts, tx));
    rt.frame(1.0 / 60.0);
    settle(&mut rt, 30);

    let rows: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.key.as_deref().is_some_and(|key| {
                    key.starts_with("settings-shortcut-")
                        && key != "settings-shortcut-key"
                        && key != "settings-shortcut-name"
                        && key != "settings-shortcuts-list"
                })
        })
        .collect();
    assert_eq!(rows.len(), verbs::VERBS.len(), "one row per verb");
    for (row, verb) in rows.iter().zip(verbs::VERBS) {
        assert_eq!(
            row.key.as_deref(),
            Some(format!("settings-shortcut-{}", verb.id).as_str()),
            "in the table's order"
        );
        // The texts under this row, by path: every row names its parts
        // alike, so only the path tells them apart.
        let under = |key: &str| -> Vec<rune::runtime::ElementInfo> {
            let prefix = format!("{}/{key}", row.path);
            rt.elements()
                .into_iter()
                .filter(|e| {
                    !e.exiting && (e.path == prefix || e.path.starts_with(&format!("{prefix}/")))
                })
                .collect()
        };
        let name = under("settings-shortcut-name");
        assert_eq!(name.len(), 1, "{} is named once", verb.id);
        assert_eq!(
            name[0].text.as_deref(),
            Some(verb.name()),
            "{} is named by the table",
            verb.id
        );
        let chip = under("settings-shortcut-key");
        match (chip.first(), verb.parsed()) {
            (Some(chip), Some(chord)) => {
                // The chip is the chord as the kit draws it, never a label
                // typed beside the name: named by its keys, and drawing
                // one cap per key.
                assert_eq!(
                    chip.label.as_deref(),
                    Some(
                        chord
                            .keycaps_on(rune::KeyPlatform::current())
                            .join(" ")
                            .as_str()
                    ),
                    "the chip is named by its keys"
                );
                let caps: Vec<String> = chord.keycaps_on(rune::KeyPlatform::current());
                let drawn: Vec<String> = rt
                    .elements()
                    .into_iter()
                    .filter(|e| !e.exiting && e.path.starts_with(&chip.path) && e.role == "text")
                    .filter_map(|e| e.text.clone())
                    .collect();
                assert_eq!(drawn, caps, "{}'s chip draws the chord's keys", verb.id);
            }
            (None, None) => {}
            (chip, chord) => panic!(
                "{}: the table {} a chord and the row {} a chip",
                verb.id,
                if chord.is_some() { "names" } else { "names no" },
                if chip.is_some() { "shows" } else { "shows no" }
            ),
        }
    }
    // No shortcut is written by hand: no text on the page spells a chord
    // outside a chip.
    let list = element(&rt, "settings-shortcuts-list").path;
    let page: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.role == "text"
                && e.path.starts_with(&list)
                && !e.path.contains("/settings-shortcut-key")
        })
        .filter_map(|e| e.text)
        .collect();
    for written in ["Ctrl+", "Cmd+", "\u{2318}", "\u{2303}"] {
        assert!(
            !page.iter().any(|text| text.contains(written)),
            "a shortcut is written by hand in the list: {written}"
        );
    }
}

/// New: a dependent setting is indented under its parent and disabled with
/// the reason until the parent is on.
#[test]
fn a_dependent_setting_is_disabled_with_its_reason() {
    let mut h = settings(library(), settings::Section::Behaviour);
    // Parent on: the Close button card is indented and enabled, and says
    // its own line.
    let parent = element(&h.rt, "settings-tray-icon").rect;
    let child = element(&h.rt, "settings-close-button").rect;
    assert_eq!(child[0] - parent[0], 24.0, "indented under Show tray icon");
    assert_eq!(
        child[0] + child[2],
        parent[0] + parent[2],
        "and no wider than its parent"
    );
    assert_eq!(
        element(&h.rt, "settings-close-button").label.as_deref(),
        Some("Close button"),
        "the card names itself"
    );
    let segments = segments_of(&h.rt, "close-button");
    assert_eq!(segments.len(), 2);
    assert!(
        segments.iter().all(|e| e.focusable),
        "both choices are live"
    );

    // Parent off: the card says the reason and takes no press.
    set_by(&mut h.rt, "settings-tray-icon-control");
    h.run_jobs();
    assert!(!h.rt.state.settings.show_tray_icon, "the tray icon is off");
    // The reason stands where the card's line stood.
    let card = element(&h.rt, "settings-close-button").path;
    assert_eq!(
        why_of(&h.rt, &card).and_then(|why| why.text).as_deref(),
        Some(settings::CLOSE_WITHOUT_TRAY),
        "the reason stands where the line stood"
    );
    let segments = segments_of(&h.rt, "close-button");
    assert_eq!(segments.len(), 2, "the choice is still drawn");
    assert!(
        segments.iter().all(|e| !e.focusable),
        "no choice is live while the tray icon is off"
    );
    let before = h.rt.state.settings.close_action;
    // A press on the greyed choice does nothing and saves nothing.
    set_segment(&mut h.rt, "close-button", "Quit the app");
    h.run_jobs();
    assert_eq!(
        h.rt.state.settings.close_action, before,
        "a press on the disabled choice changes nothing"
    );
    assert!(h.jobs.try_recv().is_err(), "and sends nothing");

    // The stored choice is kept, unsaid: it returns with the icon.
    h.click("settings-tray-icon-control");
    h.run_jobs();
    assert!(h.rt.state.settings.show_tray_icon);
    let card = element(&h.rt, "settings-close-button").path;
    assert_eq!(
        why_of(&h.rt, &card).and_then(|why| why.text).as_deref(),
        Some(card_why("close-button")),
        "the card says its own line again"
    );
    assert!(
        segments_of(&h.rt, "close-button")
            .iter()
            .all(|e| e.focusable),
        "and its choices are live again"
    );
}

fn card_why(id: &str) -> &'static str {
    settings::CARDS
        .iter()
        .find(|card| card.id == id)
        .map(|card| card.why())
        .unwrap_or_else(|| panic!("{id} is a card"))
}

/// New: the footer reads `Version X.Y.Z`. The brief gave it a
/// `Check for updates` link that opens the browser and downloads nothing;
/// that link is gone by the owner's decision, because this build has no
/// client that could read a release feed and a link named for a check
/// would stand in for one that does not exist. So the footer offers
/// nothing to press, no control on the page is named for a check, and
/// nothing can download. There is no quit link either.
#[test]
fn the_footer_reads_the_version_and_a_link_that_downloads_nothing() {
    let mut h = settings(library(), settings::Section::Appearance);
    let version = element(&h.rt, "settings-version");
    assert_eq!(
        version.text.as_deref(),
        Some(format!("Version {VERSION}").as_str())
    );
    // The footer is the version and nothing that can be pressed: no button,
    // no link, so nothing it can open or fetch. Nor does any other control
    // on the page stand in for a check.
    let footer = element(&h.rt, "settings-footer").path;
    let pressable: Vec<&str> =
        h.rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.path.starts_with(&footer) && e.focusable)
            .map(|e| e.role)
            .collect();
    assert!(
        pressable.is_empty(),
        "the footer has nothing to press: {pressable:?}"
    );
    let page = element(&h.rt, "settings").path;
    let named_for_a_check: Vec<String> =
        h.rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.path.starts_with(&page))
            .filter_map(|e| e.label.or(e.text))
            .filter(|words| words.to_lowercase().contains("update"))
            .collect();
    assert!(
        named_for_a_check.is_empty(),
        "no control on the page is named for an update check: {named_for_a_check:?}"
    );
    assert!(
        h.rt.take_url_requests().is_empty(),
        "no control on the page asks for a page to open"
    );
    // Never a quit link: a quit one click from a serving row is a footgun.
    let labels: Vec<String> = texts_under(&h.rt, "settings");
    for word in ["Quit", "Exit", "Close ManyProxy"] {
        assert!(
            !labels.iter().any(|text| text == word),
            "the page has no {word} link"
        );
    }
}

/// Old `settings_spine_lists_one_column_and_filters_it` (B17): the search
/// narrows the page to the cards whose name or line has every word, and a
/// section it empties takes its header with it.
#[test]
fn settings_search_narrows_the_cards_and_empties_a_section() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    scenes::scene_running(&mut rt.state);
    rt.frame(1.0 / 60.0);
    rt.update(|app, tx| app.open_settings(settings::Section::Appearance, "appearance", tx));
    rt.frame(1.0 / 60.0);
    settle(&mut rt, 30);
    // The count is of settings, and a setting is a card: the commands the
    // Shortcuts section lists are not counted as settings.
    let total = settings::CARDS.len();
    assert_eq!(
        element(&rt, "settings-count").text.as_deref(),
        Some(format!("{total} settings").as_str()),
        "every card is counted, and no command row is"
    );

    // The search keeps a card when its name or its line has the word, and
    // the Shortcuts section when a verb's name, key label or chord has it.
    let word = "tray";
    let verbs_kept = verbs::VERBS
        .iter()
        .filter(|verb| {
            format!("{} {} {}", verb.name(), verb.label(), verb.chord)
                .to_lowercase()
                .contains(word)
        })
        .count();
    let shortcuts_kept = verbs_kept > 0;
    rt.update(|_, tx| tx.focus("settings-search", false));
    rt.frame(1.0 / 60.0);
    rt.paste(word.to_owned());
    rt.frame(1.0 / 60.0);
    let names: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.key.as_deref() == Some("settings-card-name"))
        .filter_map(|e| e.text.clone())
        .collect();
    assert_eq!(
        names,
        ["Show tray icon", "Close button"],
        "the search keeps the cards that say tray"
    );
    assert!(
        built(&rt, "settings-section-behaviour"),
        "their section keeps its header"
    );
    assert!(
        !built(&rt, "settings-section-network"),
        "a section the search empties takes its header with it"
    );
    assert_eq!(
        built(&rt, "settings-section-shortcuts"),
        shortcuts_kept,
        "the Shortcuts section stays only when a verb says tray ({verbs_kept} do)"
    );
    // The count reads the cards kept, of all the cards: two say "tray"
    // ("Show tray icon" by name and line, "Close button" in its line), and
    // the commands that say it add nothing to a count of settings.
    let cards_kept = settings::CARDS
        .iter()
        .filter(|card| {
            format!("{} {} {}", card.name(), card.why(), card.id)
                .to_lowercase()
                .contains(word)
        })
        .count();
    assert_eq!(
        element(&rt, "settings-count").text.as_deref(),
        Some(format!("{cards_kept} of {total}").as_str()),
        "the cards that say tray, of every card"
    );

    // Nothing matches: the page says so; and an emptied field brings every
    // setting back.
    rt.key(ctrl('a'));
    rt.paste("zzzz-no-such-setting".to_owned());
    rt.frame(1.0 / 60.0);
    assert!(
        built(&rt, "settings-no-match"),
        "a search that keeps nothing says so"
    );
    assert_eq!(
        element(&rt, "settings-count").text.as_deref(),
        Some(format!("0 of {total}").as_str())
    );
    rt.key(ctrl('a'));
    rt.paste(String::new());
    rt.frame(1.0 / 60.0);
    assert_eq!(
        element(&rt, "settings-count").text.as_deref(),
        Some(format!("{total} settings").as_str()),
        "a cleared search shows every setting again"
    );
}

/// How far a section's header sits below the top of the page's scroll: zero
/// when the page has opened on it.
fn section_top(rt: &Runtime<App>, section: settings::Section) -> f32 {
    element(rt, section.key()).rect[1] - element(rt, "settings-scroll").rect[1]
}

/// Scrolls to the control at `path`, checks its press point is inside the
/// page's viewport, and presses it there: a press below the fold lands on
/// the engine bar.
fn set_by(rt: &mut Runtime<App>, path: &str) {
    reveal(rt, path);
    let (x, y) = rt.find(path).unwrap_or_else(|| panic!("{path} is built"));
    let view = element(rt, "settings-scroll").rect;
    assert!(
        y >= view[1] && y <= view[1] + view[3] && x >= view[0] && x <= view[0] + view[2],
        "{path} is scrolled into view: its press point ({x}, {y}) against the page's {view:?}"
    );
    press(rt, path);
}

/// Presses the choice `label` of the card `card`, the way a user aims at
/// the word: a segment's key is the kit's own and repeats in every control,
/// so the card and the label are what name it.
fn set_segment(rt: &mut Runtime<App>, card: &str, label: &str) {
    let card_path = format!("/settings-{card}/");
    let target = |rt: &Runtime<App>| {
        rt.elements().into_iter().find(|e| {
            !e.exiting
                && e.role == "radio"
                && e.label.as_deref() == Some(label)
                && e.path.contains(&card_path)
        })
    };
    reveal(rt, &format!("settings-{card}"));
    let (x, y) = target(rt)
        .map(|e| (e.rect[0] + e.rect[2] / 2.0, e.rect[1] + e.rect[3] / 2.0))
        .unwrap_or_else(|| panic!("{card} has a choice {label}"));
    let view = element(rt, "settings-scroll").rect;
    assert!(
        y >= view[1] && y <= view[1] + view[3],
        "{card}'s {label} is scrolled into view: its press point y={y} against the page's {view:?}"
    );
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

/// Old `appearance_choice_persists_and_paints_live`: an appearance pick
/// paints the window at once and is in the store, and the way back paints
/// the paper it had.
#[test]
fn appearance_choice_persists_and_paints_live() {
    let mut h = settings(library(), settings::Section::Appearance);
    let page = h.rt.state.kit_now(true).c.page;
    // The harness is dark; Light repaints on paper.
    set_segment(&mut h.rt, "appearance", "Light");
    h.run_jobs();
    assert_eq!(
        h.rt.state.settings.appearance,
        appearance::Appearance::Light
    );
    assert_eq!(
        h.rt.state.kit_now(true).c.page,
        crate::palette::kit(false, h.rt.state.settings.accent)
            .c
            .page,
        "the window paints the light paper"
    );
    assert_ne!(
        h.rt.state.kit_now(true).c.page,
        page,
        "and that is not the dark one"
    );
    assert_eq!(
        Settings::read(h.store()).appearance,
        appearance::Appearance::Light,
        "and the store holds the choice"
    );
    // The way back.
    set_segment(&mut h.rt, "appearance", "Dark");
    h.run_jobs();
    assert_eq!(
        h.rt.state.kit_now(true).c.page,
        page,
        "Dark paints the dark paper again"
    );
}

/// Old `accent_choice_persists_paints_live_and_survives_a_theme_swap`: an
/// accent pick repaints the window at once, is in the store, and a swap of
/// the appearance keeps it. (That the signal hues never follow it is
/// `palette.rs`'s `the_kit_signal_fg_is_the_on_paper_tone`.)
#[test]
fn accent_choice_persists_paints_live_and_survives_a_theme_swap() {
    let mut h = settings(library(), settings::Section::Appearance);
    assert_eq!(
        h.rt.state.settings.accent,
        manyproxy_core::Accent::Blue,
        "Blue is the default"
    );
    let blue = h.rt.state.kit_now(true).c.bg_accent;

    set_by(&mut h.rt, "settings-accent-teal");
    h.run_jobs();
    assert_eq!(h.rt.state.settings.accent, manyproxy_core::Accent::Teal);
    let teal = crate::palette::kit(true, manyproxy_core::Accent::Teal);
    assert_eq!(
        h.rt.state.kit_now(true).c.bg_accent,
        teal.c.bg_accent,
        "the window wears teal at once"
    );
    assert_ne!(
        h.rt.state.kit_now(true).c.bg_accent,
        blue,
        "and that is not the blue it wore"
    );
    assert_eq!(
        Settings::read(h.store()).accent,
        manyproxy_core::Accent::Teal,
        "and the store holds the choice"
    );

    // A swap of the appearance keeps the accent.
    set_segment(&mut h.rt, "appearance", "Light");
    h.run_jobs();
    assert_eq!(
        h.rt.state.settings.appearance,
        appearance::Appearance::Light
    );
    assert_eq!(h.rt.state.settings.accent, manyproxy_core::Accent::Teal);
    let light_teal = crate::palette::kit(false, manyproxy_core::Accent::Teal);
    assert_eq!(
        h.rt.state.kit_now(true).c.bg_accent,
        light_teal.c.bg_accent,
        "the light window is teal too"
    );
}

/// Old `t04_close_route_follows_the_stored_choice`: with the tray icon off
/// closing always quits, whatever is stored; with it on, closing does what
/// the user chose.
#[test]
fn t04_close_route_follows_the_stored_choice() {
    let mut stored = Settings::default();
    for choice in [
        manyproxy_core::CloseAction::Tray,
        manyproxy_core::CloseAction::Quit,
    ] {
        stored.close_action = choice;
        assert_eq!(
            effective_close_action(&stored),
            choice,
            "with the tray icon on, the stored choice is the route"
        );
        stored.show_tray_icon = false;
        assert_eq!(
            effective_close_action(&stored),
            manyproxy_core::CloseAction::Quit,
            "with the tray icon off, closing quits whatever was chosen"
        );
        stored.show_tray_icon = true;
    }
    assert_eq!(
        Settings::default().close_action,
        manyproxy_core::CloseAction::Tray
    );
}

/// Old `ticket43_test_url_rules`: a test URL is http or https with a host,
/// the card's greyed hint is core's default, and an empty stored value
/// reads as that default.
#[test]
fn ticket43_test_url_rules() {
    for good in [
        "http://example.com/204",
        "https://www.gstatic.com/generate_204",
        " http://a.b ",
    ] {
        assert_eq!(
            normalize_test_url(good),
            Ok(good.trim().to_owned()),
            "{good}"
        );
    }
    for (bad, reason) in [
        ("", "The test URL is empty."),
        (
            "example.com/204",
            "The test URL starts with http:// or https://.",
        ),
        (
            "ftp://example.com",
            "The test URL starts with http:// or https://.",
        ),
        ("http://", "The test URL has no host."),
        ("http:///204", "The test URL has no host."),
    ] {
        assert_eq!(normalize_test_url(bad), Err(reason), "{bad}");
    }
    // The card's hint and the inspector's address for an empty value are
    // the one default, core's.
    let card = settings::CARDS
        .iter()
        .find(|card| card.id == "test-url")
        .expect("the Test URL card");
    assert!(
        matches!(
            card.control,
            settings::Control::Text(settings::Hint::DefaultTestUrl)
        ),
        "the Test URL's empty hint is core's default"
    );
    assert_eq!(effective_test_url(""), manyproxy_core::DEFAULT_TEST_URL);
    assert_eq!(effective_test_url("  "), manyproxy_core::DEFAULT_TEST_URL);
    assert_eq!(effective_test_url(" http://a.b "), "http://a.b");
}

/// Old `t04_close_action_round_trips_and_defaults_to_tray`,
/// `t04_settings_window_behaviour_saves_the_choice` and
/// `settings_restore_commit_round_trips`: the stored switches and the
/// close choice round-trip through the worker.
#[test]
fn settings_restore_commit_round_trips() {
    let mut h = settings(library(), settings::Section::Behaviour);
    let stored = |h: &Harness| Settings::read(h.store());
    // The defaults are the store's own.
    let before = stored(&h);
    assert_eq!(before.close_action, manyproxy_core::CloseAction::Tray);
    assert!(!before.restore_running);
    assert!(before.show_tray_icon);

    set_by(&mut h.rt, "settings-restore-control");
    h.run_jobs();
    set_segment(&mut h.rt, "close-button", "Quit the app");
    h.run_jobs();
    let saved = stored(&h);
    assert!(
        saved.restore_running,
        "Restore on launch is on in the store"
    );
    assert_eq!(saved.close_action, manyproxy_core::CloseAction::Quit);

    // The switch flips back: the way out of the way in.
    set_by(&mut h.rt, "settings-restore-control");
    h.run_jobs();
    set_segment(&mut h.rt, "close-button", "Close to tray");
    h.run_jobs();
    let saved = stored(&h);
    assert!(!saved.restore_running, "Restore on launch is off again");
    assert_eq!(saved.close_action, manyproxy_core::CloseAction::Tray);

    // Opened on a section further down the page, the page opens on it: its
    // header is at the top of the scroll, under the search field that stays
    // above it.
    h.rt.update(|app, tx| app.open_settings(settings::Section::Network, "test-url", tx));
    settle(&mut h.rt, 30);
    assert_eq!(
        section_top(&h.rt, settings::Section::Network),
        0.0,
        "the page opens with the Network header at the top of its scroll"
    );
}

/// Old `t56_settings_updates_switch_defaults_on` and
/// `t56_passive_toggle_defaults_on_persists_and_takes_effect_now`, for the
/// store key alone: this build offers no update check, and still reads the
/// legacy key a carried-over library holds.
#[test]
fn the_legacy_update_check_key_is_read() {
    let mut h = Harness::new(library());
    h.load();
    // A library the previous interface never wrote the key into reads as
    // on, the store's default.
    assert!(
        h.rt.state.settings.passive_update_check,
        "a library with no key reads as on"
    );
    assert!(Settings::read(h.store()).passive_update_check);

    // A library whose user turned the check off holds "0", and reads as off.
    h.store_mut()
        .set_meta(settings::META_PASSIVE_UPDATE_CHECK, "0")
        .expect("the key is written");
    let read = Settings::read(h.store());
    assert!(!read.passive_update_check, "the key reads as off");

    // And a value that is not "0" is on, whatever it says.
    for value in ["1", "true", ""] {
        h.store_mut()
            .set_meta(settings::META_PASSIVE_UPDATE_CHECK, value)
            .expect("the key is written");
        assert!(
            Settings::read(h.store()).passive_update_check,
            "{value:?} reads as on"
        );
    }
}

/// Old `ticket43_test_url_commits` and the log-cap and probe-timeout
/// commits: a text card commits on Enter and refuses a value that breaks
/// its rule with the reason under the field. An empty test URL puts the
/// default back; an empty number is refused like any other non-number.
#[test]
fn text_cards_commit_refuse_and_clear() {
    let mut h = settings(library(), settings::Section::Network);
    let stored = |h: &Harness| Settings::read(h.store());

    // The test URL: typed, committed on Enter, in the store. The handler
    // sends one job with the typed value and touches the store not at all.
    type_into(
        &mut h,
        "settings-test-url-control",
        "http://example.com/204",
    );
    let draft = h.rt.state.settings_page.draft("test-url").text.clone();
    let Ok(job) = h.jobs.try_recv() else {
        panic!(
            "Enter sends one save with the typed value; it sent nothing; the field holds {draft:?}"
        )
    };
    let Job::SaveSetting {
        setting: settings::Setting::TestUrl(url),
    } = &job
    else {
        panic!("Enter saves the typed test URL; it sent another job; the field holds {draft:?}")
    };
    assert_eq!(
        url, "http://example.com/204",
        "the save carries what was typed"
    );
    assert!(h.jobs.try_recv().is_err(), "and it sends nothing else");
    assert!(
        !h.rt.state.settings_page.touched.contains("test-url"),
        "a committed field is the store's again"
    );
    h.deliver(vec![job]);
    assert_eq!(stored(&h).test_url, "http://example.com/204");
    assert_eq!(
        h.rt.state.settings_page.draft("test-url").text,
        "http://example.com/204",
        "and the field shows what the store holds"
    );

    // A value the rule refuses stays in the field with its reason, and
    // nothing is written.
    type_into(&mut h, "settings-test-url-control", "ftp://example.com");
    h.run_jobs();
    assert_eq!(
        stored(&h).test_url,
        "http://example.com/204",
        "a refused value is not saved"
    );
    let failure = element(&h.rt, "settings-card-failure");
    assert!(
        failure
            .text
            .as_deref()
            .is_some_and(|text| text.contains("http")),
        "the reason is under the field: {:?}",
        failure.text
    );
    // Empty puts the default back.
    type_into(&mut h, "settings-test-url-control", "");
    h.run_jobs();
    assert_eq!(stored(&h).test_url, "");

    // The timeout and the kept-log cap take whole numbers in their windows.
    h.rt.update(|app, tx| app.open_settings(settings::Section::Network, "probe-timeout", tx));
    type_into(&mut h, "settings-probe-timeout-control", "9");
    h.run_jobs();
    assert_eq!(stored(&h).probe_timeout_secs, 9);
    type_into(&mut h, "settings-probe-timeout-control", "ninety");
    h.run_jobs();
    assert_eq!(
        stored(&h).probe_timeout_secs,
        9,
        "a word is not a number of seconds"
    );
    assert!(built(&h.rt, "settings-card-failure"));
    h.rt.update(|app, tx| app.open_settings(settings::Section::Behaviour, "console-ring", tx));
    type_into(&mut h, "settings-console-ring-control", "1,000");
    h.run_jobs();
    assert_eq!(
        stored(&h).log_max_lines,
        1_000,
        "commas are read, and the value is kept"
    );
    type_into(&mut h, "settings-console-ring-control", "7");
    h.run_jobs();
    assert_eq!(
        stored(&h).log_max_lines,
        500,
        "a value under the floor is clamped up"
    );
}

/// Types `text` over what the card's field shows and presses Enter. The
/// Enter's frame is run, and the jobs it sent are left on the queue for the
/// caller to read or run.
fn type_into(h: &mut Harness, control: &str, text: &str) {
    reveal(&mut h.rt, control);
    h.rt.update(|_, tx| tx.focus(control.to_owned(), false));
    h.frame();
    // The field's own select-all, then the text replaces it. An empty text
    // deletes what is selected.
    h.rt.key(ctrl('a'));
    h.frame();
    if text.is_empty() {
        h.rt.key(KeyEvent {
            key: Key::Backspace,
            mods: Mods::default(),
        });
    } else {
        h.rt.paste(text.to_owned());
    }
    h.frame();
    h.rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    h.frame();
}

/// Old `density_round_trips_and_changes_row_pitch` and
/// `k12_palette_sort_and_text_size_actions`: the card and the palette's
/// verb both set the row density, the store holds it, a new window over
/// the same store reads it back, and the two densities pitch the rows
/// apart.
#[test]
fn density_round_trips_and_changes_row_pitch() {
    let mut h = settings(library(), settings::Section::Appearance);
    assert_eq!(h.rt.state.density, Density::Comfortable);
    let comfortable = table_style(Density::Comfortable, h.rt.state.kit_now(true)).row_height;

    set_segment(&mut h.rt, "density", "Compact");
    h.run_jobs();
    assert_eq!(h.rt.state.density, Density::Compact);
    let compact = table_style(Density::Compact, h.rt.state.kit_now(true)).row_height;
    assert_ne!(
        compact, comfortable,
        "the two densities pitch the rows apart"
    );
    assert_eq!(
        h.store().row_density(),
        Density::Compact,
        "the store holds the density the card set"
    );

    // The palette's verb sets it too: the way back.
    h.rt.key(ctrl('k'));
    h.frame();
    choose(&mut h.rt, "comfortable");
    h.run_jobs();
    assert_eq!(h.rt.state.density, Density::Comfortable);
    assert_eq!(
        h.store().row_density(),
        Density::Comfortable,
        "the store holds the density the palette set"
    );

    // A new window over the same store reads back what was last written.
    set_segment(&mut h.rt, "density", "Compact");
    h.run_jobs();
    let mut again = h.reopened();
    again.load();
    assert_eq!(
        again.rt.state.density,
        Density::Compact,
        "a new window opens compact"
    );
}

/// Old `settings_restore_commit_round_trips` and
/// `settings_dialog_opens_with_switches`, for the one switch: Restore on
/// launch is off until the user turns it on, and a second window over the
/// same store opens with it on.
#[test]
fn a_second_window_over_the_same_store_reads_the_settings_back() {
    let mut h = settings(library(), settings::Section::Behaviour);
    set_by(&mut h.rt, "settings-restore-control");
    h.run_jobs();
    let mut again = h.reopened();
    again.load();
    assert!(
        again.rt.state.settings.restore_running,
        "a new window over the same store sees Restore on launch on"
    );
    assert_eq!(
        again.rt.state.settings.close_action,
        manyproxy_core::CloseAction::Tray
    );
}

/// New: one column, full width, at every window width.
#[test]
fn one_column_at_every_width() {
    for width in [1100.0, 1600.0] {
        let mut rt = runtime_at((width, 900.0), true);
        scenes::scene_running(&mut rt.state);
        rt.frame(1.0 / 60.0);
        rt.update(|app, tx| app.open_settings(settings::Section::Appearance, "appearance", tx));
        rt.frame(1.0 / 60.0);
        settle(&mut rt, 30);
        let sections = element(&rt, "settings-sections").rect;
        let cards = cards_on_screen(&rt);
        assert_eq!(
            cards.len(),
            settings::CARDS.len(),
            "{width}: every card is built"
        );
        for card in &cards {
            // Every card spans the column. A dependent one sits under its
            // parent: the column less its indent, ending at the same edge.
            let id = card
                .key
                .as_deref()
                .unwrap_or_default()
                .trim_start_matches("settings-");
            let row = settings::CARDS
                .iter()
                .find(|row| row.id == id)
                .unwrap_or_else(|| panic!("{id} is a card"));
            let indent = if settings::dependent_on(row).is_some() {
                24.0
            } else {
                0.0
            };
            assert_eq!(
                card.rect[2],
                sections[2] - indent,
                "{width}: {} is {} wide, not the column's {} less its {indent} indent",
                row.name(),
                card.rect[2],
                sections[2]
            );
            assert_eq!(
                card.rect[0] + card.rect[2],
                sections[0] + sections[2],
                "{width}: {} ends at the column's right edge",
                row.name(),
            );
            // No card shares a row with another: one column.
            assert!(
                cards.iter().all(|other| {
                    other.key == card.key
                        || other.rect[1] >= card.rect[1] + card.rect[3] - 0.5
                        || card.rect[1] >= other.rect[1] + other.rect[3] - 0.5
                }),
                "{width}: {} stands beside another card",
                row.name(),
            );
        }
    }
}

/// New: the text size scales the kit's type, and the row height follows.
#[test]
fn the_text_size_scales_the_row_height() {
    let mut h = settings(library(), settings::Section::Appearance);
    let before = h.rt.state.kit_now(true).ty.ui.size;
    let pitch_before = table_style(h.rt.state.density, h.rt.state.kit_now(true)).row_height;
    assert_eq!(before, 13.0, "the kit's ui is 13pt at 100%");
    assert_eq!(pitch_before, 36.0, "and the comfortable pitch is 36");

    // The slider's first stop past 100 is 105; the palette's verb is the
    // 125% stop, and the slider reaches 150.
    h.rt.update(|app, _| {
        let _ = app.set_setting(settings::Setting::TextSize(TextSize::from_percent(150)));
    });
    h.frame();
    let kit = h.rt.state.kit_now(true);
    assert_eq!(kit.ty.ui.size, 19.5, "every word scales with the base");
    assert_eq!(
        kit.ty.small.size, 16.5,
        "the caption keeps its relation to ui"
    );
    assert_eq!(
        table_style(h.rt.state.density, kit).row_height,
        54.0,
        "and the row height follows, so nothing overlaps at a larger size"
    );
    // The page itself is set in the larger type.
    let name = element(&h.rt, "settings-card-name");
    let style = name.text_style.expect("the name is text");
    assert_eq!(style.size, 19.5);

    // A drag across the band shows every stop and saves once, after the
    // value has rested.
    for percent in [105, 110, 115, 120] {
        h.rt.update(|app, _| {
            let _ = app.set_setting(settings::Setting::TextSize(TextSize::from_percent(percent)));
        });
        h.frame();
        assert_eq!(
            h.rt.state.settings.text_size.percent(),
            percent,
            "shown at once"
        );
        assert!(
            matches!(h.jobs.try_recv(), Err(mpsc::TryRecvError::Empty)),
            "and not saved on every stop"
        );
    }
    let saved = h.settle_save();
    let sizes: Vec<_> = saved
        .iter()
        .filter_map(|job| match job {
            Job::SaveSetting {
                setting: settings::Setting::TextSize(size),
            } => Some(size.percent()),
            _ => None,
        })
        .collect();
    assert_eq!(sizes, [120], "one save, of the value the drag rested on");
    h.deliver(saved);
    assert_eq!(
        h.stored_text_size(),
        120,
        "the store holds the value the drag rested on"
    );

    // The palette's verb toggles between 100% and the 125% stop.
    h.rt.update(|app, _| app.toggle_large_text());
    assert_eq!(h.rt.state.settings.text_size.percent(), 100);
    h.rt.update(|app, _| app.toggle_large_text());
    assert_eq!(h.rt.state.settings.text_size.percent(), 125);

    // A swap of the appearance keeps the size: the two settings are stored
    // apart, and the scaled kit is built for whichever mode is in force.
    let dark_type = h.rt.state.kit_now(true).ty.ui.size;
    let dark_pitch = table_style(h.rt.state.density, h.rt.state.kit_now(true)).row_height;
    assert!(dark_type > before, "125% is the larger type: {dark_type}");

    set_segment(&mut h.rt, "appearance", "Light");
    h.run_jobs();
    assert_eq!(
        h.rt.state.settings.appearance,
        appearance::Appearance::Light
    );
    assert_eq!(
        h.rt.state.settings.text_size.percent(),
        125,
        "the size is its own setting, and a swap of the other leaves it"
    );
    assert_eq!(
        h.rt.state.kit_now(true).ty.ui.size,
        dark_type,
        "the light kit is set in the same larger type"
    );
    assert_eq!(
        table_style(h.rt.state.density, h.rt.state.kit_now(true)).row_height,
        dark_pitch,
        "and the rows keep the same larger pitch in the light"
    );
}

/// What the window shows, as one string: the digest a chord and its click
/// must both produce. Everything a verb can change that the tree reports.
/// Jobs are run before it is read: the digest reads state and consumes
/// nothing.
///
/// The status line is not in it: a route may clear it on its own (the
/// palette's closing reports a selection move, which clears the line), so
/// it says which way a verb was reached, not what the verb reached. The
/// copy verbs, whose effect is the line and the clipboard, are checked on
/// their own in [`every_chord_reaches_the_same_state_as_its_click_path`].
fn digest(h: &Harness) -> String {
    let app = &h.rt.state;
    format!(
        "sel={:?}|running={:?}|editor={:?}|sheet={}|inspector={}|console={}/{:?}|nav={:?}|palette={}|density={:?}|size={}|scope={:?}|presets={}|subs={}|attach={:?}|more={}",
        app.selected_ids(),
        {
            let mut running: Vec<&String> = app.running.iter().collect();
            running.sort();
            running
        },
        app.editor,
        app.sheet,
        app.inspector.is_open(),
        app.console_open,
        app.console_tab,
        app.nav,
        app.palette.is_open(),
        app.density,
        app.settings.text_size.percent(),
        app.scope,
        app.presets_open,
        app.subscriptions_open,
        app.attaching,
        app.more,
    )
}

/// The status line's words, as the app holds them.
fn notice_text(rt: &Runtime<App>) -> Option<String> {
    rt.state.notice.as_ref().map(|notice| match notice {
        Notice::Info(text) | Notice::Error(text) => text.clone(),
    })
}

/// New: the palette is complete. Its list is a superset of the row's More
/// menu and equal to the verbs the table gives it.
#[test]
fn the_palette_is_complete() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    scenes::scene_running(&mut rt.state);
    rt.frame(1.0 / 60.0);
    rt.key(ctrl('k'));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.palette.is_open());

    // The palette's whole list is the table's: the options it was built
    // with, in order. The combobox builds only the rows its window shows, so
    // the full list is read from the function that makes it, and the tree
    // is checked to show that list from its first row.
    let offered = commands::options(&rt.state);
    let listed: Vec<&str> = offered.iter().map(|option| option.id.as_str()).collect();
    let from_table: Vec<&str> = verbs::VERBS
        .iter()
        .filter(|verb| verb.palette)
        .map(|verb| verb.id)
        .collect();
    assert_eq!(
        listed, from_table,
        "the palette lists the table's verbs, in order"
    );
    assert!(
        !offered.iter().any(|option| option.disabled),
        "no verb is offered disabled"
    );
    assert!(
        !listed.contains(&"select-all"),
        "the table's own chord is not offered"
    );
    assert!(!listed.contains(&"palette"), "nor the palette itself");

    // With a row selected the selection's verbs come first, and each says
    // what it does instead of what it needs; the rest keep the table's order.
    let first = crate::row_key(&rt.state.rows[0].id);
    rt.state.table.select(first);
    let with_selection = commands::options(&rt.state);
    let ids: Vec<&str> = with_selection
        .iter()
        .map(|option| option.id.as_str())
        .collect();
    let (selection_verbs, rest): (Vec<&str>, Vec<&str>) = from_table.iter().partition(|id| {
        verbs::VERBS
            .iter()
            .any(|verb| verb.id == **id && verb.selection)
    });
    assert_eq!(
        ids,
        [&selection_verbs[..], &rest[..]].concat(),
        "the selection's verbs first"
    );
    let needs: Vec<&str> = with_selection
        .iter()
        .filter(|option| option.detail.contains("Select a config"))
        .map(|option| option.id.as_str())
        .collect();
    assert!(
        needs.is_empty(),
        "a selected row meets every verb's need: {needs:?}"
    );
    rt.state.table.clear_selection();

    // What the tree shows is that list from its first row, each row named
    // and keyed for its verb.
    let shown: Vec<rune::runtime::ElementInfo> = palette_options(&rt);
    assert!(
        shown.len() >= 10,
        "the palette builds a window of rows: {}",
        shown.len()
    );
    for (option, verb_id) in shown.iter().zip(&listed) {
        assert_eq!(
            option.key.as_deref(),
            Some(format!("palette-option-{verb_id}").as_str()),
            "the shown rows are the list, from its first"
        );
        let name = verbs::VERBS
            .iter()
            .find(|verb| verb.id == *verb_id)
            .map(|verb| verb.name());
        assert_eq!(
            option.label.as_deref(),
            name,
            "{verb_id} is named by the table"
        );
    }
    // The row's More menu: every verb it names is one the palette lists. The
    // menu is read from the tree, its items mapped to the table, so a row
    // verb the table does not have fails here by name.
    let row = rt.state.rows[0].id.clone();
    rt.update(|app, _| app.open_row_menu(&row, rune::PointerPress { x: 600.0, y: 260.0 }));
    rt.frame(1.0 / 60.0);
    let menu: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "menuitem")
        .filter_map(|e| e.label.clone())
        .collect();
    let lever = if rt.state.running.contains(&row) {
        "Stop"
    } else {
        "Start"
    };
    let expected = [
        lever,
        "Test",
        "Edit endpoint",
        "Routing preset\u{2026}",
        "Move to group\u{2026}",
        "Copy SOCKS URL",
        "Copy HTTP URL",
        "Copy both",
        "Delete",
    ];
    assert_eq!(
        menu, expected,
        "the row's menu opens with its own lever and its verbs"
    );
    // The menu's own words for the table's verbs.
    let menu_to_verb = [
        ("Test", "test"),
        ("Edit endpoint", "edit-endpoint"),
        ("Copy SOCKS URL", "copy-socks"),
        ("Copy HTTP URL", "copy-http"),
        ("Copy both", "copy-both"),
        ("Routing preset\u{2026}", "routing-preset"),
        ("Move to group\u{2026}", "move-to-group"),
        ("Delete", "delete"),
    ];
    for item in &menu {
        // The lever is `start` or `stop` by the row's state; the rest are
        // row verbs the table has under the menu's own words. Separators
        // render as rules and carry no label, so they are not in `menu`.
        let id = if item == lever {
            Some(if lever == "Stop" { "stop" } else { "start" })
        } else {
            menu_to_verb
                .iter()
                .find(|(label, _)| label == item)
                .map(|(_, id)| *id)
        };
        let id = id.unwrap_or_else(|| {
            panic!("the row's menu names {item}, which no verb in the table does")
        });
        assert!(listed.contains(&id), "the row's {id} is in the palette");
    }
    escape(&mut rt);
}

/// New: the open palette's right edge stops at its trigger's, the band's
/// Palette button, as any menu under a toolbar button does. It used to open
/// flush against the window's right edge, its border clipped, with no
/// margin.
#[test]
fn the_palette_hangs_under_its_trigger_not_the_window_edge() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    scenes::scene_running(&mut rt.state);
    rt.frame(1.0 / 60.0);
    press(&mut rt, "band-palette");
    let content = element(&rt, "palette-content").rect;
    let trigger = element(&rt, "band-palette").rect;
    let window = rt.window_viewport();
    assert!(
        (content[0] + content[2] - (trigger[0] + trigger[2])).abs() <= 0.5,
        "the list's right edge is the trigger's: list right {} vs trigger right {}",
        content[0] + content[2],
        trigger[0] + trigger[2]
    );
    assert!(
        content[0] + content[2] <= window.0 - 8.0,
        "and so it stops short of the window's edge: right {} in {window:?}",
        content[0] + content[2]
    );
}

/// New: the palette is a `Combobox` and modal while open.
#[test]
fn the_palette_is_a_combobox_and_modal_while_open() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    scenes::scene_running(&mut rt.state);
    rt.frame(1.0 / 60.0);

    press(&mut rt, "band-palette");
    assert!(rt.state.palette.is_open(), "the band's Palette opens it");
    assert!(
        built(&rt, "table") && built(&rt, "row-1"),
        "the table stands behind the palette"
    );

    // A combobox: its content is one dialog surface, a search field owns
    // the keyboard, and the options are a listbox under it.
    let content = element(&rt, "palette-content");
    assert_eq!(
        content.role, "dialog",
        "the open palette is one dialog surface"
    );
    assert!(content.label.is_some(), "and it is named");
    let search = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.focused)
        .expect("something has the keyboard");
    assert_eq!(search.role, "combobox", "the palette's search field has it");
    assert!(
        search.path.starts_with(&content.path),
        "and the field is the palette's"
    );
    let list = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.role == "listbox" && e.path.starts_with(&content.path))
        .expect("the options are a listbox");
    assert!(list.label.is_some(), "the list is named");
    let options = palette_options(&rt);
    assert!(
        options.iter().all(|e| e.path.starts_with(&list.path)),
        "every option stands in the list"
    );
    assert!(
        !options.is_empty(),
        "and the list shows its first rows: the whole list is the complete test's"
    );

    // Modal while open. A chord that is not the palette's own does nothing
    // behind it while it is open.
    rt.key(ctrl('n'));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.editor.is_none() && rt.state.palette.is_open(),
        "Ctrl+N behind the open palette opens no editor: editor={:?} palette={}",
        rt.state.editor,
        rt.state.palette.is_open()
    );
    // Escape is the palette's own key and closes it. The arrows are the
    // kit's combobox contract (a looping highlight) and are its tests' to
    // prove.
    escape(&mut rt);
    assert!(!rt.state.palette.is_open(), "Escape closes the palette");
    assert!(
        !built(&rt, "palette-content"),
        "and its surface leaves the tree"
    );

    // Open again: a press outside it closes it and selects no row.
    press(&mut rt, "band-palette");
    assert!(rt.state.palette.is_open());
    let row = element(&rt, "row-1");
    let (x, y) = (
        row.rect[0] + row.rect[2] / 2.0,
        row.rect[1] + row.rect[3] / 2.0,
    );
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.state.palette.is_open(),
        "a press outside the palette closes it"
    );
    assert_eq!(
        rt.state.table.selected_len(),
        0,
        "and the press selects nothing behind it"
    );

    // Closed, a chord acts again.
    rt.key(ctrl('n'));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.editor,
        Some(crate::EditorKind::Config),
        "with the palette closed, Ctrl+N opens the editor"
    );
}

/// New: Ctrl+K opens it, Ctrl+K again and Escape close it, and closing
/// hands the keyboard back to the palette's own control.
#[test]
fn ctrl_k_opens_it_and_escape_closes_it() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    scenes::scene_running(&mut rt.state);
    rt.frame(1.0 / 60.0);
    rt.update(|_, tx| tx.focus("table", true));
    rt.frame(1.0 / 60.0);

    rt.key(ctrl('k'));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.palette.is_open(), "Ctrl+K opens the palette");
    assert!(built(&rt, "palette-content"), "its list is on screen");

    rt.key(ctrl('k'));
    rt.frame(1.0 / 60.0);
    settle(&mut rt, 30);
    assert!(!rt.state.palette.is_open(), "Ctrl+K again closes it");
    assert!(
        !built(&rt, "palette-content"),
        "and its surface leaves the tree"
    );

    rt.key(ctrl('k'));
    rt.frame(1.0 / 60.0);
    escape(&mut rt);
    assert!(!rt.state.palette.is_open(), "Escape closes it");
    // The palette is the band's combobox: closed, the kit hands focus back
    // to its trigger, the band's Palette button, wherever it was opened
    // from. It never lands inside the closed palette.
    assert_eq!(
        rt.presented_focus_key(),
        Some("band-palette"),
        "and focus returns to the palette's own control"
    );
}

/// New: a verb that needs a selection says so instead of being disabled.
#[test]
fn a_verb_that_needs_a_selection_says_so_instead_of_being_disabled() {
    let mut rt = runtime_at((1100.0, 720.0), true);
    scenes::scene_running(&mut rt.state);
    rt.frame(1.0 / 60.0);
    rt.key(ctrl('k'));
    rt.frame(1.0 / 60.0);
    for verb in verbs::VERBS.iter().filter(|verb| verb.selection) {
        let option = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.role == "option" && e.label.as_deref() == Some(verb.name()))
            .unwrap_or_else(|| panic!("{} is listed", verb.name()));
        // Not disabled: a disabled row is inert to the keyboard and the
        // pointer, and the kit drops its handler, so a verb the user cannot
        // choose cannot tell them what it needs.
        assert!(!option.inert, "{} is not inert", verb.name());
        // It says what it needs, then its key, on the row's second line.
        let detail = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.role == "text"
                    && e.key.as_deref() == Some("description")
                    && e.path.starts_with(&option.path)
            })
            .and_then(|e| e.text)
            .unwrap_or_else(|| panic!("{} says nothing under its name", verb.name()));
        assert!(
            detail.starts_with(verb.needs()),
            "{} says what it needs: {detail:?}",
            verb.name()
        );
        assert!(
            detail.ends_with(&verb.label()),
            "{}'s key comes from the table: {detail:?}",
            verb.name()
        );
    }

    // Chosen with nothing selected, the status line names the next step,
    // and nothing is sent.
    choose(&mut rt, "start");
    let status = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("status-line"))
        .and_then(|e| e.text)
        .unwrap_or_default();
    assert!(
        status.starts_with("Start. Select a config to start it."),
        "{status}"
    );
}

/// One share link, the fixture the import preview opens on: a synthetic
/// id at `example.com`, as the import tests use.
const PREVIEW_LINK: &str = "vless://11111111-2222-4333-8444-555555555555@a.example.com:443#alpha";

/// The file that link is written to, for the import preview's opener.
fn preview_file() -> std::path::PathBuf {
    std::env::temp_dir().join("manyproxy-chord-behind-preview.txt")
}

/// New: a chord stops at every modal. With the config editor, the LAN
/// confirm, the import preview, the subscription manager or the presets
/// page open, `Ctrl+N` opens no editor behind it; closed, the chord acts
/// again. Each is opened the way a user reaches it.
#[test]
fn chords_stop_at_every_modal() {
    /// A modal: its name, how a user opens it, whether it is open, and how
    /// it is closed without doing what it asks.
    type Modal = (
        &'static str,
        fn(&mut Harness),
        fn(&Harness) -> bool,
        fn(&mut Harness),
    );
    std::fs::write(preview_file(), PREVIEW_LINK).expect("the fixture writes");
    let modals: [Modal; 5] = [
        (
            "the config editor",
            |h| {
                h.rt.update(|app, tx| app.open_editor_for_new(crate::EditorKind::Config, tx));
            },
            |h| h.rt.state.editor.is_some(),
            |h| h.rt.update(|app, _| app.close_editor()),
        ),
        (
            "the LAN confirm",
            |h| {
                h.click(&format!("row-{}", h.row("Beta").id));
                h.click("start-stop");
            },
            |h| h.rt.state.confirm.is_some(),
            |h| h.click("lan-confirm-cancel"),
        ),
        (
            "the import preview",
            |h| {
                h.rt.update(|app, tx| {
                    app.intake(
                        crate::forms::import::Intake::files(vec![preview_file()]),
                        tx,
                    );
                });
            },
            |h| h.rt.state.preview.is_some(),
            |h| h.rt.update(|app, _| app.close_import_preview()),
        ),
        (
            "the subscription manager",
            |h| h.rt.update(|app, tx| app.open_subscriptions(None, tx)),
            |h| h.rt.state.subscriptions_open,
            |h| h.rt.update(|app, _| app.close_subscriptions()),
        ),
        (
            "the presets page",
            |h| h.rt.update(|app, tx| app.open_presets(tx)),
            |h| h.rt.state.presets_open,
            |h| h.rt.update(|app, _| app.close_presets()),
        ),
    ];
    for (what, open, is_open, close) in modals {
        let mut h = Harness::new(library_at(10801));
        h.load();
        open(&mut h);
        settle(&mut h.rt, 30);
        assert!(is_open(&h), "{what} is open");
        // The chord changes nothing the window shows: not the modal, and
        // not what stands behind it.
        let before = modal_state(&h);
        h.rt.key(ctrl('n'));
        h.frame();
        assert_eq!(
            modal_state(&h),
            before,
            "Ctrl+N behind {what} changes nothing"
        );

        close(&mut h);
        settle(&mut h.rt, 30);
        assert!(!is_open(&h), "{what} is closed");
        h.rt.key(ctrl('n'));
        h.frame();
        assert_eq!(
            h.rt.state.editor,
            Some(crate::EditorKind::Config),
            "with {what} closed, Ctrl+N opens the editor again"
        );
    }
    let _ = std::fs::remove_file(preview_file());
}

/// What the surfaces a verb can open or change show, as one labelled line:
/// the editor and the first words of its draft, whether a confirm or the
/// preview is open, the sheet, the preset surfaces, and the status line. A
/// chord that was stopped leaves all of it as it was.
fn modal_state(h: &Harness) -> String {
    let app = &h.rt.state;
    format!(
        "editor={:?}|name={:?}|server={:?}|confirm={}|preview={}|sheet={}|presets={}|subscriptions={}|attach={:?}|notice={:?}",
        app.editor,
        app.form.name.text,
        app.form.server.text,
        app.confirm.is_some(),
        app.preview.is_some(),
        app.sheet,
        app.presets_open,
        app.subscriptions_open,
        app.attaching,
        notice_text(&h.rt),
    )
}

/// New: for each row of `VERBS`, the key path and the click path produce
/// one state digest.
#[test]
fn every_chord_reaches_the_same_state_as_its_click_path() {
    let verbs: Vec<&verbs::Verb> = verbs::VERBS
        .iter()
        // The palette's own chord opens the palette: its click is the
        // band's button, and the test below it is the palette's own.
        .filter(|verb| verb.id != "palette")
        .collect();
    let mut driven = Vec::new();
    // A verb with no chord has one path, the palette's; there is no chord
    // to compare it with.
    let mut palette_only = Vec::new();
    let mut table_only = Vec::new();
    for verb in verbs {
        if verb.parsed().is_none() {
            palette_only.push(verb.id);
            continue;
        }
        if !verb.palette {
            // The kit's table takes the chord itself and offers no writer
            // for a set of many: there is no click path to compare.
            table_only.push(verb.id);
            continue;
        }
        // The key path, on a fresh harness with one row selected so a
        // selection verb has something to act on.
        let by_key = {
            let mut h = Harness::new(library());
            h.load();
            select_first(&mut h);
            h.rt.key(chord_of(verb));
            // A key's handler runs on the next frame: the chord's job is
            // sent then, and not before.
            h.frame();
            h.run_jobs();
            digest(&h)
        };
        // The click path: the control the window has for the verb, where
        // it has one; else its row in the palette.
        let by_click = {
            let mut h = Harness::new(library());
            h.load();
            select_first(&mut h);
            match twin(verb.id) {
                Some(control) if built(&h.rt, control) => h.click(control),
                _ => {
                    h.rt.key(ctrl('k'));
                    h.frame();
                    choose(&mut h.rt, verb.id);
                }
            }
            h.run_jobs();
            digest(&h)
        };
        if by_key != by_click {
            panic!(
                "{}: the chord and its click reach different states\n  chord: {by_key}\n  click: {by_click}",
                verb.id
            );
        }
        driven.push(verb.id);
    }
    // The copy verbs' effect is the status line and the clipboard, which
    // the digest leaves out. Both routes say the same line and write the
    // bind-only URL (never any secret material from `params`) to the board.
    let canary_store = || {
        let mut store = Store::open_in_memory().expect("in-memory store opens");
        store
            .add(manyproxy_core::NewConfig {
                name: "Alpha".to_owned(),
                protocol: "shadowsocks".to_owned(),
                params: Secret::new(
                    r#"{"type":"shadowsocks","server":"203.0.113.7","server_port":8388,"method":"aes-128-gcm","password":"CANARY-COPY-SECRET-7766"}"#,
                ),
                group: "work".to_owned(),
                bind_ip: "127.0.0.1".to_owned(),
                port: "10801".to_owned(),
            })
            .expect("the row adds");
        store
    };
    for id in ["copy-socks", "copy-http", "copy-both"] {
        let verb = verbs::VERBS
            .iter()
            .find(|verb| verb.id == id)
            .expect("a copy verb");
        let board = rune::clipboard::memory();
        let mut by_row = Harness::new(canary_store());
        by_row.rt.use_clipboard(&board);
        by_row.load();
        select_first(&mut by_row);
        by_row.rt.key(ctrl('k'));
        by_row.frame();
        choose(&mut by_row.rt, id);
        let row_line = notice_text(&by_row.rt);
        assert_eq!(
            row_line.as_deref(),
            Some("Copied Alpha's URL"),
            "{id}: the palette row says what it copied"
        );
        let copied = board
            .text()
            .map(|text| text.to_string())
            .unwrap_or_default();
        let expected = match id {
            "copy-socks" => "socks5://127.0.0.1:10801".to_owned(),
            "copy-http" => "http://127.0.0.1:10801".to_owned(),
            _ => "socks5://127.0.0.1:10801\nhttp://127.0.0.1:10801".to_owned(),
        };
        assert_eq!(
            copied, expected,
            "{id}: the board holds the bind-only URL, never secret material"
        );
        assert!(
            !copied.contains("CANARY-COPY-SECRET-7766") && !copied.contains("8388"),
            "{id}: no credential leaked onto the clipboard: {copied}"
        );
        // Ctrl+U is the one copy chord; it copies the SOCKS URL.
        if id == "copy-socks" {
            let key_board = rune::clipboard::memory();
            let mut by_key = Harness::new(canary_store());
            by_key.rt.use_clipboard(&key_board);
            by_key.load();
            select_first(&mut by_key);
            by_key.rt.key(chord_of(verb));
            by_key.frame();
            assert_eq!(
                notice_text(&by_key.rt).as_deref(),
                row_line.as_deref(),
                "{id}: the chord says the same"
            );
            assert_eq!(
                key_board.text().map(|text| text.to_string()).as_deref(),
                Some("socks5://127.0.0.1:10801"),
                "{id}: the chord writes the same bind-only URL"
            );
        }
    }
    assert!(
        driven.contains(&"add") && driven.contains(&"settings") && driven.contains(&"console"),
        "the chords were driven: {driven:?}"
    );
    // Every verb is accounted for by exactly one route: compared, reached
    // only by the palette, or the table's own chord.
    let no_chord: Vec<&str> = verbs::VERBS
        .iter()
        .filter(|verb| verb.parsed().is_none())
        .map(|verb| verb.id)
        .collect();
    assert_eq!(
        palette_only, no_chord,
        "the verbs with no chord went through the palette"
    );
    assert_eq!(
        table_only,
        ["select-all"],
        "one chord is the kit's table's own"
    );
    assert_eq!(
        driven.len() + palette_only.len() + table_only.len() + 1,
        verbs::VERBS.len(),
        "every verb but the palette's own was driven by one route"
    );
}

/// The control that does a verb's work where the window has one beside its
/// palette row: the chord is compared against it. A verb not listed here is
/// compared against its row in the palette.
fn twin(id: &str) -> Option<&'static str> {
    match id {
        "start" | "stop" => Some("start-stop"),
        "test" => Some("inspector-test"),
        "copy-socks" => Some("copy-socks"),
        "copy-http" => Some("copy-http"),
        "edit-endpoint" => Some("edit"),
        "delete" => Some("batch-delete"),
        "add" => Some("add-action"),
        "import" => Some("import-action"),
        "search" => Some("filter-search"),
        "refresh" => Some("source-refresh"),
        "stop-testing" => Some("engine-stop-testing"),
        "console" => Some("console-toggle"),
        "nav" => Some("sidebar-toggle"),
        "columns" => Some("columns-action"),
        "presets" => Some("nav-presets"),
        "subscriptions" => Some("source-manage"),
        "settings" => Some("nav-settings"),
        "shortcuts" => Some("engine-help"),
        _ => None,
    }
}

/// The key event a verb's chord is.
fn chord_of(verb: &verbs::Verb) -> KeyEvent {
    let chord = verb
        .parsed()
        .unwrap_or_else(|| panic!("{} binds a key", verb.id));
    let mut mods = Mods::default();
    let key = match chord.key() {
        rune::ChordKey::Char(c) => Key::Command(c),
        rune::ChordKey::Function(n) => Key::Function(n),
        rune::ChordKey::Delete => Key::Delete,
        rune::ChordKey::Escape => Key::Escape,
        other => panic!("{}: the test sends no key for {other:?}", verb.id),
    };
    // The platform's primary modifier alone: `Chord::matches_on` wants the
    // same keys held, no more and no fewer, and ctrl+cmd reads as two on
    // macOS (see `primary_mods`).
    if chord.has(rune::ChordMod::Primary) || chord.has(rune::ChordMod::Ctrl) {
        let primary = primary_mods();
        mods.cmd = primary.cmd;
        mods.ctrl = primary.ctrl;
    }
    if chord.has(rune::ChordMod::Shift) {
        mods.shift = true;
    }
    KeyEvent { key, mods }
}

/// Selects the first row, so a selection verb has its selection.
fn select_first(h: &mut Harness) {
    h.click("row-1");
    assert_eq!(h.rt.state.table.selected_len(), 1);
}

impl Harness {
    /// The open library, as the worker holds it.
    fn store(&self) -> &Store {
        let Some(Ok(store)) = self.worker.library.as_ref() else {
            panic!("the library is open");
        };
        store
    }

    /// The open library, for a write the worker would make.
    fn store_mut(&mut self) -> &mut Store {
        let Some(Ok(store)) = self.worker.library.as_mut() else {
            panic!("the library is open");
        };
        store
    }

    /// The text size the store holds, read the way the worker reads it.
    fn stored_text_size(&mut self) -> u32 {
        self.store().text_size().percent()
    }
}

/// Old `tests/library.rs` (`action_table_is_the_single_source`): `verbs::VERBS`
/// is the one source of truth. Every verb id is unique, every non-empty chord
/// parses cleanly, and no two verbs bind the same parsed chord.
#[test]
fn no_verb_id_or_chord_is_duplicated() {
    let mut ids = std::collections::HashSet::new();
    let mut chords = std::collections::HashSet::new();
    for verb in verbs::VERBS {
        assert!(
            ids.insert(verb.id),
            "duplicate verb id `{}` in verbs::VERBS",
            verb.id
        );
        if !verb.chord.is_empty() {
            let parsed = verb.parsed().unwrap_or_else(|| {
                panic!("verb `{}` has unparseable chord `{}`", verb.id, verb.chord)
            });
            assert!(
                chords.insert(parsed),
                "duplicate chord `{}` (verb `{}`) in verbs::VERBS",
                verb.chord,
                verb.id
            );
        }
    }
    assert!(!ids.is_empty(), "verbs::VERBS is non-empty");
}

/// New: every icon-only button (a `button` with no text child) across the
/// shell, inspector, console, and column sheet carries a non-empty accessible
/// name in the runtime's a11y tree.
#[test]
fn every_icon_only_control_has_an_accessible_name() {
    fn check_buttons(node: &rune::rune_json::Value, scene: &str, checked: &mut usize) {
        if node.get("role").and_then(rune::rune_json::Value::as_str) == Some("button") {
            let has_text = node
                .get("children")
                .and_then(rune::rune_json::Value::as_array)
                .is_some_and(|children| {
                    children.iter().any(|child| {
                        matches!(
                            child.get("role").and_then(rune::rune_json::Value::as_str),
                            Some("text") | Some("label") | Some("text_run")
                        ) || child
                            .get("name")
                            .and_then(rune::rune_json::Value::as_str)
                            .is_some_and(|v| !v.trim().is_empty())
                    })
                });
            if !has_text {
                *checked += 1;
                let key = node
                    .get("key")
                    .and_then(rune::rune_json::Value::as_str)
                    .unwrap_or("<unkeyed>");
                let name = node
                    .get("name")
                    .and_then(rune::rune_json::Value::as_str)
                    .unwrap_or("");
                assert!(
                    !name.trim().is_empty(),
                    "{scene}: icon-only button `{key}` has no accessible name: {node}"
                );
            }
        }
        if let Some(children) = node
            .get("children")
            .and_then(rune::rune_json::Value::as_array)
        {
            for child in children {
                check_buttons(child, scene, checked);
            }
        }
    }

    let mut total = 0usize;

    // 1. Shell + table (row reserve icon buttons, engine bar `?`).
    {
        let mut h = Harness::new(library());
        h.load();
        h.click("row-1");
        h.frame();
        let json = h.rt.accessibility_json();
        check_buttons(&json, "shell", &mut total);
    }

    // 2. Inspector (copy-socks, copy-http icon buttons).
    {
        let mut h = Harness::new(library());
        h.load();
        h.click("row-1");
        h.rt.update(|app, _| app.inspector.set_open(true));
        for _ in 0..30 {
            h.frame();
        }
        let json = h.rt.accessibility_json();
        check_buttons(&json, "inspector", &mut total);
    }

    // 3. Console open on Connections (the destination buttons there carry text).
    {
        let mut h = Harness::new(library());
        h.load();
        h.click("row-1");
        h.rt.update(|app, _| {
            app.engine = Engine::Ready;
            app.console_open = true;
            app.console_scope = ConsoleScope::All;
            app.console_tab = ConsoleTab::Connections;
        });
        for _ in 0..30 {
            h.frame();
        }
        let json = h.rt.accessibility_json();
        check_buttons(&json, "console", &mut total);
    }

    // 4. Column sheet (per-column Move up / Move down icon buttons).
    {
        let mut h = Harness::new(library());
        h.load();
        h.click("columns-action");
        for _ in 0..30 {
            h.frame();
        }
        let json = h.rt.accessibility_json();
        check_buttons(&json, "column-sheet", &mut total);
    }

    assert!(
        total >= 10,
        "expected at least 10 icon-only buttons audited across shell/inspector/console/sheet, got {total}"
    );
}
