//! Deterministic fuzz and hostile-input stress tests.
//!
//! No external fuzz crate: a fixed xorshift PRNG and hand-built mutations
//! make every run reproducible. The tests cover the core parsers and store
//! boundaries, every editable UI field, and random user gestures across the
//! shell while asserting state invariants at each step.

use std::collections::HashSet;

use manyproxy_core::{
    classify_open_with, decode_route_link, import_file_content, import_multi_file_contents,
    import_openvpn_conf, import_subscription_body, import_text, is_addsub_attempt,
    looks_like_openvpn_conf, looks_like_preset_json, parse_addsub_link, parse_link,
    parse_preset_json, reject_file_bytes, validate_preset_rules, NewConfig, Secret, Store,
};
use rune::{Key, KeyEvent, Mods, Runtime};

use super::*;
use crate::settings::{self, Settings};

type FieldGetter = for<'a> fn(&'a mut App) -> &'a mut rune::TextEdit;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        assert!(n > 0, "PRNG range must be non-empty");
        (self.next() % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

fn hostile() -> Vec<String> {
    let mut out = vec![
        String::new(),
        " ".to_owned(),
        "\u{0}\u{1}\u{7f}\u{feff}".to_owned(),
        "   \t\r\n  ".to_owned(),
        "\u{202e}gnp.exe\u{202c}".to_owned(),
        "名字🙂\u{200b}\u{200d}e\u{0301}".to_owned(),
        "A".repeat(4096),
        format!("{}\u{0}tail", "x".repeat(2048)),
        format!("{}{}", "[".repeat(200), "]".repeat(200)),
        "\"\\'`$(){}[]<>|&;:*?~".to_owned(),
        "127.0.0.1\n127.0.0.1\t\"' OR 1=1;--".to_owned(),
        "9".repeat(5000),
        "http://[::1\n@exa mple.com:99999".to_owned(),
        "{\"type\":\"shadowsocks\",\"server\":\"\",\"server_port\":0}".to_owned(),
        "vmess://not-base64-%%%\u{0}".to_owned(),
    ];
    // A valid-looking JSON object with duplicate keys and odd whitespace.
    out.push(format!(
        "{{\"a\":1,\"a\":2,\"nested\":{}}}",
        "{\"x\":1,".repeat(80) + "null" + &"}".repeat(80)
    ));
    out
}

fn mutate(rng: &mut Rng, base: &str) -> String {
    const WEIRD: &[char] = &[
        '\0', '\u{1}', '\u{7f}', '\u{200b}', '\u{202e}', '\u{feff}', '\n', '\r', '\t', ' ', '@',
        '#', '%', '?', '&', '=', '/', '\\', '"', '\'', '{', '}', '[', ']', ':', ',', ';', '<', '>',
        '|', '🙂', '名', 'é',
    ];
    let mut chars: Vec<char> = base.chars().collect();
    let ops = 1 + rng.below(6);
    for _ in 0..ops {
        match rng.below(7) {
            0 => {
                let n = rng.below(chars.len() + 1);
                chars.truncate(n);
            }
            1 => {
                let c = *rng.pick(WEIRD);
                let at = rng.below(chars.len() + 1);
                chars.insert(at, c);
            }
            2 => {
                if !chars.is_empty() {
                    let at = rng.below(chars.len());
                    let max = (chars.len() - at).min(16);
                    let n = 1 + rng.below(max);
                    chars.drain(at..at + n);
                }
            }
            3 => {
                let s = rng.below(chars.len() + 1);
                let max = (chars.len() - s).min(24);
                let n = rng.below(max + 1);
                let slice: Vec<char> = chars[s..s + n].to_vec();
                let at = rng.below(chars.len() + 1);
                chars.splice(at..at, slice);
            }
            4 => {
                let c = char::from_u32((rng.next() % 0x2FF) as u32).unwrap_or('?');
                let at = rng.below(chars.len() + 1);
                chars.insert(at, c);
            }
            5 => {
                let tail = rng.pick(&[
                    "", "\0", "\u{202e}", " name", "&x=1", "@", ":0", ":99999", "#", "%00",
                ]);
                chars.extend(tail.chars());
            }
            _ => {
                let at = rng.below(chars.len() + 1);
                chars.splice(at..at, "\u{0}\u{200b}\n".chars());
            }
        }
        if chars.len() > 4096 {
            chars.truncate(4096);
        }
    }
    chars.into_iter().collect()
}

fn is_json(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text).is_ok()
}

fn capped(text: &str) -> String {
    text.chars().take(120).collect()
}

fn assert_imported_config(cfg: &manyproxy_core::ImportedConfig, context: &str) {
    assert!(
        !cfg.protocol.trim().is_empty(),
        "{context}: imported config has an empty protocol: {cfg:?}"
    );
    assert!(
        (1..=65_535).contains(&cfg.port),
        "{context}: imported config has port {}: {cfg:?}",
        cfg.port
    );
    assert!(
        is_json(cfg.params.expose()),
        "{context}: imported config params are not JSON: {:?}",
        capped(cfg.params.expose())
    );
}

#[test]
fn fuzz_core_import_and_preset_parsers() {
    let links = [
        "vless://11111111-2222-4333-8444-555555555555@a.example.com:443#alpha",
        "vless://11111111-2222-4333-8444-555555555555@example.com:443?security=reality&sni=example.com&fp=chrome&pbk=abcdef&sid=1234#r",
        "trojan://secret@example.com:443?sni=example.com#tj",
        "ss://YWVzLTEyOC1nY206dGVzdA@192.168.100.1:8888#sip002",
        "ss://2022-blake3-aes-128-gcm:YWJjMTIz@example.com:8388#split",
        "hysteria2://letmein@example.com:8443?sni=example.com#hy2",
        "tuic://11111111-2222-4333-8444-555555555555:tuicpass@example.com:4433?congestion_control=bbr#tu",
    ];
    for link in links {
        parse_link(link).unwrap_or_else(|e| panic!("valid corpus link failed: {link}: {e}"));
    }
    let preset_json =
        r#"{"name":"Office","rules":[{"action":"route","domain_suffix":["corp.example"]}]}"#;
    assert!(parse_preset_json(preset_json, "fallback").is_ok());
    assert!(validate_preset_rules(
        serde_json::json!([{"action": "reject", "domain_suffix": ["ads.example"]}])
            .as_array()
            .expect("array")
    )
    .is_ok());

    let hostiles = hostile();
    let file_names = [
        "a.txt",
        "profile.json",
        "x.ovpn",
        "sub.yaml",
        "links.vless",
        "n\u{0}ame",
    ];
    let mut rng = Rng::new(0x5eed_f00d);
    for i in 0..1500 {
        let input = if i % 5 == 0 {
            hostiles[rng.below(hostiles.len())].clone()
        } else {
            let base = if i % 3 == 0 {
                *rng.pick(&links)
            } else {
                preset_json
            };
            mutate(&mut rng, base)
        };
        let context = format!("iteration {i}: {:?}", capped(&input));
        if let Ok(cfg) = parse_link(&input) {
            assert_imported_config(&cfg, &context);
        }
        let batch = import_text(&input);
        for cfg in &batch.configs {
            assert_imported_config(cfg, &context);
        }
        for failure in &batch.failures {
            assert!(
                !failure.reason.trim().is_empty(),
                "{context}: failure reason is empty: {failure:?}"
            );
        }
        if !input
            .trim()
            .trim_start_matches('\u{feff}')
            .trim()
            .is_empty()
        {
            assert!(
                !batch.configs.is_empty() || !batch.failures.is_empty(),
                "{context}: non-empty import produced nothing"
            );
        }
        let file_batch = import_file_content(rng.pick(&file_names), &input);
        for cfg in &file_batch.configs {
            assert_imported_config(cfg, &context);
        }
        for failure in &file_batch.failures {
            assert!(
                !failure.reason.trim().is_empty(),
                "{context}: file failure empty"
            );
        }
        let sub_batch = import_subscription_body(&input);
        for cfg in &sub_batch.configs {
            assert_imported_config(cfg, &context);
        }
        for failure in &sub_batch.failures {
            assert!(
                !failure.reason.trim().is_empty(),
                "{context}: sub failure empty"
            );
        }
        let _ = parse_addsub_link(&input);
        if let Ok(parsed) = parse_preset_json(&input, "fallback") {
            assert!(
                !parsed.name.trim().is_empty(),
                "{context}: parsed preset has an empty name"
            );
            assert!(
                validate_preset_rules(&parsed.rules).is_ok(),
                "{context}: parsed preset rules fail validation"
            );
        }
        let _ = decode_route_link(&input);
        let _ = looks_like_preset_json(&input);
        let _ = looks_like_openvpn_conf(&input);
        let _ = import_openvpn_conf(&input, "stem");
        let _ = classify_open_with(&input);
        let _ = is_addsub_attempt(&input);
        let _ =
            import_multi_file_contents(&[("a.txt", input.as_str()), ("b.ovpn", input.as_str())]);
        let byte_len = rng.below(256);
        let bytes: Vec<u8> = (0..byte_len).map(|_| (rng.next() & 0xff) as u8).collect();
        if let Some(reason) = reject_file_bytes(&bytes) {
            assert!(
                !reason.trim().is_empty(),
                "{context}: rejected file reason empty"
            );
        }
    }
}

#[test]
fn fuzz_store_add_hostile_configs() {
    let hostiles = hostile();
    let mut rng = Rng::new(0x0ddc0ffe);
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    let protocols = ["shadowsocks", "vless", "juicity", "", "bogus", "socks"];
    let valid_ss = r#"{"type":"shadowsocks","server":"203.0.113.7","server_port":8388,"method":"aes-128-gcm","password":"test"}"#;
    let binds = [
        "127.0.0.1",
        "0.0.0.0",
        "::1",
        "",
        "999.1.1.1",
        "127.0.0.1\u{0}",
        " 127.0.0.1 ",
    ];
    let ports = [
        "10801",
        "0",
        "65535",
        "65536",
        "-1",
        "abc",
        "",
        " 123",
        "999999999999",
    ];
    let mut accepted = 0usize;
    for i in 0..300 {
        let hostile_name = rng.pick(&hostiles).clone();
        let name = if i % 3 == 0 {
            format!("Fuzz {i}")
        } else {
            hostile_name
        };
        let proposal = NewConfig {
            name,
            protocol: (*rng.pick(&protocols)).to_owned(),
            params: Secret::new(if i % 2 == 0 {
                valid_ss.to_owned()
            } else {
                rng.pick(&hostiles).clone()
            }),
            group: rng.pick(&hostiles).clone(),
            bind_ip: (*rng.pick(&binds)).to_owned(),
            port: (*rng.pick(&ports)).to_owned(),
        };
        match store.add(proposal) {
            Ok(row) => {
                accepted += 1;
                assert!(!row.id.is_empty(), "iteration {i}: accepted row has no id");
                assert!(
                    !row.name.trim().is_empty(),
                    "iteration {i}: accepted row has no name"
                );
                assert!(
                    (1..=65_535).contains(&row.port),
                    "iteration {i}: bad port {}",
                    row.port
                );
                assert!(
                    is_json(row.params.expose()),
                    "iteration {i}: params not JSON"
                );
            }
            Err(err) => {
                assert!(
                    !err.to_string().trim().is_empty(),
                    "iteration {i}: store error has no message"
                );
            }
        }
    }
    let rows = store.list().expect("rows list");
    assert_eq!(
        rows.len(),
        accepted,
        "stored row count matches accepted adds"
    );
    let mut ids = HashSet::new();
    for row in &rows {
        assert!(
            ids.insert(row.id.clone()),
            "duplicate stored row id {}",
            row.id
        );
        assert!(is_json(row.params.expose()), "stored row params not JSON");
    }
}

fn field_invariants(h: &Harness, context: &str) {
    let mut ids = HashSet::new();
    for row in &h.rt.state.rows {
        assert!(
            ids.insert(row.id.as_str()),
            "{context}: duplicate row id {}",
            row.id
        );
    }
    for id in h.rt.state.selected_ids() {
        assert!(
            ids.contains(id.as_str()),
            "{context}: selected id {id} is not a row"
        );
    }
    for id in &h.rt.state.visible {
        assert!(
            ids.contains(id.as_str()),
            "{context}: visible id {id} is not a row"
        );
    }
    if let Some(id) = h.rt.state.focus() {
        assert!(
            ids.contains(id.as_str()),
            "{context}: focused id {id} is not a row"
        );
    }
    let elements = h.rt.elements();
    assert!(
        elements.is_empty()
            || elements.iter().any(|e| e.key.as_deref() == Some("kit-root")
                || e.role == "window"
                || e.key.as_deref() == Some("table")),
        "{context}: no root/table element in the rendered view"
    );
    assert!(
        !elements.is_empty(),
        "{context}: rendered view has no elements"
    );
}

fn focus_and_paste(rt: &mut Runtime<App>, key: &str, text: &str) {
    rt.update(|_, tx| tx.focus(key.to_owned(), false));
    rt.frame(1.0 / 60.0);
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    });
    rt.frame(1.0 / 60.0);
    if text.is_empty() {
        rt.key(KeyEvent {
            key: Key::Backspace,
            mods: Mods::default(),
        });
    } else {
        rt.paste(text.to_owned());
    }
    rt.frame(1.0 / 60.0);
}

#[test]
fn fuzz_all_visible_fields_accept_hostile_paste() {
    let marker = "HST\u{0}\u{1}\u{7f}\u{202e}名字🙂\u{200b}\u{feff}\r\n\t\"'\\{}[]";
    let mut h = Harness::new(library());
    h.load();

    // Main shell filter search.
    focus_and_paste(&mut h.rt, "filter-search", marker);
    assert!(
        h.rt.state.search_edit.text.contains("HST"),
        "filter search lost the pasted marker"
    );
    field_invariants(&h, "filter search");

    // Settings search.
    h.rt.update(|app, tx| app.open_settings(settings::Section::Network, "test-url", tx));
    h.frame();
    focus_and_paste(&mut h.rt, "settings-search", marker);
    assert!(
        h.rt.state.settings_page.search.text.contains("HST"),
        "settings search lost the pasted marker"
    );
    field_invariants(&h, "settings search");

    // Every field in the config dialog.
    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
    h.frame();
    let fields: [(&str, FieldGetter); 8] = [
        ("config-name", |app| &mut app.form.name),
        ("config-group", |app| &mut app.form.group),
        ("config-server", |app| &mut app.form.server),
        ("config-server-port", |app| &mut app.form.server_port),
        ("config-identity", |app| &mut app.form.identity),
        ("config-bind", |app| &mut app.form.bind),
        ("config-port", |app| &mut app.form.port),
        ("config-params", |app| &mut app.form.params),
    ];
    for (key, field) in fields {
        if key == "config-params" {
            h.rt.update(|app, _| app.form.advanced = true);
            h.frame();
        }
        focus_and_paste(&mut h.rt, key, marker);
        let mut text = String::new();
        h.rt.update(|app, _| text = field(app).text.clone());
        assert!(
            text.contains("HST") || key == "config-identity",
            "{key}: hostile paste never reached the field: {:?}",
            capped(&text)
        );
        field_invariants(&h, key);
    }
    // The secure field still holds the pasted bytes in the model, even if
    // its rendered text is masked.
    assert!(
        h.rt.state.form.identity.text.contains("HST"),
        "secure field paste never reached the model"
    );
    // Close the dialog so the next surface is the manager.
    h.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    h.frame();

    // Subscription manager fields.
    h.rt.update(|app, tx| app.open_subscriptions(None, tx));
    h.frame();
    for (key, get) in [
        (
            "sub-url",
            (|app: &App| app.sub_form.url.text.clone()) as fn(&App) -> String,
        ),
        ("sub-label", |app| app.sub_form.label.text.clone()),
        ("sub-group", |app| app.sub_form.group.text.clone()),
    ] {
        focus_and_paste(&mut h.rt, key, marker);
        let mut text = String::new();
        h.rt.update(|app, _| text = get(app));
        assert!(
            text.contains("HST"),
            "{key}: hostile paste was dropped: {:?}",
            capped(&text)
        );
        field_invariants(&h, key);
    }
    h.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    h.frame();

    // Preset manager and rule editor fields.
    h.rt.update(|app, tx| {
        app.open_presets(tx);
        app.new_preset(tx);
    });
    h.frame();
    settle(&mut h.rt, 60);
    focus_and_paste(&mut h.rt, "preset-name", marker);
    assert!(
        h.rt.state.preset_form.name.text.contains("HST"),
        "preset name lost marker"
    );
    if h.rt.find("preset-intake").is_some() {
        focus_and_paste(&mut h.rt, "preset-intake", marker);
        assert!(
            h.rt.state.preset_form.intake.text.contains("HST"),
            "preset intake lost marker"
        );
    }
    h.rt.update(|app, _| app.open_rule_editor(None));
    h.frame();
    settle(&mut h.rt, 60);
    focus_and_paste(&mut h.rt, "rule-name", marker);
    assert!(
        h.rt.state.rule_draft.name.text.contains("HST"),
        "rule name lost marker"
    );
    // The rule attribute fields are models on the draft; fuzz them directly
    // and rebuild the view for each.
    let rule_fields: Vec<usize> = (0..h.rt.state.rule_draft.fields.len()).collect();
    for idx in rule_fields {
        h.rt.update(|app, _| {
            app.rule_draft.fields[idx].value.replace_text(marker);
            app.rule_draft.touch();
        });
        h.frame();
        assert!(
            h.rt.state.rule_draft.fields[idx].value.text.contains("HST"),
            "rule attribute field {idx} lost marker"
        );
        field_invariants(&h, "rule attribute field");
    }

    // First-run plate paste field, on an empty library.
    let mut empty = Harness::new(Store::open_in_memory().expect("empty store opens"));
    empty.load();
    empty
        .rt
        .update(|app, _| crate::scenes::scene_first_run(app));
    empty.frame();
    focus_and_paste(&mut empty.rt, "first-run-paste", marker);
    assert!(
        empty.rt.state.plate.edit.text.contains("HST"),
        "first-run paste field lost marker"
    );
    field_invariants(&empty, "first-run paste");
}

#[test]
fn fuzz_config_dialog_hostile_field_commits() {
    let hostiles = hostile();
    let valid_ss = r#"{"type":"shadowsocks","server":"203.0.113.7","server_port":8388,"method":"aes-128-gcm","password":"test"}"#;
    for (i, bad) in hostiles.iter().enumerate().take(12) {
        let mut h = Harness::new(library());
        h.load();
        let before = h.rt.state.rows.len();
        h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
        h.frame();
        let (name, group, server, sport, identity, bind, port, params) = match i % 4 {
            0 => (
                bad.clone(),
                bad.clone(),
                bad.clone(),
                bad.clone(),
                bad.clone(),
                "127.0.0.1".to_owned(),
                bad.clone(),
                bad.clone(),
            ),
            1 => (
                format!("Fuzz{}", bad.chars().take(40).collect::<String>()),
                bad.clone(),
                "203.0.113.7".to_owned(),
                "8388".to_owned(),
                String::new(),
                "127.0.0.1".to_owned(),
                "10801".to_owned(),
                valid_ss.to_owned(),
            ),
            2 => (
                format!("Fuzz {i}"),
                bad.clone(),
                "203.0.113.7".to_owned(),
                "8388".to_owned(),
                String::new(),
                "127.0.0.1".to_owned(),
                "10801".to_owned(),
                bad.clone(),
            ),
            _ => (
                format!("Fuzz {i}"),
                format!("g{}", bad.chars().take(20).collect::<String>()),
                "203.0.113.7".to_owned(),
                bad.clone(),
                bad.clone(),
                "127.0.0.1".to_owned(),
                "10801".to_owned(),
                valid_ss.to_owned(),
            ),
        };
        h.rt.update(|app, _| {
            app.form.name.replace_text(&name);
            app.form.group.replace_text(&group);
            app.form.server.replace_text(&server);
            app.form.server_port.replace_text(&sport);
            app.form.identity.replace_text(&identity);
            app.form.bind.replace_text(&bind);
            app.form.port.replace_text(&port);
            app.form.params.replace_text(&params);
        });
        h.frame();
        h.rt.update(|app, _| app.send_commit());
        h.frame();
        let job = h.jobs.try_recv().ok();
        if let Some(job) = job {
            h.deliver(vec![job]);
        } else {
            h.frame();
        }
        field_invariants(&h, &format!("config commit {i}"));
        let after = h.rt.state.rows.len();
        if h.rt.state.editor.is_none() {
            assert_eq!(
                after,
                before + 1,
                "config commit {i}: dialog closed without adding a row"
            );
            assert!(
                h.rt.state.form.commit_error.is_none(),
                "config commit {i}: closed with an error still set"
            );
        } else {
            assert_eq!(
                after, before,
                "config commit {i}: open dialog changed the rows"
            );
            let error =
                h.rt.state
                    .form
                    .commit_error
                    .as_ref()
                    .map(|e| e.message.clone());
            assert!(
                error.as_deref().is_some_and(|m| !m.trim().is_empty()),
                "config commit {i}: refused draft shows no error message"
            );
        }
    }
}

#[test]
fn fuzz_settings_text_cards_hostile_commits() {
    let hostiles = hostile();
    let cases: [(&'static str, settings::Section, &'static str); 3] = [
        (
            "test-url",
            settings::Section::Network,
            "settings-test-url-control",
        ),
        (
            "probe-timeout",
            settings::Section::Network,
            "settings-probe-timeout-control",
        ),
        (
            "console-ring",
            settings::Section::Behaviour,
            "settings-console-ring-control",
        ),
    ];
    let mut h = Harness::new(library());
    h.load();
    for (card, section, control) in cases {
        for (i, bad) in hostiles.iter().enumerate().take(8) {
            h.rt.update(|app, tx| app.open_settings(section, card, tx));
            h.frame();
            focus_and_paste(&mut h.rt, control, bad);
            h.rt.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::default(),
            });
            h.frame();
            h.run_jobs();
            h.frame();
            field_invariants(&h, &format!("settings {card} case {i}"));
            let store = h
                .worker
                .library
                .as_ref()
                .expect("library slot")
                .as_ref()
                .expect("library open");
            let stored = Settings::read(store);
            assert!(
                (manyproxy_core::MIN_PROBE_TIMEOUT_SECS..=manyproxy_core::MAX_PROBE_TIMEOUT_SECS)
                    .contains(&stored.probe_timeout_secs),
                "{card} case {i}: probe timeout out of range: {}",
                stored.probe_timeout_secs
            );
            assert!(
                stored.log_max_lines >= 1,
                "{card} case {i}: log cap became zero"
            );
            assert!(
                stored.test_url.is_empty()
                    || stored.test_url.starts_with("http://")
                    || stored.test_url.starts_with("https://"),
                "{card} case {i}: stored test URL is invalid: {:?}",
                capped(&stored.test_url)
            );
            if let Some((failed_card, message)) = &h.rt.state.settings_page.failure {
                assert_eq!(
                    failed_card, &card,
                    "{card} case {i}: failure names the wrong card"
                );
                assert!(
                    !message.trim().is_empty(),
                    "{card} case {i}: failure has no message"
                );
            }
        }
    }
}

#[test]
fn fuzz_random_user_gestures_keep_state_valid() {
    let texts = [
        "a", "\u{0}", "\u{202e}", "名", "🙂", "\n", "\t", " ", "\u{feff}", "9", "?", "%00",
    ];
    for seed in [0x1234_5678u64, 0xdead_beef] {
        let mut rng = Rng::new(seed);
        let mut h = Harness::new(library());
        h.load();
        field_invariants(&h, "gesture start");
        for step in 0..350 {
            match rng.below(10) {
                0 | 1 => {
                    let x = (rng.next() % 1100) as f32;
                    let y = (rng.next() % 720) as f32;
                    h.rt.pointer_move(x, y);
                    h.rt.pointer_down(x, y);
                    h.rt.pointer_up(x, y);
                }
                2 => {
                    let x = (rng.next() % 1100) as f32;
                    let y = (rng.next() % 720) as f32;
                    h.rt.pointer_move(x, y);
                }
                3 | 4 => {
                    let key = match rng.below(11) {
                        0 => Key::Escape,
                        1 => Key::Enter,
                        2 => Key::Tab,
                        3 => Key::Backspace,
                        4 => Key::Delete,
                        5 => Key::Up,
                        6 => Key::Down,
                        7 => Key::Left,
                        8 => Key::Right,
                        9 => Key::Command('a'),
                        _ => Key::Text((*rng.pick(&texts)).to_owned()),
                    };
                    let mods = match rng.below(5) {
                        0 => Mods {
                            ctrl: true,
                            cmd: true,
                            ..Mods::default()
                        },
                        1 => Mods {
                            shift: true,
                            ..Mods::default()
                        },
                        2 => Mods {
                            alt: true,
                            ..Mods::default()
                        },
                        _ => Mods::default(),
                    };
                    h.rt.key(KeyEvent { key, mods });
                }
                5 => {
                    let text = (*rng.pick(&texts)).to_owned();
                    h.rt.paste(text);
                }
                6 => {
                    h.rt.update(|app, tx| {
                        app.open_settings_section(*rng.pick(&settings::Section::ALL), tx)
                    });
                }
                7 => {
                    h.rt.update(|app, tx| app.open_editor_for_new(EditorKind::Config, tx));
                }
                8 => {
                    h.rt.update(|app, tx| app.open_subscriptions(None, tx));
                }
                _ => {
                    h.rt.update(|app, tx| {
                        if app.presets_open {
                            app.close_presets();
                        } else {
                            app.open_presets(tx);
                        }
                    });
                }
            }
            h.frame();
            if step % 50 == 0 {
                field_invariants(&h, &format!("gesture seed {seed:#x} step {step}"));
            }
        }
        field_invariants(&h, &format!("gesture seed {seed:#x} end"));
    }
}
