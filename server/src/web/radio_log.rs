// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A Meshtastic radio's own log, as meshctl takes it by syslog.

use super::AppState;
use super::settings::refused;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use meshctl_api::{Error, RadioId, RadioLog, RadioLogChange};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(radio_log, change_radio_log))
}

/// Radio log
///
/// A Meshtastic radio's own log, as it sends it by syslog over its Wi-Fi or
/// Ethernet, if meshctl was asked to take it: what it said, kept in memory
/// only, and where the radio sends it now. Each line comes too as it does,
/// on the event stream, as `radio_log`.
#[utoipa::path(
    get,
    path = "/radios/{radio}/log",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 200, description = "Its log", body = RadioLog),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 422, description = "Not a Meshtastic radio: `unsupported_kind`", body = Error),
    )
)]
async fn radio_log(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.radio_log(radio).await {
        Ok(log) => Json(log).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Take radio log
///
/// Has a Meshtastic radio send meshctl its log, setting its
/// `network.rsyslog_server` to meshctl, and keeping where it sent it before,
/// which meshctl passes on to whatever comes; or puts that back. The radio
/// starts again for it either way, if it is set anew. Only while it is
/// connected.
#[utoipa::path(
    put,
    path = "/radios/{radio}/log",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    request_body = RadioLogChange,
    responses(
        (status = 204, description = "Changed"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected, `radio_not_connected`; or the UDP port given to take it on by syslog is something else's, `syslog_port_busy`", body = Error),
        (status = 422, description = "Not a Meshtastic radio, or one with neither Wi-Fi nor Ethernet: `unsupported_kind`", body = Error),
        (status = 502, description = "The radio would not, or meshctl cannot take it: `radio_refused`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn change_radio_log(
    State(state): State<AppState>,
    Path(radio): Path<RadioId>,
    Json(change): Json<RadioLogChange>,
) -> Response {
    match state.radios.change_radio_log(radio, change.enabled).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}
