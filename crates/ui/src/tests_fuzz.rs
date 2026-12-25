//! Deterministic fuzz and hostile-input stress tests.
//!
//! No external fuzz crate: a fixed xorshift PRNG and hand-built mutations
//! make every run reproducible. The tests cover the core parsers and store
//! boundaries, every editable UI field, and random user gestures across the
//! shell while asserting state invariants at each step.

use std::collections::HashSet;

use manyproxy_core::{
    classify_open_with, decode_route_link, import_file_content, import_multi_file_contents,
    import_openvpn_conf, import_subscription_body, import_text, inbound_tag, is_addsub_attempt,
    looks_like_openvpn_conf, looks_like_preset_json, parse_addsub_link, parse_clash_entries,
    parse_link, parse_netstat_tcp_owners, parse_port_field, parse_port_predicate,
    parse_preset_json, parse_release_feed, parse_release_tag, parse_tasklist_table,
    reject_file_bytes, running_is_prerelease, sanitize_tag, split_port_query, strip_ansi_codes,
    validate_preset_rules, ColumnId, ColumnLayout, NewConfig, Secret, Store,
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

/// What an engine's own stdout, a Windows tool's output and a remote feed
/// really arrive as: terminal escape sequences, and JSON with the wrong type
/// where a string or an integer was expected.
fn hostile_machine_text() -> Vec<String> {
    let esc = '\u{1b}';
    let mut out = vec![
        format!("{esc}[0mlistening{esc}[31;1m on{esc}[0m"),
        format!("{esc}[38;2;255;0;0;48;2;0;0;0mtruecolor{esc}[0m"),
        // Unterminated: a stripper must not eat what follows the sequence.
        format!("before {esc}[31;1m never finalised"),
        format!("{esc}]0;window title\u{7}after"),
        format!("{esc}]52;c;aGVsbG8={esc}\\after"),
        format!("a{esc}Bb{esc}[?25hc{esc}"),
        esc.to_string().repeat(300),
        format!("{}\u{8}\u{8}\u{8}overwritten", "x".repeat(20)),
        "line\rreturn\nline\u{2028}sep\u{2029}para".to_owned(),
    ];
    out.extend(
        [
            r#"{"downloadTotal":"1","uploadTotal":2}"#,
            r#"{"downloadTotal":1.5,"uploadTotal":2}"#,
            r#"{"downloadTotal":-1,"uploadTotal":2}"#,
            r#"{"downloadTotal":18446744073709551616,"uploadTotal":2}"#,
            r#"{"downloadTotal":null}"#,
            r#"{"downloadTotal":true}"#,
            r#"{"downloadTotal":[1],"uploadTotal":{"a":2}}"#,
            r#"{"downloadTotal":1e400,"uploadTotal":2}"#,
            r#"["not","an","object"]"#,
            r#"{"connections":"nope"}"#,
            r#"{"connections":[null,1,"x",[],{}]}"#,
            r#"{"connections":[{"id":1,"download":"1","upload":2}]}"#,
            r#"{"connections":[{"id":"a","download":1,"upload":2,"metadata":{"type":123}}]}"#,
            r#"{"connections":[{"id":"a","download":1,"upload":2,"metadata":{"type":"in-/","network":5}}]}"#,
            "{\"connections\":[{\"id\":\"\\u{0}\",\"download\":-1,\"upload\":2}]}",
        ]
        .into_iter()
        .map(str::to_owned),
    );
    // Past serde_json's 128-frame limit (de.rs `remaining_depth`): refused
    // before any app code runs, so what it exercises is each parser's
    // refusal path on a document that is too deep to be read.
    out.push(format!("{}1{}", "{\"a\":".repeat(400), "}".repeat(400)));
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
    let mut rng = Rng::new(0x0ddc_0ffe);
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

/// The tables that decide which process is ManyProxy's own come from a
/// program outside this app. A line that parses must yield a real pid: pid 0
/// is the System Idle Process, and the pid is what reaches `kill`. The port
/// is only a lookup key, acted on when it is one ManyProxy serves.
#[test]
fn fuzz_process_table_parsers_never_claim_pid_zero() {
    let mut corpus = hostile();
    corpus.extend(hostile_machine_text());
    corpus.extend([
        "  TCP    127.0.0.1:10801   0.0.0.0:0   LISTENING   4712".to_owned(),
        "  TCP    [::1]:10802       [::]:0      LISTENING   0".to_owned(),
        "  UDP    0.0.0.0:10803     *:*                     9".to_owned(),
        "  TCP    127.0.0.1:0       0.0.0.0:0   LISTENING   1".to_owned(),
        "  TCP    127.0.0.1:99999   0.0.0.0:0   LISTENING   1".to_owned(),
        "  TCP    127.0.0.1:10804   0.0.0.0:0   LISTENING   -1".to_owned(),
        "  TCP    127.0.0.1:10805   0.0.0.0:0   LISTENING   99999999999".to_owned(),
        "tcp 10.0.0.1:10806 0.0.0.0:0 ESTABLISHED 7".to_owned(),
        "TCP 127.0.0.1:10807 0.0.0.0:0 LISTENING ４".to_owned(),
        "mihomo.exe                    1,234 Console                    1      12,345 K".to_owned(),
        "mihomo.exe-evil.exe\" & calc.exe   42 Console 1 1 K".to_owned(),
        "System Idle Process              0 Services                   0         24 K".to_owned(),
        "noextension 5 Services 0 1 K".to_owned(),
        "x.exe 4,294,967,296 Services 0 1 K".to_owned(),
        "x.exe -1 Services 0 1 K".to_owned(),
        "x.exe , Services 0 1 K".to_owned(),
        "mihomo.exe\u{202e}gnp.exe 8 Console 1 1 K".to_owned(),
    ]);
    let mut rng = Rng::new(0x9e7_b1d5);
    for i in 0..1500 {
        let input = if i % 3 == 0 {
            rng.pick(&corpus).clone()
        } else {
            let base = rng.pick(&corpus);
            mutate(&mut rng, base)
        };
        let context = format!("iteration {i}: {:?}", capped(&input));
        // The pid is what reaches `kill`, so it is the part that must hold:
        // the idle process (pid 0) is never a stale engine, and a line with
        // no pid yields no row. The port is only a lookup key, and a row is
        // acted on only when its port is one ManyProxy serves.
        for (_port, pid) in parse_netstat_tcp_owners(&input) {
            assert_ne!(pid, 0, "{context}: claimed the idle process (pid 0)");
        }
        // `tasklist` is a lookup table, not a source of pids: each row it
        // yields must be read off a line that names that image, with the pid
        // that line gives. Nothing is invented or carried over.
        let lines: Vec<Vec<&str>> = input
            .lines()
            .map(|line| line.split_whitespace().collect())
            .collect();
        for (image, pid) in parse_tasklist_table(&input) {
            let said = lines
                .iter()
                .filter(|fields| fields.first().is_some_and(|first| *first == image))
                .filter_map(|fields| fields.get(1))
                // Compared as numbers: `0806` and `806` are the same pid.
                .any(|pid_raw| pid_raw.replace(',', "").parse::<u32>() == Ok(pid));
            assert!(
                said,
                "{context}: reported ({image:?}, {pid}) from a line that does not say it"
            );
        }
    }
    // The honest shapes parse, so the loop above was not vacuously green.
    assert_eq!(
        parse_netstat_tcp_owners("  TCP    127.0.0.1:10801   0.0.0.0:0   LISTENING   4712"),
        vec![(10801, 4712)]
    );
    assert_eq!(
        parse_tasklist_table("mihomo.exe                    1,234 Console   1   12,345 K"),
        vec![("mihomo.exe".to_owned(), 1234)]
    );
}

/// Engine output and the engine's own API are text from another program. A
/// stripped line must carry no escape byte, an engine tag must be only what a
/// YAML key can hold, and two configs must never share one.
#[test]
fn fuzz_engine_output_and_api_are_never_trusted_verbatim() {
    let mut corpus = hostile();
    corpus.extend(hostile_machine_text());
    let mut rng = Rng::new(0xea91_beef);
    for i in 0..1500 {
        let input = if i % 3 == 0 {
            rng.pick(&corpus).clone()
        } else {
            let base = rng.pick(&corpus);
            mutate(&mut rng, base)
        };
        let context = format!("iteration {i}: {:?}", capped(&input));

        let stripped = strip_ansi_codes(&input);
        assert!(
            !stripped.contains('\u{1b}'),
            "{context}: an escape byte survived the strip: {:?}",
            capped(&stripped)
        );

        let tag = sanitize_tag(&input);
        assert!(
            tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
            "{context}: tag carries a character a YAML key cannot hold: {tag:?}"
        );
        // Sanitising is idempotent, so an id that is itself a tag (a config
        // restored from an export, say) embeds the same way twice.
        assert_eq!(
            sanitize_tag(&tag),
            tag,
            "{context}: sanitising a tag changed it again"
        );
        assert_eq!(inbound_tag(&input), format!("in-{tag}"));

        // The connection list is what the shipped app reads off the engine's
        // API. A row it accepts must name a connection and must not carry an
        // empty row id, which would match every row in the table.
        if let Ok(conns) = parse_clash_entries(&input) {
            assert_eq!(
                conns.len(),
                conns.iter().filter(|conn| !conn.id.is_empty()).count(),
                "{context}: a connection with no id was kept"
            );
            for conn in &conns {
                assert!(
                    conn.row_id.as_deref() != Some(""),
                    "{context}: an empty row id would match every row"
                );
            }
        }
    }
    // Honest input still parses, so the refusals above are the parser's.
    assert_eq!(
        strip_ansi_codes("\u{1b}[31mred\u{1b}[0m plain"),
        "red plain"
    );
    assert_eq!(
        parse_clash_entries(
            r#"{"connections":[{"id":"c1","download":1,"upload":2,"metadata":{"type":"mixed/in-7","host":"a.example"}},{"id":"","download":1,"upload":2}]}"#
        )
        .map(|conns| (conns.len(), conns[0].row_id.clone())),
        Ok((1, Some("7".to_owned())))
    );
}

/// The update feed is a remote JSON document. Whatever it holds, a stable
/// build is never offered a prerelease, nothing with an unparseable tag is
/// offered at all, and a refused body never becomes an update.
#[test]
fn fuzz_update_feed_never_offers_a_stable_build_a_prerelease() {
    let running = manyproxy_core::APP_VERSION;
    assert!(
        !running_is_prerelease(running),
        "this oracle needs a stable running version, and {running} is a prerelease"
    );
    let stable = r#"{"tag_name":"v9.9.9","prerelease":false,"html_url":"https://e.example/r/9"}"#;
    let pre =
        r#"{"tag_name":"v9.9.10-rc.1","prerelease":true,"html_url":"https://e.example/r/10"}"#;
    let mut corpus = hostile();
    corpus.extend(hostile_machine_text());
    corpus.extend([
        stable.to_owned(),
        pre.to_owned(),
        format!("[{stable},{pre}]"),
        format!("[{pre}]"),
        format!("[{pre},{stable}]"),
        r#"{"tag_name":"not.a.version"}"#.to_owned(),
        r#"{"tag_name":"v1.0.0-rc.01","prerelease":true}"#.to_owned(),
        r#"{"tag_name":"v01.0.0"}"#.to_owned(),
        r#"{"tag_name":"v1.2.3.4"}"#.to_owned(),
        r#"{"tag_name":"v1.2.3-","prerelease":true}"#.to_owned(),
        r#"{"tag_name":"v1.2.3-rc..1","prerelease":true}"#.to_owned(),
        r#"{"tag_name":"","prerelease":false}"#.to_owned(),
        r#"{"tag_name":"v99999999999999999999.0.0","html_url":"javascript:alert(1)"}"#.to_owned(),
        r#"{"tag_name":"v9.0.0","prerelease":"false"}"#.to_owned(),
        r#"{"tag_name":"v9.0.0","prerelease":null}"#.to_owned(),
        // A prerelease by its TAG, with the feed's flag mistyped, inverted or
        // absent. The tag is the authority; the flag is a second opinion.
        r#"{"tag_name":"v9.9.9-rc.1","prerelease":false}"#.to_owned(),
        r#"{"tag_name":"v9.9.9-rc.1","prerelease":1}"#.to_owned(),
        r#"{"tag_name":"v9.9.9-rc.1","prerelease":"true"}"#.to_owned(),
        r#"{"tag_name":"v9.9.9-rc.1"}"#.to_owned(),
        r#"[{"tag_name":"v9.9.9-rc.1","prerelease":1}]"#.to_owned(),
        format!("[{pre},{}]", stable.replace("v9.9.9", "v1.0.0")),
        format!("{}{stable}{}", "[".repeat(200), "]".repeat(200)),
    ]);
    let mut rng = Rng::new(0xfeed_face);
    for i in 0..2000 {
        let input = if i % 3 == 0 {
            rng.pick(&corpus).clone()
        } else {
            let base = rng.pick(&corpus);
            mutate(&mut rng, base)
        };
        let context = format!("iteration {i}: {:?}", capped(&input));
        for list_endpoint in [false, true] {
            match parse_release_feed(&input, list_endpoint, running) {
                Ok(Some(release)) => {
                    assert!(
                        parse_release_tag(&release.tag_name).is_some(),
                        "{context}: offered a release whose tag does not parse: {:?}",
                        release.tag_name
                    );
                    // By the flag or by its own tag. Derived here from the tag's
                    // text and not from the product's own predicate, so a gate
                    // that stops reading the tag cannot take the oracle with it.
                    let core = release
                        .tag_name
                        .trim()
                        .trim_start_matches(['v', 'V'])
                        .split('+')
                        .next()
                        .unwrap_or("");
                    assert!(
                        !release.prerelease && !core.contains('-'),
                        "{context}: offered a prerelease to the stable {running}: {:?}",
                        release.tag_name
                    );
                }
                Ok(None) => {}
                Err(message) => assert!(
                    !message.trim().is_empty(),
                    "{context}: a refused feed has no reason"
                ),
            }
        }
        // A tag is never coerced: one with no version number is refused, not
        // read as 0.0.0, which would make any feed look like a downgrade.
        for tag in [
            "", " ", "v", "V", "v-", "v+", "V.", "v-.", "v - .", "vv", "-",
        ] {
            assert!(
                parse_release_tag(tag).is_none(),
                "{context}: a tag with no version number parsed: {tag:?}"
            );
        }
        if input
            .trim()
            .trim_start_matches(['v', 'V'])
            .trim_matches(['-', '+', '.'])
            .is_empty()
        {
            assert!(
                parse_release_tag(&input).is_none(),
                "{context}: a tag with no version number parsed: {:?}",
                capped(&input)
            );
        }
    }
    // The feed this oracle is about: the stable one is offered, the
    // prerelease is not, from either endpoint shape.
    let offered = |body: &str, list: bool| {
        parse_release_feed(body, list, running)
            .ok()
            .flatten()
            .map(|release| release.tag_name)
    };
    assert_eq!(offered(stable, false).as_deref(), Some("v9.9.9"));
    assert_eq!(
        offered(&format!("[{stable},{pre}]"), true).as_deref(),
        Some("v9.9.9")
    );
    assert_eq!(offered(pre, false), None, "a prerelease is not offered");
    assert_eq!(
        offered(&format!("[{pre}]"), true),
        None,
        "not from a list either"
    );
}

/// The layout is read back from disk, where a user, an older build or a bad
/// sector can put anything. Whatever the JSON holds, the layout that comes
/// back keeps every width finite and in range and every column visible or
/// not, and the locked two stay visible.
#[test]
fn fuzz_persisted_layout_never_yields_an_unusable_table() {
    let mut corpus = hostile();
    corpus.extend(hostile_machine_text());
    corpus.extend([
        r#"{"version":2,"hidden":["group","protocol"],"order":["endpoint","name","health","group","protocol","upstream","traffic"],"widths":{"name":420,"endpoint":96}}"#.to_owned(),
        r#"{"version":2,"widths":{"name":-1}}"#.to_owned(),
        r#"{"version":2,"widths":{"name":1e400}}"#.to_owned(),
        r#"{"version":2,"widths":{"name":99999999}}"#.to_owned(),
        r#"{"version":2,"widths":{"name":"420"}}"#.to_owned(),
        r#"{"version":2,"hidden":["name","endpoint","nope",1,null]}"#.to_owned(),
        r#"{"version":2,"order":["name","name","name"]}"#.to_owned(),
        r#"{"version":2,"order":[]}"#.to_owned(),
        r#"{"version":1,"hidden":true}"#.to_owned(),
        r#"{"version":3}"#.to_owned(),
        r#"{"version":"2"}"#.to_owned(),
        r#"{"version":2,"widths":{"nope":50}}"#.to_owned(),
    ]);
    let mut rng = Rng::new(0xc01_0a7);
    for i in 0..1500 {
        let input = if i % 3 == 0 {
            rng.pick(&corpus).clone()
        } else {
            let base = rng.pick(&corpus);
            mutate(&mut rng, base)
        };
        let context = format!("iteration {i}: {:?}", capped(&input));
        let layout = ColumnLayout::from_json(&input);
        for column in ColumnId::ALL {
            let width = layout.width(column);
            assert!(
                width.is_finite(),
                "{context}: {:?} width is not a number: {width}",
                column
            );
            assert!(
                width >= column.min_width() && width <= ColumnId::MAX_WIDTH,
                "{context}: {:?} width {width} is outside {}..={}",
                column,
                column.min_width(),
                ColumnId::MAX_WIDTH
            );
        }
        // What is STORED is pinned through `to_json`, which writes the raw
        // widths. `width()` clamps on read, so reading it alone would pass
        // even with an out-of-range value on disk for the next launch.
        let stored: serde_json::Value = serde_json::from_str(&layout.to_json())
            .unwrap_or_else(|e| panic!("{context}: the layout does not serialise: {e}"));
        for column in ColumnId::ALL {
            let raw = stored["widths"][column.id()].as_f64();
            if layout.is_custom(column) {
                let raw = raw.unwrap_or_else(|| {
                    panic!("{context}: {:?} is custom but stores no number", column)
                });
                assert!(
                    raw >= f64::from(column.min_width())
                        && raw <= f64::from(ColumnId::MAX_WIDTH)
                        && raw.fract() == 0.0,
                    "{context}: {:?} stores {raw}, not a whole number in {}..={}",
                    column,
                    column.min_width(),
                    ColumnId::MAX_WIDTH
                );
            } else {
                assert_eq!(
                    raw, None,
                    "{context}: {:?} is unset but stores a width",
                    column
                );
            }
        }
        // Name and Endpoint are what a row is read by: they stay visible
        // whatever the file says.
        assert!(
            layout.is_visible(ColumnId::Name),
            "{context}: Name came back hidden"
        );
        assert!(
            layout.is_visible(ColumnId::Endpoint),
            "{context}: Endpoint came back hidden"
        );
        // Every column is in the order exactly once, so the header never
        // loses one or shows it twice.
        let mut sorted = layout.order().to_vec();
        sorted.sort_by_key(|column| column.index());
        let mut every = ColumnId::ALL.to_vec();
        every.sort_by_key(|column| column.index());
        assert_eq!(
            sorted, every,
            "{context}: the order lost or doubled a column"
        );
        // A dragged width survives the round trip only if it was sane; the
        // table is still layable whatever came back.
        for table_width in [0.0, 320.0, 1100.0, 5000.0] {
            for width in layout.effective_widths(table_width) {
                assert!(width.is_finite(), "{context}: an effective width is NaN");
            }
        }
    }
    // A sane file still reads as itself, so the loop was not all defaults.
    let sane =
        ColumnLayout::from_json(r#"{"version":2,"hidden":["group"],"widths":{"endpoint":150.0}}"#);
    assert!(!sane.is_visible(ColumnId::Group));
    assert_eq!(sane.width(ColumnId::Endpoint), 150.0);
}

/// The search box is a small language. A `port=` token that parses keeps its
/// bounds in order, a query without one comes back byte for byte, and the
/// bind and port fields either yield a real endpoint or say why not.
#[test]
fn fuzz_search_and_endpoint_fields_keep_their_promises() {
    let mut corpus = hostile();
    corpus.extend([
        "relay".to_owned(),
        "port=443".to_owned(),
        "port=1000:2000".to_owned(),
        "port=2000:1000".to_owned(),
        "port=1000:".to_owned(),
        "port=:2000".to_owned(),
        "port=:".to_owned(),
        "port=65535".to_owned(),
        "port=65536".to_owned(),
        "port=-1".to_owned(),
        "PORT=80".to_owned(),
        "port=80 port=443".to_owned(),
        "port =80".to_owned(),
        "port=0x50".to_owned(),
        "port=+80".to_owned(),
        "port=８０".to_owned(),
        "a port=1 b port=2 c".to_owned(),
        // Real bind and port shapes so `parse_endpoint` reaches its Ok arm.
        "127.0.0.1".to_owned(),
        "localhost".to_owned(),
        "10801".to_owned(),
        "1".to_owned(),
    ]);
    let mut rng = Rng::new(0x5ea2_c40f);
    for i in 0..2000 {
        let input = if i % 3 == 0 {
            rng.pick(&corpus).clone()
        } else {
            let base = rng.pick(&corpus);
            mutate(&mut rng, base)
        };
        let context = format!("iteration {i}: {:?}", capped(&input));
        if let Some(predicate) = parse_port_predicate(&input) {
            assert!(
                predicate.lo <= predicate.hi,
                "{context}: a range whose low end is above its high end matches nothing"
            );
            // The range is exact: nothing just outside it matches, so `port=443`
            // does not also show 442 or 444.
            if predicate.lo > 0 {
                assert!(
                    !predicate.matches(predicate.lo - 1),
                    "{context}: a port below the range matched"
                );
            }
            if predicate.hi < u16::MAX {
                assert!(
                    !predicate.matches(predicate.hi + 1),
                    "{context}: a port above the range matched"
                );
            }
        }
        let (predicate, rest) = split_port_query(&input);
        // The first token that parses is the predicate, and every other
        // token is kept in order. A second `port=` stays in the text on
        // purpose, as a word to match.
        let tokens: Vec<&str> = input.split_whitespace().collect();
        let first = tokens
            .iter()
            .position(|token| parse_port_predicate(token).is_some());
        match (predicate, first) {
            (None, None) => assert_eq!(
                rest, input,
                "{context}: a query with no port token must come back untouched"
            ),
            (None, Some(at)) => panic!("{context}: token {at} parses, and none was taken"),
            (Some(_), None) => panic!("{context}: a predicate was taken from a query without one"),
            (Some(taken), Some(at)) => {
                assert_eq!(
                    Some((taken.lo, taken.hi)),
                    parse_port_predicate(tokens[at]).map(|p| (p.lo, p.hi)),
                    "{context}: a token other than the first that parses was taken"
                );
                let mut kept = tokens.clone();
                kept.remove(at);
                assert_eq!(rest, kept.join(" "), "{context}: the kept tokens changed");
            }
        }
        match parse_port_field(&input) {
            Ok(Some(port)) => assert!(
                (1..=65_535).contains(&port),
                "{context}: accepted port {port}"
            ),
            Ok(None) => assert!(
                input.trim().is_empty() || input.trim().eq_ignore_ascii_case("auto"),
                "{context}: `{input:?}` was read as auto-assign"
            ),
            Err(error) => assert!(
                !error.message.trim().is_empty(),
                "{context}: a refused port has no reason"
            ),
        }
        let port_raw = if i % 3 == 0 {
            rng.pick(&corpus).clone()
        } else {
            let base = rng.pick(&corpus);
            mutate(&mut rng, base)
        };
        match manyproxy_core::parse_endpoint(&input, &port_raw) {
            Ok(endpoint) => {
                assert!(
                    endpoint.port >= 1,
                    "{context}: accepted an endpoint on port {}",
                    endpoint.port
                );
                assert_eq!(
                    Some(endpoint.bind.as_str()),
                    manyproxy_core::normalize_bind(&input).as_deref(),
                    "{context}: accepted an endpoint whose bind does not normalise"
                );
            }
            Err(error) => assert!(
                !error.message.trim().is_empty(),
                "{context}: a refused endpoint has no reason"
            ),
        }
    }
    assert_eq!(
        parse_port_predicate("port=1000:2000").map(|p| (p.lo, p.hi)),
        Some((1000, 2000))
    );
    assert_eq!(
        manyproxy_core::parse_endpoint("127.0.0.1", "10801").map(|e| (e.bind, e.port)),
        Ok(("127.0.0.1".to_owned(), 10801))
    );
    assert_eq!(parse_port_predicate("port=2000:1000"), None);
    assert_eq!(parse_port_field("auto"), Ok(None));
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
