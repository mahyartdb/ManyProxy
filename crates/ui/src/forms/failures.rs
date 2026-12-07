//! The words a failure is reported in: §Copy's sentences and a button.
//!
//! Belongs: turning one engine refusal into what did not happen, why at the
//! user's level, and the button that fixes it. Not here: showing it (the
//! toast stack, the dialog).
//!
//! The engine's own message rides along as the toast's `detail` and is never
//! the headline: a user who reads `engine config check failed (parse proxy 0:
//! ...)` blames ManyProxy, not mihomo.

use manyproxy_core::{EngineError, ProxyConfig};

use super::toasts::{ToastRun, ToastSpec};

/// The engine's own words behind the button: what it actually wrote, verbatim
/// and redacted, never the product's framing around it. Most refusals are
/// already the engine's sentence; `CheckFailed` is the product's wrapper
/// around one, so there the wrapped sentence is shown on its own.
pub fn engine_words(error: &EngineError) -> String {
    match error {
        EngineError::CheckFailed { detail } => detail.clone(),
        other => other.to_string(),
    }
}

/// The words a delete's toast says, in the catalogue's own voice: a row is
/// a config, and one is one. Core's `bulk_delete_result_message` is the
/// status line's, with a `(s)` a reader sees through; the toast is the
/// product speaking, so it says the count honestly and names up to three
/// rows.
pub fn delete_words(removed: &[String], failed: &[String]) -> String {
    const SHOWN: usize = 3;
    fn listed(names: &[String]) -> String {
        let shown = names
            .iter()
            .take(SHOWN)
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(", ");
        if names.len() > SHOWN {
            format!("{shown} +{} more", names.len() - SHOWN)
        } else {
            shown
        }
    }
    fn configs(count: usize) -> &'static str {
        if count == 1 {
            "config"
        } else {
            "configs"
        }
    }
    if failed.is_empty() {
        if removed.is_empty() {
            return "Deleted 0 configs".to_owned();
        }
        return format!(
            "Deleted {} {}: {}",
            removed.len(),
            configs(removed.len()),
            listed(removed)
        );
    }
    if removed.is_empty() {
        return format!(
            "Delete failed for {} {}: {}",
            failed.len(),
            configs(failed.len()),
            listed(failed)
        );
    }
    format!(
        "Deleted {} \u{b7} {} failed: {}",
        removed.len(),
        failed.len(),
        listed(failed)
    )
}

/// The words an Undo's toast says: one row by name, as core words it, and
/// many as a count of configs. Core's own many-row sentence is the status
/// line's, with a `(s)` a reader sees through.
pub fn restore_words(names: &[String], restored: usize) -> String {
    if restored == 1 && matches!(names, [_]) {
        return manyproxy_core::undo_restored_message(names, restored);
    }
    format!(
        "Restored {restored} {} in their groups",
        if restored == 1 { "config" } else { "configs" }
    )
}

/// The toast for one row the engine refused to start. The first sentence says
/// the row did not start, the second the cause at the user's level, and the
/// action is the way out. `next` is a free port on the same bind, which
/// core's `next_free_port` finds; where there is one, `Use <port> instead`
/// leads and `Edit endpoint` follows.
pub fn start_failure(row: &ProxyConfig, error: &EngineError, next: Option<u16>) -> ToastSpec {
    let name = row.name.as_str();
    let words = engine_words(error);
    let edit_endpoint = |spec: ToastSpec| {
        spec.action(
            "toast-edit-endpoint",
            "Edit endpoint",
            ToastRun::Open {
                surface: "endpoint",
            },
        )
    };
    let edit_config = |spec: ToastSpec| {
        spec.action(
            "toast-edit-config",
            "Edit config",
            ToastRun::Open { surface: "config" },
        )
    };
    let use_port = |spec: ToastSpec, port: u16| {
        spec.action(
            "toast-use-port",
            format!("Use {port} instead"),
            ToastRun::UsePort {
                id: row.id.clone(),
                port,
            },
        )
    };
    let spec = match error {
        EngineError::RowPortUnavailable { bind, port, .. } => {
            let refused = ToastSpec::error(format!(
                "{name} did not start: port {port} on {bind} is already in use. Another program is listening there."
            ));
            // The way out leads, as §Copy orders it: the suggestion, then
            // the editor. With no free port there is nothing to suggest.
            match next {
                Some(next) => edit_endpoint(use_port(refused, next)),
                None => edit_endpoint(refused),
            }
        }
        EngineError::PortConflict { bind, port, first, .. } => {
            edit_endpoint(ToastSpec::error(format!(
            "{name} did not start: {bind}:{port} already serves \"{first}\". Two configs cannot share one address."
        )))
        }
        EngineError::MissingBinary { searched, .. } => ToastSpec::error(format!(
            "{name} did not start: mihomo.exe is missing beside the app. ManyProxy looked in {searched}."
        )),
        // A name that does not resolve is not the config's fault and not the
        // engine's: it is the network's, and the user can act on it.
        EngineError::DnsFailure { server, .. } => edit_config(ToastSpec::error(format!(
            "{name} did not start: the server \"{server}\" did not resolve. Check the address, or your DNS."
        ))),
        EngineError::UnsupportedProtocol { protocol, .. } => edit_config(ToastSpec::error(format!(
            "{name} did not start: mihomo cannot run {protocol}."
        ))),
        // Everything else the engine said is about the config itself: its
        // words are the engine's, and they wait behind the button.
        _ => edit_config(ToastSpec::error(format!(
            "{name} did not start: mihomo rejected its settings."
        ))),
    };
    spec.detail(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(count: usize) -> Vec<String> {
        (0..count).map(|i| format!("Row {i}")).collect()
    }

    /// Old `tests/dialogs.rs` `no_pseudo_plural_or_checked_string_survives`,
    /// for the toasts: a row is a config, one is one, and no `(s)` reaches a
    /// reader on any path a delete or an Undo can take.
    #[test]
    fn delete_and_restore_words_never_say_configuration_or_paren_s() {
        let mut every = Vec::new();
        for removed in [0, 1, 2, 5] {
            for failed in [0, 1, 3] {
                every.push(delete_words(&names(removed), &names(failed)));
            }
        }
        for count in [1, 2, 5] {
            every.push(restore_words(&names(count), count));
        }
        for words in &every {
            assert!(
                !words.contains("(s)") && !words.contains("configuration"),
                "{words}"
            );
        }
        assert_eq!(delete_words(&names(1), &[]), "Deleted 1 config: \"Row 0\"");
        assert_eq!(
            delete_words(&names(2), &[]),
            "Deleted 2 configs: \"Row 0\", \"Row 1\""
        );
        assert_eq!(delete_words(&[], &[]), "Deleted 0 configs");
        // More than three names are counted, and the rest are not printed.
        let five = delete_words(&names(5), &[]);
        assert_eq!(
            five,
            "Deleted 5 configs: \"Row 0\", \"Row 1\", \"Row 2\" +2 more"
        );
        assert_eq!(
            delete_words(&names(1), &names(1)),
            "Deleted 1 \u{b7} 1 failed: \"Row 0\""
        );
        assert_eq!(
            delete_words(&[], &names(1)),
            "Delete failed for 1 config: \"Row 0\""
        );
        assert_eq!(
            restore_words(&names(1), 1),
            "Restored \"Row 0\" to its group"
        );
        assert_eq!(
            restore_words(&names(2), 2),
            "Restored 2 configs in their groups"
        );
    }
}
