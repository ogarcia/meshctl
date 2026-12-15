// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What the selected radio knows: itself, and the nodes it hears.

use crate::app::Live;
use crate::i18n::{Locale, t, t_string, use_i18n};
use leptos::portal::Portal;
use leptos::prelude::*;
use leptos_i18n::I18nContext;
use meshctl_api::{
    Node, NodesColumn as Column, NodesFilter, NodesReach, NodesSort, Peer, RadioKind,
};
use wasm_bindgen::JsCast;

/// Whether the selected radio is a Meshtastic one, whose nodes say how they
/// are powered and may come through MQTT: MeshCore contacts say nothing of
/// their battery, and MeshCore has no MQTT.
fn is_meshtastic(live: Live) -> bool {
    live.selected_kind() != Some(RadioKind::Meshcore)
}

// What the nodes list's filters leave away, a bit each, as the preferences
// keep them: see `NodesFilter::hidden`.
/// The kinds of node of each mesh: Meshtastic's three, its base stations
/// among the clients, they being clients that relay for their favourites;
/// MeshCore's four.
const KINDS_MESHTASTIC: [u8; 3] = [1, 2, 8];
const KINDS_MESHCORE: [u8; 4] = [1, 2, 4, 8];
/// All of the kinds' bits.
const KINDS_ALL: u8 = 15;
/// Those only meshctl keeps, not in the radio's list: on MeshCore, those
/// not added.
const HIDE_KEPT: u8 = 16;
/// Those with no name, whose node info never came: Meshtastic's.
const HIDE_UNKNOWN: u8 = 32;

/// How lately a node has to have been heard to be active, as offered: on
/// Meshtastic, which hears its nodes every half hour or so, hours; on
/// MeshCore, whose repeaters advertise far every 47 hours and companions
/// when they are told to, days. Then all of them, the end of the scale.
const ACTIVE_MESHTASTIC: [u32; 3] = [14_400, 28_800, 86_400];
const ACTIVE_MESHCORE: [u32; 3] = [86_400, 259_200, 604_800];

/// The kind a node is, by its role, as the filters group them: its bit,
/// none for a role not known. On Meshtastic clients (base stations too),
/// routers, and trackers and sensors; on MeshCore companions, repeaters,
/// rooms and sensors.
fn kind_bit(meshcore: bool, role: Option<&str>) -> u8 {
    match (meshcore, role) {
        (false, Some("CLIENT" | "CLIENT_MUTE" | "CLIENT_HIDDEN" | "CLIENT_BASE" | "TAK")) => 1,
        (false, Some("ROUTER" | "ROUTER_LATE" | "ROUTER_CLIENT" | "REPEATER")) => 2,
        (false, Some("TRACKER" | "SENSOR" | "TAK_TRACKER" | "LOST_AND_FOUND")) => 8,
        (true, Some("CHAT")) => 1,
        (true, Some("REPEATER")) => 2,
        (true, Some("ROOM")) => 4,
        (true, Some("SENSOR")) => 8,
        _ => 0,
    }
}

/// The kinds of node a mesh has, their bits.
fn kinds(meshcore: bool) -> &'static [u8] {
    if meshcore {
        &KINDS_MESHCORE
    } else {
        &KINDS_MESHTASTIC
    }
}

/// How a node is reached, as the filters ask: none for one not known. On
/// Meshtastic, how many hops it was heard through; on MeshCore, where all
/// comes through repeaters but those heard straight, by the route the
/// radio keeps to it, if any.
fn reached(node: &Node, meshcore: bool) -> Option<NodesReach> {
    if node.via_mqtt {
        return Some(NodesReach::Mqtt);
    }
    match node.hops_away {
        Some(0) => Some(NodesReach::Direct),
        Some(_) => Some(NodesReach::Mesh),
        None if meshcore => Some(NodesReach::Unrouted),
        None => None,
    }
}

/// The nodes list's filters for the selected radio's mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filters {
    chosen: NodesFilter,
    meshcore: bool,
}

/// The nodes list's filters, as the preferences keep them for the selected
/// radio's mesh.
pub fn filters(live: Live) -> Filters {
    let meshcore = !is_meshtastic(live);
    live.preferences.with(|p| Filters {
        chosen: if meshcore {
            p.nodes_filter_meshcore
        } else {
            p.nodes_filter_meshtastic
        },
        meshcore,
    })
}

/// The nodes list's filters for the selected radio's mesh, changed.
fn change_filters(live: Live, change: impl FnOnce(&mut NodesFilter)) {
    let meshcore = untrack(|| !is_meshtastic(live));
    let mut preferences = live.preferences.get_untracked();
    change(if meshcore {
        &mut preferences.nodes_filter_meshcore
    } else {
        &mut preferences.nodes_filter_meshtastic
    });
    live.prefer(preferences);
}

impl Filters {
    /// Whether the list shows other than it does by default.
    pub fn marked(&self) -> bool {
        self.chosen != NodesFilter::default()
    }

    /// Whether a node is away for being ignored.
    pub fn ignores(&self, node: &Node) -> bool {
        node.ignored && !self.chosen.ignored
    }

    /// Whether a node is let through, but for its being ignored.
    fn lets(&self, node: &Node, now: u32) -> bool {
        let c = self.chosen;
        let away = |bit: u8| c.hidden & bit != 0;
        c.reach
            .is_none_or(|reach| reached(node, self.meshcore) == Some(reach))
            && c.active.is_none_or(|window| {
                node.last_heard
                    .is_some_and(|at| now.saturating_sub(at) <= window)
            })
            && !away(kind_bit(self.meshcore, node.role.as_deref()))
            && !(away(HIDE_KEPT) && node.on_radio == Some(false))
            && !(!self.meshcore
                && away(HIDE_UNKNOWN)
                && node.long_name.as_deref().is_none_or(str::is_empty))
    }
}

/// How many nodes the list has with no search: those its filters let
/// through, not the radio's own.
pub fn listed(live: Live) -> usize {
    let filters = filters(live);
    let now = live.now.get();
    let local = live
        .status
        .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num));
    live.nodes.with(|nodes| {
        nodes
            .values()
            .filter(|n| Some(n.num) != local && !filters.ignores(n) && filters.lets(n, now))
            .count()
    })
}

#[component]
pub fn MeshView() -> impl IntoView {
    let live = expect_context::<Live>();
    // A radio out of reach with no nodes known: why, in the middle, and not
    // an empty list under a strip saying it.
    let bare = Memo::new(move |_| {
        let offline = crate::offline::offline(live)?;
        let local = live
            .status
            .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num));
        let any = live
            .nodes
            .with(|nodes| nodes.keys().any(|num| Some(*num) != local));
        (!any).then_some(offline)
    });
    move || match bare.get() {
        Some((why, radio)) => view! { <crate::offline::OfflineEmpty why radio /> }.into_any(),
        None => view! {
            <crate::offline::OfflineBanner />
            <NodeList />
        }
        .into_any(),
    }
}

/// What the list shows, and what it leaves out of those searched for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Listing {
    /// The nodes shown, by their numbers, in their order.
    nums: Vec<u32>,
    /// Those there would be with no filters, but not the ignored.
    total: usize,
    /// Those the filters leave out.
    filtered: usize,
    /// The ignored left out, as they are unless shown.
    ignored: usize,
}

/// How a node sorts by a column, in its most useful order: names and
/// hardware alphabetically (on MeshCore, by what each node is), the most
/// recently heard first, the nearest first, the best powered first. Those
/// that do not say, last.
fn order(
    column: Column,
    a: &Node,
    b: &Node,
    local: Option<u32>,
    meshcore: bool,
) -> std::cmp::Ordering {
    use std::cmp::Reverse;
    let name = |n: &Node| {
        n.long_name
            .clone()
            .unwrap_or_else(|| n.id.clone())
            .to_lowercase()
    };
    // Nearest first: its own radio, the directly heard by signal, then by
    // hops, MQTT, those with no route by their adverts' hops, and the
    // unknown last.
    let reach = |n: &Node| {
        let rank = if Some(n.num) == local {
            0
        } else if n.via_mqtt {
            100
        } else {
            match (n.hops_away, n.advert_hops) {
                (Some(hops), _) => hops + 1,
                (None, Some(hops)) => 150 + hops,
                (None, None) => 200,
            }
        };
        let signal = if rank == 1 {
            n.snr.unwrap_or(f32::MIN)
        } else {
            0.0
        };
        (rank, Reverse((signal * 100.0) as i64))
    };
    // External first, then the fullest battery, the unknown last.
    let power = |n: &Node| match n.battery_level {
        Some(level) if level > 100 => (0, 0),
        Some(level) => (1, 100 - level),
        None => (2, 0),
    };
    let hardware = |n: &Node| n.hw_model.clone().unwrap_or_default().to_lowercase();
    match column {
        Column::Name => name(a).cmp(&name(b)),
        Column::Heard => b.last_heard.cmp(&a.last_heard),
        Column::Reach => reach(a).cmp(&reach(b)),
        Column::Power => power(a).cmp(&power(b)),
        // On MeshCore, which tells no hardware, by what each node is,
        // and by name within each.
        Column::Hardware if meshcore => kind(a).cmp(&kind(b)).then_with(|| name(a).cmp(&name(b))),
        Column::Hardware => hardware(a).cmp(&hardware(b)),
    }
}

/// What a MeshCore node is, in the order the list sorts them: companions,
/// repeaters, rooms, sensors; any other after, and the unknown last.
fn kind(node: &Node) -> u8 {
    match node.role.as_deref() {
        Some("CHAT") => 0,
        Some("REPEATER") => 1,
        Some("ROOM") => 2,
        Some("SENSOR") => 3,
        None | Some("UNKNOWN") => 5,
        Some(_) => 4,
    }
}

/// Whether a node has nothing to sort by in a column: those go last both
/// ways.
fn unknown(column: Column, node: &Node, local: Option<u32>, meshcore: bool) -> bool {
    match column {
        Column::Name => false,
        Column::Heard => node.last_heard.is_none(),
        Column::Reach => {
            Some(node.num) != local
                && !node.via_mqtt
                && node.hops_away.is_none()
                && node.advert_hops.is_none()
        }
        Column::Power => node.battery_level.is_none(),
        Column::Hardware if meshcore => kind(node) == 5,
        Column::Hardware => node.hw_model.is_none(),
    }
}

/// The colour of a node's avatar, as Meshtastic's apps give it: its number's
/// lower three bytes as red, green and blue, under black or white letters by
/// how bright that is. The page keeps it within a lightness and chroma of its
/// own for each theme, where it can. A MeshCore contact, known on channels by
/// its name alone, is coloured by its whole name instead, the same either way:
/// not by its avatar's letters, which many share (call signs all begin alike).
pub fn avatar_style(live: Live, num: u32, name: &str) -> String {
    let [r, g, b] = avatar_rgb(live, num, name);
    let bright = (f64::from(r) * 0.299 + f64::from(g) * 0.587 + f64::from(b) * 0.114) / 255.0 > 0.5;
    format!(
        "--node-bg: {}; --node-fg: {}",
        avatar_color(live, num, name),
        if bright { "#000000" } else { "#ffffff" }
    )
}

/// The colour of a node's avatar, as [`avatar_style`] says, as `#rrggbb`.
pub fn avatar_color(live: Live, num: u32, name: &str) -> String {
    let [r, g, b] = avatar_rgb(live, num, name);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn avatar_rgb(live: Live, num: u32, name: &str) -> [u8; 3] {
    // A radio does not change its kind: nothing to follow.
    let seed = if untrack(|| is_meshtastic(live)) {
        num
    } else {
        // FNV-1a: the same name, the same colour, everywhere.
        name.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        })
    };
    let [_, r, g, b] = seed.to_be_bytes();
    [r, g, b]
}

/// How a node is reached, in words: its own radio, directly, through so many
/// hops, or through MQTT; a MeshCore contact with no route, as having none,
/// and how far its latest advert came from, if one was heard; none when it
/// is not known.
pub fn reach_words(i18n: I18nContext<Locale>, node: &Node, local: bool) -> Option<String> {
    if local {
        return Some(t_string!(i18n, map_local).to_owned());
    }
    if node.via_mqtt {
        return Some("MQTT".to_owned());
    }
    let Some(hops) = node.hops_away else {
        let meshcore = use_context::<Live>().is_some_and(|live| !is_meshtastic(live));
        return meshcore.then(|| match node.advert_hops {
            Some(0) => t_string!(i18n, nodes_advert_direct).to_owned(),
            Some(1) => t_string!(i18n, nodes_advert_hop).to_owned(),
            Some(hops) => t_string!(i18n, nodes_advert_hops).replace("{n}", &hops.to_string()),
            None => t_string!(i18n, nodes_no_route).to_owned(),
        });
    };
    Some(match hops {
        0 => t_string!(i18n, map_direct).to_owned(),
        1 => t_string!(i18n, map_one_hop).to_owned(),
        hops => t_string!(i18n, map_hops).replace("{n}", &hops.to_string()),
    })
}

/// The colour of a node's pin, as the map draws it: the radio's own, or by
/// how far it is (those through MQTT as the farthest).
pub fn pin(node: &Node, local: bool) -> &'static str {
    if local {
        return "--mc-pin-local";
    }
    match distance(node) {
        "direct" => "--mc-pin-direct",
        "near" => "--mc-pin-near",
        "mid" => "--mc-pin-mid",
        _ => "--mc-pin-far",
    }
}

/// How far a node is, by the classes the map's legend has.
fn distance(node: &Node) -> &'static str {
    if node.via_mqtt {
        return "mqtt";
    }
    // With no route, as far as its adverts come from.
    match node.hops_away.or(node.advert_hops) {
        Some(0) => "direct",
        Some(1..=2) => "near",
        Some(3..=4) => "mid",
        _ => "far",
    }
}

#[component]
fn NodeList() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let filter = RwSignal::new(String::new());
    // By a column, the right way up or not; or, with none, favourites first
    // and then the most recently heard. Kept in the preferences, so that it
    // is the same after a reload and in every browser.
    let sort = Memo::new(move |_| {
        live.preferences
            .with(|p| p.nodes_sort.map(|s| (s.column, !s.reversed)))
            .filter(|(column, _)| *column != Column::Power || is_meshtastic(live))
    });

    // The nodes shown, by their numbers, in their order: only that, so that
    // what follows moves rows rather than drawing them again.
    let listing = Memo::new(move |_| {
        let needle = filter.get().to_lowercase();
        let filters = filters(live);
        let now = live.now.get();
        let local = live
            .status
            .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num));
        let (mut ignored, mut total, mut filtered) = (0, 0, 0);
        // What the radio hears, not the radio: its own node has its own page.
        let mut nodes: Vec<Node> = live.nodes.with(|nodes| {
            nodes
                .values()
                .filter(|node| Some(node.num) != local)
                .filter(|node| needle.is_empty() || matches(node, &needle))
                // The ignored not even counted, but as found; then those
                // the filters leave out, counted, to say so.
                .filter(|node| {
                    let away = filters.ignores(node);
                    ignored += usize::from(away);
                    !away
                })
                .filter(|node| {
                    total += 1;
                    let lets = filters.lets(node, now);
                    filtered += usize::from(!lets);
                    lets
                })
                .cloned()
                .collect()
        });
        match sort.get() {
            Some((column, upright)) => {
                let meshcore = !is_meshtastic(live);
                nodes.sort_by(|a, b| {
                    let by = order(column, a, b, local, meshcore);
                    unknown(column, a, local, meshcore)
                        .cmp(&unknown(column, b, local, meshcore))
                        .then(if upright { by } else { by.reverse() })
                        .then(a.num.cmp(&b.num))
                })
            }
            None => nodes.sort_by(|a, b| {
                b.favorite
                    .cmp(&a.favorite)
                    .then(b.last_heard.cmp(&a.last_heard))
                    .then(a.num.cmp(&b.num))
            }),
        }
        Listing {
            nums: nodes.into_iter().map(|node| node.num).collect(),
            total,
            filtered,
            ignored,
        }
    });
    let shown = Memo::new(move |_| listing.with(|l| l.nums.clone()));
    // How many are drawn: a page at first, and another as the end of the
    // list comes into view; a page again as what is shown changes.
    let limit = RwSignal::new(PAGE);
    let chosen = Memo::new(move |_| filters(live));
    Effect::new(move |_| {
        filter.track();
        sort.track();
        chosen.track();
        live.selected.track();
        limit.set(PAGE);
    });
    let searching = move || !filter.with(String::is_empty);
    // What the filters leave out of those searched for, or of all when none
    // is left: said under the list, with what brings them back.
    let filtered_out = move || {
        listing
            .with(|l| (l.nums.is_empty() || searching()).then_some(l.filtered))
            .filter(|n| *n > 0)
    };
    // And the ignored found by a search, which are not even counted else.
    let ignored_found = move || {
        listing
            .with(|l| searching().then_some(l.ignored))
            .filter(|n| *n > 0)
    };
    let drawn = move || shown.with(|all| all.iter().take(limit.get()).copied().collect::<Vec<_>>());
    let more = move || shown.with(Vec::len) > limit.get();
    // A heading that sorts by its column: its most useful way, then the
    // other, then as by default.
    let header = move |column: Column, label: AnyView| {
        let next = move || {
            let mut preferences = live.preferences.get_untracked();
            preferences.nodes_sort = match sort.get_untracked() {
                Some((c, true)) if c == column => Some(NodesSort {
                    column,
                    reversed: true,
                }),
                Some((c, false)) if c == column => None,
                _ => Some(NodesSort {
                    column,
                    reversed: false,
                }),
            };
            live.prefer(preferences);
        };
        let arrow = move || match sort.get() {
            Some((c, true)) if c == column => Some(SORTED),
            Some((c, false)) if c == column => Some(SORTED_BACK),
            _ => None,
        };
        view! {
            <th aria-sort=move || match sort.get() {
                Some((c, true)) if c == column => "ascending",
                Some((c, false)) if c == column => "descending",
                _ => "none",
            }>
                <button type="button" class="sort" class:on=move || arrow().is_some() on:click=move |_| next()>
                    {label}
                    <span class="arrow" inner_html=move || arrow().unwrap_or_default()></span>
                </button>
            </th>
        }
    };

    view! {
        <section class="node-list">
            <div class="node-tools">
                <div class="node-search">
                    <input
                        type="search"
                        // How many the filter chosen shows, said where it
                        // takes no room: while nothing is typed, as then the
                        // list is all of them; of how many, while filtered.
                        placeholder=move || {
                            listing.with(|l| match (l.nums.len(), l.filtered) {
                                (1, 0) => t_string!(i18n, nodes_search_one).to_owned(),
                                (n, 0) => t_string!(i18n, nodes_search).replace("{n}", &n.to_string()),
                                (n, _) => t_string!(i18n, nodes_search_of)
                                    .replace("{n}", &n.to_string())
                                    .replace("{total}", &l.total.to_string()),
                            })
                        }
                        prop:value=move || filter.get()
                        on:input=move |ev| filter.set(event_target_value(&ev))
                    />
                    <FiltersButton sort listing />
                </div>
                <FilterChips />
            </div>
            // Many of them removed at once, of those shown, from the heading.
            <crate::sweep::Sweep open=live.sweeping shown />
            <table class="nodes-table">
                <thead>
                    <tr>
                        {header(Column::Name, t!(i18n, nodes_name).into_any())}
                        {header(Column::Heard, t!(i18n, nodes_heard).into_any())}
                        {header(Column::Reach, t!(i18n, nodes_reach).into_any())}
                        {move || is_meshtastic(live).then(|| header(Column::Power, t!(i18n, nodes_battery).into_any()))}
                        // On MeshCore, which tells no hardware, what each node is.
                        {header(Column::Hardware, (move || if is_meshtastic(live) { t_string!(i18n, nodes_hardware) } else { t_string!(i18n, nodes_type) }).into_any())}
                        <th></th>
                    </tr>
                </thead>
                <tbody>
                    <For each=drawn key=|num| *num let:num>
                        <NodeRow num now=live.now />
                    </For>
                    {move || more().then(|| view! { <MoreRows limit total=Signal::derive(move || shown.with(Vec::len)) /> })}
                </tbody>
            </table>
            {move || filtered_out().map(|n| view! {
                <p class="nodes-hidden">
                    <span>{t_string!(i18n, nodes_filtered_out).replace("{n}", &n.to_string())}</span>
                    <button
                        type="button"
                        class="link"
                        on:click=move |_| change_filters(live, |c| *c = NodesFilter::default())
                    >
                        {t!(i18n, nodes_filters_clear)}
                    </button>
                </p>
            })}
            {move || ignored_found().map(|n| view! {
                <p class="nodes-hidden">
                    <span>{t_string!(i18n, nodes_ignored_found).replace("{n}", &n.to_string())}</span>
                    <button
                        type="button"
                        class="link"
                        on:click=move |_| change_filters(live, |c| c.ignored = true)
                    >
                        {t!(i18n, nodes_filter_ignored)}
                    </button>
                </p>
            })}
        </section>
    }
}

fn matches(node: &Node, needle: &str) -> bool {
    [
        node.long_name.as_deref(),
        node.short_name.as_deref(),
        Some(&node.id),
    ]
    .into_iter()
    .flatten()
    .any(|text| text.to_lowercase().contains(needle))
}

/// How the list is shown, in one place beside the search: its filters, in
/// a panel under a button, the chips under the search saying which; and,
/// while the list is too narrow for headings to sort it by, its order too,
/// in a sheet from the foot of the screen, its icon then in the accent
/// while the filters are other than by default.
#[component]
fn FiltersButton(sort: Memo<Option<(Column, bool)>>, listing: Memo<Listing>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let open = RwSignal::new(false);
    // A sheet, with the order, while the list has no headings: as wide as
    // the CSS takes them away at.
    let sheet = RwSignal::new(false);
    let button = NodeRef::<leptos::html::Button>::new();
    let closing = window_event_listener(leptos::ev::click, move |_| {
        if !sheet.get_untracked() {
            open.set(false);
        }
    });
    let escaping = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && open.get_untracked() {
            open.set(false);
        }
    });
    on_cleanup(move || {
        closing.remove();
        escaping.remove();
    });
    let label = move || t_string!(i18n, nodes_filters);
    let count = move || {
        listing.with(|l| {
            t_string!(i18n, nodes_count_of)
                .replace("{n}", &l.nums.len().to_string())
                .replace("{total}", &l.total.to_string())
        })
    };
    let reset = move || {
        change_filters(live, |chosen| *chosen = NodesFilter::default());
    };
    view! {
        <span class="filters">
            <button
                type="button"
                class="filters-button"
                class:on=move || open.get()
                class:marked=move || filters(live).marked()
                aria-haspopup="dialog"
                aria-expanded=move || open.get().to_string()
                aria-label=label
                title=label
                node_ref=button
                on:click=move |ev| {
                    ev.stop_propagation();
                    let narrow = button
                        .get_untracked()
                        .and_then(|b| b.closest(".node-list").ok().flatten())
                        .and_then(|list| list.dyn_into::<web_sys::HtmlElement>().ok())
                        .is_some_and(|list| list.offset_width() <= NARROW);
                    sheet.set(narrow);
                    open.update(|o| *o = !*o);
                }
            >
                <span class="icon" inner_html=FILTER></span>
                <span class="label">{label}</span>
            </button>
            <Show when=move || open.get() && !sheet.get()>
                <div class="filters-panel" role="dialog" on:click=|ev| ev.stop_propagation()>
                    <FilterSections />
                    <div class="filters-foot">
                        <button type="button" class="link" on:click=move |_| reset()>
                            {t!(i18n, nodes_filters_reset)}
                        </button>
                        <span>{count}</span>
                    </div>
                </div>
            </Show>
            <Show when=move || open.get() && sheet.get()>
                <Portal>
                    <div class="sheet-back" on:click=move |_| open.set(false)>
                        <div class="filters-sheet" role="dialog" on:click=|ev| ev.stop_propagation()>
                            <div class="filters-head">
                                <h2>{t!(i18n, nodes_sort_filter)}</h2>
                                <button
                                    type="button"
                                    class="link"
                                    on:click=move |_| {
                                        reset();
                                        let mut preferences = live.preferences.get_untracked();
                                        preferences.nodes_sort = None;
                                        live.prefer(preferences);
                                    }
                                >
                                    {t!(i18n, nodes_filters_reset)}
                                </button>
                            </div>
                            <div class="filters-body">
                                <SortSection sort />
                                <FilterSections />
                            </div>
                            <button type="button" class="filters-done" on:click=move |_| open.set(false)>
                                {move || match listing.with(|l| l.nums.len()) {
                                    1 => t_string!(i18n, nodes_show_one).to_owned(),
                                    n => t_string!(i18n, nodes_show).replace("{n}", &n.to_string()),
                                }}
                            </button>
                        </div>
                    </div>
                </Portal>
            </Show>
        </span>
    }
}

/// How wide the list is, at most, while it has no headings, as the CSS
/// takes them away: its order then goes with its filters.
const NARROW: i32 = 860;

/// A switch of the filters' panel, a pill to press: lit while what it
/// names is shown.
fn toggle(
    on: impl Fn() -> bool + Send + Sync + Copy + 'static,
    flip: impl Fn() + Send + Sync + 'static,
    label: impl Fn() -> String + Send + Sync + 'static,
) -> impl IntoView {
    view! {
        <button
            type="button"
            class="toggle"
            class:on=on
            aria-pressed=move || on().to_string()
            on:click=move |_| flip()
        >
            {label}
        </button>
    }
}

/// The list's filters, the same on both meshes, each with what its mesh
/// can tell: how they are reached, how lately heard, their kinds, and
/// what else is hidden or shown. All the last ones are off by default.
#[component]
fn FilterSections() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let meshtastic = Memo::new(move |_| is_meshtastic(live));
    let chosen = move || filters(live).chosen;
    let reaches = move || {
        let offered: &[Option<NodesReach>] = if meshtastic.get() {
            &[
                None,
                Some(NodesReach::Direct),
                Some(NodesReach::Mesh),
                Some(NodesReach::Mqtt),
            ]
        } else {
            &[
                None,
                Some(NodesReach::Direct),
                Some(NodesReach::Mesh),
                Some(NodesReach::Unrouted),
            ]
        };
        let choices = offered
            .iter()
            .copied()
            .map(|reach| {
                (
                    Signal::derive(move || chosen().reach == reach),
                    Box::new(move || change_filters(live, |c| c.reach = reach))
                        as Box<dyn Fn() + Send + Sync>,
                    Signal::derive(move || reach_choice_words(i18n, meshtastic.get(), reach)),
                )
            })
            .collect::<Vec<_>>();
        crate::preferences::pills(choices)
    };
    let windows = move || {
        let offered: &[u32] = if meshtastic.get() {
            &ACTIVE_MESHTASTIC
        } else {
            &ACTIVE_MESHCORE
        };
        let choices = offered
            .iter()
            .copied()
            .map(Some)
            .chain([None])
            .map(|window| {
                (
                    Signal::derive(move || chosen().active == window),
                    Box::new(move || change_filters(live, |c| c.active = window))
                        as Box<dyn Fn() + Send + Sync>,
                    Signal::derive(move || window_words(i18n, window)),
                )
            })
            .collect::<Vec<_>>();
        crate::preferences::pills(choices)
    };
    // Lit while those it names are shown, as is each kind by default.
    let shown = move |bit: u8, label: fn(I18nContext<Locale>, bool, u8) -> String| {
        toggle(
            move || chosen().hidden & bit == 0,
            move || change_filters(live, |c| c.hidden ^= bit),
            move || label(i18n, meshtastic.get(), bit),
        )
    };
    // Lit while those it names are away: off, as all of the last ones are
    // by default.
    let hiding = move |bit: u8, label: fn(I18nContext<Locale>, bool) -> String| {
        toggle(
            move || chosen().hidden & bit != 0,
            move || change_filters(live, |c| c.hidden ^= bit),
            move || label(i18n, meshtastic.get()),
        )
    };
    view! {
        <div class="filters-section">
            <h3>{t!(i18n, nodes_reach)}</h3>
            {reaches}
        </div>
        <div class="filters-section">
            <h3>{t!(i18n, nodes_filter_active)}</h3>
            {windows}
        </div>
        <div class="filters-section">
            <h3>{t!(i18n, nodes_type)}</h3>
            <div class="toggles">
                {move || kinds(!meshtastic.get()).iter().map(|bit| shown(*bit, kind_words)).collect_view()}
            </div>
        </div>
        <div class="filters-section">
            <h3>{t!(i18n, nodes_filter_more)}</h3>
            <div class="toggles">
                {hiding(HIDE_KEPT, |i18n, _| t_string!(i18n, nodes_only_radio).to_owned())}
                {move || meshtastic.get().then(|| hiding(HIDE_UNKNOWN, |i18n, _| t_string!(i18n, nodes_hide_unknown).to_owned()))}
                {toggle(
                    move || chosen().ignored,
                    move || change_filters(live, |c| c.ignored = !c.ignored),
                    move || t_string!(i18n, nodes_filter_ignored).to_owned(),
                )}
            </div>
        </div>
    }
}

/// How the list is sorted, while it has no headings to sort it by: the
/// order by default, then each column, the one in use with its way; again,
/// the other way.
#[component]
fn SortSection(sort: Memo<Option<(Column, bool)>>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let choose = move |column: Option<Column>| {
        let mut preferences = live.preferences.get_untracked();
        preferences.nodes_sort = column.map(|column| NodesSort {
            column,
            reversed: matches!(sort.get_untracked(), Some((c, true)) if c == column),
        });
        live.prefer(preferences);
    };
    let item = move |column: Option<Column>, label: Signal<String>| {
        let on = move || match (sort.get(), column) {
            (None, None) => true,
            (Some((c, _)), Some(column)) => c == column,
            _ => false,
        };
        // Each column's arrow there, unseen but for the one in use, so that
        // choosing one makes it no wider and its line stays as it was.
        let arrow = move || match sort.get() {
            Some((c, false)) if Some(c) == column => SORTED_BACK,
            _ => SORTED,
        };
        view! {
            <button
                type="button"
                class="toggle"
                class:on=on
                aria-pressed=move || on().to_string()
                on:click=move |_| choose(column)
            >
                {move || label.get()}
                {column.is_some().then(|| view! { <span class="arrow" inner_html=arrow></span> })}
            </button>
        }
    };
    let columns = move || {
        let meshtastic = is_meshtastic(live);
        [
            (None, t_string!(i18n, nodes_sort_default)),
            (Some(Column::Name), t_string!(i18n, nodes_name)),
            (Some(Column::Heard), t_string!(i18n, nodes_heard)),
            (Some(Column::Reach), t_string!(i18n, nodes_reach)),
            (Some(Column::Power), t_string!(i18n, nodes_battery)),
            (
                Some(Column::Hardware),
                if meshtastic {
                    t_string!(i18n, nodes_hardware)
                } else {
                    t_string!(i18n, nodes_type)
                },
            ),
        ]
        .into_iter()
        .filter(|(column, _)| *column != Some(Column::Power) || meshtastic)
        .map(|(column, label)| item(column, Signal::stored(label.to_owned())))
        .collect_view()
    };
    view! {
        <div class="filters-section">
            <h3>{t!(i18n, nodes_sort)} <span>{t!(i18n, nodes_sort_flip)}</span></h3>
            <div class="toggles">{columns}</div>
        </div>
    }
}

/// What the list's filters leave out, under the search while it leaves
/// anything out: each part of the panel other than by default, as a chip
/// that puts it back: all of them at once, from the panel.
#[component]
fn FilterChips() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let chosen = move || filters(live).chosen;
    let chip = move |label: String, clear: fn(&mut NodesFilter)| {
        view! {
            <span class="filter-chip">
                {label}
                <button
                    type="button"
                    aria-label=move || t_string!(i18n, nodes_filter_remove)
                    title=move || t_string!(i18n, nodes_filter_remove)
                    inner_html=CROSS
                    on:click=move |_| change_filters(live, clear)
                ></button>
            </span>
        }
    };
    move || {
        let c = chosen();
        if c == NodesFilter::default() {
            return None;
        }
        let meshtastic = is_meshtastic(live);
        let mut chips = Vec::new();
        if c.reach.is_some() {
            chips.push(
                chip(reach_choice_words(i18n, meshtastic, c.reach), |c| {
                    c.reach = None
                })
                .into_any(),
            );
        }
        if c.active.is_some() {
            let label = format!(
                "{}: {}",
                t_string!(i18n, nodes_filter_active),
                window_words(i18n, c.active)
            );
            chips.push(chip(label, |c| c.active = None).into_any());
        }
        if c.hidden & KINDS_ALL != 0 {
            let kinds = kinds(!meshtastic)
                .iter()
                .filter(|bit| c.hidden & **bit == 0)
                .map(|bit| kind_words(i18n, meshtastic, *bit))
                .collect::<Vec<_>>();
            let label = if kinds.is_empty() {
                format!("{}: —", t_string!(i18n, nodes_type))
            } else {
                kinds.join(" · ")
            };
            chips.push(chip(label, |c| c.hidden &= !KINDS_ALL).into_any());
        }
        // The last ones, each as its switch says.
        if c.hidden & HIDE_KEPT != 0 {
            let label = t_string!(i18n, nodes_only_radio).to_owned();
            chips.push(chip(label, |c| c.hidden &= !HIDE_KEPT).into_any());
        }
        if meshtastic && c.hidden & HIDE_UNKNOWN != 0 {
            let label = t_string!(i18n, nodes_hide_unknown).to_owned();
            chips.push(chip(label, |c| c.hidden &= !HIDE_UNKNOWN).into_any());
        }
        if c.ignored {
            let label = t_string!(i18n, nodes_filter_ignored).to_owned();
            chips.push(chip(label, |c| c.ignored = false).into_any());
        }
        Some(view! {
            <div class="filter-chips">
                {chips}
            </div>
        })
    }
}

/// How nodes are reached, in words: all of them for none.
fn reach_choice_words(
    i18n: I18nContext<Locale>,
    meshtastic: bool,
    reach: Option<NodesReach>,
) -> String {
    match reach {
        None => t_string!(i18n, nodes_all).to_owned(),
        Some(NodesReach::Direct) => t_string!(i18n, nodes_direct).to_owned(),
        Some(NodesReach::Mesh) if meshtastic => t_string!(i18n, nodes_mesh).to_owned(),
        Some(NodesReach::Mesh) => t_string!(i18n, nodes_via_repeaters).to_owned(),
        Some(NodesReach::Unrouted) => t_string!(i18n, nodes_no_route).to_owned(),
        Some(NodesReach::Mqtt) => "MQTT".to_owned(),
    }
}

/// How lately nodes were heard, in short: all of them for none.
fn window_words(i18n: I18nContext<Locale>, window: Option<u32>) -> String {
    match window {
        None => t_string!(i18n, nodes_all).to_owned(),
        Some(seconds) if seconds < 86_400 * 2 => format!("{} h", seconds / 3_600),
        Some(seconds) => format!("{} d", seconds / 86_400),
    }
}

/// A kind of node, as the filters group them, in words.
fn kind_words(i18n: I18nContext<Locale>, meshtastic: bool, bit: u8) -> String {
    match (meshtastic, bit) {
        (true, 1) => t_string!(i18n, nodes_kind_clients),
        (true, 2) => t_string!(i18n, nodes_kind_routers),
        (true, _) => t_string!(i18n, nodes_kind_trackers),
        (false, 1) => t_string!(i18n, nodes_kind_companions),
        (false, 2) => t_string!(i18n, nodes_kind_repeaters),
        (false, 4) => t_string!(i18n, nodes_kind_rooms),
        (false, _) => t_string!(i18n, nodes_kind_sensors),
    }
    .to_owned()
}

const FILTER: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/filter.svg");
const CROSS: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/x.svg");

const SORTED: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/chevron-down.svg");
const SORTED_BACK: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/chevron-up.svg");
const MESSAGE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/message.svg");
pub const STAR: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/star.svg");
pub const IGNORED: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/ban.svg");
pub const RADIO_MUTED: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/volume-off.svg");
pub const MESSAGE_OFF: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/message-off.svg");
pub const PIN: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/map-pin.svg");
pub const DATABASE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/database.svg");
pub const PLUG: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/plug.svg");
pub const BATTERY: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/battery-2.svg");

/// What a node being ignored means, as the selected radio does it: a
/// Meshtastic radio drops what it sends; with any other, meshctl leaves its
/// messages out.
pub fn ignored_words(live: Live, i18n: I18nContext<Locale>) -> &'static str {
    if is_meshtastic(live) {
        t_string!(i18n, node_ignored)
    } else {
        t_string!(i18n, node_ignored_meshctl)
    }
}

/// How many rows of nodes are drawn at a time.
const PAGE: usize = 100;

/// The end of the rows drawn, while there are more: as it comes into view,
/// or near, another page is drawn.
#[component]
fn MoreRows(limit: RwSignal<usize>, total: Signal<usize>) -> impl IntoView {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    let i18n = use_i18n();
    let end = NodeRef::<leptos::html::Td>::new();
    let watch =
        StoredValue::new_local(None::<(web_sys::IntersectionObserver, Closure<dyn FnMut()>)>);
    Effect::new(move |_| {
        let Some(element) = end.get() else { return };
        if watch.with_value(Option::is_some) {
            return;
        }
        let seen = element.clone();
        let call = Closure::<dyn FnMut()>::new(move || {
            let near = web_sys::window()
                .and_then(|w| w.inner_height().ok())
                .and_then(|h| h.as_f64())
                .is_some_and(|height| seen.get_bounding_client_rect().top() < height + 600.0);
            if near {
                limit.update(|l| *l += PAGE);
            }
        });
        let options = web_sys::IntersectionObserverInit::new();
        options.set_root_margin("600px");
        if let Ok(observer) =
            web_sys::IntersectionObserver::new_with_options(call.as_ref().unchecked_ref(), &options)
        {
            observer.observe(&element);
            watch.set_value(Some((observer, call)));
        }
    });
    on_cleanup(move || {
        watch.update_value(|w| {
            if let Some((observer, _)) = w.take() {
                observer.disconnect();
            }
        });
    });
    view! {
        <tr class="more-rows">
            <td colspan="6" node_ref=end>
                {move || {
                    t_string!(i18n, nodes_more)
                        .replace("{shown}", &limit.get().min(total.get()).to_string())
                        .replace("{total}", &total.get().to_string())
                }}
            </td>
        </tr>
    }
}

/// A node's row, by its number: drawn again only as that node changes.
#[component]
fn NodeRow(num: u32, now: RwSignal<u32>) -> impl IntoView {
    let live = expect_context::<Live>();
    let node = Memo::new(move |_| live.nodes.with(|nodes| nodes.get(&num).cloned()));
    move || node.get().map(|node| view! { <NodeLine node now /> })
}

#[component]
fn NodeLine(node: Node, now: RwSignal<u32>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let num = node.num;
    let heard = node.last_heard;
    let name = node.long_name.clone().unwrap_or_else(|| node.id.clone());
    // MeshCore nodes have no short name: their name's first letters.
    let short = node
        .short_name
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| crate::badge::initials(&name));
    // The radio's own node, as on the map.
    let local = live
        .status
        .with_untracked(|s| s.as_ref()?.local.as_ref().map(|l| l.num))
        == Some(num);
    let class = if crate::badge::is_emoji(&short) {
        "node-avatar emoji"
    } else {
        "node-avatar"
    };
    let avatar_style = avatar_style(live, num, &name);
    // Heard through others, the SNR is the last relay's, not this node's.
    let reach = {
        let node = node.clone();
        move || {
            let words = reach_words(i18n, &node, local).unwrap_or_default();
            match node.snr {
                Some(snr) if !local && !node.via_mqtt && node.hops_away == Some(0) => {
                    format!("{words} · {snr:.1} dB")
                }
                _ => words,
            }
        }
    };
    let power = node.battery_level.map(|level| {
        if level > 100 {
            view! {
                <span class="power external" title=move || t_string!(i18n, power_external)>
                    <span class="icon" inner_html=PLUG></span>
                    {t!(i18n, power_external)}
                </span>
            }
            .into_any()
        } else {
            view! {
                <span class="power" class:low=level < 20>
                    <span class="icon" inner_html=BATTERY></span>
                    {format!("{level} %")}
                </span>
            }
            .into_any()
        }
    });
    let role = node.role.clone();
    // MeshCore's kinds by their name alone: its codes (CHAT…) are the
    // firmware's own, never shown to anyone.
    let meshcore = untrack(|| !is_meshtastic(live));
    let favorite = node.favorite;
    let ignored = node.ignored;
    // One ignored is silent by itself: that mark says it.
    let radio_muted = node.muted && !node.ignored;
    let placed = node.position.is_some();
    let unmessagable = node.unmessagable;
    // Not in the radio's list, as it said when last read in full: meshctl
    // alone keeps it.
    let kept = node.on_radio == Some(false);
    // Such a node is added to the radio from its row too, on Meshtastic as
    // long as who it is is known.
    let keepable = kept && (node.long_name.is_some() || untrack(|| !is_meshtastic(live)));
    let keeping = RwSignal::new(false);
    let keep = move |ev: leptos::ev::MouseEvent| {
        ev.stop_propagation();
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        keeping.set(true);
        leptos::task::spawn_local(async move {
            let _ = crate::daemon::keep_contact(radio, num).await;
            let _ = keeping.try_set(false);
        });
    };
    let keep_label = move || t_string!(i18n, node_keep);

    view! {
        <tr class="node-row" on:click=move |_| live.open_node(num)>
            <td>
                <span class="who">
                    <span class=class style=avatar_style>{crate::badge::fit(&short)}</span>
                    <span class="names">
                        <span class="name">
                            <span class="text">{name}</span>
                            {favorite.then(|| view! { <span class="mark star" title=move || t_string!(i18n, node_favorite_mark) aria-label=move || t_string!(i18n, node_favorite_mark) inner_html=STAR></span> })}
                            {radio_muted.then(|| view! { <span class="mark" title=move || t_string!(i18n, node_muted) aria-label=move || t_string!(i18n, node_muted) inner_html=RADIO_MUTED></span> })}
                            {ignored.then(|| view! { <span class="mark ignored" title=move || ignored_words(live, i18n) aria-label=move || ignored_words(live, i18n) inner_html=IGNORED></span> })}
                            {unmessagable.then(|| view! { <span class="mark" title=move || t_string!(i18n, node_unmessagable) inner_html=MESSAGE_OFF></span> })}
                            {kept.then(|| view! { <span class="mark kept" title=move || t_string!(i18n, node_kept) aria-label=move || t_string!(i18n, node_kept) inner_html=DATABASE></span> })}
                            // Where it is, always the last, to find it in the
                            // same place: to the map, and not to its page as
                            // the rest of the row.
                            {placed
                                .then(|| {
                                    view! {
                                        <button
                                            type="button"
                                            class="mark to-map"
                                            title=move || t_string!(i18n, node_on_map)
                                            aria-label=move || t_string!(i18n, node_on_map)
                                            inner_html=PIN
                                            on:click=move |ev| {
                                                ev.stop_propagation();
                                                live.show_on_map(num);
                                            }
                                        ></button>
                                    }
                                })}
                        </span>
                        <span class="mono dim">{node.id.clone()}</span>
                    </span>
                </span>
            </td>
            <td class="heard dim">{move || heard.map(|t| ago(now.get(), t)).unwrap_or_default()}</td>
            <td class="reach">{reach}</td>
            // Read once: every row is drawn again for another radio.
            {untrack(|| is_meshtastic(live)).then(|| view! { <td class="power-cell">{power}</td> })}
            // On MeshCore, with no hardware, the role says what a node is at
            // a glance: kept in a narrow list too.
            <td class="hardware" class:kind=meshcore>
                <span class="names">
                    <span>{node.hw_model.as_deref().map(model)}</span>
                    <span class="dim small">
                        {move || role.as_deref().map(|r| if meshcore { crate::names::role_name(i18n.get_locale(), r) } else { crate::names::role(i18n.get_locale(), r) })}
                    </span>
                </span>
            </td>
            <td class="actions">
                {keepable
                    .then(|| {
                        view! {
                            <button
                                type="button"
                                class="icon-button keep"
                                disabled=move || keeping.get()
                                title=keep_label
                                aria-label=keep_label
                                on:click=keep
                                inner_html=crate::links::ANTENNA_PLUS
                            ></button>
                        }
                    })}
                // Written to only once the radio has it, as MeshCore sends only
                // to its contacts and Meshtastic seals it to the key it keeps;
                // and never a MeshCore repeater or sensor.
                {(!kept && untrack(|| live.talks(num)))
                    .then(|| {
                        view! {
                            <button
                                type="button"
                                class="icon-button"
                                title=move || t_string!(i18n, node_message)
                                aria-label=move || t_string!(i18n, node_message)
                                on:click=move |ev| {
                                    ev.stop_propagation();
                                    live.open_chat(Peer::Node { node: num });
                                }
                                inner_html=MESSAGE
                            ></button>
                        }
                    })}
            </td>
        </tr>
    }
}

/// A hardware model as people write it, from the protobufs' name for it:
/// `HELTEC_WIRELESS_TRACKER` is Heltec Wireless Tracker. Words with a digit,
/// and short ones, are left as they are: `RAK4631`, `NRF52`, `M1`, `DIY`.
pub fn model(raw: &str) -> String {
    raw.split('_')
        .filter(|word| !word.is_empty())
        .map(|word| {
            if word.len() <= 3 || word.chars().any(|c| c.is_ascii_digit()) {
                word.to_owned()
            } else {
                let mut chars = word.chars();
                chars.next().map_or_else(String::new, |first| {
                    first
                        .to_uppercase()
                        .chain(chars.flat_map(char::to_lowercase))
                        .collect()
                })
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What a node runs on: its battery's level, and its voltage when given;
/// `external` (in the interface's words) when it is plugged in, which the
/// firmware says with a level over 100.
pub fn power(level: Option<u32>, voltage: Option<f32>, external: &str) -> Option<String> {
    let level = level.map(|level| {
        if level > 100 {
            external.to_owned()
        } else {
            format!("{level} %")
        }
    });
    match (level, voltage) {
        (Some(level), Some(voltage)) => Some(format!("{level} · {voltage:.2} V")),
        (Some(level), None) => Some(level),
        (None, Some(voltage)) => Some(format!("{voltage:.2} V")),
        (None, None) => None,
    }
}

/// How far, in metres, a position sent with so many bits of precision may
/// be from where the node is: half the side of the cell it rounds to, as the
/// apps tell it. None when exact (32) or not sent (0).
pub fn precision_radius(bits: u32) -> Option<u32> {
    if !(1..32).contains(&bits) {
        return None;
    }
    // A degree of latitude is about 111 320 m; coordinates go by 1e-7 degrees.
    let side = f64::from(1_u32 << (32 - bits)) * 1e-7 * 111_320.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some((side / 2.0).round() as u32)
}

/// How far off a rounded position may be: in metres up to a kilometre, in
/// kilometres beyond.
pub fn radius(metres: u32) -> String {
    if metres < 1000 {
        format!("± {metres} m")
    } else {
        format!("± {:.1} km", f64::from(metres) / 1000.0)
    }
}

/// How long something has been awaited, five seconds at a time, as the
/// clock goes: in seconds, and past the minute in minutes and seconds, so
/// that it is seen going up to its timeout.
pub fn waited(now: u32, then: u32) -> String {
    let seconds = now.saturating_sub(then) / 5 * 5;
    if seconds < 60 {
        format!("{seconds} s")
    } else {
        format!("{} min {:02} s", seconds / 60, seconds % 60)
    }
}

/// The time, by the second, for what is awaited: so that it shows going five
/// seconds after it was asked, and every five after that, on the dot, and
/// not when the page's own clock, which goes at its own pace, ticks. None
/// for what is not awaited, which goes by the page's clock. It stops with
/// whatever made it.
pub fn awaiting_clock(awaited: bool) -> Option<RwSignal<u32>> {
    awaited.then(|| {
        let clock = RwSignal::new(crate::app::now());
        if let Ok(ticking) = set_interval_with_handle(
            move || clock.set(crate::app::now()),
            std::time::Duration::from_secs(1),
        ) {
            on_cleanup(move || ticking.clear());
        }
        clock
    })
}

/// How long ago, in the largest unit that fits. The units are the same in
/// every language the interface speaks.
pub fn ago(now: u32, then: u32) -> String {
    let seconds = now.saturating_sub(then);
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3_600 => format!("{} min", seconds / 60),
        3_600..86_400 => format!("{} h", seconds / 3_600),
        _ => format!("{} d", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::{model, waited};

    #[test]
    fn what_is_awaited_goes_five_seconds_at_a_time() {
        assert_eq!(waited(1004, 1000), "0 s");
        assert_eq!(waited(1007, 1000), "5 s");
        assert_eq!(waited(1059, 1000), "55 s");
        assert_eq!(waited(1060, 1000), "1 min 00 s");
        assert_eq!(waited(1088, 1000), "1 min 25 s");
        assert_eq!(waited(1120, 1000), "2 min 00 s");
    }

    #[test]
    fn models_read_as_people_write_them() {
        assert_eq!(model("HELTEC_WIRELESS_TRACKER"), "Heltec Wireless Tracker");
        assert_eq!(model("RAK4631"), "RAK4631");
        assert_eq!(model("NRF52_PROMICRO_DIY"), "NRF52 Promicro DIY");
        assert_eq!(model("THINKNODE_M1"), "Thinknode M1");
        assert_eq!(model("T_ECHO"), "T Echo");
    }

    #[test]
    fn a_radius_reads_in_the_unit_that_fits() {
        assert_eq!(super::radius(365), "± 365 m");
        assert_eq!(super::radius(2918), "± 2.9 km");
        assert_eq!(super::precision_radius(13), Some(2918));
        assert_eq!(super::precision_radius(32), None);
    }

    fn node(name: Option<&str>, role: Option<&str>, heard: Option<u32>) -> meshctl_api::Node {
        meshctl_api::Node {
            num: 2,
            id: "!00000002".into(),
            long_name: name.map(str::to_owned),
            short_name: None,
            hw_model: None,
            role: role.map(str::to_owned),
            public_key: None,
            licensed: false,
            unmessagable: false,
            position: None,
            last_heard: heard,
            snr: None,
            rssi: None,
            hops_away: None,
            doubtful_position: None,
            advert_hops: None,
            route: None,
            via_mqtt: false,
            favorite: false,
            ignored: false,
            muted: false,
            battery_level: None,
            voltage: None,
            channel_utilization: None,
            on_radio: None,
            status: None,
            status_at: None,
        }
    }

    #[test]
    fn the_filters_leave_out_what_they_say() {
        use super::*;
        let now = 100_000;
        let on = |chosen: NodesFilter| Filters {
            chosen,
            meshcore: false,
        };
        let none = on(NodesFilter::default());
        let mut named = node(Some("Pepe"), Some("CLIENT"), Some(now - 3 * 3_600));
        named.hops_away = Some(2);
        assert!(none.lets(&named, now));
        assert!(!none.marked());
        // Heard three hours ago: active for four hours, not for two.
        let active = |window| {
            on(NodesFilter {
                active: Some(window),
                ..Default::default()
            })
        };
        assert!(active(14_400).lets(&named, now));
        assert!(!active(7_200).lets(&named, now));
        assert!(!active(14_400).lets(&node(Some("Pepe"), None, None), now));
        // Two hops away: through the mesh, not directly; with no hops nor
        // MQTT known, neither.
        let reach = |reach| {
            on(NodesFilter {
                reach: Some(reach),
                ..Default::default()
            })
        };
        assert!(reach(NodesReach::Mesh).lets(&named, now));
        assert!(!reach(NodesReach::Direct).lets(&named, now));
        assert!(!reach(NodesReach::Mesh).lets(&node(Some("N"), None, None), now));
        // Kinds: a client away with the clients, a router not.
        let clients = on(NodesFilter {
            hidden: 1,
            ..Default::default()
        });
        assert!(!clients.lets(&named, now));
        assert!(clients.lets(&node(Some("R"), Some("ROUTER_LATE"), None), now));
        assert!(clients.lets(&node(Some("U"), None, None), now));
        // A base station is a client.
        assert!(!clients.lets(&node(Some("B"), Some("CLIENT_BASE"), None), now));
        // With no name, unknown, on Meshtastic.
        let unknown = on(NodesFilter {
            hidden: HIDE_UNKNOWN,
            ..Default::default()
        });
        assert!(unknown.lets(&named, now));
        assert!(!unknown.lets(&node(None, None, Some(now)), now));
        assert!(!unknown.lets(&node(Some(""), None, Some(now)), now));
        // Only meshctl keeps it.
        let kept_away = on(NodesFilter {
            hidden: HIDE_KEPT,
            ..Default::default()
        });
        let mut kept = named.clone();
        kept.on_radio = Some(false);
        assert!(!kept_away.lets(&kept, now));
        assert!(kept_away.lets(&named, now));
        // On MeshCore, its own kinds; and no name means nothing there.
        let repeaters = Filters {
            chosen: NodesFilter {
                hidden: 2 | HIDE_UNKNOWN,
                ..Default::default()
            },
            meshcore: true,
        };
        assert!(!repeaters.lets(&node(Some("R"), Some("REPEATER"), None), now));
        assert!(repeaters.lets(&node(Some("C"), Some("CHAT"), None), now));
        assert!(repeaters.lets(&node(None, None, None), now));
        // On MeshCore, with no route kept, unrouted, whatever its adverts
        // came through; with one, direct or through repeaters.
        let unrouted = Filters {
            chosen: NodesFilter {
                reach: Some(NodesReach::Unrouted),
                ..Default::default()
            },
            meshcore: true,
        };
        let mut advert = node(Some("A"), Some("CHAT"), None);
        advert.advert_hops = Some(0);
        assert!(unrouted.lets(&advert, now));
        let mut routed = advert.clone();
        routed.hops_away = Some(1);
        assert!(!unrouted.lets(&routed, now));
        // The ignored away, unless shown.
        let mut ignored = named.clone();
        ignored.ignored = true;
        assert!(none.ignores(&ignored));
        assert!(!none.ignores(&named));
        let shown = on(NodesFilter {
            ignored: true,
            ..Default::default()
        });
        assert!(!shown.ignores(&ignored));
        assert!(shown.marked());
    }
}
