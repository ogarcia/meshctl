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
const MAP: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/map.svg");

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

/// A hash as wide as a route's: cut to it, if it is longer, as one written
/// or found wider is kept whole for the route to widen again.
pub fn cut(hash: &str, width: u8) -> &str {
    &hash[..hash.len().min(usize::from(width) * 2)]
}

/// A route's hops at another width, each kept as long as it was known:
/// narrower, as it is, cut where it is used; wider, as it is if as long,
/// or else the whole key, so each must be the start of one relay's alone.
/// None if any is not: nothing is guessed.
pub fn rewidth(hops: &[String], width: u8, relays: &[Relay]) -> Option<Vec<String>> {
    let digits = usize::from(width) * 2;
    hops.iter()
        .map(|hop| {
            if hop.len() >= digits {
                Some(hop.clone())
            } else {
                match relays_of(hop, relays).as_slice() {
                    [relay] => Some(relay.hash(width)),
                    _ => None,
                }
            }
        })
        .collect()
}

/// A hop of a route given by hand: its hash, as long as it is known, and
/// the relay it is, where known for sure: picked from a list or on the
/// map, or chosen among those that share its hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub hash: String,
    pub node: Option<u32>,
}

impl Step {
    /// A hop known by its hash alone.
    pub fn of(hash: String) -> Self {
        Self { hash, node: None }
    }

    /// Its hash at a route's width.
    pub fn at(&self, width: u8) -> &str {
        cut(&self.hash, width)
    }

    /// The relay it is: the one it was picked as, or the only one whose key
    /// starts as its hash does.
    pub fn relay<'a>(&self, relays: &'a [Relay]) -> Option<&'a Relay> {
        match self.node {
            Some(num) => relays.iter().find(|r| r.num == num),
            None => match relays_of(&self.hash, relays).as_slice() {
                [relay] => Some(relay),
                _ => None,
            },
        }
    }
}

/// A route's hops at another width, as [`rewidth`] has them, but each as
/// the relay it was picked as where it was. Those that cannot be widened,
/// by where they are, if any.
pub fn rewidth_steps(steps: &[Step], width: u8, relays: &[Relay]) -> Result<Vec<Step>, Vec<usize>> {
    let digits = usize::from(width) * 2;
    let mut stuck = Vec::new();
    let again: Vec<Step> = steps
        .iter()
        .enumerate()
        .filter_map(|(at, step)| {
            if step.hash.len() >= digits {
                return Some(step.clone());
            }
            let relay = step.relay(relays);
            if relay.is_none() {
                stuck.push(at);
            }
            relay.map(|relay| Step {
                hash: relay.hash(width),
                node: Some(relay.num),
            })
        })
        .collect();
    if stuck.is_empty() {
        Ok(again)
    } else {
        Err(stuck)
    }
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
    // Back from picking its repeaters on the map: open again, as it was
    // left, with those picked; read from the radio, nothing.
    let back = live
        .route_pick
        .get_untracked()
        .filter(|p| !p.picking && p.drawer == num);
    let skip_reset = StoredValue::new(back.is_some());
    let skip_load = StoredValue::new(back.is_some());
    let target = RwSignal::new(back.as_ref().map_or(num, |b| b.target));
    // Or, picked in it, a node known by no more than its hash, written.
    let end = RwSignal::new(back.as_ref().and_then(|b| b.end.clone()));
    let chosen = move || target.with(Option::is_some) || end.with(Option::is_some);
    let width = RwSignal::new(back.as_ref().map_or(1u8, |b| b.width));
    let direct = RwSignal::new(false);
    let hops = RwSignal::new(
        back.as_ref()
            .map(|b| {
                b.hops
                    .iter()
                    .enumerate()
                    .map(|(at, hash)| Step {
                        hash: hash.clone(),
                        node: b.picked.get(at).copied().flatten(),
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );
    // A width asked for that some hops kept from: those are marked, until
    // each is chosen or taken out, or another width is had.
    let widening = RwSignal::new(None::<u8>);
    // Kept until the drawer closes, not taken at once: the page may draw it
    // anew as it reads its node, and it comes back as it was again.
    if back.is_some() {
        open.set(true);
    }
    Effect::new(move |_| {
        if !open.get() {
            let done = live
                .route_pick
                .with_untracked(|p| p.as_ref().is_some_and(|p| !p.picking && p.drawer == num));
            if done {
                live.route_pick.set(None);
            }
        }
    });
    let query = RwSignal::new(String::new());
    let looking = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let tried = RwSignal::new(None::<TracerouteId>);
    let known = Memo::new(move |_| relays(live, target.get().unwrap_or_default()));
    // Picked anew each time it opens, when picked in it.
    Effect::new(move |_| {
        if open.get() && !fixed {
            if skip_reset.get_value() {
                skip_reset.set_value(false);
                return;
            }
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
        if skip_load.get_value() {
            skip_load.set_value(false);
            return;
        }
        problem.set(None);
        widening.set(None);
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
                hops.set(route.hops.into_iter().map(Step::of).collect());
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
    // The first marked in sight, wherever the list was left.
    let show_marked = || {
        request_animation_frame(|| {
            if let Some(marked) = document()
                .query_selector(".route-edit .stuck")
                .ok()
                .flatten()
            {
                let options = web_sys::ScrollIntoViewOptions::new();
                options.set_behavior(web_sys::ScrollBehavior::Smooth);
                options.set_block(web_sys::ScrollLogicalPosition::Center);
                marked.scroll_into_view_with_scroll_into_view_options(&options);
            }
        });
    };
    let set_width = move |to: u8| {
        // The width it has again: what another one marked, let go.
        if to == width.get_untracked() {
            widening.set(None);
            return;
        }
        // Those that cannot be widened marked, to choose or take out; the
        // node written by its hash too, among those it may be.
        let again =
            known.with_untracked(|relays| hops.with_untracked(|h| rewidth_steps(h, to, relays)));
        let end_again = match end.get_untracked() {
            Some(hash) => rewidth(&[hash], to, &ends(live)).map(|mut e| e.pop()),
            None => Some(None),
        };
        let (Ok(again), Some(end_again)) = (again, end_again) else {
            problem.set(None);
            widening.set(Some(to));
            show_marked();
            return;
        };
        widening.set(None);
        if again.len() <= most_hops(to) {
            problem.set(None);
            hops.set(again);
            end.set(end_again);
            width.set(to);
        } else {
            problem.set(Some(t_string!(i18n, route_edit_too_long).to_owned()));
        }
    };
    // Those a width asked for is kept from: by where they are.
    let stuck = move || -> Vec<usize> {
        let Some(to) = widening.get() else {
            return Vec::new();
        };
        known.with(|relays| hops.with(|h| rewidth_steps(h, to, relays).err().unwrap_or_default()))
    };
    // And the node written by its hash, if it keeps it too: those known it
    // may be, none or several.
    let end_stuck = move || -> Option<Vec<Relay>> {
        let to = widening.get()?;
        let hash = end.get()?;
        if hash.len() >= usize::from(to) * 2 {
            return None;
        }
        let all = ends(live);
        let sharing: Vec<Relay> = relays_of(&hash, &all).into_iter().cloned().collect();
        (sharing.len() != 1).then_some(sharing)
    };
    // Each marked chosen or taken out: the width asked for, at last.
    Effect::new(move |_| {
        if let Some(to) = widening.get()
            && stuck().is_empty()
            && end_stuck().is_none()
        {
            untrack(|| set_width(to));
        }
    });
    // What is said of those marked: which to choose, if any can be chosen,
    // or else to take them out.
    let marked = move || {
        let to = widening.get()?;
        let at = stuck();
        let end_sharing = end_stuck();
        if at.is_empty() && end_sharing.is_none() {
            return None;
        }
        let choosable = end_sharing.is_some_and(|s| !s.is_empty())
            || known.with(|relays| {
                hops.with(|h| {
                    at.iter()
                        .filter_map(|&at| h.get(at))
                        .any(|step| !relays_of(&step.hash, relays).is_empty())
                })
            });
        let text = if choosable {
            t_string!(i18n, route_edit_marked)
        } else {
            t_string!(i18n, route_edit_marked_unknown)
        };
        Some(view! { <span class="problem">{text.replace("{n}", &to.to_string())}</span> })
    };
    let width_button = move |w: u8| {
        let on = move || width.get() == w;
        view! {
            <button
                type="button"
                role="radio"
                class:on=on
                aria-checked=move || on().to_string()
                on:click=move |_| untrack(|| set_width(w))
            >
                {move || t_string!(i18n, route_edit_bytes).replace("{n}", &w.to_string())}
            </button>
        }
    };
    let full = move || hops.with(Vec::len) >= most_hops(width.get());
    let add = move |hop: String, node: Option<u32>| {
        if full() {
            return;
        }
        hops.update(|h| h.push(Step { hash: hop, node }));
        query.set(String::new());
        problem.set(None);
    };
    // To the map, to pick its repeaters there, one after another: the
    // drawer as it is left, to come back to.
    let to_map = move || {
        let Some(page) = live.node.get_untracked() else {
            return;
        };
        let now = hops.get_untracked();
        let hashes: Vec<String> = now.iter().map(|s| s.hash.clone()).collect();
        live.route_pick.set(Some(crate::app::RoutePick {
            page,
            drawer: num,
            target: target.get_untracked(),
            end: end.get_untracked(),
            width: width.get_untracked(),
            hops: hashes.clone(),
            picked: now.iter().map(|s| s.node).collect(),
            kept_picked: now.iter().map(|s| s.node).collect(),
            kept: hashes,
            picking: true,
        }));
        open.set(false);
        live.map_pick.set(None);
        live.map_route.set(None);
        live.go(crate::app::Page::Map);
    };
    let unknown = move || t_string!(i18n, route_edit_unknown).to_owned();
    // In another order by dragging, as radios and channels are, or by
    // their arrows, which a finger has.
    let sortable = crate::sortable::Sortable::new();
    let reorder = move |from: usize, to: usize| {
        problem.set(None);
        hops.update(|h| {
            if from < h.len() && to < h.len() {
                let hop = h.remove(from);
                h.insert(to, hop);
            }
        });
    };
    // A hop shared by several taken as one of them.
    let choose = move |at: usize, num: u32| {
        hops.update(|h| {
            if let Some(step) = h.get_mut(at) {
                step.node = Some(num);
            }
        });
    };
    let list = move || {
        let relays = known.get();
        let wide = width.get();
        let all = hops.get();
        let count = all.len();
        let stuck = stuck();
        all.into_iter()
            .enumerate()
            .map(|(at, step)| {
                let (name, shared) = match step.node.and_then(|num| {
                    relays.iter().find(|r| r.num == num)
                }) {
                    Some(relay) => (relay.name.clone(), false),
                    None => hop_name(&step.hash, &relays, &unknown()),
                };
                let hop = step.at(wide).to_owned();
                // Kept from the width asked for: which of those sharing it,
                // or none known, to take out.
                let is_stuck = stuck.contains(&at);
                let blocked = is_stuck.then(|| {
                    let sharing: Vec<Relay> =
                        relays_of(&hop, &relays).into_iter().cloned().collect();
                    if sharing.is_empty() {
                        view! {
                            <span class="hop-stuck problem">{t!(i18n, route_edit_take_out)}</span>
                        }
                        .into_any()
                    } else {
                        let options = sharing
                            .into_iter()
                            .map(|relay| {
                                let num = relay.num;
                                view! {
                                    <button type="button" on:click=move |_| choose(at, num)>
                                        {relay.name}
                                    </button>
                                }
                            })
                            .collect_view();
                        view! {
                            <span class="hop-stuck">
                                <span class="problem">{t!(i18n, route_edit_which)}</span>
                                {options}
                            </span>
                        }
                        .into_any()
                    }
                });
                view! {
                    <div
                        class="radio-row route-hop"
                        class:stuck=is_stuck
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
                            <span class="hash-line">
                                <code>{hop}</code>
                                {shared.then(|| view! {
                                    <span class="shared dim">{t!(i18n, route_edit_shared)}</span>
                                })}
                            </span>
                            {blocked}
                        </span>
                        <button
                            type="button"
                            class="icon-button"
                            title=move || t_string!(i18n, route_edit_remove)
                            aria-label=move || t_string!(i18n, route_edit_remove)
                            on:click=move |_| {
                                problem.set(None);
                                hops.update(|h| { h.remove(at); });
                            }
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
                let num = relay.num;
                view! {
                    <li>
                        <button type="button" on:click=move |_| add(pick.clone(), Some(num))>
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
                    <button type="button" on:click=move |_| add(pick.clone(), None)>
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
            hops.with_untracked(|h| {
                h.iter()
                    .map(|s| s.at(width.get_untracked()).to_owned())
                    .collect()
            })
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
                route
                    .hops
                    .push(cut(&hash, width.get_untracked()).to_owned());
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
                {marked}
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
                <TraceCard traceroute end=end.get().map(|e| cut(&e, width.get()).to_owned()) />
            </div>
        })
    };
    // The node to go to, when picked here: looked for among those a trace
    // can go to, by name or hash.
    let pick = move || {
        if fixed {
            return None;
        }
        // Picked among those known, by its name, or written, by its hash:
        // whose it may be, if any is known.
        let picked = match (target.get(), end.get()) {
            (Some(num), _) => ends(live)
                .into_iter()
                .find(|known| known.num == num)
                .map(|known| (known.name.clone(), false, known.hash(width.get()))),
            (None, Some(hash)) => {
                let (name, shared) = hop_name(&hash, &ends(live), &unknown());
                Some((name, shared, cut(&hash, width.get()).to_owned()))
            }
            (None, None) => None,
        };
        // Kept from the width asked for: which of those sharing it, or that
        // no node known has it.
        let blocked = end_stuck().map(|sharing| {
            if sharing.is_empty() {
                view! {
                    <span class="hop-stuck problem">{t!(i18n, route_try_end_unknown)}</span>
                }
                .into_any()
            } else {
                let options = sharing
                    .into_iter()
                    .map(|known| {
                        let num = known.num;
                        view! {
                            <button
                                type="button"
                                on:click=move |_| {
                                    // That node now, the route as it is.
                                    skip_load.set_value(true);
                                    target.set(Some(num));
                                    end.set(None);
                                }
                            >
                                {known.name}
                            </button>
                        }
                    })
                    .collect_view();
                view! {
                    <span class="hop-stuck">
                        <span class="problem">{t!(i18n, route_edit_which)}</span>
                        {options}
                    </span>
                }
                .into_any()
            }
        });
        let is_stuck = blocked.is_some();
        Some(match picked {
            Some((name, shared, hash)) => view! {
                <div class="field">
                    <span class="dim">{t!(i18n, route_try_to)}</span>
                    <div class="route-hops">
                        <div class="radio-row route-hop route-end" class:stuck=is_stuck>
                            <span class="who">
                                <span class="name" class:dim=shared>{name}</span>
                                <span class="hash-line">
                                    <code>{hash}</code>
                                    {shared.then(|| view! {
                                        <span class="shared dim">{t!(i18n, route_edit_shared)}</span>
                                    })}
                                </span>
                                {blocked}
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
                                    let all = untrack(|| ends(live));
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
                        <div class="route-search">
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
                                        add(hop, None);
                                    }
                                }
                            />
                            // Or picked on the map, one after another.
                            <button
                                type="button"
                                class="with-icon"
                                disabled=full
                                title=move || t_string!(i18n, route_pick_on_map)
                                on:click=move |_| to_map()
                            >
                                <span class="icon" inner_html=MAP></span>
                                <span class="label">{t!(i18n, route_pick_on_map)}</span>
                            </button>
                        </div>
                        {found}
                    </div>
                </Show>
                {answer}
                </Show>
            </div>
        </Drawer>
    }
}

/// A route being picked on the map, if it is.
fn picking(live: Live) -> Option<crate::app::RoutePick> {
    live.route_pick.get().filter(|p| p.picking)
}

/// A node picked on the map while a route is: the next hop, if it is a
/// repeater or a room the route can go through, not the same one twice in
/// a row, and as long as there is room for it.
pub fn pick_on_map(live: Live, num: u32) {
    let Some(pick) = untrack(|| picking(live)) else {
        return;
    };
    let relay = untrack(|| relays(live, pick.target.unwrap_or_default()))
        .into_iter()
        .find(|r| r.num == num);
    let Some(relay) = relay else {
        return;
    };
    let hash = relay.hash(pick.width);
    live.route_pick.update(|p| {
        if let Some(p) = p
            && p.hops.last().is_none_or(|last| cut(last, p.width) != hash)
            && p.hops.len() < most_hops(p.width)
        {
            p.hops.push(hash);
            p.picked.push(Some(num));
        }
    });
}

/// A route being picked, as the map draws it: where each of its nodes is,
/// from the radio out to the node it goes to, those that cannot be placed
/// as none; and the nodes it shows meanwhile, those that can be picked and
/// the ends.
pub struct Picked {
    pub chain: Vec<Option<(f64, f64)>>,
    pub hops: Vec<Option<(f64, f64)>>,
    pub nodes: Vec<u32>,
}

/// The route being picked, if one is, as [`Picked`] says.
pub fn picked(live: Live) -> Option<Picked> {
    let pick = picking(live)?;
    let own = live
        .status
        .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num));
    let to = pick.target.unwrap_or_default();
    let relays = relays(live, to);
    let at = |num: u32| {
        live.nodes.with(|nodes| {
            let position = nodes.get(&num)?.position.as_ref()?;
            Some((position.latitude, position.longitude))
        })
    };
    // A hop is placed where it was picked; else only when one node alone
    // has its hash.
    let hops: Vec<Option<(f64, f64)>> = pick
        .hops
        .iter()
        .enumerate()
        .map(|(i, hop)| match pick.picked.get(i).copied().flatten() {
            Some(num) => at(num),
            None => match relays_of(hop, &relays).as_slice() {
                [relay] => at(relay.num),
                _ => None,
            },
        })
        .collect();
    let end = match (&pick.target, &pick.end) {
        (Some(num), _) => at(*num),
        (None, Some(hash)) => match relays_of(hash, &ends(live)).as_slice() {
            [known] => at(known.num),
            _ => None,
        },
        (None, None) => None,
    };
    let mut chain = vec![own.and_then(at)];
    chain.extend(hops.iter().copied());
    chain.push(end);
    let mut nodes: Vec<u32> = relays.iter().map(|r| r.num).collect();
    nodes.extend(own);
    nodes.extend(pick.target);
    Some(Picked { chain, hops, nodes })
}

/// Over the map while a route is picked on it: what to do, how many hops
/// so far, and the way back to its drawer, with them or without.
#[component]
pub fn RoutePickBar() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let done = move |keep: bool| {
        let Some(pick) = live.route_pick.get_untracked() else {
            return;
        };
        let page = pick.page;
        live.route_pick.update(|p| {
            if let Some(p) = p {
                if !keep {
                    p.hops = p.kept.clone();
                    p.picked = p.kept_picked.clone();
                }
                p.picking = false;
            }
        });
        live.return_to_node(page);
    };
    move || {
        let pick = picking(live)?;
        let count = pick.hops.len();
        Some(view! {
            <div class="map-route-notice map-route-pick" role="status">
                <span>{t!(i18n, route_pick_hint)}</span>
                <span class="route-key">
                    {t_string!(i18n, route_pick_count).replace("{n}", &count.to_string())}
                </span>
                <button
                    type="button"
                    class="pick-action"
                    disabled=count == 0
                    on:click=move |_| live.route_pick.update(|p| {
                        if let Some(p) = p {
                            p.hops.pop();
                            p.picked.pop();
                        }
                    })
                >
                    {t!(i18n, route_pick_undo)}
                </button>
                <button type="button" class="pick-action" on:click=move |_| done(false)>
                    {t!(i18n, route_edit_cancel)}
                </button>
                <button type="button" class="pick-action primary" on:click=move |_| done(true)>
                    {t!(i18n, route_pick_done)}
                </button>
            </div>
        })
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
        // Narrower, kept whole; wider, only where one relay alone has it.
        let hops = vec!["555c".to_owned(), "5259".to_owned()];
        assert_eq!(rewidth(&hops, 1, &relays).unwrap(), ["555c", "5259"]);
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

    #[test]
    fn a_pinned_hop_widens_to_its_own_relay() {
        let relays = [
            relay(2, "Punta Nariga", "5259606767"),
            relay(3, "Punta Frouxeira", "52aa000000"),
        ];
        let steps = vec![
            Step::of("52".into()),
            Step {
                hash: "52".into(),
                node: Some(3),
            },
            Step::of("99".into()),
        ];
        // The shared and the unknown hold it back, the pinned one does not.
        assert_eq!(rewidth_steps(&steps, 2, &relays).unwrap_err(), [0, 2]);
        let wider = rewidth_steps(&steps[1..2], 2, &relays).unwrap();
        assert_eq!(wider[0].hash, "52aa");
        assert_eq!(wider[0].node, Some(3));
        // Narrower always goes, keeping what each was, whole.
        let narrower = rewidth_steps(&wider, 1, &relays).unwrap();
        assert_eq!(narrower[0].hash, "52aa");
        assert_eq!(narrower[0].at(1), "52");
        assert_eq!(narrower[0].node, Some(3));
    }

    #[test]
    fn a_hash_written_wider_widens_again() {
        // Written at 2 B, known to none: to 1 B and back, as it was.
        let written = vec![Step::of("abcd".into())];
        let narrower = rewidth_steps(&written, 1, &[]).unwrap();
        assert_eq!(narrower[0].at(1), "ab");
        let again = rewidth_steps(&narrower, 2, &[]).unwrap();
        assert_eq!(again[0].at(2), "abcd");
        // Not wider than it was written.
        assert_eq!(rewidth_steps(&written, 3, &[]).unwrap_err(), [0]);
        assert_eq!(rewidth(&["abcd".to_owned()], 1, &[]).unwrap(), ["abcd"]);
        assert_eq!(cut("abcd", 1), "ab");
        assert_eq!(cut("ab", 2), "ab");
    }
}
