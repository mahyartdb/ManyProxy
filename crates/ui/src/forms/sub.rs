//! The subscription manager's draft: a label, a URL, a group, and
//! auto-refresh with a per-subscription interval.
//!
//! Belongs: the draft, its live validation, the interval choices, the label a
//! bare URL earns, and the one body the dialog builds. Not here: the store
//! write or the fetch, which the worker makes (`crate::lib`), or the footer
//! and field grammar (`crate::dialog`).
//!
//! A subscription's URL is a credential: it usually carries a token. The
//! field the user edits it in is a plain one, because a token the user cannot
//! select, paste into or fix a typo in is a field they cannot use. The token
//! is protected where it rests (core seals it) and wherever it is listed:
//! every list shows the URL redacted, never whole.

use manyproxy_core::{
    format_interval_secs, http_subscription_warning, redact_link, subscription_fetch_policy,
    Subscription, SubscriptionFetchPolicy, DEFAULT_AUTO_REFRESH_SECS, DEFAULT_GROUP,
};
use rune::{col, el, row, text, El, TextEdit, Tx};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Divider, Kit, ListRow, SegmentedControl, Switch,
};

use crate::dialog::{dialog_field, field_control, labelled_input};
use crate::t;
use crate::tf;
use crate::tk;

/// The interval choices, shortest first: `0` is always, the rest are hours
/// and the week. Core's default is the daily.
pub const INTERVAL_PRESETS: &[i64] = &[0, 3_600, 21_600, 43_200, 86_400, 604_800];

/// One interval as its segment says it: `always`, `1h`, `24h`, `7d`.
pub fn interval_label(secs: i64) -> String {
    format_interval_secs(secs)
}

/// The index of the segment a stored interval stands on. An interval the
/// presets do not name, from a hand-edited store, shows as none chosen
/// rather than as the nearest.
pub fn interval_index(secs: i64) -> Option<usize> {
    INTERVAL_PRESETS.iter().position(|preset| *preset == secs)
}

/// The label a bare subscription URL earns: its host, without a user or a
/// token in front of it. `Subscription` when the URL has no host to read.
pub fn label_from_url(url: &str) -> String {
    let after = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = after.split(['/', '?', '#']).next().unwrap_or(after);
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.trim();
    if host.is_empty() {
        "Subscription".to_owned()
    } else {
        host.to_owned()
    }
}

/// The draft one dialog edits. It lives on `App` whether or not the dialog
/// is open, so a field's `on_edit` accessor is always valid.
pub struct SubForm {
    pub label: TextEdit,
    pub url: TextEdit,
    pub group: TextEdit,
    pub auto_refresh: bool,
    pub interval_secs: i64,
    /// The source the draft started from; `None` when adding.
    pub baseline: Option<Subscription>,
    /// The failure the last commit's reply carried, until a field changes.
    pub commit_error: Option<String>,
    /// Whether the user has edited the draft. A live error shows only once
    /// they have, or once a commit was refused: a fresh draft opens clean.
    pub touched: bool,
}

impl Default for SubForm {
    fn default() -> SubForm {
        SubForm::blank()
    }
}

impl SubForm {
    /// A blank draft: auto-refresh on, the daily interval, the default group.
    pub fn blank() -> SubForm {
        SubForm {
            label: TextEdit::new(""),
            url: TextEdit::new(""),
            group: TextEdit::new(""),
            auto_refresh: true,
            interval_secs: DEFAULT_AUTO_REFRESH_SECS,
            baseline: None,
            commit_error: None,
            touched: false,
        }
    }

    /// A draft over an existing source: every field read back from it.
    pub fn prefilled(sub: &Subscription) -> SubForm {
        SubForm {
            label: TextEdit::new(sub.label.clone()),
            url: TextEdit::new(sub.url.expose()),
            group: TextEdit::new(if sub.group == DEFAULT_GROUP {
                String::new()
            } else {
                sub.group.clone()
            }),
            auto_refresh: sub.auto_refresh,
            interval_secs: sub.interval_secs,
            baseline: Some(sub.clone()),
            commit_error: None,
            touched: false,
        }
    }

    /// The label the draft stores: what the user typed, or the URL's host
    /// when they left it blank.
    pub fn effective_label(&self) -> String {
        let typed = self.label.text.trim();
        if typed.is_empty() {
            label_from_url(&self.url.text)
        } else {
            typed.to_owned()
        }
    }

    pub fn effective_group(&self) -> String {
        let typed = self.group.text.trim();
        if typed.is_empty() {
            DEFAULT_GROUP.to_owned()
        } else {
            typed.to_owned()
        }
    }

    pub fn effective_url(&self) -> String {
        self.url.text.trim().to_owned()
    }

    /// The first thing wrong with the draft: the field it belongs to and the
    /// words for it. `None` when the draft can be committed.
    pub fn live_error(&self) -> Option<(&'static str, String)> {
        let url = self.effective_url();
        if url.is_empty() {
            return Some(("url", "A subscription URL is required.".to_owned()));
        }
        match subscription_fetch_policy(&url) {
            SubscriptionFetchPolicy::Block { reason } => Some(("url", blocked_words(reason))),
            SubscriptionFetchPolicy::Allow | SubscriptionFetchPolicy::Warn { .. } => None,
        }
    }

    /// Whether the draft can be committed: sound, and, while editing,
    /// something changed.
    pub fn can_commit(&self) -> bool {
        if self.live_error().is_some() {
            return false;
        }
        match &self.baseline {
            Some(before) => {
                self.effective_label() != before.label
                    || self.effective_url() != before.url.expose()
                    || self.effective_group() != before.group
                    || self.auto_refresh != before.auto_refresh
                    || self.interval_secs != before.interval_secs
            }
            None => true,
        }
    }

    /// A field changed: the failure the last reply carried is stale, and the
    /// field has been touched, so its live error may show.
    pub fn touch(&mut self) {
        self.commit_error = None;
        self.touched = true;
    }

    /// Whether the draft's live error may show: once the user has edited it,
    /// or once a commit was refused and the field was named. A fresh draft
    /// opens clean, as the config editor's does.
    fn shows_error(&self) -> bool {
        self.touched || self.commit_error.is_some()
    }

    /// The draft's element key: one per source, and one for a new source.
    pub fn draft_key(&self) -> String {
        format!(
            "subscription-draft-{}",
            self.baseline
                .as_ref()
                .map_or_else(|| "new".to_owned(), |sub| sub.id.clone())
        )
    }

    /// The dialog's body: the fields, the switch, the interval, the failure a
    /// reply carried, and the list of sources under it.
    pub fn element(&self, app: &crate::App, kit: &'static Kit) -> El {
        // Each call is fresh, so the message on the field and the mark on it
        // never hold one borrow between them.
        let error = |field: &str| {
            if !self.shows_error() {
                return None;
            }
            self.live_error()
                .filter(|(at, _)| *at == field)
                .map(|(_, words)| words)
        };
        let url = self.effective_url();
        let mut draft = col()
            .key(self.draft_key())
            .w_full()
            .gap(12.0)
            .child(dialog_field(
                kit,
                "sub-field-url",
                t!("form.sub.url.label"),
                true,
                error("url").as_deref().or(Some(t!("form.sub.url.help"))),
                field_control(
                    "sub-url",
                    labelled_input(t!("form.sub.url.label"), &self.url)
                        .placeholder("https://\u{2026}")
                        .invalid(error("url").is_some())
                        .on_edit(|app: &mut crate::App| &mut app.sub_form.url)
                        .on_change(|app: &mut crate::App, _| app.sub_form.touch())
                        .build(kit),
                ),
            ));
        // The policy's own warning beside the field it is about: plaintext
        // http leaks the token in the URL.
        if let Some(warning) = http_subscription_warning(&url) {
            draft = draft.child(
                text(warning.to_owned())
                    .key("sub-http-warning")
                    .role("status")
                    .font(kit.ty.small)
                    .color(crate::palette::tones(kit.dark).advisory_text[0])
                    .wrap(),
            );
        }
        let draft = draft
            .child(dialog_field(
                kit,
                "sub-field-label",
                t!("form.sub.label.label"),
                false,
                Some(t!("form.sub.label.help")),
                field_control(
                    "sub-label",
                    labelled_input(t!("form.sub.label.label"), &self.label)
                        .placeholder(label_from_url(&url))
                        .on_edit(|app: &mut crate::App| &mut app.sub_form.label)
                        .on_change(|app: &mut crate::App, _| app.sub_form.touch())
                        .build(kit),
                ),
            ))
            .child(dialog_field(
                kit,
                "sub-field-group",
                t!("form.config.group.label"),
                false,
                None,
                field_control(
                    "sub-group",
                    labelled_input(t!("form.config.group.label"), &self.group)
                        .placeholder(t!("nav.ungrouped"))
                        .on_edit(|app: &mut crate::App| &mut app.sub_form.group)
                        .on_change(|app: &mut crate::App, _| app.sub_form.touch())
                        .build(kit),
                ),
            ))
            .child(
                // A titled row with the switch at its end, as the Settings
                // page lays its switch cards out: the kit's bare `Switch`
                // keeps its label, description and control on one 16pt line.
                ListRow::new(t!("form.sub.auto.label"))
                    .key("sub-auto-row")
                    .description(t!("form.sub.auto.help"))
                    .trailing(
                        Switch::new(self.auto_refresh)
                            .label(t!("form.sub.auto.label"))
                            .hide_label()
                            .on_toggle(|app: &mut crate::App| {
                                app.sub_form.auto_refresh = !app.sub_form.auto_refresh;
                                app.sub_form.touch();
                            })
                            .build(kit)
                            // The switch keeps the key a press and a test
                            // reach it by; the row is its frame.
                            .key("sub-auto"),
                    )
                    .build(kit),
            )
            .child(
                col()
                    .key("sub-interval")
                    .w_full()
                    .gap(8.0)
                    .child(
                        text(t!("form.sub.interval.caption"))
                            .key("sub-interval-caption")
                            .font(rune::TextStyle {
                                line_height: 16.0,
                                ..kit.ty.ui_medium
                            })
                            .color(kit.c.text_base),
                    )
                    .child(
                        SegmentedControl::new(
                            &INTERVAL_PRESETS
                                .iter()
                                .map(|secs| interval_label(*secs))
                                .collect::<Vec<_>>(),
                            interval_index(self.interval_secs),
                        )
                        .label(t!("form.sub.interval.label"))
                        .fit()
                        .on_pick(|app: &mut crate::App, index: usize, _| {
                            if let Some(secs) = INTERVAL_PRESETS.get(index) {
                                app.sub_form.interval_secs = *secs;
                                app.sub_form.touch();
                            }
                        })
                        .build(kit)
                        .key("sub-interval-options"),
                    ),
            );
        let draft = match &self.commit_error {
            Some(message) => draft.child(
                text(message.clone())
                    .key("sub-failure")
                    .role("status")
                    .font(kit.ty.ui)
                    .color(crate::palette::tones(kit.dark).failed_text[0])
                    .wrap(),
            ),
            None => draft,
        };
        // The sources scroll with the draft, under it: a list beside the
        // scroll would take the height the draft needs, and the fields would
        // overflow the dialog instead of scrolling.
        let content = match app.subscriptions.is_empty() {
            true => draft,
            false => draft.child(sources(
                app,
                kit,
                self.baseline.as_ref().map(|sub| sub.id.as_str()),
            )),
        };
        col().key("sub-body").w_full().shrink().min_h(0.0).child(
            col()
                .key("sub-scroll")
                .w_full()
                // No grow: the scroll's content is the body's natural
                // height, so the `fit` panel sizes to it and the kit caps it
                // at the window.
                .shrink()
                .min_h(0.0)
                .pt(crate::dialog::SCROLL_FADE)
                .clip_fade(
                    0.0,
                    crate::dialog::SCROLL_FADE,
                    0.0,
                    crate::dialog::SCROLL_FADE,
                )
                .scroll(Default::default())
                .child(content.pb(crate::dialog::SCROLL_FADE)),
        )
    }
}

/// Core's reason for a URL the policy refuses, in the user's words: the
/// field names the fix, not the rule.
fn blocked_words(reason: &str) -> String {
    if reason.contains("internal") {
        "A subscription on this machine or your local network is never fetched. Import its file instead.".to_owned()
    } else {
        "A subscription URL starts with http:// or https://.".to_owned()
    }
}

/// Every source as the manager lists it: its label, when it last refreshed,
/// how many configs it holds, and Refresh, Edit and Remove.
fn sources(app: &crate::App, kit: &'static Kit, editing: Option<&str>) -> El {
    let mut list = col()
        .key("sub-list")
        .w_full()
        .gap(8.0)
        .child(Divider::horizontal().build(kit).key("sub-list-divider"))
        .child(
            text(t!("form.sub.list.title"))
                .key("sub-list-title")
                .font(kit.ty.small_medium)
                .color(kit.c.text_muted),
        );
    for sub in &app.subscriptions {
        let id = sub.id.clone();
        let count = app
            .rows
            .iter()
            .filter(|row| row.subscription_id.as_deref() == Some(sub.id.as_str()))
            .count();
        let freshness = match (app.now, sub.last_refresh_at) {
            (Some(now), Some(last)) => tf!(
                "form.sub.freshness.when",
                when = manyproxy_core::format_last_refresh(Some(last), now)
            ),
            (Some(_), None) => t!("form.sub.freshness.never").to_owned(),
            (None, Some(_)) => t!("form.sub.freshness.yes").to_owned(),
            (None, None) => t!("form.sub.freshness.never").to_owned(),
        };
        let failed = sub.last_error.is_some();
        let tone = if failed {
            crate::palette::tones(kit.dark).failed_text[0]
        } else {
            kit.c.text_muted
        };
        let detail = if failed {
            tf!(
                "form.sub.detail.failed",
                counted = crate::forms::import::counted(count, "config", "configs"),
                freshness = freshness
            )
        } else {
            tf!(
                "form.sub.detail.every",
                counted = crate::forms::import::counted(count, "config", "configs"),
                freshness = freshness,
                interval = interval_label(sub.interval_secs)
            )
        };
        let refresh = {
            let id = id.clone();
            Button::new(t!("nav.source.refresh"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |app: &mut crate::App| app.refresh_source(&id))
                .build(kit)
                .key(format!("sub-refresh-{}", sub.id))
        };
        let edit = {
            let target = sub.clone();
            let edit_key = format!("sub-edit-{}", sub.id);
            let editing_this = editing == Some(sub.id.as_str());
            Button::new(t!("dialog.edit"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .expanded(editing_this)
                .on_press(move |app: &mut crate::App| app.edit_subscription(&target))
                .build(kit)
                .key(edit_key)
        };
        let remove = {
            let id = id.clone();
            Button::new(t!("dialog.remove"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |app: &mut crate::App| app.remove_subscription(&id))
                .build(kit)
                .key(format!("sub-remove-{}", sub.id))
        };
        let url_line = tf!(
            "form.sub.url-line",
            url = redact_link(sub.url.expose()),
            auto = crate::i18n::text(if sub.auto_refresh {
                tk!("console.on")
            } else {
                tk!("console.off")
            })
        );
        // The kit's `ListRow` takes one muted description; this row's detail
        // is its own tone, because a failed refresh reads as one. So the row
        // is laid out here to the kit row's shape: the dot leads the name,
        // the two lines sit under it, and the verbs end the row.
        let pad = 20.0;
        list = list.child(
            row()
                .key(format!("sub-row-{}", sub.id))
                .w_full()
                .items_start()
                .gap(8.0)
                .py(6.0)
                .px(pad * 0.5)
                .radius(kit.radius.md)
                .child(el().key("sub-row-dot").w(8.0).h(20.0).center().child(
                    crate::nav::freshness_dot(failed, sub.last_refresh_at.is_some(), kit),
                ))
                .child(
                    col()
                        .key("sub-row-text")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(sub.label.clone())
                                .key("sub-row-label")
                                .font(kit.ty.ui_medium)
                                .color(kit.c.text_base)
                                .truncate(),
                        )
                        .child(
                            text(detail)
                                .key("sub-row-detail")
                                .font(kit.ty.small)
                                .color(tone)
                                .wrap(),
                        )
                        .child(
                            text(url_line)
                                .key("sub-row-url")
                                .font(kit.ty.small)
                                .color(kit.c.text_muted)
                                .truncate(),
                        ),
                )
                .child(
                    row()
                        .key("sub-row-actions")
                        .gap(2.0)
                        .shrink()
                        .child(refresh)
                        .child(edit)
                        .child(remove),
                ),
        );
    }
    list
}

/// What one refresh changed, as the store counted it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefreshSummary {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    /// The members that did not parse, and so were skipped.
    pub failed: usize,
}

/// One source's share of a finished batch.
pub struct RefreshResult {
    pub label: String,
    pub error: Option<String>,
    pub outcome: Option<RefreshSummary>,
}

/// The one line a batch is said in, and whether it is a failure.
pub struct RefreshWords {
    pub failed: bool,
    pub words: String,
}

/// The status line and the toast for a finished batch of refreshes: one story
/// for the whole batch, said once when the last source lands.
///
/// All landed: what changed. All failed: the first reason, and that the
/// members are kept. Mixed: what changed, and how many did not refresh.
/// Never a bare count, never "something went wrong".
pub fn refresh_words(results: &[RefreshResult]) -> RefreshWords {
    let failed: Vec<&RefreshResult> = results
        .iter()
        .filter(|result| result.error.is_some())
        .collect();
    let outcomes = || results.iter().filter_map(|result| result.outcome.as_ref());
    let added: usize = outcomes().map(|outcome| outcome.added).sum();
    let updated: usize = outcomes().map(|outcome| outcome.updated).sum();
    let removed: usize = outcomes().map(|outcome| outcome.removed).sum();
    let mut what: Vec<String> = Vec::new();
    if added > 0 {
        what.push(crate::forms::import::counted(
            added,
            "new config",
            "new configs",
        ));
    }
    if updated > 0 {
        what.push(tf!("form.sub.summary.updated", updated = updated));
    }
    if removed > 0 {
        what.push(crate::forms::import::counted(
            removed,
            "config removed",
            "configs removed",
        ));
    }
    // A member the server sent that did not parse is skipped, and said: a
    // refresh that kept nine of ten is not the same as one that kept ten.
    let skipped: usize = outcomes().map(|outcome| outcome.failed).sum();
    if skipped > 0 {
        what.push(tf!(
            "form.sub.summary.skipped",
            counted = crate::forms::import::counted(skipped, "member", "members")
        ));
    }
    let what = if what.is_empty() {
        t!("form.sub.summary.nothing").to_owned()
    } else {
        what.join(" \u{b7} ")
    };
    let subject = if results.len() == 1 {
        format!("\"{}\"", results[0].label)
    } else {
        crate::forms::import::counted(results.len(), "subscription", "subscriptions")
    };
    let words = if failed.is_empty() {
        tf!("form.sub.refreshed", subject = subject, what = what)
    } else if failed.len() == results.len() {
        tf!(
            "form.sub.refresh-failed",
            label = failed[0].label,
            error = failed[0]
                .error
                .as_deref()
                .unwrap_or_else(|| t!("form.sub.server-silent"))
        )
    } else {
        tf!(
            "form.sub.refresh-partial",
            subject = subject,
            what = what,
            counted = crate::forms::import::counted(failed.len(), "subscription", "subscriptions")
        )
    };
    RefreshWords {
        failed: !failed.is_empty(),
        words,
    }
}

/// Puts the keyboard on the URL, the first field, in the change that opened
/// the dialog.
pub fn focus_field(tx: &mut Tx) {
    tx.focus("sub-url", true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_add_form_auto_defaults_on() {
        let form = SubForm::blank();
        assert!(form.auto_refresh, "auto-refresh defaults on");
        assert_eq!(
            form.interval_secs, DEFAULT_AUTO_REFRESH_SECS,
            "interval defaults daily"
        );
        assert_eq!(form.group.text, "");
        assert_eq!(form.effective_group(), DEFAULT_GROUP);
        assert!(form.baseline.is_none(), "a blank draft adds");
        assert_eq!(
            interval_index(form.interval_secs),
            Some(4),
            "the daily segment"
        );
    }

    /// Old `tests/engine.rs`: six distinct labels, and `always` for zero.
    #[test]
    fn t08_interval_presets_six_distinct_labels() {
        assert_eq!(
            INTERVAL_PRESETS,
            &[0, 3_600, 21_600, 43_200, 86_400, 604_800]
        );
        let mut labels: Vec<String> = INTERVAL_PRESETS
            .iter()
            .map(|secs| interval_label(*secs))
            .collect();
        labels.sort();
        labels.dedup();
        assert_eq!(labels.len(), 6, "six distinct labels: {labels:?}");
        assert_eq!(interval_label(0), "always");
        assert_eq!(interval_label(86_400), "24h");
        assert_eq!(interval_label(604_800), "7d");
    }

    /// Old `tests/engine.rs`: the label drops a user, a token and a query.
    #[test]
    fn subscription_label_strips_credentials_and_query() {
        assert_eq!(label_from_url("https://example.com/sub.txt"), "example.com");
        assert_eq!(
            label_from_url("https://user:pw@example.com:8443/sub?token=abc"),
            "example.com:8443"
        );
        assert_eq!(
            label_from_url("https://example.com?token=abc"),
            "example.com"
        );
        assert_eq!(label_from_url("not a url"), "not a url");
        assert_eq!(label_from_url(""), "Subscription");
    }

    #[test]
    fn the_interval_picker_is_one_exclusive_choice() {
        assert_eq!(interval_index(3_600), Some(1));
        assert_eq!(interval_index(86_400), Some(4));
        assert_eq!(
            interval_index(12_345),
            None,
            "an unknown interval is no segment"
        );
    }

    #[test]
    fn a_local_or_malformed_url_is_refused_on_the_field() {
        let mut form = SubForm::blank();
        assert_eq!(form.live_error().map(|(field, _)| field), Some("url"));
        form.url.replace_text("ftp://example.com/sub.txt");
        assert_eq!(form.live_error().map(|(field, _)| field), Some("url"));
        form.url.replace_text("http://127.0.0.1/sub.txt");
        let (_, words) = form.live_error().expect("a loopback URL is refused");
        assert!(words.contains("never fetched"), "{words}");
        form.url.replace_text("https://example.com/sub.txt");
        assert!(form.live_error().is_none());
        assert!(form.can_commit());
    }
}
