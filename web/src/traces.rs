// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Traceroutes: the routes traced to a node, hop by hop.

use crate::app::Live;

use crate::i18n::{Locale, t, t_string, use_i18n};
use crate::mesh::{ago, awaiting_clock, waited};
use leptos::prelude::*;
use leptos_i18n::I18nContext;
use meshctl_api::{Hop, Request, RequestKind, RequestReply, RequestStatus};

/// How a traceroute is told apart: the request it is.
pub type TracerouteId = meshctl_api::RequestId;

/// Where a traceroute is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TracerouteStatus {
    Pending,
    Done,
    Failed,
}

/// A traceroute from a radio to a node, as a request of its kind tells it:
/// the route there and the route back, each from its first node to its last.
#[derive(Debug, Clone, PartialEq)]
pub struct Traceroute {
    pub id: TracerouteId,
    /// The node traced.
    pub target: u32,
    /// When it was sent, in seconds since the epoch.
    pub at: i64,
    /// While it waits: when it is given up on, in seconds since the epoch.
    pub expires_at: Option<i64>,
    pub status: TracerouteStatus,
    /// Why it failed, or `TIMEOUT`.
    pub error: Option<String>,
    /// From the radio to the node traced, once answered.
    pub towards: Vec<Hop>,
    /// From the node traced back to the radio, once answered.
    pub back: Vec<Hop>,
}

impl Traceroute {
    /// A request read as the traceroute it is; none for one of another kind.
    pub fn of(request: &Request) -> Option<Self> {
        if request.kind != RequestKind::Traceroute {
            return None;
        }
        let (towards, back) = match &request.reply {
            Some(RequestReply::Traceroute { towards, back }) => (towards.clone(), back.clone()),
            _ => (Vec::new(), Vec::new()),
        };
        Some(Self {
            id: request.id,
            target: request.node,
            at: request.at,
            expires_at: request.expires_at,
            status: match request.status {
                RequestStatus::Pending => TracerouteStatus::Pending,
                RequestStatus::Answered => TracerouteStatus::Done,
                RequestStatus::Failed => TracerouteStatus::Failed,
            },
            error: request.error.clone(),
            towards,
            back,
        })
    }
}

fn node_label(live: Live, num: u32) -> String {
    live.nodes.with(|nodes| {
        nodes
            .get(&num)
            .and_then(|n| {
                // MeshCore's have none: their long name instead.
                n.short_name
                    .clone()
                    .filter(|short| !short.is_empty())
                    .or_else(|| n.long_name.clone())
            })
            .unwrap_or_else(|| format!("!{num:08x}"))
    })
}

/// A node by its long name, or its id when it has none.
fn node_name(live: Live, num: u32) -> String {
    live.nodes.with(|nodes| {
        nodes
            .get(&num)
            .and_then(|n| n.long_name.clone())
            .unwrap_or_else(|| format!("!{num:08x}"))
    })
}

fn node_title(live: Live, num: u32) -> String {
    live.nodes.with(|nodes| {
        let id = format!("!{num:08x}");
        match nodes.get(&num).and_then(|n| n.long_name.clone()) {
            Some(name) => format!("{name} ({id})"),
            None => id,
        }
    })
}

/// Where a route's nodes are, in its order, for a small map: each node that
/// can be placed, its pin in the colour the map gives it; a gap before one
/// reached past nodes that could not be. Read where the nodes are tracked.
pub fn hop_points<'a>(
    live: Live,
    hops: impl IntoIterator<Item = &'a Hop>,
) -> Vec<crate::map::RoutePoint> {
    let local = live
        .status
        .with_untracked(|s| s.as_ref()?.local.as_ref().map(|l| l.num));
    live.nodes.with(|nodes| {
        let mut points = Vec::new();
        let mut gap = false;
        for hop in hops {
            let at = hop.node.and_then(|num| {
                let node = nodes.get(&num)?;
                let at = node.position?;
                Some(crate::map::RoutePoint {
                    lat: at.latitude,
                    lon: at.longitude,
                    pin: crate::mesh::pin(node, Some(num) == local),
                    gap: gap && !points.is_empty(),
                    guess: hop.guess,
                })
            });
            match at {
                Some(point) => {
                    points.push(point);
                    gap = false;
                }
                None => gap = true,
            }
        }
        points
    })
}

/// A traced route's points, there and back, for a small map.
fn trace_points(live: Live, traceroute: &Traceroute) -> Vec<crate::map::RoutePoint> {
    hop_points(
        live,
        traceroute
            .towards
            .iter()
            .chain(traceroute.back.iter().skip(1)),
    )
}

/// A traced route on a small map, there and back, while two of its nodes
/// can be placed: a click on it shows it on the map, where the rest of the
/// mesh is around it, as the small map of where a node is does.
#[component]
pub fn TraceMap(#[prop(into)] traceroute: Signal<Option<Traceroute>>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    // As they change, not as any node is heard: the map is drawn anew
    // with each.
    let points = Memo::new(move |_| {
        traceroute.with(|t| {
            t.as_ref()
                .filter(|t| t.status == TracerouteStatus::Done)
                .map(|t| trace_points(live, t))
                .unwrap_or_default()
        })
    });
    let placed = Memo::new(move |_| points.with(Vec::len) >= 2);
    let open = move |()| {
        if let Some(traceroute) = traceroute.get_untracked() {
            live.show_trace(traceroute);
        }
    };
    let label = Signal::derive(move || t_string!(i18n, node_on_map).to_owned());
    view! {
        <Show when=move || placed.get()>
            <crate::map::RouteMap points=Signal::from(points) open label />
        </Show>
    }
}

/// How well a hop was heard: `good`, `fair`, `poor`, or `unknown`.
pub fn quality(snr: Option<f32>) -> &'static str {
    match snr {
        Some(s) if s >= 5.0 => "good",
        Some(s) if s >= -5.0 => "fair",
        Some(_) => "poor",
        None => "unknown",
    }
}

#[component]
pub fn TraceCard(
    traceroute: Traceroute,
    /// The hash of the node traced, when known by no more: node 0.
    #[prop(default = None)]
    end: Option<String>,
) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let at = u32::try_from(traceroute.at).unwrap_or_default();
    let target = traceroute.target;
    // Node 0, by its hash alone.
    let hashed = (target == 0).then(|| end.unwrap_or_else(|| "?".to_owned()));
    let clock = awaiting_clock(traceroute.status == TracerouteStatus::Pending);
    let status = match traceroute.status {
        TracerouteStatus::Pending => view! {
            <span class="badge syncing">{t!(i18n, trace_pending)}</span>
        }
        .into_any(),
        TracerouteStatus::Done => view! {
            <span class="badge ready">{t!(i18n, trace_done)}</span>
        }
        .into_any(),
        TracerouteStatus::Failed => {
            let why = match traceroute.error.as_deref() {
                Some("TIMEOUT") => t!(i18n, trace_timeout).into_any(),
                Some(code) => code.to_owned().into_any(),
                None => ().into_any(),
            };
            view! {
                <span class="badge radio-down">{t!(i18n, trace_failed)} " · " {why}</span>
            }
            .into_any()
        }
    };
    let routes = (traceroute.status == TracerouteStatus::Done).then(|| {
        let towards = traceroute.towards.clone();
        let back = traceroute.back.clone();
        let hops_there = towards.len().saturating_sub(2);
        let hops_back = back.len().saturating_sub(2);
        let guessed = towards.iter().chain(&back).any(|hop| hop.guess);
        view! {
            <div class="route">
                <span class="label dim">{t!(i18n, trace_towards)} " (" {hops_there} ")"</span>
                <Route hops=towards />
            </div>
            <div class="route">
                <span class="label dim">{t!(i18n, trace_back)} " (" {hops_back} ")"</span>
                <Route hops=back />
            </div>
            {guessed.then(|| view! { <p class="hint dim">{t!(i18n, trace_guess_hint)}</p> })}
        }
    });

    // An answered one, as text to paste anywhere.
    let copy = (traceroute.status == TracerouteStatus::Done).then(|| {
        let traceroute = traceroute.clone();
        let hashed = hashed.clone();
        view! {
            <crate::clipboard::CopyButton
                text=move |()| as_text(live, i18n, &traceroute, hashed.as_deref())
                label=Signal::derive(move || t_string!(i18n, trace_copy).to_owned())
                class="copy"
            />
        }
    });

    view! {
        <article class="trace">
            <header>
                // Its name and its id, in a box one line tall: the id goes,
                // whole, where both do not fit, and the name is cut short
                // where it alone does not.
                <strong class="target">
                    <span class="name">
                        {match hashed {
                            Some(hash) => hash.into_any(),
                            None => (move || node_name(live, target)).into_any(),
                        }}
                    </span>
                    {move || {
                        live.nodes
                            .with(|nodes| nodes.get(&target).is_some_and(|n| n.long_name.is_some()))
                            .then(|| view! { <span class="id dim">{format!("(!{target:08x})")}</span> })
                    }}
                </strong>
                {status}
                // Awaited, five seconds at a time up to its timeout; done,
                // how long ago.
                <span class="dim when">
                    {move || {
                        match clock {
                            Some(clock) => waited(clock.get(), at),
                            None => ago(live.now.get(), at),
                        }
                    }}
                </span>
                {copy}
            </header>
            {routes}
        </article>
    }
}

/// A traced route as text: whom to, when, and each way node by node, each
/// with the SNR it heard the one before at.
///
/// ```text
/// Traza a KMesh7 (!98127f33) · 22/11/2026 12:48
/// Ida (2): ART1 → stlo (11.2 dB) → AERO (12.0 dB) → KMs7 (-6.8 dB)
/// Vuelta (3): KMs7 → z4p4 (-7.2 dB) → AERO (0.5 dB) → stlo (11.8 dB) → ART1 (12.2 dB)
/// ```
fn as_text(
    live: Live,
    i18n: I18nContext<Locale>,
    traceroute: &Traceroute,
    hashed: Option<&str>,
) -> String {
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(
        traceroute.at as f64 * 1000.0,
    ));
    let when = format!(
        "{:02}/{:02}/{} {:02}:{:02}",
        date.get_date(),
        date.get_month() + 1,
        date.get_full_year(),
        date.get_hours(),
        date.get_minutes()
    );
    let way = |hops: &[Hop]| {
        hops.iter()
            .enumerate()
            .map(|(i, hop)| {
                let name = hop_name(live, hop);
                match hop.snr {
                    Some(snr) if i > 0 => format!("{name} ({snr:.1} dB)"),
                    None if i > 0 => format!("{name} (?)"),
                    _ => name,
                }
            })
            .collect::<Vec<_>>()
            .join(" → ")
    };
    let title = t_string!(i18n, trace_text_title).replace(
        "{name}",
        &hashed.map_or_else(|| node_title(live, traceroute.target), str::to_owned),
    );
    format!(
        "{title} · {when}\n{} ({}): {}\n{} ({}): {}",
        t_string!(i18n, trace_towards),
        traceroute.towards.len().saturating_sub(2),
        way(&traceroute.towards),
        t_string!(i18n, trace_back),
        traceroute.back.len().saturating_sub(2),
        way(&traceroute.back),
    )
}

/// A hop by the name of its node, its hash when its node is not known, or a
/// question mark when neither is.
fn hop_name(live: Live, hop: &Hop) -> String {
    match (hop.node, &hop.hash) {
        (Some(num), _) => node_label(live, num),
        (None, Some(hash)) => hash.clone(),
        (None, None) => "?".to_owned(),
    }
}

/// A route, node by node, with the SNR each hop was heard at between them.
#[component]
pub(crate) fn Route(hops: Vec<Hop>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let steps = hops
        .into_iter()
        .enumerate()
        .map(|(i, hop)| {
            let link = (i > 0).then(|| {
                let snr = hop
                    .snr
                    .map_or_else(|| "?".to_owned(), |s| format!("{s:.1} dB"));
                let quality = quality(hop.snr);
                view! { <span class=format!("hop {quality}")>"→ " {snr} " →"</span> }
            });
            // Named as the radio knows them now: a name learnt later shows;
            // a MeshCore relay guessed, said so, and one not known by its
            // hash.
            let num = hop.node;
            let guess = hop.guess;
            let hash = hop.hash.clone();
            let name = {
                let hop = hop.clone();
                move || hop_name(live, &hop)
            };
            let title = move || {
                if guess {
                    let hash = hash.clone().unwrap_or_default();
                    Some(t_string!(i18n, packets_relay_guess).replace("{hash}", &hash))
                } else if num.is_none() && hash.is_some() {
                    Some(t_string!(i18n, route_unknown).to_owned())
                } else {
                    num.map(|num| node_title(live, num))
                }
            };
            view! {
                {link}
                <span class="short" class:guess=guess title=title>{name}</span>
            }
        })
        .collect_view();
    view! { <div class="path">{steps}</div> }
}
