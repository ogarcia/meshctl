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
    let own = live.status.with(|s| {
        s.as_ref()
            .and_then(|s| s.local.as_ref())
            .map(|local| local.num)
    });
    live.nodes.with(|nodes| {
        let mut relays: Vec<Relay> = nodes
            .values()
            .filter(|n| n.num != to && Some(n.num) != own)
            .filter(|n| matches!(n.role.as_deref(), Some("REPEATER" | "ROOM")))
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
/// or through which repeaters, and saving it to the radio.
#[component]
pub fn RouteDrawer(open: RwSignal<bool>, num: u32) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let width = RwSignal::new(1u8);
    let direct = RwSignal::new(false);
    let hops = RwSignal::new(Vec::<String>::new());
    let query = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let known = Memo::new(move |_| relays(live, num));
    // On opening, the route the radio has, or none yet: as wide as the
    // radio sends its own, if it says.
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        problem.set(None);
        query.set(String::new());
        let route = untrack(|| {
            live.nodes
                .with(|nodes| nodes.get(&num).and_then(|n| n.route.clone()))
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
        match known.with_untracked(|relays| hops.with_untracked(|h| rewidth(h, to, relays))) {
            Some(again) if again.len() <= most_hops(to) => {
                problem.set(None);
                hops.set(again);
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
        Some(view! {
            <ul class="route-found">
                {written}
                {items}
            </ul>
        })
    };
    let save = move |_| {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        let route = NodeRoute {
            hash_size: width.get_untracked(),
            hops: if direct.get_untracked() {
                Vec::new()
            } else {
                hops.get_untracked()
            },
        };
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
    // Through none is straight to it: said so, with the switch.
    let ready = move || !busy.get() && (direct.get() || hops.with(|h| !h.is_empty()));
    let title = Signal::derive(move || t_string!(i18n, route_edit_title).to_owned());
    let foot = ViewFn::from(move || {
        view! {
            <div class="route-foot">
                {move || problem.get().map(|text| view! { <span class="problem">{text}</span> })}
                <button type="button" on:click=move |_| open.set(false)>
                    {t!(i18n, route_edit_cancel)}
                </button>
                <button type="button" class="primary" disabled=move || !ready() on:click=save>
                    {t!(i18n, route_edit_save)}
                </button>
            </div>
        }
    });
    view! {
        <Drawer open title foot>
            <div class="route-edit">
                <p class="hint dim">{t!(i18n, route_edit_hint)}</p>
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
