//! The inspector: one selected config's endpoint, health, route, session,
//! log and source; the aggregate for two or more; the resting card for none.
//!
//! It is `SplitView::inspector`, so it takes width from the table and never
//! height. The endpoint and the operate row stand outside the scroll, so they
//! are on screen on the first frame whatever the sections below do.

use manyproxy_core::preset::{GLOBAL_PRESET_BYPASS_LAN_ID, GLOBAL_PRESET_PROXY_ALL_ID};
use manyproxy_core::{
    chain_nodes_of, failure_label, format_bytes, format_last_refresh, is_chain_protocol,
    proxy_urls, requires_lan_confirm, row_source, upstream_host_port, url_test_sparkline, Group,
    HealthCause, HealthHistoryEntry, ProxyConfig, RowHealth, RowState,
};
use rune::time::LocalTime;
use rune::{col, el, row, text, El, Shape, Tx};
use rune_i18n::Key;
use rune_kit::{
    Button, ButtonVariant, Card, Collapsible, ControlSize, IconButton, IconButtonVariant, Kit,
    Menu, MenuItem,
};

use crate::palette;
use crate::{batch::BatchVerb, t, tf, tk, App, Confirm, ConsoleScope, ConsoleTab};

/// The last probe table's rows.
const PROBE_ROWS: usize = 10;

/// The engine lines the log section keeps.
const LOG_LINES: usize = 5;

/// The sparkline: a custom `El`, because the kit has no chart smaller than a
/// full `LineChart`. Missing kit feature: a sparkline. It draws on reply with
/// `tx.instant()` and never animates.
pub fn sparkline(latencies: &[u64], kit: &Kit) -> El {
    let values = latencies.to_vec();
    let ink = kit.c.text_muted;
    el().key("sparkline")
        .h(12.0)
        .shape_with(move |[width, height], _| {
            if values.len() < 2 || width <= 0.0 || height <= 0.0 {
                return Shape::new();
            }
            let max = values.iter().copied().max().unwrap_or(0) as f32;
            let min = values.iter().copied().min().unwrap_or(0) as f32;
            let span = (max - min).max(1.0);
            let step = width / (values.len() - 1) as f32;
            let points: Vec<[f32; 2]> = values
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    [
                        index as f32 * step,
                        height - ((*value as f32 - min) / span) * (height - 2.0) - 1.0,
                    ]
                })
                .collect();
            Shape::new().stroke(points, 1.0, ink)
        })
        .a11y_hidden()
}

/// The inspector's content, inside the pane the `SplitView` lays out.
pub fn inspector(app: &App, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    let body = match app.table.selected_len() {
        0 => resting(kit),
        1 => app
            .single_selected()
            .map_or_else(|| resting(kit), |config| one(app, config, kit, layer)),
        _ => aggregate(app, kit, layer),
    };
    col()
        .key("inspector")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(12.0)
        .child(body)
}

/// No selection: one bordered card that names what the inspector shows.
fn resting(kit: &'static Kit) -> El {
    col().key("inspector-resting-body").w_full().gap(8.0).child(
        Card::new()
            .title(t!("inspector.resting.title"), Some(kit.glyph.dash))
            .description(t!("inspector.resting.description"))
            .build(kit)
            .key("inspector-resting")
            .border(1.0, kit.c.border_muted)
            .radius(kit.radius.md),
    )
}

/// One selected config: the endpoint and operate row pinned, then the
/// sections that have something to say.
fn one(app: &App, config: &ProxyConfig, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    let running = app.running.contains(&config.id);
    let mut sections = col().key("inspector-section-list").w_full().gap(8.0);
    if running {
        sections = sections.child(health_section(app, config, kit));
    }
    sections = sections.child(route_section(app, config, kit));
    if running {
        sections = sections.child(session_section(app, config, kit));
    }
    if let Some(log) = log_section(app, config, kit) {
        sections = sections.child(log);
    }
    sections = sections.child(source_section(app, config, kit));
    col()
        .key("inspector-one")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(8.0)
        .child(endpoint_section(app, config, kit))
        .child(operate_row(
            app,
            std::slice::from_ref(config),
            kit,
            layer,
            true,
        ))
        .child(
            col()
                .key("inspector-sections")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(Default::default())
                .child(sections),
        )
}

/// Two or more selected: the count, the operate row, and only the fields that
/// differ across the set.
fn aggregate(app: &App, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    let ids = app.selected_ids();
    let rows: Vec<ProxyConfig> = ids.iter().filter_map(|id| app.row(id).cloned()).collect();
    let serving = rows
        .iter()
        .filter(|row| app.running.contains(&row.id))
        .count();
    let dead = rows
        .iter()
        .filter(|row| app.health.get(&row.id).is_some_and(RowHealth::is_dead))
        .count();
    let count = tf!(
        "inspector.aggregate.count",
        selected = rows.len(),
        serving = serving,
        dead = dead
    );
    let mut body = col().key("inspector-aggregate").w_full().gap(8.0).child(
        text(count.clone())
            .key("aggregate-count")
            .role("status")
            .label(count)
            .font(kit.ty.ui_medium)
            .color(kit.c.text_base),
    );
    let hidden = app.selection_hidden_count();
    if hidden > 0 {
        body = body.child(
            Button::new(tf!("inspector.aggregate.hidden", hidden = hidden))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|app: &mut App| app.clear_filters())
                .build(kit)
                .key("aggregate-hidden"),
        );
    }
    body = body.child(operate_row(app, &rows, kit, layer, false));
    for (key, label, value) in varying_fields(app, &rows) {
        body = body.child(field(crate::i18n::text(label), value, &key, kit));
    }
    body
}

/// The fields whose value is not the same across every selected row. The
/// label is a catalogue key, resolved by the caller.
fn varying_fields(app: &App, rows: &[ProxyConfig]) -> Vec<(String, Key, String)> {
    let values =
        |get: &dyn Fn(&ProxyConfig) -> String| -> Vec<String> { rows.iter().map(get).collect() };
    let same = |values: &[String]| values.windows(2).all(|pair| pair[0] == pair[1]);
    let mut out = Vec::new();
    let mut add = |key: &str, label: Key, values: Vec<String>| {
        if !same(&values) {
            out.push((key.to_owned(), label, values.join(" \u{b7} ")));
        }
    };
    add(
        "aggregate-protocol",
        tk!("inspector.field.protocol"),
        values(&|row| row.protocol.clone()),
    );
    add(
        "aggregate-group",
        tk!("inspector.field.group"),
        values(&|row| crate::columns::group_display(&row.group).into_owned()),
    );
    add(
        "aggregate-upstream",
        tk!("inspector.field.upstream"),
        values(&|row| {
            upstream_host_port(row).unwrap_or_else(|| t!("inspector.field.none").to_owned())
        }),
    );
    add(
        "aggregate-preset",
        tk!("inspector.field.preset"),
        values(&|row| preset_name(app, row)),
    );
    add(
        "aggregate-auto-start",
        tk!("inspector.field.auto-start"),
        values(&|row| {
            crate::i18n::text(if row.enabled {
                tk!("inspector.on")
            } else {
                tk!("inspector.off")
            })
            .to_owned()
        }),
    );
    add(
        "aggregate-source",
        tk!("inspector.field.source"),
        values(&|row| source_label(app, row)),
    );
    out
}

/// The endpoint block: both full URLs, a Copy each, muted while stopped, and
/// the LAN warning when the bind reaches beyond the loopback.
fn endpoint_section(app: &App, config: &ProxyConfig, kit: &'static Kit) -> El {
    let running = app.running.contains(&config.id);
    let (socks, http) = proxy_urls(&config.bind_ip, config.port);
    let lan = requires_lan_confirm(&config.bind_ip);
    let tones = palette::tones(kit.dark);
    let url_color = if !running {
        kit.c.text_muted
    } else if lan {
        tones.advisory_text[0]
    } else {
        kit.c.text_base
    };
    let mut section = col()
        .key("inspector-endpoint")
        .w_full()
        .gap(4.0)
        .child(
            text(t!("inspector.field.endpoint"))
                .key("endpoint-title")
                .font(kit.ty.small_medium)
                .color(kit.c.text_muted),
        )
        .child(endpoint_line(
            t!("inspector.socks"),
            &socks,
            "endpoint-socks",
            "copy-socks",
            url_color,
            kit,
        ))
        .child(endpoint_line(
            t!("inspector.http"),
            &http,
            "endpoint-http",
            "copy-http",
            url_color,
            kit,
        ));
    if lan {
        section = section.child(
            text(tf!("inspector.lan", bind = config.bind_ip.trim()))
                .key("inspector-lan")
                .role("status")
                .font(kit.ty.small)
                .color(tones.advisory_text[0]),
        );
    }
    if !running {
        section = section.child(
            text(t!("inspector.not-serving.hint"))
                .key("endpoint-stopped")
                .font(kit.ty.small)
                .color(kit.c.text_muted),
        );
    }
    section
}

fn endpoint_line(
    scheme: &str,
    url: &str,
    line_key: &'static str,
    key: &'static str,
    color: rune::Color,
    kit: &Kit,
) -> El {
    let copied = url.to_owned();
    row()
        .key(line_key)
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(scheme)
                .key("scheme")
                .w(46.0)
                .shrink()
                .font(kit.ty.small)
                .color(kit.c.text_muted),
        )
        .child(
            text(url.to_owned())
                .key("url")
                .grow(1.0)
                .min_w(0.0)
                .font(kit.ty.mono.features("'tnum' 1"))
                .color(color)
                .truncate()
                .help(url.to_owned()),
        )
        .child(
            IconButton::new(kit.glyph.copy)
                .variant(IconButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .label(tf!("batch.row.copy-url", scheme = scheme))
                .on_press(move |_app: &mut App, tx: &mut Tx| tx.copy(copied.clone()))
                .build(kit)
                .key(key),
        )
}

/// The operate row. A serving row offers Stop, a failed one Retry, the rest
/// Start. With two or more selected the verbs act on the set.
fn operate_row(
    app: &App,
    rows: &[ProxyConfig],
    kit: &'static Kit,
    layer: &mut Vec<El>,
    single: bool,
) -> El {
    let id = rows.first().map(|row| row.id.clone());
    let running = id.as_deref().is_some_and(|id| app.running.contains(id));
    let failed = id
        .as_deref()
        .and_then(|id| app.health.get(id))
        .is_some_and(RowHealth::is_dead);
    let (start_label, verb) = if !single {
        (t!("batch.verb.start"), BatchVerb::Start)
    } else if running {
        (t!("batch.verb.stop"), BatchVerb::Stop)
    } else if failed {
        (t!("inspector.retry"), BatchVerb::Start)
    } else {
        (t!("batch.verb.start"), BatchVerb::Start)
    };
    let more = inspector_more(app, rows, kit, layer, single);
    let start_id = id.clone();
    let test_id = id.clone();
    let edit_id = id.clone();
    row()
        .key("inspector-operate")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            Button::new(start_label)
                .on_press(move |app: &mut App| match (single, &start_id) {
                    (true, Some(id)) => app.row_action(id.clone(), verb),
                    _ => app.batch(verb),
                })
                .build(kit)
                .key("inspector-start"),
        )
        .child(
            Button::new(t!("batch.verb.test"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |app: &mut App| {
                    let ids: Vec<String> = if single {
                        test_id.clone().into_iter().collect()
                    } else {
                        app.selected_ids()
                    };
                    app.batch_over(BatchVerb::Test, ids);
                })
                .build(kit)
                .key("inspector-test"),
        )
        .child(
            Button::new(t!("verb.edit-endpoint.name"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |app: &mut App, tx: &mut Tx| {
                    // The same draft the endpoint pencil and Ctrl+E open.
                    match &edit_id {
                        Some(id) => app.open_editor_for(id, crate::EditorKind::Endpoint, tx),
                        None => app.open_editor(crate::EditorKind::Endpoint, tx),
                    }
                })
                .build(kit)
                .key("inspector-edit-endpoint"),
        )
        .child(more)
}

/// The operate row's More: the same verbs without a second bar.
fn inspector_more(
    app: &App,
    rows: &[ProxyConfig],
    kit: &'static Kit,
    layer: &mut Vec<El>,
    single: bool,
) -> El {
    let id = rows.first().map(|row| row.id.clone());
    let running = id.as_deref().is_some_and(|id| app.running.contains(id));
    let start_verb = if single && running {
        BatchVerb::Stop
    } else {
        BatchVerb::Start
    };
    let start_id = id.clone();
    let test_id = id.clone();
    let menu = Menu::new("inspector-more")
        .trigger(
            Button::new("\u{22ef}")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|app: &mut App| app.inspector_more = !app.inspector_more)
                .build(kit)
                .key("inspector-more"),
        )
        .label(t!("inspector.more.label"))
        .open(app.inspector_more)
        .on_close(|app: &mut App| app.inspector_more = false)
        .item(
            MenuItem::new(crate::i18n::text(if start_verb == BatchVerb::Stop {
                tk!("batch.verb.stop")
            } else {
                tk!("batch.verb.start")
            }))
            .key("inspector-more-start")
            .on_select(move |app: &mut App| {
                app.inspector_more = false;
                match (single, &start_id) {
                    (true, Some(id)) => app.row_action(id.clone(), start_verb),
                    _ => app.batch(start_verb),
                }
            }),
        )
        .item(
            MenuItem::new(t!("batch.verb.test"))
                .key("inspector-more-test")
                .on_select(move |app: &mut App| {
                    app.inspector_more = false;
                    let ids: Vec<String> = if single {
                        test_id.clone().into_iter().collect()
                    } else {
                        app.selected_ids()
                    };
                    app.batch_over(BatchVerb::Test, ids);
                }),
        );
    menu.build(kit, layer)
}

/// The health section: the verdict, the sparkline at full width, the last ten
/// probes, the cause in the glossary's three kinds, and the test URL.
fn health_section(app: &App, config: &ProxyConfig, kit: &'static Kit) -> El {
    let health = app.health.get(&config.id);
    let history = app
        .history
        .get(&config.id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let latencies = url_test_sparkline(history, 120);
    let tones = palette::tones(kit.dark);
    let (verdict, tone) = verdict(health, kit);
    let mut body = col().key("health-body").w_full().gap(6.0).child(
        text(verdict.clone())
            .key("health-verdict")
            .role("status")
            .label(verdict)
            .font(kit.ty.ui_medium)
            .color(tone),
    );
    if latencies.len() >= 2 {
        body = body.child(
            sparkline(&latencies, kit)
                .w_full()
                .h(32.0)
                .key("health-sparkline"),
        );
    }
    if !history.is_empty() {
        body = body.child(probe_table(history, kit));
    }
    if let Some(health) = health.filter(|health| health.state == RowState::Dead) {
        if let Some(cause) = &health.cause {
            let kind = health
                .cause_kind
                .map(|cause| crate::i18n::text(cause_key(cause)))
                .unwrap_or_else(|| t!("inspector.cause.egress"));
            body = body
                .child(field(
                    t!("inspector.field.cause"),
                    kind.to_owned(),
                    "health-cause",
                    kit,
                ))
                .child(
                    text(cause.clone())
                        .key("health-cause-detail")
                        .font(kit.ty.small)
                        .color(tones.failed_text[0])
                        .wrap(),
                );
        }
    }
    let test_url = crate::settings::effective_test_url(&app.settings.test_url).to_owned();
    body = body
        .child(
            row()
                .key("health-test-url")
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(t!("inspector.test-url"))
                        .key("label")
                        .font(kit.ty.small)
                        .color(kit.c.text_muted),
                )
                .child(
                    text(test_url.clone())
                        .key("value")
                        .grow(1.0)
                        .min_w(0.0)
                        .font(kit.ty.small)
                        .color(kit.c.text_muted)
                        .truncate()
                        .help(test_url),
                )
                .child(
                    Button::new(t!("inspector.change"))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .help(t!("inspector.change-help"))
                        .on_press(|app: &mut App, tx: &mut Tx| {
                            app.open_settings(crate::settings::Section::Network, "test-url", tx)
                        })
                        .build(kit)
                        .key("inspector-test-url"),
                ),
        )
        // The clear stands under that row at its end, as Change does: the
        // pane is too narrow for both verbs on one line with the URL.
        .child(
            row().key("health-clear").w_full().justify_end().child(
                Button::new(t!("dialog.clear-health.title"))
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(|app: &mut App| app.confirm = Some(Confirm::ClearHealth))
                    .build(kit)
                    .key("inspector-clear-health"),
            ),
        );
    section(
        "inspector-health",
        t!("inspector.section.health"),
        app,
        kit,
        body,
    )
}

fn verdict(health: Option<&RowHealth>, kit: &Kit) -> (String, rune::Color) {
    let failed = palette::tones(kit.dark).failed_text[0];
    match health.map(|health| &health.state) {
        None | Some(RowState::Unknown) => (
            t!("inspector.verdict.untested").to_owned(),
            kit.c.text_muted,
        ),
        Some(RowState::Live) => {
            let latency = health.and_then(|health| health.latency_ms);
            (
                latency.map_or_else(
                    || t!("inspector.verdict.live").to_owned(),
                    |ms| tf!("inspector.verdict.live-ms", ms = ms),
                ),
                kit.c.text_base,
            )
        }
        Some(RowState::Dead) => {
            let word = health
                .and_then(|health| health.cause.as_deref())
                .map(failure_label)
                .unwrap_or_else(|| t!("phase.failed"));
            (tf!("inspector.verdict.dead", word = word), failed)
        }
    }
}

/// A health cause's catalogue key.
fn cause_key(cause: HealthCause) -> Key {
    match cause {
        HealthCause::Dns => tk!("inspector.cause.dns"),
        HealthCause::Local => tk!("inspector.cause.local"),
        HealthCause::Egress => tk!("inspector.cause.egress"),
    }
}

/// The last ten probes, oldest first, as a small table.
fn probe_table(history: &[HealthHistoryEntry], kit: &'static Kit) -> El {
    let start = history.len().saturating_sub(PROBE_ROWS);
    let mut table = col().key("health-probes").w_full().gap(2.0).child(
        row()
            .key("probe-head")
            .w_full()
            .gap(6.0)
            .child(probe_cell("Time", 48.0, kit))
            .child(probe_cell("Kind", 0.0, kit))
            .child(probe_cell("Result", 0.0, kit)),
    );
    for (index, entry) in history[start..].iter().enumerate() {
        let result = match (&entry.error, entry.latency_ms) {
            (Some(error), _) => failure_label(error).to_owned(),
            (None, Some(ms)) => tf!("inspector.ms", ms = ms),
            (None, None) => "\u{2014}".to_owned(),
        };
        table = table.child(
            row()
                .key(format!("probe-{index}"))
                .w_full()
                .gap(6.0)
                .child(probe_cell(&clock(entry.at), 48.0, kit))
                .child(probe_cell(&entry.kind, 0.0, kit))
                .child(probe_cell(&result, 0.0, kit)),
        );
    }
    table
}

fn probe_cell(value: &str, width: f32, kit: &Kit) -> El {
    let cell = text(value.to_owned())
        .font(kit.ty.mono.features("'tnum' 1"))
        .color(kit.c.text_muted)
        .truncate();
    if width > 0.0 {
        cell.w(width).shrink()
    } else {
        cell.grow(1.0).min_w(0.0)
    }
}

/// The route: protocol, upstream, the chain's hops, auto-start and preset.
fn route_section(app: &App, config: &ProxyConfig, kit: &'static Kit) -> El {
    let mut body = col()
        .key("route-body")
        .w_full()
        .gap(4.0)
        .child(field(
            t!("inspector.field.protocol"),
            config.protocol.clone(),
            "route-protocol",
            kit,
        ))
        .child(field(
            t!("inspector.field.upstream"),
            upstream_host_port(config).unwrap_or_else(|| t!("inspector.field.none").to_owned()),
            "route-upstream",
            kit,
        ));
    if is_chain_protocol(&config.protocol) {
        for (index, node) in chain_nodes_of(&config.params).iter().enumerate() {
            body = body.child(hop_row(app, node.as_str(), index, kit));
        }
    }
    body = body
        .child(field(
            t!("inspector.field.auto-start"),
            crate::i18n::text(if config.enabled {
                tk!("inspector.on")
            } else {
                tk!("inspector.off")
            })
            .to_owned(),
            "route-auto-start",
            kit,
        ))
        .child(preset_line(app, config, kit));
    section(
        "inspector-route",
        t!("inspector.section.route"),
        app,
        kit,
        body,
    )
}

/// The route's preset line. Shows the effective active routing: an attached
/// custom preset or `Proxy all (no bypass)`, or `Global default (<name>)` when
/// unattached. The line is the attach door: it opens the picker.
fn preset_line(app: &App, config: &ProxyConfig, kit: &'static Kit) -> El {
    let attached = config
        .preset_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    let words = match attached {
        Some(id) => {
            let name = app.preset_display_name(id);
            tf!("inspector.preset.effective", name = name)
        }
        None => {
            let name = app.preset_display_name(&app.global_preset_id);
            tf!("inspector.preset.global-default", name = name)
        }
    };
    let id = config.id.clone();
    row()
        .key("route-preset")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(words.clone())
                .key("route-preset-text")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .wrap(),
        )
        .child(
            Button::new(if attached.is_some() {
                t!("inspector.change")
            } else {
                t!("form.preset.attach")
            })
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .help(if attached.is_some() {
                t!("inspector.preset.change-help")
            } else {
                t!("inspector.preset.choose-help")
            })
            .on_press(move |app: &mut App| app.open_attach(&id))
            .build(kit)
            .key("route-preset-attach"),
        )
}

fn hop_row(app: &App, node: Option<&str>, index: usize, kit: &Kit) -> El {
    let key = format!("route-hop-{index}");
    match node {
        Some(id) => {
            let id = id.trim();
            match app.row(id) {
                Some(hop) => {
                    let select = id.to_owned();
                    Button::new(hop.name.clone())
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .on_press(move |app: &mut App| app.select_config(&select))
                        .build(kit)
                        .key(key)
                }
                None => field(
                    &tf!("inspector.hop", index = index + 1),
                    tf!("inspector.hop.unknown", id = id),
                    &key,
                    kit,
                ),
            }
        }
        None => field(
            &tf!("inspector.hop", index = index + 1),
            t!("inspector.hop.inline").to_owned(),
            &key,
            kit,
        ),
    }
}

/// The session: since when, traffic, the last probe, and the one state note.
fn session_section(app: &App, config: &ProxyConfig, kit: &'static Kit) -> El {
    let mut body = col().key("session-body").w_full().gap(4.0);
    if app.running.contains(&config.id) {
        // Both figures are relative to the worker's clock as the last reply
        // carried it: a view reads no clock of its own.
        if let Some(now) = app.now {
            if let Some(since) = app.started_at.get(&config.id).copied() {
                body = body.child(field(
                    t!("inspector.serving-since"),
                    format!("{} \u{b7} {}", clock(since), elapsed(since, now)),
                    "session-since",
                    kit,
                ));
            }
        }
        let (rx, tx) = app.traffic.get(&config.id).copied().unwrap_or_default();
        body = body.child(field(
            t!("inspector.traffic"),
            tf!(
                "inspector.traffic.value",
                up = format_bytes(tx),
                down = format_bytes(rx)
            ),
            "session-traffic",
            kit,
        ));
        let last = app
            .history
            .get(&config.id)
            .and_then(|history| history.last())
            .map(|entry| entry.at);
        body = body.child(field(
            t!("inspector.last-probe"),
            match (last, app.now) {
                (Some(at), Some(now)) => ago(at, now),
                _ => t!("inspector.no-probe-yet").to_owned(),
            },
            "session-last-probe",
            kit,
        ));
    } else {
        body = body.child(
            text(t!("phase.serving.not"))
                .key("session-stopped")
                .font(kit.ty.ui)
                .color(kit.c.text_muted),
        );
    }
    if config.enabled {
        body = body.child(
            text(t!("inspector.restore-note"))
                .key("session-note")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        );
    }
    section(
        "inspector-session",
        t!("inspector.section.session"),
        app,
        kit,
        body,
    )
}

/// The last five engine lines for this config, and the one console link. A
/// config with no lines has no section.
fn log_section(app: &App, config: &ProxyConfig, kit: &'static Kit) -> Option<El> {
    let lines = app.logs.get(&config.id).map(Vec::as_slice).unwrap_or(&[]);
    if lines.is_empty() {
        return None;
    }
    let mut body = col().key("log-body").w_full().gap(2.0);
    for (index, line) in lines.iter().rev().take(LOG_LINES).enumerate() {
        body = body.child(
            text(line.clone())
                .key(format!("log-line-{index}"))
                .font(kit.ty.mono)
                .color(kit.c.text_muted)
                .truncate(),
        );
    }
    body = body.child(
        Button::new(t!("inspector.open-console"))
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(|app: &mut App, tx: &mut Tx| app.open_console(tx))
            .build(kit)
            .key("inspector-open-console"),
    );
    Some(section(
        "inspector-log",
        t!("inspector.section.log"),
        app,
        kit,
        body,
    ))
}

/// The source: the owning group's name, with the link's last refresh and a
/// Refresh when the group holds a link.
fn source_section(app: &App, config: &ProxyConfig, kit: &'static Kit) -> El {
    let group = config
        .group_id
        .as_deref()
        .and_then(|id| app.groups.iter().find(|group| group.id == id));
    let mut body = col().key("source-body").w_full().gap(4.0).child(
        text(source_label(app, config))
            .key("source-label")
            .font(kit.ty.ui)
            .color(kit.c.text_base),
    );
    if let Some(group) = group {
        if group.url.is_some() {
            body = body
                .child(
                    text(match app.now {
                        Some(now) => tf!(
                            "inspector.source.last-refresh",
                            when = format_last_refresh(group.last_refresh_at, now)
                        ),
                        // No reply has carried the worker's clock yet, so there
                        // is no relative figure to state.
                        None => t!("inspector.source.last-refresh.unknown").to_owned(),
                    })
                    .key("source-refresh-at")
                    .font(kit.ty.small)
                    .color(kit.c.text_muted),
                )
                .child(
                    Button::new(t!("nav.group.refresh"))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .on_press({
                            let id = group.id.clone();
                            move |app: &mut App| app.refresh_group(&id)
                        })
                        .build(kit)
                        .key("source-refresh"),
                );
        }
    }
    section(
        "inspector-source",
        t!("inspector.section.source"),
        app,
        kit,
        body,
    )
}

/// A collapsible section, open unless the user folded it shut.
fn section(key: &'static str, title: &'static str, app: &App, kit: &Kit, body: El) -> El {
    let open = !app.inspector_closed.contains(key);
    Collapsible::new(title, open)
        .on_toggle(move |app: &mut App| app.toggle_inspector_section(key))
        .child(body)
        .build(kit)
        .key(key)
}

/// The catalogue keys a field's label comes from: the widest of their words
/// at the kit's text size is the label column, so a label never runs into
/// its value at any text size and the values line up. Missing kit feature: a
/// key-value list that sizes its own label column.
const FIELD_LABELS: [Key; 11] = [
    tk!("inspector.field.auto-start"),
    tk!("inspector.field.cause"),
    tk!("inspector.field.group"),
    tk!("inspector.field.preset"),
    tk!("inspector.field.protocol"),
    tk!("inspector.field.source"),
    tk!("inspector.field.upstream"),
    tk!("inspector.hop"),
    tk!("inspector.last-probe"),
    tk!("inspector.serving-since"),
    tk!("inspector.traffic"),
];

/// The label column's width: the widest field label, in the kit's small type.
fn label_column(kit: &Kit) -> f32 {
    FIELD_LABELS
        .iter()
        .map(|key| rune::text::advance(crate::i18n::text(*key), kit.ty.small))
        .fold(0.0, f32::max)
        .round()
}

/// A label and a value on one line. The label column is as wide as the
/// widest label at this text size, so no label is cut and every value starts
/// at one edge; a label that still outgrows it is cut with its words kept
/// as the tooltip.
fn field(label: &str, value: String, key: &str, kit: &Kit) -> El {
    let column = label_column(kit);
    row()
        .key(key.to_owned())
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(label.to_owned())
                .key("label")
                .w(column)
                .shrink()
                .min_w(0.0)
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .truncate()
                .help(label.to_owned()),
        )
        .child(
            text(value)
                .key("value")
                .grow(1.0)
                .min_w(0.0)
                .font(kit.ty.ui)
                .color(kit.c.text_base)
                .truncate(),
        )
}

fn source_label(app: &App, config: &ProxyConfig) -> String {
    let names: std::collections::HashMap<String, String> = app
        .groups
        .iter()
        .map(|group: &Group| (group.id.clone(), group.name.clone()))
        .collect();
    row_source(config, &names)
}

fn preset_name(app: &App, config: &ProxyConfig) -> String {
    match config
        .preset_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        Some(GLOBAL_PRESET_BYPASS_LAN_ID) => t!("inspector.preset.bypass-lan").to_owned(),
        Some(GLOBAL_PRESET_PROXY_ALL_ID) => t!("inspector.preset.proxy-all").to_owned(),
        Some(id) => app
            .preset_names
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_owned()),
        None => tf!(
            "inspector.preset.global-default",
            name = app.preset_display_name(&app.global_preset_id)
        ),
    }
}

/// A probe's time of day, on the user's wall clock.
fn clock(secs: i64) -> String {
    let at = LocalTime::at(secs.saturating_mul(1000));
    format!("{:02}:{:02}", at.hour, at.minute)
}

/// How long a serving row has been up, at the worker's `now`.
fn elapsed(since: i64, now: i64) -> String {
    let secs = now.saturating_sub(since).max(0) as u64;
    let hours = secs / 3_600;
    let minutes = (secs % 3_600) / 60;
    if hours > 0 {
        tf!("inspector.elapsed.h-m", hours = hours, minutes = minutes)
    } else {
        tf!("inspector.elapsed.m", minutes = minutes)
    }
}

/// How long ago a probe ran, at the worker's `now`.
fn ago(at: i64, now: i64) -> String {
    let secs = now.saturating_sub(at).max(0);
    if secs < 60 {
        tf!("inspector.ago.s", secs = secs)
    } else if secs < 3_600 {
        tf!("inspector.ago.m", minutes = secs / 60)
    } else {
        tf!("inspector.ago.h", hours = secs / 3_600)
    }
}

impl App {
    /// Folds one section shut, or opens it again.
    pub fn toggle_inspector_section(&mut self, key: &'static str) {
        if !self.inspector_closed.remove(key) {
            self.inspector_closed.insert(key);
        }
    }

    /// Selects one config from the inspector, the same selection a row click
    /// makes.
    pub fn select_config(&mut self, id: &str) {
        if self.row(id).is_some() {
            self.table.select(crate::row_key(id));
            self.cursor_moved();
        }
    }

    /// The selected rows the current query keeps out of view.
    pub fn selection_hidden_count(&self) -> usize {
        self.selected_ids()
            .iter()
            .filter(|id| !self.visible.contains(*id))
            .count()
    }

    /// Opens the console on Logs, scoped to the selection.
    pub fn open_console(&mut self, tx: &mut Tx) {
        self.console_tab = ConsoleTab::Logs;
        self.console_scope = ConsoleScope::Selected;
        if !self.console_open {
            self.toggle_console(tx);
        }
    }

    /// Asks the worker to delete every stored probe result.
    pub fn clear_health(&mut self) {
        self.send(crate::Job::ClearHealth);
    }
}
