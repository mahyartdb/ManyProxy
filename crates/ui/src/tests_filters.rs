//! R3: the filter row, the scope it counts inside, the no-match surface and
//! the batch bar's completed verbs.

use super::*;
use batch_tests::{click_with, focused_row, press, selected_rows};
use dialog_tests::built;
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
    ] {
        assert!(built(&h.rt, key), "{key} is in the chrome");
    }
    assert!(
        !built(&h.rt, "filter-clear"),
        "Clear stays hidden while no filter is active"
    );
    assert!(
        !built(&h.rt, "status-line"),
        "no redundant empty-selection status at rest"
    );
    // Unfiltered `4 of 4` carried no information, so the band stays quiet
    // until a filter or search is active.
    assert!(
        !built(&h.rt, "filter-count"),
        "the band omits the count while unfiltered"
    );

    h.click("filter-status");
    h.click("status-running");
    assert!(
        built(&h.rt, "filter-clear"),
        "Clear appears once a filter is active"
    );
    assert!(
        built(&h.rt, "filter-count"),
        "and the band shows the filtered count"
    );
}

/// New: the band's count says something only while a filter or a search
/// narrows the view. An unfiltered `N of N` carried no information, so it
/// is not built; a filter that happens to match every row still shows it.
#[test]
fn the_count_shows_only_while_a_filter_narrows_the_view() {
    let mut h = Harness::new(library());
    h.load();
    assert!(
        !built(&h.rt, "filter-count"),
        "an unfiltered band shows no count"
    );

    h.click("filter-status");
    h.click("status-running");
    assert!(
        built(&h.rt, "filter-count"),
        "an active filter shows the count"
    );
    assert_eq!(
        filter_count(&h.rt),
        "0 of 4",
        "and it is the true count under the filter"
    );

    // A facet every row satisfies still narrows: the count stays.
    h.rt.update(|app, _| {
        app.clear_filters();
        app.query.set_search("a");
        app.search_edit.text = "a".to_owned();
        app.sync();
    });
    h.frame();
    let shown = h.rt.state.visible.len();
    let total = h.rt.state.scope_total();
    assert_eq!(filter_count(&h.rt), format!("{shown} of {total}"));

    h.click("filter-clear");
    settle(&mut h.rt, 120);
    assert!(
        !built(&h.rt, "filter-count"),
        "and clearing the filter takes the count away"
    );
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
    assert!(
        !built(&h.rt, "filter-count"),
        "unfiltered, the band shows no count: an N of N says nothing"
    );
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
    assert!(
        !built(&h.rt, "status-line"),
        "no selection status once selection clears"
    );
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
    assert!(
        !built(&h.rt, "filter-count"),
        "a scope alone is not a filter: M is the group's total, unsaid"
    );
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
    assert!(!built(&h.rt, "filter-count"), "quiet while unfiltered");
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
    h.frame();
    assert!(
        built(&h.rt, "filter-clear"),
        "Clear appears while filters are active"
    );
    h.click("filter-clear");
    assert_eq!(h.rt.state.query, FilterQuery::default());
    assert!(h.rt.state.group_filter.is_empty());
    assert!(h.rt.state.search_edit.text.is_empty());
    assert_eq!(
        h.rt.state.scope,
        LibraryScope::Group("work".to_owned()),
        "Clear leaves the scope"
    );
    assert!(
        !built(&h.rt, "filter-count"),
        "and takes the count away with the filter"
    );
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
    // The quota moved to its own Progress bar: its header label carries the
    // numbers, as the kit's Progress renders them.
    let quota_label =
        h.rt.elements()
            .into_iter()
            .filter(|e| e.key.as_deref() == Some("label") && e.path.contains("/source-quota/"))
            .filter_map(|e| e.text)
            .collect::<Vec<_>>();
    assert!(
        quota_label.iter().any(|t| t.contains("1.0 KB / 2.0 KB")),
        "the quota bar labels used / total: {quota_label:?}"
    );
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

/// A long set is named by its count alone: at four rows the delete confirm
/// says how many and lists nobody, and the same dialog still names both rows
/// of a pair.
#[test]
fn a_bulk_delete_confirm_names_at_most_three() {
    let mut h = Harness::new(library());
    h.load();
    let rows: Vec<String> = ["Alpha", "Beta", "Gamma", "Delta"]
        .iter()
        .map(|name| h.row(name).id)
        .collect();
    click_with(&mut h.rt, &format!("row-{}", rows[0]), Mods::default());
    for id in &rows[1..] {
        click_with(
            &mut h.rt,
            &format!("row-{id}"),
            Mods {
                ctrl: true,
                cmd: true,
                ..Mods::default()
            },
        );
        settle(&mut h.rt, 120);
    }
    h.click("batch-delete");
    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .expect("the delete confirm is open");
    let description = dialog.description.unwrap_or_default();
    assert!(description.contains("4 configs"), "{description}");
    for name in ["Alpha", "Beta", "Gamma", "Delta"] {
        assert!(
            !description.contains(name),
            "a four-row set lists no name, not {name}: {description}"
        );
    }
    h.click("delete-confirm-cancel");
    assert!(h.rt.state.confirm.is_none(), "Cancel removes none");
    assert_eq!(h.rt.state.rows.len(), 4, "Cancel removes none");

    // Two rows: both named, as the short-set contract holds.
    let (alpha, gamma) = (rows[0].clone(), rows[2].clone());
    click_with(&mut h.rt, &format!("row-{alpha}"), Mods::default());
    click_with(
        &mut h.rt,
        &format!("row-{gamma}"),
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
}

/// One row's latency as core's facet reads it: the UI has no latency mirror
/// yet (`App::visible_ids` feeds the query an empty map), so the facet's
/// inclusivity is asserted on the query's own evaluator against the exact
/// bucket boundaries, and the menu is asserted to reach it.
#[test]
fn t05_latency_facet_filters_inclusively_and_composes() {
    for (bucket, edge) in [
        (LatencyBucket::Ms100, 100),
        (LatencyBucket::Ms300, 300),
        (LatencyBucket::Ms1000, 1000),
    ] {
        let facet = LatencyFacet {
            bucket,
            include_unprobed: true,
        };
        assert!(facet.matches(Some(edge)), "{edge} ms is inside {bucket:?}");
        assert!(
            !facet.matches(Some(edge + 1)),
            "{} ms is outside {bucket:?}",
            edge + 1
        );
    }

    // The menu drives the same facet into the app's query.
    let mut h = seeded(fifty());
    h.click("filter-menu");
    h.click("latency-1000");
    assert_eq!(
        h.rt.state.query.latency,
        LatencyFacet {
            bucket: LatencyBucket::Ms1000,
            include_unprobed: true,
        },
        "the menu sets the bucket and leaves unprobed rows in"
    );
    assert!(
        h.rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("latency-1000")
                && a11y_state(&h.rt, "latency-1000", "checked")),
        "the menu marks the chosen bucket checked"
    );
    assert!(
        !a11y_state(&h.rt, "latency-300", "checked"),
        "and only that bucket"
    );
    assert_eq!(
        filter_count(&h.rt),
        "50 of 50",
        "no row is probed, and unprobed rows stay while the toggle is on"
    );

    // It composes with a port facet from the same menu: AND across sets.
    h.click("port-12007");
    assert_eq!(
        h.rt.state.query.port,
        Some(PortPredicate {
            lo: 12007,
            hi: 12007
        })
    );
    assert_eq!(h.rt.state.visible, ["cfg-07".to_owned()]);
    assert_eq!(filter_count(&h.rt), "1 of 50");
    assert_eq!(
        h.rt.state.query.latency.bucket,
        LatencyBucket::Ms1000,
        "the port item left the latency facet alone"
    );

    // Any releases only the latency dimension; the port facet stays.
    h.click("latency-any");
    assert_eq!(
        h.rt.state.query.latency,
        LatencyFacet::default(),
        "Any is the default facet, so it reads as no latency filter"
    );
    assert_eq!(
        h.rt.state.query.port,
        Some(PortPredicate {
            lo: 12007,
            hi: 12007
        }),
        "the port facet stayed"
    );
    assert_eq!(filter_count(&h.rt), "1 of 50");
}

/// The old debounce is gone by code: `on_change` applies the query on every
/// keystroke (`filters.rs` `search_changed`), so a fast burst lands the final
/// text's result without waiting for a timer.
#[test]
fn search_applies_on_every_change_and_a_burst_lands_once() {
    let mut h = seeded(fifty());
    focus_search(&mut h.rt);
    // A burst sent with no frame between its keys, as a fast typist or a
    // paste-like run of events arrives: nothing may wait for a timer.
    for ch in "Configuration 3".chars() {
        h.rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::default(),
        });
    }
    h.rt.frame(1.0 / 60.0);
    assert_eq!(
        h.rt.state.query.search, "Configuration 3",
        "the query is the final text, not the first key's"
    );
    // 03 and 30..39: the whole set, narrowed on the frame the burst landed.
    let expected: Vec<String> = (1..=50)
        .filter(|i| format!("Configuration {i:02}").contains("Configuration 3"))
        .map(|i| format!("cfg-{i:02}"))
        .collect();
    assert_eq!(
        h.rt.state.visible, expected,
        "visible is the final text's set"
    );
    assert_eq!(
        row_count(&h.rt),
        expected.len(),
        "the tree narrowed with it"
    );
    assert_eq!(filter_count(&h.rt), format!("{} of 50", expected.len()));

    // One more key applies at once too: 33 alone.
    let commits = h.rt.stats.commits;
    h.rt.key(KeyEvent {
        key: Key::Text("3".to_string()),
        mods: Mods::default(),
    });
    h.rt.frame(1.0 / 60.0);
    assert_eq!(h.rt.state.query.search, "Configuration 33");
    assert_eq!(h.rt.state.visible, ["cfg-33".to_owned()]);
    assert!(
        h.rt.stats.commits > commits,
        "the frame painted the new set"
    );
    assert_eq!(row_count(&h.rt), 1);
    assert_eq!(filter_count(&h.rt), "1 of 50");
}

/// Return submits the field (`on_submit`) and the field's Clear button
/// empties it, both without the debounce the old suite waited on.
#[test]
fn enter_and_clear_apply_immediately() {
    let mut h = seeded(fifty());
    focus_search(&mut h.rt);
    type_text(&mut h.rt, "Configuration 07");
    assert_eq!(h.rt.state.visible.len(), 1);

    // Clear the query back to empty on the field itself, then submit Enter.
    for _ in 0..16 {
        h.rt.key(KeyEvent {
            key: Key::Backspace,
            mods: Mods::default(),
        });
        h.rt.frame(1.0 / 60.0);
    }
    assert!(h.rt.state.search_edit.text.is_empty());
    assert_eq!(h.rt.state.visible.len(), 50, "backspace applied as it went");

    type_text(&mut h.rt, "Configuration 08");
    h.rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    h.rt.frame(1.0 / 60.0);
    assert_eq!(
        h.rt.state.query.search, "Configuration 08",
        "Enter applied the field's text"
    );
    assert_eq!(h.rt.state.visible, ["cfg-08".to_owned()]);

    // The field's own Clear button empties the search at once. The kit keys
    // it `action` inside the field's box.
    let clear =
        h.rt.elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("action")
                    && e.label.as_deref() == Some("Clear")
                    && e.path.contains("filter-search")
            })
            .expect("the search field carries a Clear button");
    let (x, y) = (
        clear.rect[0] + clear.rect[2] * 0.5,
        clear.rect[1] + clear.rect[3] * 0.5,
    );
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert!(
        h.rt.state.search_edit.text.is_empty(),
        "the Clear button emptied the field"
    );
    assert_eq!(h.rt.state.query.search, "", "and the query with it");
    assert_eq!(h.rt.state.visible.len(), 50, "the rows came back");
}

#[test]
fn t77_sort_composes_with_facets_and_port_filter() {
    let row = |id: &str, name: &str, protocol: &str, port: u16| ProxyConfig {
        id: id.to_owned(),
        name: name.to_owned(),
        protocol: protocol.to_owned(),
        params: Secret::default(),
        group: "work".to_owned(),
        enabled: true,
        bind_ip: "127.0.0.1".to_owned(),
        port,
        subscription_id: None,
        identity_key: None,
        preset_id: None,
    };
    // Out of name order, spanning both sides of the port range and two protocols.
    let mut h = seeded(vec![
        row("1", "Zulu", "vless", 1085),
        row("2", "Alpha", "vless", 1080),
        row("3", "Mike", "vless", 1099),
        row("4", "Bravo", "vless", 1100),
        row("5", "Charlie", "shadowsocks", 1090),
        row("6", "Delta", "vless", 1079),
    ]);
    let (x, y) = header_centre(&h.rt, "name");
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    h.click("filter-protocol");
    h.click("protocol-vless");
    h.rt.update(|app, _| {
        app.query.set_search("port=1080:1099");
        app.search_edit.text = "port=1080:1099".to_owned();
        app.sync();
    });
    h.frame();

    let query = &h.rt.state.query;
    assert_eq!(query.port, Some(PortPredicate { lo: 1080, hi: 1099 }));
    assert!(query.protocols.contains("vless"));
    // 2 Alpha 1080, 3 Mike 1099 and 1 Zulu 1085 pass all three; 4 sits above
    // the port ceiling, 6 below its floor, and 5 is shadowsocks. Name
    // ascending over those is Alpha, Mike, Zulu.
    assert_eq!(
        h.rt.state.visible,
        ["2".to_owned(), "3".to_owned(), "1".to_owned()],
        "narrowed by protocol and port range, and still sorted ascending by Name"
    );
    assert_eq!(filter_count(&h.rt), "3 of 6");
    assert_eq!(row_count(&h.rt), 3, "the tree shows only the composed set");
    let visible_names: Vec<String> =
        h.rt.state
            .visible
            .iter()
            .map(|id| {
                h.rt.state
                    .rows
                    .iter()
                    .find(|row| &row.id == id)
                    .unwrap()
                    .name
                    .clone()
            })
            .collect();
    assert_eq!(visible_names, ["Alpha", "Mike", "Zulu"]);

    // Each cut is real: without the port token the vless set is larger and
    // still sorted, and the store order (Zulu first) never leaks through.
    h.rt.update(|app, _| {
        app.query.set_search("");
        app.search_edit.text = String::new();
        app.sync();
    });
    h.frame();
    assert_eq!(
        h.rt.state.sorted,
        [
            "2".to_owned(),
            "4".to_owned(),
            "5".to_owned(),
            "6".to_owned(),
            "3".to_owned(),
            "1".to_owned()
        ],
        "all six rows remain sorted ascending by Name (Alpha, Bravo, Charlie, Delta, Mike, Zulu)"
    );
    assert_eq!(
        h.rt.state.visible,
        [
            "2".to_owned(),
            "4".to_owned(),
            "6".to_owned(),
            "3".to_owned(),
            "1".to_owned()
        ],
        "vless alone: Alpha, Bravo, Delta, Mike, Zulu in name order"
    );
    assert_eq!(h.rt.state.table.sort().map(|(c, _)| c), Some("name"));
}

#[test]
fn thousand_rows_render_filter_and_scroll() {
    // 1,000 rows with 20 sitting inside port=1080:1099 (every 50th row) and
    // the rest outside it, so both search and the port-range filter have real
    // non-empty hits at scale.
    let rows: Vec<ProxyConfig> = (1..=1000)
        .map(|i| ProxyConfig {
            id: format!("cfg-{i:04}"),
            name: format!("Configuration {i:04}"),
            protocol: if i % 2 == 0 { "vless" } else { "shadowsocks" }.to_owned(),
            params: Secret::default(),
            group: if i % 3 == 0 { "work" } else { "personal" }.to_owned(),
            enabled: true,
            bind_ip: "127.0.0.1".to_owned(),
            port: if i % 50 == 0 {
                1080 + (i / 50 - 1) as u16
            } else {
                20000 + i as u16
            },
            subscription_id: None,
            identity_key: None,
            preset_id: None,
        })
        .collect();
    let started = std::time::Instant::now();
    let mut h = seeded(rows);
    h.frame();
    assert!(!built(&h.rt, "filter-count"), "quiet while unfiltered");
    assert!(row_count(&h.rt) > 0, "the virtual table mounted rows");
    assert!(
        row_count(&h.rt) < 100,
        "virtualisation keeps the mount well under the whole library"
    );

    focus_search(&mut h.rt);
    type_text(&mut h.rt, "Configuration 0999");
    assert_eq!(h.rt.state.visible, ["cfg-0999".to_owned()]);
    assert_eq!(filter_count(&h.rt), "1 of 1000");
    assert_eq!(row_count(&h.rt), 1);

    // Filter to port=1080:1099 through the search field: the 20 multiples of
    // 50 (cfg-0050, cfg-0100, ..., cfg-1000) match at scale and fast.
    h.click("filter-clear");
    focus_search(&mut h.rt);
    type_text(&mut h.rt, "port=1080:1099");
    assert_eq!(
        h.rt.state.query.port,
        Some(PortPredicate { lo: 1080, hi: 1099 })
    );
    assert_eq!(
        h.rt.state.visible.len(),
        20,
        "20 rows fall inside 1080:1099"
    );
    assert_eq!(filter_count(&h.rt), "20 of 1000");
    assert!(h.rt.state.visible.first().map(String::as_str) == Some("cfg-0050"));
    assert!(h.rt.state.visible.last().map(String::as_str) == Some("cfg-1000"));
    let elapsed = started.elapsed();
    // The budget guards against an accidental quadratic path, not against
    // runner speed: the work takes ~1-2 s locally and the assertion is not
    // what makes it pass. The arm64 Windows image is the slowest in the
    // matrix by measurement (workspace on C:, Defender real-time on, no D:),
    // and one run there measured 10.99 s against this 10 s budget while x64
    // passed with room to spare, so the budget follows the runner's speed
    // class rather than one number.
    let budget = if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        20
    } else {
        10
    };
    assert!(
        elapsed.as_secs() < budget,
        "seed, paint and two queries over 1,000 rows ran in {elapsed:?} (budget {budget}s)"
    );

    // Clear back to all 1,000 rows, scroll the table to the bottom, and move
    // the keyboard cursor to the last row with End (kit NavPolicy::list has
    // home_end enabled).
    h.click("filter-clear");
    settle(&mut h.rt, 120);
    assert!(
        !built(&h.rt, "filter-count"),
        "back to all 1,000 rows, the count goes quiet"
    );
    h.rt.update(|_, tx| tx.scroll_to_bottom_instant("viewport"));
    h.frame();
    assert!(
        h.rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("row-cfg-1000")),
        "scrolling to the bottom mounts the 1,000th row"
    );
    let last =
        h.rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("row-cfg-1000"))
            .expect("row-cfg-1000 is mounted");
    let (lx, ly) = (
        last.rect[0] + last.rect[2] * 0.5,
        last.rect[1] + last.rect[3] * 0.5,
    );
    h.rt.pointer_down(lx, ly);
    h.rt.pointer_up(lx, ly);
    h.rt.frame(1.0 / 60.0);
    assert_eq!(
        h.rt.state.table.cursor(),
        Some("row-cfg-1000"),
        "clicking the scrolled-in last row puts the cursor there"
    );
    press(&mut h.rt, Key::Home);
    settle(&mut h.rt, 120);
    assert_eq!(
        h.rt.state.table.cursor(),
        Some("row-cfg-0001"),
        "Home jumped back to the first row"
    );
    press(&mut h.rt, Key::End);
    settle(&mut h.rt, 120);
    assert_eq!(
        h.rt.state.table.cursor(),
        Some("row-cfg-1000"),
        "End jumped to the 1,000th row"
    );
}

/// The no-match surface is the query's, not the library's: a refresh reply
/// landing under it — both while another source is still in flight and when
/// the last reply triggers a reload — must not replace it with the empty plate.
#[test]
fn b16_search_no_matches_keeps_its_copy_while_a_refresh_is_in_flight() {
    let mut h = Harness::new(library());
    h.load();
    h.rt.update(|app, _| {
        app.query.set_search("nothing matches this");
        app.search_edit.text = "nothing matches this".to_owned();
        app.sync();
    });
    h.frame();
    assert!(
        h.rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("no-match") && !e.exiting),
        "the no-match surface is up"
    );

    // Two sources are in flight; the first reply lands while the batch is
    // still running, and the second reply triggers the final reload.
    let subs = vec![
        subscription("a", "Feed A", "work"),
        subscription("b", "Feed B", "work"),
    ];
    h.rt.update(|app, _| {
        app.subscriptions = subs;
        app.refreshing.insert("a".to_owned());
        app.refreshing.insert("b".to_owned());
        app.sync();
    });
    h.frame();

    let assert_no_match_painted = |rt: &Runtime<App>, stage: &str| {
        let title = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("no-match-title") && !e.exiting)
            .and_then(|e| e.text)
            .unwrap_or_default();
        assert_eq!(title, "No configs match", "{stage}: no-match title painted");
        let detail = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("no-match-detail") && !e.exiting)
            .and_then(|e| e.text)
            .unwrap_or_default();
        assert!(!detail.is_empty(), "{stage}: no-match detail painted");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("no-match-clear") && !e.exiting),
            "{stage}: no-match Clear button painted"
        );
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("first-run")),
            "{stage}: never replaced by the first-run plate"
        );
    };

    // First reply: source "b" is still in flight.
    h.rt.update_if(|app, tx| {
        apply(
            app,
            tx,
            Msg::Refreshed {
                id: "a".to_owned(),
                label: "Feed A".to_owned(),
                error: None,
                outcome: Some(forms::sub::RefreshSummary::default()),
            },
        )
    });
    h.frame();
    assert_no_match_painted(&h.rt, "mid-batch refresh");
    assert!(h.rt.state.refreshing.contains("b"));

    // Final reply: triggers Job::Load, and the reload's Msg::Rows lands.
    h.rt.update_if(|app, tx| {
        apply(
            app,
            tx,
            Msg::Refreshed {
                id: "b".to_owned(),
                label: "Feed B".to_owned(),
                error: None,
                outcome: Some(forms::sub::RefreshSummary::default()),
            },
        )
    });
    h.run_jobs();
    assert_no_match_painted(&h.rt, "after reload");
    assert_eq!(
        h.rt.state.query.search, "nothing matches this",
        "the query survived"
    );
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
