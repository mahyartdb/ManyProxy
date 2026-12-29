//! Import and groups, end to end: the first-run plate, the import
//! preview, a refused link, a refresh that keeps the user's names, a failed
//! refresh that keeps the members, and the rule that nothing fetches unless
//! the user asked.
//!
//! The old names are kept where the behaviour is the old behaviour; each test
//! asserts on the tree and on what the store holds, never on a flag alone.

use manyproxy_core::Store;
use rune::Runtime;

use super::dialog_tests::{built, dialogs, element, texts_under, toast_words};
use super::*;

const LINK_A: &str = "vless://11111111-2222-4333-8444-555555555555@a.example.com:443#alpha";
const LINK_B: &str = "vless://22222222-3333-4444-8555-666666666666@b.example.com:443#beta";
const LINK_C: &str = "vless://33333333-4444-4555-8666-777777777777@c.example.com:443#gamma";

/// A harness over an empty library, loaded as the worker loads it: the plate
/// is up.
fn empty() -> Harness {
    let mut h = Harness::new(Store::open_in_memory().expect("in-memory store opens"));
    h.load();
    h
}

/// The plate's report line, as the tree shows it.
fn report(rt: &Runtime<App>) -> String {
    texts_under(rt, "first-run-report").join(" ")
}

/// Pastes `text` into the plate's field and presses Paste. The field takes
/// the keyboard on the first empty reply; the paste goes to what has focus.
/// The kit keys a field's inner editor `input`, so the field is the one
/// whose path runs through the paste control.
fn paste_and_press(h: &mut Harness, text: &str) {
    let focused =
        h.rt.elements()
            .into_iter()
            .find(|e| e.focused && !e.exiting)
            .unwrap_or_else(|| panic!("something has the keyboard"));
    assert!(
        focused.path.contains("first-run-paste"),
        "the paste field has the keyboard: {}",
        focused.path
    );
    h.rt.paste(text);
    h.frame();
    assert_eq!(
        h.rt.state.plate.edit.text, text,
        "the paste landed in the plate's field"
    );
    h.click("first-run-import");
}

/// Runs every job, and every job those land, until the queue is quiet: a
/// refresh hands its body back as a second job.
fn drain(h: &mut Harness) {
    for _ in 0..8 {
        h.run_jobs();
        if h.jobs.try_recv().is_err() {
            return;
        }
    }
    panic!("the job queue never went quiet");
}

/// Scrolls the manager's body until the control `path` names is inside its
/// viewport, the way a user reaches a control below the fold. `path` is the
/// `find`/`scroll_into_view` form (`sub-interval-options/segment1`); `key`
/// is the element's own key (`segment1`), which the tree read needs.
fn reveal_sub(h: &mut Harness, path: &str, key: &str) {
    h.rt.update(|_, tx| tx.scroll_into_view(path.to_owned()));
    h.rt.frame(1.0 / 60.0);
    settle(&mut h.rt, 120);
    let viewport = element(&h.rt, "sub-scroll").rect;
    let rect = element(&h.rt, key).rect;
    assert!(
        rect[1] >= viewport[1] - 0.5 && rect[1] + rect[3] <= viewport[1] + viewport[3] + 0.5,
        "{path} is scrolled into view: {rect:?} in {viewport:?}"
    );
}

// --- The first-run plate ---------------------------------------------------

/// New: twenty links pasted in, `20 configs imported` out, and no dialog.
#[test]
fn the_first_run_plate_pastes_and_reports_the_count() {
    let mut h = empty();
    assert!(built(&h.rt, "first-run-plate"), "the plate is up");
    assert!(built(&h.rt, "first-run-promise"), "and carries the promise");
    assert!(!built(&h.rt, "controls"), "no filter row");
    assert!(!built(&h.rt, "table"), "no table header");
    assert!(!built(&h.rt, "start-stop"), "and no Start");

    let twenty: String = (1..=20)
        .map(|n| format!("vless://11111111-2222-4333-8444-{n:012}@n{n}.example.com:443#n{n}\n"))
        .collect();
    paste_and_press(&mut h, &twenty);
    drain(&mut h);

    assert_eq!(
        dialogs(&h.rt),
        0,
        "no dialog: a clean paste imports directly"
    );
    // The plate gives way to the table, so the count is said in the toast;
    // the plate keeps its report for the library that is still empty.
    assert_eq!(h.rt.state.rows.len(), 20, "twenty rows in the library");
    assert!(
        toast_words(&h.rt).contains("20 configs imported"),
        "{}",
        toast_words(&h.rt)
    );
    assert!(
        h.rt.state.rows.iter().all(|row| row.group == "default"),
        "a paste lands in the default group: {:?}",
        h.rt.state
            .rows
            .iter()
            .map(|row| row.group.clone())
            .collect::<Vec<_>>()
    );
    assert!(
        h.rt.state
            .rows
            .iter()
            .all(|row| !h.rt.state.running.contains(&row.id)),
        "nothing was started: an import never pulls a lever"
    );
    assert!(
        !built(&h.rt, "first-run-plate"),
        "the plate gives way to the table"
    );
    assert!(built(&h.rt, "table"), "and the table is up");
}

/// New: one link pasted twice is one row and one duplicate, said as such.
/// The count is what the store wrote, never what the paste parsed to.
#[test]
fn the_plate_counts_what_the_store_wrote() {
    let mut h = empty();
    paste_and_press(&mut h, &format!("{LINK_A}\n{LINK_A}"));
    drain(&mut h);
    assert_eq!(h.rt.state.rows.len(), 1, "one row, not two");
    assert!(
        toast_words(&h.rt).contains("1 config imported."),
        "{}",
        toast_words(&h.rt)
    );
    assert!(
        toast_words(&h.rt).contains("1 was already in the library."),
        "{}",
        toast_words(&h.rt)
    );
    // The facts the plate would say, were the library still empty: the state
    // carries them, and the paste field is cleared with the plate gone.
    let report = h.rt.state.plate.report.clone().expect("a report");
    assert_eq!(
        report,
        crate::first_run::Report {
            imported: 1,
            duplicates: 1,
            refused: None,
        }
    );
}

/// Old `tests/library.rs`: the empty library teaches the next step: the
/// promise, the paste field, and the two other ways in.
#[test]
fn t06_empty_library_describer_teaches_next_step() {
    let h = empty();
    let promise = texts_under(&h.rt, "first-run-promise").join(" ");
    assert!(promise.contains("127.0.0.1:<port>"), "{promise}");
    assert!(promise.contains("SOCKS5 and HTTP"), "{promise}");
    assert!(
        promise.contains("Nothing on your system changes"),
        "{promise}"
    );
    let hint = texts_under(&h.rt, "first-run-hint").join(" ");
    assert!(
        hint.contains("vless://") && hint.contains("hysteria2://"),
        "{hint}"
    );
    for key in [
        "first-run-paste",
        "first-run-import",
        "empty-add",
        "empty-import",
    ] {
        assert!(built(&h.rt, key), "{key} is on the plate");
    }
}

/// Old `tests/dialogs.rs`: both intake actions the sentence names sit on the
/// plate and run the handlers the band's buttons run.
#[test]
fn f18_empty_library_offers_add_and_import() {
    let mut h = empty();
    h.click("empty-add");
    settle(&mut h.rt, 120);
    assert!(
        built(&h.rt, "config-dialog-dialog"),
        "Add one by hand opens the editor"
    );
    assert!(built(&h.rt, "config-name"), "on a blank draft");
    h.click("config-cancel");
    settle(&mut h.rt, 120);
    assert_eq!(dialogs(&h.rt), 0);
}

/// New: the build carries Rune's native Open dialog. `FileDialogs::native()`
/// exists only under Rune's `native-file-dialog` feature, so this test does
/// not compile without it: the build gate is red, not green-and-hollow.
///
/// A headless test cannot see the feature at run time: the runtime records a
/// dialog request with or without it, and the refusal for a build without it
/// is made by the window's presenter, which a headless run never reaches.
/// (Checked: `import_a_file_reaches_the_native_open_dialog` passes either
/// way.) This is the test that fails when the feature is dropped.
#[test]
fn the_native_file_dialog_is_compiled_in() {
    fn takes_the_native_dialogs(dialogs: rune::FileDialogs) -> &'static str {
        // Only its type matters: taking it by value proves the constructor
        // exists in this build.
        drop(dialogs);
        "native"
    }
    assert_eq!(
        takes_the_native_dialogs(rune::FileDialogs::native()),
        "native"
    );
}

/// New: `Import a file` asks the system for an Open dialog. The press reaches
/// the runtime's file-dialog request, the one the window hands to the native
/// dialog (`rfd` on Windows and macOS, behind Rune's `native-file-dialog`
/// feature), and the answer comes back through the same callback. The picker
/// itself cannot be driven headless, so this reads the request the product
/// makes and then answers it the way the host delivers a native answer.
#[test]
fn import_a_file_reaches_the_native_open_dialog() {
    let mut h = empty();
    // Before any press there is no request.
    assert!(
        h.rt.file_dialog().is_none(),
        "no dialog is asked for before the press"
    );

    // The plate's button, pressed as a user presses it.
    h.click("empty-import");
    h.frame();

    // The request is a multi-file Open dialog titled for what it is for. This
    // is the same `take_file_dialog` the window's presenter takes and gives
    // to `rfd`; with the feature off the presenter answers it with an error
    // instead, so the request reaching here open is what the feature buys.
    let (kind, title) = {
        let (kind, options) =
            h.rt.file_dialog()
                .expect("the press asked for a file dialog");
        (kind, options.title.clone())
    };
    assert_eq!(kind, rune::FileDialogKind::Open, "an Open dialog");
    assert!(h.rt.file_dialog_multiple(), "several files at once");
    assert_eq!(title, "Import configs", "the dialog says what it is for");
    assert_eq!(dialogs(&h.rt), 0, "a file picker is not a dialog");
    assert!(
        h.jobs.try_recv().is_err(),
        "picking a file imports nothing until a file is picked"
    );

    // The user cancels: nothing is said and nothing is written.
    h.rt.resolve_file_dialog_files(None)
        .expect("the open dialog takes an answer");
    h.frame();
    assert!(h.rt.file_dialog().is_none(), "the request is spent");
    assert_eq!(h.rt.state.rows.len(), 0);
    assert!(h.rt.state.toasts.is_empty(), "a cancel says nothing");

    // The user picks two files: the answer is an intake like any other, so
    // it opens the preview with the files named by their basenames.
    let dir = std::env::temp_dir();
    let first = dir.join("manyproxy-pick-a.txt");
    let second = dir.join("manyproxy-pick-b.txt");
    std::fs::write(&first, LINK_A).expect("the fixture writes");
    std::fs::write(&second, LINK_B).expect("the fixture writes");
    h.click("empty-import");
    h.frame();
    assert!(h.rt.file_dialog().is_some(), "a second press asks again");
    h.rt.resolve_file_dialog_files(Some(vec![first.clone(), second.clone()]))
        .expect("the open dialog takes an answer");
    h.frame();
    assert!(built(&h.rt, "import-dialog-dialog"), "the preview is open");
    assert_eq!(
        texts_under(&h.rt, "import-preview-summary"),
        ["2 configs in 2 files"]
    );
    assert_eq!(
        texts_under(&h.rt, "import-files"),
        ["Files: manyproxy-pick-a.txt, manyproxy-pick-b.txt"]
    );
    let _ = std::fs::remove_file(&first);
    let _ = std::fs::remove_file(&second);
}

/// New: the preview lists the configs it will add, by name, so the user
/// checks what was found and not only how many. Past a screenful the list
/// stops and names how many more there are.
#[test]
fn the_preview_lists_the_configs_it_will_add() {
    let mut h = empty();
    let mut links = String::new();
    for index in 0..10 {
        links.push_str(&format!(
            "vless://11111111-2222-4333-8444-{index:012}@n{index}.example.com:443#edge-{index}\n"
        ));
    }
    let file = std::env::temp_dir().join("manyproxy-import-list-test.txt");
    std::fs::write(&file, links).expect("the fixture writes");
    h.rt.update(|app, _| {
        app.preview = Some(crate::forms::import::Preview::read(
            crate::forms::import::Intake::files(vec![file.clone()]),
        ));
    });
    h.frame();
    assert_eq!(
        texts_under(&h.rt, "import-preview-summary"),
        ["10 configs in manyproxy-import-list-test.txt"]
    );
    let texts: Vec<String> = (0..8)
        .filter_map(|index| {
            h.rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(&format!("import-found-{index}")))
                .and_then(|e| e.text)
        })
        .collect();
    assert_eq!(
        texts,
        (0..8)
            .map(|index| format!("edge-{index}"))
            .collect::<Vec<_>>(),
        "the first eight names are listed, in intake order"
    );
    assert_eq!(
        texts_under(&h.rt, "import-found-more"),
        ["and 2 more configs"],
        "the rest are counted, not listed"
    );
    assert!(
        !built(&h.rt, "import-found-8"),
        "the list stops at eight and never scrolls the dialog"
    );
    let _ = std::fs::remove_file(&file);
}
/// end: one press, one write, the dialog closes, and one toast says so.
#[test]
fn dialog_footer_ok_commits_import_end_to_end() {
    let mut h = empty();
    let file = std::env::temp_dir().join("manyproxy-import-commit-test.txt");
    std::fs::write(&file, LINK_A).expect("the fixture writes");
    h.rt.update(|app, _| {
        app.preview = Some(crate::forms::import::Preview::read(
            crate::forms::import::Intake::files(vec![file.clone()]),
        ));
    });
    h.frame();
    assert!(built(&h.rt, "import-dialog-dialog"), "the preview is open");
    // One file: the summary names it, by its basename.
    assert_eq!(
        texts_under(&h.rt, "import-preview-summary"),
        ["1 config in manyproxy-import-commit-test.txt"]
    );
    assert_eq!(
        texts_under(&h.rt, "import-files"),
        ["Files: manyproxy-import-commit-test.txt"],
        "the file is named by its basename"
    );
    assert!(built(&h.rt, "import-cancel"), "Cancel is there");
    assert_eq!(
        element(&h.rt, "import-commit").label.as_deref(),
        Some("Import")
    );

    h.click("import-commit");
    drain(&mut h);
    assert_eq!(dialogs(&h.rt), 0, "the commit closes the preview");
    assert_eq!(h.rt.state.rows.len(), 1, "one press writes exactly one row");
    assert_eq!(h.rt.state.toasts.len(), 1, "and says so once");
    assert!(
        toast_words(&h.rt).contains("1 config imported"),
        "{}",
        toast_words(&h.rt)
    );
    // An import is a write, never a lever: no job after the import starts
    // or batches anything, and nothing serves.
    assert!(
        h.rt.state.running.is_empty(),
        "an import starts nothing: {:?}",
        h.rt.state.running
    );
    assert!(
        h.jobs.try_recv().is_err(),
        "the import sent no follow-up job"
    );
    let _ = std::fs::remove_file(&file);
}

/// Old `import_commit_selects_and_checks_new_rows`, as 12b row 5 decided it:
/// leave-the-selection-alone. An import commit reloads the library and never
/// touches the set; the "checked" half of the old name is retired by
/// contract, and asserts nothing here.
#[test]
fn import_commit_leaves_the_selection_alone() {
    let mut h = empty();
    let file = std::env::temp_dir().join("manyproxy-import-selection-test.txt");
    std::fs::write(&file, format!("{LINK_A}\n{LINK_B}")).expect("the fixture writes");

    // The selection the user holds while the import commits: the table is up
    // once one row exists, so seed one through the worker's own Add path.
    h.rt.update(|app, _| {
        app.send(Job::Add {
            input: NewConfig {
                name: "Held row".to_owned(),
                protocol: "vless".to_owned(),
                params: Secret::new(
                    r#"{"type":"vless","server":"edge.example.net","server_port":443,"uuid":"3a0c1f2e-9b4d-4c61-8e2f-7d5a0b9c1234"}"#,
                ),
                group: "work".to_owned(),
                bind_ip: "127.0.0.1".to_owned(),
                port: "10811".to_owned(),
            },
        });
    });
    drain(&mut h);
    h.frame();
    assert_eq!(h.rt.state.rows.len(), 1, "the seed landed");
    let held = h.rt.state.rows[0].id.clone();
    let (x, y) = h.rt.find(&format!("row-{held}")).unwrap();
    h.rt.pointer_down(x, y);
    h.rt.pointer_up(x, y);
    h.frame();
    assert_eq!(h.rt.state.selected_ids(), vec![held.clone()]);
    let selection_before = h.rt.state.selected_ids();

    // The preview opens over the held selection; committing reloads.
    h.rt.update(|app, _| {
        app.preview = Some(crate::forms::import::Preview::read(
            crate::forms::import::Intake::files(vec![file.clone()]),
        ));
    });
    h.frame();
    assert!(built(&h.rt, "import-dialog-dialog"), "the preview is open");
    h.click("import-commit");
    drain(&mut h);
    assert_eq!(dialogs(&h.rt), 0, "the commit closes the preview");
    assert_eq!(h.rt.state.rows.len(), 3, "the two links landed");
    assert_eq!(
        h.rt.state.selected_ids(),
        selection_before,
        "the set is exactly what the user held, untouched by the reload"
    );

    let _ = std::fs::remove_file(&file);
}

/// Old `tests/library.rs`: an import with nothing that parses stays open and
/// says why, and writes nothing.
#[test]
fn dialog_footer_ok_invalid_import_stays_open() {
    let mut h = empty();
    let file = std::env::temp_dir().join("manyproxy-import-invalid-test.txt");
    std::fs::write(&file, "openvpn://user:pw@vpn.example.com").expect("the fixture writes");
    h.rt.update(|app, _| {
        app.preview = Some(crate::forms::import::Preview::read(
            crate::forms::import::Intake::files(vec![file.clone()]),
        ));
    });
    h.frame();
    h.click("import-commit");
    drain(&mut h);
    assert!(
        built(&h.rt, "import-dialog-dialog"),
        "the preview stays open"
    );
    assert_eq!(h.rt.state.rows.len(), 0, "nothing stored");
    assert_eq!(h.rt.state.toasts.len(), 1, "one notice, never silent");
    assert!(
        toast_words(&h.rt).contains("Nothing was imported"),
        "{}",
        toast_words(&h.rt)
    );
    let _ = std::fs::remove_file(&file);
}

/// New: an ambiguous multi-source, a file with a good link and a bad one,
/// opens the preview instead of landing unseen.
#[test]
fn an_ambiguous_multi_source_opens_the_preview() {
    let mut h = empty();
    let file = std::env::temp_dir().join("manyproxy-import-mixed-test.txt");
    std::fs::write(&file, format!("{LINK_B}\nnot a link at all")).expect("the fixture writes");
    // Dropped on the window's middle, where the plate stands.
    let (x, y) = h.rt.find("first-run-plate").expect("the plate is built");
    h.rt.drop_files(vec![file.clone()], Some((x, y)));
    h.frame();
    assert!(
        built(&h.rt, "import-dialog-dialog"),
        "a dropped file opens the preview"
    );
    assert_eq!(dialogs(&h.rt), 1);
    assert!(
        h.jobs.try_recv().is_err(),
        "nothing is written before the user says so"
    );
    let failures = texts_under(&h.rt, "import-preview-problems").join(" ");
    assert!(
        failures.starts_with("1 item did not parse and is skipped."),
        "{failures}"
    );
    // Cancel writes nothing.
    h.click("import-cancel");
    assert_eq!(dialogs(&h.rt), 0, "Cancel closes it");
    assert_eq!(h.rt.state.rows.len(), 0, "and no row was written");
    assert!(h.jobs.try_recv().is_err(), "Cancel sends nothing");
    assert!(h.rt.state.toasts.is_empty(), "and says nothing");
    let _ = std::fs::remove_file(&file);
}

/// New: a refused paste leaves the plate up and names the link kind and the
/// reason where the user is looking, in the stop tone. Nothing is written.
/// `openvpn://` is one link kind ManyProxy cannot import, as any other is:
/// ManyProxy serves VPN protocols now, so the reason never calls it one.
#[test]
fn a_refused_paste_is_said_on_the_plate() {
    let mut h = empty();
    paste_and_press(&mut h, "openvpn://user:pw@vpn.example.com");
    drain(&mut h);
    assert_eq!(h.rt.state.rows.len(), 0, "nothing was written");
    assert!(built(&h.rt, "first-run-plate"), "the plate is still up");
    let words = report(&h.rt);
    assert!(
        words.starts_with("Nothing was imported: `openvpn://` is not a link kind"),
        "the plate says what did not happen and why: {words:?}"
    );
    assert!(
        !words.contains("VPN protocol"),
        "a served protocol is never called a VPN kind: {words:?}"
    );
    // The toast says the same words: one story, not two.
    assert!(
        toast_words(&h.rt).contains("is not a link kind"),
        "{}",
        toast_words(&h.rt)
    );
    for aside in ["1.14.2", "sing-box", "custom-config"] {
        assert!(!words.contains(aside), "no developer aside: {words}");
    }
    let line = element(&h.rt, "first-run-report");
    assert_eq!(
        line.text_color,
        Some(crate::palette::tones(true).failed_text[0]),
        "a refusal is said in the stop tone: {:?}",
        line.text_color
    );
    assert_eq!(dialogs(&h.rt), 0, "no dialog");
}

/// New: the engine line under the plate is go when the engine is beside the
/// app and stop, with the one action, when it is not.
///
/// The engine state arrives by a poll reply, and a reply lands at once: the
/// test changes the state the way the reply does, with `tx.instant()` in the
/// same update, so the resting tone is what it reads.
#[test]
fn the_engine_line_on_the_first_run_plate() {
    let mut h = empty();
    h.rt.update(|app, tx| {
        app.engine = Engine::Ready;
        tx.instant();
    });
    h.frame();
    let line = element(&h.rt, "first-run-engine-line");
    assert_eq!(line.text.as_deref(), Some("Engine ready \u{b7} mihomo"));
    assert_eq!(
        line.text_color,
        Some(crate::palette::tones(true).serving_text[0]),
        "in signal-go"
    );
    assert!(!built(&h.rt, "first-run-open-folder"), "nothing to open");

    h.rt.update(|app, tx| {
        app.engine = Engine::Missing {
            binary: "mihomo.exe".to_owned(),
            searched: "C:\\Tools\\ManyProxy\\".to_owned(),
        };
        tx.instant();
    });
    h.frame();
    // A missing engine is the kit's danger callout: one banner that says
    // what is missing and where ManyProxy looked, with the one action.
    let banner = element(&h.rt, "first-run-engine");
    assert_eq!(banner.role, "status", "{banner:?}");
    assert_eq!(
        banner.label.as_deref(),
        Some("mihomo.exe not found beside the app"),
        "the callout is named by its title, and by nothing else"
    );
    let said = texts_under(&h.rt, "first-run-engine").join(" ");
    assert!(
        said.contains("C:\\Tools\\ManyProxy\\"),
        "the banner names the folder it looked in: {said}"
    );
    // Each thing is said once: a reader hears the callout's name, then its
    // title and its description, and the folder must not come round again.
    assert_eq!(
        said.matches("ManyProxy looked in").count(),
        1,
        "the folder is named once: {said}"
    );
    assert_eq!(
        said.matches("mihomo.exe not found").count(),
        1,
        "the missing binary is named once: {said}"
    );
    assert!(
        !said.contains("restart"),
        "no restart is needed: the engine is looked for again on every poll. {said}"
    );
    let action = element(&h.rt, "first-run-open-folder");
    assert_eq!(action.label.as_deref(), Some("Open app folder"));
    assert!(action.role == "button", "{action:?}");
}

// --- Groups ----------------------------------------------------------------

/// Two linked groups in the store, as the manager lists them.
fn with_groups() -> (Harness, String, String) {
    let mut store = Store::open_in_memory().expect("in-memory store opens");
    let free = store
        .add_group("Free plan", Some("http://free.example.com/sub.txt"), false)
        .expect("group works");
    let paid = store
        .add_group("Paid plan", Some("http://paid.example.com/sub.txt"), false)
        .expect("group works");
    let mut h = Harness::new(store);
    h.load();
    (h, free.id, paid.id)
}

/// Old `tests/scope_refresh.rs`: Refresh on one group refreshes that group
/// and no other.
#[test]
fn nav_group_refresh_refreshes_that_group_only() {
    let (mut h, free, paid) = with_groups();
    h.rt.update(|app, _| {
        app.set_scope(manyproxy_core::LibraryScope::Group(free.clone()));
        app.nav_pane.set_open(true);
    });
    h.frame();
    settle(&mut h.rt, 120);
    // Opening the sidebar is itself a pane change: its save lands first.
    while h.jobs.try_recv().is_ok() {}
    h.click(&format!("group-refresh-{free}"));
    let job = h.jobs.try_recv().expect("Refresh sent one job");
    match job {
        Job::RefreshSources { ids } => assert_eq!(ids, std::slice::from_ref(&free)),
        _ => panic!("Refresh sent another job"),
    }
    assert!(h.jobs.try_recv().is_err(), "and no second group");
    assert!(
        h.rt.state.refreshing.contains(&free),
        "the clicked group is in flight"
    );
    assert!(
        !h.rt.state.refreshing.contains(&paid),
        "and the other stays put"
    );
    // A second press joins the fetch that is running, and names no group.
    h.click(&format!("group-refresh-{free}"));
    assert!(
        h.jobs.try_recv().is_err(),
        "a second press sends nothing new"
    );
}

/// Hands the worker a body for a group, the way its fetch thread would.
fn land_body(h: &mut Harness, id: &str, url: &str, body: &str) {
    let msg = h.worker.exec(Job::ApplyRefresh {
        id: id.to_owned(),
        url: url.to_owned(),
        fetched: Ok(crate::update::Fetched {
            body: body.to_owned(),
            quota: None,
        }),
    });
    h.rt.update_if(|app, tx| apply(app, tx, msg));
    drain(h);
}

/// Hands the worker a failed fetch for a group.
fn land_failure(h: &mut Harness, id: &str, url: &str, reason: &str) {
    let msg = h.worker.exec(Job::ApplyRefresh {
        id: id.to_owned(),
        url: url.to_owned(),
        fetched: Err(reason.to_owned()),
    });
    h.rt.update_if(|app, tx| apply(app, tx, msg));
    drain(h);
}

/// New: a refresh keeps the name the user gave a member, and a second refresh
/// of the same body adds no duplicate.
#[test]
fn a_refresh_preserves_renames_and_avoids_duplicates() {
    let (mut h, free, _) = with_groups();
    land_body(
        &mut h,
        &free,
        "http://free.example.com/sub.txt",
        &format!("{LINK_A}\n{LINK_B}"),
    );
    assert_eq!(h.rt.state.rows.len(), 2, "two members");
    let alpha = h.row("alpha").id.clone();
    // The user renames a member by hand.
    h.rt.update(|app, _| {
        app.send(Job::Update {
            id: alpha.clone(),
            patch: manyproxy_core::ConfigPatch {
                name: Some("My alpha".to_owned()),
                ..manyproxy_core::ConfigPatch::default()
            },
        })
    });
    drain(&mut h);
    assert_eq!(h.row("My alpha").id, alpha, "the rename landed");

    // The next body keeps both, renames nothing, and adds a third.
    let toasts_before = h.rt.state.toasts.len();
    land_body(
        &mut h,
        &free,
        "http://free.example.com/sub.txt",
        &format!("{LINK_A}\n{LINK_B}\n{LINK_C}"),
    );
    assert_eq!(h.rt.state.rows.len(), 3, "no duplicate: two kept, one new");
    assert_eq!(h.row("My alpha").id, alpha, "the rename is kept");
    assert_eq!(
        h.rt.state
            .rows
            .iter()
            .filter(|row| row.group_id.as_deref() == Some(free.as_str()))
            .count(),
        3,
        "every row is the group's member"
    );
    assert_eq!(
        h.rt.state.toasts.len(),
        toasts_before,
        "the second refresh replaces the first's toast: same story, one toast"
    );
    let words = toast_words(&h.rt);
    assert!(words.contains("\"Free plan\" refreshed"), "{words}");
    assert!(words.contains("1 new config"), "{words}");
}

/// New: a failed refresh keeps the last good members, records the reason on
/// the group, and says so once.
#[test]
fn a_failed_refresh_keeps_the_last_good_members() {
    let (mut h, free, _) = with_groups();
    land_body(
        &mut h,
        &free,
        "http://free.example.com/sub.txt",
        &format!("{LINK_A}\n{LINK_B}"),
    );
    assert_eq!(
        h.rt.state.toasts.len(),
        1,
        "the refresh that landed said so once"
    );
    let before = h.rt.state.rows.clone();
    assert_eq!(before.len(), 2);

    land_failure(
        &mut h,
        &free,
        "http://free.example.com/sub.txt",
        "feed fetch failed (status 503)",
    );
    assert_eq!(h.rt.state.rows, before, "every member is still there");
    let sub =
        h.rt.state
            .groups
            .iter()
            .find(|sub| sub.id == free)
            .expect("the group");
    assert_eq!(
        sub.last_error.as_deref(),
        Some("feed fetch failed (status 503)")
    );
    assert_eq!(
        h.rt.state.toasts.len(),
        2,
        "the failed refresh said so once more, not twice"
    );
    let words = toast_words(&h.rt);
    assert!(words.contains("\"Free plan\" did not refresh"), "{words}");
    assert!(words.contains("status 503"), "{words}");
    assert!(
        words.contains("The configs it last brought are kept"),
        "{words}"
    );
    assert!(!words.contains("something went wrong"), "{words}");

    // The dot reads failed, in the nav and in the manager.
    h.rt.update(|app, _| app.set_scope(manyproxy_core::LibraryScope::Group(free.clone())));
    h.frame();
    let dot =
        h.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("freshness-dot"))
            .expect("a dot");
    assert_eq!(
        dot.fill,
        crate::base_kit(true).c.danger.icon,
        "the dot is red"
    );
}

/// New: nothing fetches unless the user asked, except a linked group whose
/// auto-refresh is on. A scene or a test that never polls never fetches.
#[test]
fn nothing_fetches_without_a_user_request_except_an_auto_refreshing_group() {
    // Never refreshed by hand: frames alone send no fetch.
    let (mut h, manual, auto) = with_groups();
    for _ in 0..120 {
        h.frame();
    }
    assert!(h.jobs.try_recv().is_err(), "frames alone fetch nothing");

    // A poll with polling off, as a scene or a harness runs it: still nothing.
    h.rt.update(|app, _| app.polling = false);
    h.rt.update(|app, tx| {
        app.poll_groups(10_000.0, tx);
    });
    assert!(
        h.jobs.try_recv().is_err(),
        "the poll with polling off fetches nothing"
    );

    // Polling on, with a due group whose auto-refresh is on: that one
    // fetches, and only that one. The manual group never does.
    let now = manyproxy_core::now_unix();
    h.rt.update(|app, tx| {
        app.polling = true;
        app.now = Some(now);
        for sub in &mut app.groups {
            if sub.id == auto {
                sub.auto_refresh = true;
                sub.last_refresh_at = None;
            }
        }
        let _ = tx;
    });
    let mut sent = Vec::new();
    for step in 0..200 {
        h.rt.update(|app, tx| {
            app.poll_groups(step as f64 * 60.0, tx);
        });
        while let Ok(job) = h.jobs.try_recv() {
            sent.push(job);
        }
        if !sent.is_empty() {
            break;
        }
    }
    assert_eq!(sent.len(), 1, "one job");
    match &sent[0] {
        Job::RefreshSources { ids } => {
            assert_eq!(ids, std::slice::from_ref(&auto), "only the auto group")
        }
        _ => panic!("the poll sent another job"),
    }
    assert_ne!(manual, auto);
}

/// Old `tests/engine.rs`: the manager opens on its fields, and the interval
/// is one exclusive choice.
#[test]
fn groups_dialog_opens_with_fields() {
    let (mut h, _, _) = with_groups();
    h.rt.update(|app, _| app.nav_pane.set_open(true));
    h.frame();
    settle(&mut h.rt, 120);
    h.click("groups-new");
    settle(&mut h.rt, 120);
    assert!(
        built(&h.rt, "subscriptions-dialog-dialog"),
        "the manager is open"
    );
    assert_eq!(dialogs(&h.rt), 1);
    for key in ["sub-url", "sub-name"] {
        assert!(built(&h.rt, key), "{key} is on the manager");
    }
    // A manual draft hides the switch and interval: they only act on a link.
    assert!(!built(&h.rt, "sub-auto"), "no link, no switch");
    assert!(
        !built(&h.rt, "sub-interval-options"),
        "no link, no interval"
    );
    // With a link typed, the switch and the interval show.
    h.rt.update(|app, _| {
        app.group_form
            .url
            .replace_text("https://example.com/sub.txt");
    });
    h.frame();
    for key in ["sub-auto", "sub-interval-options"] {
        assert!(built(&h.rt, key), "{key} is on a linked draft");
    }
    assert!(
        h.rt.state.group_form.auto_refresh,
        "auto-refresh defaults on"
    );
    assert_eq!(
        h.rt.state.group_form.interval_secs, 86_400,
        "the daily interval"
    );
    // Picking 1h moves the one mark; picking 24h moves it back. The picker
    // sits below the fold with three groups listed under the draft, so a
    // user scrolls it into view first.
    reveal_sub(&mut h, "sub-interval-options/segment1", "segment1");
    h.click("sub-interval-options/segment1");
    assert_eq!(h.rt.state.group_form.interval_secs, 3_600, "1h");
    reveal_sub(&mut h, "sub-interval-options/segment4", "segment4");
    h.click("sub-interval-options/segment4");
    assert_eq!(
        h.rt.state.group_form.interval_secs, 86_400,
        "24h, and only 24h"
    );
}

/// New: the groups dialog takes the height its form needs, up to the
/// window less the kit's margin, as the config dialog does. At the kit's
/// fixed 368 the interval picker was sliced through at the panel's bottom
/// edge, and the footer sat flush on it.
#[test]
fn the_groups_dialog_shows_its_interval_and_pads_its_footer() {
    let (mut h, free, _) = with_groups();
    // Edit the linked group: its link brings the switch and the interval.
    h.rt.update(|app, _| {
        let group = app
            .groups
            .iter()
            .find(|group| group.id == free)
            .cloned()
            .expect("the linked group");
        app.edit_group(&group);
    });
    settle(&mut h.rt, 120);
    let window = h.rt.window_viewport();
    let panel = element(&h.rt, "subscriptions-dialog-dialog").rect;
    assert!(
        panel[1] >= 16.0 - 0.5 && panel[1] + panel[3] <= window.1 - 16.0 + 0.5,
        "the panel sits inside the window's 16 point margin: {panel:?} in {window:?}"
    );
    // The draft's last control is whole inside the scroll on the first frame.
    let scroll = element(&h.rt, "sub-scroll").rect;
    let interval = element(&h.rt, "sub-interval-options").rect;
    assert!(
        interval[1] >= scroll[1] - 0.5 && interval[1] + interval[3] <= scroll[1] + scroll[3] + 0.5,
        "the interval picker is on screen without scrolling: {interval:?} in {scroll:?}"
    );
    assert!(
        interval[1] + interval[3] <= panel[1] + panel[3] + 0.5,
        "and so inside the dialog: {interval:?} in {panel:?}"
    );
    // The groups list still scrolls under the draft, inside the panel.
    assert!(
        scroll[1] + scroll[3] <= panel[1] + panel[3],
        "the scroll stays inside the panel: {scroll:?} in {panel:?}"
    );
    // The footer keeps the body's padding from the panel's bottom edge.
    let commit = element(&h.rt, "sub-commit").rect;
    assert!(
        panel[1] + panel[3] - (commit[1] + commit[3]) >= 16.0 - 0.5,
        "the footer stands 16 off the panel's bottom: {commit:?} in {panel:?}"
    );
}

/// Old `tests/filters.rs`: the plaintext warning stands beside the URL field
/// for an `http://` URL and for no other.
#[test]
fn t08_http_warning_beside_url_field() {
    let mut h = empty();
    h.rt.update(|app, tx| app.open_groups(None, tx));
    settle(&mut h.rt, 120);
    assert!(!built(&h.rt, "sub-http-warning"), "an empty field is quiet");
    h.rt.update(|app, _| {
        app.group_form
            .url
            .replace_text("http://example.com/sub.txt")
    });
    h.frame();
    let warning = texts_under(&h.rt, "sub-http-warning").join(" ");
    assert!(warning.contains("plaintext http"), "{warning}");
    h.rt.update(|app, _| {
        app.group_form
            .url
            .replace_text("https://example.com/sub.txt")
    });
    h.frame();
    assert!(!built(&h.rt, "sub-http-warning"), "https stays quiet");
    // A loopback URL is refused on the field once it has been typed into, and
    // the commit cannot be sent.
    h.rt.update(|app, _| {
        app.group_form.url.replace_text("http://127.0.0.1/sub.txt");
        // Typed, as the field's on_change marks it: the refusal shows.
        app.group_form.touch();
    });
    h.frame();
    let help = texts_under(&h.rt, "sub-field-url").join(" ");
    assert!(help.contains("never fetched"), "{help}");
    assert!(
        a11y_state(&h.rt, "sub-commit", "disabled"),
        "{}",
        a11y_node(&h.rt, "sub-commit")
    );
}

/// New: a draft survives the manager's close and reopen. `close_groups`
/// keeps the draft (only the commit error is cleared), and the reopen keeps
/// it too: the first open of a session starts empty, and a close is not an
/// erase. A paste's address still starts the draft over, pasted text being
/// what the user means now.
#[test]
fn subs_dialog_reopen_preserves_form_text() {
    let mut h = empty();
    // First open of a session: the draft starts blank.
    h.rt.update(|app, tx| app.open_groups(None, tx));
    h.frame();
    assert_eq!(h.rt.state.group_form.name.text, "", "a first open is blank");
    h.rt.update(|app, _| app.group_form.name.replace_text("Half typed"));
    h.frame();
    h.click("sub-cancel");
    assert!(
        !built(&h.rt, "subscriptions-dialog-dialog"),
        "the close closes"
    );
    assert_eq!(
        h.rt.state.group_form.name.text, "Half typed",
        "the close keeps the draft"
    );

    // Reopen: the typed label is still there.
    h.rt.update(|app, tx| app.open_groups(None, tx));
    h.frame();
    assert!(
        built(&h.rt, "subscriptions-dialog-dialog"),
        "the reopen opens"
    );
    assert_eq!(
        h.rt.state.group_form.name.text, "Half typed",
        "the reopen preserves the typed label"
    );

    // A pasted address starts the draft over: the paste is the newest wish.
    h.rt.update(|app, tx| {
        app.close_groups();
        app.open_groups(Some("http://fresh.example.com/sub.txt".to_owned()), tx)
    });
    h.frame();
    assert_eq!(
        h.rt.state.group_form.name.text, "",
        "a pasted address blanks the label"
    );
    assert_eq!(
        h.rt.state.group_form.url.text, "http://fresh.example.com/sub.txt",
        "and carries the address"
    );
}

/// New: a group link pasted on the plate opens the manager with the
/// address filled in, and Add writes it and fetches it once.
#[test]
fn a_pasted_group_link_opens_the_manager() {
    let mut h = empty();
    paste_and_press(&mut h, "http://feeds.example.com/sub.txt");
    settle(&mut h.rt, 120);
    assert!(
        built(&h.rt, "subscriptions-dialog-dialog"),
        "the manager opens"
    );
    assert_eq!(
        h.rt.state.group_form.url.text,
        "http://feeds.example.com/sub.txt"
    );
    assert_eq!(dialogs(&h.rt), 1);
    h.click("sub-commit");
    // The add's reply is what queues the first fetch behind it. The fetch
    // job is recorded and never run here: a unit test reaches no network.
    let mut sent = Vec::new();
    while let Ok(job) = h.jobs.try_recv() {
        match job {
            Job::RefreshSources { ids } => sent.push(ids),
            other => {
                let msg = h.worker.exec(other);
                h.rt.update_if(|app, tx| apply(app, tx, msg));
            }
        }
    }
    h.frame();
    assert_eq!(h.rt.state.groups.len(), 1, "the group was added");
    assert_eq!(
        h.rt.state.groups[0].name, "feeds.example.com",
        "named after its host"
    );
    assert_eq!(
        sent,
        [[h.rt.state.groups[0].id.clone()]],
        "adding fetches the new source once, and nothing else"
    );
}

/// Old `tests/library.rs`: a link a group already follows is not added twice,
/// and the refusal names the group it already goes by.
#[test]
fn duplicate_group_link_warns_without_double_group() {
    let (mut h, _, _) = with_groups();
    h.rt.update(|app, tx| app.open_groups(None, tx));
    settle(&mut h.rt, 120);
    h.rt.update(|app, _| {
        app.group_form
            .url
            .replace_text("http://free.example.com/sub.txt");
        app.group_form.name.replace_text("Free again");
    });
    h.frame();
    h.click("sub-commit");
    drain(&mut h);
    assert_eq!(h.rt.state.groups.len(), 2, "no third group");
    let error = texts_under(&h.rt, "sub-failure").join(" ");
    assert!(
        error.contains("\"Free plan\" already follows that link"),
        "{error}"
    );
    assert!(error.contains("No duplicate was added"), "{error}");
}

/// New: `Edit` on one group prefills, and a save persists every field —
/// name, link, interval and the auto switch — and the manager's own list
/// reads back what the store now holds. Shares the body with the old
/// `commit_group_auto_rereads_current`.
#[test]
fn edit_group_persists_and_refreshes() {
    let (mut h, free, _) = with_groups();
    h.rt.update(|app, _| app.nav_pane.set_open(true));
    h.frame();
    settle(&mut h.rt, 120);
    h.click(&format!("group-edit-{free}"));
    settle(&mut h.rt, 120);
    assert!(
        built(&h.rt, "subscriptions-dialog-dialog"),
        "the manager is open"
    );
    // The group's own row sits below the draft: a user scrolls its Edit
    // into view, and the test does too.
    reveal_sub(
        &mut h,
        &format!("sub-edit-{free}"),
        &format!("sub-edit-{free}"),
    );
    h.click(&format!("sub-edit-{free}"));
    settle(&mut h.rt, 120);
    assert_eq!(
        h.rt.state.group_form.name.text, "Free plan",
        "the draft reads back from the group"
    );
    assert_eq!(
        h.rt.state.group_form.url.text,
        "http://free.example.com/sub.txt"
    );
    assert!(
        !h.rt.state.group_form.auto_refresh,
        "the stored switch is read"
    );
    assert_eq!(
        h.rt.state.group_form.interval_secs, 86_400,
        "the daily default"
    );

    h.rt.update(|app, _| {
        app.group_form.name.replace_text("Free plan (EU)");
        app.group_form
            .url
            .replace_text("https://eu.example.com/sub.txt");
    });
    h.frame();
    // The switch flips through its own control, as a user flips it.
    h.click("sub-auto");
    assert!(h.rt.state.group_form.auto_refresh, "the switch is back on");
    // The interval picker sits below the fold: a user scrolls it into view.
    reveal_sub(&mut h, "sub-interval-options/segment1", "segment1");
    h.click("sub-interval-options/segment1");
    assert_eq!(h.rt.state.group_form.interval_secs, 3_600, "1h");
    h.click("sub-commit");
    drain(&mut h);

    let stored = h
        .worker
        .library
        .as_ref()
        .and_then(|opened| opened.as_ref().ok())
        .and_then(|store| store.get_group(&free).ok().flatten())
        .expect("the group is still stored");
    assert_eq!(stored.name, "Free plan (EU)", "the name persisted");
    assert_eq!(
        stored.url.as_ref().map(|url| url.expose()),
        Some("https://eu.example.com/sub.txt"),
        "the link persisted"
    );
    assert!(stored.auto_refresh, "the switch persisted");
    assert_eq!(stored.interval_secs, 3_600, "the interval persisted");
    assert!(
        toast_words(&h.rt).contains("\"Free plan (EU)\" saved"),
        "the save is said: {}",
        toast_words(&h.rt)
    );
    // The manager's list reads the store: the group's own lines carry the
    // new host, the switch and the interval.
    let url_line = texts_under(&h.rt, &format!("sub-row-{free}")).join(" ");
    assert!(
        url_line.contains("eu.example.com"),
        "the list shows the new URL: {url_line}"
    );
    assert!(
        url_line.contains("On") || url_line.contains("on"),
        "and the switch: {url_line}"
    );
    assert!(url_line.contains("1h"), "and the interval: {url_line}");
}

/// Old `tests/engine.rs`: a refresh asked for a group that is not in the
/// library answers with the gone reason, and never fetches anything.
#[test]
fn refresh_unknown_group_warns_without_fetch() {
    let (mut h, _, _) = with_groups();
    h.rt.update(|app, _| app.refresh_group("no-such-sub"));
    h.frame();
    let job = h.jobs.try_recv().expect("the refresh was named");
    let Job::RefreshSources { ids } = &job else {
        panic!("refresh sent RefreshSources, got another job")
    };
    assert_eq!(ids, &["no-such-sub".to_owned()][..]);
    let msg = h.worker.exec(job);
    assert!(matches!(msg, Msg::RefreshesStarted));
    // No fetch thread can reach the app: the queue is quiet.
    assert!(
        h.jobs.try_recv().is_err(),
        "nothing else was sent for the unknown group"
    );
    // The refusal the fetch thread carries lands as the job it sends.
    let refusal = h.worker.exec(Job::ApplyRefresh {
        id: "no-such-sub".to_owned(),
        url: String::new(),
        fetched: Err("That group is no longer in the library.".to_owned()),
    });
    h.rt.update_if(|app, tx| apply(app, tx, refusal));
    h.frame();
    let words = match &h.rt.state.notice {
        Some(Notice::Info(text)) | Some(Notice::Error(text)) => text.clone(),
        None => panic!("the gone source is named: no notice"),
    };
    // The status line is the whole headline; the cause rides the toast.
    assert_eq!(
        words, "\"no-such-sub\" did not refresh",
        "the notice says what happened: {words}"
    );
    assert!(
        toast_words(&h.rt).contains("no longer in the library"),
        "and the toast says it: {}",
        toast_words(&h.rt)
    );
    // Nothing was written: the two real sources are exactly as they were.
    assert_eq!(h.rt.state.groups.len(), 2);
}

/// New: the store refuses, and every group surface says so honestly —
/// the dialog's save names it on the draft, the removal names it on the
/// notice and the toast. A query-only store is the one that always refuses.
#[test]
fn group_store_failures_are_truthful() {
    let (mut h, free, _) = with_groups();
    h.worker
        .library
        .as_mut()
        .unwrap()
        .as_mut()
        .unwrap()
        .set_query_only_for_test()
        .expect("the store turns read-only");

    // The dialog's save: the reply's refusal lands on the draft as its
    // failure, and the dialog stays open with the draft intact.
    h.rt.update(|app, _| {
        app.edit_group(
            &app.groups
                .iter()
                .find(|sub| sub.id == free)
                .cloned()
                .expect("the group"),
        );
        app.group_form.name.replace_text("Free plan (EU)");
    });
    h.frame();
    h.click("sub-commit");
    drain(&mut h);
    let failure = texts_under(&h.rt, "sub-failure").join(" ");
    assert!(
        failure.contains("was not saved"),
        "the save names what did not happen: {failure}"
    );
    assert!(
        built(&h.rt, "subscriptions-dialog-dialog"),
        "the dialog stays open"
    );
    assert_eq!(
        h.rt.state.group_form.name.text, "Free plan (EU)",
        "the draft is kept for the retry"
    );

    // A new group: the add names it on the same draft.
    h.rt.update(|app, _| {
        app.group_form = forms::GroupForm::blank();
        app.group_form
            .url
            .replace_text("https://fresh.example.com/sub.txt");
    });
    h.frame();
    h.click("sub-commit");
    drain(&mut h);
    let failure = texts_under(&h.rt, "sub-failure").join(" ");
    assert!(
        failure.contains("was not added"),
        "the add names what did not happen: {failure}"
    );

    // The removal: the notice and the toast both say it, and nothing went.
    let before = h.rt.state.groups.len();
    h.rt.update(|app, _| app.remove_group_link(&free));
    drain(&mut h);
    let words = match &h.rt.state.notice {
        Some(Notice::Info(text)) | Some(Notice::Error(text)) => text.clone(),
        None => panic!("the refused removal is named: no notice"),
    };
    assert!(
        words.contains("was not removed"),
        "the notice is truthful: {words}"
    );
    assert!(
        toast_words(&h.rt).contains("was not removed"),
        "the toast is truthful: {}",
        toast_words(&h.rt)
    );
    assert_eq!(h.rt.state.groups.len(), before, "nothing was removed");
}

/// New: a body landing for a link removed while the fetch was out says so
/// — the live message, never a panic, never a corrupt state.
#[test]
fn background_refresh_removed_link_is_silent() {
    let (mut h, free, _) = with_groups();
    // The link is removed and the empty group deleted before its body lands.
    let store = h.worker.library.as_mut().unwrap().as_mut().unwrap();
    store.remove_group_link(&free).expect("the link goes");
    store.delete_group(&free).expect("the empty group goes");
    h.rt.update(|app, _| app.load());
    drain(&mut h);
    assert_eq!(h.rt.state.groups.len(), 1, "the group is gone");

    // The body arrives for the since-deleted group, at the URL it was
    // fetched from.
    let msg = h.worker.exec(Job::ApplyRefresh {
        id: free.clone(),
        url: "http://free.example.com/sub.txt".to_owned(),
        fetched: Ok(crate::update::Fetched {
            body: format!("{LINK_A}\n{LINK_B}"),
            quota: None,
        }),
    });
    h.rt.update_if(|app, tx| apply(app, tx, msg));
    drain(&mut h);

    let words = match &h.rt.state.notice {
        Some(Notice::Info(text)) | Some(Notice::Error(text)) => text.clone(),
        None => panic!("the dead body is said: no notice"),
    };
    // The status line is the whole headline; the full cause rides the
    // toast beside it, where the 240pt slot would only truncate it.
    assert_eq!(words, "\"1\" did not refresh", "the live message: {words}");
    assert!(
        toast_words(&h.rt).contains("no longer in the library"),
        "the toast carries the cause: {}",
        toast_words(&h.rt)
    );
    // Nothing was applied: no member rows appeared, and the store is whole.
    assert!(
        h.rt.state.rows.is_empty(),
        "no members were written for the gone group"
    );
    assert_eq!(
        h.rt.state.groups.len(),
        1,
        "the remaining group is untouched"
    );
}
