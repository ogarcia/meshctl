// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What a web address in a message shows of its page.

use super::AppState;
use crate::link_previews::askable;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use meshctl_api::{Error, ErrorCode, LinkPreview};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(preview))
}

/// The page asked for.
#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Asked {
    /// Its address, `http://` or `https://`.
    url: String,
}

fn error(status: StatusCode, error: ErrorCode) -> Response {
    (status, Json(Error::from(error))).into_response()
}

/// Preview a link
///
/// What a web page says of itself, to show an address in a message by: its
/// Open Graph tags, or failing those its title and description, and its
/// image if it has one small enough, within as a `data:` URL. The daemon
/// asks the page's site for it the first time, and keeps it a week; that
/// it said nothing, a day. Only pages on the internet are asked for, never
/// one on a private or local address. Not while the preferences say
/// `no_link_previews`.
#[utoipa::path(
    get,
    path = "/link-preview",
    tag = "chat",
    params(Asked),
    responses(
        (status = 200, description = "What the page says of itself", body = LinkPreview),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "It says nothing, it could not be had, or previews are off: `not_found`", body = Error),
        (status = 422, description = "Not a web address: `invalid_link`", body = Error),
    )
)]
async fn preview(State(state): State<AppState>, Query(asked): Query<Asked>) -> Response {
    let url = asked.url.trim();
    if !askable(url) {
        return error(StatusCode::UNPROCESSABLE_ENTITY, ErrorCode::InvalidLink);
    }
    let off = state
        .radios
        .preferences()
        .await
        .is_ok_and(|p| p.no_link_previews);
    if off {
        return error(StatusCode::NOT_FOUND, ErrorCode::NotFound);
    }
    match state.radios.link_preview(url).await {
        Some(kept) => Json(LinkPreview {
            url: url.to_owned(),
            title: kept.title,
            description: kept.description,
            site_name: kept.site_name,
            image: kept
                .image
                .map(|(bytes, kind)| format!("data:{kind};base64,{}", STANDARD.encode(bytes))),
        })
        .into_response(),
        None => error(StatusCode::NOT_FOUND, ErrorCode::NotFound),
    }
}

#[cfg(test)]
mod tests {
    use crate::web::tests::{app, ask, get};
    use axum::http::StatusCode;

    #[tokio::test]
    async fn only_web_addresses_are_previewed_and_never_local_ones() {
        let app = app(None).await;
        let (status, _) = ask(app.clone(), get("/api/v1/link-preview?url=ftp://a.org")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        // A local address is never asked: nothing to show.
        let local = "/api/v1/link-preview?url=http%3A%2F%2F127.0.0.1%3A4241%2F";
        let (status, _) = ask(app, get(local)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
