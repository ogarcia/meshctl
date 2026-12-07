// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Radio links: what lies between two antennas, and what gets across.

use super::AppState;
use crate::link::LinkError;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use meshctl_api::link::{LinkAsk, LinkEnd, LinkProfile};
use meshctl_api::{Error, ErrorCode};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(link_profile))
}

fn refused(status: StatusCode, error: ErrorCode) -> Response {
    (status, Json(Error { error })).into_response()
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
    let radio = &ask.radio;
    let sound_radio = (20.0..=20_000.0).contains(&radio.frequency_mhz)
        && radio.tx_power_dbm.is_finite()
        && radio.bandwidth_khz > 0.0
        && radio.bandwidth_khz.is_finite();
    let apart = ask.from.latitude != ask.to.latitude || ask.from.longitude != ask.to.longitude;
    if !(sound(&ask.from) && sound(&ask.to) && sound_radio && apart) {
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
