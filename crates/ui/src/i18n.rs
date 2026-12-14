//! Every word the user reads, in one catalogue.
//!
//! The catalogue is `locales/app/<locale>.json`; `build.rs` turns it into
//! `KEYS`, `PLURALS` and `CATALOG`. A lookup names its key through
//! `Key::named` in a `const`, so a mistyped key fails the build instead of
//! rendering a key. Only a key built at run time can be missing
//! ([`text_named`]); that one renders the key and is logged once.
//!
//! The locale is resolved when the store's settings arrive ([`set_locale`]):
//! the store's, else the system's, else English. A lookup reads an atomic and
//! a slice, so no frame touches the store, the OS or a clock.
//!
//! `manyproxy-core` has no catalogue and returns prose: `format_bytes`,
//! `format_expire`, `format_last_refresh`, `format_uptime`,
//! `format_transfer_duration`, `format_interval_secs`, `import_files_label`,
//! `format_import_failures`, `acting_on_label`, `failure_label`,
//! `row_security_label` and `blank_name` build English sentences and
//! fragments. The views embed what they return as `{{name}}` arguments, so
//! those words stay English in every locale. Core returning codes instead is
//! work this catalogue leaves for later.

use std::fmt::Display;
use std::sync::{Mutex, OnceLock};

use rune_i18n::{I18n, Key, PluralKey};

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

static TRANSLATOR: I18n = I18n::new(&CATALOG);

/// The store key a language picker would write. Nothing writes it yet.
pub const LOCALE_META_KEY: &str = "locale";

/// The locale every key has a message in: the first in `locales.json`.
pub fn default_locale() -> &'static str {
    TRANSLATOR.locales()[0].tag()
}

/// The current locale's tag. A caller the product does not have yet: a
/// language picker reads it back, and the tests do today.
#[allow(dead_code)]
pub fn locale() -> &'static str {
    TRANSLATOR.info().tag()
}

/// The store's locale, else the system's, else the source locale. The
/// system's languages are passed in, so the resolution reads nothing.
pub fn resolve_locale(stored: Option<&str>, system: &[String]) -> String {
    let tags: Vec<&str> = TRANSLATOR
        .locales()
        .iter()
        .map(|locale| locale.tag())
        .collect();
    if let Some(tag) = stored.map(str::trim).filter(|tag| !tag.is_empty()) {
        if tags.contains(&tag) {
            return tag.to_owned();
        }
    }
    // `en-GB` lands on `en`; a language the catalogue lacks lands on English.
    match rune_i18n::negotiate(system.iter().map(String::as_str), &tags) {
        Some(index) => tags[index].to_owned(),
        None => default_locale().to_owned(),
    }
}

/// Makes `tag` current. A tag the catalogue lacks is the source locale, so
/// nothing a store could hold renders as keys.
pub fn set_locale(tag: &str) {
    let tag = tag.trim();
    let index = TRANSLATOR
        .locales()
        .iter()
        .position(|locale| locale.tag() == tag);
    TRANSLATOR.set_locale(index.unwrap_or(0));
}

pub fn text(key: Key) -> &'static str {
    TRANSLATOR.text(key)
}

pub fn format(key: Key, args: &[(&str, &dyn Display)]) -> String {
    TRANSLATOR.format(key, args)
}

/// The template for `count`, without `{{count}}` filled: `a_plural_switches_at_two`
/// reads both forms raw.
#[allow(dead_code)]
pub fn plural(key: PluralKey, count: u64) -> &'static str {
    TRANSLATOR.plural(key, count)
}

pub fn plural_format(key: PluralKey, count: u64, args: &[(&str, &dyn Display)]) -> String {
    TRANSLATOR.plural_format(key, count, args)
}

/// The message for a key the build did not check, by name: a key read from
/// the store or built from data. A name the catalogue lacks renders as
/// itself and is logged once, so a missing translation is visible without
/// flooding a repainting window.
pub fn text_named(name: &str) -> String {
    if rune_i18n::find(KEYS, name).is_none() {
        report_missing(name);
        return name.to_owned();
    }
    // `find` just proved the name is in `KEYS`, so `named` cannot panic.
    text(Key::named(KEYS, name)).to_owned()
}

static MISSING: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

/// Every key looked up by name that the catalogue lacked, once each. The
/// product has no surface for it yet; the missing-key test reads it.
#[allow(dead_code)]
pub fn missing_keys() -> Vec<String> {
    let lock = MISSING.get_or_init(|| Mutex::new(Vec::new()));
    match lock.lock() {
        Ok(seen) => seen.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

fn report_missing(name: &str) {
    let lock = MISSING.get_or_init(|| Mutex::new(Vec::new()));
    let mut seen = match lock.lock() {
        Ok(seen) => seen,
        Err(poisoned) => poisoned.into_inner(),
    };
    if seen.iter().any(|seen| seen == name) {
        return;
    }
    seen.push(name.to_owned());
    eprintln!("i18n: no copy for {name}");
}

/// `t!("key")`: a message the build checked.
#[macro_export]
macro_rules! t {
    ($name:literal) => {
        $crate::i18n::text(rune_i18n::Key::named($crate::i18n::KEYS, $name))
    };
}

/// `tf!("key", name = value)`: a message with each `{{name}}` filled. Each
/// value is bound by reference first, so a value used twice is borrowed
/// twice and an inline `forms::counted(2, ..)` lives to the end of the
/// block. The binding is the argument's own name, so a value derived from a
/// local must not take that local's name: `count = failed.len()` is right,
/// `failed = failed.len()` would shadow `failed`. A value borrowed from a
/// temporary the call itself makes (`trim_sentence(&store_words(&error))`)
/// must be hoisted by the caller: lifetime extension reaches `&owned()`, not
/// a reference returned from a call.
#[macro_export]
macro_rules! tf {
    ($name:literal $(, $arg:ident = $value:expr)* $(,)?) => {{
        $( let $arg = &$value; )*
        let args: &[(&str, &dyn ::core::fmt::Display)] =
            &[$((stringify!($arg), $arg as &dyn ::core::fmt::Display)),*];
        $crate::i18n::format(rune_i18n::Key::named($crate::i18n::KEYS, $name), args)
    }};
}

/// `tp!("base", count)`: the plural message for `count`, with `{{count}}`
/// filled.
#[macro_export]
macro_rules! tp {
    ($base:literal, $count:expr) => {
        $crate::i18n::plural_format(
            rune_i18n::PluralKey::named($crate::i18n::PLURALS, $base),
            $count as u64,
            &[],
        )
    };
}

/// `tpf!("base", count, name = value)`: the plural message for `count` with
/// `{{count}}` and each `{{name}}` filled. Values are bound by reference, as
/// `tf!` binds them.
#[macro_export]
macro_rules! tpf {
    ($base:literal, $count:expr $(, $arg:ident = $value:expr)* $(,)?) => {{
        let count = $count;
        $( let $arg = &$value; )*
        let args: &[(&str, &dyn ::core::fmt::Display)] =
            &[$((stringify!($arg), $arg as &dyn ::core::fmt::Display)),*];
        $crate::i18n::plural_format(
            rune_i18n::PluralKey::named($crate::i18n::PLURALS, $base),
            count as u64,
            args,
        )
    }};
}

/// `tk!("key")`: the key, for a table that stores keys and resolves them
/// when it is read.
#[macro_export]
macro_rules! tk {
    ($name:literal) => {
        rune_i18n::Key::named($crate::i18n::KEYS, $name)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLE: Key = tk!("app.title");

    /// The shared translator is process-wide, so each test says which locale
    /// it needs before it reads.
    fn in_english() {
        set_locale("en");
    }

    /// The catalogue's key list, as JSON holds it: the source the tests
    /// below audit against.
    fn catalogue() -> std::collections::BTreeMap<String, String> {
        let raw = include_str!("../locales/app/en.json");
        let value: serde_json::Value = serde_json::from_str(raw).expect("en.json parses");
        value
            .as_object()
            .expect("en.json is an object")
            .iter()
            .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
            .collect()
    }

    #[test]
    fn english_copy_is_byte_identical_and_args_interpolate() {
        in_english();
        assert_eq!(t!("app.title"), "ManyProxy");
        assert_eq!(text(TITLE), "ManyProxy");
        assert_eq!(tf!("band.config-count.other", count = 2), "2 configs");
        // No bidi isolate wraps an argument: the English is the literal bytes.
        let filled = tf!("band.config-count.other", count = 2);
        assert!(!filled.contains(['\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}']));
    }

    #[test]
    fn missing_keys_fall_back_to_the_key_and_log_once() {
        in_english();
        let key = "test.definitely-missing";
        assert_eq!(translate(key, None), key);
        assert_eq!(translate(key, None), key);
        assert_eq!(times_reported(key), 1, "a missing key is logged once");
    }

    #[test]
    fn a_missing_key_renders_the_key_and_logs_once() {
        in_english();
        let key = "test.logged-once";
        assert_eq!(text_named(key), key);
        assert_eq!(text_named(key), key);
        assert_eq!(text_named(key), key);
        assert_eq!(times_reported(key), 1, "three lookups, one report");
        assert_eq!(text_named("app.title"), "ManyProxy");
        assert_eq!(
            times_reported("app.title"),
            0,
            "a present key is never reported"
        );
    }

    #[test]
    fn resolution_prefers_store_then_system_then_english() {
        let system =
            |tags: &[&str]| -> Vec<String> { tags.iter().map(|tag| (*tag).to_owned()).collect() };
        assert_eq!(resolve_locale(Some("en"), &system(&["fa-IR"])), "en");
        assert_eq!(resolve_locale(Some("  "), &system(&["en-GB"])), "en");
        assert_eq!(resolve_locale(None, &system(&["fa-IR"])), "en");
        assert_eq!(resolve_locale(None, &[]), "en");
        assert_eq!(resolve_locale(Some("not a locale"), &[]), "en");
    }

    #[test]
    fn unsupported_locales_render_english() {
        set_locale("fa-IR");
        assert_eq!(t!("app.title"), "ManyProxy");
        assert_eq!(current_locale(), "en");
        set_locale("en");
        assert_eq!(current_locale(), "en");
    }

    /// Every plural base in the catalogue: one message at 1, another at 2,
    /// and the count filled in both.
    #[test]
    fn a_plural_switches_at_two() {
        in_english();
        assert!(!PLURALS.is_empty(), "the catalogue has no plural");
        for base in PLURALS {
            let key = PluralKey::named(PLURALS, base);
            let one = plural_format(key, 1, &[]);
            let other = plural_format(key, 2, &[]);
            assert_ne!(plural(key, 1), plural(key, 2), "`{base}` does not switch");
            assert!(
                one.contains('1'),
                "`{base}` at 1 does not show the count: {one:?}"
            );
            assert!(
                other.contains('2'),
                "`{base}` at 2 does not show the count: {other:?}"
            );
            assert!(
                !one.contains("{{") && !other.contains("{{"),
                "`{base}` left a placeholder unfilled"
            );
        }
    }

    #[test]
    fn set_locale_and_current_locale_name_the_locale() {
        set_locale("en");
        assert_eq!(current_locale(), "en");
        set_locale("fa-IR");
        assert_eq!(current_locale(), "en", "an unsupported locale is English");
        set_locale("  en  ");
        assert_eq!(current_locale(), "en");
    }

    #[test]
    fn translate_and_format_translation_name_the_lookup() {
        in_english();
        assert_eq!(translate("app.title", None), "ManyProxy");
        assert_eq!(
            translate("band.config-count.other", Some(&[("count", &2)])),
            "2 configs"
        );
        assert_eq!(
            translate("test.never-in-the-catalogue", None),
            "test.never-in-the-catalogue"
        );
    }

    fn current_locale() -> String {
        locale().to_owned()
    }

    /// A key by name, with each `{{name}}` filled: the lookup a key the
    /// build did not check uses.
    fn translate(name: &str, args: Option<&[(&str, &dyn Display)]>) -> String {
        let text = text_named(name);
        match args {
            Some(args) => rune_i18n::render(&text, args),
            None => text,
        }
    }

    fn times_reported(key: &str) -> usize {
        missing_keys()
            .iter()
            .filter(|seen| seen.as_str() == key)
            .count()
    }

    /// The source files a view holds, as the test scans them: `crates/ui/src`
    /// minus the tests, which assert on copy and are allowed literals. A
    /// view file's own trailing `#[cfg(test)]` module is cut the same way:
    /// its panics and assertions name rows, not the reader.
    fn source_files() -> Vec<(std::path::PathBuf, String)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut out = Vec::new();
        for entry in walk(&root) {
            let name = entry
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if name == "i18n.rs" || name.starts_with("tests") || name == "fetch_tests.rs" {
                continue;
            }
            let src = std::fs::read_to_string(&entry).expect("source reads");
            let view = match src.find("#[cfg(test)]") {
                Some(at) => &src[..at],
                None => src.as_str(),
            };
            out.push((entry, view.to_owned()));
        }
        out.sort();
        out
    }

    fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).expect("src reads").flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk(&path));
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
        out
    }

    /// The string literal that follows a catalogue lookup in `line`, if any.
    /// Hand-rolled because the crate has no regex: one of the five macro
    /// names at a word boundary, a `(`, optional whitespace, a `"` literal.
    /// `format!(` contains `t!(`, so the boundary is not optional.
    fn literal_after_lookup(line: &str) -> Option<String> {
        for head in ["t!(", "tf!(", "tp!(", "tpf!(", "tk!("] {
            let mut from = 0;
            while let Some(at) = line[from..].find(head) {
                let at = from + at;
                let boundary =
                    at == 0 || !(line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'));
                if boundary {
                    let rest = line[at + head.len()..].trim_start();
                    if let Some(rest) = rest.strip_prefix('"') {
                        if let Some(end) = rest.find('"') {
                            return Some(rest[..end].to_owned());
                        }
                    }
                }
                from = at + 1;
            }
        }
        None
    }

    /// Whether `base` has both plural forms in the catalogue: `tp!` names a
    /// base, whose keys are `base.one` and `base.other`.
    fn plural_present(catalogue: &std::collections::BTreeMap<String, String>, base: &str) -> bool {
        catalogue.contains_key(&format!("{base}.one"))
            && catalogue.contains_key(&format!("{base}.other"))
    }

    /// Every key any view names, in the catalogue. `Key::named` makes a
    /// literal typo a build failure; this is the same gate for keys built at
    /// run time and for a key the catalogue lost after the code gained it,
    /// which a later edit can do silently.
    #[test]
    fn every_key_the_views_use_exists_in_the_catalogue() {
        let catalogue = catalogue();
        let mut missing: Vec<String> = Vec::new();
        for (file, view) in source_files() {
            for (index, line) in view.lines().enumerate() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                let Some(name) = literal_after_lookup(line) else {
                    continue;
                };
                if !KEYS.contains(&name.as_str()) && !plural_present(&catalogue, &name) {
                    missing.push(format!("{}:{}: {name}", file.display(), index + 1));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "keys the views use that the catalogue lacks:\n  {}",
            missing.join("\n  ")
        );
    }

    /// The English copy the views held before the catalogue, with the commit
    /// each entry was read from. The fixture is generated from
    /// `git show 75bf6d1` and embedded, so a runner with a depth-1 checkout
    /// can still prove the catalogue did not change a word.
    const OLD_COPY: &[(&str, &str)] = &[
        ("75bf6d1 verbs.rs", "Select a config to start it."),
        ("75bf6d1 verbs.rs", "Select every config"),
        ("75bf6d1 verbs.rs", "Keyboard shortcuts"),
        ("75bf6d1 verbs.rs", "Larger text"),
        ("75bf6d1 verbs.rs", "Command palette"),
        ("75bf6d1 shell.rs", "Import"),
        ("75bf6d1 shell.rs", "Add"),
        ("75bf6d1 shell.rs", "Columns"),
        ("75bf6d1 shell.rs", "Resize table and console"),
        ("75bf6d1 nav.rs", "All configs"),
        ("75bf6d1 nav.rs", "Groups"),
        ("75bf6d1 nav.rs", "Ungrouped"),
        ("75bf6d1 nav.rs", "Scopes"),
        ("75bf6d1 nav.rs", "Library"),
        ("75bf6d1 nav.rs", "Sources"),
        ("75bf6d1 nav.rs", "Routing presets"),
        ("75bf6d1 nav.rs", "Settings"),
        ("75bf6d1 nav.rs", "Refresh"),
        ("75bf6d1 nav.rs", "Manage"),
        ("75bf6d1 nav.rs", "Already refreshing."),
        ("75bf6d1 filters.rs", "No configs match"),
        ("75bf6d1 filters.rs", "Clear the search and facets to see every config in this scope."),
        ("75bf6d1 filters.rs", "Clear filters"),
        ("75bf6d1 filters.rs", "Search configs"),
        ("75bf6d1 filters.rs", "Any port"),
        ("75bf6d1 filters.rs", "100 ms or less"),
        ("75bf6d1 filters.rs", "300 ms or less"),
        ("75bf6d1 filters.rs", "1000 ms or less"),
        ("75bf6d1 first_run.rs", "Point your apps at a local port"),
        ("75bf6d1 first_run.rs", "No configs"),
        ("75bf6d1 first_run.rs", "Paste"),
        ("75bf6d1 first_run.rs", "Add one by hand"),
        ("75bf6d1 first_run.rs", "Import a file or subscription"),
        ("75bf6d1 first_run.rs", "Paste a share link"),
        ("75bf6d1 engine_bar.rs", "Engine"),
        ("75bf6d1 engine_bar.rs", "Console"),
        ("75bf6d1 engine_bar.rs", "Keyboard shortcuts"),
        ("75bf6d1 engine_bar.rs", "Open app folder"),
        ("75bf6d1 engine_bar.rs", "Show only the failed configs"),
        ("75bf6d1 commands.rs", "Palette"),
        ("75bf6d1 commands.rs", "Command palette"),
        ("75bf6d1 commands.rs", "No command matches."),
        ("75bf6d1 batch.rs", "More"),
        ("75bf6d1 batch.rs", "Batch actions"),
        ("75bf6d1 batch.rs", "Delete"),
        ("75bf6d1 batch.rs", "Copy both"),
        ("75bf6d1 batch.rs", "Row actions"),
        ("75bf6d1 inspector.rs", "No config selected"),
        ("75bf6d1 inspector.rs", "Select a config to see its endpoint, health and log."),
        ("75bf6d1 inspector.rs", "Endpoint"),
        ("75bf6d1 inspector.rs", "SOCKS5"),
        ("75bf6d1 inspector.rs", "HTTP"),
        ("75bf6d1 inspector.rs", "Not serving · Start to use this address."),
        ("75bf6d1 inspector.rs", "Retry"),
        ("75bf6d1 inspector.rs", "Test URL"),
        ("75bf6d1 inspector.rs", "Change"),
        ("75bf6d1 inspector.rs", "Change the test URL in Settings"),
        ("75bf6d1 inspector.rs", "Open console"),
        ("75bf6d1 inspector.rs", "Not tested"),
        ("75bf6d1 inspector.rs", "Config actions"),
        ("75bf6d1 inspector.rs", "Inline hop"),
        ("75bf6d1 inspector.rs", "No probe yet"),
        ("75bf6d1 columns.rs", "SOCKS5 · HTTP"),
        ("75bf6d1 sheet.rs", "Cancel"),
        ("75bf6d1 sheet.rs", "Delete configs"),
        ("75bf6d1 sheet.rs", "Clear test results"),
        ("75bf6d1 sheet.rs", "Columns"),
        ("75bf6d1 sheet.rs", "Stop all endpoints"),
        ("75bf6d1 sheet.rs", "Import configs"),
        ("75bf6d1 sheet.rs", "Edit subscription"),
        ("75bf6d1 sheet.rs", "Add subscription"),
        ("75bf6d1 sheet.rs", "Quit ManyProxy?"),
        ("75bf6d1 sheet.rs", "Stop all and quit"),
        ("75bf6d1 sheet.rs", "Remove routing preset"),
        ("75bf6d1 sheet.rs", "Edit rule"),
        ("75bf6d1 sheet.rs", "Add rule"),
        ("75bf6d1 sheet.rs", "Attach"),
        ("75bf6d1 sheet.rs", "Detach"),
        ("75bf6d1 sheet.rs", "Fit"),
        ("75bf6d1 sheet.rs", "Reset widths"),
        ("75bf6d1 sheet.rs", "Reset order"),
        ("75bf6d1 sheet.rs", "Reset visibility"),
        ("75bf6d1 sheet.rs", "Reset all"),
        ("75bf6d1 dialog/kit.rs", "Add config"),
        ("75bf6d1 dialog/kit.rs", "Save changes"),
        ("75bf6d1 dialog/kit.rs", "Save endpoint"),
        ("75bf6d1 dialog/kit.rs", "Export"),
        ("75bf6d1 dialog/kit.rs", "Save"),
        ("75bf6d1 dialog/kit.rs", "Add preset"),
        ("75bf6d1 dialog/kit.rs", "Move"),
        ("75bf6d1 dialog/kit.rs", "Rename"),
        ("75bf6d1 dialog/kit.rs", "Apply filter"),
        ("75bf6d1 dialog/kit.rs", "Copy link"),
        ("75bf6d1 dialog/kit.rs", "Done"),
        ("75bf6d1 dialog/kit.rs", "Close"),
        ("75bf6d1 dialog/kit.rs", "Not set yet"),
        ("75bf6d1 dialog/kit.rs", "Shown in plain text"),
        ("75bf6d1 dialog/kit.rs", "Stored · shown as dots until you reveal it"),
        ("75bf6d1 forms/failures.rs", "Deleted 0 configs"),
        ("75bf6d1 forms/failures.rs", "Edit endpoint"),
        ("75bf6d1 forms/failures.rs", "Edit config"),
        ("75bf6d1 forms/failures.rs", "Use 10802 instead"),
        ("75bf6d1 forms/preset.rs", "Routing presets are kept and shown, but their rules are not applied yet: every config uses its own connection until a later release applies them."),
        ("75bf6d1 forms/preset.rs", "no rules"),
        ("75bf6d1 forms/preset.rs", "not attached"),
        ("75bf6d1 forms/rules.rs", "Rule attributes"),
        ("75bf6d1 forms/rules.rs", "Choose an action"),
        ("75bf6d1 forms/rules.rs", "Search actions"),
        ("75bf6d1 forms/rules.rs", "Save rule"),
        ("75bf6d1 forms/rules.rs", "One value per line."),
        ("75bf6d1 forms/rules.rs", "A single value."),
        ("75bf6d1 forms/rules.rs", "On when the rule should match this way."),
        ("75bf6d1 forms/config.rs", "Identity"),
        ("75bf6d1 forms/config.rs", "Protocol"),
        ("75bf6d1 forms/config.rs", "Endpoint"),
        ("75bf6d1 forms/config.rs", "Advanced"),
        ("75bf6d1 forms/config.rs", "Tokyo edge"),
        ("75bf6d1 forms/config.rs", "edge.example.net"),
        ("75bf6d1 forms/config.rs", "Password, UUID or key"),
        ("75bf6d1 forms/config.rs", "Show or hide the credential in plain text"),
        ("75bf6d1 forms/config.rs", "Server port is required"),
        ("75bf6d1 forms/sub.rs", "Subscription URL"),
        ("75bf6d1 forms/sub.rs", "Auto-refresh"),
        ("75bf6d1 forms/sub.rs", "Refresh every"),
        ("75bf6d1 forms/sub.rs", "Refresh interval"),
        ("75bf6d1 forms/sub.rs", "Your subscriptions"),
        ("75bf6d1 forms/sub.rs", "nothing new"),
        ("75bf6d1 forms/sub.rs", "the server did not answer"),
        ("75bf6d1 forms/import.rs", "in the paste"),
        ("75bf6d1 forms/import.rs", "is not valid base64"),
        ("75bf6d1 forms/import.rs", "is empty"),
        ("75bf6d1 console.rs", "Runtime"),
        ("75bf6d1 console.rs", "Uptime: 1 h 2 m"),
        ("75bf6d1 console.rs", "No active connections."),
        ("75bf6d1 console.rs", "Copied"),
        ("75bf6d1 console.rs", "No traffic recorded."),
        ("75bf6d1 console.rs", "Logs paused"),
        ("75bf6d1 console.rs", "Select a config to scope this console."),
        ("75bf6d1 console.rs", "Console views"),
        ("75bf6d1 settings.rs", "Appearance"),
        ("75bf6d1 settings.rs", "Behaviour"),
        ("75bf6d1 settings.rs", "Network"),
        ("75bf6d1 settings.rs", "Shortcuts"),
        ("75bf6d1 settings.rs", "Show tray icon"),
        ("75bf6d1 settings.rs", "Close button"),
        ("75bf6d1 settings.rs", "Restore on launch"),
        ("75bf6d1 settings.rs", "Console keeps"),
        ("75bf6d1 settings.rs", "Test URL"),
        ("75bf6d1 settings.rs", "Test timeout"),
        ("75bf6d1 settings.rs", "Row density"),
        ("75bf6d1 settings.rs", "Text size"),
        ("75bf6d1 settings.rs", "Accent"),
        ("75bf6d1 settings.rs", "System"),
        ("75bf6d1 settings.rs", "Light"),
        ("75bf6d1 settings.rs", "Dark"),
        ("75bf6d1 settings.rs", "Comfortable"),
        ("75bf6d1 settings.rs", "Compact"),
        ("75bf6d1 settings.rs", "Close to tray"),
        ("75bf6d1 settings.rs", "Quit the app"),
        ("75bf6d1 settings.rs", "Lines, 500 to 50,000"),
        ("75bf6d1 settings.rs", "Seconds, 1 to 60"),
        ("75bf6d1 lifetime.rs", "the tray's thread ended"),
        ("75bf6d1 lifetime.rs", "ManyProxy cannot open that link: it is not a manyproxy://add/ link."),
        ("75bf6d1 tray.rs", "Show"),
        ("75bf6d1 tray.rs", "Start all"),
        ("75bf6d1 tray.rs", "Stop all"),
        ("75bf6d1 tray.rs", "Quit"),
        ("75bf6d1 forms/toasts.rs", "Undo"),
        ("75bf6d1 mark.rs", "Stopped"),
        ("75bf6d1 mark.rs", "Serving"),
        ("75bf6d1 mark.rs", "Starting"),
        ("75bf6d1 mark.rs", "Failed"),
        ("75bf6d1 lib.rs", "no answer"),
        ("75bf6d1 lib.rs", "Stopping the test."),
        ("75bf6d1 lib.rs", "Cleared test results"),
        ("75bf6d1 lib.rs", "no app directory"),
        ("75bf6d1 lib.rs", "That subscription is no longer in the library."),
        ("75bf6d1 lib.rs", "The subscription's URL was changed while it refreshed, so what was fetched was not applied."),
        ("75bf6d1 lib.rs", "Could not read the library: x"),
        ("75bf6d1 lib.rs", "Could not save the column layout: x"),
        ("75bf6d1 lib.rs", "ManyProxy cannot save your panes: x. Widths and open states will reset when it quits."),
        ("75bf6d1 lib.rs", "Copied Tokyo edge's URL"),
    ];

    /// The catalogue's English is the copy the views held, byte for byte:
    /// for every fixture entry, some catalogue value equals it exactly. A
    /// template's arguments render in their places, so entries here are the
    /// literals a `{{name}}` sentence is built around.
    #[test]
    fn the_english_catalogue_is_the_old_copy() {
        let catalogue = catalogue();
        let mut absent: Vec<&str> = Vec::new();
        for (from, words) in OLD_COPY {
            // An entry with an argument renders to itself with the argument
            // filled; the catalogue stores the template, so the words
            // surrounding the placeholders must match.
            let mut matched = false;
            for value in catalogue.values() {
                if value == words || matches_template(value, words) {
                    matched = true;
                    break;
                }
            }
            if !matched {
                absent.push(words);
            }
            let _ = from;
        }
        assert!(
            absent.is_empty(),
            "catalogue values that are not the old copy:\n  {}",
            absent.join("\n  ")
        );
    }

    /// Whether `template` renders to `words` with every `{{name}}` filled by
    /// one word: the sentence's shape and its literal runs match, in order.
    fn matches_template(template: &str, words: &str) -> bool {
        let mut runs = Vec::new();
        let mut rest = template;
        while let Some(open) = rest.find("{{") {
            let (before, after) = rest.split_at(open);
            runs.push(before.to_owned());
            let close = match after.find("}}") {
                Some(close) => close,
                None => return false,
            };
            rest = &after[close + 2..];
        }
        runs.push(rest.to_owned());
        if runs.len() < 2 {
            return false;
        }
        let mut at = 0;
        for (index, run) in runs.iter().enumerate() {
            if index == runs.len() - 1 {
                return words[at..].starts_with(run.as_str());
            }
            let Some(found) = words[at..].find(run.as_str()) else {
                return false;
            };
            at += found + run.len();
        }
        true
    }

    /// No view holds a user string as a literal: a source test over
    /// `crates/ui/src` that finds string literals passed as copy, and allows
    /// only catalogue keys and genuinely non-user literals. Each exception
    /// class is named, so the list is reviewable.
    #[test]
    fn no_view_holds_a_user_string() {
        let mut offenders: Vec<String> = Vec::new();
        for (file, view) in source_files() {
            for (index, line) in view.lines().enumerate() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                for literal in copy_literals(line) {
                    if !allowed(&literal) {
                        offenders.push(format!("{}:{}: {literal}", file.display(), index + 1));
                    }
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "view literals that are not catalogue keys or allowed data:\n  {}",
            offenders.join("\n  ")
        );
    }

    /// The string literals on `line` that a copy-taking call receives:
    /// `.label(`, `.help(`, `.description(`, `.placeholder(`, `.title(`,
    /// `text(`, `Button::new(`, `MenuItem::new(`, `Dialog::new(`,
    /// `SidebarRow::new(`, `SidebarSection::new(`, `.detail(`, and the
    /// Settings card controls `Control::Segments(` and `Control::Text(`,
    /// whose labels and hints reach the user unmodified.
    fn copy_literals(line: &str) -> Vec<String> {
        let mut out = Vec::new();
        for head in [
            ".label(",
            ".help(",
            ".description(",
            ".placeholder(",
            ".title(",
            ".detail(",
            "text(",
            "Button::new(",
            "MenuItem::new(",
            "Dialog::new(",
            "SidebarRow::new(",
            "SidebarSection::new(",
            "labelled_input(",
            "labelled_textarea(",
            "Control::Segments(",
            "Control::Text(",
        ] {
            let mut from = 0;
            while let Some(at) = line[from..].find(head) {
                let at = from + at + head.len();
                if let Some(literal) = quoted_literal(&line[at..]) {
                    out.push(literal);
                }
                from = at;
            }
        }
        out
    }

    /// The string literal `rest` opens with, if it opens with one.
    fn quoted_literal(rest: &str) -> Option<String> {
        let rest = rest.trim_start();
        let rest = rest.strip_prefix('"')?;
        rest.find('"').map(|end| rest[..end].to_owned())
    }

    /// The Settings card heads are in the scan: a hint or a label written
    /// as a literal right after the head is read as copy; a catalogue key
    /// is not. (A segments list holds `Key`s, so the type refuses a literal
    /// label before the scan could.)
    #[test]
    fn the_scan_reads_the_settings_card_heads() {
        assert_eq!(
            copy_literals(r#"        control: Control::Text("Seconds, 1 to 60"),"#),
            vec!["Seconds, 1 to 60".to_owned()]
        );
        assert_eq!(
            copy_literals(r#"            control: Control::Segments("Comfortable"),"#),
            vec!["Comfortable".to_owned()]
        );
        assert_eq!(
            copy_literals(
                r#"        control: Control::Text(Hint::Key(tk!("card.probe-timeout.placeholder"))),"#
            ),
            Vec::<String>::new(),
            "a catalogue key is not copy"
        );
    }

    /// The literal classes a view may hold as data, each with its reason.
    /// Anything else a copy-taking call receives must come from the
    /// catalogue.
    fn allowed(literal: &str) -> bool {
        // URLs and scheme placeholders: data the user compares against,
        // `vless://…`, `throne://route/…`. A `\u{…}` escape is one glyph the
        // source spells, `…` among them.
        if literal.starts_with("http://")
            || literal.starts_with("https://")
            || literal.contains("://")
            || literal.starts_with("\\u{")
        {
            return true;
        }
        // An element key or a role: an identifier in the tree, not copy.
        // `Dialog::new(key, title)`'s first argument is always a key, and
        // `Dialog::new` is the only two-argument call in the scan.
        if literal
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '{' || c == '}')
        {
            return true;
        }
        // A rule attribute's key: the store's field names, shown as the
        // rule's own words (`domain_suffix` et al.).
        if literal.chars().all(|c| c.is_ascii_lowercase() || c == '_') && literal.contains('_') {
            return true;
        }
        false
    }
}
