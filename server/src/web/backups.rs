// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Copies of a radio's own settings: made from it, and put back on it.

use super::AppState;
use super::settings::refused;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use meshctl_api::{BackupPreview, BackupSchedule, Backups, Error, KeptBackup, RadioId};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(backup))
        .routes(routes!(preview))
        .routes(routes!(restore))
        .routes(routes!(kept, keep))
        .routes(routes!(schedule))
        .routes(routes!(kept_one, remove))
        .routes(routes!(kept_preview))
        .routes(routes!(kept_restore))
}

/// Back up a radio
///
/// A copy of the radio's own settings, as it has them now, to keep. A
/// Meshtastic radio's as its apps and its CLI make one, a `DeviceProfile`
/// (`.cfg`): its names, its whole configuration and its modules', its
/// channels as a link and where it is if fixed; the official CLI puts it
/// back with `meshtastic --configure file.cfg`. A MeshCore radio's, which
/// has no such thing, as JSON of meshctl's own: its private key, unless its
/// firmware is built without letting it out, its settings, its channels and
/// its favourite contacts. Either holds keys and passwords: whoever has it
/// can be the radio. Only while it is connected.
#[utoipa::path(
    get,
    path = "/radios/{radio}/backup",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 200, description = "The copy, as an attachment named after the node and the time: `application/octet-stream` of a Meshtastic radio, `application/json` of a MeshCore one", content_type = "application/octet-stream"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected and in sync", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn backup(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.backup(radio).await {
        Ok((name, kind, bytes)) => (
            [
                (header::CONTENT_TYPE, kind.to_owned()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{name}\""),
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(failure) => refused(failure),
    }
}

/// Preview a restore
///
/// What putting a copy back on the radio would change, as it has its
/// settings now: every setting, with what it is now and in the copy, but
/// for secrets, only said to change; every channel's slot, keys never said;
/// whether the radio would be another node, and on MeshCore how many
/// favourite contacts it holds. Nothing is sent to the radio.
#[utoipa::path(
    post,
    path = "/radios/{radio}/backup/preview",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "The copy, as made"),
    responses(
        (status = 200, description = "What it would change", body = BackupPreview),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected and in sync", body = Error),
        (status = 422, description = "Not a copy of a radio of its kind: `invalid_backup`; or one holding settings no radio takes: `invalid_settings`", body = Error),
    )
)]
async fn preview(
    State(state): State<AppState>,
    Path(radio): Path<RadioId>,
    bytes: Bytes,
) -> Response {
    match state.radios.backup_preview(radio, &bytes).await {
        Ok(preview) => Json(preview).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Whether a copy put back makes the radio the node it is of.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct Identity {
    /// Its private key with the rest, if the copy holds one: the radio is
    /// then the node the copy is of. Without it, it stays who it is.
    #[serde(default)]
    identity: bool,
}

/// Restore a radio
///
/// Puts a copy back on the radio, as made: everything it holds, and with
/// `identity` its private key. A Meshtastic radio takes it all at once and
/// reboots; its channels are those of the copy, every other slot emptied. A
/// MeshCore radio takes each setting that changes, its channels slot by
/// slot, the slots the copy has none in emptied, and its favourite contacts,
/// added or written over; with `identity` its private key last, and it
/// reboots as the node it is now. A refusal stops a MeshCore radio there,
/// what was put back before it staying.
#[utoipa::path(
    post,
    path = "/radios/{radio}/backup/restore",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id"), Identity),
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "The copy, as made"),
    responses(
        (status = 204, description = "Put back; the radio is read again"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected and in sync", body = Error),
        (status = 422, description = "Not a copy of a radio of its kind: `invalid_backup`; one holding settings no radio takes, or its identity asked for of one holding no private key: `invalid_settings`; its identity asked for, of a MeshCore radio built without taking it: `unsupported_kind`", body = Error),
        (status = 502, description = "The radio would not take something: `radio_refused`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn restore(
    State(state): State<AppState>,
    Path(radio): Path<RadioId>,
    Query(identity): Query<Identity>,
    bytes: Bytes,
) -> Response {
    match state.radios.restore(radio, &bytes, identity.identity).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// Backups kept
///
/// The copies meshctl keeps of the radio's own settings, in its data
/// directory, the newest first, and how often it makes one on its own.
/// Those made on their own are let go as newer ones are, past how many it
/// keeps; those made when asked stay until removed. All go with the radio.
#[utoipa::path(
    get,
    path = "/radios/{radio}/backups",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 200, description = "The copies and the schedule", body = Backups),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
    )
)]
async fn kept(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.backups(radio).await {
        Ok(backups) => Json(backups).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Keep a backup
///
/// Makes a copy of the radio's own settings now, as `GET
/// /radios/{radio}/backup` does, and keeps it until removed. Only while the
/// radio is connected.
#[utoipa::path(
    post,
    path = "/radios/{radio}/backups",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 201, description = "Kept", body = KeptBackup),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected and in sync", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn keep(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.keep_backup(radio, false).await {
        Ok(kept) => (StatusCode::CREATED, Json(kept)).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Schedule backups
///
/// How often meshctl makes a copy of the radio's own settings on its own,
/// while it is connected, and how many of those it keeps: `never`, as
/// every radio starts, `daily` or `weekly`, keeping 1 to 100, or with no
/// `keep` as many as the frequency keeps by default (14 daily, 5 weekly).
/// Those past them go at once. How many stays while copies stop.
#[utoipa::path(
    put,
    path = "/radios/{radio}/backups/schedule",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    request_body = BackupSchedule,
    responses(
        (status = 204, description = "Done"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 422, description = "Not 1 to 100 kept: `invalid_settings`", body = Error),
    )
)]
async fn schedule(
    State(state): State<AppState>,
    Path(radio): Path<RadioId>,
    Json(schedule): Json<BackupSchedule>,
) -> Response {
    match state.radios.set_backup_schedule(radio, schedule).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// Backup kept
///
/// A copy kept of the radio's own settings, by its name, as made.
#[utoipa::path(
    get,
    path = "/radios/{radio}/backups/{name}",
    tag = "settings",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("name" = String, Path, description = "The copy's name", example = "meshctl-Casa-20261206-125523.cfg"),
    ),
    responses(
        (status = 200, description = "The copy, as an attachment", content_type = "application/octet-stream"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio, or no such copy of it", body = Error),
    )
)]
async fn kept_one(
    State(state): State<AppState>,
    Path((radio, name)): Path<(RadioId, String)>,
) -> Response {
    match state.radios.kept_backup(radio, &name) {
        Ok((kind, bytes)) => (
            [
                (header::CONTENT_TYPE, kind.to_owned()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{name}\""),
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(failure) => refused(failure),
    }
}

/// Remove a backup
///
/// Removes a copy kept of the radio's own settings, by its name.
#[utoipa::path(
    delete,
    path = "/radios/{radio}/backups/{name}",
    tag = "settings",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("name" = String, Path, description = "The copy's name", example = "meshctl-Casa-20261206-125523.cfg"),
    ),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio, or no such copy of it", body = Error),
    )
)]
async fn remove(
    State(state): State<AppState>,
    Path((radio, name)): Path<(RadioId, String)>,
) -> Response {
    match state.radios.remove_backup(radio, &name) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// Preview a restore of a backup kept
///
/// What putting a copy kept back on the radio would change, as `POST
/// /radios/{radio}/backup/preview` says it of a file.
#[utoipa::path(
    post,
    path = "/radios/{radio}/backups/{name}/preview",
    tag = "settings",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("name" = String, Path, description = "The copy's name", example = "meshctl-Casa-20261206-125523.cfg"),
    ),
    responses(
        (status = 200, description = "What it would change", body = BackupPreview),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio, or no such copy of it", body = Error),
        (status = 409, description = "The radio is not connected and in sync", body = Error),
        (status = 422, description = "A copy of another radio's kind: `invalid_backup`; or one holding settings no radio takes: `invalid_settings`", body = Error),
    )
)]
async fn kept_preview(
    State(state): State<AppState>,
    Path((radio, name)): Path<(RadioId, String)>,
) -> Response {
    let bytes = match state.radios.kept_backup(radio, &name) {
        Ok((_, bytes)) => bytes,
        Err(failure) => return refused(failure),
    };
    match state.radios.backup_preview(radio, &bytes).await {
        Ok(preview) => Json(preview).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Restore a backup kept
///
/// Puts a copy kept back on the radio, as `POST
/// /radios/{radio}/backup/restore` does a file.
#[utoipa::path(
    post,
    path = "/radios/{radio}/backups/{name}/restore",
    tag = "settings",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("name" = String, Path, description = "The copy's name", example = "meshctl-Casa-20261206-125523.cfg"),
        Identity,
    ),
    responses(
        (status = 204, description = "Put back; the radio is read again"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio, or no such copy of it", body = Error),
        (status = 409, description = "The radio is not connected and in sync", body = Error),
        (status = 422, description = "As for a file: `invalid_backup`, `invalid_settings` or `unsupported_kind`", body = Error),
        (status = 502, description = "The radio would not take something: `radio_refused`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn kept_restore(
    State(state): State<AppState>,
    Path((radio, name)): Path<(RadioId, String)>,
    Query(identity): Query<Identity>,
) -> Response {
    let bytes = match state.radios.kept_backup(radio, &name) {
        Ok((_, bytes)) => bytes,
        Err(failure) => return refused(failure),
    };
    match state.radios.restore(radio, &bytes, identity.identity).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}
