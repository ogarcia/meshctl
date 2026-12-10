// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! How the maps are: their type, their theme and their colours. Kept by the
//! daemon with the rest of the preferences; what is kept of them, to be seen
//! with no connection, is in the data's page.

use crate::app::{Live, Page};
use crate::i18n::{t, t_string, use_i18n};
use crate::preferences::{Choice, Row, pills};
use leptos::prelude::*;
use meshctl_api::{MapColors, MapEngine, MapTheme, Preferences};

#[component]
pub fn MapSettingsView() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let current = move || live.preferences.get();
    // Each option changes one preference, and leaves the rest as they are.
    let choose = move |edit: Box<dyn Fn(&mut Preferences) + Send + Sync>| {
        move || {
            let mut preferences = live.preferences.get_untracked();
            edit(&mut preferences);
            live.prefer(preferences);
        }
    };

    let maps = [MapTheme::Page, MapTheme::Light, MapTheme::Dark].map(|map| {
        let label = move || match map {
            MapTheme::Page => t_string!(i18n, map_page).to_string(),
            MapTheme::Light => t_string!(i18n, map_light).to_string(),
            MapTheme::Dark => t_string!(i18n, map_dark).to_string(),
        };
        let pick = choose(Box::new(move |p| p.map_theme = map));
        (
            Signal::derive(move || current().map_theme == map),
            Box::new(pick) as Box<dyn Fn() + Send + Sync>,
            Signal::derive(label),
        )
    });
    // The maps' type as this browser shows them: OpenStreetMap's tiles where
    // it cannot draw vector maps, whatever is kept.
    let failed = move || live.vector_failed.get();
    let engine_shown = move || {
        if failed() {
            MapEngine::Png
        } else {
            current().map_engine
        }
    };
    let map_engines = [MapEngine::Png, MapEngine::Vector].map(|engine| {
        let label = move || match engine {
            MapEngine::Png => t_string!(i18n, map_engine_png).to_string(),
            MapEngine::Vector => t_string!(i18n, map_engine_vector).to_string(),
        };
        let keep = choose(Box::new(move |p| p.map_engine = engine));
        // Vector maps tried here first: not kept where they cannot be drawn.
        let pick = move || {
            if engine == MapEngine::Png || crate::map::vector_works() {
                keep();
            }
        };
        (
            Signal::derive(move || engine_shown() == engine),
            Box::new(pick) as Box<dyn Fn() + Send + Sync>,
            Signal::derive(label),
        )
    });
    // The map's colours, as its type offers them: OpenStreetMap's tiles in
    // colour or greys; vector maps detailed, vivid or plain. Vivid is in
    // colour on the tiles, which have none of their own.
    let map_colors = move || {
        let vector = engine_shown() == MapEngine::Vector;
        let offered: &[MapColors] = if vector {
            &[MapColors::Full, MapColors::Vivid, MapColors::Gray]
        } else {
            &[MapColors::Full, MapColors::Gray]
        };
        offered
            .iter()
            .map(|&colors| {
                let label = move || match (colors, vector) {
                    (MapColors::Full, false) => t_string!(i18n, map_colors_full).to_string(),
                    (MapColors::Gray, false) => t_string!(i18n, map_colors_gray).to_string(),
                    (MapColors::Full, true) => t_string!(i18n, map_colors_detailed).to_string(),
                    (MapColors::Vivid, _) => t_string!(i18n, map_colors_vivid).to_string(),
                    (MapColors::Gray, true) => t_string!(i18n, map_colors_plain).to_string(),
                };
                let on = move || {
                    let now = current().map_colors;
                    now == colors
                        || (!vector && colors == MapColors::Full && now == MapColors::Vivid)
                };
                let pick = choose(Box::new(move |p| p.map_colors = colors));
                (
                    Signal::derive(on),
                    Box::new(pick) as Box<dyn Fn() + Send + Sync>,
                    Signal::derive(label),
                ) as Choice
            })
            .collect::<Vec<_>>()
    };

    view! {
        <section class="preferences">
            <Row
                title=t!(i18n, prefs_map_engine).into_any()
                hint=(move || {
                    if failed() {
                        t!(i18n, prefs_map_engine_unsupported).into_any()
                    } else {
                        t!(i18n, prefs_map_engine_hint).into_any()
                    }
                })
                .into_any()
            >
                // Not to be changed where vector maps cannot be drawn.
                <div class="pref-wrap" class:pref-off=failed inert=failed>
                    {pills(Vec::from(map_engines))}
                </div>
            </Row>
            <Row title=t!(i18n, prefs_map).into_any() hint=t!(i18n, prefs_map_hint).into_any()>
                {pills(Vec::from(maps))}
            </Row>
            <Row
                title=t!(i18n, prefs_map_colors).into_any()
                hint=(move || {
                    if engine_shown() == MapEngine::Vector {
                        t!(i18n, prefs_map_colors_vector_hint).into_any()
                    } else {
                        t!(i18n, prefs_map_colors_hint).into_any()
                    }
                })
                .into_any()
            >
                {move || pills(map_colors())}
            </Row>
            <crate::map_zones::ZonesSection />
            <p class="pref-elsewhere dim">
                {t!(i18n, map_settings_elsewhere)} " "
                <button type="button" class="link" on:click=move |_| live.go(Page::Data)>
                    {t!(i18n, map_settings_elsewhere_go)}
                </button>
            </p>
        </section>
    }
}
