// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The regions a MeshCore radio's repeaters repeat on, by the region it
//! floods in: searched for, asking those it knows a path to; each found
//! offered to flood in; and a word when the one chosen goes nowhere, as no
//! repeater it hears straight passes it on.

use crate::app::Live;
use crate::daemon;
use crate::i18n::{t, t_string, use_i18n};
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{MeshcoreRegions, Peer};
use std::time::Duration;

pub const WORLD: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/world.svg");
const CHECK: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/check.svg");
const SEARCH: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/search.svg");
/// What marks a region added by hand, that no repeater said.
pub const PENCIL: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/pencil.svg");
const CLOSE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/x.svg");

/// The region a message floods in by default, its channel's or the radio's,
/// as said: `#name`, or none.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Defaults {
    /// The channel's region, `*` for none, if it has one of its own.
    channel: Option<String>,
    /// The radio's default region, if it has one.
    radio: Option<String>,
    /// Every region known: found nearby, of a channel, or the radio's.
    known: Vec<String>,
}

/// The regions a chat can flood in, read: its channel's, the radio's, and
/// every one known.
async fn defaults_of(radio: meshctl_api::RadioId, peer: Peer) -> Defaults {
    let channels = daemon::meshcore_channels(radio).await.ok();
    let settings = daemon::meshcore_settings(radio).await.ok();
    let found = daemon::meshcore_regions(radio).await.ok();
    let channel = match peer {
        Peer::Channel { channel } => channels.as_ref().and_then(|c| {
            c.channels
                .iter()
                .find(|c| c.index == channel)
                .and_then(|c| c.scope.clone())
        }),
        Peer::Node { .. } => None,
    };
    let radio_default = settings.and_then(|s| s.default_scope);
    let mut known: Vec<String> = found
        .map(|f| {
            f.regions
                .into_iter()
                .map(|r| r.name)
                .chain(f.manual)
                .collect()
        })
        .unwrap_or_default();
    known.extend(
        channels
            .into_iter()
            .flat_map(|c| c.channels)
            .filter_map(|c| c.scope)
            .filter(|s| s != "*"),
    );
    known.extend(radio_default.clone());
    let mut seen = std::collections::HashSet::new();
    known.retain(|name| seen.insert(name.clone()));
    Defaults {
        channel,
        radio: radio_default,
        known,
    }
}

/// A channel's regions, as its chat's heading shows them: read once for its
/// subtitle and its button, again as the radio is read.
#[derive(Clone, Copy)]
pub struct ChannelRegions(RwSignal<Defaults>, FoundRegions);

impl ChannelRegions {
    /// Read for a channel, while the radio is a MeshCore one.
    pub fn of(channel: u32) -> Self {
        let live = expect_context::<Live>();
        let defaults = RwSignal::new(Defaults::default());
        Effect::new(move |_| {
            live.synced.track();
            let Some(radio) = live.selected.get() else {
                return;
            };
            if live.selected_kind() != Some(meshctl_api::RadioKind::Meshcore) {
                return;
            }
            spawn_local(async move {
                let read = defaults_of(radio, Peer::Channel { channel }).await;
                if live.selected.get_untracked() == Some(radio) {
                    let _ = defaults.try_set(read);
                }
            });
        });
        Self(defaults, FoundRegions::read())
    }
}

/// The region what is sent on a channel floods in, in words: its own, the
/// radio's said as such, or none.
#[component]
pub fn RegionWords(regions: ChannelRegions) -> impl IntoView {
    let i18n = use_i18n();
    let ChannelRegions(defaults, found) = regions;
    let words = move || {
        defaults.with(|d| match (&d.channel, &d.radio) {
            (Some(own), _) if own == "*" => t_string!(i18n, regions_subtitle_none).to_owned(),
            (Some(own), _) => format!("#{own}"),
            (None, Some(radio)) => t_string!(i18n, regions_subtitle_radio).replace("{r}", radio),
            (None, None) => t_string!(i18n, regions_subtitle_none).to_owned(),
        })
    };
    // The region what is sent floods in: its channel's, the radio's, or
    // none.
    let effective = move || {
        defaults.with(|d| {
            d.channel
                .clone()
                .or_else(|| d.radio.clone())
                .unwrap_or_else(|| "*".to_owned())
        })
    };
    let unserved = move || found.unserved(&effective());
    // Added by hand, none said: not known to go nowhere, only said so.
    let manual = move || found.manual_only(&effective());
    view! {
        {words}
        {move || {
            if unserved() {
                Some(view! {
                    <span class="region-unserved" title=move || t_string!(i18n, regions_subtitle_unserved)>
                        " · " {t!(i18n, regions_subtitle_unserved_short)}
                    </span>
                }.into_any())
            } else if manual() {
                let name = effective();
                Some(view! {
                    <span title=move || t_string!(i18n, regions_manual_unheard).replace("{name}", &name)>
                        " · " {t!(i18n, regions_subtitle_manual_short)}
                    </span>
                }.into_any())
            } else {
                None
            }
        }}
    }
}

/// A MeshCore channel's own region, in its chat's heading: the one what is
/// sent on it floods in, picked for good, the radio's by default.
#[component]
pub fn ChannelRegion(channel: u32, regions: ChannelRegions) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let open = RwSignal::new(false);
    let ChannelRegions(defaults, found) = regions;
    let closing = window_event_listener(leptos::ev::click, move |_| open.set(false));
    on_cleanup(move || closing.remove());
    let words = move |name: &str| {
        if name == "*" {
            t_string!(i18n, chat_scope_none).to_owned()
        } else {
            format!("#{name}")
        }
    };
    let radio_words = move || {
        defaults.with(|d| {
            t_string!(i18n, chat_scope_radio).replace(
                "{r}",
                &d.radio
                    .as_deref()
                    .map_or_else(|| t_string!(i18n, chat_scope_none).to_owned(), words),
            )
        })
    };
    let title = move || {
        defaults.with(|d| match &d.channel {
            Some(own) => t_string!(i18n, chat_scope_channel).replace("{r}", &words(own)),
            None => radio_words(),
        })
    };
    let pick = move |scope: Option<String>| {
        open.set(false);
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        defaults.update(|d| d.channel.clone_from(&scope));
        spawn_local(async move {
            let _ = daemon::set_channel_scope(radio, channel, scope).await;
        });
    };
    let item = move |value: Option<String>, text: Signal<String>| {
        let on = {
            let value = value.clone();
            Signal::derive(move || defaults.with(|d| d.channel == value))
        };
        // How many repeaters serve it, heard straight and in all: the
        // radio's default counted as the region it is.
        let region = {
            let value = value.clone();
            move || {
                value
                    .clone()
                    .or_else(|| defaults.with(|d| d.radio.clone()))
                    .unwrap_or_else(|| "*".to_owned())
            }
        };
        let served = {
            let region = region.clone();
            Signal::derive(move || found.served(&region()))
        };
        let far = {
            let region = region.clone();
            Signal::derive(move || found.unserved(&region()))
        };
        let manual = Signal::derive(move || found.manual_only(&region()));
        let served = move || served.get();
        let title = move || {
            served()
                .map(|(direct, all)| {
                    t_string!(i18n, regions_served)
                        .replace("{n}", &all.to_string())
                        .replace("{d}", &direct.to_string())
                })
                .or_else(|| {
                    manual
                        .get()
                        .then(|| t_string!(i18n, regions_manual_tag).to_owned())
                })
        };
        view! {
            <button
                role="menuitemradio"
                class:on=on
                class:far=far
                aria-checked=move || on.get().to_string()
                title=title
                on:click=move |_| pick(value.clone())
            >
                <span class="icon" inner_html=WORLD></span>
                <span class="label">{text}</span>
                <span class="served">
                    {move || served().map(|(direct, all)| format!("{direct}/{all}"))}
                    {move || manual.get().then(|| view! { <span class="manual-mark" inner_html=PENCIL></span> })}
                </span>
                <span class="check" inner_html=move || if on.get() { CHECK } else { "" }></span>
            </button>
        }
    };
    view! {
        <span class="channel-region">
            <button
                type="button"
                class="icon-button"
                class:on=move || open.get()
                aria-haspopup="menu"
                aria-expanded=move || open.get().to_string()
                title=title
                aria-label=title
                inner_html=WORLD
                on:click=move |ev| {
                    ev.stop_propagation();
                    open.update(|o| *o = !*o);
                }
            ></button>
            <Show when=move || open.get()>
                <div class="heading-menu" role="menu" on:click=|ev| ev.stop_propagation()>
                    <p class="dim">{t!(i18n, mc_channel_scope_menu)}</p>
                    {item(None, Signal::derive(radio_words))}
                    {item(Some("*".to_owned()), Signal::derive(move || t_string!(i18n, chat_scope_none).to_owned()))}
                    {move || {
                        defaults
                            .with(|d| d.known.clone())
                            .into_iter()
                            .map(|name| {
                                let shown = format!("#{name}");
                                item(Some(name), Signal::derive(move || shown.clone()))
                            })
                            .collect_view()
                    }}
                    // And a search of them, from here, set apart.
                    <div class="separator" role="separator"></div>
                    <button
                        role="menuitem"
                        class="region-search"
                        disabled=move || found.searching()
                        on:click=move |ev| {
                            ev.stop_propagation();
                            found.search();
                        }
                    >
                        <span class="icon" inner_html=SEARCH></span>
                        <span class="label">{move || found.button_words(i18n)}</span>
                    </button>
                </div>
            </Show>
        </span>
    }
}

/// How often a search going on is read again.
const FOLLOW: Duration = Duration::from_secs(2);

/// The regions found nearby, as the radio's repeaters and rooms said them:
/// read as it shows, again as the radio syncs, and followed while a search
/// goes on.
#[derive(Clone, Copy)]
pub struct FoundRegions(RwSignal<Option<MeshcoreRegions>>);

impl FoundRegions {
    pub fn read() -> Self {
        let live = expect_context::<Live>();
        let found = RwSignal::new(None::<MeshcoreRegions>);
        let read = move || {
            let Some(radio) = live.selected.get_untracked() else {
                return;
            };
            if live.selected_kind() != Some(meshctl_api::RadioKind::Meshcore) {
                return;
            }
            spawn_local(async move {
                if let Ok(read) = daemon::meshcore_regions(radio).await
                    && live.selected.get_untracked() == Some(radio)
                {
                    found.try_set(Some(read));
                }
            });
        };
        Effect::new(move |_| {
            live.synced.track();
            read();
        });
        if let Ok(every) = set_interval_with_handle(
            move || {
                if found.with_untracked(|f| f.as_ref().is_some_and(|f| f.searching)) {
                    read();
                }
            },
            FOLLOW,
        ) {
            on_cleanup(move || every.clear());
        }
        Self(found)
    }

    /// Asks the radio's repeaters and rooms again.
    pub fn search(self) {
        let live = expect_context::<Live>();
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        let Self(found) = self;
        spawn_local(async move {
            if let Ok(started) = daemon::search_regions(radio).await {
                found.try_set(Some(started));
            }
        });
    }

    pub fn searching(self) -> bool {
        self.0.with(|f| f.as_ref().is_some_and(|f| f.searching))
    }

    /// Every region found, the most served first, then those added by hand
    /// and not found.
    pub fn names(self) -> Vec<String> {
        self.0.with(|f| {
            f.as_ref()
                .map(|f| {
                    let mut names: Vec<String> = f.regions.iter().map(|r| r.name.clone()).collect();
                    let manual: Vec<String> = f
                        .manual
                        .iter()
                        .filter(|m| !names.contains(m))
                        .cloned()
                        .collect();
                    names.extend(manual);
                    names
                })
                .unwrap_or_default()
        })
    }

    /// The regions added by hand, as they were added.
    pub fn manual(self) -> Vec<String> {
        self.0
            .with(|f| f.as_ref().map(|f| f.manual.clone()).unwrap_or_default())
    }

    /// Whether a region was added by hand and no repeater said it: what
    /// serves it is not known.
    pub fn manual_only(self, name: &str) -> bool {
        self.0.with(|f| {
            f.as_ref().is_some_and(|f| {
                f.manual.iter().any(|m| m == name) && !f.regions.iter().any(|r| r.name == name)
            })
        })
    }

    /// Whether what floods in a region added by hand is not known to reach
    /// any repeater heard straight, as none of those that said their
    /// regions said it: one not heard may.
    pub fn unheard(self, name: &str) -> bool {
        let direct_known = self.0.with(|f| {
            f.as_ref()
                .is_some_and(|f| f.repeaters.iter().any(|r| r.hops == Some(0)))
        });
        direct_known && self.manual_only(name)
    }

    /// Keeps the regions added by hand as these, read back as kept.
    pub fn set_manual(self, regions: Vec<String>, failed: impl Fn() + Send + 'static) {
        let live = expect_context::<Live>();
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        let Self(found) = self;
        spawn_local(async move {
            match daemon::set_manual_regions(radio, regions).await {
                Ok(now) => {
                    found.try_set(Some(now));
                }
                Err(_) => failed(),
            }
        });
    }

    /// How many repeaters serve a region, `*` for none, those heard
    /// straight and in all; none when nothing was found, or for one added
    /// by hand that none said.
    pub fn served(self, name: &str) -> Option<(u32, u32)> {
        if self.manual_only(name) {
            return None;
        }
        self.0.with(|f| {
            let f = f.as_ref().filter(|f| !f.repeaters.is_empty())?;
            Some(if name == "*" {
                (f.unscoped_direct, f.unscoped)
            } else {
                f.regions
                    .iter()
                    .find(|r| r.name == name)
                    .map_or((0, 0), |r| (r.direct, r.repeaters))
            })
        })
    }

    /// Whether what floods in a region, `*` for none, is known to reach no
    /// repeater heard straight: only when any of those said its regions.
    pub fn unserved(self, name: &str) -> bool {
        let direct_known = self.0.with(|f| {
            f.as_ref()
                .is_some_and(|f| f.repeaters.iter().any(|r| r.hops == Some(0)))
        });
        direct_known && self.served(name).is_some_and(|(direct, _)| direct == 0)
    }

    /// The button that searches, or says how many are left to ask.
    pub fn button_words(self, i18n: leptos_i18n::I18nContext<crate::i18n::Locale>) -> String {
        self.0.with(|f| match f {
            Some(f) if f.searching => {
                t_string!(i18n, regions_searching).replace("{n}", &f.left.max(1).to_string())
            }
            _ => t_string!(i18n, regions_search).to_owned(),
        })
    }
}

/// The regions found, to pick one from: `scope` is the region it floods in
/// now, none for none; `pick` chooses another, or none. Those added by
/// hand among them, and where they are added and taken away.
#[component]
pub fn RegionFinder(
    scope: Signal<Option<String>>,
    pick: impl Fn(Option<String>) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let i18n = use_i18n();
    let regions = FoundRegions::read();
    let FoundRegions(found) = regions;
    let search = move |_| regions.search();
    let searching = move || regions.searching();
    let button = move || regions.button_words(i18n);
    // The region chosen, known to reach no repeater heard straight; or,
    // added by hand, not known to.
    let warning = move || match scope.get() {
        Some(name) if regions.unheard(&name) => {
            Some(t_string!(i18n, regions_manual_unheard).replace("{name}", &name))
        }
        Some(name) => regions
            .unserved(&name)
            .then(|| t_string!(i18n, regions_unserved).replace("{name}", &name)),
        None => regions
            .unserved("*")
            .then(|| t_string!(i18n, regions_unscoped_unserved).to_owned()),
    };
    // A region to pick: with how many repeaters serve it, heard straight
    // and in all; none for one added by hand that none said.
    let chip = move |name: Option<String>, served: Option<(u32, u32)>| {
        let label = name.as_ref().map_or_else(
            || t_string!(i18n, regions_unscoped).to_owned(),
            |n| format!("#{n}"),
        );
        let title = match served {
            Some((repeaters, direct)) => t_string!(i18n, regions_served)
                .replace("{n}", &repeaters.to_string())
                .replace("{d}", &direct.to_string()),
            None => t_string!(i18n, regions_manual_tag).to_owned(),
        };
        let chosen = {
            let name = name.clone();
            move || scope.get() == name
        };
        view! {
            <button
                type="button"
                class="choice"
                class:on=chosen
                class:far=served.is_some_and(|(_, direct)| direct == 0)
                title=title
                on:click=move |_| pick(name.clone())
            >
                {label}
                {match served {
                    Some((repeaters, direct)) => {
                        view! { <span class="served">{format!("{direct}/{repeaters}")}</span> }.into_any()
                    }
                    None => view! { <span class="served manual-mark" inner_html=PENCIL></span> }.into_any(),
                }}
            </button>
        }
    };
    let chips = move || {
        found.with(|f| {
            let f = f.as_ref()?;
            let mut all = Vec::new();
            if !f.repeaters.is_empty() {
                if f.unscoped > 0 {
                    all.push(chip(None, Some((f.unscoped, f.unscoped_direct))).into_any());
                }
                for region in &f.regions {
                    all.push(
                        chip(
                            Some(region.name.clone()),
                            Some((region.repeaters, region.direct)),
                        )
                        .into_any(),
                    );
                }
            }
            for name in f
                .manual
                .iter()
                .filter(|m| !f.regions.iter().any(|r| &&r.name == m))
            {
                all.push(chip(Some(name.clone()), None).into_any());
            }
            Some(all)
        })
    };
    let asked = move || found.with(|f| f.as_ref().map_or(0, |f| f.repeaters.len()));
    view! {
        <div class="pref-row region-finder">
            <div class="pref-what">
                <span class="pref-title">{t!(i18n, regions_nearby)}</span>
                <span class="dim">{t!(i18n, regions_nearby_hint)}</span>
            </div>
            <div class="pref-control region-control">
                <button type="button" disabled=searching on:click=search>
                    {button}
                </button>
                <span class="dim">
                    {move || {
                        let n = asked();
                        (n > 0).then(|| t_string!(i18n, regions_answered).replace("{n}", &n.to_string()))
                    }}
                </span>
            </div>
            <div class="flag-chips region-chips">{chips}</div>
            {move || warning().map(|text| view! { <p class="region-warning">{text}</p> })}
        </div>
        <ManualRegions regions />
    }
}

/// The regions added by hand: one more, written; each taken away by its ✕.
#[component]
fn ManualRegions(regions: FoundRegions) -> impl IntoView {
    let i18n = use_i18n();
    let typed = RwSignal::new(String::new());
    let error = RwSignal::new(false);
    // The name written as kept: without `#`, as the daemon keeps it.
    let written = move || {
        typed.with(|t| {
            let name = t.trim();
            name.strip_prefix('#').unwrap_or(name).trim().to_owned()
        })
    };
    let fine = move || {
        let name = written();
        !name.is_empty() && name.len() <= 30 && !name.contains(',') && name != "*"
    };
    // Written, and not one: said as it is written.
    let bad = move || typed.with(|t| !t.trim().is_empty()) && !fine();
    // The daemon would not keep them: too many, as another panel added.
    let failed = move || {
        let _ = error.try_set(true);
    };
    let add = move || {
        if !fine() {
            return;
        }
        let name = written();
        let mut all = regions.manual();
        if !all.contains(&name) {
            all.push(name);
        }
        error.set(false);
        typed.set(String::new());
        regions.set_manual(all, failed);
    };
    let remove = move |name: String| {
        let all: Vec<String> = regions
            .manual()
            .into_iter()
            .filter(|m| *m != name)
            .collect();
        error.set(false);
        regions.set_manual(all, failed);
    };
    view! {
        <div class="pref-row region-finder manual-regions">
            <div class="pref-what">
                <span class="pref-title">{t!(i18n, regions_manual)}</span>
                <span class="dim">{t!(i18n, regions_manual_hint)}</span>
            </div>
            <form
                class="pref-control region-control"
                on:submit=move |ev| {
                    ev.prevent_default();
                    add();
                }
            >
                <input
                    maxlength="31"
                    placeholder="#ourense"
                    prop:value=move || typed.get()
                    on:input=move |ev| {
                        typed.set(event_target_value(&ev));
                        error.set(false);
                    }
                />
                <button type="submit" disabled=move || !fine()>
                    {t!(i18n, regions_manual_add)}
                </button>
            </form>
            <div class="flag-chips region-chips">
                {move || {
                    regions
                        .manual()
                        .into_iter()
                        .map(|name| {
                            let title = t_string!(i18n, regions_manual_remove).replace("{r}", &name);
                            let label = format!("#{name}");
                            view! {
                                <span class="choice manual-region">
                                    {label}
                                    <button
                                        type="button"
                                        class="icon-button"
                                        title=title.clone()
                                        aria-label=title
                                        inner_html=CLOSE
                                        on:click=move |_| remove(name.clone())
                                    ></button>
                                </span>
                            }
                        })
                        .collect_view()
                }}
            </div>
            {move || {
                (error.get() || bad()).then(|| view! { <p class="region-warning">{t!(i18n, regions_manual_bad)}</p> })
            }}
        </div>
    }
}
