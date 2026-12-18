//! The forms: the config editor's draft, the import intake, the subscription
//! manager's draft, the routing preset and rule drafts, and the toasts that
//! report what they did.
//!
//! Belongs: each draft, the fold that turns the config draft into `params`,
//! the naming of the field at fault, and the toast stack's own state. Not
//! here: the store write or the engine call, which the worker makes
//! (`crate::lib`), or the footer and field grammar (`crate::dialog`).

pub(crate) mod config;
mod failures;
pub(crate) mod import;
pub(crate) mod preset;
pub(crate) mod rules;
pub(crate) mod sections;
pub(crate) mod sub;
mod toasts;

pub use config::{
    dialog_protocol_choices, lan_hint_for_bind, ConfigForm, EditorKind, FormError, ProtocolChoice,
    Section,
};
pub use failures::{delete_words, engine_words, restore_words, start_failure};
pub use preset::{PresetForm, RuleDraft};
pub use sub::SubForm;
pub use toasts::{
    ToastAction, ToastKind, ToastRun, ToastSpec, Toasts, ERROR_HARD_CAP_SECS, ERROR_SECS,
    MAX_ACTIONS, SUCCESS_SECS, UNDO_SECS,
};
