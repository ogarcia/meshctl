// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A node's track: where it was heard to be over a while, drawn on the map
//! for the few nodes it is asked for, each from the small map on its page.
//! Over as long as the map shows nodes heard, a day when it shows them all.

use crate::app::Live;
use crate::daemon;
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{NodeTrack, RadioId, TrackPoint};
use serde::Serialize;

/// How far back a track goes when the map shows every node, however long
/// ago it was heard: a day, in seconds.
const DAY: i64 = 24 * 3600;

/// Whether the selected radio's map draws a node's track.
pub fn shown(live: Live, num: u32) -> bool {
    live.selected_radio()
        .is_some_and(|r| r.map_tracks.contains(&num))
}

/// Has the selected radio's map draw a node's track, or no longer.
pub fn flip(live: Live, num: u32) {
    let Some(radio) = live.selected.get_untracked() else {
        return;
    };
    let on = !untrack(|| shown(live, num));
    live.radios.update(|radios| {
        if let Some(r) = radios.iter_mut().flatten().find(|r| r.id == radio) {
            r.map_tracks.retain(|&n| n != num);
            if on {
                r.map_tracks.push(num);
            }
        }
    });
    spawn_local(async move {
        let _ = daemon::set_map_track(radio, num, on).await;
    });
}

/// Over how long, in seconds, the selected radio's tracks go: as long ago
/// as its map shows nodes heard.
pub fn window(live: Live) -> i64 {
    live.selected_radio()
        .and_then(|r| r.map_max_age)
        .map_or(DAY, i64::from)
}

/// A track as the map draws it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Drawing {
    pub num: u32,
    /// The node's own, as its avatar's.
    pub color: String,
    pub points: Vec<Dot>,
}

/// A place on a track: where, and when, as the hovering says.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Dot {
    pub lat: f64,
    pub lon: f64,
    pub when: String,
}

/// A node's track, read and made ready to draw.
pub async fn read(radio: RadioId, num: u32, window: i64, color: String) -> Option<Drawing> {
    let NodeTrack { points } = daemon::node_track(radio, num, window).await.ok()?;
    let today = day_of(js_sys::Date::now() / 1000.0);
    Some(Drawing {
        num,
        color,
        points: points
            .iter()
            .map(|p| Dot {
                lat: p.latitude,
                lon: p.longitude,
                when: when(p, today),
            })
            .collect(),
    })
}

/// When a place was said, as the hovering says it: the time, and the day
/// when not today; from when to when, when it went on saying it.
fn when(point: &TrackPoint, today: (u32, u32, u32)) -> String {
    #[allow(clippy::cast_precision_loss)]
    let at = |seconds: i64| {
        let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(seconds as f64 * 1000.0));
        let clock = format!("{:02}:{:02}", date.get_hours(), date.get_minutes());
        let day = (date.get_full_year(), date.get_month(), date.get_date());
        (
            day,
            clock,
            format!("{:02}/{:02}", date.get_date(), date.get_month() + 1),
        )
    };
    let (day, clock, date) = at(point.at);
    let from = if day == today {
        clock
    } else {
        format!("{date} {clock}")
    };
    if point.until - point.at < 60 {
        return from;
    }
    let (until_day, until_clock, until_date) = at(point.until);
    if until_day == day {
        format!("{from} – {until_clock}")
    } else {
        format!("{from} – {until_date} {until_clock}")
    }
}

/// The day a time falls on, here: year, month and day.
fn day_of(seconds: f64) -> (u32, u32, u32) {
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(seconds * 1000.0));
    (date.get_full_year(), date.get_month(), date.get_date())
}
