// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Radio links: what lies between two antennas, and what gets across.

use super::AppState;
use crate::link::LinkError;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use meshctl_api::link::{
    COVERAGE_LEAST_M, COVERAGE_MOST_M, Coverage, CoverageAsk, CoverageChange, LinkAsk, LinkEnd,
    LinkProfile, LinkRadio,
};
use meshctl_api::{Error, ErrorCode};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(link_profile))
        .routes(routes!(coverages, work_out_coverage))
        .routes(routes!(change_coverage, forget_coverage))
        .routes(routes!(coverage_image))
}

fn refused(status: StatusCode, error: ErrorCode) -> Response {
    (status, Json(Error::from(error))).into_response()
}

/// Whether an end is somewhere, with an antenna the model takes.
fn sound(end: &LinkEnd) -> bool {
    (-90.0..=90.0).contains(&end.latitude)
        && (-180.0..=180.0).contains(&end.longitude)
        && (0.5..=3000.0).contains(&end.height_m)
        && end.gain_dbi.is_finite()
}

/// A radio link's profile
///
/// The ground between two antennas, read from the terrain's heights, how
/// much room it leaves the line between them, and what of a radio's signal
/// is likely to get across, as the Irregular Terrain Model has it: the
/// median loss, and what reaches the far end against what the radio hears.
/// The terrain's tiles are fetched the first time a place needs them, so
/// the first link somewhere takes longer.
#[utoipa::path(
    post,
    path = "/link/profile",
    tag = "link",
    request_body = LinkAsk,
    responses(
        (status = 200, description = "The link", body = LinkProfile),
        (status = 400, description = "Not a link that can be worked out (`invalid_radio_link`)", body = Error),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 503, description = "The terrain cannot be had (`no_terrain`)", body = Error),
    )
)]
async fn link_profile(State(state): State<AppState>, Json(ask): Json<LinkAsk>) -> Response {
    let apart = ask.from.latitude != ask.to.latitude || ask.from.longitude != ask.to.longitude;
    if !(sound(&ask.from) && sound(&ask.to) && sound_radio(&ask.radio) && apart) {
        return refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidRadioLink);
    }
    let Some(terrain) = state.radios.terrain() else {
        return refused(StatusCode::SERVICE_UNAVAILABLE, ErrorCode::NoTerrain);
    };
    match crate::link::profile(terrain, &ask).await {
        Ok(profile) => Json(profile).into_response(),
        Err(LinkError::Model(err)) => {
            tracing::debug!(%err, "radio link");
            refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidRadioLink)
        }
        Err(LinkError::Terrain(err)) => {
            tracing::warn!(error = format_args!("{err:#}"), "radio link");
            refused(StatusCode::SERVICE_UNAVAILABLE, ErrorCode::NoTerrain)
        }
    }
}

fn failed(err: &anyhow::Error) -> Response {
    tracing::error!(error = format_args!("{err:#}"), "coverage");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// Whether a radio is one the model takes.
fn sound_radio(radio: &LinkRadio) -> bool {
    (20.0..=20_000.0).contains(&radio.frequency_mhz)
        && radio.tx_power_dbm.is_finite()
        && radio.bandwidth_khz > 0.0
        && radio.bandwidth_khz.is_finite()
}

/// The longest name a coverage takes, in characters.
const NAME_MOST: usize = 100;

/// Coverages
///
/// Every coverage worked out and kept, the newest first: what was asked,
/// where its image lies on the map, and whether it is shown.
#[utoipa::path(
    get,
    path = "/coverage",
    tag = "link",
    responses(
        (status = 200, description = "The coverages", body = Vec<Coverage>),
        (status = 401, description = "The access token is missing or wrong", body = Error),
    )
)]
async fn coverages(State(state): State<AppState>) -> Response {
    match state.radios.store.coverages().await {
        Ok(coverages) => Json(coverages).into_response(),
        Err(err) => failed(&err),
    }
}

/// Work out a coverage
///
/// Where a radio is likely heard around an antenna, up to 100 km: the ground
/// read along radials out from it, the Irregular Terrain Model's median
/// loss to a receiving antenna every 60 m of each, and the margin over what
/// the radio hears drawn in an image, kept and shown. Colours: amber below
/// 10 dB, green from 10 dB, deeper green from 20 dB, nothing below 0 dB.
/// Without `radius_m`, as far as it is heard along 72 radials out to 100 km,
/// a receiver every 500 m, and a tenth more; the coverage kept says it.
/// The terrain's tiles are fetched the first time a place needs them, and
/// a wide coverage takes a while.
#[utoipa::path(
    post,
    path = "/coverage",
    tag = "link",
    request_body = CoverageAsk,
    responses(
        (status = 200, description = "The coverage, kept and shown", body = Coverage),
        (status = 400, description = "Not a coverage that can be worked out (`invalid_radio_link`)", body = Error),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 503, description = "The terrain cannot be had (`no_terrain`)", body = Error),
    )
)]
async fn work_out_coverage(
    State(state): State<AppState>,
    Json(mut ask): Json<CoverageAsk>,
) -> Response {
    ask.name = ask.name.trim().to_owned();
    let receiver = LinkEnd {
        height_m: ask.receiver_height_m,
        gain_dbi: ask.receiver_gain_dbi,
        ..ask.site
    };
    if !(sound(&ask.site)
        && sound(&receiver)
        && sound_radio(&ask.radio)
        && ask
            .radius_m
            .is_none_or(|r| (COVERAGE_LEAST_M..=COVERAGE_MOST_M).contains(&r))
        && !ask.name.is_empty()
        && ask.name.chars().count() <= NAME_MOST)
    {
        return refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidRadioLink);
    }
    let Some(terrain) = state.radios.terrain() else {
        return refused(StatusCode::SERVICE_UNAVAILABLE, ErrorCode::NoTerrain);
    };
    let worked = match crate::coverage::work_out(terrain, &ask).await {
        Ok(worked) => {
            // Kept with how far it went, worked out or not.
            ask.radius_m = Some(worked.radius_m);
            worked
        }
        Err(LinkError::Model(err)) => {
            tracing::debug!(%err, "coverage");
            return refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidRadioLink);
        }
        Err(LinkError::Terrain(err)) => {
            tracing::warn!(error = format_args!("{err:#}"), "coverage");
            return refused(StatusCode::SERVICE_UNAVAILABLE, ErrorCode::NoTerrain);
        }
    };
    match state
        .radios
        .store
        .keep_coverage(&ask, worked.edges, &worked.png)
        .await
    {
        Ok(coverage) => Json(coverage).into_response(),
        Err(err) => failed(&err),
    }
}

/// A coverage's image
///
/// The PNG drawn for a coverage, in Web Mercator between its edges.
#[utoipa::path(
    get,
    path = "/coverage/{id}/image",
    tag = "link",
    params(("id" = i64, Path, description = "The coverage's id")),
    responses(
        (status = 200, description = "The image", content_type = "image/png"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "No such coverage (`not_found`)", body = Error),
    )
)]
async fn coverage_image(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    match state.radios.store.coverage_image(id).await {
        Ok(Some(png)) => ([(header::CONTENT_TYPE, "image/png")], png).into_response(),
        Ok(None) => refused(StatusCode::NOT_FOUND, ErrorCode::NotFound),
        Err(err) => failed(&err),
    }
}

/// Change a coverage
///
/// Renames a coverage, or shows it on the map or hides it.
#[utoipa::path(
    patch,
    path = "/coverage/{id}",
    tag = "link",
    params(("id" = i64, Path, description = "The coverage's id")),
    request_body = CoverageChange,
    responses(
        (status = 200, description = "The coverage as it is now", body = Coverage),
        (status = 400, description = "An empty or too long name (`invalid_radio_link`)", body = Error),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "No such coverage (`not_found`)", body = Error),
    )
)]
async fn change_coverage(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(mut change): Json<CoverageChange>,
) -> Response {
    if let Some(name) = &mut change.name {
        *name = name.trim().to_owned();
        if name.is_empty() || name.chars().count() > NAME_MOST {
            return refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidRadioLink);
        }
    }
    match state.radios.store.change_coverage(id, &change).await {
        Ok(Some(coverage)) => Json(coverage).into_response(),
        Ok(None) => refused(StatusCode::NOT_FOUND, ErrorCode::NotFound),
        Err(err) => failed(&err),
    }
}

/// Forget a coverage
#[utoipa::path(
    delete,
    path = "/coverage/{id}",
    tag = "link",
    params(("id" = i64, Path, description = "The coverage's id")),
    responses(
        (status = 204, description = "Forgotten"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "No such coverage (`not_found`)", body = Error),
    )
)]
async fn forget_coverage(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    match state.radios.store.forget_coverage(id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => refused(StatusCode::NOT_FOUND, ErrorCode::NotFound),
        Err(err) => failed(&err),
    }
}
