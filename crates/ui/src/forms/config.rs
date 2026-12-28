//! The Add and Edit dialog's draft: its fields, its live validation, the
//! params every protocol folds into, and the one body the overlay builds.
//!
//! Belongs: the draft, the fold that turns it into `params`, and the naming of
//! the field at fault. Not here: the store write or the engine call, which the
//! worker makes (`crate::lib`), or the footer (`crate::dialog`).
//!
//! One guided path serves every protocol the importer accepts: core's
//! `guided_identity_fields` says which secret a protocol needs and
//! `fold_guided_into_params` writes the server, the server port and that secret
//! into the params. Everything else a protocol can carry stays in the JSON
//! editor behind Advanced, which is the one place the old per-protocol panels
//! collapse to.

use manyproxy_core::{
    blank_name, collision, fold_guided_into_params, guided_blank_field, guided_identity_fields,
    is_valid_config, normalize_bind, parse_endpoint, parse_port_field, pristine_template_rewrite,
    protocol_params_template, requires_lan_confirm, validate_listen_for_save, ConfigPatch,
    NewConfig, Protocol, ProxyConfig, Secret, DEFAULT_BIND, DEFAULT_GROUP, DEFAULT_PROTOCOL,
    VALID_PROTOCOLS,
};
use rune::{col, text, TextEdit, Tx};
use rune_kit::{
    Button, ButtonVariant, Collapsible, Combobox, ComboboxOption, ComboboxState, ControlSize,
    Divider, Kit,
};

use crate::dialog::{
    accessible_label, dialog_field, dialog_footer, field_control, labelled_input,
    labelled_masked_input, labelled_textarea, secret_state_caption, sheet_footer, SCROLL_FADE,
};
use crate::t;
use crate::tf;

/// Which surface opened the editor: the endpoint's own, or the whole config.
/// Both open the one draft; the kind says which field takes the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorKind {
    Endpoint,
    Config,
}

/// The dialog's sections, in the order the body builds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Identity,
    Protocol,
    Endpoint,
    Advanced,
}

impl Section {
    /// The section's title, as the body shows it.
    pub fn title(self) -> &'static str {
        match self {
            Section::Identity => t!("section.identity"),
            Section::Protocol => t!("section.protocol"),
            Section::Endpoint => t!("section.endpoint"),
            Section::Advanced => t!("section.advanced"),
        }
    }

    /// The sections in order, as the body's test reads them back.
    pub const ALL: [Section; 4] = [
        Section::Identity,
        Section::Protocol,
        Section::Endpoint,
        Section::Advanced,
    ];
}

/// One protocol the picker offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtocolChoice {
    pub id: String,
    pub title: String,
    pub value: String,
}

/// The picker's options: every protocol the store accepts, in the store's
/// order, so a protocol added there can never go missing from the dialog.
pub fn dialog_protocol_choices() -> Vec<ProtocolChoice> {
    VALID_PROTOCOLS
        .iter()
        .map(|protocol| ProtocolChoice {
            id: format!("protocol-option-{protocol}"),
            title: (*protocol).to_owned(),
            value: (*protocol).to_owned(),
        })
        .collect()
}

/// The hint under the endpoint's bind, only for a bind that reaches beyond
/// this machine. `None` for the default bind and for a blank one.
pub fn lan_hint_for_bind(bind: &str) -> Option<String> {
    let trimmed = bind.trim();
    if trimmed.is_empty() || !requires_lan_confirm(trimmed) {
        return None;
    }
    Some(format!(
        "{trimmed} is reachable from other machines on your network. Starting it asks first, and the LAN confirm names this config."
    ))
}

/// A failure the dialog keeps open for: what did not happen, which field it
/// belongs to, and the engine's own words behind the button that asks for them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormError {
    pub field: Option<&'static str>,
    pub message: String,
    pub engine_words: Option<String>,
    pub revealed: bool,
}

/// The draft one dialog edits. It lives on `App` whether or not the dialog is
/// open, so a field's `on_edit` accessor is always valid; only the view cares
/// whether an editor is open.
pub struct ConfigForm {
    pub name: TextEdit,
    pub group: TextEdit,
    /// The chosen protocol, canonical. Locked while editing an existing row.
    pub protocol: String,
    pub protocol_locked: bool,
    /// The picker's own state: open, query and highlighted row.
    pub picker: ComboboxState,
    pub server: TextEdit,
    pub server_port: TextEdit,
    /// The protocol's secret, as core's guided table names it.
    pub identity: TextEdit,
    pub bind: TextEdit,
    pub port: TextEdit,
    pub params: TextEdit,
    /// Advanced is folded shut by default: the JSON editor is the last resort,
    /// not the first thing the user meets.
    pub advanced: bool,
    /// The fields the user has edited. A live error shows on a field only
    /// once it is here, so a blank draft opens clean.
    pub touched: std::collections::BTreeSet<&'static str>,
    /// The secret is shown in plain text.
    pub reveal_secret: bool,
    /// The row the draft started from; `None` when adding.
    pub baseline: Option<ProxyConfig>,
    /// The failure the last commit's reply carried, kept until a field changes.
    pub commit_error: Option<FormError>,
    /// The guided protocol fields: a draft per field, synced with the JSON
    /// editor both ways. See `crate::forms::sections`.
    pub sections: crate::forms::sections::Sections,
    /// The library the chain hop picker picks from, as the dialog opened.
    /// A draft's own row is excluded: a chain cannot hop through itself.
    pub(crate) rows_snapshot: Vec<ProxyConfig>,
    /// Why the last chain hop edit was refused, shown under the picker.
    pub chain_error: Option<String>,
}

impl Default for ConfigForm {
    fn default() -> Self {
        ConfigForm::blank()
    }
}

/// The server port `protocol`'s blank template holds, as the Server port
/// field shows it. The template is the one source: the field never carries a
/// default of its own.
fn template_server_port(protocol: &str) -> String {
    manyproxy_core::guided_prefill_value(
        &protocol_params_template(protocol),
        &["server_port", "port", "serverPort"],
    )
}

/// The editor's panel width, which the dialog asks the kit for.
pub(crate) const DIALOG_WIDTH: f32 = 560.0;
/// The body's horizontal padding: the kit pads a dialog's header by 16 and
/// leaves its body flush, so the body takes the same.
pub(crate) const DIALOG_BODY_PADDING: f32 = 16.0;

/// Whether the protocol's editor shows the Server and Server port rows.
/// Virtual kinds author their params raw; tailscale joins a mesh through
/// the control server its auth key names and dials no server of its own,
/// exactly as core's `guided_blank_field` exempts it.
fn dials_a_server(protocol: &str) -> bool {
    !manyproxy_core::is_virtual_protocol(protocol) && protocol != "tailscale"
}

impl ConfigForm {
    /// A blank draft: the default protocol's template, the default group and
    /// bind, and a port left to auto-assign. The template carries a default
    /// server port, so the field shows it: what the draft stores is what the
    /// user sees, and clearing the field is a blank row, reported as one.
    pub fn blank() -> ConfigForm {
        let params = protocol_params_template(DEFAULT_PROTOCOL);
        ConfigForm {
            name: TextEdit::new(""),
            group: TextEdit::new(""),
            protocol: DEFAULT_PROTOCOL.to_owned(),
            protocol_locked: false,
            picker: ComboboxState::default(),
            server: TextEdit::new(""),
            server_port: TextEdit::new(template_server_port(DEFAULT_PROTOCOL)),
            identity: TextEdit::new(""),
            bind: TextEdit::new(DEFAULT_BIND),
            port: TextEdit::new(""),
            params: TextEdit::new(params.clone()),
            advanced: false,
            touched: std::collections::BTreeSet::new(),
            reveal_secret: false,
            baseline: None,
            commit_error: None,
            sections: {
                let mut sections = crate::forms::sections::Sections::new();
                sections.sync(DEFAULT_PROTOCOL, &params);
                sections
            },
            rows_snapshot: Vec::new(),
            chain_error: None,
        }
    }

    /// A draft over an existing row: every field the dialog shows is read back
    /// out of the stored params, and the protocol is locked.
    pub fn prefilled(config: &ProxyConfig) -> ConfigForm {
        let params = config.params.expose();
        let identity = guided_identity_fields(&config.protocol)
            .map(|guided| guided.read_keys)
            .unwrap_or(&[]);
        ConfigForm {
            name: TextEdit::new(config.name.clone()),
            group: TextEdit::new(if config.group == DEFAULT_GROUP {
                String::new()
            } else {
                config.group.clone()
            }),
            protocol: config.protocol.clone(),
            protocol_locked: true,
            picker: ComboboxState::default(),
            server: TextEdit::new(manyproxy_core::guided_prefill_value(
                params,
                &["server", "address"],
            )),
            server_port: TextEdit::new(manyproxy_core::guided_prefill_value(
                params,
                &["server_port", "port", "serverPort"],
            )),
            identity: TextEdit::new(manyproxy_core::guided_prefill_value(params, identity)),
            bind: TextEdit::new(config.bind_ip.clone()),
            port: TextEdit::new(config.port.to_string()),
            params: TextEdit::new(params),
            advanced: false,
            touched: std::collections::BTreeSet::new(),
            reveal_secret: false,
            baseline: Some(config.clone()),
            commit_error: None,
            sections: {
                let mut sections = crate::forms::sections::Sections::new();
                sections.sync(&config.protocol, config.params.expose());
                sections
            },
            rows_snapshot: Vec::new(),
            chain_error: None,
        }
    }

    /// The protocol the draft will store: its own, or the locked one.
    pub fn protocol_text(&self) -> String {
        self.protocol.clone()
    }

    /// The picker chose `protocol`. A pristine template is rewritten to the
    /// new protocol's; a draft the user has typed into keeps its own keys.
    pub fn set_protocol(&mut self, protocol: &str) {
        if self.protocol_locked {
            return;
        }
        let Some(canonical) = Protocol::parse(protocol)
            .map(Protocol::as_str)
            .filter(|name| VALID_PROTOCOLS.contains(name))
        else {
            return;
        };
        if canonical == self.protocol {
            return;
        }
        let previous = self.protocol.clone();
        let pristine = self.params.text == protocol_params_template(&previous);
        self.params.replace_text(pristine_template_rewrite(
            &self.params.text,
            &previous,
            canonical,
        ));
        self.protocol = canonical.to_owned();
        // The Server port field follows a pristine template to the new
        // protocol's default. A port the user typed is theirs: the field is
        // compared with the default it started from, not with the JSON.
        let was_default = self.server_port.text.trim() == template_server_port(&previous);
        if pristine && was_default {
            self.server_port
                .replace_text(template_server_port(canonical));
        }
        self.commit_error = None;
        self.sections.sync(canonical, &self.params.text);
    }

    /// A field changed: the failure the last reply carried is stale, and the
    /// field has been touched, so its live errors may show.
    pub fn touch(&mut self, field: &'static str) {
        self.commit_error = None;
        self.touched.insert(field);
    }

    /// One guided section field changed: fold the whole section into the
    /// JSON editor and re-read the fields, so both agree. The JSON editor
    /// stays the source of truth; a hand edit there is re-read by the next
    /// sync.
    pub fn section_edited(&mut self, key: &'static str) {
        self.commit_error = None;
        let protocol = self.protocol.clone();
        let folded = self.sections.edited(&protocol, &self.params.text, key);
        self.params.replace_text(folded);
    }

    /// One guided section switch flipped.
    pub fn section_flagged(&mut self, key: &'static str) {
        self.commit_error = None;
        let protocol = self.protocol.clone();
        let on = !self.sections.flag(key);
        let folded = self.sections.flagged(&protocol, &self.params.text, key, on);
        self.params.replace_text(folded);
    }

    /// One guided section select chose a value.
    pub fn section_chose(&mut self, key: &'static str, value: &str) {
        self.commit_error = None;
        let protocol = self.protocol.clone();
        let folded = self
            .sections
            .chose(&protocol, &self.params.text, key, value);
        self.params.replace_text(folded);
    }

    /// The guided fields re-read the JSON editor's text: a hand edit in
    /// Advanced is the source of truth for everything the fields show.
    pub fn sync_sections(&mut self) {
        let protocol = self.protocol.clone();
        self.sections.sync(&protocol, &self.params.text);
    }

    /// A section field set whole (a test or the fold's own re-read): the
    /// text lands in the field, then the fold runs as a typed edit does.
    pub fn section_edited_text(&mut self, key: &'static str, value: &str) {
        if let Some(edit) = self.sections.fields.get_mut(key) {
            edit.replace_text(value);
        }
        self.section_edited(key);
    }

    /// A section switch set on or off (a test): the fold runs as a press
    /// does, to the state `on`.
    pub fn section_flagged_switch(&mut self, key: &'static str) {
        let on = !self.sections.flag(key);
        let protocol = self.protocol.clone();
        let folded = self.sections.flagged(&protocol, &self.params.text, key, on);
        self.params.replace_text(folded);
    }

    /// The guided surface is rendered by the sections module.
    pub fn sections_element(
        &self,
        kit: &'static Kit,
        layer: &mut Vec<rune::El>,
    ) -> Option<rune::El> {
        crate::forms::sections::element(self, kit, layer)
    }

    /// The chain's hop picker added the picked row. The store's own rules
    /// decide: an invalid hop is refused and stays out of the nodes, with
    /// the refusal in `chain_error` for the field to show.
    pub fn chain_hop_added(&mut self) {
        let picked = self.sections.hop_pick().to_owned();
        let Some(candidate) = self
            .rows_snapshot
            .iter()
            .find(|row| row.id == picked)
            .cloned()
        else {
            self.chain_error = Some(t!("form.config.guided.chain-pick-first").to_owned());
            return;
        };
        self.chain_hop_put(candidate, self.chain_nodes().len(), false);
    }

    /// The picker replaced one hop.
    pub fn chain_hop_replaced(&mut self, index: usize) {
        let picked = self.sections.hop_pick().to_owned();
        let Some(candidate) = self
            .rows_snapshot
            .iter()
            .find(|row| row.id == picked)
            .cloned()
        else {
            self.chain_error = Some(t!("form.config.guided.chain-pick-first").to_owned());
            return;
        };
        self.chain_hop_put(candidate, index, true);
    }

    /// One hop removed.
    pub fn chain_hop_removed(&mut self, index: usize) {
        let mut nodes = self.chain_nodes();
        if index >= nodes.len() {
            return;
        }
        nodes.remove(index);
        self.chain_hop_landed(nodes, None);
    }

    /// Writes `candidate` into the chain at `index`, after the store's own
    /// rule for the position says the hop may stand there.
    fn chain_hop_put(&mut self, candidate: ProxyConfig, index: usize, replacing: bool) {
        let existing = self.chain_rules();
        let candidate_rule = manyproxy_core::chain_hop_rule(&candidate);
        if let Some(refusal) =
            manyproxy_core::chain_hop_rejection(&existing, candidate_rule, index, replacing)
        {
            self.chain_error = Some(refusal);
            return;
        }
        let mut nodes = self.chain_nodes();
        if replacing {
            if index >= nodes.len() {
                self.chain_error = Some(t!("form.config.guided.chain-out-of-range").to_owned());
                return;
            }
            nodes[index] = serde_json::Value::String(candidate.id.clone());
        } else {
            nodes.push(serde_json::Value::String(candidate.id.clone()));
        }
        self.chain_hop_landed(nodes, None);
    }

    /// The chain's nodes as they stand now.
    pub fn chain_nodes(&self) -> Vec<serde_json::Value> {
        manyproxy_core::chain_nodes_of(&self.params.text)
    }

    /// The rows the hop picker offers: every snapshot row whose rule lets it
    /// stand as a hop at all. A chain row and a protocol no engine serves are
    /// not offered, so the picker can never offer a hop Start refuses.
    pub fn hop_candidates(&self) -> Vec<ProxyConfig> {
        self.rows_snapshot
            .iter()
            .filter(|row| manyproxy_core::chain_hop_rule(row).is_ok())
            .cloned()
            .collect()
    }

    /// The rule each standing hop falls under, by its row or its inline
    /// shape.
    fn chain_rules(&self) -> Vec<manyproxy_core::ChainHopRule> {
        self.chain_nodes()
            .iter()
            .map(|node| match node {
                serde_json::Value::String(id) => self
                    .rows_snapshot
                    .iter()
                    .find(|row| row.id == id.trim())
                    .ok_or_else(|| "the hop's row is not in the library".to_owned())
                    .and_then(manyproxy_core::chain_hop_rule),
                serde_json::Value::Object(map) => manyproxy_core::chain_inline_hop_rule(map),
                _ => Err("that hop is not a row reference or an inline outbound".to_owned()),
            })
            .filter_map(|rule| rule.ok())
            .collect()
    }

    /// A settled hop list: folded into the JSON and the picker spent.
    fn chain_hop_landed(&mut self, nodes: Vec<serde_json::Value>, error: Option<String>) {
        let folded = self.sections.fold_chain_nodes(&self.params.text, &nodes);
        self.params.replace_text(folded);
        self.chain_error = error;
    }

    /// Generate filled the identity with a fresh UUIDv4.
    pub fn generate_uuid_identity(&mut self) {
        let generated = manyproxy_core::generate_uuid_v4();
        self.identity.replace_text(generated);
        self.touch("uuid");
    }

    /// Generate filled the identity with a fresh WireGuard private key.
    pub fn generate_wireguard_identity(&mut self) {
        let generated = manyproxy_core::generate_wireguard_key();
        self.identity.replace_text(generated);
        self.touch("uuid");
    }

    /// Whether a field's live error may show. Validation is live — it reacts
    /// as the user types — but a blank draft does not open accusing Name and
    /// Server: an error shows once the field has been edited, or once a
    /// commit was tried and the store named it. The commit button is still
    /// unavailable either way.
    fn shows_error(&self, field: &str) -> bool {
        self.touched.contains(field)
            || self
                .commit_error
                .as_ref()
                .is_some_and(|error| error.field == Some(field))
    }

    /// The params the draft would store: the JSON editor's text with the
    /// guided rows folded in. One path for every protocol.
    pub fn effective_params(&self) -> String {
        let identity = guided_identity_fields(&self.protocol)
            .and_then(|guided| guided.key.map(|key| (key, guided.read_keys)));
        fold_guided_into_params(
            &self.params.text,
            &self.server.text,
            &self.server_port.text,
            identity,
            &self.identity.text,
        )
    }

    /// The draft as a new row.
    pub fn as_new(&self) -> NewConfig {
        let group = self.group.text.trim();
        NewConfig {
            name: self.name.text.trim().to_owned(),
            protocol: self.protocol_text(),
            params: Secret::new(self.effective_params()),
            group: if group.is_empty() {
                DEFAULT_GROUP.to_owned()
            } else {
                group.to_owned()
            },
            bind_ip: self.bind.text.trim().to_owned(),
            port: self.port.text.trim().to_owned(),
        }
    }

    /// The draft as a patch against `baseline`: only what the user changed
    /// reaches the store, so an untouched secret is never rewritten.
    pub fn as_patch_vs(&self, baseline: &ProxyConfig) -> ConfigPatch {
        fn changed(current: String, baseline: &str) -> Option<String> {
            (current != baseline).then_some(current)
        }
        fn changed_secret(current: Secret, baseline: &Secret) -> Option<Secret> {
            (current.expose() != baseline.expose()).then_some(current)
        }
        let current = self.as_new();
        ConfigPatch {
            name: changed(current.name, &baseline.name),
            protocol: changed(current.protocol, &baseline.protocol),
            params: changed_secret(current.params, &baseline.params),
            group: changed(current.group, &baseline.group),
            bind_ip: changed(current.bind_ip, &baseline.bind_ip),
            port: changed(current.port, &baseline.port.to_string()),
        }
    }

    /// Whether the draft differs from the row it started from.
    pub fn is_dirty(&self) -> bool {
        match &self.baseline {
            Some(baseline) => {
                let patch = self.as_patch_vs(baseline);
                patch.name.is_some()
                    || patch.protocol.is_some()
                    || patch.params.is_some()
                    || patch.group.is_some()
                    || patch.bind_ip.is_some()
                    || patch.port.is_some()
            }
            None => true,
        }
    }

    /// The id the draft's row carries, or `None` while adding.
    pub fn row_id(&self) -> Option<&str> {
        self.baseline.as_ref().map(|row| row.id.as_str())
    }

    /// The element key of the draft: one per row, and one for a new row, so
    /// every surface that opens the editor opens the same draft.
    pub fn draft_key(&self) -> String {
        format!("config-draft-{}", self.row_id().unwrap_or("new"))
    }

    /// Every live failure, in the order the fields are laid out, each naming
    /// the field it belongs to. `rows` is the library the endpoint is checked
    /// against, so a port another row already serves is refused here and not
    /// only by the store.
    pub fn live_errors(&self, rows: &[ProxyConfig]) -> Vec<(&'static str, String)> {
        let mut errors = Vec::new();
        if let Some((field, message)) = blank_name(&self.name.text) {
            errors.push((field, message));
        }
        let params = self.effective_params();
        let mut guided = guided_blank_field(&params, &self.protocol);
        // The Server port field is the truth about the port. The fold leaves an
        // empty row alone, so the template's default would survive a field the
        // user cleared and be stored without them ever seeing it.
        if self.server_port.text.trim().is_empty()
            && dials_a_server(&self.protocol)
            && !matches!(guided, Some(("guided_server", _)))
        {
            guided = Some((
                "guided_port",
                t!("form.config.errors.port-required").to_owned(),
            ));
        }
        if let Some((field, message)) = &guided {
            errors.push((*field, message.clone()));
        }
        // The folded params fail the store's check whenever a guided row is
        // blank, and that gap is already named on the row that fills it. The
        // JSON editor behind Advanced is blamed only when no guided row
        // explains the failure, so a field the user never opened is never
        // marked for a gap elsewhere.
        if guided.is_none() && !is_valid_config(&self.protocol, &params) {
            errors.push((
                "params",
                tf!("form.config.errors.params", protocol = self.protocol),
            ));
        }
        let bind = self.bind.text.trim();
        let bind = if bind.is_empty() {
            DEFAULT_BIND.to_owned()
        } else {
            match normalize_bind(bind) {
                Some(bind) => bind,
                None => {
                    errors.push(("bind_ip", tf!("form.config.errors.bind", bind = bind)));
                    String::new()
                }
            }
        };
        let port = self.port.text.trim();
        match parse_port_field(port) {
            // An empty port is auto-assign, which the store resolves.
            Ok(None) => {}
            Ok(Some(port)) => {
                if let Err(error) = validate_listen_for_save(&self.name.text, &bind, port) {
                    errors.push(("port", error.to_string()));
                }
                if let Some(row) = collision(
                    rows,
                    self.row_id().unwrap_or_default(),
                    &manyproxy_core::EndpointValue {
                        bind: bind.clone(),
                        port,
                    },
                ) {
                    errors.push((
                        "port",
                        tf!(
                            "form.config.errors.port-conflict",
                            bind = bind,
                            port = port,
                            first = row.name
                        ),
                    ));
                }
            }
            Err(error) => errors.push((error.field, error.message)),
        }
        errors
    }

    /// The row a concrete endpoint collides with, if any. `None` while the
    /// port is left to auto-assign.
    pub fn endpoint_collision(
        &self,
        rows: &[ProxyConfig],
    ) -> Option<manyproxy_core::EndpointCollision> {
        let bind = self.bind.text.trim();
        let port = self.port.text.trim();
        if port.is_empty() || port.eq_ignore_ascii_case("auto") {
            return None;
        }
        let value = parse_endpoint(bind, port).ok()?;
        collision(rows, self.row_id().unwrap_or_default(), &value)
    }

    /// The message on one field: the failure the last reply named there, else
    /// the live one. `None` when the field is sound.
    ///
    /// A port collision is the one failure whose words wait for the keyboard:
    /// it is a failure the moment the port is typed, so the field is marked
    /// and the commit refused, but the row it collides with is named only
    /// while the field has focus, because a message nobody is reading is
    /// noise.
    pub fn field_error(&self, field: &str, rows: &[ProxyConfig]) -> Option<String> {
        if let Some(error) = &self.commit_error {
            if error.field == Some(field) {
                return Some(error.message.clone());
            }
        }
        if !self.shows_error(field) {
            return None;
        }
        let message = self
            .live_errors(rows)
            .into_iter()
            .find(|(name, _)| *name == field)
            .map(|(_, message)| message)?;
        if field == "port" && self.endpoint_collision(rows).is_some() && !self.port.focused {
            return None;
        }
        Some(message)
    }

    /// The failure that belongs to no single field: the reply's own words.
    pub fn form_error(&self) -> Option<&FormError> {
        self.commit_error
            .as_ref()
            .filter(|error| error.field.is_none())
    }

    /// Whether the draft can be committed: no live failure, and, while
    /// editing, something changed.
    pub fn can_commit(&self, rows: &[ProxyConfig]) -> bool {
        self.live_errors(rows).is_empty() && self.is_dirty()
    }

    /// How many of the automatic ports are free on this draft's bind. A count
    /// the user can act on, so the dialog can say what auto-assign will do.
    pub fn port_budget_text(&self, rows: &[ProxyConfig]) -> String {
        let bind = self.bind.text.trim();
        let key =
            manyproxy_core::normalize_bind_key(if bind.is_empty() { DEFAULT_BIND } else { bind });
        let used: std::collections::HashSet<u16> = rows
            .iter()
            .filter(|row| manyproxy_core::normalize_bind_key(&row.bind_ip) == key)
            .map(|row| row.port)
            .collect();
        let candidates = manyproxy_core::auto_port_candidates().count();
        let free = manyproxy_core::auto_port_candidates()
            .filter(|port| !used.contains(port))
            .count();
        tf!(
            "form.config.port-budget",
            free = free,
            candidates = candidates
        )
    }

    /// The element key of one field's control.
    pub fn field_key(field: &str) -> &'static str {
        match field {
            "name" => "config-name",
            "group" => "config-group",
            "protocol" => "config-protocol",
            "guided_server" => "config-server",
            "guided_port" => "config-server-port",
            "uuid" => "config-identity",
            "bind_ip" => "config-bind",
            "port" => "config-port",
            "params" => "config-params",
            _ => "config-name",
        }
    }

    /// Puts the keyboard on the control `field` names, in the change that
    /// opened the dialog. The kit's modal then keeps the trap: it lands on
    /// what the change focused, and hands focus back where it was on close.
    pub fn focus_field(field: &str, tx: &mut Tx) {
        tx.focus(Self::field_key(field), true);
    }

    /// The protocol's credential field, by the name core's guided table gives
    /// it. One protocol table, one spelling.
    pub fn identity_field_label(protocol: &str) -> String {
        accessible_label(&tf!(
            "form.config.credential.label-for",
            protocol = protocol,
            needs = guided_identity_fields(protocol)
                .map(|guided| guided.needs)
                .unwrap_or_else(|| t!("form.config.no-secret"))
        ))
    }

    /// The dialog's body: Identity, Protocol, Endpoint, Advanced, then the
    /// footer. `rows` is the library the endpoint is validated against.
    pub fn element(
        &self,
        app: &crate::App,
        kit: &'static Kit,
        layer: &mut Vec<rune::El>,
    ) -> rune::El {
        let rows = &app.rows;
        let error = |field: &str| self.field_error(field, rows);
        let invalid = |field: &str| error(field).is_some();

        let identity = col()
            .key("config-section-identity")
            .w_full()
            .gap(12.0)
            .child(section_title(Section::Identity, kit))
            .child(dialog_field(
                kit,
                "config-field-name",
                t!("form.config.name.label"),
                true,
                error("name").as_deref(),
                field_control(
                    "config-name",
                    labelled_input(t!("form.config.name.label"), &self.name)
                        .placeholder(t!("form.config.name.placeholder"))
                        .invalid(invalid("name"))
                        .on_edit(|app: &mut crate::App| &mut app.form.name)
                        .on_change(|app: &mut crate::App, _| app.form.touch("name"))
                        .build(kit),
                ),
            ))
            .child(dialog_field(
                kit,
                "config-field-group",
                t!("form.config.group.label"),
                false,
                None,
                field_control(
                    "config-group",
                    labelled_input(t!("form.config.group.label"), &self.group)
                        .placeholder(t!("nav.ungrouped"))
                        .on_edit(|app: &mut crate::App| &mut app.form.group)
                        .on_change(|app: &mut crate::App, _| app.form.touch("group"))
                        .build(kit),
                ),
            ));

        let options: Vec<ComboboxOption> = dialog_protocol_choices()
            .into_iter()
            .map(|choice| ComboboxOption::new(choice.id, choice.title))
            .collect();
        let picker = Combobox::new(
            "config-protocol",
            &self.picker,
            &options,
            |app: &mut crate::App| &mut app.form.picker,
        )
        .label(t!("form.config.protocol.label"))
        .current(Some(&format!("protocol-option-{}", self.protocol)))
        .placeholder(t!("form.config.protocol.label"))
        .search_placeholder(t!("form.config.protocol.search"))
        .disabled(self.protocol_locked)
        // The kit's combobox takes a width, not a fill: the dialog's width
        // less the body's padding on each side, so the picker lines up with
        // the fields above and below it.
        .width(DIALOG_WIDTH - DIALOG_BODY_PADDING * 2.0)
        .on_choose(|app: &mut crate::App, id: &str, _| {
            let value = id.trim_start_matches("protocol-option-").to_owned();
            app.form.set_protocol(&value);
        })
        .build(kit, layer);
        let needs = guided_identity_fields(&self.protocol)
            .map(|guided| guided.needs)
            .unwrap_or("no secret");
        let mut protocol = col()
            .key("config-section-protocol")
            .w_full()
            .gap(12.0)
            .child(section_title(Section::Protocol, kit))
            .child(dialog_field(
                kit,
                "config-field-protocol",
                t!("form.config.protocol.label"),
                true,
                Some(if self.protocol_locked {
                    t!("form.config.protocol.locked")
                } else {
                    t!("form.config.protocol.all")
                }),
                picker,
            ));
        if dials_a_server(&self.protocol) {
            protocol = protocol
                .child(dialog_field(
                    kit,
                    "config-field-server",
                    t!("form.config.server.label"),
                    true,
                    error("guided_server").as_deref(),
                    field_control(
                        "config-server",
                        labelled_input(t!("form.config.server.label"), &self.server)
                            .placeholder(t!("form.config.server.placeholder"))
                            .invalid(invalid("guided_server"))
                            .on_edit(|app: &mut crate::App| &mut app.form.server)
                            .on_change(|app: &mut crate::App, _| app.form.touch("guided_server"))
                            .build(kit),
                    ),
                ))
                .child(dialog_field(
                    kit,
                    "config-field-server-port",
                    t!("form.config.server-port.label"),
                    true,
                    error("guided_port").as_deref(),
                    field_control(
                        "config-server-port",
                        labelled_input(t!("form.config.server-port.label"), &self.server_port)
                            .placeholder(t!("form.config.server-port.placeholder"))
                            .invalid(invalid("guided_port"))
                            .on_edit(|app: &mut crate::App| &mut app.form.server_port)
                            .on_change(|app: &mut crate::App, _| app.form.touch("guided_port"))
                            .build(kit),
                    ),
                ));
        }
        protocol = protocol.child(
            col()
                .key("config-identity-row")
                .w_full()
                .gap(4.0)
                .items_start()
                .child(dialog_field(
                    kit,
                    "config-field-identity",
                    t!("form.config.credential.label"),
                    false,
                    Some(&tf!(
                        "form.config.credential.help",
                        protocol = self.protocol,
                        needs = needs,
                        state = secret_state_caption(&self.identity.text, self.reveal_secret)
                    )),
                    field_control(
                        "config-identity",
                        labelled_masked_input(
                            &ConfigForm::identity_field_label(&self.protocol),
                            &self.identity,
                        )
                        .placeholder(t!("form.config.credential.placeholder"))
                        .revealed(self.reveal_secret)
                        .invalid(invalid("uuid"))
                        // The reveal sits inside the field, as the kit draws
                        // a trailing accessory: one control, not a second row.
                        .trailing(
                            Button::new(if self.reveal_secret {
                                t!("form.config.hide")
                            } else {
                                t!("form.config.show")
                            })
                            .variant(ButtonVariant::Ghost)
                            .control_size(ControlSize::Small)
                            .help(t!("form.config.reveal-help"))
                            .on_press(|app: &mut crate::App| {
                                app.form.reveal_secret = !app.form.reveal_secret
                            })
                            .build(kit)
                            .key("config-identity-reveal"),
                        )
                        .on_edit(|app: &mut crate::App| &mut app.form.identity)
                        .on_change(|app: &mut crate::App, _| app.form.touch("uuid"))
                        .build(kit),
                    ),
                )),
        );

        // The guided protocol fields: the protocol's own block, then the
        // shared stream/TLS/mux/dial details. Nothing here for a protocol
        // the sections do not name, as before.
        let guided = self.sections_element(kit, layer);

        // The port field is marked the moment its port collides, and says
        // which row it collides with once it has the keyboard: the message
        // waits for a reader, the mark does not.
        let port_taken = self.endpoint_collision(rows).is_some();
        let mut endpoint = col()
            .key("config-section-endpoint")
            .w_full()
            .gap(12.0)
            .child(section_title(Section::Endpoint, kit))
            .child(dialog_field(
                kit,
                "config-field-bind",
                t!("form.config.bind.label"),
                false,
                error("bind_ip").as_deref(),
                field_control(
                    "config-bind",
                    labelled_input(t!("form.config.bind.label"), &self.bind)
                        .placeholder(DEFAULT_BIND)
                        .invalid(invalid("bind_ip"))
                        .on_edit(|app: &mut crate::App| &mut app.form.bind)
                        .on_change(|app: &mut crate::App, _| app.form.touch("bind_ip"))
                        .build(kit),
                ),
            ))
            .child(dialog_field(
                kit,
                "config-field-port",
                t!("form.config.port.label"),
                false,
                error("port").as_deref(),
                field_control(
                    "config-port",
                    labelled_input(t!("form.config.port.label"), &self.port)
                        .placeholder(t!("form.config.port.placeholder"))
                        .invalid(invalid("port") || port_taken)
                        .on_edit(|app: &mut crate::App| &mut app.form.port)
                        .on_change(|app: &mut crate::App, _| app.form.touch("port"))
                        .build(kit),
                ),
            ));
        // The budget is auto-assign's explanation, so it is shown only while
        // the port is left to auto-assign: beside a typed port, above all a
        // wrong one, it is a line nobody asked for.
        let port = self.port.text.trim();
        if port.is_empty() || port.eq_ignore_ascii_case("auto") {
            endpoint = endpoint.child(
                text(self.port_budget_text(rows))
                    .key("config-port-budget")
                    .role("status")
                    .font(kit.ty.small)
                    .color(kit.c.text_muted),
            );
        }
        if let Some(hint) = lan_hint_for_bind(&self.bind.text) {
            endpoint = endpoint.child(
                text(hint)
                    .key("lan-hint")
                    .role("status")
                    .font(kit.ty.small)
                    .color(crate::palette::tones(kit.dark).advisory_text[0])
                    .wrap(),
            );
        }

        let advanced = Collapsible::new(Section::Advanced.title(), self.advanced)
            .arrow_always()
            .on_toggle(|app: &mut crate::App| app.form.advanced = !app.form.advanced)
            .child(dialog_field(
                kit,
                "config-field-params",
                t!("form.config.params.label"),
                false,
                error("params").as_deref(),
                field_control(
                    "config-params",
                    labelled_textarea(t!("form.config.params.label"), &self.params)
                        .rows(6)
                        .max_height(180.0)
                        .invalid(invalid("params"))
                        .on_edit(|app: &mut crate::App| &mut app.form.params)
                        .on_change(|app: &mut crate::App, _| {
                            // A hand edit in the Advanced JSON is the source
                            // of truth: the guided fields re-read it before
                            // the next fold, so a hand edit is never lost.
                            app.form.touch("params");
                            app.form.sync_sections();
                        })
                        .build(kit),
                ),
            ))
            // The JSON editor is a sheet of its own: one button folds it shut
            // again, and it names that, so the section never needs a second
            // Close beside the dialog's own.
            .child(sheet_footer(
                kit,
                "config-advanced",
                "config-advanced-done",
                |app: &mut crate::App| app.form.advanced = false,
            ))
            .build(kit)
            .key("config-section-advanced");

        let mut ordered = vec![identity, protocol, endpoint, advanced];
        if let Some(guided) = guided {
            // The guided fields stand between Protocol and Endpoint: the
            // protocol's own rows above them, the endpoint and Advanced
            // below.
            ordered.insert(2, guided);
        }
        let body = col()
            .key(self.draft_key())
            .w_full()
            // 12 between sections and 12 inside one: the panel is as tall as
            // the form needs, up to the window, and every point is a field
            // the user can reach.
            .gap(12.0)
            // The sections in the contract's order, with the guided fields
            // slotted where the old per-protocol panels sat.
            .children(ordered);
        // The failure that belongs to no field stands between the scroll and
        // the footer, pinned: it is the answer to the button beside it, and a
        // message at the bottom of a scrolled body is a message nobody reads.
        let failure = self.form_error().map(|failure| form_failure(failure, kit));
        // The footer and the failure stand outside the scroll, so both are
        // always on screen whatever the sections above do.
        col()
            .key("config-body")
            .w_full()
            .shrink()
            .min_h(0.0)
            // The kit pads a dialog's header and leaves its body flush. The
            // body takes the same padding, so its labels start where the
            // header's title does and not on the panel's edge.
            .px(DIALOG_BODY_PADDING)
            .pb(DIALOG_BODY_PADDING)
            .gap(12.0)
            .child(
                col()
                    .key("config-scroll")
                    .w_full()
                    .shrink()
                    .min_h(0.0)
                    // Padding equals the fade, so the first title and the last
                    // field sit clear of it before anything has scrolled.
                    .pt(SCROLL_FADE)
                    .clip_fade(0.0, SCROLL_FADE, 0.0, SCROLL_FADE)
                    .scroll(Default::default())
                    .child(body.pb(SCROLL_FADE)),
            )
            .children(failure)
            .child(
                Divider::horizontal()
                    .build(kit)
                    .key("config-footer-divider"),
            )
            .child(dialog_footer(
                kit,
                if self.baseline.is_some() {
                    "edit"
                } else {
                    "add"
                },
                "config-cancel",
                "config-commit",
                // A commit the draft cannot honour is refused before it is
                // sent, and the button says so by being unavailable.
                self.can_commit(rows),
                |app: &mut crate::App| app.close_editor(),
                |app: &mut crate::App| app.commit_editor(),
            ))
    }
}

/// One section's title.
fn section_title(section: Section, kit: &Kit) -> rune::El {
    text(section.title())
        .key(format!("config-title-{}", section.title().to_lowercase()))
        .font(kit.ty.small_medium)
        .color(kit.c.text_muted)
}

/// The failure that belongs to no field: what did not happen, why at the
/// user's level, and the button that shows the engine's own words.
fn form_failure(failure: &FormError, kit: &'static Kit) -> rune::El {
    let mut block = col()
        .key("config-failure")
        .role("status")
        .label(failure.message.clone())
        .w_full()
        .gap(8.0)
        .child(
            text(failure.message.clone())
                .key("config-failure-message")
                .font(kit.ty.ui)
                .color(crate::palette::tones(kit.dark).failed_text[0])
                .wrap(),
        );
    if let Some(words) = &failure.engine_words {
        let words = words.clone();
        block = block.child(
            Button::new(if failure.revealed {
                "Hide what mihomo said"
            } else {
                "Show what mihomo said"
            })
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(|app: &mut crate::App| app.toggle_engine_words())
            .build(kit)
            .key("config-show-engine"),
        );
        if failure.revealed {
            block = block.child(
                text(words)
                    .key("config-engine-words")
                    .font(kit.ty.mono)
                    .color(kit.c.text_muted)
                    .wrap(),
            );
        }
    }
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_protocol_choices_mirror_the_picker_table() {
        let choices = dialog_protocol_choices();
        assert!(!choices.is_empty(), "the dialog offers protocols");
        assert_eq!(
            choices.len(),
            VALID_PROTOCOLS.len(),
            "same table, same length"
        );
        for (choice, expected) in choices.iter().zip(VALID_PROTOCOLS.iter()) {
            assert_eq!(choice.value, *expected, "order follows the table");
            assert_eq!(choice.title, *expected, "title is the protocol");
            assert_eq!(
                choice.id,
                format!("protocol-option-{expected}"),
                "ids stay stable for the tests that click them"
            );
        }
    }
}
