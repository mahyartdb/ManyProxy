//! The tray: an icon that carries the mark's serving shape, a tooltip with
//! the engine bar's string, and a menu of four verbs.
//!
//! Belongs: what the tray shows and offers. Not here: the decisions its
//! verbs make (`lifetime.rs`), the store, or the notification identity.
//!
//! The kit runs the tray on a thread of its own and calls back from there,
//! so an event is handed to the app through its handle and lands as an
//! update. Making the icon waits for a window of the tray's own, so it is
//! not the frame loop's work either: the frame only sends the tray's thread
//! what to show. A headless run never makes a tray: the tests cover the
//! icon, the tooltip, the menu and the event-to-verb table, and the icon on
//! screen is a real window's to prove.

use std::sync::mpsc;

use manyproxy_core::RowPhase;
use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::engine_bar::serving_string;
use crate::lifetime::APP_ID;
use crate::palette;
use crate::{t, tf, App};

/// The tray menu's ids.
pub mod menu_id {
    pub const SHOW: &str = "tray-show";
    pub const START_ALL: &str = "tray-start-all";
    pub const STOP_ALL: &str = "tray-stop-all";
    pub const QUIT: &str = "tray-quit";
}

/// What a tray event asks. The icon's click and `Show` are one verb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    StartAll,
    StopAll,
    Quit,
}

/// The tray's menu, in its order: Show, Start all, Stop all, a rule, Quit.
/// Quit stands last behind a rule, so it is one slip further from Start all.
pub fn menu() -> Vec<TrayItem> {
    vec![
        TrayItem::action(menu_id::SHOW, t!("tray.show")),
        TrayItem::action(menu_id::START_ALL, t!("tray.start-all")),
        TrayItem::action(menu_id::STOP_ALL, t!("tray.stop-all")),
        TrayItem::Separator,
        TrayItem::action(menu_id::QUIT, t!("tray.quit")),
    ]
}

/// The verb a menu id names. A foreign id is nobody's.
pub fn action_for_menu_id(id: &str) -> Option<TrayAction> {
    match id {
        menu_id::SHOW => Some(TrayAction::Show),
        menu_id::START_ALL => Some(TrayAction::StartAll),
        menu_id::STOP_ALL => Some(TrayAction::StopAll),
        menu_id::QUIT => Some(TrayAction::Quit),
        _ => None,
    }
}

/// The verb an event from the tray asks. The kit's enum is not exhaustive,
/// so an event a later kit adds is nobody's verb until it is given one.
pub fn action_for_event(event: &TrayEvent) -> Option<TrayAction> {
    match event {
        TrayEvent::Activate { .. } => Some(TrayAction::Show),
        TrayEvent::Menu(id) => action_for_menu_id(id),
        _ => None,
    }
}

/// The icon's phase, in the mark's one language: failed wins, then
/// serving, and stopped when nothing serves.
pub fn icon_phase(serving: usize, failing: usize) -> RowPhase {
    if failing > 0 {
        RowPhase::Failed
    } else if serving > 0 {
        RowPhase::Running
    } else {
        RowPhase::Stopped
    }
}

/// What the tray shows: the tooltip's string, and the icon's phase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayState {
    pub tooltip: String,
    pub phase: RowPhase,
}

impl TrayState {
    /// The tray's state as the window stands. The tooltip is the engine
    /// bar's own string, so the two can never disagree.
    pub fn of(app: &App) -> TrayState {
        TrayState {
            tooltip: serving_string(app),
            phase: icon_phase(
                app.rows.iter().filter(|row| app.serving(row)).count(),
                app.failing_count(),
            ),
        }
    }
}

/// The icon for `phase`, as the kit's tray takes it.
pub fn icon(dark: bool, phase: RowPhase) -> TrayIcon {
    let side = palette::TRAY_ICON_SIZE;
    TrayIcon::rgba(side, side, palette::tray_icon(dark, phase))
}

/// Runs a tray event against the app, on the UI thread, with `window` the
/// app's own handle. Every verb brings the window forward first: the
/// confirm a Start all or a Quit opens, and a batch's result, are seen
/// where the window stands. Show is that alone; Start all and Stop all are
/// the engine bar's own verbs, with their confirms; Quit asks first while
/// anything serves, and the confirm it opens is the close button's.
pub fn tray_event(app: &mut App, event: &TrayEvent, window: &AppHandle<App>) -> bool {
    let Some(action) = action_for_event(event) else {
        return false;
    };
    window.open();
    match action {
        TrayAction::Show => {}
        TrayAction::StartAll => app.tray_verb(crate::BatchVerb::Start),
        TrayAction::StopAll => app.tray_verb(crate::BatchVerb::Stop),
        TrayAction::Quit => crate::lifetime::ask_quit(app),
    }
    true
}

/// What the taskbar button says about the work behind the window, as the
/// kit can draw it: a bar for work in flight or work that failed, and a
/// count over the corner for the rows that need the person. The kit has no
/// bar with a known length and no thumbnail toolbar, so a test's progress
/// is its in-flight state and nothing more.
///
/// Missing kit feature: a determinate progress value, and thumbnail
/// toolbar buttons. The old interface drew a done/total bar and Start,
/// Stop and Test buttons on the thumbnail; this build shows neither.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskbarState {
    pub progress: rune::TaskbarProgress,
    /// The failing rows, for the badge and what a screen reader says.
    pub failing: usize,
}

impl TaskbarState {
    /// The taskbar's state as the window stands. A test in flight is work
    /// with no known end; otherwise failing rows are the one thing that
    /// needs the person.
    pub fn of(app: &App) -> TaskbarState {
        let failing = app.failing_count();
        TaskbarState {
            progress: if app.testing {
                rune::TaskbarProgress::Busy
            } else if failing > 0 {
                rune::TaskbarProgress::Error
            } else {
                rune::TaskbarProgress::None
            },
            failing,
        }
    }

    /// The kit's own state, for `WindowHandle::set_taskbar`.
    pub fn taskbar(&self) -> rune::Taskbar {
        let failing = self.failing.min(u32::MAX as usize) as u32;
        rune::Taskbar::new()
            .progress(self.progress)
            .badge(failing, tf!("tray.badge", count = failing))
    }
}

/// What the frame tells the tray's thread: show the icon with this state on
/// this appearance, or take it off the notification area.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToTray {
    Show(TrayState, bool),
    Hide,
}

/// Why there is no tray, reported once: the thread's if it starts, and the
/// caller's if not.
type Report = std::sync::Mutex<Option<Box<dyn FnOnce(String) + Send>>>;

/// Starts the tray's thread and returns what the frame writes to. The
/// thread owns the icon for the app's life: it makes the icon the first
/// time it is asked to show one, updates only what changed, and takes it
/// off when asked. Dropping the sender ends the thread and the icon.
///
/// A platform with no tray is reported once on `failed`, and from then on
/// the thread drops what it is sent: closing has nothing to hide to. A
/// thread that cannot be started is reported the same way.
pub fn start(
    handle: AppHandle<App>,
    failed: impl FnOnce(String) + Send + 'static,
) -> mpsc::Sender<ToTray> {
    let (tx, rx) = mpsc::channel();
    // The report is the thread's if it starts, and the caller's if not:
    // whichever speaks first takes it, and the other finds nothing.
    let failed = std::sync::Arc::new(std::sync::Mutex::new(Some(Box::new(failed) as _)));
    let in_thread = failed.clone();
    let spawned = std::thread::Builder::new()
        .name("manyproxy-tray".into())
        .spawn(move || {
            let mut tray: Option<Tray> = None;
            let mut shown: Option<TrayState> = None;
            let mut dark = false;
            let failed = in_thread;
            for to in rx {
                match to {
                    ToTray::Show(state, on_dark) => {
                        if tray.is_none() {
                            let events = handle.clone();
                            let made = Tray::new(
                                TraySpec::new(APP_ID, "ManyProxy", icon(on_dark, state.phase))
                                    .tooltip(state.tooltip.clone())
                                    .menu(menu()),
                                move |event| {
                                    let window = events.clone();
                                    // The update closure owns its own
                                    // handle, so the verb can bring the
                                    // window forward on the UI thread.
                                    events.update(move |app, _| {
                                        tray_event(app, &event, &window);
                                    });
                                },
                            );
                            match made {
                                Ok(new) => tray = Some(new),
                                Err(error) => {
                                    report(&failed, error.to_string());
                                    return;
                                }
                            }
                            shown = Some(state);
                            dark = on_dark;
                            continue;
                        }
                        let Some(tray) = tray.as_ref() else {
                            continue;
                        };
                        if shown
                            .as_ref()
                            .is_none_or(|was| was.tooltip != state.tooltip)
                        {
                            tray.set_tooltip(state.tooltip.clone());
                        }
                        if shown.as_ref().is_none_or(|was| was.phase != state.phase)
                            || dark != on_dark
                        {
                            // The icon is built to its own size, so the
                            // size check cannot refuse it; a platform that
                            // does keeps the icon it had.
                            let _ = tray.set_icon(icon(on_dark, state.phase));
                        }
                        shown = Some(state);
                        dark = on_dark;
                    }
                    ToTray::Hide => {
                        tray = None;
                        shown = None;
                    }
                }
            }
        });
    if spawned.is_err() {
        report(&failed, t!("tray.thread-failed").to_owned());
    }
    tx
}

/// Reports why there is no tray, once: the first speaker takes the report
/// and the second finds nothing. A poisoned lock still holds the report.
fn report(failed: &Report, reason: String) {
    let taken = failed
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(report) = taken {
        report(reason);
    }
}
