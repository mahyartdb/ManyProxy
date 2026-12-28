//! The toast stack: what just happened, with Undo where there is one.
//!
//! Belongs: the timing, the stack's own state and the actions a toast carries.
//! Not here: what a verb says (its caller builds the `ToastSpec`).
//!
//! The kit's `ToastStack` keeps the entries and their clocks, so a toast that
//! closes on its own only counts while the stack is collapsed and the window
//! shows. The app owns the entries, steps the stack from the frame's poll and
//! renders `ToastRegion` from what it holds.
//!
//! One clock runs every timer: the frame's, in seconds since the app opened.
//! A worker reply that shows a toast does not carry its own time into the
//! stack; the toast is queued and stamped when the next frame polls, so a
//! reply's Unix clock and the frame clock never meet.
//!
//! A success times out. An error stays until it is read: the pointer resting
//! on the stack is what reads it, and from then on it closes after its reading
//! time, which the pointer pauses, and never later than its hard cap.

use std::collections::HashMap;

use crate::t;
use rune::machine::Effects;
use rune_kit::{
    toast_stack::{ToastEffect, ToastEvent, ToastPage, ToastStack, ToastStackState, ToastTimer},
    Kit, Toast, ToastRegion,
};

/// A success toast's own clock, in seconds.
pub const SUCCESS_SECS: f64 = 4.2;
/// An error toast's reading time once it has been read, in seconds.
pub const ERROR_SECS: f64 = 8.0;
/// However long the pointer rests on a read error, it closes this many
/// seconds after it was read: a forgotten hover cannot wedge the corner.
pub const ERROR_HARD_CAP_SECS: f64 = 15.0;
/// A delete's Undo toast. The removed rows live exactly as long as it does.
pub const UNDO_SECS: f64 = 8.0;
/// Two actions is the ceiling: a third button is a menu, not a toast.
pub const MAX_ACTIONS: usize = 2;

/// What a toast is for, and so how long it stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    /// Something happened. Times out.
    Success,
    /// Something did not happen. Times out too, with a longer reading window;
    /// hover pauses it, with a hard cap so it never sits on screen forever.
    Error,
    /// Advice that is not a failure. Times out.
    Warning,
    /// A record of what the user asked for. Times out.
    Info,
}

/// What a toast's action does when it is pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastRun {
    /// Puts the rows of one delete back, by the id of that delete.
    Undo { batch: u64 },
    /// Re-runs the verb that failed, by its name.
    Retry { verb: &'static str },
    /// Moves one row to a free port and starts it there: the way out of a
    /// port another program holds.
    UsePort { id: String, port: u16 },
    /// Opens the surface the failure names.
    Open { surface: &'static str },
}

/// One action a toast carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastAction {
    pub id: &'static str,
    pub label: String,
    pub run: ToastRun,
}

/// One toast worth of intent: what it says, what it offers, and the key that
/// coalesces copies of the same story.
#[derive(Clone, Debug, PartialEq)]
pub struct ToastSpec {
    pub kind: ToastKind,
    pub message: String,
    /// The engine's own words, shown only on request.
    pub detail: Option<String>,
    pub actions: Vec<ToastAction>,
    /// A fixed key replaces the toast that already holds it instead of
    /// stacking a second copy of the same story.
    pub key: Option<String>,
    /// The rows a delete's Undo puts back, kept for the toast's lifetime.
    pub undo: Option<(u64, Vec<manyproxy_core::ProxyConfig>)>,
    /// The seconds this toast's clock runs, when its kind leaves it open.
    secs: Option<f64>,
}

impl ToastSpec {
    pub fn new(kind: ToastKind, message: impl Into<String>) -> ToastSpec {
        ToastSpec {
            kind,
            message: message.into(),
            detail: None,
            actions: Vec::new(),
            key: None,
            undo: None,
            secs: None,
        }
    }

    pub fn success(message: impl Into<String>) -> ToastSpec {
        ToastSpec::new(ToastKind::Success, message)
    }

    pub fn error(message: impl Into<String>) -> ToastSpec {
        ToastSpec::new(ToastKind::Error, message)
    }

    pub fn warning(message: impl Into<String>) -> ToastSpec {
        ToastSpec::new(ToastKind::Warning, message)
    }

    pub fn info(message: impl Into<String>) -> ToastSpec {
        ToastSpec::new(ToastKind::Info, message)
    }

    /// The engine's own words, behind the button that asks for them.
    pub fn detail(mut self, detail: impl Into<String>) -> ToastSpec {
        self.detail = Some(detail.into());
        self
    }

    pub fn key(mut self, key: impl Into<String>) -> ToastSpec {
        self.key = Some(key.into());
        self
    }

    /// Adds an action, up to [`MAX_ACTIONS`]. A third is dropped: a toast is
    /// not a menu.
    pub fn action(
        mut self,
        id: &'static str,
        label: impl Into<String>,
        run: ToastRun,
    ) -> ToastSpec {
        if self.actions.len() < MAX_ACTIONS {
            self.actions.push(ToastAction {
                id,
                label: label.into(),
                run,
            });
        }
        self
    }

    /// A delete's Undo: the rows ride the toast and go when it does. Its
    /// clock is [`UNDO_SECS`], not the success clock: the rows are reachable
    /// for exactly as long as the offer stands.
    pub fn undo(mut self, batch: u64, rows: Vec<manyproxy_core::ProxyConfig>) -> ToastSpec {
        self.undo = Some((batch, rows));
        self.secs = Some(UNDO_SECS);
        self.action("toast-undo", t!("toast.undo"), ToastRun::Undo { batch })
    }

    /// The seconds this toast's clock starts with, or `None` to stay until it
    /// is dismissed. An error gets the longer reading clock immediately: it
    /// closes on its own even if the pointer never touches it, so two clicks
    /// on Refresh cannot leave a stack of failures sitting on screen.
    fn secs(&self) -> Option<f64> {
        self.secs.or(match self.kind {
            ToastKind::Error => Some(ERROR_SECS),
            _ => Some(SUCCESS_SECS),
        })
    }
}

/// The app's toasts: the kit's stack, what each entry still holds, and the
/// toasts a reply queued before a frame could stamp them.
pub struct Toasts {
    stack: ToastStack<ToastSpec>,
    /// The rows each Undo toast still holds, by batch id. Dropped with the
    /// toast, so expiry is permanent.
    undo: HashMap<u64, Vec<manyproxy_core::ProxyConfig>>,
    /// Which toast id carries which Undo batch, so a close can drop the rows.
    undo_of: HashMap<u64, u64>,
    /// Whether the engine's own words are showing for an entry, by its id.
    revealed: HashMap<u64, bool>,
    /// When each read error closes for good, by id, however long the pointer
    /// rests on it: the kit pauses a hovered clock with no ceiling, so the
    /// cap is kept here.
    hard_cap: HashMap<u64, f64>,
    /// Specs a reply showed while no frame clock was at hand. They mount on
    /// the stack at the next tick, all on the frame's clock.
    queued: Vec<ToastSpec>,
    /// The last frame clock a tick ran at: the clock a queued toast mounts on.
    now: f64,
    /// The next delete's batch id.
    next_batch: u64,
    /// The next unkeyed toast's key, so two unkeyed toasts never coalesce.
    next_key: u64,
}

impl Default for Toasts {
    fn default() -> Self {
        Toasts {
            stack: ToastStack::default(),
            undo: HashMap::new(),
            undo_of: HashMap::new(),
            revealed: HashMap::new(),
            hard_cap: HashMap::new(),
            queued: Vec::new(),
            now: 0.0,
            next_batch: 1,
            next_key: 1,
        }
    }
}

impl Toasts {
    /// How many toasts there are, counting ones a reply queued and no frame
    /// has mounted yet.
    pub fn len(&self) -> usize {
        self.stack.entries().len() + self.queued.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stack.entries().is_empty() && self.queued.is_empty()
    }

    /// The toasts on the stack, oldest first; the last is in front.
    pub fn entries(&self) -> &[rune_kit::ToastEntry<ToastSpec>] {
        self.stack.entries()
    }

    /// The stack's own state, for a test that reads it.
    pub fn state(&self) -> ToastStackState {
        self.stack.stack()
    }

    /// The next batch id a delete's Undo takes.
    pub fn next_batch(&mut self) -> u64 {
        let batch = self.next_batch;
        self.next_batch += 1;
        batch
    }

    /// Shows `spec`. A spec that carries a key replaces the toast already
    /// holding it; anything else stacks. A caller with no frame clock, such as
    /// a worker reply, queues it and the next tick mounts it.
    pub fn push(&mut self, spec: ToastSpec) {
        self.queued.push(spec);
    }

    /// The rows one Undo still holds, or `None` once its toast has gone.
    pub fn take_undo(&mut self, batch: u64) -> Option<Vec<manyproxy_core::ProxyConfig>> {
        self.undo.remove(&batch)
    }

    /// Closes the toast that offered one Undo, so a restored delete is never
    /// offered for Undo twice.
    pub fn close_undo(&mut self, batch: u64) {
        let id = self
            .undo_of
            .iter()
            .find(|(_, held)| **held == batch)
            .map(|(id, _)| *id);
        if let Some(id) = id {
            self.dismiss(id);
        }
    }

    /// Whether one Undo batch is still held, for a test that proves expiry is
    /// permanent.
    pub fn undo_held(&self, batch: u64) -> bool {
        self.undo.contains_key(&batch)
    }

    /// Whether one toast on the stack is among those that show, or `None`
    /// when no entry carries `id`.
    pub fn shows(&self, id: u64) -> Option<bool> {
        self.stack
            .place(id, |_| 0.0)
            .map(|placement| placement.visible)
    }

    /// Whether one toast has been read (its close clock armed by a hover),
    /// kept for callers that ask; with errors on their own clock this is
    /// only the hover-pause state the stack itself tracks.
    pub fn is_read(&self, id: u64) -> bool {
        self.hard_cap.contains_key(&id)
    }

    /// Closes one toast, by the id the stack gave it. Its Undo rows go with it.
    pub fn dismiss(&mut self, id: u64) {
        self.stack.step(ToastEvent::Dismissed {
            id: Some(id),
            now: self.now,
        });
        self.forget(id);
    }

    /// Closes every toast, queued ones included.
    pub fn clear(&mut self) {
        self.queued.clear();
        self.undo.clear();
        self.undo_of.clear();
        self.revealed.clear();
        self.hard_cap.clear();
        self.stack.step(ToastEvent::Dismissed {
            id: None,
            now: self.now,
        });
    }

    /// The pointer came onto the stack: it expands, and every clock pauses.
    /// Resting on an error is reading it, so that is when its clock starts.
    pub fn pointer_over(&mut self) {
        let unread: Vec<u64> = self
            .stack
            .entries()
            .iter()
            .filter(|entry| {
                entry.options.kind == ToastKind::Error && !self.hard_cap.contains_key(&entry.id)
            })
            .map(|entry| entry.id)
            .collect();
        for id in unread {
            self.read(id);
        }
        self.stack.step(ToastEvent::PointerOver { now: self.now });
    }

    /// The pointer left the stack: it collapses, and the clocks resume with
    /// what each had left.
    pub fn pointer_left(&mut self) {
        self.stack.step(ToastEvent::PointerLeft { now: self.now });
    }

    /// The window went off screen or came back. No clock runs while hidden.
    pub fn page(&mut self, page: ToastPage) {
        self.stack.step(ToastEvent::Page {
            page,
            now: self.now,
        });
    }

    /// The frame's clock reached `now`: queued toasts mount, a read error
    /// past its cap closes, and the stack closes what ran out. Returns the
    /// effects the stack produced.
    pub fn tick(&mut self, now: f64) -> Effects<ToastEffect> {
        self.now = now;
        for spec in std::mem::take(&mut self.queued) {
            self.mount(spec, now);
        }
        let capped: Vec<u64> = self
            .hard_cap
            .iter()
            .filter(|(_, due)| now + 1e-3 >= **due)
            .map(|(id, _)| *id)
            .collect();
        for id in capped {
            self.dismiss(id);
        }
        let before: Vec<u64> = self.stack.entries().iter().map(|entry| entry.id).collect();
        let effects = self.stack.step(ToastEvent::Tick { now });
        // An Undo's rows go with the toast: expiry is permanent. The entries
        // still listed are the survivors, so each closed toast is the one no
        // longer among them.
        let surviving: Vec<u64> = self.stack.entries().iter().map(|entry| entry.id).collect();
        for id in before.into_iter().filter(|id| !surviving.contains(id)) {
            self.forget(id);
        }
        effects
    }

    /// When the next timer is due, in the frame's clock: the stack's own, or
    /// a read error's hard cap, whichever comes first.
    pub fn next_due(&self) -> Option<f64> {
        let cap = self.hard_cap.values().copied().reduce(f64::min);
        match (self.stack.next_due(), cap) {
            (Some(stack), Some(cap)) => Some(stack.min(cap)),
            (stack, cap) => stack.or(cap),
        }
    }

    /// Puts one spec on the stack at `now`, and records what it holds.
    fn mount(&mut self, spec: ToastSpec, now: f64) {
        let key = match spec.key.clone() {
            Some(key) => key,
            None => {
                let key = format!("toast-{}", self.next_key);
                self.next_key += 1;
                key
            }
        };
        let secs = spec.secs();
        if let Some((batch, rows)) = &spec.undo {
            self.undo.insert(*batch, rows.clone());
        }
        self.stack.step(ToastEvent::Shown {
            key,
            options: spec.clone(),
            secs,
            now,
        });
        let front = self.stack.entries().last().map(|entry| entry.id);
        if let (Some(id), Some((batch, _))) = (front, &spec.undo) {
            self.undo_of.insert(id, *batch);
        }
    }

    /// The reader has read an error toast: its clock starts, so it closes
    /// after [`ERROR_SECS`] more of reading, and however long the pointer
    /// rests on it, no later than [`ERROR_HARD_CAP_SECS`] from now.
    fn read(&mut self, id: u64) {
        let Some(entry) = self
            .stack
            .entries_mut()
            .iter_mut()
            .find(|entry| entry.id == id)
        else {
            return;
        };
        if entry.options.kind != ToastKind::Error || !matches!(entry.timer, ToastTimer::Forever) {
            return;
        }
        entry.timer = ToastTimer::Running {
            due: self.now + ERROR_SECS,
        };
        self.hard_cap.insert(id, self.now + ERROR_HARD_CAP_SECS);
    }

    /// Drops everything one toast held: its Undo rows, its engine words and
    /// its cap.
    fn forget(&mut self, id: u64) {
        if let Some(batch) = self.undo_of.remove(&id) {
            self.undo.remove(&batch);
        }
        self.revealed.remove(&id);
        self.hard_cap.remove(&id);
    }

    /// Shows the engine's own words for one toast.
    pub fn reveal(&mut self, id: u64) {
        self.revealed.insert(id, true);
    }

    /// Hides the engine's own words for one toast again.
    pub fn conceal(&mut self, id: u64) {
        self.revealed.remove(&id);
    }

    /// Whether one toast's engine words are showing.
    pub fn is_revealed(&self, id: u64) -> bool {
        self.revealed.get(&id).copied().unwrap_or(false)
    }

    /// The region the toasts paint in, bottom right, newest in front. Only
    /// the toasts that show are built. The pointer resting on the stack is
    /// what reads an error, so the region's own hover reports it.
    ///
    /// Missing kit feature: `Toast::action` builds its button with a role and
    /// a label but no key of its own, so an action is found under its toast by
    /// its label.
    pub fn region(&self, kit: &Kit) -> rune::El {
        let mut region = ToastRegion::new();
        for entry in self.stack.entries().iter().rev() {
            let Some(placement) = self.stack.place(entry.id, |_| 0.0) else {
                continue;
            };
            if !placement.visible {
                continue;
            }
            let id = entry.id;
            let spec = &entry.options;
            // The kit's toast is a title over a description, and its title is
            // cut at one line. A message is "what: the rest of it": a
            // failure's reason, a delete's list of names. Those two halves are
            // exactly a title and the line under it, split at the colon and
            // never printed twice.
            let (title, cause) = spec
                .message
                .split_once(": ")
                .map_or((spec.message.as_str(), None), |(first, rest)| {
                    (first, Some(rest))
                });
            let mut toast = Toast::new(format!("toast-{id}"), title.to_owned())
                .description(cause.unwrap_or_default())
                .on_close(move |app: &mut crate::App| app.dismiss_toast(id));
            if spec.kind == ToastKind::Error {
                toast = toast.icon(kit, &rune_kit::glyphs::CIRCLE_X);
            }
            for action in &spec.actions {
                let run = action.run.clone();
                let label = action.label.clone();
                toast = toast.action(kit, &label, false, move |app: &mut crate::App, tx| {
                    app.run_toast_action(run.clone(), tx);
                });
            }
            // The engine's own words are never the headline: the toast says
            // what happened at the user's level, and a button reveals them.
            if let Some(detail) = &spec.detail {
                if self.is_revealed(id) {
                    toast = toast.description(format!("{}\n\n{detail}", cause.unwrap_or_default()));
                }
                toast = toast.action(
                    kit,
                    if self.is_revealed(id) {
                        t!("toast.hide-engine")
                    } else {
                        t!("toast.show-engine")
                    },
                    false,
                    move |app: &mut crate::App, _| app.toggle_toast_engine_words(id),
                );
            }
            region = region.toast(toast.build(kit));
        }
        region
            .build(kit)
            .on_hover_change(|app: &mut crate::App, inside, _| {
                if inside {
                    app.toasts.pointer_over();
                } else {
                    app.toasts.pointer_left();
                }
            })
            // A toast traps nothing, but a press on it is the toast's: it is
            // painted above the table and lands in the band the table reads
            // as "below the last row". Observers run topmost first, so this
            // marks the press before the table's own observer sees it, and
            // the selection stays as it was.
            .on_any_press(|app: &mut crate::App, _, press: rune::PointerEvent, _| {
                let inside =
                    press.x >= 0.0 && press.x <= press.w && press.y >= 0.0 && press.y <= press.h;
                app.press_on_toast = inside;
            })
    }
}
