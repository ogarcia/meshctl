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
use meshctl_api::link::{
    Coverage, CoverageAsk, CoverageChange, FRESNEL_CLEAR, LinkAsk, LinkEnd, LinkMode, LinkParams,
    LinkProfile, LinkRadio,
};
use meshctl_api::{ErrorCode, Peer, RadioId, RadioKind};

/// An antenna's height above the ground taken at first, in metres: a radio
/// held in the hand.
const STOCK_HEIGHT: f64 = 1.0;

/// Its gain, in dBi, with what its cable loses taken off: a stock whip, as
/// it comes with a board, rarely tuned well, or one inside it, does worse
/// than the 2 dBi said of it.
const STOCK_GAIN: f64 = 0.0;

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
const GOOD_MARGIN: f64 = meshctl_api::link::MARGIN_GOOD_DB;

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
    /// How the radio sends, as its settings say, once read: what is taken
    /// where it was not changed.
    pub radio: Option<LinkRadio>,
    /// Which end a tap moves once both are placed.
    pub next: End,
    /// What is worked out: the link between two ends, or the coverage
    /// around A, its antenna, heard with B's.
    pub mode: Mode,
}

/// What the tool works out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Sight,
    Coverage,
}

impl LinkTool {
    /// What to ask the daemon, once both ends are placed and the radio read.
    fn ask(&self, params: &LinkParams) -> Option<LinkAsk> {
        if self.mode != Mode::Sight {
            return None;
        }
        Some(LinkAsk {
            from: end(self.a?, params, End::A),
            to: end(self.b?, params, End::B),
            radio: radio(self.radio?, params),
        })
    }
}

/// An end's antenna, where it is placed: its height and gain as changed,
/// else the usual.
fn end(place: LinkPlace, params: &LinkParams, end: End) -> LinkEnd {
    let (height, gain) = match end {
        End::A => (params.height_a_m, params.gain_a_dbi),
        End::B => (params.height_b_m, params.gain_b_dbi),
    };
    LinkEnd {
        latitude: place.lat,
        longitude: place.lon,
        height_m: height.unwrap_or(STOCK_HEIGHT),
        gain_dbi: gain.unwrap_or(STOCK_GAIN),
    }
}

/// How the radio sends: as changed, else as its settings say.
fn radio(read: LinkRadio, params: &LinkParams) -> LinkRadio {
    LinkRadio {
        frequency_mhz: params.frequency_mhz.unwrap_or(read.frequency_mhz),
        tx_power_dbm: params.tx_power_dbm.unwrap_or(read.tx_power_dbm),
        spreading_factor: params.spreading_factor.unwrap_or(read.spreading_factor),
        bandwidth_khz: params.bandwidth_khz.unwrap_or(read.bandwidth_khz),
    }
}

/// What a radio's links are worked out with, where changed.
fn params_of(live: Live, radio: RadioId) -> LinkParams {
    live.radios.with(|radios| {
        radios
            .iter()
            .flatten()
            .find(|r| r.id == radio)
            .map(|r| r.link_params)
            .unwrap_or_default()
    })
}

/// Changes what a radio's links are worked out with, here at once and in
/// the daemon, kept for the next time and every other browser.
fn keep_params(live: Live, radio: RadioId, change: impl FnOnce(&mut LinkParams)) {
    let mut params = untrack(|| params_of(live, radio));
    change(&mut params);
    if !params.sound() {
        // Put back as it was.
        live.radios.update(|_| {});
        return;
    }
    live.radios.update(|radios| {
        if let Some(r) = radios.iter_mut().flatten().find(|r| r.id == radio) {
            r.link_params = params;
        }
    });
    spawn_local(async move {
        let _ = daemon::set_link_params(radio, &params).await;
    });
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

thread_local! {
    /// A line of sight left with an end placed, taken up again as the tool
    /// is opened anew for the same radio.
    static LEFT: std::cell::RefCell<Option<LinkTool>> = const { std::cell::RefCell::new(None) };
}

/// Starts working one out: the line of sight left with an end placed, if
/// any, as it was; else a coverage, with no antenna placed yet, and with
/// how the radio sends as its settings say.
pub fn open(live: Live) {
    untrack(|| {
        let Some(radio) = live.selected.get() else {
            return;
        };
        live.map_pick.set(None);
        live.link_answer.set(None);
        if let Some(left) = LEFT.take().filter(|t| t.on == radio) {
            live.link.set(Some(left));
            return;
        }
        live.link.set(Some(LinkTool {
            on: radio,
            a: None,
            b: None,
            radio: None,
            next: End::A,
            mode: Mode::Coverage,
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

/// Stops working it out: a line of sight with an end placed left for the
/// next time.
pub fn close(live: Live) {
    let left = live
        .link
        .get_untracked()
        .filter(|t| t.mode == Mode::Sight && (t.a.is_some() || t.b.is_some()));
    LEFT.set(left);
    live.link.set(None);
    live.link_answer.set(None);
}

/// Puts an end there: the one not placed yet, or the one to move.
fn put(live: Live, place: LinkPlace) {
    live.link.update(|tool| {
        let Some(tool) = tool else {
            return;
        };
        // A coverage has only its antenna, A.
        let end = match (tool.mode, tool.a, tool.b) {
            (Mode::Coverage, ..) | (_, None, _) => End::A,
            (_, _, None) => End::B,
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
        // A coverage's antenna only: B is how it is heard, anywhere.
        let b = (tool.mode == Mode::Sight).then_some(tool.b).flatten();
        Some((tool.a, b))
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

/// Reads the coverages kept, once: as the map is first opened.
pub fn read_coverages(live: Live) {
    if live.coverages.with_untracked(Option::is_some) {
        return;
    }
    spawn_local(async move {
        if let Ok(coverages) = daemon::coverages().await {
            live.coverages.set(Some(coverages));
        }
    });
}

thread_local! {
    /// The coverages whose images are being read.
    static READING: std::cell::RefCell<std::collections::BTreeSet<i64>> =
        std::cell::RefCell::default();
}

/// Reads a coverage's image, once, for the browser to have it at an
/// address of its own.
fn read_image(live: Live, id: i64) {
    if !READING.with(|r| r.borrow_mut().insert(id)) {
        return;
    }
    spawn_local(async move {
        let url = daemon::coverage_image(id).await.ok().and_then(|png| {
            let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(png.as_slice()));
            let options = web_sys::BlobPropertyBag::new();
            options.set_type("image/png");
            let blob =
                web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options).ok()?;
            web_sys::Url::create_object_url_with_blob(&blob).ok()
        });
        match url {
            Some(url) => live.coverage_urls.update(|urls| {
                urls.insert(id, url);
            }),
            // Read again when next wanted.
            None => {
                READING.with(|r| r.borrow_mut().remove(&id));
            }
        }
    });
}

/// What the map draws of the coverages shown, as JSON: whether they are
/// alone on it, and those whose images are read, each with where its
/// antenna is unless that is left out; the others' asked for meanwhile.
pub fn coverage_drawing(live: Live) -> String {
    let shown: Vec<Coverage> = live
        .coverages
        .with(|all| all.iter().flatten().filter(|c| c.shown).cloned().collect());
    let sites = live.preferences.with(|p| !p.coverage_sites_hidden);
    let drawn: Vec<serde_json::Value> = live.coverage_urls.with(|urls| {
        shown
            .iter()
            .filter_map(|c| {
                let Some(url) = urls.get(&c.id) else {
                    untrack(|| read_image(live, c.id));
                    return None;
                };
                Some(serde_json::json!({
                    "url": url,
                    "south": c.south,
                    "west": c.west,
                    "north": c.north,
                    "east": c.east,
                    "name": c.ask.name,
                    "site": sites.then_some([c.ask.site.latitude, c.ask.site.longitude]),
                }))
            })
            .collect()
    });
    // The nodes away while a coverage is shown, if so preferred; never while
    // a line of sight is worked out, whose ends may be nodes.
    let sight = live
        .link
        .with(|t| t.as_ref().is_some_and(|t| t.mode == Mode::Sight));
    let alone = !shown.is_empty() && !sight && live.preferences.with(|p| p.coverage_nodes_hidden);
    serde_json::to_string(&serde_json::json!({ "alone": alone, "shown": drawn }))
        .unwrap_or_default()
}

/// Forgets a coverage, here and in the daemon, its image's address let go.
fn forget_coverage(live: Live, id: i64) {
    live.coverages.update(|all| {
        if let Some(all) = all {
            all.retain(|c| c.id != id);
        }
    });
    if let Some(url) = live
        .coverage_urls
        .try_update(|urls| urls.remove(&id))
        .flatten()
    {
        let _ = web_sys::Url::revoke_object_url(&url);
    }
    READING.with(|r| r.borrow_mut().remove(&id));
    spawn_local(async move {
        let _ = daemon::forget_coverage(id).await;
    });
}

/// Takes the map to a coverage, all of it.
fn go_to(coverage: &Coverage) {
    let area = serde_json::json!({
        "south": coverage.south,
        "west": coverage.west,
        "north": coverage.north,
        "east": coverage.east,
    });
    crate::map::map_area(&area.to_string());
}

/// Shows a coverage on the map, or hides it.
fn show_coverage(live: Live, id: i64, shown: bool) {
    live.coverages.update(|all| {
        if let Some(c) = all.iter_mut().flatten().find(|c| c.id == id) {
            c.shown = shown;
        }
    });
    spawn_local(async move {
        let change = CoverageChange {
            shown: Some(shown),
            ..CoverageChange::default()
        };
        let _ = daemon::change_coverage(id, &change).await;
    });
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
const TRASH: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/trash.svg");

/// In the map's menu: opens the tool, on the coverages unless a line of
/// sight was left with an end placed; or closes it. In the accent while it
/// is open or a coverage is shown.
#[component]
pub fn LinkButton() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let open_now = move || live.link.with(Option::is_some);
    let said = move || t_string!(i18n, link_tool);
    view! {
        <button
            type="button"
            class="map-link-toggle"
            class:on=move || open_now() || coverage_shown(live)
            aria-pressed=move || open_now().to_string()
            title=said
            aria-label=said
            inner_html=TOWER
            on:click=move |_| {
                if active(live) {
                    close(live);
                } else {
                    open(live);
                    // Into the panel, for the keyboard to go on there.
                    focus_once_drawn(".link-modes button.on");
                }
            }
        ></button>
    }
}

/// Puts the focus on the first element the selector finds, once drawn.
fn focus_once_drawn(selector: &'static str) {
    request_animation_frame(move || {
        let found = document()
            .query_selector(selector)
            .ok()
            .flatten()
            .and_then(|e| wasm_bindgen::JsCast::dyn_into::<web_sys::HtmlElement>(e).ok());
        if let Some(element) = found {
            let _ = element.focus();
        }
    });
}

/// Whether some coverage is shown on the map.
pub fn coverage_shown(live: Live) -> bool {
    live.coverages
        .with(|all| all.iter().flatten().any(|c| c.shown))
}

/// The colours of the coverages shown, in the map's legend; with the SNR
/// each is, where those shown were worked out with one spreading factor.
#[component]
pub fn CoverageLegend() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let floor = move || {
        live.coverages.with(|all| {
            let mut floors = all
                .iter()
                .flatten()
                .filter(|c| c.shown)
                .map(|c| c.ask.radio.snr_floor_db());
            let first = floors.next()?;
            floors.all(|f| f == first).then_some(first)
        })
    };
    view! {
        <span><i class="coverage-fair"></i>{t!(i18n, coverage_fair)}{snr_said(i18n, floor, Band::Fair)}</span>
        <span><i class="coverage-good"></i>{t!(i18n, coverage_good)}{snr_said(i18n, floor, Band::Good)}</span>
        <span><i class="coverage-roomy"></i>{t!(i18n, coverage_roomy)}{snr_said(i18n, floor, Band::Roomy)}</span>
    }
}

/// A coverage's colours, by how much margin each is.
#[derive(Clone, Copy)]
enum Band {
    Fair,
    Good,
    Roomy,
}

/// The SNR a band of a coverage's colours is, as the radios show it: the
/// margin over the lowest SNR read at the spreading factor; nothing if
/// that is not known.
fn snr_said(
    i18n: I18nContext<Locale>,
    floor: impl Fn() -> Option<f64> + Send + Sync + 'static,
    band: Band,
) -> impl IntoView {
    let signed = |db: f64| {
        let text = format!("{:+.1}", db);
        text.strip_suffix(".0").map_or(text.clone(), str::to_owned)
    };
    move || {
        let floor = floor()?;
        let good = meshctl_api::link::MARGIN_GOOD_DB;
        let roomy = meshctl_api::link::MARGIN_ROOMY_DB;
        let text = match band {
            Band::Fair => t_string!(i18n, coverage_snr_range)
                .replace("{from}", &signed(floor))
                .replace("{to}", &signed(floor + good)),
            Band::Good => t_string!(i18n, coverage_snr_range)
                .replace("{from}", &signed(floor + good))
                .replace("{to}", &signed(floor + roomy)),
            Band::Roomy => {
                t_string!(i18n, coverage_snr_from).replace("{from}", &signed(floor + roomy))
            }
        };
        Some(view! { <small class="coverage-snr">{text}</small> })
    }
}

/// Over the map's foot, while a link is worked out: its ends, what lies
/// between them and what gets across, and what it is worked out with.
#[component]
pub fn LinkPanel() -> impl IntoView {
    let live = expect_context::<Live>();
    // Asked again as anything it is worked out with changes; not again for
    // what was already answered, as when the map is come back to.
    let ask = Memo::new(move |_| {
        live.link.with(|tool| {
            let tool = tool.as_ref()?;
            tool.ask(&params_of(live, tool.on))
        })
    });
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
            if tool.mode == Mode::Coverage {
                return Some(
                    if tool.a.is_some() {
                        t_string!(i18n, link_hint_site_move)
                    } else {
                        t_string!(i18n, link_hint_site)
                    }
                    .to_owned(),
                );
            }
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
            }
        });
        // Each antenna goes with its end.
        if let Some(radio) = untrack(|| live.link.with(|t| t.as_ref().map(|t| t.on))) {
            keep_params(live, radio, |p| {
                std::mem::swap(&mut p.height_a_m, &mut p.height_b_m);
                std::mem::swap(&mut p.gain_a_dbi, &mut p.gain_b_dbi);
            });
        }
    };
    let swap_said = move || t_string!(i18n, link_swap);
    let coverage = move || coverage_mode(live);
    // A coverage being worked out, and why the last could not be.
    let working = RwSignal::new(false);
    let failure = RwSignal::new(None::<Failure>);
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
        // Not wanted with both placed, nor when it is one of them; for a
        // coverage, with its antenna placed, or its own coverage kept.
        let kept = live
            .coverages
            .with(|all| all.iter().flatten().any(|c| c.ask.node == Some(num)));
        let placed = live.link.with(|tool| {
            tool.as_ref().is_none_or(|t| {
                (t.mode == Mode::Coverage && (t.a.is_some() || kept))
                    || (t.a.is_some() && t.b.is_some())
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
                <ModeTabs />
                <div class="link-ends">
                    <EndChip end=End::A />
                    <Show when=coverage>
                        <CoverageWork working=working failure=failure />
                    </Show>
                    <Show when=move || !coverage()>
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
                    </Show>
                </div>
                <button
                    type="button"
                    class="icon-button link-close"
                    title=close_said
                    aria-label=close_said
                    inner_html=CLOSE
                    on:click=move |_| {
                        close(live);
                        // Back to what opened it, not lost with the panel.
                        focus_once_drawn(".map-link-toggle, .map-menu-toggle");
                    }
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
                {move || {
                    if coverage() {
                        view! {
                            {move || {
                                failure
                                    .get()
                                    .map(|f| view! { <p class="note bad">{failed(i18n, &f)}</p> })
                            }}
                            <CoverageKey />
                            <CoverageList />
                        }
                            .into_any()
                    } else {
                        view! { <Outcome /> }.into_any()
                    }
                }}
                // Last, as what is worked out with is the least looked at.
                <Params />
            </div>
        </section>
    }
}

/// Whether the tool works out a coverage.
fn coverage_mode(live: Live) -> bool {
    live.link
        .with(|t| t.as_ref().is_some_and(|t| t.mode == Mode::Coverage))
}

/// What the tool works out, picked: a link, or a coverage.
#[component]
fn ModeTabs() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let tab = move |mode: Mode, label: &'static str| {
        let on = move || {
            live.link
                .with(|t| t.as_ref().is_some_and(|t| t.mode == mode))
        };
        view! {
            <button
                type="button"
                role="tab"
                class:on=on
                aria-selected=move || on().to_string()
                on:click=move |_| live.link.update(|tool| {
                    if let Some(tool) = tool {
                        tool.mode = mode;
                    }
                })
            >
                {label}
            </button>
        }
    };
    view! {
        <div class="link-modes" role="tablist">
            {move || tab(Mode::Coverage, t_string!(i18n, link_coverage))}
            {move || tab(Mode::Sight, t_string!(i18n, link_sight))}
        </div>
    }
}

/// The colours of a coverage, said.
#[component]
fn CoverageKey() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    // As the coverage to work out would be: the radio as changed, or read.
    let floor = move || {
        live.link.with(|tool| {
            let tool = tool.as_ref()?;
            Some(radio(tool.radio?, &params_of(live, tool.on)).snr_floor_db())
        })
    };
    view! {
        <div class="coverage-key">
            <span><i class="fair"></i>{t!(i18n, coverage_fair)}{snr_said(i18n, floor, Band::Fair)}</span>
            <span><i class="good"></i>{t!(i18n, coverage_good)}{snr_said(i18n, floor, Band::Good)}</span>
            <span><i class="roomy"></i>{t!(i18n, coverage_roomy)}{snr_said(i18n, floor, Band::Roomy)}</span>
        </div>
    }
}

/// Works out the coverage around the antenna placed, with what the tool
/// has; kept and shown once done. Beside the antenna: whether it is under
/// way, and why it failed, are said under it.
#[component]
fn CoverageWork(working: RwSignal<bool>, failure: RwSignal<Option<Failure>>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let ask = move || {
        live.link.with(|tool| {
            let tool = tool.as_ref()?;
            let site = tool.a?;
            let name = match site.node {
                Some(num) => crate::chat::title(live, Peer::Node { node: num }),
                None => format!("{:.4}, {:.4}", site.lat, site.lon),
            };
            let params = params_of(live, tool.on);
            let receiver = end(site, &params, End::B);
            Some(CoverageAsk {
                name,
                node: site.node,
                site: end(site, &params, End::A),
                radius_m: params.radius_m,
                receiver_height_m: receiver.height_m,
                receiver_gain_dbi: receiver.gain_dbi,
                radio: radio(tool.radio?, &params),
            })
        })
    };
    let work = move |_| {
        let Some(ask) = untrack(ask) else {
            return;
        };
        working.set(true);
        failure.set(None);
        spawn_local(async move {
            match daemon::work_out_coverage(&ask).await {
                Ok(coverage) => {
                    go_to(&coverage);
                    live.coverages.update(|all| {
                        all.get_or_insert_with(Vec::new).insert(0, coverage);
                    });
                }
                Err(err) => failure.set(Some(err)),
            }
            working.set(false);
        });
    };
    view! {
        <button
            type="button"
            class="primary coverage-work"
            disabled=move || working.get() || ask().is_none()
            on:click=work
        >
            {move || {
                if working.get() {
                    t_string!(i18n, coverage_working)
                } else {
                    t_string!(i18n, coverage_work)
                }
            }}
        </button>
    }
}

/// The coverages kept, each shown on the map or not, and forgotten; over
/// them, whether the nodes stay on the map with them, and the antennas'
/// marks.
#[component]
fn CoverageList() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    // The row slid open to delete it, one at most.
    let open = RwSignal::new(None::<i64>);
    // Whether the first row is yet to peek, here.
    let peek = StoredValue::new(true);
    let nodes = Signal::derive(move || live.preferences.with(|p| !p.coverage_nodes_hidden));
    let sites = Signal::derive(move || live.preferences.with(|p| !p.coverage_sites_hidden));
    view! {
        <section class="coverage-list">
            <div class="coverage-list-head">
                <h3>{t!(i18n, coverage_kept)}</h3>
                <label class="coverage-switch">
                    <crate::radios::Switch
                        on=nodes
                        label=Signal::derive(move || t_string!(i18n, coverage_nodes).to_owned())
                        flip=move |_| {
                            let mut preferences = live.preferences.get_untracked();
                            preferences.coverage_nodes_hidden = !preferences.coverage_nodes_hidden;
                            live.prefer(preferences);
                        }
                    />
                    <span>{t!(i18n, coverage_nodes)}</span>
                </label>
                <label class="coverage-switch">
                    <crate::radios::Switch
                        on=sites
                        label=Signal::derive(move || t_string!(i18n, coverage_sites).to_owned())
                        flip=move |_| {
                            let mut preferences = live.preferences.get_untracked();
                            preferences.coverage_sites_hidden = !preferences.coverage_sites_hidden;
                            live.prefer(preferences);
                        }
                    />
                    <span>{t!(i18n, coverage_sites)}</span>
                </label>
            </div>
            {move || {
                let all = live.coverages.get().unwrap_or_default();
                if all.is_empty() {
                    return view! { <p class="dim">{t!(i18n, coverage_none)}</p> }.into_any();
                }
                // The first row peeks once, the first time there is one.
                let peek_first = peek.get_value();
                peek.set_value(false);
                view! {
                    {all
                        .into_iter()
                        .enumerate()
                        .map(|(at, coverage)| {
                            view! {
                                <CoverageRow coverage=coverage open=open peek=peek_first && at == 0 />
                            }
                        })
                        .collect_view()}
                    <p class="coverage-swipe-hint dim">{t!(i18n, coverage_swipe_hint)}</p>
                }
                    .into_any()
            }}
        </section>
    }
}

/// How far a coverage's row slides to show its delete button, in pixels.
const ROW_REVEAL: f64 = 88.0;
/// How far a finger goes before a row is surely slid, not tapped.
const ROW_HELD: f64 = 8.0;

thread_local! {
    /// Whether a row has peeked already, since the page was opened.
    static PEEKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A coverage kept: its name, which takes the map to it, and its switch,
/// shown on the map or not. Deleted with a cross where a mouse hovers, or
/// slid left by a finger, for a delete button behind it.
#[component]
fn CoverageRow(
    coverage: Coverage,
    /// The row slid open, one at most.
    open: RwSignal<Option<i64>>,
    /// To slide a little and back, once, to show it slides.
    peek: bool,
) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let forget_said = move || t_string!(i18n, coverage_forget);
    let go_said = move || t_string!(i18n, coverage_go);
    let id = coverage.id;
    let shown = coverage.shown;
    let name = coverage.ask.name.clone();
    let detail = format!(
        "{} · {:.0} MHz · SF{}",
        length(coverage.ask.radius_m.unwrap_or_default()),
        coverage.ask.radio.frequency_mhz,
        coverage.ask.radio.spreading_factor,
    );
    let is_open = move || open.get() == Some(id);
    // The finger on it: which, where it went down, and whether the row was
    // open then.
    let drag = StoredValue::new(None::<(i32, f64, f64, bool)>);
    // While slid, how far left, in pixels.
    let offset = RwSignal::new(None::<f64>);
    // Whether the last press slid it: its click is not a tap.
    let slid = StoredValue::new(false);
    let on_down = move |ev: leptos::ev::PointerEvent| {
        if ev.pointer_type() == "mouse" {
            return;
        }
        let at = (f64::from(ev.client_x()), f64::from(ev.client_y()));
        drag.set_value(Some((ev.pointer_id(), at.0, at.1, untrack(is_open))));
        slid.set_value(false);
    };
    let on_move = move |ev: leptos::ev::PointerEvent| {
        let Some((finger, x, y, was_open)) = drag.get_value() else {
            return;
        };
        if ev.pointer_id() != finger {
            return;
        }
        let dx = f64::from(ev.client_x()) - x;
        let dy = f64::from(ev.client_y()) - y;
        if offset.get_untracked().is_none() {
            // Up or down first: the list scrolls, the row stays.
            if dy.abs() > ROW_HELD && dy.abs() > dx.abs() {
                drag.set_value(None);
                return;
            }
            if dx.abs() <= ROW_HELD {
                return;
            }
            slid.set_value(true);
        }
        let from = if was_open { -ROW_REVEAL } else { 0.0 };
        offset.set(Some((from + dx).clamp(-ROW_REVEAL, 0.0)));
    };
    let on_up = move |_| {
        drag.set_value(None);
        if let Some(at) = offset.get_untracked() {
            open.set((at < -ROW_REVEAL / 2.0).then_some(id));
        }
        offset.set(None);
    };
    let on_cancel = move |_| {
        drag.set_value(None);
        offset.set(None);
    };
    // A tap, not the end of a slide; on a row open, it closes it.
    let tapped = move || {
        if slid.get_value() {
            slid.set_value(false);
            return false;
        }
        if untrack(is_open) {
            open.set(None);
            return false;
        }
        true
    };
    let placed = move || {
        let at = offset
            .get()
            .unwrap_or(if is_open() { -ROW_REVEAL } else { 0.0 });
        format!("transform: translateX({at:.0}px)")
    };
    let peeking =
        RwSignal::new(peek && crate::chat::by_touch() && !PEEKED.with(|p| p.replace(true)));
    view! {
        <div class="coverage-row" class:open=is_open>
            // Behind the row, for a finger: what slid it.
            <button
                type="button"
                class="coverage-delete"
                aria-label=forget_said
                tabindex=move || if is_open() { "0" } else { "-1" }
                on:click=move |_| {
                    open.set(None);
                    forget_coverage(live, id);
                }
            >
                {t!(i18n, coverage_delete)}
            </button>
            <div
                class="coverage-row-front"
                class:sliding=move || offset.get().is_some()
                class:peek=move || peeking.get()
                style=placed
                on:pointerdown=on_down
                on:pointermove=on_move
                on:pointerup=on_up
                on:pointercancel=on_cancel
                on:animationend=move |_| peeking.set(false)
            >
                // Before its name for a mouse, after it for a finger, which
                // finds it at the end of the row as on a phone.
                <crate::radios::Switch
                    on=Signal::derive(move || shown)
                    label=Signal::derive(move || t_string!(i18n, coverage_show).to_owned())
                    flip=move |_| {
                        if tapped() {
                            show_coverage(live, id, !shown);
                        }
                    }
                />
                // Its name takes the map to it, shown.
                <button
                    type="button"
                    class="coverage-go"
                    title=go_said
                    on:click=move |_| {
                        if tapped() {
                            if !shown {
                                show_coverage(live, id, true);
                            }
                            go_to(&coverage);
                        }
                    }
                >
                    <span class="name">{name}</span>
                    <span class="detail dim">{detail}</span>
                </button>
                // For a mouse, where it hovers: at the end, where a finger
                // finds its delete button.
                <button
                    type="button"
                    class="icon-button coverage-forget"
                    title=forget_said
                    aria-label=forget_said
                    inner_html=TRASH
                    on:click=move |_| forget_coverage(live, id)
                ></button>
            </div>
        </div>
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
                    <Facts profile radio=asked.radio />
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

/// Each thing worked out, named; the SNR foreseen with the one the radio
/// last heard, where one end is the radio and the other a node it hears
/// directly.
#[component]
fn Facts(profile: LinkProfile, radio: LinkRadio) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    // The other end's SNR as last heard, and when.
    let heard = move || {
        let own = live
            .status
            .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num))?;
        let (a, b) = live.link.with(|tool| {
            let tool = tool.as_ref()?;
            Some((tool.a?.node, tool.b?.node))
        })?;
        let other = match (a, b) {
            (Some(a), Some(b)) if a == own => b,
            (Some(a), Some(b)) if b == own => a,
            _ => return None,
        };
        live.nodes.with(|nodes| {
            let node = nodes.get(&other)?;
            (!node.via_mqtt && node.hops_away == Some(0)).then_some((node.snr?, node.last_heard?))
        })
    };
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
                {fact(
                    t_string!(i18n, link_snr).to_owned(),
                    format!("{:.1} dB", p.received_dbm - radio.noise_dbm()),
                    heard().map(|(snr, at)| {
                        t_string!(i18n, link_snr_heard)
                            .replace("{snr}", &format!("{snr:.1}"))
                            .replace("{ago}", &crate::mesh::ago(live.now.get(), at))
                    }),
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
/// gain, how the radio sends and, for a coverage, how far around. Each box
/// empty but for what is taken unless changed, shown faint in it, and a
/// button to take that again where it was; what is changed kept for the
/// radio, for the next time and every other browser.
#[component]
fn Params() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let on = move || live.link.with(|t| t.as_ref().map(|t| t.on));
    let read = move || live.link.with(|t| t.as_ref().and_then(|t| t.radio));
    let shown = |v: f64| format!("{}", (v * 1000.0).round() / 1000.0);
    let field = move |key: &'static str,
                      step: &'static str,
                      default: Box<dyn Fn() -> Option<String> + Send + Sync>,
                      get: fn(&LinkParams) -> Option<f64>,
                      set: fn(&mut LinkParams, Option<f64>),
                      needs_radio: bool| {
        let changed = move || on().and_then(|radio| get(&params_of(live, radio)));
        let keep = move |value: Option<f64>| {
            if let Some(radio) = untrack(on) {
                keep_params(live, radio, |p| set(p, value));
            }
        };
        let change = move |ev: leptos::ev::Event| {
            let text = event_target_value(&ev).trim().replace(',', ".");
            if text.is_empty() {
                keep(None);
                return;
            }
            match text.parse::<f64>() {
                Ok(value) if value.is_finite() => keep(Some(value)),
                // Put back as it was.
                _ => live.radios.update(|_| {}),
            }
        };
        let clear_said = move || t_string!(i18n, link_param_clear).to_owned();
        let label = move || label_of(i18n, key);
        view! {
            <label>
                <span>{label}</span>
                <span class="link-param">
                    <input
                        type="number"
                        inputmode="decimal"
                        step=step
                        disabled=move || needs_radio && read().is_none()
                        placeholder=move || default().unwrap_or_default()
                        prop:value=move || changed().map(shown).unwrap_or_default()
                        on:change=change
                    />
                    <Show when=move || changed().is_some()>
                        <button
                            type="button"
                            class="link-param-clear"
                            title=clear_said
                            aria-label=clear_said
                            inner_html=CLOSE
                            on:click=move |_| keep(None)
                        ></button>
                    </Show>
                </span>
            </label>
        }
    };
    let stock_height = move || Some(shown(STOCK_HEIGHT));
    let stock_gain = move || Some(shown(STOCK_GAIN));
    let fields = move || {
        let coverage = coverage_mode(live);
        let (height_a, height_b, gain_a, gain_b) = if coverage {
            (
                "site_height",
                "receiver_height",
                "site_gain",
                "receiver_gain",
            )
        } else {
            ("height_a", "height_b", "gain_a", "gain_b")
        };
        let mut all = vec![
            field(
                height_a,
                "0.5",
                Box::new(stock_height),
                |p| p.height_a_m,
                |p, v| p.height_a_m = v,
                false,
            ),
            field(
                height_b,
                "0.5",
                Box::new(stock_height),
                |p| p.height_b_m,
                |p, v| p.height_b_m = v,
                false,
            ),
            field(
                gain_a,
                "0.5",
                Box::new(stock_gain),
                |p| p.gain_a_dbi,
                |p, v| p.gain_a_dbi = v,
                false,
            ),
            field(
                gain_b,
                "0.5",
                Box::new(stock_gain),
                |p| p.gain_b_dbi,
                |p, v| p.gain_b_dbi = v,
                false,
            ),
            field(
                "frequency",
                "0.001",
                Box::new(move || read().map(|r| shown(r.frequency_mhz))),
                |p| p.frequency_mhz,
                |p, v| p.frequency_mhz = v,
                true,
            ),
            field(
                "power",
                "1",
                Box::new(move || read().map(|r| shown(r.tx_power_dbm))),
                |p| p.tx_power_dbm,
                |p, v| p.tx_power_dbm = v,
                true,
            ),
            field(
                "spreading_factor",
                "1",
                Box::new(move || read().map(|r| r.spreading_factor.to_string())),
                |p| p.spreading_factor.map(f64::from),
                // Whole, and one the radio has: else not kept.
                |p, v| p.spreading_factor = v.map(|v| v.round().clamp(0.0, 255.0) as u8),
                true,
            ),
            field(
                "bandwidth",
                "0.01",
                Box::new(move || read().map(|r| shown(r.bandwidth_khz))),
                |p| p.bandwidth_khz,
                |p, v| p.bandwidth_khz = v,
                true,
            ),
        ];
        if coverage {
            // Last, a coverage's own: as far as it is heard, unless said.
            all.push(field(
                "radius",
                "1",
                Box::new(move || Some(t_string!(i18n, link_radius_auto).to_owned())),
                |p| p.radius_m.map(|m| m / 1000.0),
                |p, v| p.radius_m = v.map(|km| km * 1000.0),
                false,
            ));
        }
        all
    };
    view! {
        <details class="link-params">
            <summary>{t!(i18n, link_params)}</summary>
            <div class="link-param-grid">{fields}</div>
        </details>
    }
}

/// A box's label, by the name its key has after `link_`.
fn label_of(i18n: I18nContext<Locale>, key: &str) -> &'static str {
    match key {
        "site_height" => t_string!(i18n, link_site_height),
        "receiver_height" => t_string!(i18n, link_receiver_height),
        "site_gain" => t_string!(i18n, link_site_gain),
        "receiver_gain" => t_string!(i18n, link_receiver_gain),
        "height_a" => t_string!(i18n, link_height_a),
        "height_b" => t_string!(i18n, link_height_b),
        "gain_a" => t_string!(i18n, link_gain_a),
        "gain_b" => t_string!(i18n, link_gain_b),
        "frequency" => t_string!(i18n, link_frequency),
        "power" => t_string!(i18n, link_power),
        "spreading_factor" => t_string!(i18n, link_spreading_factor),
        "bandwidth" => t_string!(i18n, link_bandwidth),
        _ => t_string!(i18n, link_radius),
    }
}
