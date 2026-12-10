// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What meshctl keeps, and for how long: how much there is and the room it
//! takes, the times after which each is cleaned away, and what was left
//! behind, to forget as asked.

use crate::app::Live;
use crate::daemon::{self, Failure};
use crate::i18n::{Locale, t, t_string, use_i18n};
use crate::radios::Switch;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_i18n::I18nContext;
use meshctl_api::{Cleaned, Gone, Retention, Storage};

/// Which of the times a row sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    Packets,
    Nodes,
    Messages,
}

impl Kept {
    fn of(self, retention: &Retention) -> Option<u32> {
        match self {
            Self::Packets => retention.packets,
            Self::Nodes => retention.nodes,
            Self::Messages => retention.messages,
        }
    }

    fn set(self, retention: &mut Retention, days: Option<u32>) {
        match self {
            Self::Packets => retention.packets = days,
            Self::Nodes => retention.nodes = days,
            Self::Messages => retention.messages = days,
        }
    }

    /// The time a row takes when switched on, as it is by default, or a
    /// year for what is kept for ever by default.
    fn default_days(self) -> u32 {
        self.of(&Retention::default()).unwrap_or(365)
    }
}

/// A count, its thousands set apart as the language does.
fn count(locale: Locale, n: u64) -> String {
    let separator = crate::language::info(locale).thousands;
    let digits = n.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(digit);
    }
    out
}

/// A size in bytes, in the largest unit that reads well, its decimals as
/// the language writes them.
pub(crate) fn size(locale: Locale, bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let (value, unit) = match bytes {
        0..1_024 => return format!("{bytes} B"),
        1_024..1_048_576 => (bytes as f64 / 1_024.0, "KB"),
        1_048_576..1_073_741_824 => (bytes as f64 / 1_048_576.0, "MB"),
        _ => (bytes as f64 / 1_073_741_824.0, "GB"),
    };
    let decimal = crate::language::info(locale).decimal.to_string();
    let written = format!("{value:.1}").replace('.', &decimal);
    format!("{written} {unit}")
}

/// What it says of a cleaning.
fn cleaned_words(i18n: I18nContext<Locale>, cleaned: Cleaned) -> String {
    let locale = i18n.get_locale_untracked();
    if cleaned == Cleaned::default() {
        return t_string!(i18n, data_nothing).to_owned();
    }
    t_string!(i18n, data_cleaned)
        .replace("{packets}", &count(locale, cleaned.packets))
        .replace("{nodes}", &count(locale, cleaned.nodes))
        .replace("{messages}", &count(locale, cleaned.messages))
        .replace("{bytes}", &size(locale, cleaned.bytes))
}

#[component]
pub fn DataView() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let storage = RwSignal::new(None::<Storage>);
    let retention = RwSignal::new(None::<Retention>);
    let problem = RwSignal::new(None::<Failure>);
    let busy = RwSignal::new(false);
    let result = RwSignal::new(None::<Cleaned>);
    // Read on opening, and again whenever anything was cleaned or the times
    // changed, here or from another browser.
    Effect::new(move |_| {
        live.storage_turn.track();
        spawn_local(async move {
            if let Ok(read) = daemon::kept().await {
                let _ = storage.try_set(Some(read));
            }
            if let Ok(read) = daemon::retention().await {
                let _ = retention.try_set(Some(read));
            }
        });
    });
    let save = move |changed: Retention| {
        retention.set(Some(changed));
        problem.set(None);
        spawn_local(async move {
            if let Err(failure) = daemon::set_retention(&changed).await {
                let _ = problem.try_set(Some(failure));
            }
        });
    };
    let clean = move |_| {
        busy.set(true);
        result.set(None);
        spawn_local(async move {
            match daemon::clean().await {
                Ok(cleaned) => {
                    let _ = result.try_set(Some(cleaned));
                }
                Err(failure) => {
                    let _ = problem.try_set(Some(failure));
                }
            }
            let _ = busy.try_set(false);
        });
    };

    let row = move |kept: Kept| {
        let (title, hint) = match kept {
            Kept::Packets => (
                t!(i18n, data_packets_title).into_any(),
                t!(i18n, data_packets_hint).into_any(),
            ),
            Kept::Nodes => (
                t!(i18n, data_nodes_title).into_any(),
                t!(i18n, data_nodes_hint).into_any(),
            ),
            Kept::Messages => (
                t!(i18n, data_messages_title).into_any(),
                t!(i18n, data_messages_hint).into_any(),
            ),
        };
        let days = move || retention.with(|r| r.as_ref().and_then(|r| kept.of(r)));
        let on = Signal::derive(move || days().is_some());
        let flip = move |_| {
            let Some(mut changed) = retention.get_untracked() else {
                return;
            };
            let now = if kept.of(&changed).is_some() {
                None
            } else {
                Some(kept.default_days())
            };
            kept.set(&mut changed, now);
            save(changed);
        };
        let typed = move |ev: leptos::ev::Event| {
            let Some(mut changed) = retention.get_untracked() else {
                return;
            };
            let Ok(days) = event_target_value(&ev).trim().parse::<u32>() else {
                // Not a number: back to what it was.
                retention.update(|_| {});
                return;
            };
            kept.set(&mut changed, Some(days.clamp(1, Retention::LONGEST)));
            save(changed);
        };
        view! {
            <div class="pref-row">
                <div class="pref-what">
                    <span class="pref-title">{title}</span>
                    <span class="dim">{hint}</span>
                </div>
                <div class="pref-control retention">
                    <Switch
                        on
                        label=Signal::derive(move || t_string!(i18n, data_clean_after).to_string())
                        flip
                    />
                    <span class:dim=move || !on.get()>{t!(i18n, data_clean_after)}</span>
                    <span class="number-field">
                        <input
                            type="number"
                            min="1"
                            max=Retention::LONGEST.to_string()
                            inputmode="numeric"
                            disabled=move || !on.get()
                            prop:value=move || days().unwrap_or_else(|| kept.default_days()).to_string()
                            on:change=typed
                        />
                        <crate::stepper::Stepper />
                    </span>
                    <span class:dim=move || !on.get()>{t!(i18n, data_days)}</span>
                </div>
            </div>
        }
    };

    // The rows once the times are read: drawn before, their switches would
    // show off and then slide on. Once, not again as each time changes,
    // which would lose the field being written in.
    let loaded = Memo::new(move |_| retention.with(Option::is_some));
    let rows = move || {
        loaded.get().then(|| {
            view! {
                {row(Kept::Packets)}
                {row(Kept::Nodes)}
                {row(Kept::Messages)}
            }
        })
    };

    let summary = move || {
        let read = storage.get()?;
        let locale = i18n.get_locale();
        let since = read.oldest_packet.map(|at| {
            let now = live.now.get();
            crate::mesh::ago(now, u32::try_from(at).unwrap_or(now))
        });
        // As a node's figures are drawn.
        Some(view! {
            <div class="node-figures data-figures">
                <div class="figure">
                    <span class="label">{t!(i18n, data_size)}</span>
                    <span class="value">{size(locale, read.bytes)}</span>
                </div>
                <div class="figure">
                    <span class="label">{t!(i18n, data_packets)}</span>
                    <span class="value">{count(locale, read.packets)}</span>
                    {since.map(|ago| view! {
                        <span class="sub">{t_string!(i18n, data_since).replace("{ago}", &ago)}</span>
                    })}
                </div>
                <div class="figure">
                    <span class="label">{t!(i18n, data_nodes)}</span>
                    <span class="value">{count(locale, read.nodes)}</span>
                </div>
                <div class="figure">
                    <span class="label">{t!(i18n, data_messages)}</span>
                    <span class="value">{count(locale, read.messages)}</span>
                </div>
            </div>
        })
    };

    view! {
        <section class="preferences data">
            {summary}
            <h2>{t!(i18n, data_kept)}</h2>
            {rows}
            <div class="data-clean">
                <span class="dim">{t!(i18n, data_daily)}</span>
                <button type="button" disabled=move || busy.get() on:click=clean>
                    {t!(i18n, data_clean)}
                </button>
            </div>
            {move || result.get().map(|cleaned| view! { <p class="data-result">{cleaned_words(i18n, cleaned)}</p> })}
            {move || problem.get().map(|_| view! { <p class="error">{t!(i18n, error_failed)}</p> })}
            <h2>{t!(i18n, data_left)}</h2>
            <LeftBehind
                title=t!(i18n, data_gone_channels).into_any()
                gone=Signal::derive(move || storage.with(|s| s.as_ref().map(|s| s.gone_channels)))
                channels=true
            />
            <LeftBehind
                title=t!(i18n, data_gone_directs).into_any()
                gone=Signal::derive(move || storage.with(|s| s.as_ref().map(|s| s.gone_directs)))
                channels=false
            />
            <h2>{t!(i18n, data_maps)}</h2>
            <MapCache storage />
            <h2>{t!(i18n, data_terrain)}</h2>
            <Terrain storage />
        </section>
    }
}

/// The terrain tiles kept for radio links: how much room they take, and
/// forgetting them, as they are fetched again when needed.
#[component]
fn Terrain(storage: RwSignal<Option<Storage>>) -> impl IntoView {
    let i18n = use_i18n();
    let busy = RwSignal::new(false);
    let failed = RwSignal::new(false);
    let bytes = move || storage.with(|s| s.as_ref().map_or(0, |s| s.terrain_bytes));
    let hint = move || {
        if bytes() == 0 {
            t_string!(i18n, data_terrain_none).to_owned()
        } else {
            t_string!(i18n, data_terrain_kept).replace("{size}", &size(i18n.get_locale(), bytes()))
        }
    };
    let forget = move |_| {
        busy.set(true);
        failed.set(false);
        spawn_local(async move {
            let done = daemon::forget_terrain().await;
            if let Ok(read) = daemon::kept().await {
                let _ = storage.try_set(Some(read));
            }
            let _ = failed.try_set(done.is_err());
            let _ = busy.try_set(false);
        });
    };
    view! {
        <div class="pref-row">
            <div class="pref-what">
                <span class="pref-title">{t!(i18n, data_terrain_title)}</span>
                <span class="dim">{hint}</span>
                {move || failed.get().then(|| view! { <span class="error">{t!(i18n, error_failed)}</span> })}
            </div>
            <div class="data-forget">
                <button
                    type="button"
                    class="danger-outline"
                    disabled=move || busy.get() || bytes() == 0
                    on:click=forget
                >
                    {t!(i18n, data_forget)}
                </button>
            </div>
        </div>
    }
}

/// The room the maps' tiles may take, a slider's steps: none at all first,
/// for no cache, then from a little to a lot.
const MAP_CACHE_STEPS: [u64; 11] = [
    0,
    100_000_000,
    250_000_000,
    500_000_000,
    1_000_000_000,
    2_000_000_000,
    5_000_000_000,
    10_000_000_000,
    20_000_000_000,
    50_000_000_000,
    100_000_000_000,
];

/// A room the maps may take, as the slider says it: in thousands, as such
/// rooms are counted; none, no cache.
fn room(i18n: I18nContext<Locale>, bytes: u64) -> String {
    match bytes {
        0 => t_string!(i18n, data_map_cache_off).to_owned(),
        1..1_000_000_000 => format!("{} MB", bytes / 1_000_000),
        _ => format!("{} GB", bytes / 1_000_000_000),
    }
}

/// The step nearest a room: the one set from elsewhere may be none of them.
fn map_cache_step(bytes: u64) -> usize {
    MAP_CACHE_STEPS
        .iter()
        .enumerate()
        .min_by_key(|(_, step)| step.abs_diff(bytes))
        .map_or(0, |(at, _)| at)
}

/// The maps' tiles kept, so that what was seen is seen again with no
/// connection: the room they may take, a slider whose first step keeps
/// none; how much they take; forgetting them. And where the maps are
/// chosen.
#[component]
fn MapCache(storage: RwSignal<Option<Storage>>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    // The step shown, as it is dragged; kept as it is let go.
    let step = RwSignal::new(None::<usize>);
    let busy = RwSignal::new(false);
    let failed = RwSignal::new(false);
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(cache) = daemon::map_cache().await {
                let _ = step.try_set(Some(map_cache_step(cache.limit_bytes)));
            }
        });
    });
    let bytes = move || storage.with(|s| s.as_ref().map_or(0, |s| s.map_cache_bytes));
    let reread = move || async move {
        if let Ok(read) = daemon::kept().await {
            let _ = storage.try_set(Some(read));
        }
    };
    let keep = move |at: usize| {
        failed.set(false);
        let cache = meshctl_api::MapCache {
            limit_bytes: MAP_CACHE_STEPS[at],
        };
        spawn_local(async move {
            let done = daemon::set_map_cache(&cache).await;
            // Less room: what did not fit went.
            reread().await;
            let _ = failed.try_set(done.is_err());
        });
    };
    let forget = move |_| {
        busy.set(true);
        failed.set(false);
        spawn_local(async move {
            let done = daemon::forget_map_cache().await;
            reread().await;
            let _ = failed.try_set(done.is_err());
            let _ = busy.try_set(false);
        });
    };
    let at = move || step.get().unwrap_or(0);
    let hint = move || {
        if bytes() == 0 {
            t_string!(i18n, data_map_cache_none).to_owned()
        } else {
            t_string!(i18n, data_map_cache_kept)
                .replace("{size}", &size(i18n.get_locale(), bytes()))
        }
    };
    let last = MAP_CACHE_STEPS.len() - 1;
    view! {
        <div class="pref-row">
            <div class="pref-what">
                <span class="pref-title">{t!(i18n, data_map_cache_title)}</span>
                <span class="dim">{t!(i18n, data_map_cache_hint)}</span>
            </div>
            <label class="pref-control precision-field">
                <b>{move || room(i18n, MAP_CACHE_STEPS[at()])}</b>
                <input
                    type="range"
                    min="0"
                    max=last.to_string()
                    step="1"
                    aria-label=move || t_string!(i18n, data_map_cache_title)
                    disabled=move || step.get().is_none()
                    prop:value=move || at().to_string()
                    on:input=move |ev| {
                        if let Ok(at) = event_target_value(&ev).parse::<usize>() {
                            step.set(Some(at.min(last)));
                        }
                    }
                    on:change=move |_| keep(at())
                />
                <span class="ends dim">
                    <span>{move || room(i18n, MAP_CACHE_STEPS[0])}</span>
                    <span>{move || room(i18n, MAP_CACHE_STEPS[last])}</span>
                </span>
            </label>
        </div>
        <div class="pref-row">
            <div class="pref-what">
                <span class="pref-title">{t!(i18n, data_map_cache_kept_title)}</span>
                <span class="dim">{hint}</span>
                {move || failed.get().then(|| view! { <span class="error">{t!(i18n, error_failed)}</span> })}
            </div>
            <div class="data-forget">
                <button
                    type="button"
                    class="danger-outline"
                    disabled=move || busy.get() || bytes() == 0
                    on:click=forget
                >
                    {t!(i18n, data_forget)}
                </button>
            </div>
        </div>
        <p class="pref-elsewhere dim">
            {t!(i18n, data_map_elsewhere)} " "
            <button type="button" class="link" on:click=move |_| live.go(crate::app::Page::MapSettings)>
                {t!(i18n, data_map_elsewhere_go)}
            </button>
        </p>
    }
}

/// Conversations left behind: how many, and forgetting them once sure.
#[component]
fn LeftBehind(title: AnyView, gone: Signal<Option<Gone>>, channels: bool) -> impl IntoView {
    let i18n = use_i18n();
    let sure = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let failed = RwSignal::new(false);
    let none = move || gone.get().is_none_or(|g| g.conversations == 0);
    let hint = move || {
        let locale = i18n.get_locale();
        match gone.get() {
            Some(g) if g.conversations > 0 => t_string!(i18n, data_gone_count)
                .replace("{conversations}", &count(locale, g.conversations))
                .replace("{messages}", &count(locale, g.messages)),
            _ => t_string!(i18n, data_gone_none).to_owned(),
        }
    };
    let forget = move |_| {
        busy.set(true);
        failed.set(false);
        spawn_local(async move {
            let done = if channels {
                daemon::forget_gone_channels().await
            } else {
                daemon::forget_gone_directs().await
            };
            // Read again as every client hears of it.
            let _ = failed.try_set(done.is_err());
            let _ = busy.try_set(false);
            let _ = sure.try_set(false);
        });
    };
    view! {
        <div class="pref-row">
            <div class="pref-what">
                <span class="pref-title">{title}</span>
                <span class="dim">{hint}</span>
                {move || failed.get().then(|| view! { <span class="error">{t!(i18n, error_failed)}</span> })}
            </div>
            <div class="data-forget">
                {move || if sure.get() {
                    view! {
                        <button type="button" on:click=move |_| sure.set(false)>
                            {t!(i18n, data_cancel)}
                        </button>
                        <button type="button" class="danger" disabled=move || busy.get() on:click=forget>
                            {t!(i18n, data_sure)}
                        </button>
                    }
                    .into_any()
                } else {
                    view! {
                        <button
                            type="button"
                            class="danger-outline"
                            disabled=none
                            on:click=move |_| sure.set(true)
                        >
                            {t!(i18n, data_forget)}
                        </button>
                    }
                    .into_any()
                }}
            </div>
        </div>
    }
}
