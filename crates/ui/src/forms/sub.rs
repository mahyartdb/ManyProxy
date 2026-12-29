//! The group manager's draft: a name, a link, and — only while a link is
//! set — auto-refresh with a per-group interval.
//!
//! Belongs: the draft, its live validation, the interval choices, the name a
//! bare link earns, and the one body the dialog builds. Not here: the store
//! write or the fetch, which the worker makes (`crate::lib`), or the footer
//! and field grammar (`crate::dialog`).
//!
//! A group's link is a credential: it usually carries a token. The field the
//! user edits it in is a plain one, because a token the user cannot select,
//! paste into or fix a typo in is a field they cannot use. The token is
//! protected where it rests (core seals it) and wherever it is listed: every
//! list shows the link redacted, never whole.

use manyproxy_core::{
    format_interval_secs, http_subscription_warning, redact_link, subscription_fetch_policy, Group,
    SubscriptionFetchPolicy, DEFAULT_AUTO_REFRESH_SECS,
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

/// The name a bare group link earns: its host, without a user or a token in
/// front of it. `Group` when the link has no host to read.
pub fn name_from_url(url: &str) -> String {
    let after = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = after.split(['/', '?', '#']).next().unwrap_or(after);
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.trim();
    if host.is_empty() {
        "Group".to_owned()
    } else {
        host.to_owned()
    }
}

/// The draft one dialog edits. It lives on `App` whether or not the dialog
/// is open, so a field's `on_edit` accessor is always valid.
pub struct GroupForm {
    pub name: TextEdit,
    pub url: TextEdit,
    pub auto_refresh: bool,
    pub interval_secs: i64,
    /// The group the draft started from; `None` when adding.
    pub baseline: Option<Group>,
    /// The failure the last commit's reply carried, until a field changes.
    pub commit_error: Option<String>,
    /// Whether the user has edited the draft. A live error shows only once
    /// they have, or once a commit was refused: a fresh draft opens clean.
    pub touched: bool,
}

impl Default for GroupForm {
    fn default() -> GroupForm {
        GroupForm::blank()
    }
}

impl GroupForm {
    /// A blank draft: auto-refresh on, the daily interval, no link.
    pub fn blank() -> GroupForm {
        GroupForm {
            name: TextEdit::new(""),
            url: TextEdit::new(""),
            auto_refresh: true,
            interval_secs: DEFAULT_AUTO_REFRESH_SECS,
            baseline: None,
            commit_error: None,
            touched: false,
        }
    }

    /// A draft over an existing group: every field read back from it.
    pub fn prefilled(group: &Group) -> GroupForm {
        GroupForm {
            name: TextEdit::new(group.name.clone()),
            url: TextEdit::new(
                group
                    .url
                    .as_ref()
                    .map(|url| url.expose().to_owned())
                    .unwrap_or_default(),
            ),
            auto_refresh: group.auto_refresh,
            interval_secs: group.interval_secs,
            baseline: Some(group.clone()),
            commit_error: None,
            touched: false,
        }
    }

    /// The name the draft stores: what the user typed, or the link's host
    /// when they left it blank.
    pub fn effective_name(&self) -> String {
        let typed = self.name.text.trim();
        if typed.is_empty() {
            name_from_url(&self.url.text)
        } else {
            typed.to_owned()
        }
    }

    /// The link the draft commits: `None` makes the group manual.
    pub fn effective_url(&self) -> Option<String> {
        let trimmed = self.url.text.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    /// The first thing wrong with the draft: the field it belongs to and the
    /// words for it. `None` when the draft can be committed.
    pub fn live_error(&self) -> Option<(&'static str, String)> {
        let url = self.effective_url()?;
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
                self.effective_name() != before.name
                    || self.effective_url().as_deref()
                        != before.url.as_ref().map(|url| url.expose())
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

    /// The draft's element key: one per group, and one for a new group.
    pub fn draft_key(&self) -> String {
        format!(
            "group-draft-{}",
            self.baseline
                .as_ref()
                .map_or_else(|| "new".to_owned(), |group| group.id.clone())
        )
    }

    /// The dialog's body: the fields, the switch and interval a link brings,
    /// the failure a reply carried, and the list of groups under it.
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
                "sub-field-name",
                t!("form.group.name.label"),
                true,
                Some(t!("form.group.name.help")),
                field_control(
                    "sub-name",
                    labelled_input(t!("form.group.name.label"), &self.name)
                        .placeholder(name_from_url(url.as_deref().unwrap_or("")))
                        .on_edit(|app: &mut crate::App| &mut app.group_form.name)
                        .on_change(|app: &mut crate::App, _| app.group_form.touch())
                        .build(kit),
                ),
            ));
        draft = draft.child(dialog_field(
            kit,
            "sub-field-url",
            t!("form.group.url.label"),
            false,
            error("url").as_deref().or(Some(t!("form.group.url.help"))),
            field_control(
                "sub-url",
                labelled_input(t!("form.group.url.label"), &self.url)
                    .placeholder("https://\u{2026}")
                    .invalid(error("url").is_some())
                    .on_edit(|app: &mut crate::App| &mut app.group_form.url)
                    .on_change(|app: &mut crate::App, _| app.group_form.touch())
                    .build(kit),
            ),
        ));
        // The policy's own warning beside the field it is about: plaintext
        // http leaks the token in the link.
        if let Some(warning) = url.as_deref().and_then(http_subscription_warning) {
            draft = draft.child(
                text(warning.to_owned())
                    .key("sub-http-warning")
                    .role("status")
                    .font(kit.ty.small)
                    .color(crate::palette::tones(kit.dark).advisory_text[0])
                    .wrap(),
            );
        }
        // A link is what refreshes: without one the group is manual, and the
        // switch and interval have nothing to act on, so they stand down.
        let draft = if url.is_none() {
            draft
        } else {
            draft
                .child(
                    // A titled row with the switch at its end, as the Settings
                    // page lays its switch cards out: the kit's bare `Switch`
                    // keeps its label, description and control on one 16pt line.
                    ListRow::new(t!("form.group.auto.label"))
                        .key("sub-auto-row")
                        .description(t!("form.group.auto.help"))
                        .trailing(
                            Switch::new(self.auto_refresh)
                                .label(t!("form.group.auto.label"))
                                .hide_label()
                                .on_toggle(|app: &mut crate::App| {
                                    app.group_form.auto_refresh = !app.group_form.auto_refresh;
                                    app.group_form.touch();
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
                            text(t!("form.group.interval.caption"))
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
                            .label(t!("form.group.interval.label"))
                            .fit()
                            .on_pick(|app: &mut crate::App, index: usize, _| {
                                if let Some(secs) = INTERVAL_PRESETS.get(index) {
                                    app.group_form.interval_secs = *secs;
                                    app.group_form.touch();
                                }
                            })
                            .build(kit)
                            .key("sub-interval-options"),
                        ),
                )
        };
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
        // The groups scroll with the draft, under it: a list beside the
        // scroll would take the height the draft needs, and the fields would
        // overflow the dialog instead of scrolling.
        let content = match app.groups.is_empty() {
            true => draft,
            false => draft.child(groups(
                app,
                kit,
                self.baseline.as_ref().map(|group| group.id.as_str()),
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

/// Core's reason for a link the policy refuses, in the user's words: the
/// field names the fix, not the rule.
fn blocked_words(reason: &str) -> String {
    if reason.contains("internal") {
        "A link on this machine or your local network is never fetched. Import its file instead."
            .to_owned()
    } else {
        "A group link starts with http:// or https://.".to_owned()
    }
}

/// Every group as the manager lists it: its name, when it last refreshed,
/// how many configs it holds, and Refresh (linked groups), Edit, Remove link
/// and Delete (an empty manual group).
fn groups(app: &crate::App, kit: &'static Kit, editing: Option<&str>) -> El {
    let counts: std::collections::HashMap<&str, usize> = app
        .group_counts
        .iter()
        .map(|(id, _, count)| (id.as_str(), *count))
        .collect();
    let mut list = col()
        .key("sub-list")
        .w_full()
        .gap(8.0)
        .child(Divider::horizontal().build(kit).key("sub-list-divider"))
        .child(
            text(t!("form.group.list.title"))
                .key("sub-list-title")
                .font(kit.ty.small_medium)
                .color(kit.c.text_muted),
        );
    for group in &app.groups {
        let id = group.id.clone();
        let count = counts.get(group.id.as_str()).copied().unwrap_or(0);
        let linked = group.url.is_some();
        let freshness = match (app.now, group.last_refresh_at) {
            (Some(now), Some(last)) => tf!(
                "form.group.freshness.when",
                when = manyproxy_core::format_last_refresh(Some(last), now)
            ),
            (Some(_), None) => t!("form.group.freshness.never").to_owned(),
            (None, Some(_)) => t!("form.group.freshness.yes").to_owned(),
            (None, None) => t!("form.group.freshness.never").to_owned(),
        };
        let failed = group.last_error.is_some();
        let tone = if failed {
            crate::palette::tones(kit.dark).failed_text[0]
        } else {
            kit.c.text_muted
        };
        let manual = t!("form.group.manual").to_owned();
        let detail = if !linked {
            tf!(
                "form.group.detail.manual",
                counted = crate::forms::import::counted(count, "config", "configs"),
                kind = manual
            )
        } else if failed {
            tf!(
                "form.group.detail.failed",
                counted = crate::forms::import::counted(count, "config", "configs"),
                freshness = freshness
            )
        } else {
            tf!(
                "form.group.detail.every",
                counted = crate::forms::import::counted(count, "config", "configs"),
                freshness = freshness,
                interval = interval_label(group.interval_secs)
            )
        };
        let refresh = linked.then(|| {
            let id = id.clone();
            Button::new(t!("nav.group.refresh"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |app: &mut crate::App| app.refresh_group(&id))
                .build(kit)
                .key(format!("sub-refresh-{}", group.id))
        });
        let edit = {
            let target = group.clone();
            let edit_key = format!("sub-edit-{}", group.id);
            let editing_this = editing == Some(group.id.as_str());
            Button::new(t!("dialog.edit"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .expanded(editing_this)
                .on_press(move |app: &mut crate::App| app.edit_group(&target))
                .build(kit)
                .key(edit_key)
        };
        // Remove link is the way out of a feed: the group and its configs
        // stay, only the link goes. Delete is the way out of an empty manual
        // group; the store refuses one that still holds rows or a link, and
        // the reply says so if it does.
        let unlink = linked.then(|| {
            let id = id.clone();
            Button::new(t!("dialog.remove-link"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |app: &mut crate::App| app.remove_group_link(&id))
                .build(kit)
                .key(format!("sub-unlink-{}", group.id))
        });
        let delete = (!linked && count == 0).then(|| {
            let id = id.clone();
            Button::new(t!("dialog.delete"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |app: &mut crate::App| app.delete_group(&id))
                .build(kit)
                .key(format!("sub-delete-{}", group.id))
        });
        let url_line = linked
            .then(|| {
                let url = group.url.as_ref().map(|url| redact_link(url.expose()));
                url.map(|url| {
                    tf!(
                        "form.group.url-line",
                        url = url,
                        auto = crate::i18n::text(if group.auto_refresh {
                            tk!("console.on")
                        } else {
                            tk!("console.off")
                        })
                    )
                })
            })
            .flatten();
        // The kit's `ListRow` takes one muted description; this row's detail
        // is its own tone, because a failed refresh reads as one. So the row
        // is laid out here to the kit row's shape: the dot leads the name,
        // the two lines sit under it, and the verbs end the row.
        let pad = 20.0;
        let mut actions = row().key("sub-row-actions").gap(2.0).shrink();
        if let Some(refresh) = refresh {
            actions = actions.child(refresh);
        }
        if let Some(unlink) = unlink {
            actions = actions.child(unlink);
        }
        if let Some(delete) = delete {
            actions = actions.child(delete);
        }
        actions = actions.child(edit);
        let mut text_col = col()
            .key("sub-row-text")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(
                text(group.name.clone())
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
            );
        if let Some(url_line) = url_line {
            text_col = text_col.child(
                text(url_line)
                    .key("sub-row-url")
                    .font(kit.ty.small)
                    .color(kit.c.text_muted)
                    .truncate(),
            );
        }
        list = list.child(
            row()
                .key(format!("sub-row-{}", group.id))
                .w_full()
                .items_start()
                .gap(8.0)
                .py(6.0)
                .px(pad * 0.5)
                .radius(kit.radius.md)
                .child(el().key("sub-row-dot").w(8.0).h(20.0).center().child(
                    crate::nav::freshness_dot(
                        failed,
                        linked && group.last_refresh_at.is_some(),
                        kit,
                    ),
                ))
                .child(text_col)
                .child(actions),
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

/// One group's share of a finished batch.
pub struct RefreshResult {
    pub name: String,
    pub error: Option<String>,
    pub outcome: Option<RefreshSummary>,
}

/// The one line a batch is said in, and whether it is a failure.
pub struct RefreshWords {
    pub failed: bool,
    pub words: String,
}

/// The status line and the toast for a finished batch of refreshes: one story
/// for the whole batch, said once when the last group lands.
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
        what.push(tf!("form.group.summary.updated", updated = updated));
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
            "form.group.summary.skipped",
            counted = crate::forms::import::counted(skipped, "member", "members")
        ));
    }
    let what = if what.is_empty() {
        t!("form.group.summary.nothing").to_owned()
    } else {
        what.join(" \u{b7} ")
    };
    let subject = if results.len() == 1 {
        format!("\"{}\"", results[0].name)
    } else {
        crate::forms::import::counted(results.len(), "group", "groups")
    };
    let words = if failed.is_empty() {
        tf!("form.group.refreshed", subject = subject, what = what)
    } else if failed.len() == results.len() {
        tf!(
            "form.group.refresh-failed",
            name = failed[0].name,
            error = failed[0]
                .error
                .as_deref()
                .unwrap_or_else(|| t!("form.group.server-silent"))
        )
    } else {
        tf!(
            "form.group.refresh-partial",
            subject = subject,
            what = what,
            counted = crate::forms::import::counted(failed.len(), "group", "groups")
        )
    };
    RefreshWords {
        failed: !failed.is_empty(),
        words,
    }
}

/// Puts the keyboard on the name, the first field, in the change that opened
/// the dialog.
pub fn focus_field(tx: &mut Tx) {
    tx.focus("sub-name", true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_add_form_auto_defaults_on() {
        let form = GroupForm::blank();
        assert!(form.auto_refresh, "auto-refresh defaults on");
        assert_eq!(
            form.interval_secs, DEFAULT_AUTO_REFRESH_SECS,
            "interval defaults daily"
        );
        assert_eq!(form.effective_url(), None, "a blank draft is manual");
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

    /// Old `tests/engine.rs`: the name drops a user, a token and a query.
    #[test]
    fn group_name_strips_credentials_and_query() {
        assert_eq!(name_from_url("https://example.com/sub.txt"), "example.com");
        assert_eq!(
            name_from_url("https://user:pw@example.com:8443/sub?token=abc"),
            "example.com:8443"
        );
        assert_eq!(
            name_from_url("https://example.com?token=abc"),
            "example.com"
        );
        assert_eq!(name_from_url("not a url"), "not a url");
        assert_eq!(name_from_url(""), "Group");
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
    fn a_local_or_malformed_link_is_refused_on_the_field() {
        let mut form = GroupForm::blank();
        assert!(
            form.live_error().is_none(),
            "an empty link is a manual group"
        );
        form.url.replace_text("ftp://example.com/sub.txt");
        assert_eq!(form.live_error().map(|(field, _)| field), Some("url"));
        form.url.replace_text("http://127.0.0.1/sub.txt");
        let (_, words) = form.live_error().expect("a loopback link is refused");
        assert!(words.contains("never fetched"), "{words}");
        form.url.replace_text("https://example.com/sub.txt");
        assert!(form.live_error().is_none());
        assert!(form.can_commit());
    }
}
