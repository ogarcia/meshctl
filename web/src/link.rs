// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A radio link worked out on the map: two ends, each a place or a node,
//! tapped on it; what lies between them, the ground and the line from one
//! antenna to the other, drawn; and how much of the radio's signal likely
//! gets across, said.
//!
//! The radio's own node is the first end when it says where it is, and the
//! radio's settings give how it sends, all of which can be changed.

use crate::app::Live;
use crate::daemon::{self, Failure};
use crate::i18n::{Locale, t, t_string, use_i18n};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_i18n::I18nContext;
use meshctl_api::link::{FRESNEL_CLEAR, LinkAsk, LinkEnd, LinkMode, LinkProfile, LinkRadio};
use meshctl_api::{ErrorCode, Peer, RadioId, RadioKind};

/// An antenna's height above the ground taken at first, in metres: held in
/// a hand, or on a pole by a house.
const STOCK_HEIGHT: f64 = 2.0;

/// Its gain, a stock whip's, in dBi.
const STOCK_GAIN: f64 = 2.0;

/// How a radio sends when its settings cannot be read: Meshtastic's
/// LongFast in Europe.
const STOCK_RADIO: LinkRadio = LinkRadio {
    frequency_mhz: 869.525,
    tx_power_dbm: 27.0,
    spreading_factor: 11,
    bandwidth_khz: 250.0,
};

/// From how many dB over the weakest heard a link is taken as good: what
/// fading and the model's own error take away now and then.
const GOOD_MARGIN: f64 = 10.0;

/// How far the sheet's head is dragged, in pixels, to fold or unfold it.
const FOLD_PULL: f64 = 40.0;

/// From how far, in pixels, a press on it is a drag and not a tap.
const HELD_PULL: f64 = 8.0;

/// One end of a link: a place on the map, or a node where it said it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkPlace {
    pub node: Option<u32>,
    pub lat: f64,
    pub lon: f64,
}

/// Which end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    A,
    B,
}

impl End {
    const fn letter(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }
}

/// A link being worked out: its ends as tapped, the antennas at each, and
/// how the radio sends, once read.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkTool {
    /// The radio it was opened for: it goes with another.
    pub on: RadioId,
    pub a: Option<LinkPlace>,
    pub b: Option<LinkPlace>,
    /// Each antenna's height above the ground, in metres, A's first.
    pub heights: [f64; 2],
    /// And its gain, in dBi.
    pub gains: [f64; 2],
    pub radio: Option<LinkRadio>,
    /// Which end a tap moves once both are placed.
    pub next: End,
}

impl LinkTool {
    /// What to ask the daemon, once both ends are placed and the radio read.
    fn ask(&self) -> Option<LinkAsk> {
        let end = |place: LinkPlace, index: usize| LinkEnd {
            latitude: place.lat,
            longitude: place.lon,
            height_m: self.heights[index],
            gain_dbi: self.gains[index],
        };
        Some(LinkAsk {
            from: end(self.a?, 0),
            to: end(self.b?, 1),
            radio: self.radio?,
        })
    }
}

/// What is known of a link: the last asked, whether its answer is still
/// awaited, and the last answer, with what it answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub ask: LinkAsk,
    pub asking: bool,
    pub got: Option<Result<(LinkAsk, LinkProfile), Failure>>,
}

/// How likely a link is, by how far over the weakest heard it arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Good,
    Fair,
    Poor,
}

impl Verdict {
    fn of(margin: f64) -> Self {
        if margin >= GOOD_MARGIN {
            Self::Good
        } else if margin >= 0.0 {
            Self::Fair
        } else {
            Self::Poor
        }
    }

    /// As the map colours its line.
    const fn state(self) -> &'static str {
        match self {
            Self::Good => "clear",
            Self::Fair => "partial",
            Self::Poor => "blocked",
        }
    }

    const fn class(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Fair => "fair",
            Self::Poor => "poor",
        }
    }

    fn said(self, i18n: I18nContext<Locale>) -> &'static str {
        match self {
            Self::Good => t_string!(i18n, link_good),
            Self::Fair => t_string!(i18n, link_fair),
            Self::Poor => t_string!(i18n, link_poor),
        }
    }
}

/// Where a node of the selected radio said it is.
fn place_of(live: Live, num: u32) -> Option<LinkPlace> {
    live.nodes.with_untracked(|nodes| {
        let position = nodes.get(&num)?.position.as_ref()?;
        Some(LinkPlace {
            node: Some(num),
            lat: position.latitude,
            lon: position.longitude,
        })
    })
}

/// Whether a link is being worked out.
pub fn active(live: Live) -> bool {
    live.link.with_untracked(Option::is_some)
}

/// Starts working one out, with no end placed yet, and with how the radio
/// sends as its settings say.
pub fn open(live: Live) {
    untrack(|| {
        let Some(radio) = live.selected.get() else {
            return;
        };
        live.map_pick.set(None);
        live.link_answer.set(None);
        live.link.set(Some(LinkTool {
            on: radio,
            a: None,
            b: None,
            heights: [STOCK_HEIGHT; 2],
            gains: [STOCK_GAIN; 2],
            radio: None,
            next: End::A,
        }));
        let meshcore = live.selected_kind() == Some(RadioKind::Meshcore);
        spawn_local(async move {
            let read = if meshcore {
                daemon::meshcore_settings(radio)
                    .await
                    .ok()
                    .map(|s| LinkRadio {
                        frequency_mhz: f64::from(s.frequency) / 1000.0,
                        tx_power_dbm: f64::from(s.tx_power),
                        spreading_factor: s.spreading_factor,
                        bandwidth_khz: f64::from(s.bandwidth) / 1000.0,
                    })
            } else {
                daemon::settings(radio, None, &[], false)
                    .await
                    .ok()
                    .as_ref()
                    .and_then(crate::settings::link_radio)
            };
            live.link.update(|tool| {
                if let Some(tool) = tool.as_mut().filter(|t| t.on == radio && t.radio.is_none()) {
                    tool.radio = Some(read.unwrap_or(STOCK_RADIO));
                }
            });
        });
    });
}

/// Stops working it out.
pub fn close(live: Live) {
    live.link.set(None);
    live.link_answer.set(None);
}

/// Puts an end there: the one not placed yet, or the one to move.
fn put(live: Live, place: LinkPlace) {
    live.link.update(|tool| {
        let Some(tool) = tool else {
            return;
        };
        let end = match (tool.a, tool.b) {
            (None, _) => End::A,
            (_, None) => End::B,
            _ => tool.next,
        };
        match end {
            End::A => tool.a = Some(place),
            End::B => tool.b = Some(place),
        }
        if end == End::A && tool.b.is_none() {
            tool.next = End::B;
        }
    });
}

/// A node tapped on the map, while a link is worked out: an end goes to
/// it. Whether it was taken so.
pub fn node_tapped(live: Live, num: u32) -> bool {
    if !active(live) {
        return false;
    }
    if let Some(place) = place_of(live, num) {
        put(live, place);
    }
    true
}

/// A place tapped on the map, off every node: an end goes there, while a
/// link is worked out; otherwise the node picked is let go.
pub fn map_tapped(live: Live, lat: f64, lon: f64) {
    if active(live) {
        put(
            live,
            LinkPlace {
                node: None,
                lat,
                lon,
            },
        );
    } else {
        live.map_pick.set(None);
    }
}

/// What the map draws of the link, as JSON, or none.
pub fn drawing(live: Live) -> Option<String> {
    let (a, b) = live.link.with(|tool| {
        let tool = tool.as_ref()?;
        Some((tool.a, tool.b))
    })?;
    let at = |place: Option<LinkPlace>| place.map(|p| [p.lat, p.lon]);
    // Coloured only by an answer to these very ends.
    let state = live.link_answer.with(|answer| {
        let answer = answer.as_ref().filter(|a| !a.asking)?;
        let (asked, profile) = answer.got.as_ref()?.as_ref().ok()?;
        let same = |place: Option<LinkPlace>, end: &LinkEnd| {
            place.is_some_and(|p| p.lat == end.latitude && p.lon == end.longitude)
        };
        (same(a, &asked.from) && same(b, &asked.to))
            .then(|| Verdict::of(profile.margin_db()).state())
    });
    serde_json::to_string(&serde_json::json!({ "a": at(a), "b": at(b), "state": state })).ok()
}

/// A length, in metres or kilometres as fits it.
fn length(metres: f64) -> String {
    if metres < 1_000.0 {
        format!("{metres:.0} m")
    } else if metres < 100_000.0 {
        format!("{:.1} km", metres / 1_000.0)
    } else {
        format!("{:.0} km", metres / 1_000.0)
    }
}

/// How far over the ground the line from one antenna to the other passes
/// at a distance from the first, in metres: below 0, under it.
fn room_at(profile: &LinkProfile, at_m: f64) -> f64 {
    let count = profile.ground.len();
    if count < 2 {
        return 0.0;
    }
    let index = ((at_m / profile.step_m).round() as usize).min(count - 1);
    let fraction = index as f64 / (count - 1) as f64;
    let line = profile.from_antenna_m + (profile.to_antenna_m - profile.from_antenna_m) * fraction;
    line - profile.ground[index]
}

/// Why a link could not be worked out, in words.
fn failed(i18n: I18nContext<Locale>, failure: &Failure) -> &'static str {
    match failure {
        Failure::Rejected(ErrorCode::NoTerrain) => t_string!(i18n, link_no_terrain),
        Failure::Rejected(ErrorCode::InvalidRadioLink) => t_string!(i18n, link_radio_invalid),
        _ => t_string!(i18n, error_failed),
    }
}

const TOWER: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/building-broadcast-tower.svg");
const SWAP: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/arrows-left-right.svg");
const CLOSE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/x.svg");

/// In the map's menu: starts working out a link, or stops.
#[component]
pub fn LinkButton() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let on = move || live.link.with(Option::is_some);
    let said = move || t_string!(i18n, link_tool);
    view! {
        <button
            type="button"
            class="map-link-toggle"
            class:on=on
            aria-pressed=move || on().to_string()
            title=said
            aria-label=said
            inner_html=TOWER
            on:click=move |_| {
                if active(live) { close(live) } else { open(live) }
            }
        ></button>
    }
}

/// Over the map's foot, while a link is worked out: its ends, what lies
/// between them and what gets across, and what it is worked out with.
#[component]
pub fn LinkPanel() -> impl IntoView {
    let live = expect_context::<Live>();
    // Asked again as anything it is worked out with changes; not again for
    // what was already answered, as when the map is come back to.
    let ask = Memo::new(move |_| live.link.with(|tool| tool.as_ref().and_then(LinkTool::ask)));
    Effect::new(move |_| {
        let Some(ask) = ask.get() else {
            live.link_answer.set(None);
            return;
        };
        if untrack(|| live.link_answer.with(|a| a.as_ref().map(|a| a.ask))) == Some(ask) {
            return;
        }
        live.link_answer.update(|answer| match answer {
            Some(answer) => {
                answer.ask = ask;
                answer.asking = true;
            }
            None => {
                *answer = Some(Answer {
                    ask,
                    asking: true,
                    got: None,
                });
            }
        });
        spawn_local(async move {
            let got = daemon::link_profile(&ask).await.map(|p| (ask, p));
            live.link_answer.update(|answer| {
                // Only for what is still asked.
                if let Some(answer) = answer.as_mut().filter(|a| a.ask == ask) {
                    answer.asking = false;
                    answer.got = Some(got);
                }
            });
        });
    });
    // Another radio, another link.
    Effect::new(move |_| {
        let on = live.link.with(|tool| tool.as_ref().map(|t| t.on));
        if on.is_some() && on != live.selected.get() {
            close(live);
        }
    });
    let escape = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && active(live) {
            close(live);
        }
    });
    on_cleanup(move || escape.remove());
    move || live.link.with(Option::is_some).then(|| view! { <Panel /> })
}

#[component]
fn Panel() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let both = move || {
        live.link
            .with(|t| t.as_ref().is_some_and(|t| t.a.is_some() && t.b.is_some()))
    };
    let hint = move || {
        live.link.with(|tool| {
            let tool = tool.as_ref()?;
            let (words, end) = match (tool.a, tool.b) {
                (None, _) => (t_string!(i18n, link_hint_place), End::A),
                (_, None) => (t_string!(i18n, link_hint_place), End::B),
                _ => (t_string!(i18n, link_hint_move), tool.next),
            };
            Some(words.replace("{end}", end.letter()))
        })
    };
    let swap = move |_| {
        live.link.update(|tool| {
            if let Some(tool) = tool {
                std::mem::swap(&mut tool.a, &mut tool.b);
                tool.heights.swap(0, 1);
                tool.gains.swap(0, 1);
            }
        });
    };
    let swap_said = move || t_string!(i18n, link_swap);
    let close_said = move || t_string!(i18n, link_close);
    // The radio's own node, for the end to place next: while it says where
    // it is, an end is still to place, and it is not the other.
    let own = move || {
        let num = live
            .status
            .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num))?;
        let place = live.nodes.with(|nodes| {
            let position = nodes.get(&num)?.position.as_ref()?;
            Some(LinkPlace {
                node: Some(num),
                lat: position.latitude,
                lon: position.longitude,
            })
        })?;
        // Not wanted with both placed, nor when it is one of them.
        let placed = live.link.with(|tool| {
            tool.as_ref().is_none_or(|t| {
                (t.a.is_some() && t.b.is_some())
                    || t.a.map(|a| a.node) == Some(Some(num))
                    || t.b.map(|b| b.node) == Some(Some(num))
            })
        });
        (!placed).then_some(place)
    };
    // On a phone, the sheet folds down to its head, for more of the map to
    // tap ends on: dragged by its head, down or up again, going with the
    // finger, and settling open or folded as it is let go; or its grip
    // tapped. Followed by the window, so its buttons still take taps; held
    // by the head once surely dragged, so the finger leaving it for the map
    // does not lose it.
    let folded = RwSignal::new(false);
    let sheet = NodeRef::<leptos::html::Section>::new();
    let head = NodeRef::<leptos::html::Header>::new();
    // How tall its head is, what a folded sheet leaves in sight.
    let head_px = RwSignal::new(0.0_f64);
    // While dragged, how far down from open it is, in pixels.
    let offset = RwSignal::new(None::<f64>);
    // The pointer dragging, where it was first pressed, how far down the
    // sheet folds, and whether it was folded then.
    let drag = StoredValue::new(None::<(i32, f64, f64, bool)>);
    // Whether the last press was a drag: its click on the grip is not a tap.
    let dragged = StoredValue::new(false);
    // How far down the sheet goes folded: all of it but its head.
    let measure = move || {
        let tall = |height: Option<i32>| f64::from(height.unwrap_or(0));
        let head_tall = tall(head.get_untracked().map(|h| h.offset_height()));
        head_px.set(head_tall);
        (tall(sheet.get_untracked().map(|s| s.offset_height())) - head_tall).max(0.0)
    };
    let on_down = move |ev: leptos::ev::PointerEvent| {
        if crate::phone::narrow() {
            let fold = measure();
            drag.set_value(Some((
                ev.pointer_id(),
                f64::from(ev.client_y()),
                fold,
                folded.get_untracked(),
            )));
            dragged.set_value(false);
        }
    };
    let moving = window_event_listener(leptos::ev::pointermove, move |ev| {
        let Some((id, start, fold, was_folded)) = drag.get_value() else {
            return;
        };
        if ev.pointer_id() != id {
            return;
        }
        let by = f64::from(ev.client_y()) - start;
        if by.abs() > HELD_PULL && !dragged.get_value() {
            dragged.set_value(true);
            if let Some(head) = head.get_untracked() {
                let _ = head.set_pointer_capture(id);
            }
        }
        if dragged.get_value() {
            let from = if was_folded { fold } else { 0.0 };
            offset.set(Some((from + by).clamp(0.0, fold)));
        }
    });
    let ending = move || {
        let Some((_, _, fold, was_folded)) = drag.get_value() else {
            return;
        };
        drag.set_value(None);
        if let Some(at) = offset.get_untracked() {
            if was_folded {
                folded.set(at > fold - FOLD_PULL);
            } else {
                folded.set(at > FOLD_PULL);
            }
        }
        offset.set(None);
    };
    let up = window_event_listener(leptos::ev::pointerup, move |_| ending());
    let cancel = window_event_listener(leptos::ev::pointercancel, move |_| ending());
    on_cleanup(move || {
        moving.remove();
        up.remove();
        cancel.remove();
    });
    // What a folded sheet leaves in sight; and, while dragged, where it is.
    let placed = move || {
        let mut style = format!("--link-head: {:.0}px", head_px.get());
        if let Some(at) = offset.get() {
            style.push_str(&format!("; transform: translateY({at:.0}px)"));
        }
        style
    };
    let grip_said = move || {
        if folded.get() {
            t_string!(i18n, link_unfold)
        } else {
            t_string!(i18n, link_fold)
        }
    };
    view! {
        <section
            class="link-panel"
            class:folded=move || folded.get()
            class:dragging=move || offset.get().is_some()
            style=placed
            node_ref=sheet
            aria-label=move || t_string!(i18n, link_tool)
        >
            <header node_ref=head on:pointerdown=on_down>
                <button
                    type="button"
                    class="link-grip"
                    aria-expanded=move || (!folded.get()).to_string()
                    title=grip_said
                    aria-label=grip_said
                    on:click=move |_| {
                        if !dragged.get_value() {
                            // Measured first: how much of it stays in sight.
                            measure();
                            folded.update(|f| *f = !*f);
                        }
                        dragged.set_value(false);
                    }
                ></button>
                <h2>{t!(i18n, link_tool)}</h2>
                <div class="link-ends">
                    <EndChip end=End::A />
                    <button
                        type="button"
                        class="icon-button"
                        disabled=move || !both()
                        title=swap_said
                        aria-label=swap_said
                        inner_html=SWAP
                        on:click=swap
                    ></button>
                    <EndChip end=End::B />
                </div>
                <button
                    type="button"
                    class="icon-button link-close"
                    title=close_said
                    aria-label=close_said
                    inner_html=CLOSE
                    on:click=move |_| close(live)
                ></button>
            </header>
            // Folded away, out of reach.
            <div class="link-body" inert=move || folded.get()>
                <div class="link-hint">
                    <p class="dim">{hint}</p>
                    {move || {
                        own()
                            .map(|place| {
                                view! {
                                    <button
                                        type="button"
                                        class="link-own"
                                        on:click=move |_| put(live, place)
                                    >
                                        {t!(i18n, link_own)}
                                    </button>
                                }
                            })
                    }}
                </div>
                <Outcome />
                <Params />
            </div>
        </section>
    }
}

/// An end as placed: its letter, and the node's name or where it is; tapped,
/// the one a tap on the map moves.
#[component]
fn EndChip(end: End) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let place = move || {
        live.link.with(|tool| {
            let tool = tool.as_ref()?;
            match end {
                End::A => tool.a,
                End::B => tool.b,
            }
        })
    };
    let next = move || {
        live.link.with(|tool| {
            tool.as_ref()
                .is_some_and(|t| t.a.is_some() && t.b.is_some() && t.next == end)
        })
    };
    let name = move || match place() {
        None => t_string!(i18n, link_unplaced).to_owned(),
        Some(LinkPlace {
            node: Some(num), ..
        }) => crate::chat::title(live, Peer::Node { node: num }),
        Some(place) => format!("{:.4}, {:.4}", place.lat, place.lon),
    };
    let clear_said = move || t_string!(i18n, link_clear_end).replace("{end}", end.letter());
    view! {
        <div class="link-end" class:next=next class:unplaced=move || place().is_none()>
            <button
                type="button"
                class="link-end-pick"
                title=move || t_string!(i18n, link_move_end).replace("{end}", end.letter())
                on:click=move |_| live.link.update(|tool| {
                    if let Some(tool) = tool {
                        tool.next = end;
                    }
                })
            >
                <span class="mc-link-end">{end.letter()}</span>
                <span class="name">{name}</span>
            </button>
            // Cleared, the next tap places it again.
            <Show when=move || place().is_some()>
                <button
                    type="button"
                    class="link-end-clear"
                    title=clear_said
                    aria-label=clear_said
                    inner_html=CLOSE
                    on:click=move |_| live.link.update(|tool| {
                        if let Some(tool) = tool {
                            match end {
                                End::A => tool.a = None,
                                End::B => tool.b = None,
                            }
                            tool.next = end;
                        }
                    })
                ></button>
            </Show>
        </div>
    }
}

/// What came of the link: its profile, how likely it is and why; or why
/// nothing did.
#[component]
fn Outcome() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    move || {
        let (asking, got) = live
            .link_answer
            .with(|a| a.as_ref().map(|a| (a.asking, a.got.clone())))?;
        let view = match got {
            None => view! { <p class="link-asking dim">{t!(i18n, link_asking)}</p> }.into_any(),
            Some(Err(failure)) => view! {
                <p class="note bad">{failed(i18n, &failure)}</p>
            }
            .into_any(),
            Some(Ok((asked, profile))) => view! {
                <div class="link-outcome" class:stale=asking>
                    <VerdictLine profile=profile.clone() />
                    <ProfileChart profile=profile.clone() wavelength=asked.radio.wavelength_m() />
                    <Facts profile />
                    <p class="link-note dim">{t!(i18n, link_note)}</p>
                </div>
            }
            .into_any(),
        };
        Some(view)
    }
}

/// How likely the link is, in words and colour, with its margin.
#[component]
fn VerdictLine(profile: LinkProfile) -> impl IntoView {
    let i18n = use_i18n();
    let margin = profile.margin_db();
    let verdict = Verdict::of(margin);
    view! {
        <p class=format!("link-verdict {}", verdict.class())>
            <i aria-hidden="true"></i>
            <strong>{move || verdict.said(i18n)}</strong>
            <span>
                {move || t_string!(i18n, link_margin_of).replace("{db}", &format!("{margin:+.1}"))}
            </span>
        </p>
    }
}

/// Each thing worked out, named.
#[component]
fn Facts(profile: LinkProfile) -> impl IntoView {
    let i18n = use_i18n();
    let fact = |name: String, value: String, more: Option<String>| {
        view! {
            <div>
                <dt>{name}</dt>
                <dd>{value}{more.map(|more| view! { <small>{more}</small> })}</dd>
            </div>
        }
    };
    move || {
        let p = &profile;
        let mode = match p.mode {
            LinkMode::LineOfSight => t_string!(i18n, link_mode_los),
            LinkMode::Diffraction => t_string!(i18n, link_mode_diffraction),
            LinkMode::Troposcatter => t_string!(i18n, link_mode_troposcatter),
        };
        view! {
            <dl class="link-facts">
                {fact(
                    t_string!(i18n, link_distance).to_owned(),
                    length(p.distance_m),
                    Some(format!("A→B {:.0}° · B→A {:.0}°", p.bearing, p.back_bearing)),
                )}
                {if p.clearance < 0.0 {
                    fact(
                        t_string!(i18n, link_clearance).to_owned(),
                        t_string!(i18n, link_obstructed).to_owned(),
                        Some(
                            t_string!(i18n, link_obstructed_by)
                                .replace("{m}", &format!("{:.0}", -room_at(p, p.clearance_at_m)))
                                .replace("{at}", &length(p.clearance_at_m)),
                        ),
                    )
                } else {
                    fact(
                        t_string!(i18n, link_clearance).to_owned(),
                        format!("{:.0} %", p.clearance * 100.0),
                        Some(
                            t_string!(i18n, link_clearance_at)
                                .replace("{at}", &length(p.clearance_at_m))
                                .replace("{clear}", &format!("{:.0}", FRESNEL_CLEAR * 100.0)),
                        ),
                    )
                }}
                {fact(
                    t_string!(i18n, link_loss).to_owned(),
                    format!("{:.1} dB", p.loss_db),
                    Some(
                        t_string!(i18n, link_free_space)
                            .replace("{db}", &format!("{:.1}", p.free_space_db)),
                    ),
                )}
                {fact(t_string!(i18n, link_mode).to_owned(), mode.to_owned(), None)}
                {fact(
                    t_string!(i18n, link_received).to_owned(),
                    format!("{:.1} dBm", p.received_dbm),
                    Some(
                        t_string!(i18n, link_sensitivity)
                            .replace("{dbm}", &format!("{:.1}", p.sensitivity_dbm)),
                    ),
                )}
            </dl>
        }
    }
}

/// The chart's own width and height, stretched to its box.
const W: f64 = 1000.0;
const H: f64 = 100.0;

/// The ground between the ends, with the line from one antenna to the other
/// and the first Fresnel zone around it; what is under the pointer, said.
#[component]
fn ProfileChart(profile: LinkProfile, wavelength: f64) -> impl IntoView {
    let i18n = use_i18n();
    let ground = profile.ground.clone();
    let count = ground.len();
    if count < 2 {
        return ().into_any();
    }
    let distance = profile.distance_m;
    let (from, to) = (profile.from_antenna_m, profile.to_antenna_m);
    let fraction = move |index: usize| index as f64 / (count - 1) as f64;
    let line = move |f: f64| from + (to - from) * f;
    // The first zone's radius there: none at the ends.
    let radius = move |f: f64| {
        let near = f * distance;
        (wavelength * near * (distance - near) / distance)
            .max(0.0)
            .sqrt()
    };
    let lowest = ground.iter().copied().fold(f64::INFINITY, f64::min);
    let highest = (0..count)
        .map(|i| ground[i].max(line(fraction(i)) + radius(fraction(i))))
        .fold(f64::NEG_INFINITY, f64::max);
    let pad = ((highest - lowest) * 0.08).max(5.0);
    let (lo, hi) = (lowest - pad, highest + pad);
    let x = move |f: f64| f * W;
    let y = move |v: f64| H - (v - lo) / (hi - lo) * H;
    let points = |values: &mut dyn Iterator<Item = (f64, f64)>| {
        values
            .map(|(f, v)| format!("{:.1},{:.2}", x(f), y(v)))
            .collect::<Vec<_>>()
            .join(" L")
    };
    let terrain = format!(
        "M0,{H} L{} L{W},{H} Z",
        points(&mut ground.iter().enumerate().map(|(i, &v)| (fraction(i), v)))
    );
    let upper = points(&mut (0..count).map(|i| {
        let f = fraction(i);
        (f, line(f) + radius(f))
    }));
    let lower = points(&mut (0..count).rev().map(|i| {
        let f = fraction(i);
        (f, line(f) - radius(f))
    }));
    let band = format!("M{upper} L{lower} Z");
    let lower_edge = format!(
        "M{}",
        points(&mut (0..count).map(|i| {
            let f = fraction(i);
            (f, line(f) - radius(f))
        }))
    );
    let sight = format!("M0,{:.2} L{W},{:.2}", y(from), y(to));
    // The tightest spot, marked.
    let tight = (profile.clearance_at_m / distance).clamp(0.0, 1.0);
    let tight_at = {
        let index = ((tight * (count - 1) as f64).round() as usize).min(count - 1);
        ground[index]
    };
    let tight_style = format!(
        "left: {:.2}%; top: {:.2}%",
        tight * 100.0,
        y(tight_at) / H * 100.0
    );
    let hover = RwSignal::new(None::<f64>);
    let plot = NodeRef::<leptos::html::Div>::new();
    let on_move = move |ev: leptos::ev::PointerEvent| {
        if let Some(plot) = plot.get_untracked() {
            let rect = plot.get_bounding_client_rect();
            let f = (f64::from(ev.client_x()) - rect.left()) / rect.width();
            hover.set(Some(f.clamp(0.0, 1.0)));
        }
    };
    let under = move || {
        let f = hover.get()?;
        let index = ((f * (count - 1) as f64).round() as usize).min(count - 1);
        let f = fraction(index);
        let room = line(f) - ground[index];
        let zones = radius(f);
        let room_said = if zones > 0.0 {
            format!("{room:.0} m · {:.0} %", room / zones * 100.0)
        } else {
            format!("{room:.0} m")
        };
        Some((f, ground[index], line(f), room_said))
    };
    let mid = length(distance / 2.0);
    view! {
        <figure class="chart link-profile">
            <div class="frame">
                <div class="scale" aria-hidden="true">
                    <span>{format!("{hi:.0} m")}</span>
                    <span>{format!("{lo:.0} m")}</span>
                </div>
                <div
                    class="plot"
                    node_ref=plot
                    on:pointermove=on_move
                    on:pointerdown=on_move
                    on:pointerleave=move |_| hover.set(None)
                >
                    <svg
                        viewBox=format!("0 0 {W} {H}")
                        preserveAspectRatio="none"
                        role="img"
                        aria-label=move || t_string!(i18n, link_profile)
                    >
                        <line class="grid" x1="0" x2="1000" y1="50" y2="50"></line>
                        <path class="link-band" d=band></path>
                        <path class="link-band-edge" d=lower_edge></path>
                        <path class="link-ground" d=terrain></path>
                        <path class="line line-0" d=sight></path>
                    </svg>
                    <span class="link-tight" style=tight_style aria-hidden="true"></span>
                    {move || {
                        under()
                            .map(|(f, ground, line, room)| {
                                let left = format!("left: {:.2}%", f * 100.0);
                                let side = if f > 0.5 { "tip left" } else { "tip right" };
                                view! {
                                    <div class="cursor" style=left.clone()></div>
                                    <div class=side style=left>
                                        <span class="when">{length(f * distance)}</span>
                                        <span class="row">
                                            <i class="swatch link-ground-key"></i>
                                            {move || t_string!(i18n, link_terrain)}
                                            <strong>{format!("{ground:.0} m")}</strong>
                                        </span>
                                        <span class="row">
                                            <i class="swatch line-0"></i>
                                            {move || t_string!(i18n, link_sight)}
                                            <strong>{format!("{line:.0} m")}</strong>
                                        </span>
                                        <span class="row">
                                            {move || t_string!(i18n, link_room)}
                                            <strong>{room}</strong>
                                        </span>
                                    </div>
                                }
                            })
                    }}
                </div>
                <div class="times" aria-hidden="true">
                    <span>"A"</span>
                    <span>{mid}</span>
                    <span>"B"</span>
                </div>
            </div>
            <div class="legend">
                <span class="legend-key">
                    <i class="swatch link-ground-key"></i>
                    {t!(i18n, link_terrain)}
                </span>
                <span class="legend-key">
                    <i class="swatch line-0"></i>
                    {t!(i18n, link_sight)}
                </span>
                <span class="legend-key">
                    <i class="swatch link-band-key"></i>
                    {t!(i18n, link_fresnel)}
                </span>
                <span class="legend-key">
                    <i class="link-tight-key"></i>
                    {t!(i18n, link_tightest)}
                </span>
            </div>
        </figure>
    }
    .into_any()
}

/// What the link is worked out with, folded away: each antenna's height and
/// gain, and how the radio sends.
#[component]
fn Params() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let read = move |get: fn(&LinkTool) -> Option<f64>| {
        move || {
            live.link
                .with(|t| t.as_ref().and_then(get))
                .map(|v| format!("{}", (v * 1000.0).round() / 1000.0))
                .unwrap_or_default()
        }
    };
    let write = move |set: fn(&mut LinkTool, f64)| {
        move |ev: leptos::ev::Event| {
            let Ok(value) = event_target_value(&ev)
                .trim()
                .replace(',', ".")
                .parse::<f64>()
            else {
                // Put back as it was.
                live.link.update(|_| {});
                return;
            };
            if !value.is_finite() {
                live.link.update(|_| {});
                return;
            }
            live.link.update(|tool| {
                if let Some(tool) = tool {
                    set(tool, value);
                }
            });
        }
    };
    let no_radio = move || {
        live.link
            .with(|t| t.as_ref().is_some_and(|t| t.radio.is_none()))
    };
    macro_rules! field {
        ($key:ident, $step:literal, $get:expr, $set:expr) => {
            view! {
                <label>
                    <span>{t!(i18n, $key)}</span>
                    <input
                        type="number"
                        inputmode="decimal"
                        step=$step
                        prop:value=read($get)
                        on:change=write($set)
                    />
                </label>
            }
        };
        ($key:ident, $step:literal, $get:expr, $set:expr, radio) => {
            view! {
                <label>
                    <span>{t!(i18n, $key)}</span>
                    <input
                        type="number"
                        inputmode="decimal"
                        step=$step
                        disabled=no_radio
                        prop:value=read($get)
                        on:change=write($set)
                    />
                </label>
            }
        };
    }
    view! {
        <details class="link-params">
            <summary>{t!(i18n, link_params)}</summary>
            <div class="link-param-grid">
                {field!(link_height_a, "0.5", |t| Some(t.heights[0]), |t, v| t.heights[0] = v)}
                {field!(link_height_b, "0.5", |t| Some(t.heights[1]), |t, v| t.heights[1] = v)}
                {field!(link_gain_a, "0.5", |t| Some(t.gains[0]), |t, v| t.gains[0] = v)}
                {field!(link_gain_b, "0.5", |t| Some(t.gains[1]), |t, v| t.gains[1] = v)}
                {field!(
                    link_frequency, "0.001",
                    |t| t.radio.map(|r| r.frequency_mhz),
                    |t, v| if let Some(r) = &mut t.radio { r.frequency_mhz = v },
                    radio
                )}
                {field!(
                    link_power, "1",
                    |t| t.radio.map(|r| r.tx_power_dbm),
                    |t, v| if let Some(r) = &mut t.radio { r.tx_power_dbm = v },
                    radio
                )}
                {field!(
                    link_spreading_factor, "1",
                    |t| t.radio.map(|r| f64::from(r.spreading_factor)),
                    |t, v| if let Some(r) = &mut t.radio {
                        r.spreading_factor = v.round().clamp(5.0, 12.0) as u8;
                    },
                    radio
                )}
                {field!(
                    link_bandwidth, "0.01",
                    |t| t.radio.map(|r| r.bandwidth_khz),
                    |t, v| if let Some(r) = &mut t.radio { r.bandwidth_khz = v },
                    radio
                )}
            </div>
        </details>
    }
}
