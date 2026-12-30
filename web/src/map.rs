// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The map: the selected radio's nodes where they say they are. Leaflet draws
//! it, through the few calls `map.js` gives; what to draw, words and all, is
//! worked out here.

use crate::app::Live;
use crate::chat::title;
use crate::daemon;
use crate::i18n::{t, t_string, use_i18n};
use crate::mesh::{ago, model, power, radius};
use crate::traces::quality;
use crate::traces::{Traceroute, TracerouteId, TracerouteStatus};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{Hop, MapView, Node, Pace, Peer, PositionSource, RadioId, RadioKind};
use serde::Serialize;
use wasm_bindgen::prelude::*;

const CLOSE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/x.svg");
const ROUTE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/route.svg");

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = open)]
    fn map_open(
        element: &web_sys::HtmlElement,
        pick: &JsValue,
        act: &JsValue,
        moved: &JsValue,
        place: &JsValue,
    );
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = waypoints)]
    fn map_waypoints(json: &str);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = focusWaypoint)]
    fn map_focus_waypoint(id: u32);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = close)]
    fn map_close();
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = nodes)]
    fn map_nodes(json: &str);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = pickedFacts)]
    fn map_picked_facts(json: Option<String>);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = tracks)]
    fn map_tracks(json: &str);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = focus)]
    fn map_focus(num: u32);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = spot)]
    fn map_spot(lat: f64, lon: f64, icon: &str);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = route)]
    fn map_route(json: Option<String>);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = stay)]
    fn map_stay();
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = reset)]
    fn map_reset();
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = view)]
    fn map_view(json: Option<String>);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = resize)]
    fn map_resize();
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = mini)]
    fn map_mini(element: &web_sys::HtmlElement, json: &str);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = miniClose)]
    fn map_mini_close(element: &web_sys::HtmlElement);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = miniRoute)]
    fn map_mini_route(element: &web_sys::HtmlElement, json: &str);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = link)]
    fn map_link(json: Option<String>);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = clicks)]
    fn map_clicks(callback: &JsValue);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = coverages)]
    fn map_coverages(json: &str);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = area)]
    pub fn map_area(json: &str);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = vectorWorks)]
    fn map_vector_works() -> bool;
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = vectorFailed)]
    fn map_vector_failed() -> bool;
}

/// Follows whether this browser can draw vector maps: tried as the panel
/// starts, here, with no daemon in it, as each browser or device is told
/// apart; and as the maps find out later, one failing as it is drawn.
pub fn watch_vector(live: Live) {
    live.vector_failed
        .set(!map_vector_works() || map_vector_failed());
    // For as long as the page lives.
    std::mem::forget(window_event_listener_untyped(
        "meshctl-vector-failed",
        move |_| live.vector_failed.set(true),
    ));
}

/// Whether vector maps can be drawn here, tried now if they never were: a
/// failure is told to [`Live::vector_failed`] too.
pub fn vector_works() -> bool {
    map_vector_works()
}

/// A point of a route on a small map: where, its pin's colour, whether
/// repeaters that could not be placed came before it, and whether it is a
/// guess.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RoutePoint {
    pub lat: f64,
    pub lon: f64,
    pub pin: &'static str,
    pub gap: bool,
    /// Whether which node it is was guessed.
    pub guess: bool,
}

/// The way a message came, on a small map: its points joined in order. With
/// `open`, a click on it, or Enter, does what that says, as the map of a
/// place does; `label` says what.
#[component]
pub fn RouteMap(
    points: Signal<Vec<RoutePoint>>,
    #[prop(optional, into)] open: Option<Callback<()>>,
    #[prop(optional, into)] label: Option<Signal<String>>,
) -> impl IntoView {
    let element = NodeRef::<html::Div>::new();
    let drawn = StoredValue::new_local(None::<web_sys::HtmlElement>);
    Effect::new(move |_| {
        let Some(div) = element.get() else {
            return;
        };
        let div: web_sys::HtmlElement = div.into();
        let json = points.with(|points| {
            serde_json::to_string(&serde_json::json!({ "points": points })).unwrap_or_default()
        });
        map_mini_route(&div, &json);
        drawn.set_value(Some(div));
    });
    on_cleanup(move || {
        if let Some(div) = drawn.get_value() {
            map_mini_close(&div);
        }
    });
    let Some(open) = open else {
        return view! { <div class="route-map" node_ref=element></div> }.into_any();
    };
    let label = move || label.map(|l| l.get());
    view! {
        <div
            class="route-map openable"
            node_ref=element
            role="button"
            tabindex="0"
            title=label
            aria-label=label
            on:click=move |ev| {
                // OpenStreetMap's credit is a link of its own.
                let link = ev
                    .target()
                    .and_then(|t| wasm_bindgen::JsCast::dyn_into::<web_sys::Element>(t).ok())
                    .is_some_and(|t| t.closest("a").ok().flatten().is_some());
                if !link {
                    open.run(());
                }
            }
            on:keydown=move |ev| {
                if ev.key() == "Enter" || ev.key() == " " {
                    ev.prevent_default();
                    open.run(());
                }
            }
        ></div>
    }
    .into_any()
}

/// Where a small map shows a node, and in which colour; or a waypoint, by
/// its emoji.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Spot {
    lat: f64,
    lon: f64,
    radius: Option<u32>,
    pin: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    /// A node's track, when the map draws it: the small map takes it in.
    #[serde(skip_serializing_if = "Option::is_none")]
    track: Option<crate::tracks::Drawing>,
}

/// A node where it says it is, small, on its page: with the circle of how
/// far it may be from there, and its pin in the colour of how far it is,
/// as on the map. A click shows it there, picked.
#[component]
pub fn MiniMap(num: u32) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    // Its track, read as its page opens and again as it is heard: drawn
    // while the map draws it, and, when it moved, the button to.
    let track = RwSignal::new(None::<crate::tracks::Drawing>);
    let shown = Memo::new(move |_| crate::tracks::shown(live, num));
    let wanted = Memo::new(move |_| {
        let radio = live.selected.get()?;
        let window = crate::tracks::window(live);
        let (heard, name) = live.nodes.with(|nodes| {
            let node = nodes.get(&num)?;
            Some((
                node.last_heard,
                node.long_name.clone().unwrap_or_else(|| node.id.clone()),
            ))
        })?;
        Some((radio, window, heard, name))
    });
    Effect::new(move |_| {
        let Some((radio, window, _, name)) = wanted.get() else {
            track.set(None);
            return;
        };
        let color = crate::mesh::avatar_color(live, num, &name);
        spawn_local(async move {
            let read = crate::tracks::read(radio, num, window, color).await;
            // Still wanted as it was asked for.
            if wanted
                .try_get_untracked()
                .flatten()
                .is_some_and(|w| w.0 == radio)
            {
                track.try_set(read);
            }
        });
    });
    let spot = Memo::new(move |_| {
        let local = live
            .status
            .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num));
        live.nodes.with(|nodes| {
            let node = nodes.get(&num)?;
            let at = node.position?;
            Some(Spot {
                lat: at.latitude,
                lon: at.longitude,
                radius: at.radius,
                pin: crate::mesh::pin(node, local == Some(num)),
                icon: None,
                track: shown.get().then(|| track.get()).flatten(),
            })
        })
    });
    let element = NodeRef::<html::Div>::new();
    // The element drawn on, to let its map go with it.
    let drawn = StoredValue::new_local(None::<web_sys::HtmlElement>);
    Effect::new(move |_| {
        let (Some(div), Some(spot)) = (element.get(), spot.get()) else {
            return;
        };
        let div: web_sys::HtmlElement = div.into();
        if let Ok(json) = serde_json::to_string(&spot) {
            map_mini(&div, &json);
        }
        drawn.set_value(Some(div));
    });
    on_cleanup(move || {
        if let Some(div) = drawn.get_value() {
            map_mini_close(&div);
        }
    });
    let label = move || t_string!(i18n, node_on_map);
    // Offered when it moved, or drawn already, to stop it.
    let offered =
        move || shown.get() || track.with(|t| t.as_ref().is_some_and(|t| t.points.len() > 1));
    let track_label = move || {
        if shown.get() {
            t_string!(i18n, map_track_hide)
        } else {
            t_string!(i18n, map_track_show)
        }
    };
    view! {
        <div class="mini-map-box">
        <Show when=offered>
            <button
                type="button"
                class="icon-button mini-map-track"
                class:on=move || shown.get()
                aria-pressed=move || shown.get().to_string()
                title=track_label
                aria-label=track_label
                inner_html=ROUTE
                on:click=move |ev| {
                    ev.stop_propagation();
                    crate::tracks::flip(live, num);
                }
            ></button>
        </Show>
        <div
            class="mini-map"
            node_ref=element
            role="button"
            tabindex="0"
            title=label
            aria-label=label
            on:click=move |ev| {
                // OpenStreetMap's credit is a link of its own.
                let link = ev
                    .target()
                    .and_then(|t| wasm_bindgen::JsCast::dyn_into::<web_sys::Element>(t).ok())
                    .is_some_and(|t| t.closest("a").ok().flatten().is_some());
                if !link {
                    live.show_on_map(num);
                }
            }
            on:keydown=move |ev| {
                if ev.key() == "Enter" || ev.key() == " " {
                    ev.prevent_default();
                    live.show_on_map(num);
                }
            }
        ></div>
        </div>
    }
}

/// A place, small, still: where a position sent in a conversation says,
/// with the circle of how far off it may be, its pin in the colour given;
/// a waypoint's, its emoji on its pin instead. A click, or Enter, does what
/// `open` says.
#[component]
pub fn PlaceMap(
    lat: f64,
    lon: f64,
    radius: Option<u32>,
    pin: &'static str,
    #[prop(default = None)] icon: Option<String>,
    #[prop(into)] label: Signal<String>,
    #[prop(into)] open: Callback<()>,
) -> impl IntoView {
    let element = NodeRef::<html::Div>::new();
    let drawn = StoredValue::new_local(None::<web_sys::HtmlElement>);
    Effect::new(move |_| {
        let Some(div) = element.get() else {
            return;
        };
        let div: web_sys::HtmlElement = div.into();
        let spot = Spot {
            lat,
            lon,
            radius,
            pin,
            icon: icon.clone(),
            track: None,
        };
        if let Ok(json) = serde_json::to_string(&spot) {
            map_mini(&div, &json);
        }
        drawn.set_value(Some(div));
    });
    on_cleanup(move || {
        if let Some(div) = drawn.get_value() {
            map_mini_close(&div);
        }
    });
    view! {
        <div
            class="mini-map place-map"
            node_ref=element
            role="button"
            tabindex="0"
            title=label
            aria-label=label
            on:click=move |ev| {
                // OpenStreetMap's credit is a link of its own.
                let link = ev
                    .target()
                    .and_then(|t| wasm_bindgen::JsCast::dyn_into::<web_sys::Element>(t).ok())
                    .is_some_and(|t| t.closest("a").ok().flatten().is_some());
                if !link {
                    ev.stop_propagation();
                    open.run(());
                }
            }
            on:keydown=move |ev| {
                if ev.key() == "Enter" || ev.key() == " " {
                    ev.prevent_default();
                    open.run(());
                }
            }
        ></div>
    }
}

/// What the map is given to draw.
#[derive(Debug, Serialize)]
struct Drawing {
    labels: Labels,
    nodes: Vec<Marker>,
    /// Whether the nodes are all of the selected radio's, not some of them
    /// while they are read: only then is the map placed by them.
    ready: bool,
}

/// The words the map shows, in the interface's language.
#[derive(Debug, Serialize)]
struct Labels {
    page: String,
    chat: String,
    /// What the chat button says on a node nobody reads messages on.
    unmessagable: String,
    /// With `{n}` where the number of nodes goes.
    here: String,
    zoom: String,
    /// The button that takes in every node.
    all: String,
    /// The zoom's buttons.
    zoom_in: String,
    zoom_out: String,
    /// The route button, by what it does: named as [`Marker::route`] says.
    show: String,
    hide: String,
    trace: String,
    tracing: String,
    /// The button beside it, for a new trace of a node with a route.
    retrace: String,
}

/// A route as the map draws it.
#[derive(Debug, Serialize)]
struct RouteDrawing {
    /// The traceroute it is, which the map goes to the first time it is shown.
    id: TracerouteId,
    towards: Vec<Segment>,
    back: Vec<Segment>,
    /// Where the relays on the way are.
    relays: Vec<(f64, f64)>,
    /// Every node on it, both ways: the only ones the map shows while it is.
    nodes: Vec<u32>,
}

/// A stretch of a route between two nodes the map can place.
#[derive(Debug, Serialize)]
struct Segment {
    from: (f64, f64),
    to: (f64, f64),
    /// How well the last hop of it was heard, as [`quality`] says.
    quality: &'static str,
    /// Whether there are nodes between its ends that could not be placed.
    gap: bool,
}

/// The stretches of a route that can be drawn: between each pair of hops
/// whose nodes say where they are, across those that do not.
fn segments(hops: &[Hop], at: &impl Fn(u32) -> Option<(f64, f64)>) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut last: Option<(f64, f64)> = None;
    let mut gap = false;
    for hop in hops {
        match hop.node.and_then(at) {
            Some(here) => {
                if let Some(from) = last {
                    segments.push(Segment {
                        from,
                        to: here,
                        quality: if gap { "unknown" } else { quality(hop.snr) },
                        gap,
                    });
                }
                last = Some(here);
                gap = false;
            }
            None => gap = true,
        }
    }
    segments
}

/// What a route being picked is drawn as instead of a traceroute: none has
/// that id, and the view, taking in nothing at first, stays put as it grows.
const PICKING: TracerouteId = -1;

/// The stretches between the places of a route, each one or none: across
/// those that cannot be placed, as a gap.
fn placed_segments(places: &[Option<(f64, f64)>]) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut last: Option<(f64, f64)> = None;
    let mut gap = false;
    for place in places {
        match place {
            Some(here) => {
                if let Some(from) = last {
                    segments.push(Segment {
                        from,
                        to: *here,
                        quality: "unknown",
                        gap,
                    });
                }
                last = Some(*here);
                gap = false;
            }
            None => gap = true,
        }
    }
    segments
}

/// A node as the map draws it.
#[derive(Debug, Serialize)]
struct Marker {
    num: u32,
    id: String,
    name: String,
    short: String,
    /// When it was last heard, in seconds since the epoch: how long ago is
    /// written on the map, as it goes by.
    last_heard: Option<u32>,
    /// How it is heard, in a line: its signal when directly, its hops when
    /// through others, MQTT when over it.
    heard: String,
    lat: f64,
    lon: f64,
    /// What the map colours: on Meshtastic, how far it is, as [`kind`] says;
    /// on MeshCore, what it is, as [`meshcore_kind`] says.
    kind: &'static str,
    /// What it is there for, which the map marks with an icon, as [`role`]
    /// and [`meshcore_role`] say.
    role: Option<&'static str>,
    /// A MeshCore node heard directly, which the map rings: there, how far
    /// the others are matters little.
    direct: bool,
    selected: bool,
    /// For the node picked, what its route button does: `show`, `hide`,
    /// `trace` or `tracing`; none when routes cannot be traced.
    route: Option<&'static str>,
    /// Whether a new route can be traced beside the one it has: with its
    /// route to show or hide, not while it is traced.
    retrace: bool,
    /// Whether it can be written to: not a node the radio does not have, as
    /// MeshCore sends only to its contacts and Meshtastic seals it to the key
    /// it keeps with the node, nor a MeshCore repeater or sensor, which reads
    /// nothing written to it.
    writable: bool,
    /// Whether it tells that nobody reads what is sent to it: its chat is
    /// offered, as on its page, but not as the thing to do.
    unmessagable: bool,
}

/// Whether a node is on the route shown to another, as the map draws it:
/// one of its hops, there or back, or the radio's own, where it starts.
fn on_route(live: Live, target: u32, node: u32) -> bool {
    let local = live
        .status
        .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num));
    let Some(traceroute) = picked_trace(live, target).or_else(|| shown_traces(live, target).1)
    else {
        return false;
    };
    local == Some(node)
        || traceroute
            .towards
            .iter()
            .chain(&traceroute.back)
            .any(|hop| hop.node == Some(node))
}

/// What the picked node's popup tells that goes with the time.
#[derive(Debug, Serialize)]
struct PickedFacts {
    num: u32,
    facts: Vec<Fact>,
    /// While the radio keeps from tracing another route, how long still, for
    /// a route to trace: its buttons wait, filling up.
    paced: Option<Paced>,
}

/// How long the radio still keeps from tracing another route.
#[derive(Debug, Clone, Serialize)]
struct Paced {
    /// Said on hovering.
    text: String,
    /// In seconds: those left, and those between two.
    left: u32,
    interval: u32,
}

/// A route traced before to the node, picked to be shown rather than its
/// last, while it is that node's that is shown.
fn picked_trace(live: Live, node: u32) -> Option<Traceroute> {
    live.map_trace
        .get()
        .filter(|t| t.target == node && t.status == TracerouteStatus::Done)
}

/// The node's traceroutes the map cares for: the newest, and the newest that
/// was answered, which may be the same.
fn traces_of(live: Live, node: u32) -> (Option<Traceroute>, Option<Traceroute>) {
    live.traceroutes.with(|traces| {
        let mut theirs = traces.iter().filter(|t| t.target == node);
        let newest = theirs.next().cloned();
        let done = std::iter::once(newest.clone())
            .flatten()
            .chain(theirs.cloned())
            .find(|t| t.status == TracerouteStatus::Done);
        (newest, done)
    })
}

/// The node's traceroutes the map shows, as `traces_of` tells them: once its
/// route is traced again from the map, only the new one, none before it.
fn shown_traces(live: Live, node: u32) -> (Option<Traceroute>, Option<Traceroute>) {
    let (newest, done) = traces_of(live, node);
    match live.map_since.get().filter(|(n, _)| *n == node) {
        Some((_, since)) => {
            let newest = newest.filter(|t| t.id > since);
            let done = newest
                .clone()
                .filter(|t| t.status == TracerouteStatus::Done);
            (newest, done)
        }
        None => (newest, done),
    }
}

/// Whether the node's route is being traced: its newest traceroute waits for
/// its answer, or, with none yet, one asked for from the map is on its way.
fn tracing(live: Live, node: u32, newest: Option<&Traceroute>) -> bool {
    newest.map_or_else(
        || live.map_route.get() == Some(node) && live.sending_to_now(node),
        |t| t.status == TracerouteStatus::Pending,
    )
}

/// What a node is there for, when the map marks it with an icon: `router`
/// for those that carry the mesh (routers and repeaters, Meshtastic's and
/// MeshCore's), `base` for a client at a fixed base station.
pub fn role(role: Option<&str>) -> Option<&'static str> {
    match role? {
        "ROUTER" | "ROUTER_LATE" | "ROUTER_CLIENT" | "REPEATER" => Some("router"),
        "CLIENT_BASE" => Some("base"),
        _ => None,
    }
}

/// What a MeshCore node is, which the map colours: the radio itself, a
/// companion, a repeater, a room or a sensor; `far` for a kind not known.
pub fn meshcore_kind(local: Option<u32>, num: u32, role: Option<&str>) -> &'static str {
    if local == Some(num) {
        return "local";
    }
    match role {
        Some("CHAT") => "companion",
        Some("REPEATER") => "repeater",
        Some("ROOM") => "room",
        Some("SENSOR") => "sensor",
        _ => "far",
    }
}

/// The icon a MeshCore node is marked with: a repeater's as Meshtastic's
/// routers, a room's and a sensor's of their own; none for a companion.
pub fn meshcore_role(role: Option<&str>) -> Option<&'static str> {
    match role? {
        "REPEATER" => Some("router"),
        "ROOM" => Some("room"),
        "SENSOR" => Some("sensor"),
        _ => None,
    }
}

/// What kind of node it is to the radio: itself, heard directly, one or two
/// hops away, three or four, or further (or over MQTT, or nobody knows).
pub fn kind(local: Option<u32>, num: u32, hops: Option<u32>, via_mqtt: bool) -> &'static str {
    if local == Some(num) {
        "local"
    } else if via_mqtt {
        "far"
    } else {
        match hops {
            Some(0) => "direct",
            Some(1..=2) => "near",
            Some(3..=4) => "mid",
            _ => "far",
        }
    }
}

/// How the map draws a node: what it colours, the icon it marks it with,
/// and, on MeshCore, whether it rings it as heard directly.
fn looks(
    node: &Node,
    local: Option<u32>,
    meshcore: bool,
) -> (&'static str, Option<&'static str>, bool) {
    // With no route, as far as its adverts come from.
    let hops = node.hops_away.or(node.advert_hops);
    if meshcore {
        (
            meshcore_kind(local, node.num, node.role.as_deref()),
            meshcore_role(node.role.as_deref()),
            local != Some(node.num) && !node.via_mqtt && hops == Some(0),
        )
    } else {
        (
            kind(local, node.num, hops, node.via_mqtt),
            role(node.role.as_deref()),
            false,
        )
    }
}

/// The legend's entries a node is under, a bit each as the preferences
/// keep those switched off: on Meshtastic how far it is and what it is
/// there for, on MeshCore what it is and whether it is heard directly. The
/// radio's own, and a MeshCore node of a kind not known, are under none.
pub fn legend_bits(meshcore: bool, kind: &str, role: Option<&str>, direct: bool) -> u8 {
    if meshcore {
        let kind = match kind {
            "companion" => LEGEND_COMPANION,
            "repeater" => LEGEND_REPEATER,
            "room" => LEGEND_ROOM,
            "sensor" => LEGEND_SENSOR,
            _ => 0,
        };
        kind | if direct { LEGEND_RINGED } else { 0 }
    } else {
        let kind = match kind {
            "direct" => LEGEND_DIRECT,
            "near" => LEGEND_NEAR,
            "mid" => LEGEND_MID,
            "far" => LEGEND_FAR,
            _ => 0,
        };
        let role = match role {
            Some("router") => LEGEND_ROUTER,
            Some("base") => LEGEND_BASE,
            _ => 0,
        };
        kind | role
    }
}

// The legend's entries on Meshtastic, as `Preferences::map_hidden_meshtastic`
// keeps them.
const LEGEND_DIRECT: u8 = 1;
const LEGEND_NEAR: u8 = 2;
const LEGEND_MID: u8 = 4;
const LEGEND_FAR: u8 = 8;
const LEGEND_ROUTER: u8 = 16;
const LEGEND_BASE: u8 = 32;
// And on MeshCore, as `Preferences::map_hidden_meshcore` keeps them.
const LEGEND_COMPANION: u8 = 1;
const LEGEND_REPEATER: u8 = 2;
const LEGEND_ROOM: u8 = 4;
const LEGEND_SENSOR: u8 = 8;
const LEGEND_RINGED: u8 = 16;

/// The legend's entries switched off for the selected radio's mesh.
fn legend_off(live: Live) -> u8 {
    let meshcore = live.selected_kind() == Some(RadioKind::Meshcore);
    live.preferences.with(|p| {
        if meshcore {
            p.map_hidden_meshcore
        } else {
            p.map_hidden_meshtastic
        }
    })
}

/// Whether the legend leaves a node on the map: none of the entries it is
/// under is switched off.
fn legend_lets(node: &Node, local: Option<u32>, meshcore: bool, off: u8) -> bool {
    let (kind, role, direct) = looks(node, local, meshcore);
    legend_bits(meshcore, kind, role, direct) & off == 0
}

/// An entry of the map's legend: a button that takes its nodes away from
/// the map and back, dimmed while they are away. Kept for the mesh of the
/// radio selected, as the entries are its own.
#[component]
fn LegendEntry(bit: u8, children: Children) -> impl IntoView {
    let live = expect_context::<Live>();
    let on = move || legend_off(live) & bit == 0;
    view! {
        <button
            type="button"
            class="legend-entry"
            class:off=move || !on()
            aria-pressed=move || on().to_string()
            on:click=move |_| {
                let meshcore = untrack(|| live.selected_kind()) == Some(RadioKind::Meshcore);
                let mut preferences = live.preferences.get_untracked();
                if meshcore {
                    preferences.map_hidden_meshcore ^= bit;
                } else {
                    preferences.map_hidden_meshtastic ^= bit;
                }
                live.prefer(preferences);
            }
        >
            {children()}
        </button>
    }
}

/// How many of the selected radio's nodes say where they are.
pub fn placed(live: Live) -> usize {
    live.nodes
        .with(|nodes| nodes.values().filter(|n| n.position.is_some()).count())
}

/// Whether a node is on the map: it says where it is, and was heard lately
/// enough, as the preferences say; the radio's own, and one picked, always.
fn heard_lately(
    node: &Node,
    now: u32,
    local: Option<u32>,
    picked: Option<u32>,
    max_age: Option<u32>,
) -> bool {
    node.position.is_some()
        && (local == Some(node.num)
            || picked == Some(node.num)
            || max_age.is_none_or(|age| {
                node.last_heard
                    .is_some_and(|at| now.saturating_sub(at) <= age)
            }))
}

/// How long ago the selected radio's nodes have to have been heard to be
/// on its map: none for every node.
fn max_age_of(live: Live) -> Option<u32> {
    live.selected_radio().and_then(|r| r.map_max_age)
}

/// How many of the selected radio's nodes are on the map.
pub fn shown(live: Live) -> usize {
    let now = live.now.get();
    let local = live
        .status
        .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num));
    let max_age = max_age_of(live);
    let meshcore = live.selected_kind() == Some(RadioKind::Meshcore);
    let off = legend_off(live);
    let filters = crate::mesh::filters(live);
    live.nodes.with(|nodes| {
        nodes
            .values()
            .filter(|n| heard_lately(n, now, local, None, max_age))
            .filter(|n| {
                local == Some(n.num)
                    || (legend_lets(n, local, meshcore, off) && !filters.ignores(n))
            })
            .count()
    })
}

/// How long ago nodes heard are on the map, as offered: none for all.
const MAX_AGES: [Option<u32>; 6] = [
    None,
    Some(28_800),
    Some(86_400),
    Some(259_200),
    Some(604_800),
    Some(2_592_000),
];

/// How long ago, in short, as on the map.
fn max_age_short(
    i18n: leptos_i18n::I18nContext<crate::i18n::Locale>,
    age: Option<u32>,
) -> &'static str {
    match age {
        None => t_string!(i18n, map_age_all),
        Some(28_800) => "8 h",
        Some(86_400) => "24 h",
        Some(259_200) => "3 d",
        Some(604_800) => "7 d",
        Some(_) => "30 d",
    }
}

/// The map's own settings, under the zoom's buttons: three dots that let
/// down the clock and the waypoints' button, and take them away again: in
/// the accent while either leaves something out, the map not showing all
/// it could.
#[component]
fn MapMenu() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let open = RwSignal::new(false);
    let closing = window_event_listener(leptos::ev::click, move |_| open.set(false));
    let escaping = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && open.get_untracked() {
            open.set(false);
        }
    });
    on_cleanup(move || {
        closing.remove();
        escaping.remove();
    });
    let any = move || live.selected.get().is_some();
    let marked = move || max_age_of(live).is_some() || !crate::waypoints::shown(live);
    let said = move || t_string!(i18n, map_options);
    view! {
        <Show when=any>
            // What is clicked within keeps it open.
            <div class="map-menu" on:click=|ev| ev.stop_propagation()>
                <button
                    type="button"
                    class="map-menu-toggle"
                    class:marked=marked
                    aria-expanded=move || open.get().to_string()
                    title=said
                    aria-label=said
                    inner_html=DOTS_VERTICAL
                    on:click=move |_| open.update(|o| *o = !*o)
                ></button>
                <Show when=move || open.get()>
                    <AgeButton />
                    <crate::waypoints::WaypointsButton />
                    <crate::link::LinkButton />
                </Show>
            </div>
        </Show>
    }
}

const DOTS_VERTICAL: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/dots-vertical.svg");

/// How long ago nodes heard are on the map, in the map's menu: a clock, in
/// the accent while some are left out, that opens to the right to pick
/// another, and closes again once picked.
#[component]
fn AgeButton() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let open = RwSignal::new(false);
    let closing = window_event_listener(leptos::ev::click, move |_| open.set(false));
    on_cleanup(move || closing.remove());
    let current = move || max_age_of(live);
    let said = move || {
        format!(
            "{}: {}",
            t_string!(i18n, prefs_map_age),
            max_age_label(i18n, current())
        )
    };
    // Kept with the radio: shown so at once, and said to every client.
    let pick = move |age: Option<u32>| {
        open.set(false);
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        if current() == age {
            return;
        }
        live.radios.update(|radios| {
            if let Some(r) = radios.iter_mut().flatten().find(|r| r.id == radio) {
                r.map_max_age = age;
            }
        });
        spawn_local(async move {
            let _ = crate::daemon::set_map_max_age(radio, age).await;
        });
    };
    view! {
        <div class="map-age" class:open=move || open.get() on:click=|ev| ev.stop_propagation()>
            <button
                type="button"
                class="map-age-toggle"
                class:on=move || current().is_some()
                aria-expanded=move || open.get().to_string()
                title=said
                aria-label=said
                inner_html=CLOCK
                on:click=move |_| open.update(|o| *o = !*o)
            ></button>
            <Show when=move || open.get()>
                <div class="map-age-options" role="radiogroup">
                    {MAX_AGES
                        .iter()
                        .map(|&age| {
                            view! {
                                <button
                                    type="button"
                                    role="radio"
                                    class:on=move || current() == age
                                    aria-checked=move || (current() == age).to_string()
                                    title=move || max_age_label(i18n, age)
                                    on:click=move |_| pick(age)
                                >
                                    {move || max_age_short(i18n, age)}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
            </Show>
        </div>
    }
}

const CLOCK: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/clock.svg");

/// How long ago, in words, as the preferences offer it.
fn max_age_label(
    i18n: leptos_i18n::I18nContext<crate::i18n::Locale>,
    age: Option<u32>,
) -> &'static str {
    match age {
        None => t_string!(i18n, map_age_all),
        Some(28_800) => t_string!(i18n, map_age_hours),
        Some(86_400) => t_string!(i18n, map_age_day),
        Some(259_200) => t_string!(i18n, map_age_days),
        Some(604_800) => t_string!(i18n, map_age_week),
        Some(_) => t_string!(i18n, map_age_month),
    }
}

#[component]
pub fn MapView() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let element = NodeRef::<html::Div>::new();
    // The radio whose nodes the map was placed for, which is not yet the
    // selected one while it changes.
    let on_map = StoredValue::new(None::<RadioId>);

    // Opened once the element is there, closed when the page goes.
    Effect::new(move |opened: Option<bool>| {
        if opened == Some(true) {
            return true;
        }
        let Some(element) = element.get() else {
            return false;
        };
        // A route being picked: a node is its next hop, not opened.
        let pick = Closure::<dyn Fn(Option<u32>)>::new(move |num: Option<u32>| {
            let picking = untrack(|| {
                live.route_pick
                    .with(|p| p.as_ref().is_some_and(|p| p.picking))
            });
            if picking {
                if let Some(num) = num {
                    crate::route_edit::pick_on_map(live, num);
                }
                return;
            }
            // A link being worked out: a node is one of its ends.
            if num.is_some_and(|num| crate::link::node_tapped(live, num)) {
                return;
            }
            live.map_pick.set(num);
        });
        // A tap off every node: an end of a link being worked out, or the
        // node picked let go.
        let tapped = Closure::<dyn Fn(f64, f64)>::new(move |lat, lon| {
            crate::link::map_tapped(live, lat, lon);
        });
        map_clicks(&tapped.into_js_value());
        // Called by the map, not by anything reactive: what it reads, it
        // reads as it is now.
        let act = Closure::<dyn Fn(u32, String)>::new(move |num, what: String| {
            untrack(|| match what.as_str() {
                "chat" => live.open_chat(Peer::Node { node: num }),
                "waypoint-edit" => crate::waypoints::edit(live, num),
                "waypoint-delete" => crate::waypoints::delete(live, i18n, num, true),
                "waypoint-forget" => crate::waypoints::delete(live, i18n, num, false),
                "waypoint-watch" => crate::waypoints::watch(live, num, true),
                "waypoint-unwatch" => crate::waypoints::watch(live, num, false),
                "unroute" => live.map_route.set(None),
                // A new trace, as if it were the first: none of those
                // before shown, the route drawn once it comes.
                "retrace" => {
                    let since = traces_of(live, num).0.map_or(0, |t| t.id);
                    live.trace(num, 0);
                    live.map_trace.set(None);
                    live.map_since.set(Some((num, since)));
                    live.map_route.set(Some(num));
                }
                "route" => {
                    if live.map_route.get_untracked() == Some(num) {
                        live.map_route.set(None);
                    } else {
                        // With nothing traced yet, it is traced now, and shown
                        // as the answer comes.
                        if traces_of(live, num).1.is_none() {
                            live.trace(num, 0);
                        }
                        // Its last, not one picked before.
                        live.map_trace.set(None);
                        live.map_since.set(None);
                        live.map_route.set(Some(num));
                    }
                }
                _ => live.open_node(num),
            })
        });
        // Where the person leaves the map, kept for the radio it shows.
        let moved = Closure::<dyn Fn(f64, f64, f64, f64)>::new(move |south, west, north, east| {
            let Some(radio) = on_map.get_value() else {
                return;
            };
            let view = MapView {
                south,
                west,
                north,
                east,
            };
            spawn_local(async move {
                let _ = daemon::save_map_view(radio, &view).await;
            });
        });
        // A waypoint to share there, from the map's own menu.
        let place = Closure::<dyn Fn(f64, f64)>::new(move |lat, lon| {
            live.waypoint_form
                .set(Some(crate::waypoints::Form::at(lat, lon)));
        });
        map_open(
            &element,
            &pick.into_js_value(),
            &act.into_js_value(),
            &moved.into_js_value(),
            &place.into_js_value(),
        );
        true
    });
    on_cleanup(map_close);

    // Another radio's nodes are somewhere else: the view goes to where it was
    // left for that one, or to its nodes. Once the map is there, and again
    // as the radio changes.
    Effect::new(move |previous: Option<Option<RadioId>>| {
        let selected = live.selected.get();
        // Not before the map is there; then, as if for the first time.
        element.get()?;
        if previous.is_some_and(|previous| previous != selected) {
            // Where the last radio was left is kept for it first.
            map_reset();
        }
        on_map.set_value(selected);
        if let Some(radio) = selected {
            spawn_local(async move {
                let view = daemon::map_view(radio).await.ok().flatten();
                if live.selected.get_untracked() == Some(radio) {
                    map_view(view.and_then(|v| serde_json::to_string(&v).ok()));
                }
            });
        }
        selected
    });

    // The nodes of the route shown, or of the one being picked, those that
    // can be: kept on the map whatever its legend leaves out, as the route
    // is drawn between them.
    let route_nodes = Memo::new(move |_| {
        if let Some(picked) = crate::route_edit::picked(live) {
            return picked.nodes;
        }
        live.map_route
            .get()
            .and_then(|num| {
                let traceroute = picked_trace(live, num).or_else(|| shown_traces(live, num).1)?;
                Some(
                    traceroute
                        .towards
                        .iter()
                        .chain(&traceroute.back)
                        .filter_map(|hop| hop.node)
                        .chain([num])
                        .collect::<Vec<u32>>(),
                )
            })
            .unwrap_or_default()
    });

    // The clock to the minute: enough for how long ago nodes were heard to
    // leave some out, as the map's age says.
    let minute = Memo::new(move |_| live.now.get() / 60);

    // Drawn again whenever the nodes, the pick, the colours, the legend or
    // the language change, or a minute goes by; not at each tick of the
    // clock, as hundreds of nodes may be on the map. What goes with the
    // time in the picked node's popup goes apart, below.
    Effect::new(move |_| {
        if element.get().is_none() {
            return;
        }
        let max_age = max_age_of(live);
        minute.track();
        let now = untrack(|| live.now.get());
        let local = live
            .status
            .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num));
        let picked = live.map_pick.get();
        let ready = live.selected.get().is_some() && live.loaded.get() == live.selected.get();
        let shown_route = live.map_route.get();
        let traceable = live.selected_kind() != Some(RadioKind::Meshcore);
        let route_button = |num: u32| -> Option<&'static str> {
            if picked != Some(num) || !traceable || local == Some(num) {
                return None;
            }
            // Traced as the map shows it, but with a route before to show.
            let done = traces_of(live, num).1;
            let newest = shown_traces(live, num).0;
            Some(if tracing(live, num, newest.as_ref()) {
                "tracing"
            } else if shown_route == Some(num) && done.is_some() {
                "hide"
            } else if done.is_some() {
                "show"
            } else {
                "trace"
            })
        };
        let hop_words = HopWords {
            direct: t_string!(i18n, map_direct).to_owned(),
            one: t_string!(i18n, map_one_hop).to_owned(),
            many: t_string!(i18n, map_hops).to_owned(),
            advert_direct: t_string!(i18n, map_advert_direct).to_owned(),
            advert_one: t_string!(i18n, map_advert_hop).to_owned(),
            advert_many: t_string!(i18n, map_advert_hops).to_owned(),
        };
        let off = legend_off(live);
        let route_nodes = route_nodes.get();
        // The ignored away, as from the nodes list, unless shown there.
        let filters = crate::mesh::filters(live);
        let meshcore = !traceable;
        let mut markers: Vec<Marker> = live.nodes.with(|nodes| {
            nodes
                .values()
                .filter(|n| heard_lately(n, now, local, picked, max_age))
                .filter(|n| {
                    local == Some(n.num)
                        || picked == Some(n.num)
                        || route_nodes.contains(&n.num)
                        || (legend_lets(n, local, meshcore, off) && !filters.ignores(n))
                })
                .filter_map(|n| {
                    let position = n.position.as_ref()?;
                    let (kind, role, direct) = looks(n, local, meshcore);
                    Some(Marker {
                        num: n.num,
                        id: n.id.clone(),
                        name: n.long_name.clone().unwrap_or_else(|| n.id.clone()),
                        short: n.short_name.clone().unwrap_or_default(),
                        last_heard: n.last_heard,
                        heard: heard(n, &hop_words),
                        lat: position.latitude,
                        lon: position.longitude,
                        kind,
                        role,
                        direct,
                        selected: picked == Some(n.num),
                        route: route_button(n.num),
                        retrace: matches!(route_button(n.num), Some("show" | "hide")),
                        writable: n.on_radio != Some(false)
                            && (traceable
                                || !matches!(n.role.as_deref(), Some("REPEATER" | "SENSOR"))),
                        unmessagable: n.unmessagable,
                    })
                })
                .collect()
        });
        // Drawn in order: the radio's own node and the one picked last, on top.
        markers.sort_by_key(|m| (m.selected, m.kind == "local"));
        let drawing = Drawing {
            labels: Labels {
                page: t_string!(i18n, node_page).to_owned(),
                chat: t_string!(i18n, node_message).to_owned(),
                unmessagable: t_string!(i18n, node_unmessagable).to_owned(),
                here: t_string!(i18n, map_here).to_owned(),
                zoom: t_string!(i18n, map_zoom).to_owned(),
                all: t_string!(i18n, map_all).to_owned(),
                zoom_in: t_string!(i18n, map_zoom_in).to_owned(),
                zoom_out: t_string!(i18n, map_zoom_out).to_owned(),
                show: t_string!(i18n, map_route_show).to_owned(),
                hide: t_string!(i18n, map_route_hide).to_owned(),
                trace: t_string!(i18n, map_route_trace).to_owned(),
                tracing: t_string!(i18n, map_route_tracing).to_owned(),
                retrace: t_string!(i18n, map_route_retrace).to_owned(),
            },
            nodes: markers,
            ready,
        };
        if let Ok(json) = serde_json::to_string(&drawing) {
            map_nodes(&json);
        }
    });

    // What the picked node's popup tells that goes with the time, read
    // again as the clock ticks: its facts, and how long the radio still
    // keeps from tracing a route. Nothing, and no ticking, with none picked.
    Effect::new(move |_| {
        if element.get().is_none() {
            return;
        }
        let Some(num) = live.map_pick.get() else {
            map_picked_facts(None);
            return;
        };
        let now = live.now.get();
        let traceable = live.selected_kind() != Some(RadioKind::Meshcore);
        let fact_labels = FactLabels {
            heard: t_string!(i18n, nodes_heard).to_owned(),
            hops: t_string!(i18n, nodes_hops).to_owned(),
            signal: t_string!(i18n, node_signal).to_owned(),
            battery: t_string!(i18n, nodes_battery).to_owned(),
            external: t_string!(i18n, power_external).to_owned(),
            direct: t_string!(i18n, map_direct).to_owned(),
            altitude: t_string!(i18n, node_altitude).to_owned(),
            precision: t_string!(i18n, node_precision).to_owned(),
            position: t_string!(i18n, node_position).to_owned(),
            manual: t_string!(i18n, position_manual).to_owned(),
            internal: t_string!(i18n, position_internal).to_owned(),
            external_gps: t_string!(i18n, position_external).to_owned(),
            role: t_string!(i18n, local_role).to_owned(),
            channel: t_string!(i18n, node_channel_use).to_owned(),
            hardware: t_string!(i18n, local_hardware).to_owned(),
            status: t_string!(i18n, node_status).to_owned(),
            ago: t_string!(i18n, node_ago).to_owned(),
            advert: t_string!(i18n, map_advert_fact).to_owned(),
            advert_direct: t_string!(i18n, map_advert_fact_direct).to_owned(),
        };
        let Some(facts) = live
            .nodes
            .with(|nodes| nodes.get(&num).map(|n| facts(n, now, &fact_labels)))
        else {
            map_picked_facts(None);
            return;
        };
        // Read again as the clock ticks, but to the second.
        let left = live.wait(Pace::Traceroute, crate::app::now());
        let paced = (traceable && left > 0).then(|| Paced {
            text: t_string!(i18n, node_pace_traceroute).replace("{n}", &left.to_string()),
            left,
            interval: u32::try_from(Pace::Traceroute.interval()).unwrap_or(1),
        });
        if let Ok(json) = serde_json::to_string(&PickedFacts { num, facts, paced }) {
            map_picked_facts(Some(json));
        }
    });

    // The tracks asked for, read again as their nodes are heard, or the
    // while they go over changes: each the node's own colour.
    let wanted = Memo::new(move |_| {
        let radio = live.selected_radio()?;
        let window = crate::tracks::window(live);
        let nodes: Vec<(u32, Option<u32>, String)> = live.nodes.with(|nodes| {
            radio
                .map_tracks
                .iter()
                .filter_map(|&num| {
                    let node = nodes.get(&num)?;
                    let name = node.long_name.clone().unwrap_or_else(|| node.id.clone());
                    Some((num, node.last_heard, name))
                })
                .collect()
        });
        Some((radio.id, window, nodes))
    });
    // Which reading is the latest: one that comes after it gives way.
    let reading = StoredValue::new(0_u32);
    Effect::new(move |_| {
        let wanted = wanted.get();
        reading.update_value(|r| *r += 1);
        let mine = reading.get_value();
        spawn_local(async move {
            let mut drawn = Vec::new();
            if let Some((radio, window, nodes)) = wanted {
                for (num, _, name) in nodes {
                    let color = crate::mesh::avatar_color(live, num, &name);
                    if let Some(track) = crate::tracks::read(radio, num, window, color).await {
                        drawn.push(track);
                    }
                }
            }
            if reading.try_get_value() != Some(mine) {
                return;
            }
            if let Ok(json) = serde_json::to_string(&drawn) {
                map_tracks(&json);
            }
        });
    });
    on_cleanup(|| map_tracks("[]"));

    // The waypoints, drawn again as they, the time, the radio's link or the
    // language change; none while its map leaves them out.
    Effect::new(move |_| {
        if element.get().is_none() {
            return;
        }
        let drawing = crate::waypoints::drawing(live, i18n);
        if let Ok(json) = serde_json::to_string(&drawing) {
            map_waypoints(&json);
        }
    });

    // A route shown stays until its notice is closed or a node off it is
    // picked: letting the node go, with a click anywhere on the map, as when
    // dragging it, leaves it, and so does one on it, to be looked at.
    Effect::new(move |previous: Option<Option<u32>>| {
        let picked = live.map_pick.get();
        if previous.is_some_and(|previous| previous != picked) {
            let shown = live.map_route.get_untracked();
            if let (Some(shown), Some(picked)) = (shown, picked)
                && shown != picked
                && !untrack(|| on_route(live, shown, picked))
            {
                // Not closed but left for another node: the map stays put.
                map_stay();
                live.map_route.set(None);
            }
        }
        picked
    });

    // The route shown, as the map draws it: worked out again as its nodes or
    // its traces change, but told the map only as it does change, not as
    // any node is heard, which drew it anew all the while, blinking on a
    // vector map.
    let route_drawing = Memo::new(move |_| {
        // A route being picked: from the radio through those picked to the
        // node it goes to, one way, among the nodes that can be picked.
        if let Some(picked) = crate::route_edit::picked(live) {
            let drawing = RouteDrawing {
                id: PICKING,
                towards: placed_segments(&picked.chain),
                back: Vec::new(),
                relays: picked.hops.iter().flatten().copied().collect(),
                nodes: picked.nodes,
            };
            return serde_json::to_string(&drawing).ok();
        }
        let drawing = live.map_route.get().and_then(|num| {
            // One picked of those before, while it is to this node; its last,
            // otherwise.
            let traceroute = picked_trace(live, num).or_else(|| shown_traces(live, num).1)?;
            let at = |node: u32| {
                live.nodes.with(|nodes| {
                    let position = nodes.get(&node)?.position.as_ref()?;
                    Some((position.latitude, position.longitude))
                })
            };
            let relays = traceroute
                .towards
                .iter()
                .chain(&traceroute.back)
                .filter_map(|hop| hop.node)
                .filter(|&node| {
                    node != num && Some(node) != traceroute.towards.first().and_then(|h| h.node)
                })
                .filter_map(at)
                .collect();
            let mut on_it: Vec<u32> = traceroute
                .towards
                .iter()
                .chain(&traceroute.back)
                .filter_map(|hop| hop.node)
                .chain([num])
                .collect();
            on_it.sort_unstable();
            on_it.dedup();
            Some(RouteDrawing {
                id: traceroute.id,
                towards: segments(&traceroute.towards, &at),
                back: segments(&traceroute.back, &at),
                relays,
                nodes: on_it,
            })
        });
        drawing.and_then(|d| serde_json::to_string(&d).ok())
    });
    // Drawn again in the colours of the preferences, as they change too.
    Effect::new(move |_| {
        if element.get().is_none() {
            return;
        }
        live.preferences.track();
        map_route(route_drawing.get());
    });
    // The link's panel takes the map's right on a wider screen: the map
    // told of its new size once laid out, as it opens and closes.
    let linking = Memo::new(move |_| live.link.with(Option::is_some));
    Effect::new(move |previous: Option<bool>| {
        let now = linking.get();
        if previous.is_some_and(|p| p != now) && element.get_untracked().is_some() {
            request_animation_frame(map_resize);
        }
        now
    });
    // The coverages kept, read as the map is first opened, and those shown
    // drawn over it as they and their images come.
    crate::link::read_coverages(live);
    let coverage_drawing = Memo::new(move |_| crate::link::coverage_drawing(live));
    Effect::new(move |_| {
        if element.get().is_none() {
            return;
        }
        map_coverages(&coverage_drawing.get());
    });
    // A link being worked out, its ends and the line between them, drawn
    // again in the colours of the preferences too.
    let link_drawing = Memo::new(move |_| crate::link::drawing(live));
    Effect::new(move |_| {
        if element.get().is_none() {
            return;
        }
        live.preferences.track();
        map_link(link_drawing.get());
    });

    // A node to go to, asked for from its page: once the map is there, which
    // goes to it as soon as it has it.
    Effect::new(move |_| {
        if element.get().is_none() {
            return;
        }
        if let Some(num) = live.map_focus.get() {
            map_focus(num);
            live.map_focus.set(None);
        }
    });
    // A waypoint to go to, from its notification: likewise.
    Effect::new(move |_| {
        if element.get().is_none() {
            return;
        }
        if let Some(id) = live.map_waypoint.get() {
            map_focus_waypoint(id);
            live.map_waypoint.set(None);
        }
    });
    // A place to go to, shared in a conversation: likewise.
    Effect::new(move |_| {
        if element.get().is_none() {
            return;
        }
        if let Some((lat, lon)) = live.map_spot.get() {
            map_spot(lat, lon, crate::position::PIN);
            live.map_spot.set(None);
        }
    });

    // Escape takes the route away.
    let escape = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" {
            live.map_route.set(None);
        }
    });
    on_cleanup(move || escape.remove());

    let folded = move || live.preferences.with(|p| p.map_legend_folded);

    // The page's size changes with the window and with the bars.
    let resize = window_event_listener(leptos::ev::resize, move |_| map_resize());
    on_cleanup(move || resize.remove());

    view! {
        <div class="map-page" class:linking=move || live.link.with(Option::is_some)>
            // Before the map, as it is seen, under the zoom's buttons: the Tab
            // key goes from those to it, then to the legend and the map.
            <MapMenu />
            <div class="map-legend" class:folded=folded>
                // Folds the legend away into itself, for more map, and back.
                <button
                    class="map-legend-toggle"
                    // In the accent while some entry is switched off, the map
                    // not showing all it could: folded, it says so still.
                    class:marked=move || legend_off(live) != 0
                    aria-expanded=move || (!folded()).to_string()
                    aria-label=move || {
                        if folded() {
                            t_string!(i18n, map_legend_show)
                        } else {
                            t_string!(i18n, map_legend_hide)
                        }
                    }
                    title=move || {
                        if folded() {
                            t_string!(i18n, map_legend_show)
                        } else {
                            t_string!(i18n, map_legend_hide)
                        }
                    }
                    on:click=move |_| {
                        let mut preferences = live.preferences.get_untracked();
                        preferences.map_legend_folded = !preferences.map_legend_folded;
                        live.prefer(preferences);
                    }
                >
                    <svg viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M15 6l-6 6l6 6"></path>
                    </svg>
                </button>
                // A coverage's colours instead of the nodes' while one is
                // shown: both would be too much legend.
                <div class="map-legend-items">
                    <Show
                        when=move || crate::link::coverage_shown(live)
                        fallback=move || {
                            // MeshCore's by what each node is, those heard
                            // directly ringed: how far the rest are matters
                            // little there.
                            if live.selected_kind() == Some(RadioKind::Meshcore) {
                                return view! {
                                    <span><i class="local"></i>{t!(i18n, map_local)}</span>
                                    <LegendEntry bit=LEGEND_COMPANION><i class="companion"></i>{t!(i18n, map_companion)}</LegendEntry>
                                    <LegendEntry bit=LEGEND_REPEATER>
                                        <i class="repeater"></i>
                                        <b class="icon router"></b>
                                        {t!(i18n, map_repeater)}
                                    </LegendEntry>
                                    <LegendEntry bit=LEGEND_ROOM>
                                        <i class="room"></i>
                                        <b class="icon room"></b>
                                        {t!(i18n, map_room)}
                                    </LegendEntry>
                                    <LegendEntry bit=LEGEND_SENSOR>
                                        <i class="sensor"></i>
                                        <b class="icon sensor"></b>
                                        {t!(i18n, map_sensor)}
                                    </LegendEntry>
                                    <LegendEntry bit=LEGEND_RINGED><i class="ringed"></i>{t!(i18n, map_direct)}</LegendEntry>
                                }
                                    .into_any();
                            }
                            view! {
                                <span><i class="local"></i>{t!(i18n, map_local)}</span>
                                <LegendEntry bit=LEGEND_DIRECT><i class="direct"></i>{t!(i18n, map_direct)}</LegendEntry>
                                <LegendEntry bit=LEGEND_NEAR><i class="near"></i>{t!(i18n, map_near)}</LegendEntry>
                                <LegendEntry bit=LEGEND_MID><i class="mid"></i>{t!(i18n, map_mid)}</LegendEntry>
                                <LegendEntry bit=LEGEND_FAR><i class="far"></i>{t!(i18n, map_far)}</LegendEntry>
                                <LegendEntry bit=LEGEND_ROUTER><b class="icon router"></b>{t!(i18n, map_router)}</LegendEntry>
                                <LegendEntry bit=LEGEND_BASE><b class="icon base"></b>{t!(i18n, map_base)}</LegendEntry>
                            }
                                .into_any()
                        }
                    >
                        <crate::link::CoverageLegend />
                    </Show>
                </div>
            </div>
            <div class="map" node_ref=element></div>
            // Over the map, a radio out of reach first: its nodes may well
            // have said where they are, and still show.
            <div class="map-offline">
                <crate::offline::OfflineBanner />
            </div>
            // Only once the radio's nodes are read: none while they are.
            <Show when=move || {
                live.loaded.get().is_some()
                    && live.loaded.get() == live.selected.get()
                    && placed(live) == 0
                    && crate::offline::offline(live).is_none()
            }>
                <p class="map-empty card dim">{t!(i18n, map_empty)}</p>
            </Show>
            <RouteNotice />
            <crate::route_edit::RoutePickBar />
            <crate::link::LinkPanel />
        </div>
    }
}

/// The node whose route the map is to show, if its newest traceroute went
/// unanswered, or was never sent, and none it shows before it was: nothing
/// to show but that.
fn unanswered(live: Live) -> Option<u32> {
    let num = live.map_route.get()?;
    let (newest, done) = shown_traces(live, num);
    (picked_trace(live, num).is_none() && done.is_none() && !tracing(live, num, newest.as_ref()))
        .then_some(num)
}

/// While a route is shown, what it is, and the way to take it away. One
/// that did not answer is said so a while, then goes by itself.
#[component]
fn RouteNotice() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    Effect::new(move |_| {
        if let Some(num) = unanswered(live) {
            set_timeout(
                move || {
                    // Still that, and not another route asked for meanwhile.
                    if untrack(|| unanswered(live)) == Some(num) {
                        live.map_route.set(None);
                    }
                },
                // As long as a request's problem shows on a node's page.
                crate::node::PROBLEM_SHOWN,
            );
        }
    });
    move || {
        let num = live.map_route.get()?;
        let name = title(live, Peer::Node { node: num });
        let (newest, done) = shown_traces(live, num);
        // One picked of those before is the one shown, whatever is traced
        // meanwhile.
        let picked = picked_trace(live, num);
        let what = match (&picked, tracing(live, num, newest.as_ref()), &done) {
            (None, true, _) => t!(i18n, map_route_tracing_to, name = name.clone()).into_any(),
            (Some(done), _, _) | (None, _, Some(done)) => {
                let at = u32::try_from(done.at).unwrap_or_default();
                t!(
                    i18n,
                    map_route_to,
                    name = name.clone(),
                    ago = move || ago(live.now.get(), at)
                )
                .into_any()
            }
            // Never sent: why, as the node's page says it.
            _ => match live.ask_error.get().filter(|_| newest.is_none()) {
                Some(failure) => crate::node::refusal_words(i18n, failure),
                None => t!(i18n, map_route_none, name = name.clone()).into_any(),
            },
        };
        Some(view! {
            <div class="map-route-notice" role="status">
                <span>{what}</span>
                <span class="route-key" aria-hidden="true">
                    <i></i>{t!(i18n, map_route_there)}
                    <i class="back"></i>{t!(i18n, map_route_back)}
                </span>
                <button
                    aria-label=move || t_string!(i18n, map_route_hide)
                    title=move || t_string!(i18n, map_route_hide)
                    on:click=move |_| live.map_route.set(None)
                    inner_html=CLOSE
                ></button>
            </div>
        })
    }
}

/// How hops are said, in the interface's language.
struct HopWords {
    /// Heard directly, when there is no signal to tell.
    direct: String,
    one: String,
    /// With `{n}` where the number of hops goes.
    many: String,
    /// With no route, how far its latest advert came from, the same three.
    advert_direct: String,
    advert_one: String,
    advert_many: String,
}

/// How a node is heard, in a line: the signal it was heard at when directly,
/// which says more than "no hops"; its hops when through others.
fn heard(node: &Node, words: &HopWords) -> String {
    if node.via_mqtt {
        return "MQTT".into();
    }
    match node.hops_away {
        Some(0) => match (node.snr, node.rssi) {
            (Some(snr), Some(rssi)) => format!("SNR {snr:.1} dB · RSSI {rssi} dBm"),
            (Some(snr), None) => format!("SNR {snr:.1} dB"),
            _ => words.direct.clone(),
        },
        Some(1) => words.one.clone(),
        Some(hops) => words.many.replace("{n}", &hops.to_string()),
        None => match node.advert_hops {
            Some(0) => words.advert_direct.clone(),
            Some(1) => words.advert_one.clone(),
            Some(hops) => words.advert_many.replace("{n}", &hops.to_string()),
            None => String::new(),
        },
    }
}

/// The labels of a node's facts, in the interface's language.
struct FactLabels {
    heard: String,
    hops: String,
    signal: String,
    battery: String,
    /// The power, for a node plugged in.
    external: String,
    /// The hops, for a node heard directly.
    direct: String,
    /// The hops of its latest advert, for one with no route: as `{n}`, and
    /// heard directly.
    advert: String,
    advert_direct: String,
    altitude: String,
    precision: String,
    /// How a node came by its position, and the three ways it can.
    position: String,
    manual: String,
    internal: String,
    external_gps: String,
    role: String,
    /// How busy it hears the channel.
    channel: String,
    hardware: String,
    status: String,
    /// How long ago, as `{ago}` in it.
    ago: String,
}

/// What a node's popup tells: whatever is known of these.
fn facts(node: &Node, now: u32, labels: &FactLabels) -> Vec<Fact> {
    let mut facts = Vec::new();
    // What it says of itself first, a row of its own and three lines at
    // most, as it may be long; when, by its label, which the cut leaves.
    if let Some(status) = &node.status {
        let when = node.status_at.map_or_else(String::new, |at| {
            format!(" · {}", labels.ago.replace("{ago}", &ago(now, at)))
        });
        facts.push(Fact {
            icon: "message",
            label: format!("{}{when}", labels.status),
            value: format!("«{status}»"),
            wide: true,
            clamped: true,
        });
    }
    let mut tell = |icon, label: &String, value| {
        facts.push(Fact {
            icon,
            label: label.clone(),
            value,
            wide: false,
            clamped: false,
        });
    };
    if let Some(heard) = node.last_heard {
        tell("clock", &labels.heard, ago(now, heard));
    }
    // How it is heard, in one place: its signal when directly, which says it
    // was heard directly too; its hops otherwise. Through others, the SNR is
    // the last relay's, not this node's.
    let direct = node.hops_away == Some(0) && !node.via_mqtt;
    match node.snr.filter(|_| direct) {
        // The SNR alone, which the radio always has, in half a row: the RSSI
        // too would take two lines. Hovering the node tells both.
        Some(snr) => tell("antenna-bars-5", &labels.signal, format!("{snr:.1} dB")),
        None => {
            let hops = if node.via_mqtt {
                Some("MQTT".to_owned())
            } else if direct {
                Some(labels.direct.clone())
            } else {
                // With no route, how far its latest advert came from.
                node.hops_away.map(|h| h.to_string()).or_else(|| {
                    node.advert_hops.map(|h| match h {
                        0 => labels.advert_direct.clone(),
                        h => labels.advert.replace("{n}", &h.to_string()),
                    })
                })
            };
            if let Some(hops) = hops {
                tell("route", &labels.hops, hops);
            }
        }
    }
    if let Some(role) = &node.role {
        tell("tag", &labels.role, model(role));
    }
    if let Some(battery) = power(node.battery_level, node.voltage, &labels.external) {
        let plugged = node.battery_level.is_some_and(|level| level > 100);
        tell(
            if plugged { "plug" } else { "battery-2" },
            &labels.battery,
            battery,
        );
    }
    if let Some(busy) = node.channel_utilization {
        tell("activity", &labels.channel, format!("{busy:.1} %"));
    }
    if let Some(position) = &node.position {
        if let Some(altitude) = position.altitude {
            tell("mountain", &labels.altitude, format!("{altitude} m"));
        }
        // Fixed by hand or from a GPS, when the node says.
        if let Some(source) = position.source {
            let how = match source {
                PositionSource::Manual => &labels.manual,
                PositionSource::Internal => &labels.internal,
                PositionSource::External => &labels.external_gps,
            };
            tell("map-pin", &labels.position, how.clone());
        }
        // Most nodes share where they are rounded: how far off it may be.
        if let Some(metres) = position.radius {
            tell("circle-dashed", &labels.precision, radius(metres));
        }
    }
    // The model's name can be long: it takes a row of its own, under the
    // rest, and not half of one.
    if let Some(hardware) = &node.hw_model {
        facts.push(Fact {
            icon: "cpu",
            label: labels.hardware.clone(),
            value: model(hardware),
            wide: true,
            clamped: false,
        });
    }
    facts
}

/// Something a node's popup tells, with the icon it goes with: the name of
/// one of the bundled Tabler icons.
#[derive(Debug, Serialize)]
struct Fact {
    icon: &'static str,
    label: String,
    value: String,
    /// Whether it takes the popup's whole width, for a value that may be long.
    wide: bool,
    /// Whether it is cut at a few lines, whole on hovering.
    clamped: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nodes_are_coloured_by_how_far_they_are() {
        assert_eq!(kind(Some(1), 1, Some(0), false), "local");
        assert_eq!(kind(Some(1), 2, Some(0), false), "direct");
        assert_eq!(kind(Some(1), 2, Some(2), false), "near");
        assert_eq!(kind(Some(1), 2, Some(3), false), "mid");
        assert_eq!(kind(Some(1), 2, Some(5), false), "far");
        assert_eq!(kind(Some(1), 2, Some(0), true), "far");
        assert_eq!(kind(None, 2, None, false), "far");
    }

    #[test]
    fn meshcore_nodes_are_coloured_by_what_they_are() {
        assert_eq!(meshcore_kind(Some(1), 1, Some("CHAT")), "local");
        assert_eq!(meshcore_kind(Some(1), 2, Some("CHAT")), "companion");
        assert_eq!(meshcore_kind(Some(1), 2, Some("REPEATER")), "repeater");
        assert_eq!(meshcore_kind(Some(1), 2, Some("ROOM")), "room");
        assert_eq!(meshcore_kind(Some(1), 2, Some("SENSOR")), "sensor");
        assert_eq!(meshcore_kind(Some(1), 2, None), "far");
        assert_eq!(meshcore_role(Some("REPEATER")), Some("router"));
        assert_eq!(meshcore_role(Some("ROOM")), Some("room"));
        assert_eq!(meshcore_role(Some("SENSOR")), Some("sensor"));
        assert_eq!(meshcore_role(Some("CHAT")), None);
    }

    #[test]
    fn the_legend_takes_a_node_away_by_any_of_its_entries() {
        // A router two hops away goes with its distance and with routers.
        let bits = legend_bits(false, "near", Some("router"), false);
        assert_eq!(bits, LEGEND_NEAR | LEGEND_ROUTER);
        assert_ne!(bits & LEGEND_ROUTER, 0);
        assert_eq!(bits & (LEGEND_DIRECT | LEGEND_BASE), 0);
        // The radio's own is under none.
        assert_eq!(legend_bits(false, "local", None, false), 0);
        assert_eq!(legend_bits(true, "local", Some("router"), false), 0);
        // On MeshCore, what it is and whether it is heard directly.
        assert_eq!(
            legend_bits(true, "repeater", Some("router"), true),
            LEGEND_REPEATER | LEGEND_RINGED
        );
        // A kind not known goes only with those heard directly.
        assert_eq!(legend_bits(true, "far", None, false), 0);
        assert_eq!(legend_bits(true, "far", None, true), LEGEND_RINGED);
    }

    #[test]
    fn hovering_says_how_a_node_is_heard() {
        let words = HopWords {
            direct: "direct".into(),
            one: "1 hop".into(),
            many: "{n} hops".into(),
            advert_direct: "advert direct".into(),
            advert_one: "advert 1 hop".into(),
            advert_many: "advert {n} hops".into(),
        };
        let mut node = Node {
            num: 1,
            id: "!00000001".into(),
            long_name: None,
            short_name: None,
            hw_model: None,
            role: None,
            public_key: None,
            licensed: false,
            unmessagable: false,
            position: None,
            last_heard: None,
            snr: Some(11.5),
            rssi: Some(-30),
            hops_away: Some(0),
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
        };
        assert_eq!(heard(&node, &words), "SNR 11.5 dB · RSSI -30 dBm");
        node.hops_away = Some(3);
        assert_eq!(heard(&node, &words), "3 hops");
        node.hops_away = Some(1);
        assert_eq!(heard(&node, &words), "1 hop");
        // A MeshCore node with no route: as far as its latest advert came.
        node.hops_away = None;
        node.advert_hops = Some(2);
        assert_eq!(heard(&node, &words), "advert 2 hops");
        node.advert_hops = Some(0);
        assert_eq!(heard(&node, &words), "advert direct");
        node.advert_hops = None;
        assert_eq!(heard(&node, &words), "");
        node.via_mqtt = true;
        assert_eq!(heard(&node, &words), "MQTT");
    }

    #[test]
    fn the_map_shows_those_heard_lately_and_the_radios_own() {
        let node = |num: u32, heard: Option<u32>| Node {
            num,
            id: format!("!{num:08x}"),
            long_name: None,
            short_name: None,
            hw_model: None,
            role: None,
            public_key: None,
            licensed: false,
            unmessagable: false,
            position: Some(meshctl_api::Position {
                latitude: 43.36,
                longitude: -8.41,
                altitude: None,
                radius: None,
                source: None,
            }),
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
        };
        let now = 100_000;
        let hours = Some(28_800);
        // Every one, if there is no limit.
        assert!(heard_lately(&node(2, None), now, Some(1), None, None));
        assert!(heard_lately(
            &node(2, Some(now - 10_000)),
            now,
            Some(1),
            None,
            hours
        ));
        assert!(!heard_lately(
            &node(2, Some(now - 30_000)),
            now,
            Some(1),
            None,
            hours
        ));
        assert!(!heard_lately(&node(2, None), now, Some(1), None, hours));
        // The radio's own, and the one picked, whenever heard.
        assert!(heard_lately(&node(1, None), now, Some(1), None, hours));
        assert!(heard_lately(&node(2, None), now, Some(1), Some(2), hours));
        // Not one that says not where it is.
        let mut nowhere = node(2, Some(now));
        nowhere.position = None;
        assert!(!heard_lately(&nowhere, now, Some(1), None, None));
    }

    #[test]
    fn routers_and_bases_are_marked() {
        assert_eq!(role(Some("ROUTER_LATE")), Some("router"));
        assert_eq!(role(Some("REPEATER")), Some("router"));
        assert_eq!(role(Some("CLIENT_BASE")), Some("base"));
        assert_eq!(role(Some("CLIENT_MUTE")), None);
        assert_eq!(role(None), None);
    }

    #[test]
    fn a_route_is_drawn_across_the_nodes_it_cannot_place() {
        let hop = Hop::known;
        let hops = [
            hop(Some(1), None),
            hop(Some(2), Some(8.0)),
            hop(Some(3), Some(1.0)),
            hop(None, None),
            hop(Some(5), Some(-9.0)),
        ];
        // Every node is somewhere but the third.
        let at = |node: u32| (node != 3).then(|| (f64::from(node), 0.0));
        let drawn = segments(&hops, &at);
        let told: Vec<_> = drawn
            .iter()
            .map(|s| (s.from.0, s.to.0, s.quality, s.gap))
            .collect();
        assert_eq!(
            told,
            [(1.0, 2.0, "good", false), (2.0, 5.0, "unknown", true)]
        );
    }

    #[test]
    fn a_popup_tells_what_is_known() {
        let node = Node {
            num: 1,
            id: "!00000001".into(),
            long_name: Some("Uno".into()),
            short_name: None,
            hw_model: Some("HELTEC_V3".into()),
            role: Some("CLIENT_MUTE".into()),
            public_key: None,
            licensed: false,
            unmessagable: false,
            position: None,
            last_heard: Some(940),
            snr: Some(6.5),
            rssi: Some(-90),
            hops_away: Some(2),
            doubtful_position: None,
            advert_hops: None,
            route: None,
            via_mqtt: false,
            favorite: false,
            ignored: false,
            muted: false,
            battery_level: Some(80),
            voltage: None,
            channel_utilization: Some(12.5),
            on_radio: None,
            status: None,
            status_at: None,
        };
        let labels = FactLabels {
            heard: "heard".into(),
            hops: "hops".into(),
            signal: "signal".into(),
            battery: "battery".into(),
            external: "external".into(),
            direct: "direct".into(),
            advert: "{n} (advert)".into(),
            advert_direct: "direct (advert)".into(),
            altitude: "altitude".into(),
            precision: "precision".into(),
            position: "position".into(),
            manual: "manual".into(),
            internal: "gps".into(),
            external_gps: "external gps".into(),
            role: "role".into(),
            channel: "channel".into(),
            hardware: "hardware".into(),
            status: "status".into(),
            ago: "{ago} ago".into(),
        };
        let told = |node: &Node| -> Vec<String> {
            facts(node, 1000, &labels)
                .into_iter()
                .map(|fact| {
                    let wide = if fact.wide { " (wide)" } else { "" };
                    format!("{}={}{wide}", fact.label, fact.value)
                })
                .collect()
        };
        // Two hops away: no SNR of its own. What is known, in its order, and
        // only the hardware takes a row whole.
        assert_eq!(
            told(&node),
            [
                "heard=1 min",
                "hops=2",
                "role=Client Mute",
                "battery=80 %",
                "channel=12.5 %",
                "hardware=Heltec V3 (wide)"
            ]
        );

        // Heard directly, its signal says so, in the place of its hops.
        let direct = Node {
            hops_away: Some(0),
            ..node
        };
        assert_eq!(told(&direct)[1], "signal=6.5 dB");

        // What it says of itself, first and a row of its own, with when.
        let saying = Node {
            status: Some("En ruta".into()),
            status_at: Some(880),
            ..direct
        };
        assert_eq!(told(&saying)[0], "status · 2 min ago=«En ruta» (wide)");
    }
}
