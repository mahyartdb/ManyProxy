//! The table's row as the contract draws it: the two-line nameplate, the
//! port-first endpoint chip, the paint-only reserve and its three paths, the
//! selection grammar as the kit plays it, and the layout gestures.

use manyproxy_core::{ColumnId, Density, NewConfig, RowPhase, Secret};
use rune::{col, Key, Mods, Runtime};
use rune_kit::SortDir;

use super::*;
use batch_tests::{
    click_at, click_with, focused_row, grid_rect, hold, press, row_point, selected_rows,
};
use dialog_tests::{built, texts_under};

/// The table scene's six rows, on the harness, loaded as the worker would.
fn table_library() -> Store {
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    // The store validates each protocol's params, so every row carries a
    // well-formed outbound.
    let vless = r#"{"server":"203.0.113.7","server_port":443,"uuid":"3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234"}"#;
    let trojan = r#"{"server":"198.51.100.2","server_port":443,"password":"test"}"#;
    for (name, protocol, params, bind, offset, group) in [
        ("Amsterdam edge", "vless", vless, "127.0.0.1", 0, "work"),
        (
            "Frankfurt relay, primary uplink, with failover to Amsterdam and back again",
            "trojan",
            trojan,
            "0.0.0.0",
            1,
            "personal",
        ),
        (
            "London gateway",
            "shadowsocks",
            SS_PARAMS,
            "127.0.0.1",
            2,
            "work",
        ),
        (
            "New York primary",
            "shadowsocks",
            SS_PARAMS,
            "127.0.0.1",
            3,
            "work",
        ),
        (
            "Singapore relay",
            "shadowsocks",
            SS_PARAMS,
            "127.0.0.1",
            4,
            "work",
        ),
        (
            "Tokyo edge",
            "chain",
            r#"{"nodes":["1"]}"#,
            "127.0.0.1",
            5,
            "work",
        ),
    ] {
        store
            .add(NewConfig {
                name: name.to_owned(),
                protocol: protocol.to_owned(),
                params: Secret::new(params),
                group: group.to_owned(),
                bind_ip: bind.to_owned(),
                port: (12801 + offset).to_string(),
            })
            .expect("the row adds");
    }
    store
}

/// The element keyed `key` under the element at `path`, as the tree reports it.
fn keyed_under(rt: &Runtime<App>, path: &str, key: &str) -> Option<rune::runtime::ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && e.path.starts_with(path) && !e.exiting)
}

/// The path of the element keyed `key`: where it sits in the tree.
fn path_of(rt: &Runtime<App>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.path)
}

/// The text a row's cell shows under `key`: the nameplate's lines, or the
/// chip's. The cell itself is skipped: only what sits under it counts.
fn row_text(rt: &Runtime<App>, id: &str, column: &str, key: &str) -> Option<String> {
    let cell = path_of(rt, &format!("row-{id}"))?;
    let cell = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.role == "gridcell" && e.key.as_deref() == Some(column) && e.path.starts_with(&cell)
        })?
        .path;
    rt.elements()
        .into_iter()
        .find(|e| {
            e.key.as_deref() == Some(key) && e.path.starts_with(&format!("{cell}/")) && !e.exiting
        })
        .and_then(|e| e.text)
}

/// A right-click at a window point.
fn right_click(rt: &mut Runtime<App>, x: f32, y: f32) {
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
}

/// The labels of the open menu's items, top to bottom, with a rule between
/// two items shown as `"|"`.
fn menu_items(rt: &Runtime<App>) -> Vec<String> {
    let mut items: Vec<(f32, String)> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && (e.role == "menuitem" || e.key.as_deref().is_some_and(|k| k.starts_with("sep")))
        })
        .filter(|e| e.path.contains("row-menu-"))
        .map(|e| {
            (
                e.rect[1],
                if e.role == "menuitem" {
                    e.label.clone().unwrap_or_default()
                } else {
                    "|".to_owned()
                },
            )
        })
        .collect();
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    items.into_iter().map(|(_, label)| label).collect()
}

/// Every pressable or focusable element under `path` with its rect.
fn targets_under(rt: &Runtime<App>, path: &str) -> Vec<(String, [f32; 4])> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.starts_with(path) && (e.focusable || e.role == "button"))
        .filter_map(|e| e.key.clone().map(|key| (key, e.rect)))
        .collect()
}

/// The texts of the nameplate's caption for `id`.
fn caption(rt: &Runtime<App>, id: &str) -> String {
    row_text(rt, id, "name", "caption").unwrap_or_default()
}

#[test]
fn the_endpoint_shows_host_first_and_brackets_ipv6() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let address = |rt: &Runtime<App>, id: &str| row_text(rt, id, "endpoint", "address");
    let port = |i: usize| rows[i].port.to_string();
    assert_eq!(
        address(&h.rt, &rows[0].id),
        Some(format!("127.0.0.1:{}", port(0))),
        "the default bind shows host and port, never bare colon-port"
    );
    assert_eq!(
        address(&h.rt, &rows[1].id),
        Some(format!("0.0.0.0:{}", port(1))),
        "another bind shows host and port"
    );
    assert_eq!(
        row_text(&h.rt, &rows[0].id, "endpoint", "scheme"),
        None,
        "loopback rows omit the repeated scheme caption"
    );

    // An IPv6 loopback is bracketed, through core's own endpoint syntax.
    h.rt.update(|app, _| {
        if let Some(row) = app.rows.first_mut() {
            row.bind_ip = "::1".to_owned();
        }
        app.sync();
    });
    h.frame();
    assert_eq!(
        address(&h.rt, &rows[0].id),
        Some(format!("[::1]:{}", port(0)))
    );

    // One control, 31pt tall for a LAN row (24pt for loopback) in comfortable
    // pitch and at least 96pt wide, with both URLs on hover and SOCKS on press.
    let chip = keyed_under(
        &h.rt,
        &path_of(&h.rt, &format!("row-{}", rows[1].id)).unwrap(),
        "endpoint-chip",
    )
    .expect("the chip is built");
    assert_eq!(chip.role, "button");
    let expected_h = columns::chip_height(crate::base_kit(h.rt.state.dark), Density::Comfortable);
    assert!((chip.rect[3] - expected_h).abs() <= 1.0);
    assert!(
        chip.rect[2] >= columns::CHIP_MIN_WIDTH,
        "the chip is {} wide",
        chip.rect[2]
    );
    let board = rune::clipboard::memory();
    h.rt.use_clipboard(&board);
    h.rt.help_delay = 0.0;
    let (x, y) = (
        chip.rect[0] + chip.rect[2] / 2.0,
        chip.rect[1] + chip.rect[3] / 2.0,
    );
    h.rt.pointer_move(x, y);
    h.frame();
    h.frame();
    let (tip, _) =
        h.rt.help_tooltip()
            .expect("hovering the chip shows both URLs");
    assert_eq!(
        tip,
        format!("socks5://0.0.0.0:{0}\nhttp://0.0.0.0:{0}", port(1))
    );
    let copied =
        |board: &rune::clipboard::MemoryClipboard| board.text().map(|text| text.to_string());
    assert!(copied(&board).is_none(), "a hover copies nothing");

    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert_eq!(
        copied(&board).as_deref(),
        Some(format!("socks5://0.0.0.0:{}", port(1)).as_str()),
        "a press copies the default URL"
    );
}

#[test]
fn a_lan_bind_shows_the_lan_caption_in_the_warn_tone() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let scheme = |rt: &Runtime<App>, id: &str| {
        keyed_under(rt, &path_of(rt, &format!("row-{id}")).unwrap(), "scheme")
            .map(|e| (e.text.clone(), e.text_color))
    };
    let (lan_text, lan_color) =
        scheme(&h.rt, &rows[1].id).expect("LAN row carries the exposure warning caption");
    assert_eq!(lan_text.as_deref(), Some("0.0.0.0 \u{b7} LAN"));
    assert_eq!(
        lan_color,
        Some(palette::tones(true).advisory_text[0]),
        "the LAN caption is in the signal-warn text tone"
    );
    assert_eq!(
        scheme(&h.rt, &rows[0].id),
        None,
        "a loopback row omits the caption instead of repeating SOCKS5 · HTTP"
    );
}

#[test]
fn group_and_protocol_fold_into_the_nameplate() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let (amsterdam, london) = (rows[0].id.clone(), rows[2].id.clone());
    // The default layout shows Group and hides Protocol: the caption carries
    // the protocol alone, and the chain its hop.
    assert_eq!(caption(&h.rt, &amsterdam), "vless");
    assert_eq!(
        caption(&h.rt, &rows[5].id),
        "chain \u{b7} via Amsterdam edge"
    );

    // Hiding Group folds it in: both facts on the caption, and no Group cell.
    h.click("columns-action");
    h.click("columns-toggle-group");
    assert_eq!(caption(&h.rt, &amsterdam), "work \u{b7} vless");
    assert_eq!(caption(&h.rt, &london), "work \u{b7} shadowsocks");
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.exiting || e.key.as_deref() != Some("group") || e.role != "gridcell"),
        "no Group cell remains"
    );

    // The reverse: showing Protocol takes its fact back out of the caption
    // and gives it to the column.
    h.click("columns-toggle-protocol");
    assert_eq!(
        caption(&h.rt, &amsterdam),
        "work",
        "the caption drops the protocol it no longer stands for"
    );
    assert!(
        h.rt.elements().iter().any(|e| e.role == "gridcell"
            && e.key.as_deref() == Some("protocol")
            && e.path.contains(&format!("/row-{amsterdam}/"))),
        "and the Protocol column shows it"
    );
    h.click("columns-toggle-protocol");
    assert_eq!(
        caption(&h.rt, &amsterdam),
        "work \u{b7} vless",
        "hiding it again folds it back"
    );
    h.click("columns-toggle-group");
    assert_eq!(caption(&h.rt, &amsterdam), "vless");
    // The chain's hop is never folded away, whatever the layout.
    assert_eq!(
        caption(&h.rt, &rows[5].id),
        "chain \u{b7} via Amsterdam edge"
    );

    // The name itself is the row's name, in `ui` at 500 weight, and the
    // caption is `caption`-sized and muted.
    let name = keyed_under(
        &h.rt,
        &path_of(&h.rt, &format!("row-{amsterdam}")).unwrap(),
        "nameplate",
    )
    .map(|plate| keyed_under(&h.rt, &plate.path, "name").unwrap())
    .expect("the nameplate is built");
    assert_eq!(name.text.as_deref(), Some("Amsterdam edge"));
    assert_eq!(name.text_style.map(|s| s.weight), Some(500.0));
    assert_eq!(name.text_color, Some(base_kit(true).c.text_base));
    let cap = keyed_under(
        &h.rt,
        &path_of(&h.rt, &format!("row-{amsterdam}")).unwrap(),
        "caption",
    )
    .unwrap();
    assert_eq!(cap.text_color, Some(base_kit(true).c.text_muted));
}

#[test]
fn a_right_click_opens_the_full_menu_and_keeps_a_multi_selection() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let (first, second, third) = (rows[0].id.clone(), rows[2].id.clone(), rows[3].id.clone());
    let ctrl = toggle_click_mods();
    click_with(&mut h.rt, &format!("row-{first}"), Mods::default());
    click_with(&mut h.rt, &format!("row-{third}"), ctrl);
    assert_eq!(selected_rows(&h.rt), [first.clone(), third.clone()]);

    // A right-click on a row of the selection keeps the whole selection.
    let (x, y) = h.rt.find(&format!("row-{third}")).unwrap();
    right_click(&mut h.rt, x, y);
    assert_eq!(
        selected_rows(&h.rt),
        [first.clone(), third.clone()],
        "the multi-selection survives the right-click"
    );
    let items = menu_items(&h.rt);
    assert_eq!(
        items,
        [
            "Start",
            "Test",
            "|",
            "Edit endpoint",
            "Routing preset\u{2026}",
            "Move to group\u{2026}",
            "|",
            "Copy SOCKS URL",
            "Copy HTTP URL",
            "Copy both",
            "|",
            "Delete",
        ],
        "every verb that exists, in the contract's order, grouped by rules"
    );
    // Nothing is shown disabled: the kit drops a disabled item's handler.
    for key in [
        format!("row-menu-{third}-start"),
        format!("row-menu-{third}-test"),
        format!("row-menu-{third}-edit"),
        format!("row-menu-{third}-copy-0"),
        format!("row-menu-{third}-copy-1"),
        format!("row-menu-{third}-copy-both"),
        format!("row-menu-{third}-preset"),
        format!("row-menu-{third}-delete"),
    ] {
        let node = a11y_node(&h.rt, &key);
        assert!(
            !node.contains("disabled"),
            "{key} is never disabled: {node}"
        );
    }
    // Delete is the destructive one: its label takes the danger ink, as the
    // kit's item render paints `c.danger.fg` on the label text. The item's
    // own key scopes it to this menu.
    let label =
        h.rt.elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("label")
                    && e.text.as_deref() == Some("Delete")
                    && e.path.contains(&format!("row-menu-{third}-delete"))
            })
            .expect("the Delete item's label");
    assert_eq!(
        label.text_color,
        Some(base_kit(true).c.danger.fg),
        "the Delete item wears the danger ink"
    );

    // Picking the HTTP copy puts the acting set's URLs on the clipboard, one
    // row after the other, and closes the menu: two rows are selected, so
    // both come.
    let board = rune::clipboard::memory();
    h.rt.use_clipboard(&board);
    h.click(&format!("row-menu-{third}-copy-1"));
    let http = |row: &manyproxy_core::ProxyConfig| format!("http://127.0.0.1:{}", row.port);
    assert_eq!(
        board.text().map(|text| text.to_string()).as_deref(),
        Some(format!("{}\n{}", http(&rows[0]), http(&rows[3])).as_str()),
        "a set copy carries every selected row's URL"
    );
    assert!(h.rt.state.row_menu.is_none(), "the pick closes the menu");
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.role != "menu" || e.exiting),
        "and the menu is gone"
    );
    // A right-click on a row outside the selection makes that row the set,
    // as a click would.
    let (x, y) = h.rt.find(&format!("row-{second}")).unwrap();
    right_click(&mut h.rt, x, y);
    assert_eq!(selected_rows(&h.rt), std::slice::from_ref(&second));
    assert_eq!(
        status_text(&h.rt),
        "London gateway \u{b7} Stopped",
        "the status line follows the set"
    );
    // Escape closes the menu and leaves the set.
    press(&mut h.rt, Key::Escape);
    assert!(h.rt.state.row_menu.is_none());
    assert_eq!(selected_rows(&h.rt), [second]);
}

/// The acting set: as 12b row 6 decided, the menu's labels stay singular and
/// no item lists the set — but the verbs act on the whole selection when the
/// clicked row is in it, and on the row alone when it is not. Three rows are
/// selected; the menu opened on one of them acts on all three.
#[test]
fn multi_select_context_menu_acts_on_the_selection() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let (first, second, third) = (rows[0].id.clone(), rows[1].id.clone(), rows[2].id.clone());
    let ctrl = toggle_click_mods();
    click_with(&mut h.rt, &format!("row-{first}"), Mods::default());
    click_with(&mut h.rt, &format!("row-{second}"), ctrl);
    click_with(&mut h.rt, &format!("row-{third}"), ctrl);
    assert_eq!(selected_rows(&h.rt).len(), 3, "three rows in the set");

    // Right-click on the third: the set survives and the menu is its own.
    let (x, y) = h.rt.find(&format!("row-{third}")).unwrap();
    right_click(&mut h.rt, x, y);
    assert_eq!(selected_rows(&h.rt).len(), 3, "the set survives the click");
    let items = menu_items(&h.rt);
    assert_eq!(
        items,
        [
            "Start",
            "Test",
            "|",
            "Edit endpoint",
            "Routing preset\u{2026}",
            "Move to group\u{2026}",
            "|",
            "Copy SOCKS URL",
            "Copy HTTP URL",
            "Copy both",
            "|",
            "Delete",
        ],
        "the same verbs, labels singular, no plural surface"
    );
    // Every label is the clicked row's: nothing under the menu's path carries
    // a plural count or a target list of the set's names.
    let menu_path = format!("row-menu-{third}");
    let menu =
        h.rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.path.contains(menu_path.as_str()))
            .expect("the menu is open");
    let under_menu: Vec<_> =
        h.rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.path.starts_with(&menu.path))
            .collect();
    for element in &under_menu {
        let words = element
            .label
            .as_ref()
            .or(element.text.as_ref())
            .map(String::as_str)
            .unwrap_or_default();
        for row in &rows {
            assert!(
                !words.contains(row.name.as_str()),
                "the menu never speaks for the set: {words:?} names {:?}",
                row.name
            );
        }
        assert!(
            !words.contains("rows"),
            "no plural label under {menu_path}: {words:?}"
        );
        assert!(
            !words.contains(" · "),
            "no item lists a count or target: {words:?}"
        );
    }
    assert!(
        menu_items(&h.rt).len() == 12,
        "the menu is open with its verbs: 9 items and 3 separators"
    );
    // The menu's own accessible name names the set's size, for a reader.
    assert!(
        h.rt.elements().into_iter().any(|e| !e.exiting
            && e.role == "menu"
            && e.label.as_deref() == Some("Actions for 3 configs")),
        "the menu names the count it will act on"
    );

    // Invoking the menu's verbs acts on the whole set. Frankfurt relay binds
    // beyond the loopback, so the set's Start asks first: the batch confirm,
    // not the single row's.
    h.click(&format!("row-menu-{third}-start"));
    let (lan_ids, lan) = match &h.rt.state.confirm {
        Some(Confirm::Batch { ids, lan }) => (ids.clone(), lan.clone()),
        other => panic!(
            "the set's Start asks the batch LAN confirm: {}",
            other.is_some()
        ),
    };
    assert_eq!(
        lan_ids,
        [first.clone(), second.clone(), third.clone()],
        "the confirm holds the acting set, in the table's order"
    );
    assert!(
        lan.iter().any(|(name, _)| name
            == "Frankfurt relay, primary uplink, with failover to Amsterdam and back again"),
        "the confirm names every LAN row in the set: {lan:?}"
    );
    h.click("lan-confirm-start");
    let job = h.jobs.try_recv().expect("the answer sends one job");
    let ids = match &job {
        Job::Batch { verb, ids, .. } => {
            assert_eq!(*verb, BatchVerb::Start, "the set's Start is a batch");
            ids.clone()
        }
        _ => panic!("the menu's Start sent the set's batch, another job came"),
    };
    assert_eq!(
        ids,
        [first.clone(), second.clone(), third.clone()],
        "the batch carries the acting set, in the table's order"
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "and nothing else was sent: one job acts on the three"
    );
    assert!(
        h.rt.state.confirm.is_none(),
        "the confirm's answer takes the dialog away"
    );

    // Stop over the set sends its batch with no confirm: stopping asks
    // nothing, whatever the bind is.
    h.rt.update(|app, _| {
        app.batch = None;
        app.running = app.rows.iter().map(|row| row.id.clone()).collect();
        app.sync();
    });
    h.frame();
    let (x, y) = h.rt.find(&format!("row-{third}")).unwrap();
    right_click(&mut h.rt, x, y);
    h.click(&format!("row-menu-{third}-stop"));
    let job = h.jobs.try_recv().expect("Stop sends one job");
    match &job {
        Job::Batch {
            verb: BatchVerb::Stop,
            ids,
            ..
        } => assert_eq!(
            ids.len(),
            3,
            "the set's Stop stops the three, in one batch: {ids:?}"
        ),
        _ => panic!("the menu's Stop over a set is a batch, got another job"),
    }

    // Test over the set rides the batch path too: the state is the batch
    // test's, not three lone probes.
    h.rt.update(|app, _| {
        app.batch = None;
        app.testing = false;
    });
    h.frame();
    let (x, y) = h.rt.find(&format!("row-{third}")).unwrap();
    right_click(&mut h.rt, x, y);
    h.click(&format!("row-menu-{third}-test"));
    let job = h.jobs.try_recv().expect("Test sends one job");
    match &job {
        Job::Batch {
            verb: BatchVerb::Test,
            ids,
            ..
        } => assert_eq!(
            ids.len(),
            3,
            "the set's Test probes the three, in one batch: {ids:?}"
        ),
        _ => panic!("the menu's Test over a set is a batch, got another job"),
    }
    assert!(h.rt.state.testing, "the set's Test owns the probe state");

    // Delete over the set confirms first, naming the rows: the immediate
    // delete with Undo is a lone row's path alone.
    h.rt.update(|app, _| {
        app.batch = None;
        app.testing = false;
    });
    h.frame();
    let (x, y) = h.rt.find(&format!("row-{third}")).unwrap();
    right_click(&mut h.rt, x, y);
    h.click(&format!("row-menu-{third}-delete"));
    assert!(
        matches!(
            h.rt.state.confirm,
            Some(Confirm::Delete { ref ids, ref names }) if ids.len() == 3 && names.len() == 3
        ),
        "the set's Delete asks first: {:?}",
        h.rt.state.confirm.is_some()
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "nothing is deleted before the answer"
    );
    // Cancel takes the confirm away, deleting nothing.
    h.click("delete-confirm-cancel");
    assert!(h.rt.state.confirm.is_none());

    // A right-click on a row outside the set makes that row the set, as a
    // click would: the menu's verbs act on that row alone again.
    h.rt.update(|app, _| {
        app.running.clear();
        app.sync();
    });
    h.frame();
    let fourth = rows[3].id.clone();
    let (x, y) = h.rt.find(&format!("row-{fourth}")).unwrap();
    right_click(&mut h.rt, x, y);
    assert_eq!(selected_rows(&h.rt), std::slice::from_ref(&fourth));
    assert_eq!(
        status_text(&h.rt),
        "New York primary \u{b7} Stopped",
        "the status line follows the set"
    );
    h.click(&format!("row-menu-{fourth}-start"));
    match h.jobs.try_recv() {
        Ok(Job::Start { config, .. }) => {
            assert_eq!(config.id, fourth, "a lone row's Start is its own job")
        }
        Ok(_) => panic!("the narrowed menu sent the row's own Start, another job came"),
        Err(_) => panic!("the narrowed menu sent no job"),
    }
    assert!(
        h.jobs.try_recv().is_err(),
        "and nothing was sent for any other row"
    );
    // Escape closes the menu and clears the set, as the table's Escape does.
    press(&mut h.rt, Key::Escape);
    assert!(h.rt.state.row_menu.is_none());
    assert!(selected_rows(&h.rt).is_empty(), "the set goes with it");
}

#[test]
fn the_reserve_reveals_as_paint_only() {
    let mut h = Harness::new(table_library());
    h.load();
    let alpha = h.rt.state.rows[2].id.clone();
    let beta = h.rt.state.rows[3].id.clone();
    // No row is hovered by app state: the row under the pointer is the
    // kit's own hover, and the reserve is paint.
    let lit = |rt: &Runtime<App>, id: &str| {
        keyed_under(rt, &path_of(rt, &format!("row-{id}")).unwrap(), "more")
            .unwrap_or_else(|| panic!("row {id} has a More"))
            .opacity
    };
    assert_eq!(
        lit(&h.rt, &alpha),
        0.0,
        "at rest the reserve paints nothing"
    );
    let alpha_rect = keyed_under(&h.rt, "", &format!("row-{alpha}"))
        .unwrap()
        .rect;
    // The frame after a mount lands two one-time commits, hover or no
    // hover: the table reads its viewport's first layout, and the kit takes
    // the columns' first widths. Let them land before the count, so the
    // hover is all that is measured.
    h.frame();
    let commits = h.rt.stats.commits;

    let (x, y) = h.rt.find(&format!("row-{alpha}")).unwrap();
    h.rt.pointer_move(x, y);
    h.frame();
    h.frame();
    assert_eq!(
        lit(&h.rt, &alpha),
        1.0,
        "the pointer lights the row's reserve"
    );
    assert_eq!(lit(&h.rt, &beta), 0.0, "and no other");
    assert_eq!(
        keyed_under(&h.rt, "", &format!("row-{alpha}"))
            .unwrap()
            .rect,
        alpha_rect,
        "the row's rect is unchanged"
    );
    assert_eq!(h.rt.stats.commits, commits, "the hover commits nothing");
    assert!(h.jobs.try_recv().is_err(), "and sends no job");

    // Leaving fades it out as paint too, and lands dark.
    h.rt.pointer_leave();
    for _ in 0..30 {
        h.frame();
    }
    assert_eq!(lit(&h.rt, &alpha), 0.0);
    assert_eq!(h.rt.stats.commits, commits, "nor does the leave");
}

#[test]
fn the_reserve_shows_on_keyboard_focus() {
    let mut h = Harness::new(table_library());
    h.load();
    let first = h.rt.state.rows[0].id.clone();
    // The table takes the keyboard; Tab moves into the first row's reserve.
    // The table is one focus stop and the chip is none, so the first stop
    // inside a row is its lever.
    let grid = grid_rect(&h.rt);
    click_at(&mut h.rt, grid[0] + 400.0, grid[1] + grid[3] - 8.0);
    assert_eq!(h.rt.presented_focus_key(), Some("table"));
    let lit = |rt: &Runtime<App>, id: &str| {
        keyed_under(rt, &path_of(rt, &format!("row-{id}")).unwrap(), "more")
            .unwrap_or_else(|| panic!("row {id} has a More"))
            .opacity
    };
    assert_eq!(
        lit(&h.rt, &first),
        0.0,
        "at rest, with the keyboard on the table, the reserve is dark"
    );
    press(&mut h.rt, Key::Tab);
    let focused = h.rt.presented_focus_key().map(str::to_owned);
    assert!(
        matches!(focused.as_deref(), Some("stop") | Some("start")),
        "Tab lands on the first row's lever: {focused:?}"
    );
    for _ in 0..4 {
        h.frame();
    }
    assert_eq!(
        lit(&h.rt, &first),
        1.0,
        "focus inside the row lights its reserve, with the pointer nowhere near it"
    );
    // The lever works from the keyboard: Space is a press. The first row is
    // stopped, so its lever is Start, and a loopback bind starts at once.
    press(&mut h.rt, Key::Text(" ".into()));
    match h.jobs.try_recv() {
        Ok(Job::Start { config, .. }) => {
            assert_eq!(config.id, first, "Space on the lever starts its own row")
        }
        Err(_) => panic!("Space on the focused lever sent no job"),
        Ok(_) => panic!("Space on the focused lever sent a job that is not the row's Start"),
    }
    // The row's menu has a keyboard path too: the Menu key on the cursor's row.
    click_with(&mut h.rt, &format!("row-{first}"), Mods::default());
    press(&mut h.rt, Key::ContextMenu);
    assert_eq!(
        menu_items(&h.rt),
        [
            "Start",
            "Test",
            "|",
            "Edit endpoint",
            "Routing preset\u{2026}",
            "Move to group\u{2026}",
            "|",
            "Copy SOCKS URL",
            "Copy HTTP URL",
            "Copy both",
            "|",
            "Delete",
        ],
        "the Menu key opens the row's menu"
    );
    press(&mut h.rt, Key::Escape);
    assert!(h.rt.state.row_menu.is_none(), "Escape closes it");
}

#[test]
fn a_failed_row_keeps_its_actions_shown() {
    // The rule at its seam: a row whose phase is not stopped or serving
    // builds its reserve shown, with no pointer and no focus on it.
    fn reserve_view(shown: &bool, _: &mut rune::Cx<bool>) -> El {
        let kit = base_kit(true);
        col()
            .size(200.0, 40.0)
            .child(columns::reserve("1", kit, false, "Alpha", *shown))
    }
    for phase in [RowPhase::Starting, RowPhase::Failed] {
        assert!(
            columns::keeps_actions(phase),
            "{phase:?} keeps its actions in view"
        );
        let mut rt = Runtime::new(
            columns::keeps_actions(phase),
            reserve_view,
            (200.0, 40.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.frame(0.0);
        let more = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("more"))
            .unwrap();
        assert_eq!(more.opacity, 1.0, "{phase:?}: the reserve is shown at rest");
    }
    for phase in [RowPhase::Stopped, RowPhase::Running] {
        assert!(
            !columns::keeps_actions(phase),
            "{phase:?} hides its actions until hovered"
        );
        let mut rt = Runtime::new(
            columns::keeps_actions(phase),
            reserve_view,
            (200.0, 40.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.frame(0.0);
        let more = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("more"))
            .unwrap();
        assert_eq!(more.opacity, 0.0, "{phase:?}: the reserve rests dark");
    }
}

#[test]
fn compact_pitch_is_30_and_never_shrinks_a_target_below_24() {
    let mut h = Harness::new(table_library());
    h.load();
    let header = |rt: &Runtime<App>| {
        rt.elements()
            .iter()
            .find(|e| e.role == "columnheader" && e.key.as_deref() == Some("name"))
            .unwrap()
            .rect[3]
    };
    let row_tops = |rt: &Runtime<App>| -> Vec<f32> {
        let mut tops: Vec<f32> = rt
            .elements()
            .iter()
            .filter(|e| {
                e.role == "row"
                    && e.key.as_deref().is_some_and(|k| k.starts_with("row-"))
                    && !e.exiting
            })
            .map(|e| e.rect[1])
            .collect();
        tops.sort_by(|a, b| a.total_cmp(b));
        tops
    };
    let check =
        |rt: &Runtime<App>, density: Density| {
            let style = table_style(density, base_kit(true));
            assert_eq!(
                header(rt),
                style.header_height,
                "{density:?}: the header is the density's"
            );
            let tops = row_tops(rt);
            assert!(tops.len() >= 2);
            for pair in tops.windows(2) {
                assert!(
                    (pair[1] - pair[0] - style.row_height).abs() < 0.01,
                    "{density:?}: rows sit one pitch apart"
                );
            }
            for e in rt.elements().iter().filter(|e| {
                e.role == "row" && e.key.as_deref().is_some_and(|k| k.starts_with("row-"))
            }) {
                for (key, rect) in targets_under(rt, &e.path) {
                    assert!(
                        rect[2] >= 24.0 - 1e-3 && rect[3] >= 24.0 - 1e-3,
                        "{density:?}: {key} under {} is {}x{}, under the 24pt floor",
                        e.key.clone().unwrap_or_default(),
                        rect[2],
                        rect[3]
                    );
                }
            }
        };
    assert_eq!(
        table_style(Density::Comfortable, base_kit(true)).row_height,
        36.0
    );
    check(&h.rt, Density::Comfortable);

    h.rt.update(|app, _| app.density = Density::Compact);
    for _ in 0..30 {
        h.frame();
    }
    assert_eq!(
        table_style(Density::Compact, base_kit(true)).row_height,
        30.0
    );
    check(&h.rt, Density::Compact);
    // The compact pitch drops the caption and keeps the name.
    let first = h.rt.state.rows[0].id.clone();
    assert_eq!(
        caption(&h.rt, &first),
        "",
        "no caption at the compact pitch"
    );
    assert_eq!(
        row_text(&h.rt, &first, "name", "name").as_deref(),
        Some("Amsterdam edge")
    );
    // Compact density collapses the chip to a single 24pt line inside the 30pt row.
    let chip = keyed_under(
        &h.rt,
        &path_of(&h.rt, &format!("row-{first}")).unwrap(),
        "endpoint-chip",
    )
    .unwrap();
    let expected_h = columns::chip_height(crate::base_kit(h.rt.state.dark), Density::Compact);
    assert!((chip.rect[3] - expected_h).abs() <= 1.0);
}

#[test]
fn header_drag_reorder_moves_the_layout_column() {
    let mut h = Harness::new(table_library());
    h.load();
    assert_eq!(
        header_titles(&h.rt),
        ["Name", "Endpoint", "Health", "Group"]
    );
    // Drag Group's header left past Health's middle and let go.
    let (x, y) = header_centre(&h.rt, "group");
    h.rt.pointer_down(x, y);
    h.rt.frame(0.0);
    for k in 1..=6 {
        h.rt.pointer_move(x - 60.0 * k as f32, y);
        h.rt.frame(0.0);
    }
    h.rt.pointer_up(x - 360.0, y);
    h.frame();
    settle(&mut h.rt, 120);
    assert_eq!(
        h.rt.state.layout.order(),
        &[
            ColumnId::Name,
            ColumnId::Group,
            ColumnId::Endpoint,
            ColumnId::Health,
            ColumnId::Protocol,
            ColumnId::Upstream,
            ColumnId::Traffic,
        ],
        "Group moved two places left in the one layout"
    );
    assert_eq!(
        header_titles(&h.rt),
        ["Name", "Group", "Endpoint", "Health"],
        "and the header follows"
    );
    let job = h.jobs.try_recv().expect("the move saves the layout");
    assert!(matches!(job, Job::SaveLayout { .. }));
    h.deliver(vec![job]);
    assert_eq!(
        h.stored_layout().order()[1],
        ColumnId::Group,
        "the store holds the new order"
    );
}

#[test]
fn t04_column_drag_reorders_persists_and_keeps_sort() {
    let mut h = Harness::new(table_library());
    h.load();
    assert_eq!(
        header_titles(&h.rt),
        ["Name", "Endpoint", "Health", "Group"]
    );
    // A sort is live before the gesture: Name ascending puts Alpha first.
    let (x, y) = header_centre(&h.rt, "name");
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert_eq!(h.rt.state.table.sort().map(|(c, _)| c), Some("name"));
    let sorted_first = h.rt.state.sorted[0].clone();
    assert_eq!(
        h.rt.state
            .rows
            .iter()
            .find(|row| row.id == sorted_first)
            .map(|row| row.name.as_str()),
        Some("Amsterdam edge"),
        "the sort is Name ascending"
    );

    // Drag Group's header left past Health's middle, the same drag the
    // unsorted test drives.
    let (x, y) = header_centre(&h.rt, "group");
    h.rt.pointer_down(x, y);
    h.rt.frame(0.0);
    for k in 1..=6 {
        h.rt.pointer_move(x - 60.0 * k as f32, y);
        h.rt.frame(0.0);
    }
    h.rt.pointer_up(x - 360.0, y);
    h.frame();
    settle(&mut h.rt, 120);

    assert_eq!(
        h.rt.state.layout.order()[1],
        ColumnId::Group,
        "the reorder landed"
    );
    assert_eq!(
        h.rt.state.table.sort(),
        Some(("name", SortDir::Ascending)),
        "the sort survived the drag"
    );
    assert_eq!(
        h.rt.state.sorted[0], sorted_first,
        "and the shown order is still sorted by it"
    );
    let job = h.jobs.try_recv().expect("the move saves the layout");
    assert!(matches!(job, Job::SaveLayout { .. }));
    h.deliver(vec![job]);
    assert_eq!(
        h.stored_layout().order()[1],
        ColumnId::Group,
        "the store holds the order from this drag"
    );
}

/// Old `t04_name_column_participates_in_reordering`, as 12b row 4 decided it:
/// core is right, Name can move. "Locked" means cannot-be-hidden, never
/// pinned in place: core's `move_column` lets Name participate normally, and
/// the sheet's Up and Down are enabled on its row like any other column's.
#[test]
fn t04_name_column_participates_in_reordering() {
    let mut h = Harness::new(table_library());
    h.load();
    assert_eq!(
        header_titles(&h.rt),
        ["Name", "Endpoint", "Health", "Group"]
    );
    h.click("columns-action");
    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .expect("the sheet is open");
    assert_eq!(dialog.label.as_deref(), Some("Columns"));

    // Name's Up is enabled at the top? No: it is the first row, so Up is
    // disabled for the same reason any first row's is — the edge, not a lock.
    assert!(
        a11y_state(&h.rt, "columns-up-name", "disabled"),
        "Up on the first row is the edge, not a lock"
    );
    assert!(
        !a11y_state(&h.rt, "columns-down-name", "disabled"),
        "Down on Name is enabled: Name can move"
    );

    // Move Name down one place, past Endpoint.
    h.click("columns-down-name");
    h.run_jobs();
    // The kit carries the header to its slot; the tree read waits for it.
    settle(&mut h.rt, 120);
    assert_eq!(
        h.rt.state.layout.order()[0],
        ColumnId::Endpoint,
        "Endpoint took the lead"
    );
    assert_eq!(
        h.rt.state.layout.order()[1],
        ColumnId::Name,
        "Name moved to the second slot"
    );
    assert_eq!(
        header_titles(&h.rt),
        ["Endpoint", "Name", "Health", "Group"],
        "the header follows the layout"
    );
    // The lead mark is the gutter, not a column: it stays ahead of every
    // cell whatever the order, and Name's own cells move with the column.
    let rows = h.rt.state.rows.clone();
    let first = &rows[0];
    let row_path = h
        .rt
        .elements()
        .into_iter()
        .find(|e| e.role == "row" && e.key.as_deref() == Some(format!("row-{}", first.id).as_str()))
        .expect("the row is in the tree")
        .path;
    let lead =
        h.rt.elements()
            .into_iter()
            .find(|e| {
                e.role == "gridcell"
                    && e.key.as_deref() == Some("lead")
                    && e.path.starts_with(&row_path)
            })
            .expect("the lead gutter cell");
    let name_cell =
        h.rt.elements()
            .into_iter()
            .find(|e| {
                e.role == "gridcell"
                    && e.key.as_deref() == Some("name")
                    && e.path.starts_with(&row_path)
            })
            .expect("the Name cell");
    assert!(
        lead.rect[0] < name_cell.rect[0],
        "the lead mark still precedes the Name cell: {:?} then {:?}",
        lead.rect,
        name_cell.rect
    );

    // The move persists: the store holds Name second.
    let stored = h.stored_layout();
    assert_eq!(
        stored.order()[1],
        ColumnId::Name,
        "the store holds the move"
    );
    assert_eq!(stored.order()[0], ColumnId::Endpoint);

    // Name still cannot be hidden: the lock is on visibility, not position.
    assert!(
        a11y_state(&h.rt, "columns-toggle-name", "disabled"),
        "Name's checkbox stays disabled: {}",
        a11y_node(&h.rt, "columns-toggle-name")
    );
}

#[test]
fn a_ctrl_click_moves_the_anchor() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let (first, second, third) = (rows[0].id.clone(), rows[2].id.clone(), rows[3].id.clone());
    let ctrl = toggle_click_mods();
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    // Row 0 is the anchor. A Ctrl click on row 2 toggles it in and moves the
    // anchor there: the kit sets the anchor on every click and offers no
    // writer, so the grammar says so.
    click_with(&mut h.rt, &format!("row-{first}"), Mods::default());
    click_with(&mut h.rt, &format!("row-{second}"), ctrl);
    assert_eq!(selected_rows(&h.rt), [first.clone(), second.clone()]);
    // A Shift click ranges from the new anchor, not from the first row.
    click_with(&mut h.rt, &format!("row-{third}"), shift);
    assert_eq!(
        selected_rows(&h.rt),
        [second.clone(), third.clone()],
        "the range grows from the Ctrl-clicked row: the anchor moved with it"
    );
}

#[test]
fn deleting_a_selected_row_clears_the_set() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let (first, second) = (rows[0].id.clone(), rows[2].id.clone());
    let ctrl = toggle_click_mods();
    click_with(&mut h.rt, &format!("row-{first}"), Mods::default());
    click_with(&mut h.rt, &format!("row-{second}"), ctrl);
    assert_eq!(selected_rows(&h.rt).len(), 2);

    // The user deletes one of the selected rows; the library reloads.
    h.worker
        .library
        .as_mut()
        .unwrap()
        .as_mut()
        .unwrap()
        .remove(&second)
        .expect("the row removes");
    h.load();
    assert_eq!(
        selected_rows(&h.rt),
        Vec::<String>::new(),
        "deleting a selected row clears the set whole"
    );
    assert!(!built(&h.rt, "status-line"));
    assert_eq!(h.rt.state.rows.len(), 5);
    // The kit keeps the cursor on the row it named and offers no writer to
    // clear it, so the stale cursor stays and is inert: the next key enters
    // the table afresh, at its first row.
    press(&mut h.rt, Key::Down);
    let first = h.rt.state.rows[0].id.clone();
    assert_eq!(
        focused_row(&h.rt),
        Some(first.clone()),
        "the keyboard enters at the top"
    );
    assert_eq!(selected_rows(&h.rt), [first]);
}

#[test]
fn the_batch_bar_and_grid_rects_are_equal_on_every_frame() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let (first, second) = (rows[0].id.clone(), rows[2].id.clone());
    let ctrl = toggle_click_mods();
    click_with(&mut h.rt, &format!("row-{first}"), Mods::default());
    settle(&mut h.rt, 120);
    let rest = (grid_rect(&h.rt), controls_rect(&h.rt));
    // Select a second row with the pointer, then read both rects on every
    // frame of the swap: the grid keeps its rect while the bar springs in.
    let (x, y) = row_point(&h.rt, &format!("row-{second}"));
    hold(&mut h.rt, ctrl);
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    let mut saw_bar = false;
    for frame in 0..90 {
        h.rt.frame(1.0 / 60.0);
        let now = (grid_rect(&h.rt), controls_rect(&h.rt));
        assert_eq!(
            now, rest,
            "frame {frame}: the table moved when the bar swapped in"
        );
        if h.rt
            .elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("batch-bar") && !e.exiting)
        {
            saw_bar = true;
        }
    }
    hold(&mut h.rt, Mods::default());
    assert!(saw_bar, "the bar did come in");
    assert_eq!(status_text(&h.rt), "2 selected");
    // And back out: one click, read on every frame again.
    let (x, y) = row_point(&h.rt, &format!("row-{first}"));
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    for frame in 0..90 {
        h.rt.frame(1.0 / 60.0);
        let now = (grid_rect(&h.rt), controls_rect(&h.rt));
        assert_eq!(
            now, rest,
            "frame {frame}: the table moved when the bar swapped out"
        );
    }
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.key.as_deref() != Some("batch-bar") || e.exiting),
        "the bar is gone"
    );
}

/// The controls row's rect: the slot that holds the status line or the bar.
fn controls_rect(rt: &Runtime<App>) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("controls") && !e.exiting)
        .expect("the controls row is built")
        .rect
}

/// The Move-to-group verb through the menu: More opens the picker, a choice
/// moves the row, the store holds the new group, and the table shows it.
#[test]
fn move_to_group_moves_that_row() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let amsterdam = rows[0].id.clone();
    assert_eq!(rows[0].group, "work", "Amsterdam starts in work");

    // The row's More menu carries the verb; picking it opens the picker.
    let (x, y) = h.rt.find(&format!("row-{amsterdam}")).unwrap();
    right_click(&mut h.rt, x, y);
    h.click(&format!("row-menu-{amsterdam}-move"));
    settle(&mut h.rt, 120);
    assert!(
        h.rt.elements().iter().any(|e| !e.exiting
            && e.path.contains("move-group-dialog")
            && e.key.as_deref() == Some("move-group-list")),
        "the picker opens"
    );
    assert!(
        h.rt.state.moving.as_deref() == Some(amsterdam.as_str()),
        "the picker moves that row"
    );

    // Choose "personal": the job carries the row and the group's record id,
    // and the picker stays open until the reply.
    let personal =
        h.rt.state
            .groups
            .iter()
            .find(|group| group.name == "personal")
            .expect("the personal record")
            .id
            .clone();
    h.click(&format!("move-group-to-{personal}"));
    let job = h.jobs.try_recv().expect("the choice sends one job");
    let Job::MoveToGroup { id, group } = job else {
        panic!("the choice is a MoveToGroup job");
    };
    assert_eq!(id, amsterdam);
    assert_eq!(group, personal);

    // The reply lands: the table row shows the new group, and the store
    // holds it.
    h.deliver(vec![Job::MoveToGroup { id, group }]);
    let row =
        h.rt.state
            .rows
            .iter()
            .find(|row| row.id == amsterdam)
            .expect("the row");
    assert_eq!(row.group, "personal", "the row moved");
    let Some(Ok(store)) = h.worker.library.as_ref() else {
        panic!("the library is open");
    };
    let held = store
        .get(&amsterdam)
        .expect("the row reads")
        .expect("it is there");
    assert_eq!(held.group, "personal", "the store holds the new group");
    let cell =
        h.rt.elements()
            .into_iter()
            .find(|e| {
                e.role == "gridcell"
                    && e.key.as_deref() == Some("group")
                    && e.path.contains(&format!("row-{amsterdam}"))
            })
            .expect("the Group cell");
    let shown =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "text" && e.path.starts_with(&cell.path))
            .and_then(|e| e.text)
            .expect("the cell shows text");
    assert_eq!(shown, "personal", "the table shows the row's new group");
}

/// Choosing the row's own group changes nothing: no job, no toast, and the
/// picker shows the row's own group as where it is, not a choice.
#[test]
fn moving_to_the_row_s_own_group_changes_nothing() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let london = rows[2].id.clone();
    assert_eq!(rows[2].group, "work");
    let work =
        h.rt.state
            .groups
            .iter()
            .find(|group| group.name == "work")
            .expect("the work record")
            .id
            .clone();

    h.rt.update(|app, _| app.open_move(&london));
    h.frame();
    settle(&mut h.rt, 120);
    // The row's own group is named as where it is, and takes no Move button.
    assert!(
        h.rt.elements().iter().any(|e| !e.exiting
            && e.path.contains("move-group-dialog")
            && e.key.as_deref() == Some("move-group-list")),
        "the picker opens"
    );
    let here = texts_under(&h.rt, "move-group-here").join(" ");
    assert_eq!(here, "here", "the row's own group is marked, not offered");
    assert!(
        h.rt.elements().iter().all(|e| e.key.as_deref()
            != Some(format!("move-group-to-{work}").as_str())
            || e.exiting),
        "the own group takes no Move button"
    );

    // Driving the verb by hand: the store writes nothing, the row stays, and
    // nothing is said.
    h.rt.update(|app, _| app.move_to_group(&work));
    assert!(h.jobs.try_recv().is_err(), "the own group sends no job");
    h.deliver(vec![Job::MoveToGroup {
        id: london.clone(),
        group: work,
    }]);
    let Some(Ok(store)) = h.worker.library.as_ref() else {
        panic!("the library is open");
    };
    let held = store
        .get(&london)
        .expect("the row reads")
        .expect("it is there");
    assert_eq!(held.group, "work", "the row's group never changed");
    assert!(
        h.rt.state.toasts.is_empty(),
        "nothing was said: nothing happened"
    );
}

/// The row menu's Test: the probe runs for that row alone, its verdict
/// lands, and a press while a batch test runs is refused in words and sends
/// nothing.
#[test]
fn right_click_menu_offers_test_and_the_row_tests_alone() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let (london, york) = (rows[2].id.clone(), rows[3].id.clone());

    // A stopped row: the menu offers Test, and the pick sends the row's own
    // job, fenced and alone.
    let (x, y) = h.rt.find(&format!("row-{london}")).unwrap();
    right_click(&mut h.rt, x, y);
    assert!(
        h.rt.elements()
            .iter()
            .any(|e| !e.exiting
                && e.key.as_deref() == Some(format!("row-menu-{london}-test").as_str())),
        "the menu offers Test"
    );
    h.click(&format!("row-menu-{london}-test"));
    let job = h.jobs.try_recv().expect("the pick sends one job");
    let Job::Test { ref id, generation } = job else {
        panic!("the pick is the row's Test job");
    };
    assert_eq!(id, &london, "the probe is the clicked row's alone");
    assert_eq!(
        h.rt.state.fence.get(&london),
        Some(&generation),
        "the reply is fenced by the row's generation"
    );
    assert!(h.jobs.try_recv().is_err(), "no other row was probed");
    assert!(!h.rt.state.testing, "the lone probe owns no batch state");

    // The verdict lands: the health shows for that row, and no other row
    // gained a verdict. The fake engine probes through nothing, so the
    // store-held probe writes a dead verdict with a cause; the status line
    // names the row and its state either way.
    h.deliver(vec![job]);
    let health =
        h.rt.state
            .health
            .get(&london)
            .expect("the verdict landed for the row");
    assert!(
        health.state != manyproxy_core::RowState::Unknown,
        "the probe recorded a verdict: {:?}",
        health.state
    );
    assert!(
        h.rt.state
            .health
            .get(&york)
            .is_none_or(|health| health.state == manyproxy_core::RowState::Unknown),
        "and no other row was probed: york keeps no verdict"
    );
    let notice = match &h.rt.state.notice {
        Some(Notice::Info(text)) | Some(Notice::Error(text)) => text.clone(),
        None => panic!("the status line names the row's result"),
    };
    assert!(
        notice.contains("London gateway"),
        "the status line names the row: {notice}"
    );

    // While a batch test runs, the menu's Test is refused in words and
    // sends nothing: the batch owns the probe state.
    h.rt.update(|app, _| app.testing = true);
    h.frame();
    let (x, y) = h.rt.find(&format!("row-{london}")).unwrap();
    right_click(&mut h.rt, x, y);
    h.click(&format!("row-menu-{london}-test"));
    let notice = match &h.rt.state.notice {
        Some(Notice::Info(text)) => text.clone(),
        Some(Notice::Error(text)) => panic!("the refusal is an info notice: {text}"),
        None => panic!("the refusal is an info notice: no notice"),
    };
    assert_eq!(
        notice, "A health test is already running",
        "the words the contract names"
    );
    assert!(h.jobs.try_recv().is_err(), "and no probe job went out");
}

/// The row menu's Delete: immediate with Undo, the same path the reserve's
/// batch Delete takes for one row.
#[test]
fn right_click_menu_deletes_the_row_with_undo() {
    let mut h = Harness::new(table_library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let london = rows[2].id.clone();
    let port = rows[2].port;

    let (x, y) = h.rt.find(&format!("row-{london}")).unwrap();
    right_click(&mut h.rt, x, y);
    h.click(&format!("row-menu-{london}-delete"));
    assert!(
        h.rt.state.confirm.is_none(),
        "a single-row delete is immediate"
    );
    h.run_jobs();
    assert!(
        h.rt.state.rows.iter().all(|row| row.id != london),
        "the row is gone"
    );
    h.frame();
    h.frame();
    assert!(
        h.rt.state.toasts.undo_held(1),
        "the removed row waits in memory for the toast lifetime"
    );
    assert!(
        h.rt.elements()
            .into_iter()
            .any(|e| !e.exiting && e.role == "button" && e.label.as_deref() == Some("Undo")),
        "and the toast offers Undo"
    );

    // Undo puts the row back, on its own port.
    settle(&mut h.rt, 120);
    let action =
        h.rt.elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.role == "button"
                    && e.label.as_deref() == Some("Undo")
                    && e.path.contains("toast-")
            })
            .expect("the Undo action");
    let (ax, ay) = (
        action.rect[0] + action.rect[2] / 2.0,
        action.rect[1] + action.rect[3] / 2.0,
    );
    h.rt.pointer_down(ax, ay);
    h.rt.pointer_up(ax, ay);
    h.frame();
    h.frame();
    let job = h.jobs.try_recv().expect("Undo reached the worker");
    assert!(
        matches!(job, Job::Restore { batch: 1, .. }),
        "the undo is the row's restore"
    );
    h.deliver(vec![job]);
    h.frame();
    h.frame();
    // Undo re-adds through `add_batch`, so the row returns under a new id,
    // on its own port, as the dialog's delete-with-undo test asserts by name.
    let restored =
        h.rt.state
            .rows
            .iter()
            .find(|row| row.name == "London gateway")
            .expect("undo puts the row back");
    assert_eq!(restored.port, port, "on its own port");
}
