// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The maps' tiles, through the daemon: fetched for the panel and kept, so
//! that a map seen before shows again when the Internet does not.

use super::AppState;
use crate::map_tiles::{Missing, Source, ZoneError};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use meshctl_api::{Error, ErrorCode, MapPlace, MapZone, MapZoneAsk, MapZoneDraft, MapZonePlan};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(osm_tile))
        .routes(routes!(openfreemap))
        .routes(routes!(search_places))
        .routes(routes!(zone_plan))
        .routes(routes!(zones, add_zone))
        .routes(routes!(remove_zone))
        .routes(routes!(update_zone))
}

/// OpenStreetMap tile
///
/// One of OpenStreetMap's own tiles, a PNG, as its tile server gives it, or
/// as kept from before. Kept as its answers say, and given as kept while
/// the server cannot be reached only as long as they let; no more room
/// than set in `/storage/map-cache`. `MESHCTL_OSM_URL` gives another
/// server of the same, `{z}`, `{x}` and `{y}` where each goes.
#[utoipa::path(
    get,
    path = "/maps/osm/{z}/{x}/{y}",
    tag = "maps",
    params(
        ("z" = u32, Path, description = "Zoom, 0 to 22"),
        ("x" = u32, Path, description = "Column"),
        ("y" = String, Path, description = "Row, with `.png` or not"),
    ),
    responses(
        (status = 200, description = "The tile", content_type = "image/png"),
        (status = 400, description = "Not a tile: `bad_request`", body = Error),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "The server has no such tile: `not_found`", body = Error),
        (status = 504, description = "The server cannot be reached and it is not kept: `map_unreachable`", body = Error),
    )
)]
async fn osm_tile(
    State(state): State<AppState>,
    Path((z, x, y)): Path<(String, String, String)>,
) -> Response {
    piece(&state, Source::Osm, &format!("{z}/{x}/{y}")).await
}

/// OpenFreeMap
///
/// What OpenFreeMap's vector maps ask for, as it gives it, or as kept from
/// before: a style (`styles/liberty`), the tiles' description (`planet`),
/// a tile (`planet/{version}/{z}/{x}/{y}.pbf`), fonts
/// (`fonts/{fontstack}/{range}.pbf`), icons (`sprites/{set}/{file}`) or
/// shaded relief (`natural_earth/ne2sr/{z}/{x}/{y}.png`); nothing else.
/// Their addresses within stay OpenFreeMap's: a client asks for them here
/// in their place. Kept as long as there is room, and given as kept while
/// it cannot be reached. `MESHCTL_OPENFREEMAP_URL` gives another server of
/// the same.
#[utoipa::path(
    get,
    path = "/maps/openfreemap/{*path}",
    tag = "maps",
    params(("path" = String, Path, description = "What is asked for, as under OpenFreeMap's address")),
    responses(
        (status = 200, description = "What was asked for, as OpenFreeMap gives it"),
        (status = 400, description = "Not something its maps ask for: `bad_request`", body = Error),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "OpenFreeMap has no such thing: `not_found`", body = Error),
        (status = 504, description = "OpenFreeMap cannot be reached and it is not kept: `map_unreachable`; or, for a vector tile, a zone downloaded has its place with less detail: `map_zone_shallow`", body = Error),
    )
)]
async fn openfreemap(State(state): State<AppState>, Path(path): Path<String>) -> Response {
    piece(&state, Source::OpenFreeMap, &path).await
}

async fn piece(state: &AppState, source: Source, path: &str) -> Response {
    let Some(tiles) = state.radios.map_tiles() else {
        return error(StatusCode::GATEWAY_TIMEOUT, ErrorCode::MapUnreachable);
    };
    match tiles.get(source, path).await {
        Ok(piece) => (
            [
                (header::CONTENT_TYPE, piece.content_type),
                // The daemon keeps them; the browser, a while.
                (header::CACHE_CONTROL, "private, max-age=3600".to_owned()),
            ],
            piece.body,
        )
            .into_response(),
        Err(Missing::BadPath) => error(StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
        Err(Missing::NotFound) => error(StatusCode::NOT_FOUND, ErrorCode::NotFound),
        Err(Missing::Unreachable) => error(StatusCode::GATEWAY_TIMEOUT, ErrorCode::MapUnreachable),
        Err(Missing::Shallow) => error(StatusCode::GATEWAY_TIMEOUT, ErrorCode::MapZoneShallow),
    }
}

/// A place's name to search for, and the language to name what is found in.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct PlaceSearch {
    /// Its name, or part of it, as written: 200 characters at most.
    q: String,
    /// The language to name them in, as `es` or `gl`; the place's own if
    /// none.
    lang: Option<String>,
}

/// Search places
///
/// Places by their name, to download their maps, as Nominatim finds them:
/// what each takes of the world and its outline. One search at a time, a
/// second apart at least, as Nominatim asks; each kept, to be given again.
/// To be asked as a search is made, not as it is written.
/// `MESHCTL_NOMINATIM_URL` gives another Nominatim.
#[utoipa::path(
    get,
    path = "/maps/search",
    tag = "maps",
    params(PlaceSearch),
    responses(
        (status = 200, description = "The places found, the likeliest first", body = Vec<MapPlace>),
        (status = 400, description = "No name, or too long: `bad_request`", body = Error),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 504, description = "Nominatim cannot be reached: `map_unreachable`", body = Error),
    )
)]
async fn search_places(
    State(state): State<AppState>,
    Query(search): Query<PlaceSearch>,
) -> Response {
    let Some(tiles) = state.radios.map_tiles() else {
        return error(StatusCode::GATEWAY_TIMEOUT, ErrorCode::MapUnreachable);
    };
    match tiles
        .search(&search.q, search.lang.as_deref().unwrap_or_default())
        .await
    {
        Ok(found) => Json(found).into_response(),
        Err(Missing::Unreachable) => error(StatusCode::GATEWAY_TIMEOUT, ErrorCode::MapUnreachable),
        Err(_) => error(StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
    }
}

/// Plan a zone
///
/// What downloading a part of the world would be: as detailed as fits in
/// what one download may take (3,000 tiles), up to zoom 14, and whether it
/// fits at all, at zoom 10 at least.
#[utoipa::path(
    post,
    path = "/maps/zones/plan",
    tag = "maps",
    request_body = MapZoneDraft,
    responses(
        (status = 200, description = "What it would be", body = MapZonePlan),
        (status = 400, description = "Not a part of the world: `map_zone_too_large`", body = Error),
        (status = 401, description = "The access token is missing or wrong", body = Error),
    )
)]
async fn zone_plan(Json(draft): Json<MapZoneDraft>) -> Response {
    match crate::map_tiles::Extent::new(draft.area, draft.shape.as_deref()) {
        Ok(extent) => Json(crate::map_tiles::plan(&extent)).into_response(),
        Err(err) => zone_error(err),
    }
}

/// Zones
///
/// The zones of vector maps downloaded, or being, to be seen with no
/// connection.
#[utoipa::path(
    get,
    path = "/maps/zones",
    tag = "maps",
    responses(
        (status = 200, description = "Every zone, the first downloaded first", body = Vec<MapZone>),
        (status = 401, description = "The access token is missing or wrong", body = Error),
    )
)]
async fn zones(State(state): State<AppState>) -> Response {
    match state.radios.map_tiles() {
        Some(tiles) => Json(tiles.zones().await).into_response(),
        None => Json(Vec::<MapZone>::new()).into_response(),
    }
}

/// Download a zone
///
/// Begins downloading a part of the world's vector maps, as OpenFreeMap
/// lets them be: as detailed as fits in 3,000 tiles, up to 50 MB, four
/// requests at a time. It goes on aside: every client hears how it goes as
/// `map_zone`. One at a time.
#[utoipa::path(
    post,
    path = "/maps/zones",
    tag = "maps",
    request_body = MapZoneAsk,
    responses(
        (status = 202, description = "Begun", body = MapZone),
        (status = 400, description = "Too large, or not a part of the world: `map_zone_too_large`", body = Error),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 409, description = "Another is being downloaded: `map_zone_busy`", body = Error),
    )
)]
async fn add_zone(State(state): State<AppState>, Json(ask): Json<MapZoneAsk>) -> Response {
    let Some(tiles) = state.radios.map_tiles() else {
        return error(StatusCode::GATEWAY_TIMEOUT, ErrorCode::MapUnreachable);
    };
    match tiles.add_zone(ask).await {
        Ok(zone) => (StatusCode::ACCEPTED, Json(zone)).into_response(),
        Err(err) => zone_error(err),
    }
}

/// Download a zone again
///
/// A zone downloaded in full, downloaded again, for its maps to be as they
/// are now; one that is not, what it lacks.
#[utoipa::path(
    post,
    path = "/maps/zones/{id}/update",
    tag = "maps",
    params(("id" = u32, Path, description = "The zone")),
    responses(
        (status = 202, description = "Begun", body = MapZone),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "No such zone: `not_found`", body = Error),
        (status = 409, description = "Another is being downloaded: `map_zone_busy`", body = Error),
    )
)]
async fn update_zone(State(state): State<AppState>, Path(id): Path<u32>) -> Response {
    let Some(tiles) = state.radios.map_tiles() else {
        return error(StatusCode::NOT_FOUND, ErrorCode::NotFound);
    };
    match tiles.update_zone(id).await {
        Ok(zone) => (StatusCode::ACCEPTED, Json(zone)).into_response(),
        Err(err) => zone_error(err),
    }
}

/// Remove a zone
///
/// Removes a zone's maps, stopping their download if they are being
/// downloaded.
#[utoipa::path(
    delete,
    path = "/maps/zones/{id}",
    tag = "maps",
    params(("id" = u32, Path, description = "The zone")),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "No such zone: `not_found`", body = Error),
    )
)]
async fn remove_zone(State(state): State<AppState>, Path(id): Path<u32>) -> Response {
    let Some(tiles) = state.radios.map_tiles() else {
        return error(StatusCode::NOT_FOUND, ErrorCode::NotFound);
    };
    match tiles.remove_zone(id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => zone_error(err),
    }
}

fn zone_error(err: ZoneError) -> Response {
    match err {
        ZoneError::BadArea | ZoneError::TooLarge => {
            error(StatusCode::BAD_REQUEST, ErrorCode::MapZoneTooLarge)
        }
        ZoneError::Busy => error(StatusCode::CONFLICT, ErrorCode::MapZoneBusy),
        ZoneError::NotFound => error(StatusCode::NOT_FOUND, ErrorCode::NotFound),
        ZoneError::Failed(err) => {
            tracing::warn!(error = format_args!("{err:#}"), "a map zone failed");
            error(StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::MapZoneFailed)
        }
    }
}

fn error(status: StatusCode, error: ErrorCode) -> Response {
    (status, Json(Error::from(error))).into_response()
}
