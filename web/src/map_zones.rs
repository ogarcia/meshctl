// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Zones of vector maps downloaded, to be seen with no connection: their
//! list, on the map settings' page, and how one is chosen there.
//!
//! A zone is a place found by its name, its outline as its shape, or one
//! drawn point by point on a map of its own. As detailed as fits in what OpenFreeMap lets one download take,
//! as the daemon says.

use crate::app::{Live, Page};
use crate::daemon::{self, Failure};
use crate::i18n::{Locale, t, t_string, use_i18n};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_i18n::I18nContext;
use meshctl_api::{
    ErrorCode, MapArea, MapEngine, MapPlace, MapView, MapZone, MapZoneAsk, MapZoneDraft,
    MapZonePlan, MapZoneState,
};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = zoneMap)]
    fn map_zone_map(element: &web_sys::HtmlElement, json: Option<&str>, drawn: &JsValue);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = zoneMapUndo)]
    fn map_zone_map_undo(element: &web_sys::HtmlElement);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = zoneMapClear)]
    fn map_zone_map_clear(element: &web_sys::HtmlElement);
    #[wasm_bindgen(js_namespace = meshctlMap, js_name = zoneMapClose)]
    fn map_zone_map_close(element: &web_sys::HtmlElement);
}

const CLOSE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/x.svg");
const MAP: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/map.svg");
const PIN: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/map-pin.svg");
const PENCIL: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/pencil.svg");
const SEARCH: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/search.svg");
const UNDO: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/arrow-back-up.svg");
const RESTART: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/refresh.svg");
const CHECK: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/check.svg");

/// A size in bytes, as the data's page writes them.
fn size(locale: Locale, bytes: u64) -> String {
    crate::storage::size(locale, bytes)
}

/// What kind of place one found is, in words; none for a kind not known.
fn kind_words(i18n: I18nContext<Locale>, kind: &str) -> Option<String> {
    let words = match kind {
        "city" => t_string!(i18n, zone_kind_city),
        "town" => t_string!(i18n, zone_kind_town),
        "village" | "hamlet" => t_string!(i18n, zone_kind_village),
        "municipality" => t_string!(i18n, zone_kind_municipality),
        "county" => t_string!(i18n, zone_kind_county),
        "province" => t_string!(i18n, zone_kind_province),
        "state" | "region" => t_string!(i18n, zone_kind_region),
        "country" => t_string!(i18n, zone_kind_country),
        _ => return None,
    };
    Some(words.to_owned())
}

/// The zones, on the map settings' page: each with how it is, and the way
/// to see it, download it again and remove it; and the way to download
/// another.
#[component]
pub fn ZonesSection() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let failed = RwSignal::new(false);
    let adding = RwSignal::new(false);
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(zones) = daemon::map_zones().await {
                let _ = live.map_zones.try_set(Some(zones));
            }
        });
    });
    let downloading = move || {
        live.map_zones.with(|z| {
            z.as_ref()
                .is_some_and(|z| z.iter().any(|z| z.state == MapZoneState::Downloading))
        })
    };
    let rows = move || {
        live.map_zones
            .get()
            .unwrap_or_default()
            .into_iter()
            .map(|zone| view! { <ZoneRow zone failed busy=Signal::derive(downloading) /> })
            .collect_view()
    };
    let none = move || {
        live.map_zones
            .with(|z| z.as_ref().is_some_and(Vec::is_empty))
    };
    // None where vector maps cannot be drawn, the zones' maps: they would
    // never be seen there.
    view! {
        <Show when=move || !live.vector_failed.get()>
        <h2 class="zones-title">{t!(i18n, zones_title)}</h2>
        <p class="dim zones-hint">{t!(i18n, zones_hint)}</p>
        {rows}
        <Show when=none>
            <p class="dim zones-none">{t!(i18n, zones_none)}</p>
        </Show>
        {move || failed.get().then(|| view! { <p class="error">{t!(i18n, error_failed)}</p> })}
        <div class="zones-add">
            <button
                type="button"
                class="primary"
                disabled=downloading
                on:click=move |_| adding.set(true)
            >
                {t!(i18n, zones_add)}
            </button>
        </div>
        <ZoneDialog open=adding />
        </Show>
    }
}

/// One zone: how it is and what can be done with it.
#[component]
fn ZoneRow(zone: MapZone, failed: RwSignal<bool>, busy: Signal<bool>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let sure = RwSignal::new(false);
    let id = zone.id;
    let area = zone.area;
    let state = zone.state;
    // In the language shown, and how long ago as time goes by.
    let shown = zone.clone();
    let hint = move || {
        let zone = &shown;
        let locale = i18n.get_locale();
        match state {
            MapZoneState::Downloading => t_string!(i18n, zones_downloading)
                .replace("{done}", &zone.done.to_string())
                .replace("{tiles}", &zone.tiles.to_string()),
            MapZoneState::Ready => t_string!(i18n, zones_ready)
                .replace("{zoom}", &zone.max_zoom.to_string())
                .replace("{size}", &size(locale, zone.bytes))
                .replace(
                    "{ago}",
                    &crate::mesh::ago(
                        live.now.get(),
                        u32::try_from(zone.updated_at).unwrap_or_default(),
                    ),
                ),
            // Cut short, as one download fetches 50 MB at most: how much is
            // left, and that Continue fetches the next part.
            MapZoneState::Incomplete => {
                let left = zone.tiles.saturating_sub(zone.done).to_string();
                match zone.reached_zoom {
                    Some(zoom) => t_string!(i18n, zones_incomplete)
                        .replace("{zoom}", &zoom.to_string())
                        .replace("{size}", &size(locale, zone.bytes))
                        .replace("{left}", &left),
                    None => t_string!(i18n, zones_incomplete_none).replace("{left}", &left),
                }
            }
            MapZoneState::Failed => t_string!(i18n, zones_failed)
                .replace("{done}", &zone.done.to_string())
                .replace("{tiles}", &zone.tiles.to_string()),
        }
    };
    let progress = (state == MapZoneState::Downloading && zone.tiles > 0).then(|| {
        format!(
            "width: {}%",
            u64::from(zone.done) * 100 / u64::from(zone.tiles)
        )
    });
    let see = move |_| {
        if let Some(radio) = live.selected.get_untracked() {
            let view = MapView {
                south: area.south,
                west: area.west,
                north: area.north,
                east: area.east,
            };
            spawn_local(async move {
                let _ = daemon::save_map_view(radio, &view).await;
                live.go(Page::Map);
            });
        }
    };
    let again = move |_| {
        failed.set(false);
        spawn_local(async move {
            if daemon::update_zone(id).await.is_err() {
                let _ = failed.try_set(true);
            }
        });
    };
    let remove = move |_| {
        failed.set(false);
        spawn_local(async move {
            if daemon::remove_zone(id).await.is_err() {
                let _ = failed.try_set(true);
            }
        });
    };
    view! {
        <div class="pref-row zone-row">
            <div class="pref-what">
                <span class="pref-title">{zone.name.clone()}</span>
                <span class="dim">{hint}</span>
                {progress.map(|width| view! { <span class="zone-progress"><i style=width></i></span> })}
            </div>
            <div class="data-forget">
                {move || if sure.get() {
                    view! {
                        <button type="button" on:click=move |_| sure.set(false)>
                            {t!(i18n, data_cancel)}
                        </button>
                        <button type="button" class="danger" on:click=remove>
                            {t!(i18n, data_sure)}
                        </button>
                    }
                    .into_any()
                } else {
                    view! {
                        <button
                            type="button"
                            disabled=state == MapZoneState::Downloading
                            on:click=see
                        >
                            {t!(i18n, zones_see)}
                        </button>
                        // Continuing what was cut short, the way on: marked.
                        <button
                            type="button"
                            class:primary=state == MapZoneState::Incomplete
                            disabled=move || busy.get()
                            on:click=again
                        >
                            {if state == MapZoneState::Ready {
                                t!(i18n, zones_update).into_any()
                            } else {
                                t!(i18n, zones_resume).into_any()
                            }}
                        </button>
                        <button
                            type="button"
                            class="danger-outline"
                            on:click=move |_| sure.set(true)
                        >
                            {t!(i18n, zones_remove)}
                        </button>
                    }
                    .into_any()
                }}
            </div>
        </div>
    }
}
/// A ring of a place's outline, as GeoJSON gives it (a Polygon or a
/// MultiPolygon): their outer edges, as `[lon, lat]`; none for another.
fn rings_of(outline: &serde_json::Value) -> Option<Vec<Vec<[f64; 2]>>> {
    let ring = |points: &serde_json::Value| -> Option<Vec<[f64; 2]>> {
        points
            .as_array()?
            .iter()
            .map(|p| Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?]))
            .collect()
    };
    let coordinates = outline.get("coordinates")?.as_array()?;
    let rings: Vec<Vec<[f64; 2]>> = match outline.get("type")?.as_str()? {
        "Polygon" => vec![ring(coordinates.first()?)?],
        "MultiPolygon" => coordinates
            .iter()
            .map(|polygon| ring(polygon.as_array()?.first()?))
            .collect::<Option<_>>()?,
        _ => return None,
    };
    let points: usize = rings.iter().map(Vec::len).sum();
    (!rings.is_empty() && rings.iter().all(|r| r.len() >= 3) && points <= 20_000).then_some(rings)
}

/// The area that rings of points take.
fn area_of_rings(rings: &[Vec<[f64; 2]>]) -> MapArea {
    let mut area = MapArea {
        west: f64::INFINITY,
        south: f64::INFINITY,
        east: f64::NEG_INFINITY,
        north: f64::NEG_INFINITY,
    };
    for &[lon, lat] in rings.iter().flatten() {
        area.west = area.west.min(lon);
        area.east = area.east.max(lon);
        area.south = area.south.min(lat);
        area.north = area.north.max(lat);
    }
    area
}

/// What downloading a zone would be, in words.
fn plan_words(i18n: I18nContext<Locale>, plan: &MapZonePlan) -> String {
    if !plan.fits {
        t_string!(i18n, zone_pick_too_large).to_owned()
    } else if plan.lowered {
        t_string!(i18n, zone_pick_lowered)
            .replace("{zoom}", &plan.max_zoom.to_string())
            .replace("{tiles}", &plan.tiles.to_string())
    } else {
        t_string!(i18n, zone_pick_full).replace("{tiles}", &plan.tiles.to_string())
    }
}

/// A zone chosen to download: its area and shape, the name it is given at
/// first, and the place it is, if found by its name; none if drawn.
#[derive(Clone, PartialEq)]
struct Chosen {
    area: MapArea,
    shape: Option<Vec<Vec<[f64; 2]>>>,
    name: String,
    place: Option<String>,
}

impl Chosen {
    fn draft(&self) -> MapZoneDraft {
        MapZoneDraft {
            area: self.area,
            shape: self.shape.clone(),
        }
    }
}

/// Downloading a zone, in a dialog: a place found by its name, or a zone
/// drawn on a map of its own; then what it would be, and its name.
#[component]
fn ZoneDialog(open: RwSignal<bool>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let query = RwSignal::new(String::new());
    let found = RwSignal::new(None::<Vec<MapPlace>>);
    let searching = RwSignal::new(false);
    let search_failed = RwSignal::new(false);
    let chosen = RwSignal::new(None::<Chosen>);
    let drawing = RwSignal::new(false);
    let name = RwSignal::new(String::new());
    let plan = RwSignal::new(None::<MapZonePlan>);
    let problem = RwSignal::new(None::<Failure>);
    let sending = RwSignal::new(false);

    // What the zone chosen would be, and the name it starts with.
    Effect::new(move |_| {
        plan.set(None);
        problem.set(None);
        let Some(zone) = chosen.get() else {
            return;
        };
        name.set(zone.name.clone());
        spawn_local(async move {
            let got = daemon::plan_zone(&zone.draft()).await.ok();
            // Only for what is still chosen.
            if chosen.try_with_untracked(|c| c.as_ref() == Some(&zone)) == Some(true) {
                let _ = plan.try_set(got);
            }
        });
    });

    let close = move || {
        open.set(false);
        chosen.set(None);
        found.set(None);
        query.set(String::new());
        search_failed.set(false);
    };
    let search = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let text = query.get_untracked();
        if text.trim().is_empty() || searching.get_untracked() {
            return;
        }
        searching.set(true);
        search_failed.set(false);
        let language = crate::language::info(i18n.get_locale_untracked()).code;
        spawn_local(async move {
            match daemon::search_places(&text, language).await {
                Ok(places) => {
                    let _ = found.try_set(Some(places));
                }
                Err(_) => {
                    let _ = search_failed.try_set(true);
                }
            }
            let _ = searching.try_set(false);
        });
    };
    let download = move |_| {
        let Some(zone) = chosen.get_untracked() else {
            return;
        };
        sending.set(true);
        problem.set(None);
        let ask = MapZoneAsk {
            name: name.get_untracked().trim().to_owned(),
            area: zone.area,
            shape: zone.shape,
        };
        spawn_local(async move {
            match daemon::add_zone(&ask).await {
                Ok(zone) => {
                    live.zone_switch.set(Some(zone.id));
                    live.map_zones.update(|zones| {
                        if let Some(zones) = zones
                            && !zones.iter().any(|z| z.id == zone.id)
                        {
                            zones.push(zone);
                        }
                    });
                    close();
                }
                Err(failure) => {
                    let _ = problem.try_set(Some(failure));
                }
            }
            let _ = sending.try_set(false);
        });
    };

    let results = move || {
        let places = found.get()?;
        Some(if places.is_empty() {
            view! { <p class="dim zone-nothing">{t!(i18n, zone_pick_nothing)}</p> }.into_any()
        } else {
            view! {
                <ul class="zone-results">
                    {places
                        .into_iter()
                        .map(|place| {
                            let kind = place.kind.as_deref().and_then(|k| kind_words(i18n, k));
                            let (first, rest) = match place.name.split_once(',') {
                                Some((first, rest)) => (first.trim().to_owned(), rest.trim().to_owned()),
                                None => (place.name.clone(), String::new()),
                            };
                            let shape = place.outline.as_ref().and_then(rings_of);
                            let pick = Chosen {
                                area: shape.as_deref().map_or(place.area, area_of_rings),
                                shape,
                                name: first.clone(),
                                place: Some(place.name),
                            };
                            view! {
                                <li>
                                    <button type="button" on:click=move |_| chosen.set(Some(pick.clone()))>
                                        <span class="zone-result-icon" inner_html=PIN></span>
                                        <span class="zone-result-what">
                                            <span class="zone-result-name">{first}</span>
                                            <span class="dim">{rest}</span>
                                        </span>
                                        {kind.map(|k| view! { <span class="zone-kind">{k}</span> })}
                                    </button>
                                </li>
                            }
                        })
                        .collect_view()}
                </ul>
            }
            .into_any()
        })
    };
    let problem_words = move || {
        problem.get().map(|failure| match failure {
            Failure::Rejected(ErrorCode::MapZoneBusy) => t_string!(i18n, zone_pick_busy).to_owned(),
            Failure::Rejected(ErrorCode::MapZoneTooLarge) => {
                t_string!(i18n, zone_pick_too_large).to_owned()
            }
            _ => t_string!(i18n, error_failed).to_owned(),
        })
    };
    let ready = move || {
        plan.get().is_some_and(|p| p.fits) && !name.with(|n| n.trim().is_empty()) && !sending.get()
    };
    let not_vector = move || live.preferences.with(|p| p.map_engine != MapEngine::Vector);
    // Drawn: the dialog again, with it; nothing drawn, as it was.
    let drawn = Callback::new(move |shape: Option<Vec<[f64; 2]>>| {
        drawing.set(false);
        if let Some(ring) = shape {
            let rings = vec![ring];
            chosen.set(Some(Chosen {
                area: area_of_rings(&rings),
                shape: Some(rings),
                name: String::new(),
                place: None,
            }));
        }
    });

    let choose = move || {
        view! {
            <div class="field">
                <span class="dim">{t!(i18n, zone_search_title)}</span>
                <form class="zone-search" on:submit=search>
                    <span class="zone-search-icon" inner_html=SEARCH></span>
                    <input
                        type="search"
                        placeholder=move || t_string!(i18n, zone_pick_search)
                        aria-label=move || t_string!(i18n, zone_search_title)
                        prop:value=move || query.get()
                        on:input=move |ev| query.set(event_target_value(&ev))
                    />
                    // Its word; on a small screen, a magnifier instead.
                    <button
                        type="submit"
                        class="zone-search-go"
                        aria-label=move || t_string!(i18n, zone_pick_find)
                        title=move || t_string!(i18n, zone_pick_find)
                        disabled=move || searching.get()
                    >
                        <span class="zone-search-word">{t!(i18n, zone_pick_find)}</span>
                        <span class="zone-search-glass" inner_html=SEARCH></span>
                    </button>
                </form>
                {results}
                {move || search_failed.get().then(|| view! { <p class="error">{t!(i18n, zone_pick_search_failed)}</p> })}
            </div>
            <div class="zone-or"><span>{t!(i18n, zone_pick_or)}</span></div>
            <button type="button" class="zone-draw-go" on:click=move |_| drawing.set(true)>
                <span class="zone-draw-icon" inner_html=PENCIL></span>
                <span class="zone-result-what">
                    <span class="zone-result-name">{t!(i18n, zone_pick_draw)}</span>
                    <span class="dim">{t!(i18n, zone_pick_draw_hint)}</span>
                </span>
            </button>
        }
    };
    let name_it = move |zone: Chosen| {
        let drawn = zone.place.is_none();
        view! {
            <div class="zone-summary">
                <span class="zone-result-icon" inner_html=if drawn { PENCIL } else { PIN }></span>
                <span class="zone-result-what">
                    <span class="zone-result-name">
                        {match zone.place {
                            Some(place) => place,
                            None => t_string!(i18n, zone_pick_drawn).to_owned(),
                        }}
                    </span>
                    <span
                        class="zone-plan"
                        class:error=move || plan.get().is_some_and(|p| !p.fits)
                    >
                        {move || match plan.get() {
                            Some(plan) => plan_words(i18n, &plan),
                            None => t_string!(i18n, zone_draw_planning).to_owned(),
                        }}
                    </span>
                </span>
            </div>
            <label>
                <span class="dim">{t!(i18n, zone_pick_name)}</span>
                <input
                    type="text"
                    maxlength="100"
                    required
                    placeholder=move || t_string!(i18n, zone_pick_name_hint)
                    prop:value=move || name.get()
                    on:input=move |ev| name.set(event_target_value(&ev))
                />
            </label>
            <Show when=not_vector>
                <p class="hint dim">{t!(i18n, zone_pick_vector)}</p>
            </Show>
            {move || problem_words().map(|words| view! { <p class="error">{words}</p> })}
        }
    };

    move || {
        if !open.get() {
            return None;
        }
        if drawing.get() {
            return Some(view! { <ZoneDraw drawn /> }.into_any());
        }
        let zone = chosen.get();
        let naming = zone.is_some();
        Some(
            view! {
                <div class="modal-back">
                    <div class="card radio-editor modal zone-dialog" role="dialog" aria-modal="true">
                        <div class="dialog-top">
                            <header class="editor-head">
                                <span class="reply-face" inner_html=MAP></span>
                                <span class="who">
                                    <h2>{t!(i18n, zones_add)}</h2>
                                    <span class="dim">{t!(i18n, zone_dialog_hint)}</span>
                                </span>
                                <button
                                    type="button"
                                    class="close"
                                    title=move || t_string!(i18n, drawer_close)
                                    aria-label=move || t_string!(i18n, drawer_close)
                                    inner_html=CLOSE
                                    on:click=move |_| close()
                                ></button>
                            </header>
                            <div class="modal-body fields">
                                {match zone {
                                    Some(zone) => name_it(zone).into_any(),
                                    None => choose().into_any(),
                                }}
                            </div>
                        </div>
                        <div class="buttons">
                            <button type="button" on:click=move |_| close()>
                                {t!(i18n, data_cancel)}
                            </button>
                            {naming.then(|| view! {
                                <button
                                    type="button"
                                    class="primary"
                                    disabled=move || !ready()
                                    on:click=download
                                >
                                    {t!(i18n, zone_pick_download)}
                                </button>
                            })}
                        </div>
                    </div>
                </div>
            }
            .into_any(),
        )
    }
}

/// A map of its own, over everything, to draw a zone on: nothing on it but
/// its zoom. Its points are put one by one where it is tapped, the first
/// tapped again closes it, and then they are dragged; told, as it is left,
/// of the zone drawn, or of none.
#[component]
fn ZoneDraw(drawn: Callback<Option<Vec<[f64; 2]>>>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let element = NodeRef::<leptos::html::Div>::new();
    let points = RwSignal::new(Vec::<[f64; 2]>::new());
    let closed = RwSignal::new(false);
    let plan = RwSignal::new(None::<MapZonePlan>);
    let turn = StoredValue::new(0u32);
    let changed = Closure::<dyn Fn(String)>::new(move |json: String| {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&json) else {
            return;
        };
        let got: Vec<[f64; 2]> = value["points"]
            .as_array()
            .map(|all| {
                all.iter()
                    .filter_map(|p| Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?]))
                    .collect()
            })
            .unwrap_or_default();
        let shut = value["closed"].as_bool().unwrap_or(false);
        points.set(got.clone());
        closed.set(shut);
        // Closed: what it would be, the last asked for only; what it was
        // until then, as a point is moved, and not a moment of nothing.
        if !shut {
            plan.set(None);
        } else {
            let now = turn.get_value().wrapping_add(1);
            turn.set_value(now);
            let rings = vec![got];
            let draft = MapZoneDraft {
                area: area_of_rings(&rings),
                shape: Some(rings),
            };
            spawn_local(async move {
                let got = daemon::plan_zone(&draft).await.ok();
                if turn.try_get_value() == Some(now) {
                    let _ = plan.try_set(got);
                }
            });
        }
    });
    let changed = StoredValue::new_local(Some(changed));
    Effect::new(move |done: Option<bool>| {
        if done == Some(true) {
            return true;
        }
        let Some(div) = element.get() else {
            return false;
        };
        let open_at = move |area: Option<MapArea>| {
            let json = area.map(|a| {
                serde_json::json!({
                    "south": a.south, "west": a.west, "north": a.north, "east": a.east,
                })
                .to_string()
            });
            changed.with_value(|c| {
                if let Some(c) = c {
                    map_zone_map(&div, json.as_deref(), c.as_ref());
                }
            });
        };
        // Where the radio's map was left, or else the whole world.
        match live.selected.get_untracked() {
            Some(radio) => spawn_local(async move {
                let view = daemon::map_view(radio).await.ok().flatten();
                open_at(view.map(|v| MapArea {
                    west: v.west,
                    south: v.south,
                    east: v.east,
                    north: v.north,
                }));
            }),
            None => open_at(None),
        }
        true
    });
    on_cleanup(move || {
        if let Some(div) = element.get_untracked() {
            map_zone_map_close(&div);
        }
        changed.update_value(|c| drop(c.take()));
    });
    let undo = move |_| {
        if let Some(div) = element.get_untracked() {
            map_zone_map_undo(&div);
        }
    };
    let again = move |_| {
        if let Some(div) = element.get_untracked() {
            map_zone_map_clear(&div);
        }
    };
    let title = move || {
        if !closed.get() {
            return t_string!(i18n, zone_draw_title).to_owned();
        }
        match plan.get() {
            Some(plan) => plan_words(i18n, &plan),
            None => t_string!(i18n, zone_draw_planning).to_owned(),
        }
    };
    let hint = move || {
        if closed.get() {
            t_string!(i18n, zone_draw_hint_closed)
        } else {
            t_string!(i18n, zone_draw_hint)
        }
    };
    let fits = move || plan.get().is_some_and(|p| p.fits);
    view! {
        <div class="zone-draw" role="dialog" aria-modal="true">
            <div class="zone-draw-map" node_ref=element></div>
            <div class="zone-draw-card" class:closed=move || closed.get()>
                <div class="zone-draw-text">
                    <span class="zone-draw-title" class:error=move || plan.get().is_some_and(|p| !p.fits)>
                        {title}
                    </span>
                    <span class="dim">{hint}</span>
                </div>
                <div class="zone-draw-buttons">
                    <button type="button" on:click=move |_| drawn.run(None)>
                        {t!(i18n, data_cancel)}
                    </button>
                    {move || if closed.get() {
                        view! {
                            <button type="button" on:click=again>
                                <span class="icon" inner_html=RESTART></span>
                                {t!(i18n, zone_draw_again)}
                            </button>
                            <button
                                type="button"
                                class="primary"
                                disabled=move || !fits()
                                on:click=move |_| drawn.run(Some(points.get_untracked()))
                            >
                                <span class="icon" inner_html=CHECK></span>
                                {t!(i18n, zone_draw_use)}
                            </button>
                        }
                        .into_any()
                    } else {
                        view! {
                            <button
                                type="button"
                                disabled=move || points.with(Vec::is_empty)
                                on:click=undo
                            >
                                <span class="icon" inner_html=UNDO></span>
                                {t!(i18n, zone_draw_undo)}
                            </button>
                        }
                        .into_any()
                    }}
                </div>
            </div>
        </div>
    }
}
