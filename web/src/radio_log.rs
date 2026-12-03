// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A Meshtastic radio's own log, as meshctl takes it by syslog: among the
//! radio's device settings, as something to look into rather than to use,
//! with whether it is taken and where the radio sends it, and what it says
//! as it says it.

use crate::app::Live;
use crate::daemon::{self, Failure};
use crate::i18n::{t, t_string, use_i18n};
use crate::radios::Switch;
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{ErrorCode, LogLine, RadioLog, RadioLogState, RadioLogWay};

/// The lines of the log of the radio whose log is open, numbered as they
/// came: none, while none is.
pub type Feed = (Option<meshctl_api::RadioId>, Vec<(u64, LogLine)>);

/// How many lines are shown at most, the newest: the daemon keeps as many.
pub const SHOWN: usize = 5_000;

/// The lowest level shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Least {
    Debug,
    Info,
    Warning,
    Error,
}

impl Least {
    const ALL: [Self; 4] = [Self::Debug, Self::Info, Self::Warning, Self::Error];

    fn value(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }

    fn shows(self, level: &str) -> bool {
        rank(level) >= self as u8
    }
}

/// How grave a level is, as [`Least`] counts.
fn rank(level: &str) -> u8 {
    match level {
        "DEBUG" => 0,
        "INFO" => 1,
        "WARNING" => 2,
        _ => 3,
    }
}

/// When, as the browser's clock has it: hours, minutes and seconds.
fn clock(at: i64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(at as f64 * 1000.0));
    format!(
        "{:02}:{:02}:{:02}",
        date.get_hours(),
        date.get_minutes(),
        date.get_seconds()
    )
}

/// How many colours the parts of the firmware that speak are told apart by.
const HUES: u32 = 6;

/// The colour a part of the firmware speaks in: the same for each name,
/// whenever and on whichever radio.
fn hue(source: &str) -> u32 {
    // FNV-1a: steady across builds, unlike the standard library's hasher.
    let hash = source.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    hash % HUES
}

/// A line as it is written to a file.
fn as_text(line: &LogLine) -> String {
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(
        #[allow(clippy::cast_precision_loss)]
        {
            line.at as f64 * 1000.0
        },
    ));
    let when: String = date.to_iso_string().into();
    format!("{when} {:<8} [{}] {}", line.level, line.source, line.text)
}

#[component]
pub fn RadioLogPanel() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let log = RwSignal::new(None::<RadioLog>);
    let failed = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let notice = RwSignal::new(None::<Result<bool, Failure>>);
    let least = RwSignal::new(Least::Info);
    let search = RwSignal::new(String::new());
    // What is shown while paused: as it was then.
    let frozen = RwSignal::new(None::<Vec<(u64, LogLine)>>);

    // Read as it opens, and again as the radio is read anew: back from
    // starting again, above all. Its lines come as they are said.
    let read = move || {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        spawn_local(async move {
            let read = daemon::radio_log(radio).await;
            if live.selected.get_untracked() != Some(radio) {
                return;
            }
            match read {
                Ok(mut read) => {
                    let lines = std::mem::take(&mut read.lines)
                        .into_iter()
                        .zip(0..)
                        .map(|(line, n)| (n, line))
                        .collect();
                    let _ = live.radio_log.try_set((Some(radio), lines));
                    let _ = log.try_set(Some(read));
                    let _ = failed.try_set(false);
                }
                Err(_) => {
                    let _ = failed.try_set(true);
                }
            }
        });
    };
    Effect::new(move |_| {
        live.selected.track();
        live.synced.track();
        read();
    });
    on_cleanup(move || {
        let _ = live.radio_log.try_set((None, Vec::new()));
    });
    // A line come while it said it was waiting: it is coming.
    Effect::new(move |_| {
        let any = live.radio_log.with(|(_, lines)| !lines.is_empty());
        if any {
            log.update(|log| {
                if let Some(log) = log.as_mut()
                    && log.state == RadioLogState::Waiting
                {
                    log.state = RadioLogState::Receiving;
                }
            });
        }
    });

    let change = move |enabled: bool| {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        let Some(now) = log.get_untracked() else {
            return;
        };
        let mut asked = String::new();
        let syslog = now.way == RadioLogWay::Syslog;
        if !syslog {
            // On its link: its debug logs, on, or back as they were.
            asked.push_str(if enabled && now.way == RadioLogWay::Bluetooth {
                t_string!(i18n, log_confirm_ble)
            } else if enabled {
                t_string!(i18n, log_confirm_api)
            } else {
                t_string!(i18n, log_confirm_api_off)
            });
            asked.push_str("\n\n");
        } else if enabled {
            asked.push_str(t_string!(i18n, log_confirm_take));
            asked.push_str("\n\n    ");
            asked.push_str(now.ours.as_deref().unwrap_or("?"));
            asked.push_str("\n\n");
            match now
                .sends_to
                .as_deref()
                .filter(|s| Some(*s) != now.ours.as_deref())
            {
                Some(elsewhere) => {
                    asked.push_str(t_string!(i18n, log_confirm_relay));
                    asked.push_str("\n\n    ");
                    asked.push_str(elsewhere);
                    asked.push_str("\n\n");
                }
                None => {
                    asked.push_str(t_string!(i18n, log_confirm_nowhere));
                    asked.push_str("\n\n");
                }
            }
        } else {
            match now.before.as_deref() {
                Some(before) => {
                    asked.push_str(t_string!(i18n, log_confirm_back));
                    asked.push_str("\n\n    ");
                    asked.push_str(before);
                    asked.push_str("\n\n");
                }
                None => {
                    asked.push_str(t_string!(i18n, log_confirm_off));
                    asked.push_str("\n\n");
                }
            }
        }
        // By syslog it starts again; on its link, for now only, it does not.
        asked.push_str(if syslog {
            t_string!(i18n, log_confirm_reboot)
        } else {
            t_string!(i18n, log_confirm_go)
        });
        let sure = web_sys::window()
            .and_then(|w| w.confirm_with_message(asked.trim_end()).ok())
            .unwrap_or(false);
        if !sure {
            return;
        }
        busy.set(true);
        notice.set(None);
        spawn_local(async move {
            let done = daemon::set_radio_log(radio, enabled).await;
            let _ = notice.try_set(Some(done.map(|()| enabled)));
            let _ = busy.try_set(false);
            read();
        });
    };

    let state = move || log.with(|l| l.as_ref().map(|l| l.state));
    let badge = move || {
        let (class, label) = match state() {
            Some(RadioLogState::Receiving) => ("badge ready", t_string!(i18n, log_receiving)),
            Some(RadioLogState::Waiting) => ("badge", t_string!(i18n, log_waiting)),
            _ => ("badge disabled", t_string!(i18n, log_off)),
        };
        view! { <span class=class>{label}</span> }
    };
    let way = move || log.with(|l| l.as_ref().map_or(RadioLogWay::Syslog, |l| l.way));
    let syslog = move || way() == RadioLogWay::Syslog;
    let hint = move || match (state(), way()) {
        (Some(RadioLogState::Waiting), _) => t_string!(i18n, log_waiting_hint),
        (Some(RadioLogState::Receiving), _) => t_string!(i18n, log_receiving_hint),
        (_, RadioLogWay::Syslog) => t_string!(i18n, log_about),
        (_, RadioLogWay::Api) => t_string!(i18n, log_about_api),
        (_, RadioLogWay::Bluetooth) => t_string!(i18n, log_about_ble),
    };
    let possible = move || log.with(|l| l.as_ref().is_none_or(|l| l.possible));
    // Why not, if it cannot be: by syslog, with no network.
    let impossible = move || (!possible()).then(|| t_string!(i18n, log_no_network));
    let connected = move || {
        live.selected_radio()
            .is_some_and(|r| r.link == meshctl_api::LinkState::Ready)
    };
    // On while taken, whether its lines come or not; turned on only if it
    // can be.
    let on = Signal::derive(move || state().is_some_and(|s| s != RadioLogState::Off));
    let switch_label = Signal::derive(move || {
        if on.get() {
            t_string!(i18n, log_disable)
        } else {
            t_string!(i18n, log_enable)
        }
        .to_owned()
    });
    let switch_disabled = Signal::derive(move || {
        busy.get() || !connected() || state().is_none() || (!on.get() && !possible())
    });
    let sends_to = move || {
        log.with(|l| {
            l.as_ref()
                .and_then(|l| l.sends_to.clone())
                .unwrap_or_else(|| t_string!(i18n, log_nowhere).to_owned())
        })
    };
    let before = move || log.with(|l| l.as_ref().and_then(|l| l.before.clone()));
    // Taken by syslog, the port given something else's: tried again.
    let port_busy_view = move || {
        log.with(|l| l.as_ref().and_then(|l| l.port_busy))
            .map(|port| {
                let said = t_string!(i18n, log_port_busy).replace("{port}", &port.to_string());
                view! { <p class="card note bad">{said}</p> }
            })
    };
    let notice_view = move || {
        notice.get().map(|outcome| match outcome {
            Ok(true) if log.with(|l| l.as_ref().is_some_and(|l| l.way != RadioLogWay::Syslog)) => {
                view! { <p class="card note">{t!(i18n, log_taken_now)}</p> }.into_any()
            }
            Ok(true) => view! { <p class="card note">{t!(i18n, log_taken)}</p> }.into_any(),
            Ok(false) => view! { <p class="card note">{t!(i18n, log_given_back)}</p> }.into_any(),
            Err(Failure::Rejected(ErrorCode::RadioRefused)) => view! {
                <p class="card note bad">{t!(i18n, log_cannot)}</p>
            }
            .into_any(),
            Err(Failure::Rejected(ErrorCode::SyslogPortBusy)) => view! {
                <p class="card note bad">{t!(i18n, log_port_busy_now)}</p>
            }
            .into_any(),
            Err(Failure::Rejected(ErrorCode::RadioDidNotAnswer)) => view! {
                <p class="card note bad">{t!(i18n, settings_no_answer)}</p>
            }
            .into_any(),
            Err(_) => view! { <p class="card note bad">{t!(i18n, error_failed)}</p> }.into_any(),
        })
    };

    // The lines shown: as they come, or as they were when paused; of the
    // levels and with the words asked for.
    let shown = Memo::new(move |_| {
        let least = least.get();
        let search = search.with(|s| s.trim().to_lowercase());
        let pick = |lines: &Vec<(u64, LogLine)>| {
            lines
                .iter()
                .filter(|(_, l)| least.shows(&l.level))
                .filter(|(_, l)| {
                    search.is_empty()
                        || l.text.to_lowercase().contains(&search)
                        || l.source.to_lowercase().contains(&search)
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        match frozen.get() {
            Some(lines) => pick(&lines),
            None => live.radio_log.with(|(_, lines)| pick(lines)),
        }
    });
    let paused = move || frozen.with(Option::is_some);
    // The same, read from a handler, outside tracking.
    let paused_now = move || frozen.with_untracked(Option::is_some);
    let pause = move |_| {
        if paused_now() {
            frozen.set(None);
        } else {
            frozen.set(Some(live.radio_log.with_untracked(|(_, l)| l.clone())));
        }
    };
    let save = move |_| {
        let lines = live.radio_log.with_untracked(|(_, lines)| {
            lines
                .iter()
                .map(|(_, line)| as_text(line))
                .collect::<Vec<_>>()
                .join("\n")
        });
        let name = live
            .selected_radio()
            .map(|r| format!("{}.log", r.name.replace(['/', '\\', ':'], "-")))
            .unwrap_or_else(|| "radio.log".to_owned());
        let title = t_string!(i18n, log_save).to_owned();
        spawn_local(async move {
            let _ = crate::save::save(&name, "text/plain", &title, format!("{lines}\n").as_bytes())
                .await;
        });
    };
    // Down at the newest as they come, unless paused.
    let list = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        shown.track();
        if paused() {
            return;
        }
        if let Some(list) = list.get() {
            list.set_scroll_top(list.scroll_height());
        }
    });
    // As large as the page below its heading, to read it as it comes; back
    // as it was with its button again, or Escape.
    let expanded = RwSignal::new(false);
    let expand = move |on: bool| {
        if on {
            // From the top of the page, which it covers, not scrolled to it.
            if let Some(page) = list
                .get_untracked()
                .and_then(|l| l.closest("main").ok().flatten())
            {
                page.set_scroll_top(0);
            }
        }
        expanded.set(on);
        // Still at the newest, now taller or shorter.
        request_animation_frame(move || {
            if !paused_now()
                && let Some(list) = list.get_untracked()
            {
                list.set_scroll_top(list.scroll_height());
            }
        });
    };
    let escape = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && expanded.get_untracked() {
            expand(false);
        }
    });
    on_cleanup(move || escape.remove());
    let expand_label = move || {
        if expanded.get() {
            t_string!(i18n, log_collapse)
        } else {
            t_string!(i18n, log_expand)
        }
    };
    let has_viewer = move || {
        log.with(|l| l.as_ref().is_some_and(|l| l.state != RadioLogState::Off))
            || live.radio_log.with(|(_, lines)| !lines.is_empty())
    };

    view! {
        <div class="radio-log">
            {move || failed.get().then(|| view! { <p class="card note bad">{t!(i18n, settings_no_answer)}</p> })}
            <div class="preferences">
                <div class="pref-row">
                    <div class="pref-what">
                        <span class="pref-title log-heading">{t!(i18n, log_title)}{badge}</span>
                        <span class="dim">{hint}</span>
                        {move || impossible().map(|why| view! { <span class="dim">{why}</span> })}
                    </div>
                    <div class="pref-control switch-control log-switch">
                        <Switch
                            on=on
                            label=switch_label
                            disabled=switch_disabled
                            flip=move |_| change(!on.get_untracked())
                        />
                    </div>
                </div>
                // By syslog, where it goes; on its link, nowhere else.
                {move || syslog().then(|| view! {
                    <div class="pref-row">
                        <div class="pref-what">
                            <span class="pref-title">{t!(i18n, log_sends_to)}</span>
                            <span class="dim">{t!(i18n, log_sends_to_hint)}</span>
                        </div>
                        <div class="pref-control"><code>{sends_to}</code></div>
                    </div>
                })}
                {move || before().map(|before| view! {
                    <div class="pref-row">
                        <div class="pref-what">
                            <span class="pref-title">{t!(i18n, log_before)}</span>
                            <span class="dim">{t!(i18n, log_before_hint)}</span>
                        </div>
                        <div class="pref-control"><code>{before}</code></div>
                    </div>
                })}
            </div>
            {notice_view}
            {port_busy_view}
            <Show when=has_viewer>
                <div class="log-viewer" class:expanded=move || expanded.get()>
                <div class="log-tools">
                    <select
                        aria-label=move || t_string!(i18n, log_level)
                        prop:value=move || least.get().value()
                        on:change=move |ev| {
                            let value = event_target_value(&ev);
                            if let Some(picked) = Least::ALL.into_iter().find(|l| l.value() == value) {
                                least.set(picked);
                            }
                        }
                    >
                        <option value="debug">{t!(i18n, log_level_debug)}</option>
                        <option value="info">{t!(i18n, log_level_info)}</option>
                        <option value="warning">{t!(i18n, log_level_warning)}</option>
                        <option value="error">{t!(i18n, log_level_error)}</option>
                    </select>
                    <input
                        type="search"
                        placeholder=move || t_string!(i18n, log_search)
                        prop:value=move || search.get()
                        on:input=move |ev| search.set(event_target_value(&ev))
                    />
                    <div class="log-actions">
                        <button type="button" class:on=paused on:click=pause>
                            {move || if paused() { t_string!(i18n, packets_resume) } else { t_string!(i18n, packets_pause) }}
                        </button>
                        <button type="button" on:click=save>{t!(i18n, log_save)}</button>
                    </div>
                </div>
                <div class="log-box">
                <button
                    type="button"
                    class="icon-button log-expand"
                    aria-pressed=move || expanded.get().to_string()
                    aria-label=expand_label
                    title=expand_label
                    on:click=move |_| expand(!expanded.get_untracked())
                >
                    {move || if expanded.get() {
                        // Arrows in, to the middle.
                        view! {
                            <svg viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M4 14h6v6"></path>
                                <path d="M20 10h-6v-6"></path>
                                <path d="M14 10l7 -7"></path>
                                <path d="M3 21l7 -7"></path>
                            </svg>
                        }
                    } else {
                        // Arrows out, to the corners.
                        view! {
                            <svg viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M15 3h6v6"></path>
                                <path d="M9 21h-6v-6"></path>
                                <path d="M21 3l-7 7"></path>
                                <path d="M3 21l7 -7"></path>
                            </svg>
                        }
                    }}
                </button>
                <div class="log-lines" node_ref=list role="log">
                    {move || shown.with(Vec::is_empty).then(|| view! {
                        <p class="dim log-empty">{t!(i18n, log_empty)}</p>
                    })}
                    <For
                        each=move || shown.get()
                        key=|(n, _)| *n
                        children=|(_, line)| {
                            let level = line.level.to_lowercase();
                            let source = format!("log-source hue-{}", hue(&line.source));
                            view! {
                                <div class=format!("log-line {level}")>
                                    <span class="log-when">{clock(line.at)}</span>
                                    <span class="log-level">{line.level}</span>
                                    <span class=source>{line.source}</span>
                                    <span class="log-text">{line.text}</span>
                                </div>
                            }
                        }
                    />
                </div>
                </div>
                </div>
            </Show>
        </div>
    }
}
