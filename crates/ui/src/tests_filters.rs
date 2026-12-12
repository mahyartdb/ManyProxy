//! R3: the filter row, the scope it counts inside, the no-match surface and
//! the batch bar's completed verbs.

use super::*;
use batch_tests::{click_with, focused_row, selected_rows};
use manyproxy_core::{
    FilterQuery, LatencyBucket, LatencyFacet, LibraryScope, PortPredicate, Secret, StatusFacet,
    Subscription,
};
use rune::Key;

fn row_count(rt: &Runtime<App>) -> usize {
    rt.elements()
        .into_iter()
        .filter(|e| {
            e.role == "row"
                && !e.exiting
                && e.key.as_deref().is_some_and(|key| key.starts_with("row-"))
        })
        .count()
}

fn filter_count(rt: &Runtime<App>) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("filter-count"))
        .and_then(|e| e.text)
        .unwrap_or_default()
}

fn nav_detail(rt: &Runtime<App>, key: &str) -> String {
    let row = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "listitem" && e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("{key} is in the nav"));
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("detail") && e.path.starts_with(&row.path))
        .and_then(|e| e.text)
        .unwrap_or_default()
}

fn type_text(rt: &mut Runtime<App>, text: &str) {
    for ch in text.chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }
}

/// A Ctrl chord as a keyboard sends it on Windows and Linux: Ctrl is the
/// primary modifier, and `cmd` reports it alongside `ctrl`, as `Mods` says.
fn ctrl(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    }
}

fn focus_search(rt: &mut Runtime<App>) {
    // The verb table matches a chord's modifiers as held, so the chord is
    // sent with Ctrl down: a bare `Command('f')` is a key no keyboard sends.
    rt.key(ctrl(Key::Command('f')));
    rt.frame(1.0 / 60.0);
}

/// Fifty rows with distinct names, groups and protocols.
fn fifty() -> Vec<ProxyConfig> {
    (1..=50)
        .map(|i| ProxyConfig {
            id: format!("cfg-{i:02}"),
            name: format!("Configuration {i:02}"),
            protocol: if i % 2 == 0 { "vless" } else { "shadowsocks" }.to_owned(),
            params: Secret::default(),
            group: if i % 3 == 0 { "work" } else { "personal" }.to_owned(),
            enabled: true,
            bind_ip: "127.0.0.1".to_owned(),
            port: 12000 + i as u16,
            subscription_id: None,
            identity_key: None,
            preset_id: None,
        })
        .collect()
}

fn seeded(rows: Vec<ProxyConfig>) -> Harness {
    let mut h = Harness::new(Store::open_in_memory().expect("in-memory store opens"));
    h.rt.update(|app, _| seed(app, rows));
    h.rt.frame(1.0 / 60.0);
    h
}

#[test]
fn filter_row_renders_search_status_protocol_filter_count_clear() {
    let mut h = Harness::new(library());
    h.load();
    for key in [
        "filter-search",
        "filter-status",
        "filter-protocol",
        "filter-menu",
        "filter-count",
        "filter-clear",
    ] {
        assert!(
            h.rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some(key)),
            "{key} is in the filter row"
        );
    }
    assert_eq!(filter_count(&h.rt), "4 of 4");
}

#[test]
fn w1_search_never_matches_credentials() {
    let mut row = ProxyConfig {
        id: "1".to_owned(),
        name: "Alpha".to_owned(),
        protocol: "vless".to_owned(),
        params: Secret::new(
            r#"{"server":"edge.example.net","password":"hunter2","uuid":"secret-token"}"#,
        ),
        group: "work".to_owned(),
        enabled: true,
        bind_ip: "127.0.0.1".to_owned(),
        port: 10801,
        subscription_id: None,
        identity_key: None,
        preset_id: None,
    };
    row.name = "Alpha".to_owned();
    let mut h = seeded(vec![row]);
    focus_search(&mut h.rt);
    type_text(&mut h.rt, "hunter2");
    assert_eq!(
        h.rt.state.visible.len(),
        0,
        "the secret's bytes never match a row"
    );
    assert_eq!(row_count(&h.rt), 0);
    assert_eq!(filter_count(&h.rt), "0 of 1");

    // A documented field still matches.
    h.rt.update(|app, _| app.clear_filters());
    focus_search(&mut h.rt);
    type_text(&mut h.rt, "edge.example.net");
    assert_eq!(
        h.rt.state.visible.len(),
        1,
        "the server is a documented field"
    );
}

#[test]
fn w1_library_fifty_rows_paint_and_filter() {
    let mut h = seeded(fifty());
    assert!(row_count(&h.rt) > 0, "rows paint");
    assert_eq!(filter_count(&h.rt), "50 of 50");
    assert_eq!(h.rt.state.visible.len(), 50);

    focus_search(&mut h.rt);
    type_text(&mut h.rt, "Configuration 07");
    assert_eq!(row_count(&h.rt), 1, "the search narrows the painted rows");
    assert_eq!(filter_count(&h.rt), "1 of 50");
    assert_eq!(
        h.rt.state.visible,
        ["cfg-07".to_owned()],
        "the one visible row is the searched one"
    );
}

#[test]
fn nav_counts_are_scope_totals_and_ignore_the_filter() {
    let mut h = Harness::new(library());
    h.load();
    assert_eq!(nav_detail(&h.rt, "nav-all"), "4");
    let groups = h.rt.state.groups.clone();
    let work = groups.iter().position(|(name, _)| name == "work").unwrap();
    let personal = groups
        .iter()
        .position(|(name, _)| name == "personal")
        .unwrap();
    assert_eq!(
        nav_detail(&h.rt, &format!("nav-group-{work}")),
        "2",
        "work's count is its scope total"
    );
    assert_eq!(nav_detail(&h.rt, &format!("nav-group-{personal}")), "2");

    h.rt.update(|app, _| {
        app.query.set_search("Alpha");
        app.search_edit.text = "Alpha".to_owned();
        app.sync();
    });
    h.frame();
    assert_eq!(filter_count(&h.rt), "1 of 4");
    assert_eq!(
        nav_detail(&h.rt, "nav-all"),
        "4",
        "the nav count does not move with a search"
    );
    assert_eq!(nav_detail(&h.rt, &format!("nav-group-{work}")), "2");
}

#[test]
fn switching_scope_clears_the_selection() {
    let mut h = Harness::new(library());
    h.load();
    let rows = h.rt.state.rows.clone();
    click_with(&mut h.rt, &format!("row-{}", rows[0].id), Mods::default());
    click_with(
        &mut h.rt,
        &format!("row-{}", rows[1].id),
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(selected_rows(&h.rt).len(), 2);
    let groups = h.rt.state.groups.clone();
    let work = groups.iter().position(|(name, _)| name == "work").unwrap();
    h.click(&format!("nav-group-{work}"));
    assert_eq!(
        selected_rows(&h.rt),
        Vec::<String>::new(),
        "a scope change clears the set"
    );
    assert_eq!(status_text(&h.rt), "No configuration selected");
    assert!(h.rt.state.batch.is_none());
}

#[test]
fn scope_change_clears_selection_anchor_and_focus() {
    let mut h = Harness::new(library());
    h.load();
    let rows = h.rt.state.rows.clone();
    click_with(&mut h.rt, &format!("row-{}", rows[0].id), Mods::default());
    assert!(focused_row(&h.rt).is_some());
    let groups = h.rt.state.groups.clone();
    let work = groups.iter().position(|(name, _)| name == "work").unwrap();
    h.click(&format!("nav-group-{work}"));
    assert_eq!(selected_rows(&h.rt), Vec::<String>::new());
    assert_eq!(h.rt.state.focus(), None, "the focus clears too");
    assert!(focused_row(&h.rt).is_none(), "and the tree agrees");
}

#[test]
fn scope_change_keeps_search_status_and_protocol() {
    let mut h = seeded(fifty());
    h.rt.update(|app, _| {
        app.query.set_search("Configuration");
        app.search_edit.text = "Configuration".to_owned();
        app.query.statuses.insert(StatusFacet::Running);
        app.query.protocols.insert("vless".to_owned());
        app.sync();
    });
    let groups = h.rt.state.groups.clone();
    let work = groups.iter().position(|(name, _)| name == "work").unwrap();
    h.click(&format!("nav-group-{work}"));
    let query = &h.rt.state.query;
    assert_eq!(query.search, "Configuration", "the search survives");
    assert!(query.statuses.contains(&StatusFacet::Running));
    assert!(query.protocols.contains("vless"));
    assert_eq!(h.rt.state.scope, LibraryScope::Group("work".to_owned()));
}

#[test]
fn filter_row_counts_inside_the_scope() {
    let mut h = seeded(fifty());
    let groups = h.rt.state.groups.clone();
    let work = groups.iter().position(|(name, _)| name == "work").unwrap();
    h.click(&format!("nav-group-{work}"));
    assert_eq!(filter_count(&h.rt), "16 of 16", "M is the group's total");
    h.rt.update(|app, _| {
        app.query.set_search("Configuration 0");
        app.search_edit.text = "Configuration 0".to_owned();
        app.sync();
    });
    h.frame();
    assert_eq!(filter_count(&h.rt), "3 of 16");
}

#[test]
fn n_of_m_is_the_true_count() {
    let mut h = seeded(fifty());
    assert_eq!(filter_count(&h.rt), "50 of 50");
    h.rt.update(|app, _| {
        app.query.set_search("Configuration 1");
        app.search_edit.text = "Configuration 1".to_owned();
        app.sync();
    });
    h.frame();
    assert_eq!(filter_count(&h.rt), "10 of 50");
    h.rt.update(|app, _| app.toggle_status(StatusFacet::Running));
    h.frame();
    assert_eq!(filter_count(&h.rt), "0 of 50", "no row is running");
    h.rt.update(|app, _| app.toggle_status(StatusFacet::Running));
    h.frame();
    let groups = h.rt.state.groups.clone();
    let work = groups.iter().position(|(name, _)| name == "work").unwrap();
    h.click(&format!("nav-group-{work}"));
    assert_eq!(
        filter_count(&h.rt),
        "3 of 16",
        "the count is inside the scope"
    );
}

#[test]
fn no_match_is_a_different_surface_from_empty() {
    let mut empty = Harness::new(Store::open_in_memory().expect("store opens"));
    empty.load();
    assert!(
        empty
            .rt
            .elements()
            .iter()
            .all(|e| e.key.as_deref() != Some("no-match")),
        "an empty library is not a no-match"
    );

    let mut h = Harness::new(library());
    h.load();
    h.rt.update(|app, _| {
        app.query.set_search("nothing matches");
        app.search_edit.text = "nothing matches".to_owned();
        app.sync();
    });
    h.frame();
    assert!(
        h.rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("no-match")),
        "the no-match surface is up"
    );
    let title =
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("no-match-title"))
            .and_then(|e| e.text)
            .unwrap_or_default();
    assert_eq!(title, "No configs match");
    h.click("no-match-clear");
    settle(&mut h.rt, 120);
    assert_eq!(row_count(&h.rt), 4, "Clear filters brings the rows back");
    assert!(h
        .rt
        .elements()
        .iter()
        .all(|e| e.key.as_deref() != Some("no-match") || e.exiting));
}

#[test]
fn a_status_facet_filters_by_phase() {
    let mut h = Harness::new(library());
    h.load();
    let rows = h.rt.state.rows.clone();
    let running = [rows[0].id.clone(), rows[2].id.clone()];
    h.rt.update(|app, _| app.running = running.iter().cloned().collect());
    h.rt.frame(1.0 / 60.0);

    h.click("filter-status");
    h.click("status-running");
    assert_eq!(h.rt.state.visible.len(), 2, "only the running rows remain");
    assert_eq!(filter_count(&h.rt), "2 of 4");
    assert!(h.rt.state.query.statuses.contains(&StatusFacet::Running));

    h.click("status-running");
    assert_eq!(
        h.rt.state.visible.len(),
        4,
        "a second press removes the facet"
    );
}

#[test]
fn clear_empties_every_facet_and_leaves_the_scope() {
    let mut h = seeded(fifty());
    let groups = h.rt.state.groups.clone();
    let work = groups.iter().position(|(name, _)| name == "work").unwrap();
    h.click(&format!("nav-group-{work}"));
    h.rt.update(|app, _| {
        app.query = FilterQuery::default();
        app.query.set_search("Configuration");
        app.query.statuses.insert(StatusFacet::Running);
        app.query.protocols.insert("vless".to_owned());
        app.query.binds.insert("127.0.0.1".to_owned());
        app.query.latency = LatencyFacet {
            bucket: LatencyBucket::Ms100,
            include_unprobed: true,
        };
        app.query.port = Some(PortPredicate {
            lo: 12001,
            hi: 12001,
        });
        app.group_filter.insert("work".to_owned());
        app.search_edit.text = "Configuration".to_owned();
        app.sync();
    });
    h.click("filter-clear");
    assert_eq!(h.rt.state.query, FilterQuery::default());
    assert!(h.rt.state.group_filter.is_empty());
    assert!(h.rt.state.search_edit.text.is_empty());
    assert_eq!(
        h.rt.state.scope,
        LibraryScope::Group("work".to_owned()),
        "Clear leaves the scope"
    );
    assert_eq!(filter_count(&h.rt), "16 of 16");
}

#[test]
fn filter_button_counts_the_long_tail() {
    let mut h = seeded(fifty());
    assert_eq!(
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("filter-menu"))
            .and_then(|e| e.label)
            .unwrap_or_default(),
        "Filter"
    );
    h.rt.update(|app, _| {
        app.toggle_bind("127.0.0.1".to_owned());
        app.set_latency(LatencyBucket::Ms300);
        app.set_port(12001);
        app.toggle_group_filter("work".to_owned());
    });
    h.frame();
    let label =
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("filter-menu"))
            .and_then(|e| e.label)
            .unwrap_or_default();
    assert_eq!(label, "Filter 4", "bind, latency, port and group");
}

#[test]
fn status_and_protocol_buttons_show_active_values() {
    let mut h = seeded(fifty());
    h.rt.update(|app, _| {
        app.toggle_status(StatusFacet::Stopped);
        app.toggle_protocol("vless".to_owned());
    });
    h.frame();
    let label = |key: &str| {
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .and_then(|e| e.label)
            .unwrap_or_default()
    };
    assert_eq!(label("filter-status"), "Stopped");
    assert_eq!(label("filter-protocol"), "Protocol: vless");
}

#[test]
fn batch_bar_restores_filter_values() {
    let mut h = seeded(fifty());
    h.rt.update(|app, _| {
        app.query.set_search("Configuration");
        app.search_edit.text = "Configuration".to_owned();
        app.sync();
    });
    h.frame();
    let query = h.rt.state.query.clone();
    let first = h.rt.state.visible[0].clone();
    let second = h.rt.state.visible[1].clone();
    click_with(&mut h.rt, &format!("row-{first}"), Mods::default());
    click_with(
        &mut h.rt,
        &format!("row-{second}"),
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    assert!(
        h.rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("batch-bar")),
        "the batch bar took the slot"
    );
    h.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    h.rt.frame(1.0 / 60.0);
    assert_eq!(h.rt.state.query, query, "the filter values survived");
    assert_eq!(filter_count(&h.rt), "50 of 50");
    assert!(h
        .rt
        .elements()
        .iter()
        .any(|e| e.key.as_deref() == Some("filter-search")));
}

#[test]
fn the_batch_bar_reports_the_failure_list() {
    let mut h = Harness::new(library_at(11201));
    h.load();
    let (alpha, gamma, delta) = (h.row("Alpha").id, h.row("Gamma").id, h.row("Delta").id);
    click_with(&mut h.rt, &format!("row-{gamma}"), Mods::default());
    click_with(
        &mut h.rt,
        &format!("row-{alpha}"),
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    click_with(
        &mut h.rt,
        &format!("row-{delta}"),
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    settle(&mut h.rt, 120);
    h.click("batch-start");
    h.run_jobs();
    let status = status_text(&h.rt);
    assert!(status.contains("Started 2 of 3"), "{status}");
    assert!(status.contains("1 failed"), "{status}");
    assert!(status.contains("Delta"), "{status}");
    assert!(
        h.rt.state
            .batch
            .as_ref()
            .is_some_and(|batch| batch.failed == ["Delta".to_owned()]),
        "the failure list names the refused row"
    );
}

#[test]
fn source_strip_shows_freshness_counts_quota_and_traffic() {
    let mut h = seeded(fifty());
    h.rt.update(|app, _| {
        app.subscriptions = vec![subscription("a", "Feed A", "work")];
        app.rows[0].subscription_id = Some("a".to_owned());
        app.rows[1].subscription_id = Some("a".to_owned());
        app.traffic.insert(app.rows[0].id.clone(), (1024, 2048));
        app.traffic.insert(app.rows[1].id.clone(), (1024, 2048));
        app.sync();
    });
    h.frame();
    h.click("nav-source-0");
    let text = |key: &str| {
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .and_then(|e| e.text)
            .unwrap_or_default()
    };
    assert!(text("source-freshness").contains("Feed A"));
    let counts = text("source-counts");
    assert!(counts.contains("2 configs"), "{counts}");
    assert!(counts.contains("1.0 KB / 2.0 KB"), "{counts}");
    assert!(text("source-traffic").contains("4.0 KB"));
    for key in ["source-refresh", "source-manage"] {
        assert!(
            h.rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some(key)),
            "{key} is in the strip"
        );
    }
}

#[test]
fn nav_source_refresh_refreshes_that_source_only() {
    let mut h = seeded(fifty());
    let subs = vec![
        subscription("a", "Feed A", "work"),
        subscription("b", "Feed B", "personal"),
    ];
    h.rt.update(|app, _| {
        app.subscriptions = subs;
        app.rows[0].subscription_id = Some("a".to_owned());
        app.rows[1].subscription_id = Some("b".to_owned());
        app.sync();
    });
    h.frame();
    h.click("nav-source-0");
    h.click("source-refresh");
    let job = h.jobs.try_recv().expect("Refresh sent one job");
    match job {
        Job::RefreshSources { ids } => assert_eq!(ids, ["a".to_owned()]),
        _ => panic!("Refresh sent another job"),
    }
    assert!(h.jobs.try_recv().is_err(), "and no second source");
}

#[test]
fn update_current_scope_refreshes_the_scoped_source_or_group() {
    let mut h = seeded(fifty());
    let subs = vec![
        subscription("a", "Feed A", "work"),
        subscription("b", "Feed B", "personal"),
        subscription("c", "Feed C", "work"),
    ];
    h.rt.update(|app, _| {
        app.subscriptions = subs;
        app.sync();
    });
    h.rt.update(|app, _| app.set_scope(LibraryScope::Group("work".to_owned())));
    // Ctrl+R is the verb table's `Refresh the scope`; the chord is sent with
    // its modifier held, as the table matches chords.
    h.rt.key(ctrl(Key::Command('r')));
    h.rt.frame(1.0 / 60.0);
    let job = h.jobs.try_recv().expect("Ctrl+R sent a refresh");
    match job {
        Job::RefreshSources { ids } => {
            assert_eq!(ids, ["a".to_owned(), "c".to_owned()], "only the group")
        }
        _ => panic!("Ctrl+R sent another job"),
    }

    h.rt.update(|app, _| app.set_scope(LibraryScope::Source("b".to_owned())));
    h.rt.update(|app, _| app.refresh_scope());
    let job = h.jobs.try_recv().expect("the source scope refreshes");
    match job {
        Job::RefreshSources { ids } => assert_eq!(ids, ["b".to_owned()]),
        _ => panic!("the source scope sent another job"),
    }
}

#[test]
fn delete_confirms_naming_the_count_and_the_rows() {
    let mut h = Harness::new(library_at(11301));
    h.load();
    let (alpha, gamma) = (h.row("Alpha"), h.row("Gamma"));
    click_with(&mut h.rt, &format!("row-{}", alpha.id), Mods::default());
    click_with(
        &mut h.rt,
        &format!("row-{}", gamma.id),
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    settle(&mut h.rt, 120);
    h.click("batch-delete");
    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .expect("the delete confirm is open");
    let description = dialog.description.unwrap_or_default();
    assert!(description.contains("2 configs"), "{description}");
    assert!(description.contains("Alpha"), "{description}");
    assert!(description.contains("Gamma"), "{description}");
    h.click("delete-confirm-cancel");
    assert!(h.rt.state.confirm.is_none());
    assert_eq!(h.rt.state.rows.len(), 4, "Cancel removes none");
    assert!(h.jobs.try_recv().is_err(), "and sends no delete");

    h.click("batch-delete");
    h.click("delete-confirm-delete");
    h.run_jobs();
    assert_eq!(h.rt.state.rows.len(), 2, "the two rows are gone");
    assert_eq!(
        selected_rows(&h.rt),
        Vec::<String>::new(),
        "deleting the selected rows clears the set"
    );
    let status = status_text(&h.rt);
    assert!(status.contains("Deleted 2"), "{status}");
    assert!(status.contains("Alpha"), "{status}");
    assert!(status.contains("Gamma"), "{status}");
}

fn subscription(id: &str, label: &str, group: &str) -> Subscription {
    Subscription {
        id: id.to_owned(),
        label: label.to_owned(),
        url: Secret::default(),
        group: group.to_owned(),
        auto_refresh: false,
        last_refresh_at: Some(1_000),
        last_error: None,
        failures: Vec::new(),
        interval_secs: 86_400,
        quota_used: Some(1024),
        quota_total: Some(2048),
        quota_expire: None,
    }
}
