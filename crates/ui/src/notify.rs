//! System notifications, for what happens while the window is not in
//! front: a batch's result, and a config that failed to start. Nothing
//! else notifies: a start that lands is the mark's colour, a stop is the
//! status line's, and a window the user is looking at already shows its
//! own toasts.
//!
//! Belongs: which events are worth a notification, and what each says.
//! Not here: the in-app toasts (`forms::toasts`).
//!
//! Missing kit feature: a notification backend this build can link.
//! `rune-notify` at the pinned rev pulls a second `windows` crate line into
//! the graph, and the vendored `wgpu-hal` does not compile against it. So
//! the decision and the words are built and tested here, and nothing is
//! posted: [`Event::notification`] is the `(id, title, body)` a post
//! takes, with no call to make it reach the notification area.

use crate::App;

/// The events worth a notification. Each is its own id, so a repeat
/// replaces itself and never stacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A batch landed and some of its configs did not start.
    BatchResult,
    /// One config did not start.
    FailedConfig,
}

impl Event {
    /// The id a notification is posted under.
    pub fn id(self) -> &'static str {
        match self {
            Event::BatchResult => "batch-result",
            Event::FailedConfig => "failed-config",
        }
    }
}

/// Whether an event is worth a notification: only while the window is out
/// of sight. A visible window shows the same thing as a toast already, and
/// a second copy in the corner is noise.
pub fn should_notify(window_visible: bool) -> bool {
    !window_visible
}

/// The notifications a run would have posted, newest last: what [`consider`]
/// decided, for the test that proves which events are worth a notification
/// and that nothing else is. No run has a notification area in this build,
/// so this is where a decision lands instead of a post.
#[derive(Debug, Default)]
pub struct Posted(pub Vec<Notification>);

/// Considers one event for the notification area, with the words the
/// in-app surface already shows. It is the one door: an event is worth a
/// notification only while the window is out of sight, and nothing is
/// posted for an event that is not one of the two.
pub fn consider(app: &mut App, event: Event, words: String, window_visible: bool) {
    if !should_notify(window_visible) {
        return;
    }
    app.posted.0.push(event.notification(words));
}

/// One notification as the system would take it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub id: &'static str,
    pub title: &'static str,
    pub body: String,
}

impl Event {
    /// The notification for this event, saying `words`: a batch's own
    /// result, or why one config did not start, in the voice the in-app
    /// toast already speaks.
    pub fn notification(self, words: impl Into<String>) -> Notification {
        Notification {
            id: self.id(),
            title: "ManyProxy",
            body: words.into(),
        }
    }
}
