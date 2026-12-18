//! The routing preset draft: a preset's name and its rules, the draft of one
//! rule, the intake that turns a pasted link or preset JSON into rules, and
//! the words the manager and the attach dialog say.
//!
//! Belongs: the draft, the fold that turns a rule draft into the rule it
//! stores, the rule sets a preset references, and the words the manager and
//! the attach dialog say. Not here: the store write, which the worker makes
//! (`crate::lib`), the dialog's layout (`crate::sheet`), or the rule editor's
//! body (`crate::forms::rules`).
//!
//! A rule is kept as core keeps it, a JSON object, so the store's own
//! validator is the one judge of a rule and the editor never holds a second
//! shape of it.

use manyproxy_core::preset::{
    rule_attribute_tabs, set_rule_action, starter_preset_rules, validate_preset_rules,
    PresetTarget, StarterTemplate,
};
use manyproxy_core::{RoutePreset, RuleSetRow};
use rune::TextEdit;
use rune::Tx;
use rune_i18n::Key;
use rune_kit::ComboboxState;

use crate::t;
use crate::tf;
use crate::tk;
use crate::tpf;

/// The rule sets a preset references live under this heading.
pub const RULE_SETS_TITLE: &str = "Rule sets";

pub fn starter_chip_label(id: &str) -> &'static str {
    match id {
        "ai-dev" => t!("form.preset.starter.chip.ai-dev"),
        "streaming" => t!("form.preset.starter.chip.streaming"),
        "social" => t!("form.preset.starter.chip.social"),
        "lan-bypass" => t!("form.preset.starter.chip.lan-bypass"),
        "block-ads-trackers" => t!("form.preset.starter.chip.block-ads-trackers"),
        _ => t!("form.preset.starters"),
    }
}

pub fn starter_name(id: &str) -> &'static str {
    match id {
        "ai-dev" => t!("preset.starter.ai-dev"),
        "streaming" => t!("preset.starter.streaming"),
        "social" => t!("preset.starter.social"),
        "lan-bypass" => t!("preset.starter.lan-bypass"),
        "block-ads-trackers" => t!("preset.starter.block-ads-trackers"),
        _ => t!("form.preset.starters"),
    }
}

pub fn starter_summary(id: &str) -> &'static str {
    match id {
        "ai-dev" => t!("preset.starter.summary.ai-dev"),
        "streaming" => t!("preset.starter.summary.streaming"),
        "social" => t!("preset.starter.summary.social"),
        "lan-bypass" => t!("preset.starter.summary.lan-bypass"),
        "block-ads-trackers" => t!("preset.starter.summary.block-ads-trackers"),
        _ => "",
    }
}

pub fn starter_target_label(target: PresetTarget) -> &'static str {
    match target {
        PresetTarget::Proxy => t!("preset.target.proxy"),
        PresetTarget::Direct => t!("preset.target.direct"),
        PresetTarget::Reject => t!("preset.target.reject"),
    }
}

pub fn starter_domains_preview(template: &StarterTemplate) -> String {
    let preview = template
        .domains
        .iter()
        .take(3)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    if template.domains.len() > 3 {
        tf!("preset.starter.domains", domains = preview)
    } else {
        preview
    }
}

/// The attribute keys the rule editor offers on each tab, each with the
/// shape its value takes. The tabs themselves are core's
/// (`rule_attribute_tabs`); this only says how a key is typed.
pub const ATTRIBUTES: &[Attribute] = &[
    Attribute::list("domain", tk!("attr.domain.label"), tk!("attr.domain.hint")),
    Attribute::list(
        "domain_suffix",
        tk!("attr.domain_suffix.label"),
        tk!("attr.domain_suffix.hint"),
    ),
    Attribute::list(
        "domain_keyword",
        tk!("attr.domain_keyword.label"),
        tk!("attr.domain_keyword.hint"),
    ),
    Attribute::list(
        "domain_regex",
        tk!("attr.domain_regex.label"),
        tk!("attr.domain_regex.hint"),
    ),
    Attribute::list(
        "ip_cidr",
        tk!("attr.ip_cidr.label"),
        tk!("attr.ip_cidr.hint"),
    ),
    Attribute::flag("ip_is_private", tk!("attr.ip_is_private.label")),
    Attribute::list("port", tk!("attr.port.label"), tk!("attr.port.hint")),
    Attribute::list(
        "port_range",
        tk!("attr.port_range.label"),
        tk!("attr.port_range.hint"),
    ),
    Attribute::text(
        "network",
        tk!("attr.network.label"),
        tk!("attr.network.hint"),
    ),
    Attribute::text(
        "protocol",
        tk!("attr.protocol.label"),
        tk!("attr.protocol.hint"),
    ),
    Attribute::text(
        "ip_version",
        tk!("attr.ip_version.label"),
        tk!("attr.ip_version.hint"),
    ),
    Attribute::list(
        "process_name",
        tk!("attr.process_name.label"),
        tk!("attr.process_name.hint"),
    ),
    Attribute::list(
        "process_path",
        tk!("attr.process_path.label"),
        tk!("attr.process_path.hint"),
    ),
    Attribute::text(
        "process_path_regex",
        tk!("attr.process_path_regex.label"),
        tk!("attr.process_path_regex.hint"),
    ),
    Attribute::flag("invert", tk!("attr.invert.label")),
    Attribute::list(
        "source_ip_cidr",
        tk!("attr.source_ip_cidr.label"),
        tk!("attr.source_ip_cidr.hint"),
    ),
    Attribute::flag(
        "source_ip_is_private",
        tk!("attr.source_ip_is_private.label"),
    ),
    Attribute::text(
        "source_port",
        tk!("attr.source_port.label"),
        tk!("attr.source_port.hint"),
    ),
    Attribute::text(
        "source_port_range",
        tk!("attr.source_port_range.label"),
        tk!("attr.source_port_range.hint"),
    ),
    Attribute::list(
        "rule_set",
        tk!("attr.rule_set.label"),
        tk!("attr.rule_set.hint"),
    ),
];

/// How one attribute's value is typed. Core's validator judges what the text
/// must hold (a port, a range, `4` or `6`): the kind only says how it is
/// drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One value per line.
    List,
    /// A single line of text.
    Text,
    /// On or off.
    Flag,
}

/// One attribute the editor offers: its rule key and how its value is typed.
/// The tab it sits on is core's (`rule_attribute_tabs`), asked for at run
/// time and never written here. `label` and `hint` are catalogue keys,
/// resolved when they are read: the table is a `const`, built before any
/// locale is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub key: &'static str,
    pub label: Key,
    pub kind: Kind,
    /// What an empty field shows.
    pub hint: Key,
}

impl Attribute {
    const fn new(key: &'static str, label: Key, kind: Kind, hint: Key) -> Self {
        Attribute {
            key,
            label,
            kind,
            hint,
        }
    }

    const fn list(key: &'static str, label: Key, hint: Key) -> Attribute {
        Attribute::new(key, label, Kind::List, hint)
    }

    const fn text(key: &'static str, label: Key, hint: Key) -> Attribute {
        Attribute::new(key, label, Kind::Text, hint)
    }

    const fn flag(key: &'static str, label: Key) -> Attribute {
        Attribute::new(key, label, Kind::Flag, tk!("attr.hint.none"))
    }

    /// The attribute's name, in the current locale.
    pub fn label(&self) -> &'static str {
        crate::i18n::text(self.label)
    }

    /// What an empty field shows, in the current locale.
    pub fn hint(&self) -> &'static str {
        crate::i18n::text(self.hint)
    }

    /// The tab core files this attribute's key under.
    pub fn tab(&self) -> &'static str {
        tab_of(self.key)
    }
}

/// The tab core files `key` under: a rule holding only that key has its own
/// tab and no other, so core's answer names it.
pub fn tab_of(key: &str) -> &'static str {
    let rule = serde_json::json!({"action": "direct", key: true});
    rule_tabs(&rule)
        .into_iter()
        .find(|tab| *tab != "Action")
        .unwrap_or("Other")
}

/// The draft one dialog edits. It lives on `App` whether or not the dialog is
/// open, so a field's `on_edit` accessor is always valid.
pub struct PresetForm {
    pub name: TextEdit,
    /// What the user pasted to start from: a `throne://route` link, or preset
    /// JSON. Read once, into `rules`; never stored.
    pub intake: TextEdit,
    /// The rules the draft stores, in order.
    pub rules: Vec<serde_json::Value>,
    /// The preset the draft started from; `None` when adding.
    pub baseline: Option<RoutePreset>,
    /// The failure the last commit's reply carried, until a field changes.
    pub commit_error: Option<String>,
    /// Whether the user has edited the draft. A live error shows on a field
    /// only once they have, or once a commit was refused: a fresh draft
    /// opens clean.
    pub touched: bool,
    /// Whether the draft stands in the manager: New preset or Edit was
    /// asked for, and Cancel has not taken it away. The list is the manager's
    /// own; a draft shows only while it is composed.
    pub composing: bool,
}

impl Default for PresetForm {
    fn default() -> PresetForm {
        PresetForm::blank()
    }
}

impl PresetForm {
    pub fn blank() -> PresetForm {
        PresetForm {
            name: TextEdit::new(""),
            intake: TextEdit::new(""),
            rules: Vec::new(),
            baseline: None,
            commit_error: None,
            touched: false,
            composing: false,
        }
    }

    /// A draft over an existing preset: its name and every rule, composed.
    pub fn prefilled(preset: &RoutePreset) -> PresetForm {
        let mut form = PresetForm::blank();
        form.name = TextEdit::new(preset.name.clone());
        form.rules = preset.rules().unwrap_or_default();
        form.baseline = Some(preset.clone());
        form.composing = true;
        form
    }

    /// The name the draft stores.
    pub fn effective_name(&self) -> String {
        self.name.text.trim().to_owned()
    }

    /// The first thing wrong with the draft: the field it belongs to and the
    /// words for it. `None` when the draft can be committed.
    pub fn live_error(&self) -> Option<(&'static str, String)> {
        if self.effective_name().is_empty() {
            return Some(("name", "A routing preset needs a name.".to_owned()));
        }
        if let Err(error) = validate_preset_rules(&self.rules) {
            return Some(("rules", rule_error_words(&error.message)));
        }
        None
    }

    /// Whether the draft can be committed: sound, and, while editing,
    /// something changed.
    pub fn can_commit(&self) -> bool {
        if self.live_error().is_some() {
            return false;
        }
        match &self.baseline {
            Some(before) => {
                self.effective_name() != before.name
                    || self.rules.as_slice() != before.rules().unwrap_or_default().as_slice()
            }
            None => true,
        }
    }

    /// A field changed: the failure the last reply carried is stale, and the
    /// draft has been touched.
    pub fn touch(&mut self) {
        self.commit_error = None;
        self.touched = true;
    }

    /// Reads the pasted intake into the draft: a `throne://route` link or
    /// preset JSON. Core parses and validates it, so a rule the store would
    /// refuse is refused here, with core's own reason. On success the intake
    /// field empties: it has been taken.
    pub fn take_intake(&mut self) -> Result<usize, String> {
        let text = self.intake.text.trim().to_owned();
        if text.is_empty() {
            return Err("Paste a throne://route link or a preset's JSON.".to_owned());
        }
        let parsed = if manyproxy_core::preset::is_route_attempt(&text) {
            manyproxy_core::preset::decode_route_link(&text)
        } else {
            manyproxy_core::preset::parse_preset_json(&text, &self.effective_name())
        };
        match parsed {
            Ok(parsed) => {
                let taken = parsed.rules.len();
                if self.effective_name().is_empty() {
                    self.name.replace_text(parsed.name);
                }
                self.rules.extend(parsed.rules);
                self.intake = TextEdit::new("");
                self.touch();
                Ok(taken)
            }
            Err(error) => Err(rule_error_words(&error.message)),
        }
    }

    /// Fills the draft from a built-in starter template: sets the name when
    /// blank and replaces the rules with the starter's validated rules.
    pub fn apply_starter(&mut self, template: &StarterTemplate) {
        if self.effective_name().is_empty() {
            self.name
                .replace_text(crate::forms::preset::starter_name(template.id));
        }
        self.rules = starter_preset_rules(template);
        self.touch();
    }

    /// The draft's element key: one per preset, and one for a new preset.
    pub fn draft_key(&self) -> String {
        format!(
            "preset-draft-{}",
            self.baseline
                .as_ref()
                .map_or_else(|| "new".to_owned(), |preset| preset.id.clone())
        )
    }

    /// The rule at `index`, or a new rule's starting point with `None`. The
    /// rule draft is read from it; `None` when there is no rule at `index`.
    pub fn rule_at(&self, index: Option<usize>) -> Option<serde_json::Value> {
        match index {
            Some(index) => self.rules.get(index).cloned(),
            None => Some(serde_json::json!({"action": "direct"})),
        }
    }

    /// Takes a saved rule into the preset: the rule at `index`, or a new rule
    /// at the end.
    pub fn take_rule(&mut self, index: Option<usize>, rule: serde_json::Value) {
        match index {
            Some(index) if index < self.rules.len() => self.rules[index] = rule,
            _ => self.rules.push(rule),
        }
        self.touch();
    }

    /// Removes rule `index`.
    pub fn remove_rule(&mut self, index: usize) {
        if index < self.rules.len() {
            self.rules.remove(index);
            self.touch();
        }
    }

    /// The rule sets this preset's rules reference, in first-seen order.
    pub fn rule_set_refs(&self) -> Vec<String> {
        manyproxy_core::preset::collect_rule_set_refs(&self.rules)
    }

    /// Takes `name` out of every rule's `rule_set` list. A list left empty
    /// loses its key, so the rule no longer names a set it does not use.
    pub fn drop_rule_set(&mut self, name: &str) {
        for rule in &mut self.rules {
            let Some(obj) = rule.as_object_mut() else {
                continue;
            };
            let kept: Vec<serde_json::Value> = obj
                .get("rule_set")
                .and_then(serde_json::Value::as_array)
                .map(|names| {
                    names
                        .iter()
                        .filter(|item| item.as_str() != Some(name))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            if obj.contains_key("rule_set") {
                if kept.is_empty() {
                    obj.remove("rule_set");
                } else {
                    obj.insert("rule_set".to_owned(), serde_json::Value::Array(kept));
                }
            }
        }
        self.touch();
    }
}

/// The draft of one rule: its action, its name, the tab shown, and a typed
/// field for each attribute the rule editor offers. It lives on `App` whether
/// or not the editor is open, so a field's `on_edit` accessor is always
/// valid.
pub struct RuleDraft {
    /// The index in the preset's rules it started from; `None` when adding.
    pub index: Option<usize>,
    /// The rule the draft was read from, so a key the editor does not show
    /// (an `outbound`, a reject's `method`, a key from a newer preset) is
    /// kept through an edit rather than dropped.
    source: serde_json::Value,
    pub action: String,
    pub action_picker: ComboboxState,
    pub name: TextEdit,
    /// The tab shown, by index into `tabs`.
    pub tab: usize,
    /// The tabs the rule has, as core gives them for the rule as the draft
    /// last stood. Read by the view on every frame, so they are worked out
    /// once when the draft is read or touched, and not per frame.
    tabs: Vec<&'static str>,
    /// One typed field per attribute the editor offers, in `ATTRIBUTES`
    /// order.
    pub fields: Vec<RuleField>,
    /// Why the last Save was refused, until a field changes.
    pub error: Option<String>,
}

/// One attribute's field on the rule editor.
pub struct RuleField {
    pub attribute: Attribute,
    /// Its place in [`RuleDraft::fields`]. A draft's fields are built whole,
    /// one per entry of `ATTRIBUTES` and in its order, and never added or
    /// removed one at a time, so this stays the field's own index for the
    /// draft's life and a control can be bound to it without a lookup.
    pub index: usize,
    /// The list or text value; unused for a flag.
    pub value: TextEdit,
    pub flag: bool,
}

impl Default for RuleDraft {
    fn default() -> RuleDraft {
        RuleDraft::of(None, &serde_json::json!({"action": "direct"}))
    }
}

impl RuleDraft {
    /// A draft of `rule` at `index`, read back out of its keys. A key the
    /// editor does not offer is kept as the rule holds it: the draft carries
    /// only what it shows, and [`RuleDraft::to_rule`] starts from the rule it
    /// read, so a key the editor does not know survives an edit.
    pub fn of(index: Option<usize>, rule: &serde_json::Value) -> RuleDraft {
        let fields = ATTRIBUTES
            .iter()
            .enumerate()
            .map(|(index, attribute)| RuleField {
                attribute: *attribute,
                index,
                value: TextEdit::new(text_of(rule, attribute.key)),
                flag: rule
                    .get(attribute.key)
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
            })
            .collect();
        // The first tab after Action, when the rule has one: a rule that
        // matches something opens on what it matches.
        let tabs = tabs_of(rule);
        RuleDraft {
            index,
            source: rule.clone(),
            action: rule
                .get("action")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            action_picker: ComboboxState::default(),
            name: TextEdit::new(text_of(rule, "name")),
            tab: usize::from(tabs.len() > 1),
            tabs,
            fields,
            error: None,
        }
    }

    /// The draft's fields on the tab `tab`, in the editor's order.
    pub fn fields_on<'a>(&'a self, tab: &'a str) -> impl Iterator<Item = &'a RuleField> + 'a {
        self.fields
            .iter()
            .filter(move |field| field.attribute.tab() == tab)
    }

    /// A field changed: the last refusal is stale, and the tabs are worked
    /// out again from the rule as it now stands.
    pub fn touch(&mut self) {
        self.error = None;
        let tabs = tabs_of(&self.to_rule().unwrap_or(serde_json::Value::Null));
        // A tab the rule no longer has leaves the shown tab past the end:
        // the strip's first tab is shown then.
        self.tab = self.tab.min(tabs.len().saturating_sub(1));
        self.tabs = tabs;
    }

    /// The tabs this draft's rule has, as core gives them for the rule as it
    /// stood when it was read or last touched: Action, and a tab for each
    /// group of attributes with a value.
    pub fn tabs(&self) -> &[&'static str] {
        &self.tabs
    }

    /// The rule the draft describes. It starts from the rule it read, so a
    /// key the editor does not show is kept; the fields write what they show;
    /// and the action is set through core's `set_rule_action`, which drops an
    /// `outbound` the new action may not carry and judges the result, so a
    /// rule the store would refuse is refused here with core's own reason.
    pub fn to_rule(&self) -> Result<serde_json::Value, String> {
        let mut rule = self.source.as_object().cloned().unwrap_or_default();
        match self.name.text.trim() {
            "" => {
                rule.remove("name");
            }
            name => {
                rule.insert(
                    "name".to_owned(),
                    serde_json::Value::String(name.to_owned()),
                );
            }
        }
        for field in &self.fields {
            let key = field.attribute.key;
            let value = match field.attribute.kind {
                Kind::Flag => field.flag.then(|| serde_json::Value::Bool(true)),
                Kind::List => {
                    let items: Vec<serde_json::Value> = lines(&field.value.text)
                        .into_iter()
                        .map(|line| scalar_of(&line))
                        .collect();
                    (!items.is_empty()).then(|| serde_json::Value::Array(items))
                }
                Kind::Text => {
                    let value = field.value.text.trim();
                    (!value.is_empty()).then(|| scalar_of(value))
                }
            };
            match value {
                Some(value) => {
                    rule.insert(key.to_owned(), value);
                }
                None => {
                    rule.remove(key);
                }
            }
        }
        let mut rule = serde_json::Value::Object(rule);
        set_rule_action(&mut rule, &self.action)
            .map_err(|error| rule_error_words(&error.message))?;
        Ok(rule)
    }

    /// The rule to store, or, when core refuses it, the reason on the draft.
    pub fn save(&mut self) -> Result<serde_json::Value, String> {
        match self.to_rule() {
            Ok(rule) => Ok(rule),
            Err(error) => {
                let words = tf!("preset.rule.save-failed", error = error);
                self.error = Some(words.clone());
                Err(words)
            }
        }
    }
}

/// The action choices the rule editor offers, in core's order: exactly the
/// actions the store accepts.
pub fn action_choices() -> Vec<&'static str> {
    manyproxy_core::preset::VALID_PRESET_ACTIONS.to_vec()
}

/// The tabs core gives `rule`.
pub fn rule_tabs(rule: &serde_json::Value) -> Vec<&'static str> {
    rule_attribute_tabs(rule)
}

/// The tabs core gives `rule`: Action and a tab for each group of attributes
/// with a value. A value that is not a rule (a draft that does not make one
/// yet) shows every tab, so nothing the user typed hides behind a refusal.
fn tabs_of(rule: &serde_json::Value) -> Vec<&'static str> {
    if rule.is_object() {
        rule_tabs(rule)
    } else {
        all_tabs()
    }
}

/// Every tab core knows, in core's order, for a rule with every attribute.
fn all_tabs() -> Vec<&'static str> {
    let mut rule = serde_json::Map::new();
    for attribute in ATTRIBUTES {
        rule.insert(attribute.key.to_owned(), serde_json::Value::Bool(true));
    }
    rule_tabs(&serde_json::Value::Object(rule))
}

/// Core's sentence for a refused rule, without its `rule N:` prefix: the
/// editor is about one rule, so the index says nothing.
pub fn rule_error_words(message: &str) -> String {
    let words = message.trim();
    match words.strip_prefix("rule ") {
        Some(rest) => match rest.split_once(':') {
            Some((index, detail)) if index.trim().parse::<usize>().is_ok() => {
                let detail = detail.trim();
                let mut chars = detail.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => words.to_owned(),
                }
            }
            _ => words.to_owned(),
        },
        None => words.to_owned(),
    }
}

/// How many rules a preset has, as the manager and the toast say it: `no
/// rules` for none, since that is what it means to the store, which will not
/// attach a preset without any.
pub fn rules_words(count: usize) -> String {
    match count {
        0 => t!("preset.rules.none").to_owned(),
        _ => tpf!("preset.rules", count),
    }
}

/// A preset as the manager lists it: how many rules, what is attached, and
/// that it is locked, which stops its rules being edited.
pub fn row_detail(preset: &RoutePreset, attached: usize) -> String {
    let rules = match preset.rules() {
        Ok(rules) => rules_words(rules.len()),
        Err(_) => t!("preset.rules.unreadable").to_owned(),
    };
    let attached = match attached {
        0 => t!("preset.attached.none").to_owned(),
        _ => tpf!("preset.attached", attached),
    };
    if preset.locked {
        tf!("preset.detail.locked", rules = rules, attached = attached)
    } else {
        tf!("preset.detail", rules = rules, attached = attached)
    }
}

/// A rule as the manager's editor lists it: its name, or `Rule N · action`
/// when it has none, then what it matches as `key value` pairs, a list's
/// values joined by a comma. It is a line for a person: no JSON brackets, and
/// a value is shown the same way whether it came as a string or a number.
pub fn rule_summary(index: usize, rule: &serde_json::Value) -> String {
    let action = rule
        .get("action")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("?");
    let head = rule
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or_else(
            || tf!("preset.rule.head", index = index + 1, action = action),
            str::to_owned,
        );
    let matchers: Vec<String> = rule
        .as_object()
        .map(|obj| {
            obj.iter()
                .filter(|(key, _)| !matches!(key.as_str(), "action" | "name"))
                .map(|(key, value)| format!("{key} {}", shown(value)))
                .collect()
        })
        .unwrap_or_default();
    if matchers.is_empty() {
        head
    } else {
        format!("{head} \u{b7} {}", matchers.join(", "))
    }
}

/// A rule value as a person reads it: a list's items joined by a comma, a
/// string as it is, anything else as JSON writes it.
fn shown(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Array(items) => items.iter().map(shown).collect::<Vec<_>>().join(", "),
        other => json_scalar(other),
    }
}

/// A rule set as the manager lists it.
pub fn rule_set_detail(row: &RuleSetRow, used_by: &[String]) -> String {
    let mut parts = vec![
        manyproxy_core::redact_link(&row.url),
        manyproxy_core::format_bytes(row.bytes),
    ];
    if !used_by.is_empty() {
        parts.push(tf!("preset.rule-set.used-by", names = used_by.join(", ")));
    }
    parts.join(" \u{b7} ")
}

/// The confirm before a preset is removed: its name, and what is attached.
pub fn remove_words(name: &str, attached: usize) -> String {
    match attached {
        0 => tf!("preset.remove.none", name = name),
        _ => tpf!("preset.remove", attached, name = name),
    }
}

/// Puts the keyboard where the manager's next step is, in the change that
/// opened a draft: the name of the preset being composed, or New preset when
/// none is, since that is the field-less way in.
pub fn focus_name(composing: bool, tx: &mut Tx) {
    tx.focus(
        if composing {
            "preset-name"
        } else {
            "preset-new"
        },
        true,
    );
}

/// A rule's key and value as one line of text: a list one value per line, a
/// string as it is, anything else as JSON writes it.
fn text_of(rule: &serde_json::Value, key: &str) -> String {
    match rule.get(key) {
        Some(serde_json::Value::Array(items)) => {
            items.iter().map(json_scalar).collect::<Vec<_>>().join("\n")
        }
        Some(value) => json_scalar(value),
        None => String::new(),
    }
}

/// A JSON value as one line of text: a string as it is, anything else as
/// JSON writes it.
fn json_scalar(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// One line of a field as a JSON value: a number stays a number, anything
/// else is a string. Core's validator judges the result.
fn scalar_of(text: &str) -> serde_json::Value {
    match text.parse::<u64>() {
        Ok(number) => serde_json::Value::Number(number.into()),
        Err(_) => serde_json::Value::String(text.to_owned()),
    }
}

/// The lines of `text` that say something, trimmed.
fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The draft's field for the attribute `key`, found by its place in
    /// `ATTRIBUTES`, which is the place it holds in a draft's `fields`.
    fn field_at<'a>(draft: &'a mut RuleDraft, key: &str) -> &'a mut RuleField {
        let index = ATTRIBUTES
            .iter()
            .position(|attribute| attribute.key == key)
            .unwrap_or_else(|| panic!("{key} is not an attribute the editor offers"));
        &mut draft.fields[index]
    }

    /// The draft's field for `key`, read-only.
    fn field_of<'a>(draft: &'a RuleDraft, key: &str) -> &'a RuleField {
        let index = ATTRIBUTES
            .iter()
            .position(|attribute| attribute.key == key)
            .unwrap_or_else(|| panic!("{key} is not an attribute the editor offers"));
        &draft.fields[index]
    }

    /// Every attribute the editor offers is one core files under a tab: none
    /// falls through to Other, so the editor's tab and core's tab cannot
    /// disagree about a key the editor shows.
    #[test]
    fn every_attribute_is_filed_under_cores_tab() {
        for attribute in ATTRIBUTES {
            let rule = serde_json::json!({"action": "direct", attribute.key: true});
            let tabs = rule_tabs(&rule);
            assert!(
                tabs.contains(&attribute.tab()) && !tabs.contains(&"Other"),
                "{} lands on {} (tabs {tabs:?})",
                attribute.key,
                attribute.tab()
            );
        }
    }

    /// Core's prefix goes: the editor is about one rule.
    #[test]
    fn rule_error_words_drops_the_rule_index() {
        assert_eq!(
            rule_error_words("rule 0: field \"action\" is required"),
            "Field \"action\" is required"
        );
        assert_eq!(
            rule_error_words("invalid preset JSON"),
            "invalid preset JSON"
        );
        assert_eq!(
            rule_error_words("rule set \"a\" is not staged"),
            "rule set \"a\" is not staged",
            "a `rule set` sentence is not an index"
        );
    }

    /// The tabs are worked out when a draft is read and again when it is
    /// touched, and read from the cache in between: the view reads them every
    /// frame, so they must follow an action change without a re-read.
    #[test]
    fn the_drafts_tabs_follow_its_touches() {
        let mut draft = RuleDraft::of(Some(0), &serde_json::json!({"action": "direct"}));
        assert_eq!(draft.tabs(), ["Action"]);
        draft.action = "route".to_owned();
        assert_eq!(draft.tabs(), ["Action"], "untouched: the cache is as read");
        draft.touch();
        assert_eq!(
            draft.tabs(),
            ["Action"],
            "a bare route still has Action alone"
        );
        let field = field_at(&mut draft, "domain_suffix");
        field.value.replace_text("corp.example");
        draft.touch();
        assert_eq!(
            draft.tabs(),
            ["Action", "Domain"],
            "touched: core's tabs for it now"
        );
    }

    /// A draft's fields are one per attribute, in `ATTRIBUTES` order, each
    /// carrying its own index, and no edit adds or removes one: what a
    /// control is bound to by index stays its own field.
    #[test]
    fn a_drafts_fields_keep_their_index() {
        let rule = serde_json::json!({
            "action": "reject",
            "method": "drop",
            "domain_suffix": ["ads.example"],
        });
        let mut draft = RuleDraft::of(Some(0), &rule);
        assert_eq!(draft.fields.len(), ATTRIBUTES.len());
        for (index, (field, attribute)) in draft.fields.iter().zip(ATTRIBUTES).enumerate() {
            assert_eq!(field.index, index);
            assert_eq!(field.attribute.key, attribute.key);
        }
        draft.action = "direct".to_owned();
        draft.touch();
        assert_eq!(
            draft.fields.len(),
            ATTRIBUTES.len(),
            "a touch removes no field"
        );
        let at = draft
            .fields
            .iter()
            .position(|f| f.attribute.key == "domain_suffix");
        assert_eq!(at, ATTRIBUTES.iter().position(|a| a.key == "domain_suffix"));
        assert_eq!(
            draft
                .fields_on("Domain")
                .map(|f| f.attribute.key)
                .collect::<Vec<_>>(),
            ["domain", "domain_suffix", "domain_keyword", "domain_regex"]
        );
        assert_eq!(
            draft.fields_on("Source").count(),
            4,
            "core files four keys under Source"
        );
    }

    /// A rule round-trips through a draft: what the editor shows is what the
    /// rule holds, and what it writes back is the same rule.
    #[test]
    fn a_rule_draft_round_trips_a_rule() {
        let rule = serde_json::json!({
            "action": "route",
            "name": "Office",
            "domain_suffix": ["example.com", "example.org"],
            "source_port": 8080,
            "invert": true,
        });
        let draft = RuleDraft::of(Some(0), &rule);
        assert_eq!(draft.action, "route");
        assert_eq!(draft.name.text, "Office");
        assert_eq!(
            field_of(&draft, "domain_suffix").value.text.as_str(),
            "example.com\nexample.org"
        );
        assert_eq!(field_of(&draft, "source_port").value.text.as_str(), "8080");
        assert!(field_of(&draft, "invert").flag);
        let back = draft.to_rule().expect("the rule is sound");
        assert_eq!(back, rule);
    }

    /// An action that may not carry an exit loses it, as core's
    /// `set_rule_action` has it, and the refusal is core's own.
    #[test]
    fn an_action_change_follows_cores_rule() {
        let mut draft = RuleDraft::of(
            Some(0),
            &serde_json::json!({"action": "route", "outbound": "tag"}),
        );
        draft.action = "direct".to_owned();
        let rule = draft.to_rule().expect("direct is valid without the exit");
        assert_eq!(rule, serde_json::json!({"action": "direct"}));

        let draft = RuleDraft::of(Some(0), &serde_json::json!({"action": "warp"}));
        let error = draft.to_rule().expect_err("warp is not an action");
        assert!(error.contains("warp"), "{error}");
        assert!(error.contains("endpoint"), "{error}");
    }

    /// Old `tests/filters.rs`: the manager's row names the preset, its rule
    /// count, and what is attached.
    #[test]
    fn preset_copy_names_reasons_never_content() {
        let preset = RoutePreset {
            id: "1".to_owned(),
            name: "ads".to_owned(),
            source: "link".to_owned(),
            source_url: None,
            rules_json: r#"[{"action":"block"}]"#.to_owned(),
            updated_at: None,
            description: None,
            is_builtin: false,
            last_used_at: None,
            locked: false,
        };
        let attached = row_detail(&preset, 1);
        assert!(attached.contains("1 rule"), "{attached}");
        assert!(attached.contains("attached to 1 config"), "{attached}");
        let lone = row_detail(&preset, 0);
        assert!(lone.contains("not attached"), "{lone}");
        // The rule count reads the same in the row and in the toast: a preset
        // with none has "no rules", never a bare "0 rules".
        assert_eq!(rules_words(0), "no rules");
        assert_eq!(rules_words(1), "1 rule");
        assert_eq!(rules_words(3), "3 rules");
        let empty = RoutePreset {
            rules_json: "[]".to_owned(),
            ..preset.clone()
        };
        assert!(
            row_detail(&empty, 0).contains("no rules"),
            "{}",
            row_detail(&empty, 0)
        );
        assert!(!row_detail(&empty, 0).contains("0 rules"));
        let confirm = remove_words("ads", 1);
        assert!(
            confirm.contains("\"ads\"") && confirm.contains("1 config still uses it"),
            "{confirm}"
        );
        let many = remove_words("ads", 3);
        assert!(many.contains("3 configs still use it"), "{many}");
        assert!(
            remove_words("ads", 0).contains("Its rules go with it."),
            "an unattached preset's confirm names no config"
        );
        let unreadable = RoutePreset {
            rules_json: "not json".to_owned(),
            ..preset
        };
        assert!(
            row_detail(&unreadable, 0).contains("cannot be read"),
            "an unreadable preset says so, never a count"
        );
    }

    /// A pasted link or a preset JSON lands in the draft; a rule the store
    /// would refuse is refused with core's own words, and nothing lands.
    #[test]
    fn intake_takes_a_link_or_json_and_refuses_a_bad_rule() {
        let link = manyproxy_core::preset::preset_share_link(
            "ads",
            &[serde_json::json!({"action": "block", "domain_suffix": ["ads.example"]})],
        );
        let mut form = PresetForm::blank();
        form.intake.replace_text(link);
        assert_eq!(form.take_intake(), Ok(1));
        assert_eq!(form.name.text, "ads", "the link names the preset");
        assert!(form.intake.text.is_empty(), "the intake is taken");

        let mut form = PresetForm::blank();
        form.intake
            .replace_text(r#"{"name":"office","rules":[{"action":"direct"}]}"#);
        assert_eq!(form.take_intake(), Ok(1));

        let mut form = PresetForm::blank();
        form.intake
            .replace_text(r#"{"name":"x","rules":[{"action":"nope"}]}"#);
        let error = form
            .take_intake()
            .expect_err("an unknown action is refused");
        assert!(error.contains("\"action\""), "{error}");
        assert!(error.contains("must be one of"), "{error}");
        assert!(form.rules.is_empty(), "nothing landed");
        assert!(
            !form.intake.text.is_empty(),
            "the paste stays for the user to fix"
        );
    }
}
