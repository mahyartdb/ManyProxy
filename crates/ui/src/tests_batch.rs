//! R2c: the selection grammar, the batch bar and the hovered row's actions.

use super::*;
use dialog_tests::built;
use manyproxy_core::EngineController;

/// The ids of the rows the tree marks selected, in the order the table
/// shows them.
pub(super) fn selected_rows(rt: &Runtime<App>) -> Vec<String> {
    rt.state
        .sorted
        .iter()
        .filter(|id| {
            rt.elements().iter().any(|e| {
                e.role == "row"
                    && !e.exiting
                    && e.key.as_deref() == Some(&format!("row-{id}"))
                    && e.item_selected
            })
        })
        .cloned()
        .collect()
}

/// The row the keyboard is on, as the tree announces it: the grid's active
/// descendant, which the kit sets from its cursor.
pub(super) fn focused_row(rt: &Runtime<App>) -> Option<String> {
    let value = rune::rune_json::parse_owned(&a11y_json(rt)).ok()?;
    fn find(node: &rune::rune_json::Value) -> Option<String> {
        if node.get("role").and_then(rune::rune_json::Value::as_str) == Some("grid") {
            return node
                .get("activeDescendant")
                .and_then(rune::rune_json::Value::as_str)
                .map(|key| key.trim_start_matches("row-").to_owned());
        }
        node.get("children")?.as_array()?.iter().find_map(find)
    }
    find(&value)
}

/// Holds `mods` for the presses that follow, the way a window reports its
/// modifier keys, and lands that report on a frame before the press: the
/// kit reads the modifiers through `tx.mods()` when the press is handled.
pub(super) fn hold(rt: &mut Runtime<App>, mods: Mods) {
    rt.physical_input(rune::PhysicalInput::Modifiers(mods));
    rt.frame(1.0 / 60.0);
}

/// A click on `key` with `mods` held.
pub(super) fn click_with(rt: &mut Runtime<App>, key: &str, mods: Mods) {
    hold(rt, mods);
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is not built"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    hold(rt, Mods::default());
}

/// The table root's rect: the `grid`.
pub(super) fn grid_rect(rt: &Runtime<App>) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.role == "grid")
        .unwrap_or_else(|| panic!("the grid is built"))
        .rect
}

/// A press at a window point, with no modifiers.
pub(super) fn click_at(rt: &mut Runtime<App>, x: f32, y: f32) {
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

pub(super) fn press(rt: &mut Runtime<App>, key: Key) {
    press_with(rt, key, Mods::default());
}

pub(super) fn press_with(rt: &mut Runtime<App>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

#[test]
fn selection_click_modifiers() {
    let mut h = Harness::new(library());
    h.load();
    let (first, second, third) = (h.row("Gamma").id, h.row("Alpha").id, h.row("Delta").id);
    // A plain click replaces the set.
    click_with(&mut h.rt, &format!("row-{first}"), Mods::default());
    assert_eq!(
        selected_rows(&h.rt),
        std::slice::from_ref(&first),
        "the plain click selects exactly its row"
    );
    assert_eq!(h.rt.state.focus(), Some(first.clone()));

    // A Shift click replaces the set with the range from the anchor, and the
    // anchor stays where it was: the plain click set it on the first row,
    // and the range grows from there as the Shift click moves down.
    click_with(
        &mut h.rt,
        &format!("row-{second}"),
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        selected_rows(&h.rt),
        [first.clone(), second.clone()],
        "the Shift click ranges from the anchor"
    );
    click_with(
        &mut h.rt,
        &format!("row-{third}"),
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        selected_rows(&h.rt),
        [first.clone(), second.clone(), third.clone()],
        "a Shift click further down grows the same range: the anchor stayed on the first row"
    );
    click_with(
        &mut h.rt,
        &format!("row-{first}"),
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        selected_rows(&h.rt),
        std::slice::from_ref(&first),
        "a Shift click back onto the anchor replaces the set with it alone"
    );

    // A Ctrl click toggles its row and leaves the rest alone. (The kit moves
    // the anchor to the toggled row; the old model kept it in place. See
    // `selection.rs`.)
    click_with(
        &mut h.rt,
        &format!("row-{second}"),
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        selected_rows(&h.rt),
        [first.clone(), second.clone()],
        "the Ctrl click adds its row and keeps the first"
    );
    // Two presses on one row inside the double-click interval would be a
    // double-click, the row's primary action; let the clock run past it.
    for _ in 0..40 {
        h.frame();
    }
    click_with(
        &mut h.rt,
        &format!("row-{second}"),
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        selected_rows(&h.rt),
        std::slice::from_ref(&first),
        "a second Ctrl click takes its row back out"
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "selecting never reaches the worker"
    );
}

#[test]
fn header_and_blank_table_clicks_clear_selection() {
    let mut h = Harness::new(library());
    h.load();
    let alpha = h.row("Alpha").id;
    let gamma = h.row("Gamma").id;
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
    assert_eq!(selected_rows(&h.rt).len(), 2);

    let (x, y) = header_centre(&h.rt, "name");
    click_at(&mut h.rt, x, y);
    assert_eq!(
        selected_rows(&h.rt),
        Vec::<String>::new(),
        "a header press clears the set"
    );
    // The header also sorted, so the rows spring to their new slots.
    settle(&mut h.rt, 120);

    click_with(&mut h.rt, &format!("row-{alpha}"), Mods::default());
    assert_eq!(selected_rows(&h.rt), std::slice::from_ref(&alpha));
    // Below the last row: the grid's bottom edge, inside the table, under
    // the four rows' band.
    let grid = grid_rect(&h.rt);
    click_at(&mut h.rt, grid[0] + 400.0, grid[1] + grid[3] - 8.0);
    assert_eq!(
        selected_rows(&h.rt),
        Vec::<String>::new(),
        "a press below the rows clears the set"
    );
    assert!(!built(&h.rt, "status-line"));
    assert!(
        h.jobs.try_recv().is_err(),
        "clearing never reaches the worker"
    );
}

#[test]
fn keyboard_selection_moves_focus_and_range() {
    let mut h = Harness::new(library());
    h.load();
    let (gamma, alpha, delta) = (h.row("Gamma").id, h.row("Alpha").id, h.row("Delta").id);
    // The keyboard enters at the first row, as the old table did. A press on
    // the table's blank area hands it the keyboard without selecting.
    let grid = grid_rect(&h.rt);
    click_at(&mut h.rt, grid[0] + 400.0, grid[1] + grid[3] - 8.0);
    assert_eq!(h.rt.presented_focus_key(), Some("table"));
    press(&mut h.rt, Key::Down);
    assert_eq!(
        h.rt.state.focus(),
        Some(gamma.clone()),
        "Down enters at the first row"
    );
    assert_eq!(selected_rows(&h.rt), std::slice::from_ref(&gamma));

    press(&mut h.rt, Key::Down);
    assert_eq!(
        h.rt.state.focus(),
        Some(alpha.clone()),
        "Down moves the focus"
    );
    assert_eq!(
        selected_rows(&h.rt),
        std::slice::from_ref(&alpha),
        "and the set follows it"
    );
    assert_eq!(
        focused_row(&h.rt),
        Some(alpha.clone()),
        "the tree names the focused row"
    );

    press_with(
        &mut h.rt,
        Key::Down,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        selected_rows(&h.rt),
        [alpha.clone(), delta.clone()],
        "Shift+Down grows the range from the anchor"
    );
    assert_eq!(
        focused_row(&h.rt),
        Some(delta.clone()),
        "the focus is on the new end"
    );
    press_with(
        &mut h.rt,
        Key::Up,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        selected_rows(&h.rt),
        std::slice::from_ref(&alpha),
        "Shift+Up shrinks the same range without re-anchoring"
    );
}

#[test]
fn t44_ui_escape_clears_the_selection_only_without_dialog() {
    let mut h = Harness::new(library());
    h.load();
    let alpha = h.row("Alpha").id;
    let gamma = h.row("Gamma").id;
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
    assert_eq!(selected_rows(&h.rt).len(), 2);

    press(&mut h.rt, Key::Escape);
    assert_eq!(
        selected_rows(&h.rt),
        Vec::<String>::new(),
        "Escape clears the whole set, not all but the focused row"
    );
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.role != "dialog" || e.exiting),
        "and opens nothing"
    );
    assert!(h.rt.state.confirm.is_none() && !h.rt.state.sheet && h.rt.state.row_menu.is_none());
    assert!(!built(&h.rt, "status-line"));

    click_with(&mut h.rt, &format!("row-{alpha}"), Mods::default());
    press(&mut h.rt, Key::Escape);
    assert_eq!(
        selected_rows(&h.rt),
        Vec::<String>::new(),
        "Escape clears a single row too"
    );

    press(&mut h.rt, Key::Escape);
    assert!(
        !dialog_tests::built(&h.rt, "status-line"),
        "Escape with nothing selected does nothing"
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "Escape never reaches the worker"
    );
    click_with(&mut h.rt, &format!("row-{alpha}"), Mods::default());
    assert_eq!(
        selected_rows(&h.rt),
        std::slice::from_ref(&alpha),
        "the table still takes the keyboard"
    );
}

#[test]
fn batch_actions_snapshot_selection() {
    let mut h = Harness::new(startable_library_at(10901));
    h.load();
    let (alpha, gamma, delta) = (h.row("Alpha").id, h.row("Gamma").id, h.row("Delta").id);
    let beta = h.row("Beta").id;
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
    assert_eq!(selected_rows(&h.rt).len(), 3);

    // The bar springs in as the controls row swaps; click it at rest.
    settle(&mut h.rt, 120);
    h.click("batch-start");
    let job = h.jobs.try_recv().expect("Start sent one batch job");
    let ids = match &job {
        Job::Batch { verb, ids, .. } => {
            assert_eq!(*verb, BatchVerb::Start);
            ids.clone()
        }
        _ => panic!("Start sends a batch, got another job"),
    };
    assert_eq!(
        ids.len(),
        3,
        "the job carries the three snapshotted ids: {ids:?}"
    );
    assert!(ids.contains(&alpha) && ids.contains(&gamma) && ids.contains(&delta));
    assert!(
        !ids.contains(&beta),
        "the unselected row never enters the snapshot"
    );

    // The reply is still in the worker's hands; the selection moves on.
    click_with(&mut h.rt, &format!("row-{beta}"), Mods::default());
    assert_eq!(
        selected_rows(&h.rt),
        std::slice::from_ref(&beta),
        "the selection is now one other row"
    );
    assert!(
        h.rt.state
            .batch
            .as_ref()
            .is_some_and(|batch| !batch.is_finished()),
        "a batch in flight survives the selection change"
    );

    let msg = h.worker.exec(job);
    h.rt.update_if(|app, tx| apply(app, tx, msg));
    h.frame();
    for id in [&alpha, &gamma, &delta] {
        assert!(
            h.worker.engine.is_running(id),
            "snapshotted row {id} started"
        );
    }
    assert!(
        !h.worker.engine.is_running(&beta),
        "the later selection never started"
    );
    let batch = h.rt.state.batch.as_ref().expect("the landed batch is kept");
    assert!(batch.is_finished());
    assert_eq!(batch.applied.len(), 3);
    assert_eq!(batch.result(), "Started 3");
    assert_eq!(
        status_text(&h.rt),
        "Beta · Stopped",
        "the single row's status line is back"
    );
}

/// Four loopback rows the engine starts without complaint, for the batches
/// that must count every row: Gamma, Alpha, Delta, Beta in that stored order.
pub(super) fn startable_library_at(base: u16) -> Store {
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    for (name, offset) in [("Gamma", 2), ("Alpha", 0), ("Delta", 3), ("Beta", 1)] {
        store
            .add(NewConfig {
                name: name.to_owned(),
                protocol: "shadowsocks".to_owned(),
                params: Secret::new(SS_PARAMS),
                group: "personal".to_owned(),
                bind_ip: "127.0.0.1".to_owned(),
                port: (base + offset).to_string(),
            })
            .expect("the row adds");
    }
    store
}

#[test]
fn start_selected_is_additive_and_bulk_start_skips_the_occupied_row() {
    let mut h = Harness::new(startable_library_at(11001));
    h.load();
    let (alpha, gamma, delta) = (h.row("Alpha").id, h.row("Gamma").id, h.row("Delta").id);
    // One of the three is already serving.
    h.click(&format!("row-{gamma}"));
    h.click("start-stop");
    h.run_jobs();
    assert!(h.worker.engine.is_running(&gamma));
    let gamma_fence = h.rt.state.fence.get(&gamma).copied().unwrap_or(0);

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
    assert_eq!(selected_rows(&h.rt).len(), 3);
    // The bar springs in as the controls row swaps; click it at rest.
    settle(&mut h.rt, 120);
    h.click("batch-start");
    let job = h.jobs.try_recv().expect("Start sent one batch job");
    let ids = match &job {
        Job::Batch { verb, ids, .. } => {
            assert_eq!(*verb, BatchVerb::Start);
            ids.clone()
        }
        _ => panic!("Start sends a batch, got another job"),
    };
    assert_eq!(
        ids.len(),
        2,
        "the serving row is left out of the snapshot's working set: {ids:?}"
    );
    assert!(!ids.contains(&gamma));
    assert_eq!(
        h.rt.state.fence.get(&gamma).copied(),
        Some(gamma_fence),
        "the running row's generation is untouched"
    );

    let msg = h.worker.exec(job);
    h.rt.update_if(|app, tx| apply(app, tx, msg));
    h.frame();
    assert!(h.worker.engine.is_running(&alpha), "Alpha started");
    assert!(h.worker.engine.is_running(&delta), "Delta started");
    assert!(h.worker.engine.is_running(&gamma), "Gamma kept serving");
    assert_eq!(
        h.rt.state.fence.get(&gamma).copied(),
        Some(gamma_fence),
        "and its generation is still untouched after the reply"
    );
    assert_eq!(
        h.rt.state.batch.as_ref().map(BatchRun::result).as_deref(),
        Some("Started 2")
    );
    assert_eq!(status_text(&h.rt), "3 selected · Started 2");
}

#[test]
fn batch_bar_swaps_into_the_same_slot_without_moving_the_table() {
    let mut h = Harness::new(library());
    h.load();
    let alpha = h.row("Alpha").id;
    let gamma = h.row("Gamma").id;
    click_with(&mut h.rt, &format!("row-{alpha}"), Mods::default());
    settle(&mut h.rt, 120);
    let one_row_table = grid_rect(&h.rt);
    let controls_one =
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("controls"))
            .expect("the controls row is built")
            .rect;
    assert!(
        h.rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("start-stop")),
        "one row: the single Start"
    );
    assert!(h
        .rt
        .elements()
        .iter()
        .all(|e| e.key.as_deref() != Some("batch-bar")));

    click_with(
        &mut h.rt,
        &format!("row-{gamma}"),
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    // The grid springs to its new height as the controls row swaps; read it at rest.
    settle(&mut h.rt, 120);
    let two_row_table = grid_rect(&h.rt);
    assert_eq!(
        one_row_table, two_row_table,
        "the table's rect is identical with the bar in"
    );
    let controls_two =
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("controls"))
            .expect("the controls row is built")
            .rect;
    assert_eq!(
        controls_one[1], controls_two[1],
        "the controls row stays where it was"
    );
    assert_eq!(controls_one[3], controls_two[3], "and as tall");
    assert_eq!(status_text(&h.rt), "2 selected");
    let bar =
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("batch-bar"))
            .expect("the bar is built");
    assert!(
        bar.path.contains("/controls/"),
        "the bar sits inside the controls row: {}",
        bar.path
    );
    for key in ["batch-start", "batch-stop", "batch-more-trigger"] {
        assert!(
            h.rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some(key) && e.path.starts_with(&bar.path)),
            "{key} is in the bar"
        );
    }
    assert!(
        h.rt.elements()
            .iter()
            .all(|e| e.key.as_deref() != Some("start-stop") || e.exiting),
        "the single Start is gone while the bar shows"
    );
}

#[test]
fn a_hovered_row_shows_its_actions_and_they_act_on_that_row_alone() {
    let mut h = Harness::new(library());
    h.load();
    let (alpha, gamma) = (h.row("Alpha").id, h.row("Gamma").id);
    click_with(&mut h.rt, &format!("row-{gamma}"), Mods::default());
    // The reserve is paint: every mounted row carries one at rest, and the
    // row's hover group lights only its own.
    let actions_under = |rt: &Runtime<App>, id: &str| {
        rt.elements().into_iter().find(|e| {
            e.key.as_deref() == Some(format!("row-{id}/actions").as_str())
                && !e.exiting
                && e.path.contains(&format!("/row-{id}/"))
        })
    };
    let alpha_row = |rt: &Runtime<App>| {
        rt.elements()
            .into_iter()
            .find(|e| e.role == "row" && e.key.as_deref() == Some(&format!("row-{alpha}")))
            .unwrap_or_else(|| panic!("Alpha's row is built"))
    };
    // What a reserve paints: its More button's opacity, the last of its children.
    let lit = |rt: &Runtime<App>, id: &str| -> f32 {
        let actions = actions_under(rt, id).unwrap_or_else(|| panic!("row {id} has a reserve"));
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("more") && e.path.starts_with(&actions.path))
            .unwrap_or_else(|| panic!("row {id} has a More"))
            .opacity
    };
    assert_eq!(
        lit(&h.rt, &alpha),
        0.0,
        "Alpha's reserve paints nothing at rest"
    );
    let before = alpha_row(&h.rt).rect;
    let commits = h.rt.stats.commits;

    let (x, y) =
        h.rt.find(&format!("row-{alpha}"))
            .expect("Alpha's row is built");
    h.rt.pointer_move(x, y);
    h.frame();
    h.frame();
    let actions = actions_under(&h.rt, &alpha)
        .unwrap_or_else(|| panic!("the hovered row's actions are built"));
    assert!(
        actions.path.contains(&format!("/row-{alpha}/reserve/"))
            && actions.key.as_deref() == Some(format!("row-{alpha}/actions").as_str()),
        "{}",
        actions.path
    );
    for key in ["start", "more"] {
        assert!(
            h.rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some(key) && e.path.starts_with(&actions.path)),
            "row-{alpha}/actions/{key} is in the tree"
        );
    }
    // The hover is paint only: it lights the hovered row's reserve, leaves
    // every other at zero, and re-runs the view for none of it.
    assert_eq!(lit(&h.rt, &alpha), 1.0, "the hovered row's reserve is lit");
    // The row the pointer left fades out on the runtime's own exit curve,
    // as paint: no commit while it falls.
    let fading = lit(&h.rt, &gamma);
    assert!(
        (0.0..1.0).contains(&fading),
        "the row the pointer left is on its way out: {fading}"
    );
    for _ in 0..30 {
        h.frame();
    }
    assert_eq!(lit(&h.rt, &gamma), 0.0, "and lands dark");
    assert_eq!(lit(&h.rt, &alpha), 1.0, "while the hovered row stays lit");
    assert_eq!(
        alpha_row(&h.rt).rect,
        before,
        "the row's rect is unchanged by the hover"
    );
    assert_eq!(
        h.rt.stats.commits, commits,
        "a hover commits nothing: the reserve is paint"
    );
    assert!(h.jobs.try_recv().is_err(), "and sends no job");

    h.click(&format!("row-{alpha}/actions/start"));
    h.run_jobs();
    assert!(
        h.worker.engine.is_running(&alpha),
        "the row's Start starts its own row"
    );
    assert!(!h.worker.engine.is_running(&gamma), "and no other");
    assert_eq!(
        selected_rows(&h.rt),
        std::slice::from_ref(&gamma),
        "the press does not move the selection"
    );
    settle(&mut h.rt, 120);
    assert!(
        h.rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("stop")
                && e.path.contains(&format!("/row-{alpha}/reserve/"))),
        "a running row offers Stop instead"
    );
}

#[test]
fn a_batch_with_a_lan_row_asks_first_and_cancel_starts_nothing() {
    let mut h = Harness::new(library_at(11101));
    h.load();
    let (alpha, beta, gamma) = (h.row("Alpha").id, h.row("Beta").id, h.row("Gamma").id);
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
        &format!("row-{beta}"),
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    );
    settle(&mut h.rt, 120);
    h.click("batch-start");
    assert!(
        h.jobs.try_recv().is_err(),
        "nothing starts before the answer"
    );

    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .expect("the confirm is open");
    assert_eq!(dialog.label.as_deref(), Some(LAN_CONFIRM_TITLE));
    assert_eq!(
        dialog.description.as_deref(),
        Some(lan_confirm_description(&[("Beta".to_owned(), "0.0.0.0".to_owned())]).as_str()),
        "it lists the LAN row and only the LAN row"
    );

    h.click("lan-confirm-cancel");
    assert!(h.rt.state.confirm.is_none(), "Cancel clears the confirm");
    assert!(h.jobs.try_recv().is_err(), "Cancel starts nothing");
    h.run_jobs();
    for id in [&alpha, &beta, &gamma] {
        assert!(
            !h.worker.engine.is_running(id),
            "Cancel started neither the LAN row nor a loopback row: {id}"
        );
    }

    h.click("batch-start");
    h.click("lan-confirm-start");
    h.run_jobs();
    for id in [&alpha, &beta, &gamma] {
        assert!(
            h.worker.engine.is_running(id),
            "Start starts the whole snapshot: {id}"
        );
    }
    assert_eq!(status_text(&h.rt), "3 selected · Started 3");
}

#[test]
fn show_failures_filters_to_the_last_batch_failed_ids() {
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
    // The bar springs in as the controls row swaps; click it at rest.
    settle(&mut h.rt, 120);
    h.click("batch-start");
    h.run_jobs();

    let status = status_text(&h.rt);
    assert!(
        status.contains("Delta"),
        "the status line names the refused row: {status}"
    );
    assert!(status.contains("1 failed"), "{status}");
    assert!(status.contains("Started 2"), "{status}");
    for name in ["Gamma", "Alpha"] {
        assert!(
            !status.contains(name),
            "and only the refused row, not {name}: {status}"
        );
    }
    assert!(h.worker.engine.is_running(&alpha) && h.worker.engine.is_running(&gamma));
    assert!(!h.worker.engine.is_running(&delta));
    assert_eq!(cell_status(&h.rt, &delta), "Stopped");

    // The result stays until the selection changes.
    h.frame();
    assert_eq!(status_text(&h.rt), status);
    click_with(&mut h.rt, &format!("row-{delta}"), Mods::default());
    assert_eq!(
        status_text(&h.rt),
        "Delta · Stopped",
        "a selection change drops the result"
    );
}

/// The engine refuses a stop while another row's re-gen check is armed to
/// fail: a bulk delete must keep every row whose stop was refused — in the
/// store, still serving, named in the reply's `failed` — and remove the row
/// whose stop went through.
#[test]
fn bug07_bulk_delete_keeps_rows_whose_stop_failed() {
    let (engine, handle) = EngineController::fake();
    let mut h = Harness::with_engine(startable_library_at(11301), engine);
    h.load();
    let (alpha, gamma) = (h.row("Alpha").id, h.row("Gamma").id);
    // Both rows serve, the way the app records a serving row. Both must be
    // active: stopping the last active row skips the re-gen check, and the
    // refusal here lives in that check.
    for row in [h.row("Alpha"), h.row("Gamma")] {
        h.worker
            .engine
            .start_one_confirmed(&row)
            .expect("the fake starts");
    }
    h.rt.update(|app, _| {
        app.running.insert(alpha.clone());
        app.running.insert(gamma.clone());
    });
    h.frame();

    // Two selected rows: the bar's Delete confirms, then sends one job.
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
    h.click("delete-confirm-delete");

    // Armed before the job lands: both stops hit the re-gen check and the
    // snapshot comes back with both rows still serving.
    handle.fail_check("re-gen broke");
    h.run_jobs();

    let stored = |h: &Harness, id: &str| {
        h.worker
            .library
            .as_ref()
            .and_then(|opened| opened.as_ref().ok())
            .and_then(|store| store.get(id).ok().flatten())
    };
    assert!(
        stored(&h, &alpha).is_some(),
        "a refused stop keeps Alpha in the store"
    );
    assert!(
        stored(&h, &gamma).is_some(),
        "a refused stop keeps Gamma in the store"
    );
    assert!(
        h.worker.engine.is_running(&alpha) && h.worker.engine.is_running(&gamma),
        "and both rows still serve"
    );
    let status = status_text(&h.rt);
    assert!(
        status.contains("failed"),
        "the reply names the refusal: {status}"
    );
    assert!(
        status.contains("Alpha") && status.contains("Gamma"),
        "the failed rows are named: {status}"
    );
    assert!(
        h.rt.state.rows.iter().any(|row| row.id == alpha)
            && h.rt.state.rows.iter().any(|row| row.id == gamma),
        "neither row left the table"
    );

    // The refusal lifted: Gamma's stop goes through, so its delete removes
    // it; Alpha is never asked for and stays.
    handle.clear_failures();
    h.rt.update(|app, _| app.delete_rows(vec![gamma.clone()]));
    h.run_jobs();
    assert!(
        stored(&h, &gamma).is_none(),
        "a delete whose stop succeeds removes the row"
    );
    assert!(
        stored(&h, &alpha).is_some(),
        "the kept row is untouched by the later delete"
    );
    assert!(
        !h.worker.engine.is_running(&gamma) && h.worker.engine.is_running(&alpha),
        "Gamma stopped, Alpha still serves"
    );
}

/// A bulk Stop whose stop the engine refuses: the result counts only the
/// rows that actually stopped, names every refused one, and a refused row
/// stays serving with its launch flag untouched. The refusal rides the
/// re-gen check of the MAIN shard's fake, armed by `fail_check` — and the
/// arming is sticky (the state's `fail_check` is cloned, never taken), so
/// while it stands every stop that still leaves main-shard rows applied
/// refuses, so the deterministic bulk shape here is: arm, stop three serving
/// rows, none goes through. The flag is the worker's `set_switch(false)` on
/// a `Job::Stop`; a batch's reply carries no switch write, so the flag only
/// moves on a clean single stop.
#[test]
fn bug04_bulk_stop_counts_only_real_stops_and_keeps_flag() {
    let (engine, handle) = EngineController::fake();
    let mut h = Harness::with_engine(startable_library_at(11361), engine);
    h.load();
    let (alpha, gamma, delta) = (h.row("Alpha").id, h.row("Gamma").id, h.row("Delta").id);
    for row in [h.row("Alpha"), h.row("Gamma"), h.row("Delta")] {
        h.worker
            .engine
            .start_one_confirmed(&row)
            .expect("the fake starts");
    }
    // The flag records what the user means to keep serving: Alpha's stays
    // on, so a refused stop must leave it on as the engine left the row.
    if let Some(Ok(store)) = h.worker.library.as_mut() {
        store.set_enabled(&alpha, true).expect("the flag sets");
    }
    h.rt.update(|app, _| {
        app.running.insert(alpha.clone());
        app.running.insert(gamma.clone());
        app.running.insert(delta.clone());
    });
    h.frame();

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
    assert!(
        selected_rows(&h.rt).contains(&alpha)
            && selected_rows(&h.rt).contains(&gamma)
            && selected_rows(&h.rt).contains(&delta),
        "the three are selected: {:?}",
        selected_rows(&h.rt)
    );
    h.click("batch-stop");

    // Armed before the job lands: every stop's apply still leaves two main
    // rows serving, so each one reads the armed check and is refused with
    // its membership rolled back.
    handle.fail_check("re-gen broke");
    h.run_jobs();

    let stored_flag = |h: &Harness, id: &str| {
        h.worker
            .library
            .as_ref()
            .and_then(|opened| opened.as_ref().ok())
            .and_then(|store| store.get(id).ok().flatten())
            .map(|row| row.enabled)
    };
    let status = status_text(&h.rt);
    assert!(
        status.contains("Stopped 0 of 3. 3 failed"),
        "no refused stop is counted as stopped: {status}"
    );
    for name in ["Alpha", "Gamma", "Delta"] {
        assert!(
            status.contains(name),
            "every refused row is named: {status}"
        );
    }
    assert!(
        h.worker.engine.is_running(&alpha)
            && h.worker.engine.is_running(&gamma)
            && h.worker.engine.is_running(&delta),
        "the refused rows still serve"
    );
    // The flag is the worker's `set_switch(false)` on a `Job::Stop`; a
    // batch's reply carries no switch write, so the refused row's flag is
    // still what the store held before the batch.
    assert_eq!(
        stored_flag(&h, &alpha),
        Some(true),
        "a refused stop never moves the flag"
    );
}

/// Single-row delete (immediate, no confirm) when the engine refuses the
/// stop: the row stays in the store, still serving, and the failure is
/// surfaced instead of a quiet removal. A second row must be active so the
/// stopped row's re-gen check runs — the refusal lives there.
#[test]
fn bug07_prune_keeps_rows_whose_stop_failed() {
    let (engine, handle) = EngineController::fake();
    let mut h = Harness::with_engine(startable_library_at(11351), engine);
    h.load();
    let (alpha, gamma) = (h.row("Alpha").id, h.row("Gamma").id);
    for row in [h.row("Alpha"), h.row("Gamma")] {
        h.worker
            .engine
            .start_one_confirmed(&row)
            .expect("the fake starts");
    }
    h.rt.update(|app, _| {
        app.running.insert(alpha.clone());
        app.running.insert(gamma.clone());
    });
    h.frame();

    handle.fail_check("re-gen broke");
    h.rt.update(|app, _| app.delete_rows(vec![alpha.clone()]));
    h.run_jobs();

    let stored = h
        .worker
        .library
        .as_ref()
        .and_then(|opened| opened.as_ref().ok())
        .and_then(|store| store.get(&alpha).ok().flatten())
        .expect("a refused stop keeps the row in the store");
    assert_eq!(stored.name, "Alpha");
    assert!(
        h.worker.engine.is_running(&alpha),
        "and the row still serves"
    );
    assert!(
        h.rt.state.rows.iter().any(|row| row.id == alpha),
        "the row stays in the table"
    );
    let status = status_text(&h.rt);
    assert!(
        status.contains("failed") && status.contains("Alpha"),
        "the refusal is surfaced: {status}"
    );
}
