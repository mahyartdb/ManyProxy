//! Settings: the page from the nav, and the stored settings it edits.
//!
//! Belongs: every stored setting as one value, the words each card says,
//! and how a setting reaches the store (through the worker, never in a
//! handler). Not here: the accent fills and the text-size stops
//! ([`crate::appearance`]), the colour literals ([`crate::palette`]), or the
//! verb table the Shortcuts section lists ([`crate::verbs`]).

use std::collections::HashSet;

use manyproxy_core::{
    clamp_log_max_lines, Accent, CloseAction, Density, Store, StoreError, TextSize, MAX_LOG_RECORDS,
};

use rune::{col, el, row, text, El, TextEdit, Tx};
use rune_i18n::Key;
use rune_kit::{Collapsible, Kit, SegmentedControl, Slider, Switch, TextInput};

use crate::appearance::{accent_swatch, Appearance};
use crate::dialog::{field_control, labelled_input};
use crate::t;
use crate::tk;
use crate::verbs::VERBS;
use crate::App;

/// The key a card is known by: its element key, its search term, and the
/// name a test reads. One namespace, in the order the sections list them.
pub type CardId = &'static str;

/// The passive update check's stored key. Core has no setter: the key is the
/// one the previous interface wrote, so a library carried over keeps its
/// choice. This build reads it for that day and offers no control, and
/// writes none: nothing can check for updates.
pub const META_PASSIVE_UPDATE_CHECK: &str = "passive_update_check_enabled";

/// One change to a stored setting, as a control makes it. It is sent whole
/// to the worker, which writes that one setting and reads every setting
/// back; the window shows what came back.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Appearance(Appearance),
    Accent(Accent),
    TextSize(TextSize),
    Density(Density),
    RestoreRunning(bool),
    CloseAction(CloseAction),
    ShowTrayIcon(bool),
    /// The probe timeout, in seconds: core's 1 to 60.
    ProbeTimeout(u64),
    /// The kept-log cap: core's 500 to 50,000.
    LogMaxLines(usize),
    /// The URL every probe fetches. Empty puts the default URL back.
    TestUrl(String),
}

impl Setting {
    /// The card that sets this.
    pub fn card(&self) -> CardId {
        match self {
            Setting::Appearance(_) => "appearance",
            Setting::Accent(_) => "accent",
            Setting::TextSize(_) => "text-size",
            Setting::Density(_) => "density",
            Setting::RestoreRunning(_) => "restore",
            Setting::CloseAction(_) => "close-button",
            Setting::ShowTrayIcon(_) => "tray-icon",
            Setting::ProbeTimeout(_) => "probe-timeout",
            Setting::LogMaxLines(_) => "console-ring",
            Setting::TestUrl(_) => "test-url",
        }
    }

    /// Whether a control that fires often sets this, so its save waits for
    /// the value to rest: a slider drag across the band writes one value.
    pub fn debounced(&self) -> bool {
        matches!(self, Setting::TextSize(_))
    }

    /// Judges this setting before anything is sent, and trims a text one. An
    /// empty text value is the default again; any other must satisfy its
    /// rule. The refusal is a sentence the card shows under its field.
    pub fn judge(self) -> Result<Setting, String> {
        match self {
            Setting::TestUrl(url) => {
                let trimmed = url.trim();
                if trimmed.is_empty() {
                    Ok(Setting::TestUrl(String::new()))
                } else {
                    normalize_test_url(trimmed)
                        .map(Setting::TestUrl)
                        .map_err(str::to_owned)
                }
            }
            other => Ok(other),
        }
    }
}
/// The stored settings as the worker last read them, the window's
/// appearance among them. Every value here is the store's own default until
/// the first reply says otherwise.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub appearance: Appearance,
    pub accent: Accent,
    pub text_size: TextSize,
    /// The row density the store holds. The window's live density is `App`'s
    /// own field; a read of the store lands it there.
    pub density: Density,
    pub restore_running: bool,
    pub close_action: CloseAction,
    pub show_tray_icon: bool,
    pub probe_timeout_secs: u64,
    pub log_max_lines: usize,
    /// The legacy `passive_update_check_enabled` key, kept for a feed
    /// reader this build does not have: nothing offers a control for it.
    pub passive_update_check: bool,
    /// The stored test URL, empty when the default is in force.
    pub test_url: String,
    /// The locale the store names, empty when it names none and the
    /// system's decides. Read, never written: no control sets it yet.
    pub locale: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            appearance: Appearance::Dark,
            accent: Accent::Blue,
            text_size: TextSize::DEFAULT,
            density: Density::default(),
            restore_running: false,
            close_action: CloseAction::Tray,
            show_tray_icon: true,
            probe_timeout_secs: manyproxy_core::DEFAULT_PROBE_TIMEOUT_SECS,
            log_max_lines: MAX_LOG_RECORDS,
            passive_update_check: true,
            test_url: String::new(),
            locale: String::new(),
        }
    }
}
/// What closing the window does with the stored choice: with the tray icon
/// off there is nothing to hide to, so closing always quits and the choice
/// waits, unsaid, for the icon to come back.
pub fn effective_close_action(settings: &Settings) -> CloseAction {
    if settings.show_tray_icon {
        settings.close_action
    } else {
        CloseAction::Quit
    }
}

/// Why the close-button card is unavailable, with the tray icon off.
pub const CLOSE_WITHOUT_TRAY: &str = "The tray icon is off, so closing always quits.";

/// The typed log cap: a whole number, with or without thousands commas,
/// clamped to core's window. `None` when it is not a whole number.
pub fn parse_log_cap(raw: &str) -> Option<usize> {
    let digits = raw.trim().replace(',', "");
    if digits.is_empty() {
        return None;
    }
    digits.parse::<usize>().ok().map(clamp_log_max_lines)
}

/// The typed probe timeout: a whole number of seconds in core's window, as
/// the store's own setter judges it.
pub fn parse_probe_timeout(raw: &str) -> Option<u64> {
    raw.trim().parse::<u64>().ok().filter(|secs| {
        (manyproxy_core::MIN_PROBE_TIMEOUT_SECS..=manyproxy_core::MAX_PROBE_TIMEOUT_SECS)
            .contains(secs)
    })
}

/// What the user is told a test URL must be: http or https, with a host.
/// The one rule the previous interface applied, kept.
pub fn normalize_test_url(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("The test URL is empty.");
    }
    let rest = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .ok_or("The test URL starts with http:// or https://.")?;
    let host = rest.split('/').next().unwrap_or("").trim();
    if host.is_empty() {
        return Err("The test URL has no host.");
    }
    Ok(trimmed.to_owned())
}

/// The test URL as the inspector shows it: the stored one, or core's default.
pub fn effective_test_url(stored: &str) -> &str {
    if stored.trim().is_empty() {
        manyproxy_core::DEFAULT_TEST_URL
    } else {
        stored.trim()
    }
}

/// A card: what a setting is called, why it matters, and its control.
///
/// The line under the name is the consequence, never a restatement. It says
/// what changes and never opens with "Enable", "Allow" or "Configure"; it is
/// wrapped, never cut: a line that is cut does not say why.
pub struct Card {
    pub id: CardId,
    pub section: Section,
    pub name: Key,
    pub why: Key,
    pub control: Control,
}

impl Card {
    /// The card's name, in the current locale.
    pub fn name(&self) -> &'static str {
        crate::i18n::text(self.name)
    }

    /// The card's why, in the current locale.
    pub fn why(&self) -> &'static str {
        crate::i18n::text(self.why)
    }
}

/// What a card's control is.
pub enum Control {
    /// Two or three named choices, the chosen one's index. The labels are
    /// catalogue keys, resolved when the control is built.
    Segments(&'static [Key]),
    /// The seven accent swatches.
    Swatches,
    /// A switch.
    Switch,
    /// A stepped slider over the text sizes, its value in percent.
    Stepped,
    /// One line of text, with a hint shown while the field is empty.
    Text(Hint),
}

/// What a text card shows while its field is empty.
pub enum Hint {
    /// A catalogue key.
    Key(Key),
    /// Core's default test URL: data the user compares against, not copy.
    DefaultTestUrl,
}

/// The sections, grouped by what the user is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Appearance,
    Behaviour,
    Network,
    Shortcuts,
}

impl Section {
    pub const ALL: [Section; 4] = [
        Section::Appearance,
        Section::Behaviour,
        Section::Network,
        Section::Shortcuts,
    ];

    pub fn title(self) -> Key {
        match self {
            Section::Appearance => tk!("section.appearance"),
            Section::Behaviour => tk!("section.behaviour"),
            Section::Network => tk!("section.network"),
            Section::Shortcuts => tk!("section.shortcuts"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            // A section and its first card would both be `settings-
            // appearance`: a key each, so the two never collide.
            Section::Appearance => "settings-section-appearance",
            Section::Behaviour => "settings-section-behaviour",
            Section::Network => "settings-section-network",
            Section::Shortcuts => "settings-section-shortcuts",
        }
    }
}

/// The cards, in the voice. The six the task file gives are its copy,
/// verbatim. The cards the old interface had and the inventory names
/// (density, the tray icon, the test URL and timeout, the console's kept
/// lines) carry a line written for this page.
pub const CARDS: &[Card] = &[
    // Appearance.
    Card {
        id: "appearance",
        section: Section::Appearance,
        name: tk!("card.appearance.name"),
        why: tk!("card.appearance.why"),
        control: Control::Segments(&[
            tk!("card.appearance.option.system"),
            tk!("card.appearance.option.light"),
            tk!("card.appearance.option.dark"),
        ]),
    },
    Card {
        id: "accent",
        section: Section::Appearance,
        name: tk!("card.accent.name"),
        why: tk!("card.accent.why"),
        control: Control::Swatches,
    },
    Card {
        id: "text-size",
        section: Section::Appearance,
        name: tk!("card.text-size.name"),
        why: tk!("card.text-size.why"),
        control: Control::Stepped,
    },
    Card {
        id: "density",
        section: Section::Appearance,
        name: tk!("card.density.name"),
        why: tk!("card.density.why"),
        control: Control::Segments(&[
            tk!("card.density.option.comfortable"),
            tk!("card.density.option.compact"),
        ]),
    },
    // Behaviour.
    Card {
        id: "tray-icon",
        section: Section::Behaviour,
        name: tk!("card.tray-icon.name"),
        why: tk!("card.tray-icon.why"),
        control: Control::Switch,
    },
    Card {
        id: "close-button",
        section: Section::Behaviour,
        name: tk!("card.close-button.name"),
        why: tk!("card.close-button.why"),
        control: Control::Segments(&[
            tk!("card.close-button.option.tray"),
            tk!("card.close-button.option.quit"),
        ]),
    },
    Card {
        id: "restore",
        section: Section::Behaviour,
        name: tk!("card.restore.name"),
        why: tk!("card.restore.why"),
        control: Control::Switch,
    },
    Card {
        id: "console-ring",
        section: Section::Behaviour,
        name: tk!("card.console-ring.name"),
        why: tk!("card.console-ring.why"),
        control: Control::Text(Hint::Key(tk!("card.console-ring.placeholder"))),
    },
    // Network.
    Card {
        id: "test-url",
        section: Section::Network,
        name: tk!("card.test-url.name"),
        why: tk!("card.test-url.why"),
        control: Control::Text(Hint::DefaultTestUrl),
    },
    Card {
        id: "probe-timeout",
        section: Section::Network,
        name: tk!("card.probe-timeout.name"),
        why: tk!("card.probe-timeout.why"),
        control: Control::Text(Hint::Key(tk!("card.probe-timeout.placeholder"))),
    },
];

/// The store seam.
impl Settings {
    /// Every stored setting, as the store holds them. A row that is missing
    /// or corrupt reads as the store's own default, through its getter; the
    /// appearance's default is Dark, the mode every library shipped with.
    pub fn read(store: &Store) -> Settings {
        Settings {
            appearance: Appearance::from_stored(&store.appearance()),
            accent: store.accent(),
            text_size: store.text_size(),
            density: store.row_density(),
            restore_running: store.restore_running(),
            close_action: store.close_action(),
            show_tray_icon: store.show_tray_icon(),
            probe_timeout_secs: store.probe_timeout_secs(),
            log_max_lines: store.log_max_lines(),
            passive_update_check: store
                .get_meta(META_PASSIVE_UPDATE_CHECK)
                .map(|value| value.as_deref() != Some("0"))
                .unwrap_or(true),
            test_url: store.test_url().unwrap_or_default(),
            // An unreadable row is no choice: the system's locale decides.
            locale: store
                .get_meta(crate::i18n::LOCALE_META_KEY)
                .ok()
                .flatten()
                .unwrap_or_default(),
        }
    }
}
/// Writes one setting. A text setting's empty value clears the store's row,
/// so the default is in force again rather than stored as empty.
pub fn write(store: &mut Store, setting: &Setting) -> Result<(), StoreError> {
    match setting {
        Setting::Appearance(appearance) => store.set_appearance(appearance.stored()),
        Setting::Accent(accent) => store.set_accent(*accent),
        Setting::TextSize(size) => store.set_text_size(*size),
        Setting::Density(density) => store.set_row_density(*density),
        Setting::RestoreRunning(on) => store.set_restore_running(*on),
        Setting::CloseAction(action) => store.set_close_action(*action),
        Setting::ShowTrayIcon(show) => store.set_show_tray_icon(*show),
        Setting::ProbeTimeout(secs) => store.set_probe_timeout_secs(*secs),
        Setting::LogMaxLines(cap) => store.set_log_max_lines(*cap),
        Setting::TestUrl(url) if url.trim().is_empty() => store.clear_test_url(),
        Setting::TestUrl(url) => store.set_test_url(url.trim()),
    }
}

/// The page's own state: what the user folded, typed and searched. It lives
/// on `App` whether or not the page shows, so a field's accessor is always
/// valid, as the config form's draft does.
#[derive(Clone, Debug, Default)]
pub struct Page {
    /// The sections the user folded shut. Every section starts open.
    pub folded: HashSet<Section>,
    /// The search field's text, kept beside its query so the caret survives a
    /// repaint.
    pub search: TextEdit,
    /// The text cards' fields, as every field in the window is: the model
    /// the field edits, always there for its accessor. Each shows the
    /// stored value until the user types, keeps what the user typed until
    /// it is committed, and takes the store's value back when a save lands.
    pub test_url: TextEdit,
    pub probe_timeout: TextEdit,
    pub console_ring: TextEdit,
    /// The text cards the user has typed in and not committed, as a form's
    /// touched fields: a store answer leaves their words alone.
    pub touched: HashSet<CardId>,
    /// The card to put the keyboard on when the page shows.
    pub focus: Option<CardId>,
    /// The section the page shows on, scrolled into view.
    pub at: Option<Section>,
    /// A card's refusal, under its control, until its next write lands.
    pub failure: Option<(CardId, String)>,
}

impl Page {
    /// What the page does as it mounts, once its elements are built: puts
    /// the keyboard on its card, or on the section's header for a section
    /// with none, and opens with that section's header at the top of the
    /// page's scroll. The scroll is placed from the layout of this change
    /// and asked after the focus, whose own reveal would put the card at
    /// the top and the section's header out of sight.
    pub fn on_show(&mut self, tx: &mut Tx) {
        match self.focus.take() {
            Some(card) => tx.focus(card_focus_key(card), false),
            None => {
                if let Some(section) = self.at {
                    tx.focus(section.key(), false);
                }
            }
        }
        if let Some(section) = self.at {
            tx.scroll_key_to(section.key(), 0.0);
        }
    }

    /// The field of a text card.
    pub fn draft(&self, card: CardId) -> &TextEdit {
        match card {
            "test-url" => &self.test_url,
            "probe-timeout" => &self.probe_timeout,
            _ => &self.console_ring,
        }
    }

    /// The field of a text card, for its `on_edit` accessor.
    pub fn draft_mut(&mut self, card: CardId) -> &mut TextEdit {
        match card {
            "test-url" => &mut self.test_url,
            "probe-timeout" => &mut self.probe_timeout,
            _ => &mut self.console_ring,
        }
    }

    /// Puts the store's values in the text cards' fields, when the window
    /// reads the store or a save lands: every field but a touched one, as a
    /// form's draft is prefilled. A touched field holds typing the user has
    /// not committed, and stays theirs until a commit clears the touch.
    pub fn take_stored(&mut self, stored: &Settings) {
        for (card, value) in [
            ("test-url", stored.test_url.clone()),
            ("probe-timeout", stored.probe_timeout_secs.to_string()),
            ("console-ring", stored.log_max_lines.to_string()),
        ] {
            if self.touched.contains(card) {
                continue;
            }
            let draft = self.draft_mut(card);
            if draft.text != value {
                draft.replace_text(value);
            }
        }
    }

    /// Whether the search keeps a card: every word of the query is in its
    /// name or its line, so more words narrow and never widen.
    pub fn matches(&self, card: &Card) -> bool {
        let query = self.search.text.trim().to_lowercase();
        if query.is_empty() {
            return true;
        }
        let haystack = format!("{} {} {}", card.name(), card.why(), card.id).to_lowercase();
        query
            .split_whitespace()
            .all(|token| haystack.contains(token))
    }
}

/// The page: one card with a search field in its header, the sections
/// stacked inside it, and the footer. One column, full width, at every
/// window width.
///
/// `layer` takes the overlays the page opens (none today: a text field's
/// own menu is the kit's). The page is not a dialog; it stands where the
/// table stands while the nav's `Settings` is selected.
pub fn page(app: &App, kit: &'static Kit, _layer: &mut Vec<El>) -> El {
    let query = app.settings_page.search.text.clone();
    let searching = !query.trim().is_empty();
    let mut sections = col().key("settings-sections").w_full().gap(8.0);
    let (mut shown, mut total) = (0usize, 0usize);
    for section in Section::ALL {
        // The count is of settings: the cards. The Shortcuts section shows
        // while a command matches, and its rows are commands, not settings.
        total += cards_in(section).count();
        // A search that keeps none of a section's rows takes its header with
        // it, so the column reads as the search's result.
        let kept: Vec<&Card> = cards_in(section)
            .filter(|card| app.settings_page.matches(card))
            .collect();
        if searching && kept.is_empty() && section != Section::Shortcuts {
            continue;
        }
        if searching && section == Section::Shortcuts && !shortcuts_match(&query) {
            continue;
        }
        shown += kept.len();
        sections = sections.child(section_el(app, kit, section, &kept, searching));
    }
    if searching && shown == 0 {
        sections = sections.child(
            text(format!(
                "No setting matches \u{201c}{}\u{201d}.",
                query.trim()
            ))
            .key("settings-no-match")
            .font(kit.ty.ui)
            .color(kit.c.text_muted)
            .wrap(),
        );
    }
    // The search field and the count stand above the page's scroll, so they
    // are on screen wherever in the page the user is: a search field that
    // scrolled away would be no use on a page this long.
    col()
        .key("settings")
        .w_full()
        .h_full()
        .min_h(0.0)
        .px(20.0)
        .pt(12.0)
        .pb(12.0)
        .gap(12.0)
        .child(header(app, kit, shown, total, searching))
        .child(
            // A column, as the inspector's viewport is: a plain element
            // sizes its child to its own height, and the page would have
            // nothing to scroll.
            col()
                .key("settings-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(sections),
        )
        .child(footer(kit))
        .on_mount(|app: &mut App, tx: &mut Tx| app.settings_page.on_show(tx))
}

/// How many rows a section lists: its cards, or every verb for Shortcuts.
fn rows_in(section: Section) -> usize {
    if section == Section::Shortcuts {
        VERBS.len()
    } else {
        cards_in(section).count()
    }
}

/// Whether the search keeps the Shortcuts section: a verb's name or its
/// key reads as the query.
fn shortcuts_match(query: &str) -> bool {
    let tokens: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    VERBS.iter().any(|verb| {
        let haystack = format!("{} {} {}", verb.name(), verb.label(), verb.chord).to_lowercase();
        tokens.iter().all(|token| haystack.contains(token))
    })
}

/// The header row: the search field, and how many cards it keeps of how
/// many.
fn header(app: &App, kit: &'static Kit, shown: usize, total: usize, searching: bool) -> El {
    let count = if searching {
        format!("{shown} of {total}")
    } else {
        format!("{total} settings")
    };
    row()
        .key("settings-header")
        .w_full()
        .h(crate::shell::SLOT)
        .gap(12.0)
        .center_y()
        .child(
            field_control(
                "settings-search",
                TextInput::new(&app.settings_page.search)
                    .label(t!("settings.search"))
                    .placeholder(t!("settings.search"))
                    .leading_icon(kit.glyph.search)
                    .width(None)
                    .on_edit(|app: &mut App| &mut app.settings_page.search)
                    .build(kit),
            )
            .grow(1.0)
            .min_w(0.0)
            .max_w(360.0),
        )
        .child(
            text(count)
                .key("settings-count")
                .role("status")
                .font(kit.ty.mono.features("'tnum' 1"))
                .color(kit.c.text_muted),
        )
}

/// One section: the kit's `Collapsible`, its title, a count chip only when
/// it lists five or more rows, and its body while open.
fn section_el(
    app: &App,
    kit: &'static Kit,
    section: Section,
    kept: &[&Card],
    searching: bool,
) -> El {
    let rows = rows_in(section);
    let open = searching || !app.settings_page.folded.contains(&section);
    let mut collapsible = Collapsible::new(crate::i18n::text(section.title()), open)
        .arrow_always()
        .on_toggle(move |app: &mut App| {
            if !app.settings_page.folded.remove(&section) {
                app.settings_page.folded.insert(section);
            }
        });
    // A count chip appears only on a section with five or more rows:
    // "Appearance 3" is a number the user does not need.
    if rows >= COUNT_CHIP_FROM {
        collapsible = collapsible.trailing(
            rune_kit::Badge::new(rows.to_string())
                .a11y_label(rows.to_string())
                .build(kit)
                .key("settings-count-chip")
                .a11y_hidden(),
        );
    }
    if open {
        // The body is the section's one column of rows: the width every
        // card fills, so a dependent card's indent is taken out of it.
        let mut body = col()
            .key("settings-rows")
            .w_full()
            .gap(8.0)
            .pt(4.0)
            .pb(12.0);
        match section {
            Section::Shortcuts => body = body.child(shortcuts(kit)),
            _ => {
                for card in kept {
                    // A dependent card sits under its parent: indented by a
                    // row whose spacer takes the indent out of the card's
                    // width, so it is never wider than the card above it.
                    let built = card_el(app, kit, card);
                    body = body.child(if dependent_on(card).is_some() {
                        row()
                            .key(format!("settings-{}-indent", card.id))
                            .w_full()
                            .child(el().w(DEPENDENT_INDENT).a11y_hidden())
                            .child(built.grow(1.0).min_w(0.0))
                    } else {
                        built
                    });
                }
            }
        }
        collapsible = collapsible.child(body);
    }
    collapsible.build(kit).key(section.key())
}

/// The fewest rows a section lists before its header carries a count chip.
pub const COUNT_CHIP_FROM: usize = 5;

/// One card: its name, the line that says why, and its control. A switch
/// sits at the card's top-right; any other control sits under its line,
/// left-aligned with the text. One column, full width.
///
/// The text column is the card's one growing child, with a zero minimum, so
/// the line wraps at the card's edge whatever the window's width and never
/// runs past it: a cut line does not say why.
///
/// Missing kit feature: an icon set for settings. A drawn square read as an
/// unchecked checkbox beside every name, so no icon stands at the left until
/// the kit has one.
fn card_el(app: &App, kit: &'static Kit, card: &Card) -> El {
    let disabled_reason = dependency(app, card);
    let value = card_value(app, card);
    let muted = disabled_reason.is_some();
    let mut text_col = col()
        .key("settings-card-text")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .child(
            text(card.name())
                .key("settings-card-name")
                .font(kit.ty.ui_medium)
                .color(if muted {
                    kit.c.text_muted
                } else {
                    kit.c.text_base
                }),
        )
        .child(
            // The consequence. It wraps to as many lines as it needs and is
            // never cut: a line that is cut does not say why.
            text(disabled_reason.unwrap_or_else(|| card.why()))
                .key("settings-card-why")
                .font(kit.ty.ui)
                .color(kit.c.text_muted)
                .wrap()
                .w_full()
                .shrink()
                .min_w(0.0),
        );
    // A switch is the head's control; every other control sits under the
    // line, left-aligned with the text, under the card's one control key:
    // the row the page puts the keyboard on, whose first focusable child
    // takes it.
    if !matches!(card.control, Control::Switch) {
        text_col = text_col.child(
            field_control(
                card_focus_key(card.id),
                control_el(app, kit, card, value, muted),
            )
            .gap(6.0)
            .children(failure_line(app, kit, card)),
        );
    } else if let Some(line) = failure_line(app, kit, card) {
        text_col = text_col.child(line);
    }
    col()
        .key(format!("settings-{}", card.id))
        .role("group")
        .label(card.name())
        .description(disabled_reason.unwrap_or_else(|| card.why()))
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .radius(kit.radius.md)
        .fill(kit.c.layer_01)
        .border(1.0, crate::palette::tones(kit.dark).hairline)
        .child(
            row()
                .key("settings-card-head")
                .w_full()
                .gap(10.0)
                .items_start()
                .child(text_col)
                .children(switch_control(app, kit, card, muted)),
        )
}

/// What a dependent card waits on: `Close button` waits on `Show tray
/// icon`. With the parent off the card is disabled, and its line says the
/// reason instead of its own. The relation is [`dependent_on`]'s alone.
fn dependency(app: &App, card: &Card) -> Option<&'static str> {
    match dependent_on(card)? {
        "tray-icon" if !app.settings.show_tray_icon => Some(CLOSE_WITHOUT_TRAY),
        _ => None,
    }
}

/// How far a dependent card is indented under its parent.
const DEPENDENT_INDENT: f32 = 24.0;

/// The card `card` sits under, if it depends on another's switch: it is
/// indented beneath that one, and disabled with the reason while it is off.
pub(crate) fn dependent_on(card: &Card) -> Option<CardId> {
    match card.id {
        "close-button" => Some("tray-icon"),
        _ => None,
    }
}

/// The switch at a card's top-right, for a switch card: the setting it
/// shows and the change that flips it, one pair per switch card.
fn switch_control(app: &App, kit: &'static Kit, card: &Card, disabled: bool) -> Option<El> {
    let (on, flip) = match card.id {
        "tray-icon" => (
            app.settings.show_tray_icon,
            Setting::ShowTrayIcon(!app.settings.show_tray_icon),
        ),
        "restore" => (
            app.settings.restore_running,
            Setting::RestoreRunning(!app.settings.restore_running),
        ),
        _ => return None,
    };
    let id = card.id;
    Some(
        Switch::new(on)
            .label(card.name())
            .hide_label()
            .on_toggle(move |app: &mut App| app.flip(flip.clone()))
            .build(kit)
            .key(card_focus_key(id))
            .disabled(disabled),
    )
}

/// What a card's control shows now.
enum Value {
    Index(usize),
    Percent(u32),
    Accent(Accent),
    Text,
}

fn card_value(app: &App, card: &Card) -> Value {
    let s = &app.settings;
    match card.id {
        "appearance" => Value::Index(
            Appearance::ALL
                .iter()
                .position(|a| *a == s.appearance)
                .unwrap_or(0),
        ),
        "accent" => Value::Accent(s.accent),
        "text-size" => Value::Percent(s.text_size.percent()),
        "density" => Value::Index(match app.density {
            Density::Comfortable => 0,
            Density::Compact => 1,
        }),
        "close-button" => Value::Index(match effective_close_action(s) {
            CloseAction::Tray => 0,
            CloseAction::Quit => 1,
        }),
        "test-url" | "probe-timeout" | "console-ring" => Value::Text,
        _ => Value::Index(0),
    }
}

/// The control under a card's line.
fn control_el(app: &App, kit: &'static Kit, card: &Card, value: Value, disabled: bool) -> El {
    let id = card.id;
    match (&card.control, value) {
        (Control::Segments(keys), Value::Index(selected)) => {
            let labels: Vec<&str> = keys.iter().map(|key| crate::i18n::text(*key)).collect();
            let labels = labels.as_slice();
            let setting_for = move |index: usize| -> Option<Setting> {
                match id {
                    "appearance" => Appearance::ALL.get(index).copied().map(Setting::Appearance),
                    "density" => Some(Setting::Density(if index == 0 {
                        Density::Comfortable
                    } else {
                        Density::Compact
                    })),
                    "close-button" => Some(Setting::CloseAction(if index == 0 {
                        CloseAction::Tray
                    } else {
                        CloseAction::Quit
                    })),
                    _ => None,
                }
            };
            let mut segments = SegmentedControl::new(labels, Some(selected)).label(card.name());
            // A disabled card's choice is not the user's to make while its
            // parent is off: every segment is unavailable, and a press does
            // nothing rather than saving a choice that cannot apply.
            if disabled {
                for index in 0..labels.len() {
                    segments = segments.segment_state(index, rune_kit::State::Disabled);
                }
            }
            segments
                .on_pick(move |app: &mut App, index, _| {
                    if let Some(setting) = setting_for(index) {
                        let _ = app.set_setting(setting);
                    }
                })
                .build(kit)
                .disabled(disabled)
        }
        (Control::Swatches, Value::Accent(current)) => swatches(kit, card, current),
        (Control::Stepped, Value::Percent(percent)) => {
            let value_text = format!("{percent}%");
            row()
                .key(card_focus_key(id))
                .gap(10.0)
                .center_y()
                .child(
                    Slider::new("settings-text-size-slider", percent as f32)
                        .range(TextSize::MIN as f32..=TextSize::MAX as f32)
                        .step(TextSize::STEP as f32)
                        .label(card.name())
                        .hide_label()
                        .value_text(value_text.clone())
                        .width(240.0)
                        .on_change_tx(move |app: &mut App, value, _done, _tx| {
                            let _ = app.set_setting(Setting::TextSize(TextSize::from_percent(
                                value.round() as u32,
                            )));
                        })
                        .build(kit)
                        .key("settings-text-size-slider"),
                )
                .child(
                    text(value_text)
                        .key("settings-text-size-value")
                        .font(kit.ty.mono.features("'tnum' 1"))
                        .color(kit.c.text_base),
                )
        }
        (Control::Text(hint), Value::Text) => {
            let hint = match hint {
                Hint::Key(key) => crate::i18n::text(*key),
                Hint::DefaultTestUrl => manyproxy_core::DEFAULT_TEST_URL,
            };
            text_card(app, kit, card, hint)
        }
        _ => rune::el().a11y_hidden(),
    }
}

/// The seven accent swatches, named: each a dot in its accent's resting
/// fill, the chosen one ringed. A radio group to assistive technology.
/// Missing kit feature: a swatch control. `ColorPicker` is an HSV picker,
/// wrong for seven fixed presets.
fn swatches(kit: &'static Kit, card: &Card, current: Accent) -> El {
    let dark = kit.dark;
    row()
        .key(card_focus_key(card.id))
        .role("radiogroup")
        .label(card.name())
        .gap(8.0)
        .center_y()
        .children(Accent::ALL.into_iter().map(move |accent| {
            let selected = accent == current;
            let dot = rune::el()
                .key(format!("settings-accent-{}", accent.stored()))
                .role("radio")
                .label(accent.label())
                .checked(selected)
                .focusable(true)
                .size(22.0, 22.0)
                .radius(11.0)
                .fill(accent_swatch(accent, dark))
                .on_press(move |app: &mut App| {
                    let _ = app.set_setting(Setting::Accent(accent));
                });
            // The chosen swatch wears a ring two points out, in the ink, so
            // the choice reads without hue alone.
            if selected {
                dot.outline(2.0, 2.0, kit.c.text_base)
            } else {
                dot.outline(1.0, 1.0, kit.c.border_base)
            }
        }))
}

/// A text card: its field, committed on Enter. The field edits the card's
/// draft, seeded from the stored value; a refused value stays in the field
/// with the reason under it.
fn text_card(app: &App, kit: &'static Kit, card: &Card, placeholder: &'static str) -> El {
    let id = card.id;
    let draft = app.settings_page.draft(id);
    let commit = move |app: &mut App, _tx: &mut Tx| {
        let typed = app.settings_page.draft(id).text.clone();
        let setting = match id {
            "test-url" => Setting::TestUrl(typed),
            "probe-timeout" => match parse_probe_timeout(&typed) {
                Some(secs) => Setting::ProbeTimeout(secs),
                None => {
                    app.settings_page.failure = Some((
                        id,
                        "The test timeout is a whole number of seconds, 1 to 60.".to_owned(),
                    ));
                    return;
                }
            },
            _ => match parse_log_cap(&typed) {
                Some(cap) => Setting::LogMaxLines(cap),
                None => {
                    app.settings_page.failure = Some((
                        id,
                        "The console keeps a whole number of lines, 500 to 50,000.".to_owned(),
                    ));
                    return;
                }
            },
        };
        // A refused value stays in the field for the user to mend. An
        // accepted one gives its words up: the field takes the store's
        // answer when it lands, whatever the window showed meanwhile.
        match app.set_setting(setting) {
            Ok(()) => {
                app.settings_page.touched.remove(id);
            }
            Err(reason) => app.settings_page.failure = Some((id, reason)),
        }
    };
    labelled_input(card.name(), draft)
        .placeholder(placeholder)
        .width(None)
        .invalid(
            app.settings_page
                .failure
                .as_ref()
                .is_some_and(|(card, _)| *card == id),
        )
        .on_edit(move |app: &mut App| app.settings_page.draft_mut(id))
        .on_change(move |app: &mut App, _| {
            app.settings_page.touched.insert(id);
            app.settings_page.failure = None;
        })
        .on_submit(commit)
        .build(kit)
        .max_w(420.0)
}

/// A card's refusal, under its control, until its next write lands.
fn failure_line(app: &App, kit: &'static Kit, card: &Card) -> Option<El> {
    let (id, reason) = app.settings_page.failure.as_ref()?;
    (*id == card.id).then(|| {
        text(reason.clone())
            .key("settings-card-failure")
            .role("status")
            .font(kit.ty.small)
            .color(crate::palette::tones(kit.dark).failed_text[0])
            .wrap()
            .w_full()
    })
}

/// The Shortcuts section: every verb beside its key, from the one table.
/// No shortcut is written by hand: the chip is the chord, drawn by the kit.
fn shortcuts(kit: &'static Kit) -> El {
    col()
        .key("settings-shortcuts-list")
        .w_full()
        .gap(2.0)
        .children(VERBS.iter().map(|verb| {
            row()
                .key(format!("settings-shortcut-{}", verb.id))
                .w_full()
                .h(28.0)
                .gap(12.0)
                .center_y()
                .px(8.0)
                .child(
                    text(verb.name())
                        .key("settings-shortcut-name")
                        .font(kit.ty.ui)
                        .color(kit.c.text_base)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .children(verb.parsed().map(|_| {
                    // One keycap per key: the chip takes each as its own
                    // string, or "Shift F5" would draw as one cap.
                    rune_kit::Keybind::new(verb.keycaps().as_slice())
                        .build(kit)
                        .key("settings-shortcut-key")
                }))
        }))
}

/// The footer: the version, and nothing else. This build has no client that
/// could read a release feed, so it offers no check and no link that stands
/// in for one; and no quit link, because a quit one click from a serving row
/// is a footgun.
fn footer(kit: &'static Kit) -> El {
    row()
        .key("settings-footer")
        .w_full()
        .h(crate::shell::SLOT)
        .center_y()
        .child(
            text(format!("Version {}", manyproxy_core::APP_VERSION))
                .key("settings-version")
                .font(kit.ty.ui)
                .color(kit.c.text_muted),
        )
}

impl App {
    /// Flips a switch card's setting.
    fn flip(&mut self, setting: Setting) {
        let _ = self.set_setting(setting);
    }
}
/// The key of a card's control, so the page can put the keyboard on it. It
/// is a key, as `Tx::focus` takes one, and one element carries it: a
/// switch, a text field's wrapper, or the row of segments or swatches,
/// whose first focusable child takes the keyboard. Never a key path:
/// `Tx::focus` matches an element's own key.
pub fn card_focus_key(card: CardId) -> String {
    format!("settings-{card}-control")
}
/// The cards of one section, in the table's order.
pub fn cards_in(section: Section) -> impl Iterator<Item = &'static Card> {
    CARDS.iter().filter(move |card| card.section == section)
}
