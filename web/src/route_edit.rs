// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A MeshCore route given by hand: the repeaters a message to a node goes
//! through, in order from the radio out, each by the start of its key, of
//! 1, 2 or 3 bytes; or straight to it. Picked from the repeaters and rooms
//! the radio knows, looked for by name or hash, or written in hex.

use crate::app::Live;
use crate::daemon::{self, Failure};
use crate::i18n::{t, t_string, use_i18n};
use crate::node::Drawer;
use crate::radios::Switch;
use crate::traces::{TraceCard, TracerouteId, TracerouteStatus};
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{ErrorCode, NodeRoute};

const GRIP: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/grip-vertical.svg");
const UP: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/chevron-up.svg");
const DOWN: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/chevron-down.svg");
const CLOSE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/x.svg");

/// The most bytes a route holds, as the firmware keeps it.
const PATH_BYTES: usize = 64;

/// The most suggestions shown at once.
const SHOWN: usize = 8;

/// A repeater or a room a route can go through: its node, its name, and its
/// key in hex.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relay {
    pub num: u32,
    pub name: String,
    pub key: String,
}

impl Relay {
    /// Its hash at so many bytes a hop.
    pub fn hash(&self, width: u8) -> String {
        self.key
            .get(..usize::from(width) * 2)
            .unwrap_or(&self.key)
            .to_owned()
    }
}

/// The most hops a route of so many bytes a hop takes: as many as fit in
/// its 64 bytes, and in the six bits that count them.
pub fn most_hops(width: u8) -> usize {
    (PATH_BYTES / usize::from(width.max(1))).min(63)
}

/// The relays a hop's hash may be: those whose key starts so.
pub fn relays_of<'a>(hop: &str, relays: &'a [Relay]) -> Vec<&'a Relay> {
    relays.iter().filter(|r| r.key.starts_with(hop)).collect()
}

/// A hop as written by hand, if it is one at that width: as many hex
/// digits as two a byte, whichever case.
pub fn typed_hop(text: &str, width: u8) -> Option<String> {
    let text = text.trim().trim_start_matches("0x").to_lowercase();
    (text.len() == usize::from(width) * 2 && text.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(text)
}

/// A route's hops at another width. Narrower, each is cut; wider takes the
/// whole key, so each must be the start of one relay's alone. None if any
/// is not: nothing is guessed.
pub fn rewidth(hops: &[String], width: u8, relays: &[Relay]) -> Option<Vec<String>> {
    let digits = usize::from(width) * 2;
    hops.iter()
        .map(|hop| {
            if hop.len() >= digits {
                Some(hop[..digits].to_owned())
            } else {
                match relays_of(hop, relays).as_slice() {
                    [relay] => Some(relay.hash(width)),
                    _ => None,
                }
            }
        })
        .collect()
}

/// The relays looked for, by name or the start of their hash at the width
/// given, the closest first: those whose name starts so, then the rest.
pub fn suggestions<'a>(query: &str, width: u8, relays: &'a [Relay]) -> Vec<&'a Relay> {
    let query = query.trim().to_lowercase();
    let hex = query.trim_start_matches("0x");
    let mut found: Vec<(bool, &Relay)> = relays
        .iter()
        .filter_map(|relay| {
            let name = relay.name.to_lowercase();
            let starts = query.is_empty() || name.starts_with(&query);
            (starts || name.contains(&query) || relay.hash(width).starts_with(hex))
                .then_some((!starts, relay))
        })
        .collect();
    found.sort_by(|(a, x), (b, y)| a.cmp(b).then_with(|| x.name.cmp(&y.name)));
    found.into_iter().map(|(_, relay)| relay).collect()
}

/// The repeaters and rooms the radio knows, with their keys: all a route
/// can go through, but the radio's own and the node it goes to.
fn relays(live: Live, to: u32) -> Vec<Relay> {
    known_of(live, to, &["REPEATER", "ROOM"])
}

/// The nodes a trace can go to and back from: those that pass it on,
/// repeaters, rooms and sensors, the last two when set to.
fn ends(live: Live) -> Vec<Relay> {
    known_of(live, 0, &["REPEATER", "ROOM", "SENSOR"])
}

/// Whether a trace can go to a node and back: one that passes it on.
fn traceable(live: Live, num: u32) -> bool {
    live.nodes.with(|nodes| {
        nodes
            .get(&num)
            .is_some_and(|n| matches!(n.role.as_deref(), Some("REPEATER" | "ROOM" | "SENSOR")))
    })
}

/// The most repeaters a route traced goes through: there and back through
/// each, and the node, in the 63 hashes a trace holds.
pub const TRACE_RELAYS: usize = 31;

/// The nodes of those roles the radio knows, with their keys, by name; but
/// its own and the one given.
fn known_of(live: Live, but: u32, roles: &[&str]) -> Vec<Relay> {
    let own = live.status.with(|s| {
        s.as_ref()
            .and_then(|s| s.local.as_ref())
            .map(|local| local.num)
    });
    live.nodes.with(|nodes| {
        let mut relays: Vec<Relay> = nodes
            .values()
            .filter(|n| n.num != but && Some(n.num) != own)
            .filter(|n| n.role.as_deref().is_some_and(|role| roles.contains(&role)))
            .filter_map(|n| {
                Some(Relay {
                    num: n.num,
                    name: n
                        .long_name
                        .clone()
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| n.id.clone()),
                    key: crate::shared::key_hex(n)?,
                })
            })
            .collect();
        relays.sort_by(|a, b| a.name.cmp(&b.name));
        relays
    })
}

/// What a hop is called: the relay it is, the ones it may be, or none.
fn hop_name(hop: &str, relays: &[Relay], unknown: &str) -> (String, bool) {
    match relays_of(hop, relays).as_slice() {
        [] => (unknown.to_owned(), false),
        [relay] => (relay.name.clone(), false),
        many => (
            many.iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>()
                .join(" / "),
            true,
        ),
    }
}

/// A node's route as the radio has it, its hops by name, one after another;
/// none when it has none, or goes straight.
pub fn route_words(live: Live, num: u32, unknown: &str) -> Option<String> {
    let route = live
        .nodes
        .with(|nodes| nodes.get(&num).and_then(|n| n.route.clone()))?;
    if route.hops.is_empty() {
        return None;
    }
    let relays = relays(live, num);
    Some(
        route
            .hops
            .iter()
            .map(|hop| hop_name(hop, &relays, unknown).0)
            .collect::<Vec<_>>()
            .join(" → "),
    )
}

/// Giving a node's route by hand, in a drawer: how many bytes a hop, straight
/// or through which repeaters; saving it to the radio, and tracing along it
/// to see it work. With no node given, the one to go to is picked first:
/// one that passes a trace on.
#[component]
pub fn RouteDrawer(
    open: RwSignal<bool>,
    /// The node whose route it is; picked in the drawer if none.
    #[prop(optional, into)]
    num: Option<u32>,
) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let fixed = num.is_some();
    let target = RwSignal::new(num);
    // Or, picked in it, a node known by no more than its hash, written.
    let end = RwSignal::new(None::<String>);
    let chosen = move || target.with(Option::is_some) || end.with(Option::is_some);
    let width = RwSignal::new(1u8);
    let direct = RwSignal::new(false);
    let hops = RwSignal::new(Vec::<String>::new());
    let query = RwSignal::new(String::new());
    let looking = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let tried = RwSignal::new(None::<TracerouteId>);
    let known = Memo::new(move |_| relays(live, target.get().unwrap_or_default()));
    // Picked anew each time it opens, when picked in it.
    Effect::new(move |_| {
        if open.get() && !fixed {
            target.set(None);
            end.set(None);
            looking.set(String::new());
        }
    });
    // On opening, or once the node is picked, the route the radio has, or
    // none yet: as wide as the radio sends its own, if it says.
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let picked = target.get();
        problem.set(None);
        query.set(String::new());
        tried.set(None);
        let route = untrack(|| {
            live.nodes
                .with(|nodes| picked.and_then(|num| nodes.get(&num)?.route.clone()))
        });
        match route {
            Some(route) => {
                width.set(route.hash_size.clamp(1, 3));
                direct.set(route.hops.is_empty());
                hops.set(route.hops);
            }
            None => {
                width.set(1);
                direct.set(false);
                hops.set(Vec::new());
                if let Some(radio) = live.selected.get_untracked() {
                    spawn_local(async move {
                        if let Ok(settings) = daemon::meshcore_settings(radio).await
                            && let Some(bytes) = settings.path_hash_bytes
                            && hops.with_untracked(Vec::is_empty)
                            && end.with_untracked(Option::is_none)
                        {
                            let _ = width.try_set(bytes.clamp(1, 3));
                        }
                    });
                }
            }
        }
    });
    let set_width = move |to: u8| {
        if to == width.get_untracked() {
            return;
        }
        // The node written by its hash too, among those it may be.
        let again = known.with_untracked(|relays| hops.with_untracked(|h| rewidth(h, to, relays)));
        let end_again = match end.get_untracked() {
            Some(hash) => rewidth(&[hash], to, &ends(live)).map(|mut e| e.pop()),
            None => Some(None),
        };
        match again.zip(end_again) {
            Some((again, end_again)) if again.len() <= most_hops(to) => {
                problem.set(None);
                hops.set(again);
                end.set(end_again);
                width.set(to);
            }
            Some(_) => problem.set(Some(t_string!(i18n, route_edit_too_long).to_owned())),
            None => problem.set(Some(t_string!(i18n, route_edit_cannot_widen).to_owned())),
        }
    };
    let width_button = move |w: u8| {
        let on = move || width.get() == w;
        view! {
            <button
                type="button"
                role="radio"
                class:on=on
                aria-checked=move || on().to_string()
                on:click=move |_| set_width(w)
            >
                {move || t_string!(i18n, route_edit_bytes).replace("{n}", &w.to_string())}
            </button>
        }
    };
    let full = move || hops.with(Vec::len) >= most_hops(width.get());
    let add = move |hop: String| {
        if full() {
            return;
        }
        hops.update(|h| h.push(hop));
        query.set(String::new());
        problem.set(None);
    };
    let unknown = move || t_string!(i18n, route_edit_unknown).to_owned();
    // In another order by dragging, as radios and channels are, or by
    // their arrows, which a finger has.
    let sortable = crate::sortable::Sortable::new();
    let reorder = move |from: usize, to: usize| {
        hops.update(|h| {
            if from < h.len() && to < h.len() {
                let hop = h.remove(from);
                h.insert(to, hop);
            }
        });
    };
    let list = move || {
        let relays = known.get();
        let all = hops.get();
        let count = all.len();
        all.into_iter()
            .enumerate()
            .map(|(at, hop)| {
                let (name, shared) = hop_name(&hop, &relays, &unknown());
                view! {
                    <div
                        class="radio-row route-hop"
                        class:dragging=move || sortable.dragged(at)
                        style=move || sortable.style(at)
                        draggable="true"
                        on:dragstart=move |ev| sortable.start(&ev, at)
                        on:dragend=move |_| sortable.end()
                    >
                        <span class="grip" title=move || t_string!(i18n, route_edit_drag) inner_html=GRIP></span>
                        <span class="moves">
                            <button
                                type="button"
                                disabled={at == 0}
                                title=move || t_string!(i18n, radio_up)
                                aria-label=move || t_string!(i18n, radio_up)
                                on:click=move |_| reorder(at, at.saturating_sub(1))
                                inner_html=UP
                            ></button>
                            <button
                                type="button"
                                disabled={at + 1 >= count}
                                title=move || t_string!(i18n, radio_down)
                                aria-label=move || t_string!(i18n, radio_down)
                                on:click=move |_| reorder(at, at + 1)
                                inner_html=DOWN
                            ></button>
                        </span>
                        <span class="at dim">{at + 1}</span>
                        <span class="who">
                            <span class="name" class:dim=shared>{name}</span>
                            <code>{hop}</code>
                            {shared.then(|| view! {
                                <span class="shared dim">{t!(i18n, route_edit_shared)}</span>
                            })}
                        </span>
                        <button
                            type="button"
                            class="icon-button"
                            title=move || t_string!(i18n, route_edit_remove)
                            aria-label=move || t_string!(i18n, route_edit_remove)
                            on:click=move |_| hops.update(|h| { h.remove(at); })
                            inner_html=CLOSE
                        ></button>
                    </div>
                }
            })
            .collect_view()
    };
    // What the search finds: the relays, and what was written as a hash,
    // if it is one and no relay has it whole.
    let found = move || {
        let text = query.get();
        if text.trim().is_empty() {
            return None;
        }
        let w = width.get();
        let relays = known.get();
        let typed = typed_hop(&text, w).filter(|hop| !relays.iter().any(|r| r.hash(w) == *hop));
        let shown: Vec<Relay> = suggestions(&text, w, &relays)
            .into_iter()
            .take(SHOWN)
            .cloned()
            .collect();
        let nothing = shown.is_empty() && typed.is_none();
        let items = shown
            .into_iter()
            .map(|relay| {
                let hash = relay.hash(w);
                let sharing = relays_of(&hash, &relays).len();
                let pick = hash.clone();
                view! {
                    <li>
                        <button type="button" on:click=move |_| add(pick.clone())>
                            <span class="name">{relay.name.clone()}</span>
                            <code>{hash}</code>
                            {(sharing > 1).then(|| view! {
                                <span class="shared dim">
                                    {t_string!(i18n, route_edit_shared_with).replace("{n}", &(sharing - 1).to_string())}
                                </span>
                            })}
                        </button>
                    </li>
                }
            })
            .collect_view();
        let written = typed.map(|hop| {
            let pick = hop.clone();
            view! {
                <li>
                    <button type="button" on:click=move |_| add(pick.clone())>
                        <span class="name">{t!(i18n, route_edit_add_typed)}</span>
                        <code>{hop}</code>
                    </button>
                </li>
            }
        });
        // Nothing that fits: said so, rather than an empty box.
        let none = nothing.then(|| {
            view! {
                <li class="nothing dim">
                    {t_string!(i18n, route_edit_no_match).replace("{n}", &w.to_string())}
                </li>
            }
        });
        Some(view! {
            <ul class="route-found">
                {written}
                {items}
                {none}
            </ul>
        })
    };
    let route = move || NodeRoute {
        hash_size: width.get_untracked(),
        hops: if direct.get_untracked() {
            Vec::new()
        } else {
            hops.get_untracked()
        },
    };
    let save = move |_| {
        let (Some(radio), Some(num)) = (live.selected.get_untracked(), target.get_untracked())
        else {
            return;
        };
        let route = route();
        busy.set(true);
        problem.set(None);
        spawn_local(async move {
            let done = daemon::set_route(radio, num, &route).await;
            let _ = busy.try_set(false);
            match done {
                Ok(()) => {
                    let _ = open.try_set(false);
                }
                Err(failure) => {
                    let text = match failure {
                        Failure::Rejected(ErrorCode::RadioNotConnected) => {
                            t_string!(i18n, node_not_connected)
                        }
                        Failure::Rejected(ErrorCode::RadioDidNotAnswer) => {
                            t_string!(i18n, remove_no_answer)
                        }
                        _ => t_string!(i18n, error_failed),
                    };
                    let _ = problem.try_set(Some(text.to_owned()));
                }
            }
        });
    };
    // Traced along, there and back: what it answers below, as it comes.
    let try_it = move |_| {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        let mut route = route();
        // To a node by its hash alone: node 0, the last hop.
        let num = match (target.get_untracked(), end.get_untracked()) {
            (Some(num), _) => num,
            (None, Some(hash)) => {
                route.hops.push(hash);
                0
            }
            (None, None) => return,
        };
        busy.set(true);
        problem.set(None);
        tried.set(None);
        spawn_local(async move {
            let done = daemon::trace(radio, num, 0, Some(route)).await;
            let _ = busy.try_set(false);
            match done {
                Ok(traceroute) => {
                    let _ = tried.try_set(Some(traceroute.id));
                    live.keep_traceroute(traceroute);
                }
                Err(failure) => {
                    let text = match failure {
                        Failure::Rejected(ErrorCode::TooSoon) => t_string!(i18n, ask_too_soon),
                        Failure::Rejected(ErrorCode::RadioNotConnected) => {
                            t_string!(i18n, node_not_connected)
                        }
                        _ => t_string!(i18n, error_failed),
                    };
                    let _ = problem.try_set(Some(text.to_owned()));
                }
            }
        });
    };
    // Through none is straight to it: said so, with the switch.
    let ready = move || !busy.get() && chosen() && (direct.get() || hops.with(|h| !h.is_empty()));
    // Kept by the radio, its route can be saved; passing a trace on, it can
    // be traced to, with few enough hops to come back.
    let savable = move || {
        target.get().is_some_and(|num| {
            live.nodes
                .with(|nodes| nodes.get(&num).is_some_and(|n| n.on_radio != Some(false)))
        })
    };
    let testable =
        move || end.with(Option::is_some) || target.get().is_some_and(|num| traceable(live, num));
    let too_long = move || !direct.get() && hops.with(Vec::len) > TRACE_RELAYS;
    let tracing = move || {
        tried.get().is_some_and(|id| {
            live.traceroutes.with(|traces| {
                traces
                    .iter()
                    .any(|t| t.id == id && t.status == TracerouteStatus::Pending)
            })
        })
    };
    let title = Signal::derive(move || {
        if fixed {
            t_string!(i18n, route_edit_title).to_owned()
        } else {
            t_string!(i18n, route_try_title).to_owned()
        }
    });
    let foot = ViewFn::from(move || {
        view! {
            <div class="route-foot">
                {move || problem.get().map(|text| view! { <span class="problem">{text}</span> })}
                <button type="button" on:click=move |_| open.set(false)>
                    {t!(i18n, route_edit_cancel)}
                </button>
                <Show when=testable>
                    <button
                        type="button"
                        class:primary=move || !savable()
                        disabled=move || !ready() || too_long() || tracing()
                        title=move || {
                            too_long()
                                .then(|| {
                                    t_string!(i18n, route_try_too_long)
                                        .replace("{most}", &TRACE_RELAYS.to_string())
                                })
                        }
                        on:click=try_it
                    >
                        {t!(i18n, route_try_button)}
                    </button>
                </Show>
                <Show when=savable>
                    <button type="button" class="primary" disabled=move || !ready() on:click=save>
                        {t!(i18n, route_edit_save)}
                    </button>
                </Show>
            </div>
        }
    });
    // What the trace sent from here answered, or that it waits.
    let answer = move || {
        let id = tried.get()?;
        let traceroute = live
            .traceroutes
            .with(|traces| traces.iter().find(|t| t.id == id).cloned())?;
        Some(view! {
            <div class="field route-tried">
                <TraceCard traceroute end=end.get() />
            </div>
        })
    };
    // The node to go to, when picked here: looked for among those a trace
    // can go to, by name or hash.
    let pick = move || {
        if fixed {
            return None;
        }
        // Picked among those known, by its name, or written, by its hash.
        let picked = match (target.get(), end.get()) {
            (Some(num), _) => ends(live)
                .into_iter()
                .find(|known| known.num == num)
                .map(|known| (known.name.clone(), known.hash(width.get()))),
            (None, Some(hash)) => Some((unknown(), hash)),
            (None, None) => None,
        };
        Some(match picked {
            Some((name, hash)) => view! {
                <div class="field">
                    <span class="dim">{t!(i18n, route_try_to)}</span>
                    <div class="route-hops">
                        <div class="radio-row route-hop route-end">
                            <span class="who">
                                <span class="name">{name}</span>
                                <code>{hash}</code>
                            </span>
                            <button
                                type="button"
                                class="icon-button"
                                title=move || t_string!(i18n, route_try_other)
                                aria-label=move || t_string!(i18n, route_try_other)
                                on:click=move |_| {
                                    end.set(None);
                                    target.set(None);
                                }
                                inner_html=CLOSE
                            ></button>
                        </div>
                    </div>
                </div>
            }
            .into_any(),
            None => {
                // Written by its hash, of 1, 2 or 3 bytes: as wide a route.
                let take_written = move |hash: String| {
                    let w = u8::try_from(hash.len() / 2).unwrap_or(1);
                    problem.set(None);
                    tried.set(None);
                    direct.set(false);
                    hops.set(Vec::new());
                    width.set(w);
                    end.set(Some(hash));
                };
                let found = move || {
                    let text = looking.get();
                    let all = ends(live);
                    let typed = (1..=3u8).find_map(|w| {
                        typed_hop(&text, w)
                            .filter(|hop| !all.iter().any(|known| known.hash(w) == *hop))
                    });
                    let shown: Vec<Relay> = suggestions(&text, 1, &all)
                        .into_iter()
                        .take(SHOWN)
                        .cloned()
                        .collect();
                    let nothing = shown.is_empty() && typed.is_none() && !text.trim().is_empty();
                    let written = typed.map(|hash| {
                        let pick = hash.clone();
                        view! {
                            <li>
                                <button type="button" on:click=move |_| take_written(pick.clone())>
                                    <span class="name">{t!(i18n, route_edit_add_typed)}</span>
                                    <code>{hash}</code>
                                </button>
                            </li>
                        }
                    });
                    let items = shown
                        .into_iter()
                        .map(|known| {
                            let num = known.num;
                            view! {
                                <li>
                                    <button type="button" on:click=move |_| target.set(Some(num))>
                                        <span class="name">{known.name.clone()}</span>
                                        <code>{known.hash(1)}</code>
                                    </button>
                                </li>
                            }
                        })
                        .collect_view();
                    // Nothing that fits: said so, rather than an empty box.
                    let none = nothing.then(|| {
                        view! { <li class="nothing dim">{t!(i18n, route_try_no_match)}</li> }
                    });
                    view! { {written} {items} {none} }
                };
                view! {
                    <div class="field">
                        <span class="dim">{t!(i18n, route_try_to)}</span>
                        <input
                            type="search"
                            placeholder=move || t_string!(i18n, route_try_search)
                            prop:value=move || looking.get()
                            on:input=move |ev| looking.set(event_target_value(&ev))
                            on:keydown=move |ev| {
                                if ev.key() == "Enter"
                                    && let Some(hash) = (1..=3u8)
                                        .find_map(|w| typed_hop(&looking.get_untracked(), w))
                                {
                                    ev.prevent_default();
                                    // That of a node known, alone: that node.
                                    let w = u8::try_from(hash.len() / 2).unwrap_or(1);
                                    let all = ends(live);
                                    match all.iter().filter(|k| k.hash(w) == hash).collect::<Vec<_>>()[..] {
                                        [known] => target.set(Some(known.num)),
                                        _ => take_written(hash),
                                    }
                                }
                            }
                        />
                        <ul class="route-found">{found}</ul>
                    </div>
                }
                .into_any()
            }
        })
    };
    view! {
        <Drawer open title foot>
            <div class="route-edit">
                <p class="hint dim">
                    {move || {
                        if fixed {
                            t_string!(i18n, route_edit_hint)
                        } else {
                            t_string!(i18n, route_try_hint)
                        }
                    }}
                </p>
                {pick}
                <Show when=chosen>
                <div class="field">
                    <span class="dim">{t!(i18n, route_edit_width)}</span>
                    <div
                        class="segmented"
                        role="radiogroup"
                        style=move || format!("--n: 3; --at: {}", width.get() - 1)
                    >
                        {[1u8, 2, 3].map(width_button).into_iter().collect_view()}
                    </div>
                    {move || (width.get() > 1).then(|| view! {
                        <span class="hint dim">{t!(i18n, route_edit_width_hint)}</span>
                    })}
                </div>
                <div class="field toggle">
                    <Switch
                        on=Signal::derive(move || direct.get())
                        label=Signal::derive(move || t_string!(i18n, route_edit_direct).to_owned())
                        flip=move |_| direct.update(|d| *d = !*d)
                    />
                    <span>{t!(i18n, route_edit_direct)}</span>
                </div>
                <Show when=move || !direct.get()>
                    <div class="field">
                        <span class="dim">
                            {move || {
                                t_string!(i18n, route_edit_hops)
                                    .replace("{n}", &hops.with(Vec::len).to_string())
                                    .replace("{most}", &most_hops(width.get()).to_string())
                            }}
                        </span>
                        <Show
                            when=move || hops.with(|h| !h.is_empty())
                            fallback=move || view! {
                                <p class="nothing dim">{t!(i18n, route_edit_none)}</p>
                            }
                        >
                            <div
                                class="route-hops"
                                class:sorting=move || sortable.sorting()
                                on:dragover=move |ev| sortable.over(&ev)
                                on:drop=move |ev| sortable.drop(&ev, reorder)
                            >
                                {list}
                            </div>
                        </Show>
                    </div>
                    <div class="field">
                        <input
                            type="search"
                            placeholder=move || t_string!(i18n, route_edit_search)
                            disabled=full
                            prop:value=move || query.get()
                            on:input=move |ev| query.set(event_target_value(&ev))
                            on:keydown=move |ev| {
                                if ev.key() == "Enter"
                                    && let Some(hop) = typed_hop(&query.get_untracked(), width.get_untracked())
                                {
                                    ev.prevent_default();
                                    add(hop);
                                }
                            }
                        />
                        {found}
                    </div>
                </Show>
                {answer}
                </Show>
            </div>
        </Drawer>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relay(num: u32, name: &str, key: &str) -> Relay {
        Relay {
            num,
            name: name.into(),
            key: key.into(),
        }
    }

    #[test]
    fn hops_are_found_written_and_widened() {
        let relays = [
            relay(1, "Hércules Tower", "555c636a71"),
            relay(2, "Punta Nariga", "5259606767"),
            relay(3, "Punta Frouxeira", "52aa000000"),
        ];
        assert_eq!(most_hops(1), 63);
        assert_eq!(most_hops(2), 32);
        assert_eq!(most_hops(3), 21);
        assert_eq!(typed_hop(" A3F2 ", 2).as_deref(), Some("a3f2"));
        assert_eq!(typed_hop("0x7f", 1).as_deref(), Some("7f"));
        assert_eq!(typed_hop("a3f", 2), None);
        assert_eq!(typed_hop("zz", 1), None);
        // Narrower, cut; wider, only where one relay alone has it.
        let hops = vec!["555c".to_owned(), "5259".to_owned()];
        assert_eq!(rewidth(&hops, 1, &relays).unwrap(), ["55", "52"]);
        assert_eq!(rewidth(&hops, 3, &relays).unwrap(), ["555c63", "525960"]);
        assert_eq!(rewidth(&["52".to_owned()], 2, &relays), None);
        assert_eq!(rewidth(&["99".to_owned()], 2, &relays), None);
        // By the start of the name first, then within it, or by hash.
        let found = suggestions("punta", 1, &relays);
        assert_eq!(found.len(), 2);
        let found = suggestions("tower", 1, &relays);
        assert_eq!(found[0].num, 1);
        let found = suggestions("52", 1, &relays);
        assert_eq!(found.len(), 2);
        let found = suggestions("5259", 2, &relays);
        assert_eq!(found.iter().map(|r| r.num).collect::<Vec<_>>(), [2]);
        assert_eq!(relays_of("52", &relays).len(), 2);
        assert!(hop_name("52", &relays, "?").1);
        assert_eq!(hop_name("99", &relays, "?").0, "?");
    }
}
