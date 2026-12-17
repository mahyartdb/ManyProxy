//! The dialog kit: the field, footer and label helpers every dialog shares.
//!
//! Belongs: how a field is labelled, how a footer is laid out, and what a
//! commit button calls itself. Not here: any one dialog's fields or its
//! commit (`crate::forms`).

pub(crate) mod kit;

pub use kit::{
    accessible_label, confirm_footer, dialog_field, dialog_footer, field_control,
    field_error_target, footer_commit_label, labelled_input, labelled_masked_input,
    labelled_textarea, named, plain_dialog_footer, required_label, secret_state_caption,
    sheet_footer,
};
