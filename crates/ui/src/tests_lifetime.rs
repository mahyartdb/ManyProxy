//! The window's life outside its frame: the tray, closing, the quit
//! confirm, restore on launch, one instance, links and notifications.
//!
//! The old interface kept these in `src/tray.rs`, `src/os/notify.rs` and
//! `src/os/taskbar.rs` and in `tests/filters.rs` and `tests/dialogs.rs`;
//! the names a headless runtime can prove are re-earned here, each on what
//! the code does rather than on a platform window. The tray icon on
//! screen, the taskbar overlay, the OS close button's confirm, the
//! work-area clamp and a real second launch are a real window's to prove.

use manyproxy_core::{CloseAction, RowPhase, Secret, Store};
use rune::{Env, Runtime};

use super::dialog_tests::toast_words;
use super::*;
use shell_tests::{element, rect, runtime_at};

/// The harness's library, with every row's own launch switch off: what a
/// library looks like before anything was started through this interface.
fn switched_off_library() -> Store {
    let mut store = library();
    for row in store.list().expect("the rows list") {
        store
            .set_enabled(&row.id, false)
            .expect("the switch clears");
    }
    store
}

/// The worker, driven by hand: what a job did to the store is read back
/// from the same store the worker holds.
fn worker_over(store: Store) -> (Worker, std::sync::mpsc::Sender<Job>) {
    let (engine, _) = EngineController::fake();
    let mut worker = Worker::new(engine);
    worker.library = Some(Ok(store));
    let (tx, _) = mpsc::channel();
    (worker, tx)
}

/// A runtime over `size` with the window's own hooks, after its first
/// frame, on a fresh `App` with no worker: for the decisions that need
/// only state.
fn bare(size: (f32, f32)) -> (Runtime<App>, std::sync::mpsc::Receiver<Job>) {
    let (jobs, queue) = mpsc::channel();
    let mut rt = Runtime::new(
        App::new(jobs),
        view,
        size,
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(on_key);
    rt.poll = Some(poll);
    rt.frame(0.0);
    (rt, queue)
}

/// Applies the named scene to `app`, as the headless tooling does: through
/// the one table the `--scene` flag reads, so a scene the tooling cannot
/// reach fails here too.
fn scene(app: &mut App, name: &str) {
    let (_, apply) = SCENES
        .iter()
        .find(|(registered, _)| *registered == name)
        .unwrap_or_else(|| panic!("{name} is a registered scene"));
    apply(app);
}

/// A window handle for a tray event in a headless run. The kit's handle is
/// a clone of shared state with no window behind it here: `open` is asked
/// and goes nowhere, and the verb's own effect on the app is what is read.
fn windowless() -> rune::AppHandle<App> {
    rune::App::new(crate::spec()).handle()
}

// --- The tray -------------------------------------------------------------

/// New: the tray tooltip is the engine bar's exact string, so the two
/// surfaces can never disagree.
#[test]
fn the_tray_tooltip_equals_the_engine_bar_string() {
    let mut rt = runtime_at((1100.0, 720.0));
    rt.update(|app, _| {
        scene_running(app);
        app.running = ["1", "3", "5"].iter().map(|id| (*id).to_owned()).collect();
        app.engine = Engine::Ready;
        app.sync();
    });
    rt.frame(1.0 / 60.0);
    let state = tray::TrayState::of(&rt.state);
    assert_eq!(state.tooltip, "3 serving");
    assert_eq!(
        state.tooltip,
        engine_bar::serving_string(&rt.state),
        "one string for the bar and the tray"
    );
    assert_eq!(
        element(&rt, "serving").label.as_deref(),
        Some(state.tooltip.as_str()),
        "and it is what the bar shows"
    );

    // The count moves and the tray follows; one is "1 serving", and none
    // is "0 serving".
    rt.update(|app, _| app.running.retain(|id| id == "3"));
    rt.frame(1.0 / 60.0);
    assert_eq!(tray::TrayState::of(&rt.state).tooltip, "1 serving");
    assert_eq!(
        element(&rt, "serving").label.as_deref(),
        Some("1 serving"),
        "still the bar's own string"
    );
    rt.update(|app, _| app.running.clear());
    rt.frame(1.0 / 60.0);
    assert_eq!(tray::TrayState::of(&rt.state).tooltip, "0 serving");
}

/// New: the menu is Show, Start all, Stop all, a rule, Quit, and every id
/// maps to one verb.
#[test]
fn the_tray_menu_is_show_start_all_stop_all_and_quit() {
    let menu = tray::menu();
    let ids: Vec<(&str, &str)> = menu
        .iter()
        .map(|item| match item {
            rune::TrayItem::Action { id, label, enabled } => {
                assert!(enabled, "{label} is never shown disabled");
                (id.as_str(), label.as_str())
            }
            rune::TrayItem::Check { .. } => panic!("the menu has no check item"),
            rune::TrayItem::Separator => ("", ""),
            _ => panic!("the menu has no other kind of item"),
        })
        .collect();
    assert_eq!(
        ids,
        [
            ("tray-show", "Show"),
            ("tray-start-all", "Start all"),
            ("tray-stop-all", "Stop all"),
            ("", ""),
            ("tray-quit", "Quit"),
        ]
    );
    // Quit is the last item, behind the rule.
    assert_eq!(
        tray::menu().into_iter().last(),
        Some(rune::TrayItem::action("tray-quit", "Quit"))
    );
    assert_eq!(
        tray::menu().into_iter().nth(3),
        Some(rune::TrayItem::Separator)
    );
}

/// Old `menu_ids_round_trip`: every menu id is one verb and back.
#[test]
fn menu_ids_round_trip() {
    for (id, action) in [
        ("tray-show", tray::TrayAction::Show),
        ("tray-start-all", tray::TrayAction::StartAll),
        ("tray-stop-all", tray::TrayAction::StopAll),
        ("tray-quit", tray::TrayAction::Quit),
    ] {
        assert_eq!(tray::action_for_menu_id(id), Some(action));
        assert_eq!(
            tray::action_for_event(&rune::TrayEvent::Menu(id.to_owned())),
            Some(action)
        );
    }
    assert_eq!(tray::action_for_menu_id("foreign"), None);
    assert_eq!(
        tray::action_for_event(&rune::TrayEvent::Menu("foreign".to_owned())),
        None
    );
    // The icon's own click is Show.
    assert_eq!(
        tray::action_for_event(&rune::TrayEvent::Activate { token: None }),
        Some(tray::TrayAction::Show)
    );
}

/// New: the icon carries the mark's state, and is a tray icon's shape.
#[test]
fn the_tray_icon_carries_the_marks_state() {
    // The pixel assertions run everywhere; the kit-construction one needs a
    // tray host, which a headless macOS CI runner has none of (NSStatusItem
    // needs the menu bar), so there the kit's own refusal is the skip.
    assert_eq!(tray::icon_phase(0, 0), RowPhase::Stopped);
    assert_eq!(tray::icon_phase(3, 0), RowPhase::Running);
    assert_eq!(tray::icon_phase(3, 1), RowPhase::Failed, "failed wins");
    for dark in [true, false] {
        for phase in [
            RowPhase::Stopped,
            RowPhase::Running,
            RowPhase::Starting,
            RowPhase::Failed,
        ] {
            let icon = tray::icon(dark, phase);
            // The kit's own check: a tray icon is width × height × 4 bytes.
            // A headless macOS CI runner has no menu bar for an NSStatusItem,
            // so Tray::new refuses there; that refusal is the environment,
            // not the icon, and the pixel assertions below still run.
            if rune::Tray::new(rune::TraySpec::new("test", "test", icon), |_| {}).is_err()
                && cfg!(target_os = "macos")
            {
                continue;
            }
            let icon = tray::icon(dark, phase);
            assert!(
                rune::Tray::new(rune::TraySpec::new("test", "test", icon), |_| {}).is_ok(),
                "{phase:?} is a tray icon the kit takes"
            );
        }
    }
    // The pixels are the mark's: serving is green, failed red, in the
    // palette's own values, and each state has its own lit-pixel count.
    let lit = |dark: bool, phase: RowPhase| -> usize {
        let pixels: Vec<[u8; 4]> = palette::tray_icon(dark, phase).as_chunks::<4>().0.to_vec();
        pixels.iter().filter(|px| px[3] == 255).count()
    };
    let (stopped, serving, failed) = (
        lit(true, RowPhase::Stopped),
        lit(true, RowPhase::Running),
        lit(true, RowPhase::Failed),
    );
    assert!(
        stopped < serving,
        "hollow is out, filled is thrown: {stopped} < {serving}"
    );
    assert_ne!(serving, failed, "the diamond covers a different area");
}

// --- The close button -----------------------------------------------------

/// Old `t04_close_route_follows_the_stored_choice`, and new: with the tray
/// on the close button hides and everything keeps serving; off, it quits,
/// and asks first while anything serves.
#[test]
fn closing_with_endpoints_serving_asks_and_names_them() {
    let (mut rt, queue) = bare((1100.0, 720.0));
    rt.update(|app, _| {
        scene(app, "table");
        app.settings.close_action = CloseAction::Quit;
        app.settings.show_tray_icon = false;
    });
    rt.frame(1.0 / 60.0);

    // Close to tray: nothing is sent, nothing stops, no confirm.
    rt.update(|app, _| {
        app.settings.show_tray_icon = true;
        app.settings.close_action = CloseAction::Tray;
    });
    rt.update(|app, _| assert_eq!(lifetime::on_close(app), CloseAnswer::Hidden));
    assert!(rt.state.confirm.is_none());
    assert!(queue.try_recv().is_err(), "close to tray sends nothing");
    assert_eq!(rt.state.running.len(), 3, "and everything keeps serving");

    // The tray off: closing quits, and asks while anything serves.
    rt.update(|app, _| {
        app.settings.show_tray_icon = false;
        app.settings.close_action = CloseAction::Tray;
    });
    rt.update(|app, _| assert_eq!(lifetime::on_close(app), CloseAnswer::Asks));
    rt.frame(1.0 / 60.0);
    let dialog = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "dialog" && !e.exiting)
        .expect("the confirm is open");
    assert_eq!(dialog.label.as_deref(), Some("Quit ManyProxy?"));
    let description = dialog.description.clone().unwrap_or_default();
    for name in ["Amsterdam edge", "London gateway", "Singapore relay"] {
        assert!(
            description.contains(name),
            "the confirm names {name}: {description}"
        );
    }
    assert!(
        description.starts_with("Quitting stops 3 serving configs: "),
        "the count leads: {description}"
    );
    // The focus is on Cancel, never on the verb that stops.
    settle(&mut rt, 120);
    assert_eq!(
        rt.presented_focus_key(),
        Some("quit-confirm-cancel"),
        "the keyboard lands on Cancel"
    );
    assert_ne!(rt.presented_focus_key(), Some("quit-confirm-quit"));
    assert!(queue.try_recv().is_err(), "nothing stops before the answer");
    assert_eq!(rt.state.running.len(), 3, "and everything still serves");

    // Cancel stops nothing, and the dialog's exit owns the pointer for a
    // few frames: let it leave before the next press.
    let (x, y) = rt.find("quit-confirm-cancel").expect("Cancel");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    settle(&mut rt, 120);
    assert!(rt.state.confirm.is_none(), "Cancel closes the confirm");
    assert!(queue.try_recv().is_err(), "and sends nothing");
    assert_eq!(rt.state.running.len(), 3);

    // The answer: one job that stops everything and quits.
    rt.update(|app, _| {
        lifetime::on_close(app);
    });
    rt.frame(1.0 / 60.0);
    settle(&mut rt, 120);
    let (x, y) = rt.find("quit-confirm-quit").expect("the verb");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(
        matches!(queue.try_recv(), Ok(Job::Quit)),
        "the answer quits"
    );
    assert!(queue.try_recv().is_err(), "and sends nothing else");
}

/// Old `t04_close_route_follows_the_stored_choice`: with the tray icon off
/// closing always quits, whatever is stored; with it on, closing does what
/// the user chose.
#[test]
fn t04_close_route_follows_the_stored_choice() {
    for choice in [CloseAction::Tray, CloseAction::Quit] {
        let mut stored = Settings {
            close_action: choice,
            ..Settings::default()
        };
        assert_eq!(
            lifetime::close_route(&stored),
            if choice == CloseAction::Tray {
                Close::Hide
            } else {
                Close::Quit
            }
        );
        stored.show_tray_icon = false;
        assert_eq!(lifetime::close_route(&stored), Close::Quit);
        stored.show_tray_icon = true;
    }
}

/// New: with nothing serving, the quit route closes without asking.
#[test]
fn closing_with_nothing_serving_quits_without_asking() {
    let (mut rt, queue) = bare((1100.0, 720.0));
    rt.update(|app, _| {
        scene(app, "table");
        app.running.clear();
        app.settings.show_tray_icon = false;
    });
    rt.update(|app, _| assert_eq!(lifetime::on_close(app), CloseAnswer::Quit));
    assert!(rt.state.confirm.is_none(), "nothing to name, so no confirm");
    assert!(queue.try_recv().is_err());
}

// --- Quit, and the nav footer ---------------------------------------------

/// New: quitting is never one click from a serving row. The nav's footer
/// has no quit link, and the Settings footer has none either.
#[test]
fn quit_is_not_reachable_from_the_nav_footer() {
    let mut rt = runtime_at((1100.0, 720.0));
    rt.update(|app, _| {
        scene_running(app);
        app.running = app.rows.iter().map(|row| row.id.clone()).collect();
    });
    rt.frame(1.0 / 60.0);
    // The nav's footer: the destinations, and nothing named for quitting,
    // as a label or as a control. The scope rows above the rule say what
    // they scope; none is a way to quit.
    let footer: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.contains("/sidebar-pane/"))
        .filter(|e| {
            e.key
                .as_deref()
                .is_some_and(|key| key == "nav-presets" || key == "nav-settings")
        })
        .filter_map(|e| e.label)
        .collect();
    assert_eq!(footer, ["Routing presets", "Settings"]);
    // No element anywhere in the nav is a control that says quit.
    let quit_like: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.contains("/sidebar-pane/") && e.focusable)
        .filter_map(|e| e.label)
        .filter(|label| {
            let lower = label.to_lowercase();
            lower.contains("quit") || lower.contains("exit") || lower == "close"
        })
        .collect();
    assert!(quit_like.is_empty(), "{quit_like:?}");
}

// --- Restore on launch ----------------------------------------------------

/// Old `restore_partition_gates_lan_and_honours_the_flag` (`2b226cc`).
#[test]
fn restore_partition_gates_lan_and_honours_the_flag() {
    let row = |id: &str, bind: &str, enabled: bool| ProxyConfig {
        id: id.to_owned(),
        name: format!("row-{id}"),
        protocol: "vless".to_owned(),
        params: Secret::default(),
        group: "default".to_owned(),
        enabled,
        bind_ip: bind.to_owned(),
        port: 10801,
        subscription_id: None,
        identity_key: None,
        preset_id: None,
    };
    let rows = vec![
        row("1", "127.0.0.1", true),
        row("2", "0.0.0.0", true),
        row("3", "::1", true),
        row("4", "127.0.0.1", false),
        row("5", "0.0.0.0", false),
    ];
    let snapshot: Vec<String> = ["2", "9", "1", "4", "5"]
        .iter()
        .map(|id| (*id).to_owned())
        .collect();
    let (now, gated) = lifetime::partition_restore(&rows, &snapshot);
    assert_eq!(
        now.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        ["1"],
        "a snapshot row with its flag off is not restored"
    );
    assert_eq!(
        gated.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        ["2"],
        "a LAN snapshot row with its flag off asks for nothing"
    );
}

/// Old `restore_on_launch_keeps_a_switched_off_flag_off` (`2b226cc`): a
/// config switched off for launch is not restored, and its switch stays
/// off afterwards.
#[test]
fn restore_on_launch_keeps_a_switched_off_flag_off() {
    let mut store = switched_off_library();
    let row = store.list().expect("rows").remove(0);
    store.set_restore_running(true).expect("opt-in writes");
    store
        .save_running_snapshot(std::slice::from_ref(&row.id))
        .expect("snapshot writes");

    let (mut worker, _) = worker_over(store);
    let Msg::Rows(reply) = worker.exec(Job::Load) else {
        panic!("the first list replies with rows");
    };
    assert_eq!(
        reply.restored.as_ref().map(|r| r.started.as_slice()),
        Some([].as_slice())
    );
    assert!(
        !worker.engine.is_running(&row.id),
        "a row switched off for launch is not restored"
    );
    let held = worker
        .library
        .as_ref()
        .and_then(|l| l.as_ref().ok())
        .expect("library");
    assert!(
        !held
            .get(&row.id)
            .expect("row")
            .expect("it is there")
            .enabled,
        "and its switch is still off afterwards"
    );
}

/// Old `restore_on_launch_starts_loopback_and_gates_lan` (`2b226cc`): the
/// loopback snapshot row starts at boot, the LAN one waits for its
/// confirm, and the one switched off for launch stays stopped with its
/// switch off.
#[test]
fn restore_on_launch_starts_loopback_and_gates_lan() {
    // The suite's own base: outside the reserved engine-bridge ranges.
    let mut store = library_at(10851);
    let rows = store.list().expect("rows");
    let by_name = |name: &str| {
        rows.iter()
            .find(|row| row.name == name)
            .expect(name)
            .clone()
    };
    let (loopback, lan, stopped) = (by_name("Alpha"), by_name("Beta"), by_name("Gamma"));
    // Alpha and Beta were serving at the last exit, so their switches are
    // on, as Start leaves them; Gamma was switched off for launch.
    store.set_enabled(&loopback.id, true).expect("flag sets");
    store.set_enabled(&lan.id, true).expect("flag sets");
    store.set_enabled(&stopped.id, false).expect("flag clears");
    store.set_restore_running(true).expect("opt-in writes");
    store
        .save_running_snapshot(&[
            loopback.id.clone(),
            lan.id.clone(),
            stopped.id.clone(),
            "9999".to_owned(),
        ])
        .expect("snapshot writes");

    let (mut worker, _) = worker_over(store);
    let Msg::Rows(reply) = worker.exec(Job::Load) else {
        panic!("the first list replies with rows");
    };
    assert!(
        worker.engine.is_running(&loopback.id),
        "the loopback snapshot row restores at boot"
    );
    assert!(
        !worker.engine.is_running(&lan.id),
        "the LAN snapshot row waits for its confirm"
    );
    assert!(
        !worker.engine.is_running(&stopped.id),
        "a snapshot row switched off for launch stays stopped"
    );
    let restored = reply
        .restored
        .as_deref()
        .expect("the first list carries the restore");
    assert_eq!(restored.started, std::slice::from_ref(&loopback.id));
    assert_eq!(restored.failed, Vec::<String>::new());
    assert_eq!(
        restored
            .gated
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        [lan.id.as_str()],
        "the LAN row is the one the confirm names"
    );
    let held = worker
        .library
        .as_ref()
        .and_then(|l| l.as_ref().ok())
        .expect("library");
    assert!(
        !held
            .get(&stopped.id)
            .expect("row")
            .expect("it is there")
            .enabled,
        "launch restore never turns the switch back on"
    );

    // The reply lands the confirm for the gated row, and Cancel starts it.
    let (mut rt, _) = bare((1100.0, 720.0));
    rt.update_if(|app, tx| apply(app, tx, Msg::Rows(reply)));
    rt.frame(1.0 / 60.0);
    assert!(
        matches!(rt.state.confirm, Some(Confirm::Batch { .. })),
        "the LAN confirm opens with the reply"
    );
    assert!(
        !rt.state.running.contains(&lan.id),
        "and the LAN row serves nothing yet"
    );
}

/// New: the restore runs once, on the first list, and never again.
#[test]
fn restore_runs_once_on_the_first_list() {
    let (mut worker, _) = worker_over(switched_off_library());
    let Msg::Rows(first) = worker.exec(Job::Load) else {
        panic!("rows")
    };
    assert!(first.restored.is_some(), "the first list carries it");
    let Msg::Rows(later) = worker.exec(Job::Load) else {
        panic!("rows")
    };
    assert!(later.restored.is_none(), "and no later list does");
}

/// New: with the app-wide switch off nothing is restored, whatever the
/// snapshot holds.
#[test]
fn restore_off_restores_nothing() {
    let mut store = library();
    let row = store.list().expect("rows").remove(0);
    store
        .save_running_snapshot(std::slice::from_ref(&row.id))
        .expect("snapshot writes");
    let (mut worker, _) = worker_over(store);
    let Msg::Rows(reply) = worker.exec(Job::Load) else {
        panic!("rows")
    };
    let restored = reply.restored.expect("carried");
    assert!(restored.started.is_empty() && restored.gated.is_empty());
    assert!(!worker.engine.is_running(&row.id));
}

// --- The launch switch, as Start and Stop write it -------------------------

/// New (`2b226cc`'s other half): Start turns a config's switch on and Stop
/// turns it off, so the switch records what the user means to keep
/// serving. This interface had no writer for it before.
#[test]
fn start_turns_the_switch_on_and_stop_turns_it_off() {
    let mut h = Harness::new(switched_off_library());
    h.load();
    let row = h.row("Alpha");
    assert!(!h.row("Alpha").enabled, "it starts switched off");

    h.rt.update(|app, _| app.start(row.clone()));
    h.run_jobs();
    assert!(
        h.rt.state.running.contains(&row.id),
        "the engine started it: {}",
        status_text(&h.rt)
    );
    assert!(
        h.row("Alpha").enabled,
        "Start switches it on for launch, and the window's row says so"
    );
    // What the user reads: the inspector's own line, after the row is
    // selected and the pane is open.
    h.click(&format!("row-{}", row.id));
    h.rt.update(|app, _| app.inspector.set_open(true));
    settle(&mut h.rt, 60);
    let shown =
        h.rt.elements()
            .into_iter()
            .find(|e| {
                e.key.as_deref() == Some("value")
                    && e.path
                        .split('/')
                        .any(|segment| segment == "route-auto-start")
                    && !e.exiting
            })
            .and_then(|e| e.text)
            .unwrap_or_default();
    assert_eq!(shown, "On", "the inspector reads the store's row");

    h.rt.update(|app, _| app.stop(&row.id));
    h.run_jobs();
    assert!(!h.row("Alpha").enabled, "and Stop switches it off");
}

// --- One instance ----------------------------------------------------------

/// New: the quit's job stops every endpoint and writes what serves as
/// nothing, so the next launch's restore brings nothing back. It is one
/// job: nothing can start between the stop and the snapshot.
#[test]
fn the_quit_job_stops_everything_and_clears_the_snapshot() {
    let mut store = library_at(10861);
    let rows = store.list().expect("rows");
    for row in &rows {
        store.set_enabled(&row.id, true).expect("flag sets");
    }
    store
        .save_running_snapshot(&rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>())
        .expect("snapshot writes");
    let (mut worker, _) = worker_over(store);
    // Three of the four serve, as a session about to quit does.
    let serving: Vec<ProxyConfig> = rows
        .iter()
        .filter(|row| row.name != "Delta")
        .cloned()
        .collect();
    for row in &serving {
        worker
            .engine
            .start_one_confirmed(row)
            .expect("the fake starts the row");
    }
    assert_eq!(worker.engine.running_count(), 3);
    let Msg::Rows(reply) = worker.exec(Job::Load) else {
        panic!("rows");
    };
    assert_eq!(reply.running.len(), 3, "the library read agrees");

    let Msg::Quitting {
        serving: left,
        snapshot_refused,
    } = worker.exec(Job::Quit)
    else {
        panic!("the quit replies as one");
    };
    assert!(left.is_empty(), "nothing was left serving: {left:?}");
    assert!(
        snapshot_refused.is_none(),
        "the snapshot wrote: {snapshot_refused:?}"
    );
    assert_eq!(worker.engine.running_count(), 0, "every endpoint stopped");
    let held = worker
        .library
        .as_ref()
        .and_then(|library| library.as_ref().ok())
        .expect("the library is open");
    assert!(
        held.load_running_snapshot().is_empty(),
        "the snapshot holds nothing, so a restore brings nothing back"
    );
    // The switches stay as the user left them: a quit is not a Stop.
    for row in &rows {
        assert!(
            held.get(&row.id)
                .expect("row")
                .expect("it is there")
                .enabled,
            "{} keeps its own switch through a quit",
            row.name
        );
    }
}

// --- The clean-exit mark ----------------------------------------------------

/// The file store's own folder, unique per test, for the tests that prove
/// what a quit writes beside the library. The suite's stores are in memory;
/// these two need a real directory to read.
fn file_store(base: &str) -> (Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("manyproxy-t84-{base}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the temp folder is made");
    let path = dir.join("library.db");
    let store = Store::open_file(&path).expect("the file store opens");
    (store, dir)
}

/// Old `t84_clean_quit_flags_last_clean_exit`: the full quit path — the
/// worker stops every endpoint, writes the snapshot and, all engines
/// stopped clean, marks the session's exit as orderly. The mark lives in
/// the store's meta: the old `running.marker` sibling file is gone, and
/// nothing writes a file for this.
#[test]
fn t84_clean_quit_flags_last_clean_exit() {
    let (mut store, dir) = file_store("quit");
    store
        .add(NewConfig {
            name: "Solo".to_owned(),
            protocol: "shadowsocks".to_owned(),
            params: Secret::new(SS_PARAMS),
            group: "default".to_owned(),
            bind_ip: "127.0.0.1".to_owned(),
            port: "10891".to_owned(),
        })
        .expect("the row adds");
    let rows = store.list().expect("rows");
    for row in &rows {
        store.set_enabled(&row.id, true).expect("flag sets");
    }
    let (mut worker, _) = worker_over(store);
    let row = rows[0].clone();
    worker
        .engine
        .start_one_confirmed(&row)
        .expect("the fake starts the row");
    assert_eq!(worker.engine.running_count(), 1);

    let Msg::Quitting {
        serving: left,
        snapshot_refused,
    } = worker.exec(Job::Quit)
    else {
        panic!("the quit replies as one");
    };
    assert!(left.is_empty(), "every endpoint stopped: {left:?}");
    assert!(
        snapshot_refused.is_none(),
        "the snapshot wrote: {snapshot_refused:?}"
    );
    let held = worker
        .library
        .as_ref()
        .and_then(|library| library.as_ref().ok())
        .expect("the library is open");
    assert!(
        held.last_clean_exit(),
        "an orderly quit marks the exit clean"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Old `t84_boot_assumes_dirty_until_quits_cleanly`: a store with no meta
/// yet — a fresh install, a legacy library — reads as unclean, so a boot
/// after it never trusts a snapshot it finds.
#[test]
fn t84_boot_assumes_dirty_until_quits_cleanly() {
    let store = Store::open_in_memory().expect("in-memory store opens");
    assert!(
        !store.last_clean_exit(),
        "no meta at all is an unclean exit, never a clean one"
    );
}

/// Old `t84_unclean_boot_with_running_snapshot_toasts_once`: the mark says
/// the last exit was not orderly and the snapshot still names configs, so
/// the first list's reply carries the count and the window raises exactly
/// one warning toast. A later list carries none: the notice is per-boot,
/// never persisted.
#[test]
fn t84_unclean_boot_with_running_snapshot_toasts_once() {
    let mut store = library();
    store.set_restore_running(true).expect("opt-in writes");
    // No clean-exit mark was ever written by this store: the boot reads it
    // dirty, as a kill or crash leaves it.
    let rows = store.list().expect("rows");
    let ids: Vec<String> = rows.iter().map(|row| row.id.clone()).collect();
    store.save_running_snapshot(&ids).expect("snapshot writes");
    let (mut worker, _) = worker_over(store);
    let Msg::Rows(first) = worker.exec(Job::Load) else {
        panic!("rows");
    };
    assert_eq!(
        first.unclean_exit_snapshot,
        Some(ids.len()),
        "the first reply carries the snapshot's count"
    );

    // The window shows it once, as one warning toast.
    let (mut rt, _) = bare((1100.0, 720.0));
    rt.update_if(|app, tx| apply(app, tx, Msg::Rows(first)));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.toasts.len(),
        1,
        "exactly one unclean-exit toast: {}",
        rt.state.toasts.len()
    );
    let toast = rt.state.toasts.entries()[0].options.clone();
    assert_eq!(toast.key.as_deref(), Some("unclean-exit"));
    assert!(
        toast.message.contains(&ids.len().to_string()),
        "the count is named: {}",
        toast.message
    );

    // The second list carries no notice: per-boot, never again this boot.
    let Msg::Rows(later) = worker.exec(Job::Load) else {
        panic!("rows");
    };
    assert_eq!(
        later.unclean_exit_snapshot, None,
        "a later list never raises the notice again"
    );
    rt.update_if(|app, tx| apply(app, tx, Msg::Rows(later)));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.toasts.len(),
        1,
        "and the window still shows the one toast"
    );
}

/// New: the v8 migration left its note in the meta, so the first list's
/// reply carries the removal once: one warning toast naming the count and
/// the backup. The worker spends the note on that read, so a second list
/// raises nothing and the key reads empty.
#[test]
fn the_upgrade_notice_names_the_removal_once() {
    let mut store = library();
    store
        .set_meta(
            Store::META_UPGRADE_REMOVED_ROWS_V8,
            r#"{"custom-config":2,"extra-core":1,"backup":"C:\\x\\library.db.bak-1"}"#,
        )
        .expect("the note writes");
    let (mut worker, _) = worker_over(store);
    let Msg::Rows(first) = worker.exec(Job::Load) else {
        panic!("rows");
    };
    assert_eq!(
        first.upgrade_removed_rows,
        Some((3, "C:\\x\\library.db.bak-1".to_owned())),
        "the first reply carries the count and the backup path"
    );

    let (mut rt, _) = bare((1100.0, 720.0));
    rt.update_if(|app, tx| apply(app, tx, Msg::Rows(first)));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.toasts.len(),
        1,
        "exactly one removal toast: {}",
        rt.state.toasts.len()
    );
    let toast = rt.state.toasts.entries()[0].options.clone();
    assert_eq!(toast.kind, ToastKind::Warning);
    assert_eq!(toast.key.as_deref(), Some("upgrade-removed-rows"));
    assert_eq!(
        toast.message,
        "The upgrade removed 3 configs that held another engine's config (mihomo is the one engine now). A backup of the library was taken first. Backup: C:\\x\\library.db.bak-1"
    );
    assert!(
        toast_words(&rt).contains("removed 3 configs"),
        "the window shows it: {}",
        toast_words(&rt)
    );

    // The note is spent: a later list never raises the notice again.
    let Msg::Rows(later) = worker.exec(Job::Load) else {
        panic!("rows");
    };
    assert_eq!(
        later.upgrade_removed_rows, None,
        "a later list never raises the notice again"
    );
    let held = worker
        .library
        .as_ref()
        .and_then(|library| library.as_ref().ok())
        .expect("the library is open");
    assert_eq!(
        held.get_meta(Store::META_UPGRADE_REMOVED_ROWS_V8)
            .expect("the meta reads")
            .as_deref(),
        Some(""),
        "the key is emptied, so the next boot reads nothing either"
    );
    rt.update_if(|app, tx| apply(app, tx, Msg::Rows(later)));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.toasts.len(),
        1,
        "and the window still shows the one toast"
    );
}

/// New: a note a user should not hear raises nothing: one that removed
/// nothing, one that does not parse, and one that names no counts.
#[test]
fn an_unreadable_removal_note_raises_no_notice() {
    assert_eq!(
        upgrade_removed_rows(r#"{"custom-config":2,"extra-core":1,"backup":""}"#),
        Some((3, String::new())),
        "no backup is an empty path, not a sentence"
    );
    for raw in [
        r#"{"custom-config":0,"extra-core":0,"backup":"C:\\x\\library.db.bak-1"}"#,
        r#"{"custom-config":2}"#,
        r#"{"custom-config":"two","extra-core":1}"#,
        r#"not json"#,
        "",
    ] {
        assert_eq!(upgrade_removed_rows(raw), None, "{raw:?}");
    }
}

/// Old `t84_clean_boot_never_toasts_even_with_snapshot`: the last exit was
/// an orderly one, so a snapshot it left (a quit writes an empty one, but
/// any marks the next boot tolerates) raises nothing.
#[test]
fn t84_clean_boot_never_toasts_even_with_snapshot() {
    let mut store = library();
    store.set_restore_running(true).expect("opt-in writes");
    store.set_last_clean_exit(true).expect("the mark sets");
    let rows = store.list().expect("rows");
    let ids: Vec<String> = rows.iter().map(|row| row.id.clone()).collect();
    store.save_running_snapshot(&ids).expect("snapshot writes");
    let (mut worker, _) = worker_over(store);
    let Msg::Rows(first) = worker.exec(Job::Load) else {
        panic!("rows");
    };
    assert_eq!(
        first.unclean_exit_snapshot, None,
        "a clean exit names nothing to be warned about"
    );
    let (mut rt, _) = bare((1100.0, 720.0));
    rt.update_if(|app, tx| apply(app, tx, Msg::Rows(first)));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.toasts.is_empty(),
        "no toast after a clean exit: {:?}",
        rt.state
            .toasts
            .entries()
            .iter()
            .map(|e| e.options.message.clone())
            .collect::<Vec<_>>()
    );
}

/// Old `t84_no_marker_file_ever_written`: the mark and the snapshot live in
/// the store's meta, so a quit and a boot leave no `running.marker` beside
/// the library — the store replaced the file.
#[test]
fn t84_no_marker_file_ever_written() {
    let (mut store, dir) = file_store("marker");
    let rows = store.list().expect("rows");
    let ids: Vec<String> = rows.iter().map(|row| row.id.clone()).collect();
    store.save_running_snapshot(&ids).expect("snapshot writes");
    store.set_last_clean_exit(false).expect("the mark sets");
    let (mut worker, _) = worker_over(store);
    let Msg::Rows(_) = worker.exec(Job::Load) else {
        panic!("rows");
    };
    let _ = worker.exec(Job::Quit);
    let left: Vec<String> = std::fs::read_dir(&dir)
        .expect("the folder reads")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !left.iter().any(|name| name.contains("marker")),
        "no marker file beside the library: {left:?}"
    );
    assert_eq!(
        left.iter().filter(|name| name.ends_with(".db")).count(),
        1,
        "the library file is all there is: {left:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// New: a second launch focuses the first. The kit's single instance
/// cannot be driven headless, so the function that handles the second
/// launch's signal is tested, and the real second launch is unverified.
#[test]
fn a_second_launch_focuses_the_first() {
    let (mut rt, _) = bare((1100.0, 720.0));
    assert!(!rt.state.show_window, "nothing asked to show");
    let mut handled = false;
    rt.update(|app, tx| handled = lifetime::on_reopen(app, true, tx));
    assert!(handled, "the app says it handled the reopen");
    assert!(
        rt.state.show_window,
        "and asked for its window to come forward"
    );
}

// --- Links ----------------------------------------------------------------

/// New: an add link opens one confirm and adds on its yes. A link arrives
/// from outside the app, so it is never written at once.
#[test]
fn an_add_link_opens_one_confirm_and_adds_on_its_yes() {
    let mut h = Harness::new(Store::open_in_memory().expect("in-memory store opens"));
    h.load();
    // A real share link, as Share makes one: one VLESS config.
    let link = manyproxy_core::share_link_for_config(
        "vless",
        "From a link",
        r#"{"type":"vless","server":"a.example.com","server_port":443,"uuid":"11111111-2222-4333-8444-555555555555"}"#,
    );
    assert!(link.starts_with("manyproxy://add/"), "{link}");

    h.rt.update(|app, tx| lifetime::on_open_url(app, &link, tx));
    h.frame();
    settle(&mut h.rt, 60);
    assert!(
        h.rt.state.preview.is_some(),
        "the link opens the import preview, not a direct write"
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "and nothing is sent before its yes"
    );
    assert_eq!(h.rt.state.rows.len(), 0, "and nothing is added yet");
    // The window is asked to come forward with the preview, and the frame
    // has already carried that out: `poll_lifetime` takes the flag.
    let dialog =
        h.rt.elements()
            .into_iter()
            .find(|e| e.role == "dialog" && !e.exiting)
            .expect("one confirm");
    assert_eq!(dialog.label.as_deref(), Some("Import configs"));
    assert_eq!(
        h.rt.elements()
            .into_iter()
            .filter(|e| e.role == "dialog" && !e.exiting)
            .count(),
        1,
        "exactly one"
    );

    // Cancel writes nothing.
    h.click("import-cancel");
    settle(&mut h.rt, 60);
    assert!(h.rt.state.preview.is_none(), "Cancel closes it");
    assert!(h.jobs.try_recv().is_err(), "and sends nothing");
    assert_eq!(h.rt.state.rows.len(), 0);

    // The yes: one import, and the config lands.
    h.rt.update(|app, tx| lifetime::on_open_url(app, &link, tx));
    h.frame();
    settle(&mut h.rt, 60);
    h.click("import-commit");
    let job = h
        .jobs
        .try_recv()
        .expect("the yes sends the import to the worker");
    assert!(matches!(job, Job::Import { .. }), "exactly one: an import");
    // Run that job, and the read-back its reply queues, as the worker does.
    let reply = h.worker.exec(job);
    h.rt.update_if(|app, tx| apply(app, tx, reply));
    h.frame();
    h.run_jobs();
    let stored: Vec<String> = h
        .worker
        .library
        .as_ref()
        .and_then(|library| library.as_ref().ok())
        .expect("the library is open")
        .list()
        .expect("rows")
        .into_iter()
        .map(|row| row.name)
        .collect();
    assert_eq!(
        stored,
        ["From a link"],
        "one config is written to the store"
    );
    assert!(
        h.rt.state.rows.iter().any(|row| row.name == "From a link"),
        "the config is in the library: app={:?} store={stored:?}; the reply said {:?}",
        h.rt.state
            .rows
            .iter()
            .map(|row| &row.name)
            .collect::<Vec<_>>(),
        status_text(&h.rt)
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "and nothing else was sent after the library was read back"
    );
}

/// New: a link that is not an add link is refused by name and adds nothing.
#[test]
fn a_link_that_is_not_an_add_link_is_refused() {
    for refused in [
        "https://example.com/add/x",
        "manyproxy://addsub/x",
        "manyproxy://route/x",
        "manyproxy://x",
        "manyproxy://ADDER/x",
        "manyproxy://add/ x",
        "manyproxy://add/\nx",
    ] {
        assert!(lifetime::add_link_text(refused).is_none(), "{refused:?}");
    }
    // The app's own scheme, and only the add path. A bare `add` with no
    // payload is the path and nothing to add: the intake refuses it, by
    // name, once it parses nothing. Whitespace around a link is the
    // shell's, not the link's, and is trimmed; whitespace inside one is
    // not a link at all.
    for accepted in [
        "manyproxy://add/x",
        "MANYPROXY://add/x",
        "manyproxy://add/x?y=1",
        "manyproxy://add",
        " manyproxy://add/x ",
    ] {
        assert!(lifetime::add_link_text(accepted).is_some(), "{accepted:?}");
    }
}

// --- Updates ---------------------------------------------------------------

/// New: there is no update check, and nothing fetches a feed.
#[test]
fn no_update_check_exists_and_nothing_fetches_a_feed() {
    let source = [
        include_str!("lib.rs"),
        include_str!("settings.rs"),
        include_str!("update.rs"),
        include_str!("update/fetch.rs"),
        include_str!("lifetime.rs"),
        include_str!("tray.rs"),
    ]
    .join("\n");
    // No release feed is read, and no check is made. The one word that
    // stays is the legacy store key a carried-over library holds, which
    // this build reads for that day and writes never.
    let without_legacy = source.replace("passive_update_check", "");
    for word in [
        "release_feed",
        "check_for_updates",
        "update_check",
        "releases.json",
        "latest.json",
        "fetch_release",
    ] {
        assert!(!without_legacy.contains(word), "the crate still has {word}");
    }
    // The one fetch there is takes a subscription's URL and nothing else.
    assert!(source.contains("fn fetch_subscription("));
    // And the Settings page offers no control named for a check.
    assert!(
        settings::CARDS
            .iter()
            .all(|card| !card.name().to_lowercase().contains("update")),
        "no card is named for an update check"
    );
}

// --- Notifications ---------------------------------------------------------

/// New: a notification is sent for a batch's result and a failed config,
/// and nothing else.
#[test]
fn a_notification_is_sent_for_a_batch_result_and_a_failed_config_and_nothing_else() {
    let (mut rt, _) = bare((1100.0, 720.0));
    // Hidden: the two events are worth a notification. No run has a
    // notification area in this build, so each lands as a decision.
    rt.update(|app, _| {
        notify::consider(
            app,
            notify::Event::BatchResult,
            "Started 2 of 3".to_owned(),
            false,
        );
        notify::consider(
            app,
            notify::Event::FailedConfig,
            "Alpha did not start".to_owned(),
            false,
        );
    });
    let posted: Vec<&str> = rt.state.posted.0.iter().map(|n| n.id).collect();
    assert_eq!(posted, ["batch-result", "failed-config"]);
    assert_eq!(rt.state.posted.0[0].title, "ManyProxy");
    assert_eq!(rt.state.posted.0[0].body, "Started 2 of 3");
    assert_eq!(rt.state.posted.0[1].body, "Alpha did not start");

    // Visible: the window shows its own toast, and nothing is decided.
    let before = rt.state.posted.0.len();
    rt.update(|app, _| {
        notify::consider(app, notify::Event::BatchResult, "x".to_owned(), true);
    });
    assert_eq!(
        rt.state.posted.0.len(),
        before,
        "a visible window gets none"
    );
}

/// Old `visible_window_never_notifies_and_keeps_the_budget`, for this
/// build's one rule: a visible window never notifies.
#[test]
fn visible_window_never_notifies() {
    assert!(!notify::should_notify(true));
    assert!(notify::should_notify(false));
}

// --- The taskbar -----------------------------------------------------------

/// Old `progress_state`, for what the kit can draw: a test in flight is
/// busy, failing rows are an error, and nothing is no bar.
#[test]
fn the_taskbar_shows_a_test_in_flight_and_failing_rows() {
    let mut rt = runtime_at((1100.0, 720.0));
    rt.update(|app, _| {
        scene_running(app);
        app.running.clear();
        app.crashed.clear();
        app.testing = false;
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(
        tray::TaskbarState::of(&rt.state),
        tray::TaskbarState {
            progress: rune::TaskbarProgress::None,
            failing: 0,
        },
        "at rest the button says nothing"
    );
    assert_eq!(
        tray::TaskbarState::of(&rt.state).taskbar().count(),
        0,
        "and wears no badge"
    );

    // A test in flight: work with no known end.
    rt.update(|app, _| app.testing = true);
    assert_eq!(
        tray::TaskbarState::of(&rt.state).progress,
        rune::TaskbarProgress::Busy
    );
    rt.update(|app, _| app.testing = false);

    // Failing rows: the bar is the error state and the badge the count.
    rt.update(|app, _| {
        app.crashed = ["1", "3", "5"].iter().map(|id| (*id).to_owned()).collect();
    });
    rt.frame(1.0 / 60.0);
    let state = tray::TaskbarState::of(&rt.state);
    assert_eq!(state.progress, rune::TaskbarProgress::Error);
    assert_eq!(state.failing, 3);
    let taskbar = state.taskbar();
    assert_eq!(taskbar.count(), 3, "the badge counts the failing rows");
    assert_eq!(
        taskbar.shown_progress(),
        rune::TaskbarProgress::Error,
        "and the bar is the error state"
    );
}

/// Old `thumb_states_follow_engine_state`, for a kit with no thumbnail
/// toolbar: the tray's menu is where those verbs live now, and each is one
/// the engine bar already has.
#[test]
fn the_trays_verbs_are_the_engine_bars_own() {
    // Start all and Stop all through the tray bring the window forward and
    // take the engine bar's path: Stop all keeps its confirm.
    let mut h = Harness::new(library());
    h.load();
    h.rt.update(|app, _| {
        app.engine = Engine::Ready;
        app.running = app.rows.iter().map(|row| row.id.clone()).collect();
        app.sync();
    });
    h.frame();
    h.rt.update(|app, _| {
        tray::tray_event(
            app,
            &rune::TrayEvent::Menu("tray-stop-all".into()),
            &windowless(),
        );
    });
    h.frame();
    assert!(
        h.jobs.try_recv().is_err(),
        "Stop all from the tray asks before it stops anything"
    );
    assert!(
        matches!(h.rt.state.confirm, Some(Confirm::StopAll { .. })),
        "the engine bar's own confirm"
    );
    // Show asks for the window and sends nothing.
    h.rt.update(|app, _| {
        tray::tray_event(
            app,
            &rune::TrayEvent::Activate { token: None },
            &windowless(),
        );
    });
    assert!(h.jobs.try_recv().is_err(), "Show sends nothing");
}

// --- The quit confirm's element tree --------------------------------------

/// New: the quit confirm, three serving and named, as the tree reports it.
#[test]
fn the_quit_confirm_tree_names_three_serving() {
    let mut rt = runtime_at((1100.0, 720.0));
    rt.update(|app, _| scene(app, "quit-confirm"));
    rt.frame(1.0 / 60.0);
    settle(&mut rt, 120);
    let dialog = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "dialog" && !e.exiting)
        .expect("the confirm");
    assert_eq!(dialog.label.as_deref(), Some("Quit ManyProxy?"));
    let description = dialog.description.clone().unwrap_or_default();
    assert_eq!(
        description,
        "Quitting stops 3 serving configs: \"Amsterdam edge\", \"London gateway\", \"Singapore relay\". Stop them and quit?"
    );
    // Its controls under the dialog, in order: the kit's own header close,
    // then Cancel, then the verb.
    let under: Vec<(String, String)> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.starts_with(&dialog.path) && e.role == "button")
        .map(|e| {
            (
                e.key.clone().unwrap_or_default(),
                e.label.clone().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        under,
        [
            ("close".to_owned(), "Close".to_owned()),
            ("quit-confirm-cancel".to_owned(), "Cancel".to_owned()),
            (
                "quit-confirm-quit".to_owned(),
                "Stop all and quit".to_owned()
            ),
        ]
    );
    assert_eq!(rt.presented_focus_key(), Some("quit-confirm-cancel"));
    // The engine bar never moves under it.
    assert_eq!(
        rect(&rt, "engine-bar"),
        [0.0, 680.0, 1100.0, engine_bar::HEIGHT]
    );
}

// --- The window's shape: seed, save, settle ---------------------------------

/// The rectangle core stores, in points.
fn geometry_at(x: f32, y: f32, width: f32, height: f32) -> WindowGeometry {
    WindowGeometry {
        x,
        y,
        width,
        height,
    }
}

/// The banner's words, as the tree shows them this frame.
fn banner_words(rt: &Runtime<App>) -> String {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.contains("banner"))
        .filter_map(|e| e.text)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Old `t82_app_options_seeds_stored_geometry`, adapted to what a headless
/// runtime can prove: the runtime's window is virtual, so the size a real
/// window opens at is a real window's to prove. What the harness can prove
/// is the plumbing: `run()` reads the store's meta before the store opens
/// (`Store::peek_meta_readonly`), and the seed it applies through
/// `window_placement` is the stored rectangle, clamped by core's own read.
/// A real launch reads the same payload back from the same file.
#[test]
fn t82_app_options_seeds_stored_geometry() {
    let stored = geometry_at(320.0, 180.0, 1280.0, 900.0);

    // The in-memory round trip: the payload `run()` reads is the store's
    // meta, and the seed is that rectangle whole.
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    store.set_window_geometry(stored).expect("geometry writes");
    let meta = store
        .get_meta(Store::META_GEOMETRY)
        .expect("meta reads")
        .expect("the geometry meta row");
    assert_eq!(
        seed_geometry(Some(meta)),
        Some(stored),
        "the seed is the stored rectangle, sane by core's own read"
    );

    // The file round trip, the shape a real launch reads.
    let (mut file, dir) = file_store("geometry-seed");
    file.set_window_geometry(stored).expect("geometry writes");
    let meta = Store::peek_meta_readonly(&dir.join("library.db"), Store::META_GEOMETRY);
    assert_eq!(
        seed_geometry(meta),
        Some(stored),
        "a real launch reads the same rectangle back"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Old `t82_default_bounds_when_meta_absent_or_corrupt`: absent meta keeps
/// the spec's own default — fixed 1100x720, which the OS centers on open —
/// and so does a payload that cannot be made sane. A sane payload below
/// core's minimums clamps up to them, never down to nothing.
#[test]
fn t82_default_bounds_when_meta_absent_or_corrupt() {
    // Absent: no meta row at all, the fresh-install shape.
    assert_eq!(
        seed_geometry(None),
        None,
        "absent meta keeps the spec's default"
    );
    // Corrupt: not JSON, JSON that is not the object, an object with a hole
    // in it, and a non-finite number. Each reads as none, never as a half
    // rectangle.
    for raw in [
        "not json at all",
        "[320, 180, 1280, 900]",
        r#"{"x":320,"y":180,"width":1280}"#,
    ] {
        assert_eq!(
            seed_geometry(Some(raw.to_owned())),
            None,
            "corrupt meta reads as none: {raw}"
        );
    }
    // The clamps: size bottoms out at the minimums, position at the box.
    let tiny = seed_geometry(Some(
        r#"{"x":-5000,"y":9000,"width":40,"height":40}"#.to_owned(),
    ))
    .expect("a tiny rectangle is still geometry");
    assert_eq!(tiny.width, WindowGeometry::MIN_WIDTH);
    assert_eq!(tiny.height, WindowGeometry::MIN_HEIGHT);
    assert_eq!(tiny.x, WindowGeometry::POSITION_MIN, "x leaves the box");
    assert_eq!(tiny.y, 9000.0, "y inside the box is kept as it stands");
}

/// New: the geometry save job lands in the store the worker holds, and a
/// refused write comes back as the reply's error, which the app raises as
/// the folder's standing banner.
#[test]
fn the_geometry_save_job_writes_the_store() {
    let (mut worker, _) = worker_over(Store::open_in_memory().expect("in-memory store opens"));
    let stored = geometry_at(512.0, 256.0, 1400.0, 860.0);
    let Msg::GeometrySaved { error } = worker.exec(Job::SaveGeometry { geometry: stored }) else {
        panic!("the geometry job replies as one");
    };
    assert!(error.is_none(), "the write landed: {error:?}");
    let held = worker
        .library
        .as_ref()
        .and_then(|library| library.as_ref().ok())
        .expect("the library is open");
    assert_eq!(held.window_geometry(), Some(stored));

    // The folder refuses: the reply carries the refusal, and the banner
    // names the folder.
    worker
        .library
        .as_mut()
        .expect("the library is open")
        .as_mut()
        .expect("the store opens")
        .set_query_only_for_test()
        .expect("the store turns read-only");
    let Msg::GeometrySaved { error } = worker.exec(Job::SaveGeometry {
        geometry: geometry_at(10.0, 10.0, 1200.0, 700.0),
    }) else {
        panic!("the refused geometry job replies as one");
    };
    assert!(error.is_some(), "the refusal comes back");
    let mut rt = runtime_at((1100.0, 720.0));
    rt.update_if(|app, tx| apply(app, tx, Msg::GeometrySaved { error }));
    rt.frame(1.0 / 60.0);
    let words = banner_words(&rt);
    assert!(
        words.contains("data folder"),
        "the banner names the folder: {words}"
    );
}

/// The frame's poll sends one geometry job once the placement has held
/// still, never per frame, and never while the window is maximized: a
/// maximize is not a shape the user chose.
#[test]
fn the_poll_saves_a_settled_placement_once() {
    let (mut rt, jobs) = bare((1100.0, 720.0));
    let placement = rune::WindowPlacement {
        position: (100, 200),
        content_size: (2200, 1440),
        scale: 2.0,
        ..rune::WindowPlacement::default()
    };
    rt.update(|app, _| app.seen_placement = Some(placement));

    // The settle window: one job lands once the placement has held still,
    // the way the panes' save does, and none before it.
    let mut saved = Vec::new();
    for step in 0..60usize {
        rt.frame(step as f64 / 60.0);
        while let Ok(job) = jobs.try_recv() {
            saved.push(job);
        }
        if !saved.is_empty() {
            break;
        }
    }
    assert_eq!(saved.len(), 1, "one settled geometry job");
    let Job::SaveGeometry { geometry } = saved.remove(0) else {
        panic!("the settled shape saves as one geometry job");
    };
    assert_eq!(
        geometry,
        geometry_at(50.0, 100.0, 1100.0, 720.0),
        "physical pixels at scale 2 land as points"
    );

    // The idle frames after it send nothing: a settled shape saves once.
    for step in 0..30usize {
        rt.frame(step as f64 / 60.0);
        assert!(
            jobs.try_recv().is_err(),
            "frame {step}: a settled shape never saves twice"
        );
    }

    // Maximized: the frame is the system's, not the user's choice. The poll
    // sends nothing, whatever the settle window says.
    let mut maximized = placement;
    maximized.maximized = true;
    rt.update(|app, _| app.seen_placement = Some(maximized));
    rt.frame(2.0);
    assert!(
        jobs.try_recv().is_err(),
        "a maximized window's frame is never saved as the shape"
    );
}
