// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The maps' tiles, through the daemon: fetched for the panel and kept, so
//! that a map seen before shows again when the Internet does not.

use super::AppState;
use crate::map_tiles::{Missing, Source};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use meshctl_api::{Error, ErrorCode};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(osm_tile))
        .routes(routes!(openfreemap))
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
        (status = 504, description = "OpenFreeMap cannot be reached and it is not kept: `map_unreachable`", body = Error),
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
    }
}

fn error(status: StatusCode, error: ErrorCode) -> Response {
    (status, Json(Error { error })).into_response()
}
