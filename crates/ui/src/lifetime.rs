//! The window's life outside its own frame: what closing does, the quit
//! confirm, one instance, and the links the system opens with the app.
//!
//! Belongs: deciding, from the stored settings and what serves, whether a
//! close hides or quits; the confirm that names what a quit stops; the
//! partition of a restore into what starts now and what asks; and the one
//! door a `manyproxy://add/` link goes through. Not here: the tray
//! (`tray.rs`), the notifications (`notify.rs`), the dialog's element tree
//! (`sheet.rs`), or the store (the worker, in `lib.rs`).
//!
//! Every decision here is a pure function of state a headless runtime
//! holds, so each is proven without a window. The OS close button itself, a
//! real second launch and the work-area clamp are a real window's to prove.

use manyproxy_core::{requires_lan_confirm, CloseAction, ProxyConfig};

use rune::{el, El};

use crate::batch::BatchVerb;
use crate::settings::{effective_close_action, Settings};
use crate::tray;
use crate::{t, tf, App, Confirm, Notice};

/// The one id ManyProxy is known by to the shell: the single-instance pipe
/// and the notification identity. A reverse-DNS name, as Windows asks.
pub const APP_ID: &str = "app.manyproxy.ManyProxy";

/// The scheme the app's own links are on.
pub const LINK_SCHEME: &str = "manyproxy";

/// What the close button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    /// Keep every endpoint serving and hide the window.
    Hide,
    /// Stop everything and quit. With configs serving, the confirm opens first.
    Quit,
}

/// The close button's route. With the tray icon on, the stored choice is the
/// route; with it off there is nothing to hide to, so closing always quits.
pub fn close_route(settings: &Settings) -> Close {
    match effective_close_action(settings) {
        CloseAction::Tray => Close::Hide,
        CloseAction::Quit => Close::Quit,
    }
}

/// The names a quit confirm lists: every serving config's, in the order the
/// table shows them.
pub fn serving_names(app: &App) -> Vec<String> {
    app.sorted
        .iter()
        .filter_map(|id| app.row(id))
        .filter(|row| app.running.contains(&row.id))
        .map(|row| row.name.clone())
        .collect()
}

/// The quit confirm's sentence: the count, then the names when the set is
/// short (`dialog::named` holds the cap and the quoting). One sentence per
/// count, each with the count and the names filled; the configs word is part
/// of the sentence, so a locale that agrees differently can say so.
pub fn quit_words(names: &[String]) -> String {
    let named = crate::dialog::named(names.len(), names);
    if names.len() == 1 {
        tf!("lifetime.quit.one", count = names.len(), named = named)
    } else if named.is_empty() {
        tf!("lifetime.quit.many", count = names.len())
    } else {
        tf!("lifetime.quit.other", count = names.len(), named = named)
    }
}

/// What a close did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAnswer {
    /// The window hides and everything keeps serving.
    Hidden,
    /// Nothing serves: the app quits at once.
    Quit,
    /// The confirm is open, naming what a quit stops.
    Asks,
}

/// The window's close button, or anything that closes the window as the
/// button would. With the tray on it hides the window and nothing stops;
/// with the tray off it quits, and asks first while anything serves.
pub fn on_close(app: &mut App) -> CloseAnswer {
    match close_route(&app.settings) {
        Close::Hide => CloseAnswer::Hidden,
        Close::Quit => {
            let names = serving_names(app);
            if names.is_empty() {
                CloseAnswer::Quit
            } else {
                app.confirm = Some(Confirm::Quit { names });
                CloseAnswer::Asks
            }
        }
    }
}

/// A quit asked from anywhere but the close button: the tray's Quit. It
/// asks while anything serves; with nothing serving it quits at once.
pub fn ask_quit(app: &mut App) {
    let names = serving_names(app);
    if names.is_empty() {
        app.send(crate::Job::Quit);
        return;
    }
    app.confirm = Some(Confirm::Quit { names });
}

/// The view's part of the tray: the one element that hands the tray its
/// state. The view is the only place that knows the appearance, and it
/// holds the app immutably, so when what the tray should show has changed
/// it mounts one invisible element whose handler, with the app mutable and
/// a frame to act in, sends it. A frame that changes nothing mounts none:
/// the tray costs a frame at rest nothing, and the view does no I/O.
pub fn tray_sync_element(app: &App, dark: bool) -> Option<El> {
    let want = tray_want(app, dark);
    (app.tray_tx.is_some() && app.tray_sent.as_ref() != Some(&want)).then(|| {
        let sent = want.clone();
        el().key("tray-sync")
            .a11y_hidden()
            .on_mount(move |app: &mut App, _| {
                app.dark = dark;
                app.send_to_tray(sent.clone())
            })
    })
}

/// What the tray should show as the app stands: the icon when the setting
/// is on and the platform has a tray, and nothing otherwise.
pub fn tray_want(app: &App, dark: bool) -> tray::ToTray {
    if app.settings.show_tray_icon && app.tray_missing.is_none() {
        tray::ToTray::Show(tray::TrayState::of(app), dark)
    } else {
        tray::ToTray::Hide
    }
}

impl App {
    /// Asks for the window to come forward: shown, restored and focused.
    /// A handler holds no window handle, so it sets a flag; the frame's
    /// poll calls the handle. A tray event, which arrives with the app's
    /// own handle, opens the window itself.
    pub fn bring_forward(&mut self) {
        self.show_window = true;
    }

    /// A second launch while the app runs. The kit hands the launch over as
    /// a reopen and brings the front window forward itself, so the app
    /// asks for the same: a launch that came while the window was hidden
    /// in the tray shows it. Returns whether anything changed, as the
    /// kit's reopen hook asks.
    pub fn second_launch(&mut self) -> bool {
        self.bring_forward();
        true
    }

    /// The frame's poll for the window's life. Brings the window forward
    /// if a handler or a second launch asked, and tells the taskbar button
    /// what to say, but only when that changed, so a frame at rest makes no
    /// call to the shell.
    pub fn poll_lifetime(&mut self, _tx: &mut rune::Tx) -> bool {
        if std::mem::take(&mut self.show_window) {
            if let Some(window) = &self.window {
                window.open();
            }
        }
        // The taskbar button: only when what it says changed, so a frame at
        // rest makes no call to the shell.
        let taskbar = tray::TaskbarState::of(self);
        if self.taskbar_sent.as_ref() != Some(&taskbar) {
            if let Some(window) = &self.window {
                window.set_taskbar(taskbar.taskbar());
            }
            self.taskbar_sent = Some(taskbar);
        }
        false
    }

    /// Hands the tray's thread what to show, now that the frame is where a
    /// change can act. A thread that has ended takes nothing more: the
    /// tray is gone with it, and closing takes the quit route.
    pub fn send_to_tray(&mut self, want: tray::ToTray) {
        let Some(tray) = &self.tray_tx else {
            return;
        };
        if tray.send(want.clone()).is_err() {
            self.tray_missing = Some(t!("lifetime.tray-ended").to_owned());
            return;
        }
        self.tray_sent = Some(want);
    }

    /// A link the system opened with the app. Only `manyproxy://add/` is
    /// ManyProxy's, and it is never written at once: a link arrives from
    /// outside, from a browser, a chat or another program, so it opens the
    /// import preview and waits for the user's word on what it holds, as
    /// a pasted link with something wrong in it does. Anything else is
    /// refused by name.
    pub fn open_link(&mut self, url: &str, tx: &mut rune::Tx) {
        match add_link_text(url) {
            Some(link) => {
                self.bring_forward();
                let preview =
                    crate::forms::import::Preview::read(crate::forms::import::Intake::pasted(link));
                self.preview = Some(preview);
                tx.focus("import-commit", true);
            }
            None => self.notice = Some(Notice::Error(t!("lifetime.link-refused").to_owned())),
        }
    }

    /// Start all and Stop all as the tray asks. The window comes forward
    /// first, so the confirm a LAN bind or a running row opens is seen.
    pub fn tray_verb(&mut self, verb: BatchVerb) {
        self.bring_forward();
        self.all(verb);
    }

    /// The confirm's answer: stop every endpoint, then quit once the worker
    /// says they stopped.
    pub fn confirm_quit(&mut self) {
        self.confirm = None;
        self.send(crate::Job::Quit);
    }
}

/// The kit's reopen hook: a second launch, or the Dock icon. The kit has
/// already brought its front window forward; the app asks its own handle
/// for the same, so a launch that came while the window was hidden in the
/// tray shows it. `true` tells the kit the app handled it.
pub fn on_reopen(app: &mut App, _shown: bool, _tx: &mut rune::Tx) -> bool {
    app.second_launch()
}

/// The kit's open-url hook: a link the system opened with the app.
pub fn on_open_url(app: &mut App, url: &str, tx: &mut rune::Tx) {
    app.open_link(url, tx);
}

/// The link an `add` link is, or `None` for anything else. A link comes
/// from outside the app, so it is judged before anything is done with it:
/// only the app's own scheme, and only the `add` path.
pub fn add_link_text(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = trimmed.split_once("://")?;
    if !scheme.eq_ignore_ascii_case(LINK_SCHEME) {
        return None;
    }
    let path = rest.split(['?', '#']).next().unwrap_or("");
    if path != "add" && !path.starts_with("add/") {
        return None;
    }
    Some(trimmed.to_owned())
}

/// What a launch restore does with each config that was serving at the last
/// exit. A config comes back only with both switches on: the app-wide
/// `Restore on launch` setting, and its own. One bound beyond the machine
/// asks before it starts; one switched off for launch is not restored.
/// This is the fix at `2b226cc`: restore reads the per-config switch and
/// never turns one back on.
pub fn partition_restore(
    rows: &[ProxyConfig],
    snapshot: &[String],
) -> (Vec<ProxyConfig>, Vec<ProxyConfig>) {
    let wanted: std::collections::HashSet<&str> = snapshot.iter().map(String::as_str).collect();
    let mut now = Vec::new();
    let mut gated = Vec::new();
    for row in rows {
        if !wanted.contains(row.id.as_str()) || !row.enabled {
            continue;
        }
        if requires_lan_confirm(&row.bind_ip) {
            gated.push(row.clone());
        } else {
            now.push(row.clone());
        }
    }
    (now, gated)
}
