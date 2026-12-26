// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Where notifications go besides the apps and the panel: services on the
//! web, set here, tried, and, for Telegram, the chat found.

use super::AppState;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use meshctl_api::targets::{Failed, Service, Target, TargetId, TelegramChat, TelegramChatsRequest};
use meshctl_api::{Error, ErrorCode};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list, add))
        .routes(routes!(change, remove))
        .routes(routes!(try_one))
        .routes(routes!(telegram_chats))
}

fn failed(err: &anyhow::Error) -> Response {
    tracing::error!(error = format_args!("{err:#}"), "destinations");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

fn refused(error: ErrorCode, status: StatusCode) -> Response {
    (status, Json(Error::from(error))).into_response()
}

/// How it went wrong, said, as a service or the network said it.
fn went_wrong(err: &anyhow::Error) -> Response {
    (
        StatusCode::BAD_GATEWAY,
        Json(Failed {
            at: crate::store::now(),
            error: format!("{err:#}"),
        }),
    )
        .into_response()
}

/// A destination as it is told: its secrets only said set, and how it last
/// failed.
fn told(target: Target) -> Target {
    Target {
        service: target.service.hidden(),
        failed: crate::targets::failed(target.id),
        ..target
    }
}

/// Whether an address is one of the web.
fn web(url: &str) -> bool {
    let url = url.trim();
    (url.starts_with("https://") || url.starts_with("http://")) && url.len() > "https://".len()
}

/// Whether a destination can be kept: named, and its service reachable.
fn valid(target: &Target) -> bool {
    !target.name.trim().is_empty()
        && match &target.service {
            Service::Generic { url, .. }
            | Service::Discord { url }
            | Service::Slack { url }
            | Service::Custom { url, .. } => web(url),
            Service::Telegram { chat, .. } => !chat.trim().is_empty(),
            Service::Ntfy { server, topic, .. } => web(server) && !topic.trim().is_empty(),
        }
}

/// Notification destinations
///
/// Where notifications go besides the apps and the panel, whether those
/// are on or not: each told of the kinds of news it is set to be, of its
/// radios, as its service takes them. Their secrets, tokens and headers'
/// values, only said set. Each with how telling it last went wrong, if it
/// did since it last went right.
#[utoipa::path(
    get,
    path = "/notifications/targets",
    tag = "preferences",
    responses(
        (status = 200, description = "The destinations", body = Vec<Target>),
        (status = 401, description = "The access token is missing or wrong", body = Error),
    )
)]
async fn list(State(state): State<AppState>) -> Response {
    match state.radios.store.targets().await {
        Ok(targets) => Json(targets.into_iter().map(told).collect::<Vec<_>>()).into_response(),
        Err(err) => failed(&err),
    }
}

/// Add a destination
///
/// Its id, if sent, is not taken; nor radios there are not.
#[utoipa::path(
    post,
    path = "/notifications/targets",
    tag = "preferences",
    request_body = Target,
    responses(
        (status = 201, description = "The destination, as kept", body = Target),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 422, description = "No name, or no address of the web to reach it: `invalid_target`", body = Error),
    )
)]
async fn add(State(state): State<AppState>, Json(target): Json<Target>) -> Response {
    if !valid(&target) {
        return refused(ErrorCode::InvalidTarget, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let target = Target {
        service: target.service.clone().over(&target.service),
        ..target
    };
    let store = &state.radios.store;
    match store.add_target(&target).await {
        Ok(id) => match store.target(id).await {
            Ok(Some(kept)) => (StatusCode::CREATED, Json(told(kept))).into_response(),
            Ok(None) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            Err(err) => failed(&err),
        },
        Err(err) => failed(&err),
    }
}

/// Change a destination
///
/// All of it. A secret not sent but said set is kept as it was, if the
/// service is the same, a header's by its name.
#[utoipa::path(
    put,
    path = "/notifications/targets/{target}",
    tag = "preferences",
    params(("target" = TargetId, Path, description = "The destination's id")),
    request_body = Target,
    responses(
        (status = 200, description = "The destination, as kept", body = Target),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such destination", body = Error),
        (status = 422, description = "No name, or no address of the web to reach it: `invalid_target`", body = Error),
    )
)]
async fn change(
    State(state): State<AppState>,
    Path(id): Path<TargetId>,
    Json(target): Json<Target>,
) -> Response {
    if !valid(&target) {
        return refused(ErrorCode::InvalidTarget, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let store = &state.radios.store;
    let kept = match store.target(id).await {
        Ok(Some(kept)) => kept,
        Ok(None) => return refused(ErrorCode::NotFound, StatusCode::NOT_FOUND),
        Err(err) => return failed(&err),
    };
    let target = Target {
        service: target.service.over(&kept.service),
        ..target
    };
    crate::targets::forget(id);
    match store.set_target(id, &target).await {
        Ok(true) => match store.target(id).await {
            Ok(Some(kept)) => Json(told(kept)).into_response(),
            Ok(None) => refused(ErrorCode::NotFound, StatusCode::NOT_FOUND),
            Err(err) => failed(&err),
        },
        Ok(false) => refused(ErrorCode::NotFound, StatusCode::NOT_FOUND),
        Err(err) => failed(&err),
    }
}

/// Delete a destination
#[utoipa::path(
    delete,
    path = "/notifications/targets/{target}",
    tag = "preferences",
    params(("target" = TargetId, Path, description = "The destination's id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such destination", body = Error),
    )
)]
async fn remove(State(state): State<AppState>, Path(id): Path<TargetId>) -> Response {
    match state.radios.store.remove_target(id).await {
        Ok(true) => {
            crate::targets::forget(id);
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => refused(ErrorCode::NotFound, StatusCode::NOT_FOUND),
        Err(err) => failed(&err),
    }
}

/// Try a destination
///
/// Tells a destination as written, saved or not, of a notification made
/// up, at once, once, whether it is on or not: answered once it said how it
/// took it. With the id of one kept, its secrets not written are those
/// kept.
#[utoipa::path(
    post,
    path = "/notifications/targets/test",
    tag = "preferences",
    request_body = Target,
    responses(
        (status = 204, description = "It took it"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such destination kept", body = Error),
        (status = 422, description = "No name, or no address of the web to reach it: `invalid_target`", body = Error),
        (status = 502, description = "It did not: what it, or the network, said", body = Failed),
    )
)]
async fn try_one(State(state): State<AppState>, Json(target): Json<Target>) -> Response {
    if !valid(&target) {
        return refused(ErrorCode::InvalidTarget, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let target = if target.id == 0 {
        target
    } else {
        match state.radios.store.target(target.id).await {
            Ok(Some(kept)) => Target {
                service: target.service.over(&kept.service),
                ..target
            },
            Ok(None) => return refused(ErrorCode::NotFound, StatusCode::NOT_FOUND),
            Err(err) => return failed(&err),
        }
    };
    match crate::targets::test(&state.radios, &target).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => went_wrong(&err),
    }
}

/// A Telegram bot's chats
///
/// The chats a Telegram bot was written from lately, newest first: to pick
/// the one a destination tells, once written to the bot from it. By the
/// bot's token, or a destination's, kept.
#[utoipa::path(
    post,
    path = "/notifications/telegram-chats",
    tag = "preferences",
    request_body = TelegramChatsRequest,
    responses(
        (status = 200, description = "Its chats", body = Vec<TelegramChat>),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 422, description = "No token, sent or kept: `invalid_target`", body = Error),
        (status = 502, description = "Telegram, or the network, said no", body = Failed),
    )
)]
async fn telegram_chats(
    State(state): State<AppState>,
    Json(request): Json<TelegramChatsRequest>,
) -> Response {
    let sent = request.token.filter(|t| !t.trim().is_empty());
    let token = match (sent, request.target) {
        (Some(token), _) => Some(token),
        (None, Some(id)) => match state.radios.store.target(id).await {
            Ok(Some(Target {
                service: Service::Telegram { token, .. },
                ..
            })) => token.get().map(str::to_owned),
            Ok(_) => None,
            Err(err) => return failed(&err),
        },
        (None, None) => None,
    };
    let Some(token) = token else {
        return refused(ErrorCode::InvalidTarget, StatusCode::UNPROCESSABLE_ENTITY);
    };
    match crate::targets::telegram_chats(token.trim().to_owned()).await {
        Ok(chats) => Json(chats).into_response(),
        Err(err) => went_wrong(&err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::tests::{ask, get, json, radios};
    use crate::web::{AppState, Auth, router};
    use axum::body::Body;
    use axum::http::{Request, header};
    use meshctl_api::targets::{NTFY_SH, Secret};

    #[tokio::test]
    async fn destinations_keep_their_secrets_unsaid() {
        let app = router(AppState {
            auth: Auth::new(None),
            radios: radios().await,
        });
        let send = |method: &str, path: &str, body: String| {
            Request::builder()
                .method(method)
                .uri(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap()
        };
        let target = Target {
            id: 0,
            name: "ntfy".into(),
            enabled: true,
            service: Service::Ntfy {
                server: NTFY_SH.into(),
                topic: "mesh".into(),
                token: Secret::new("tk_secret"),
            },
            messages: true,
            waypoints: true,
            system: true,
            show_text: false,
            radios: None,
            failed: None,
        };
        let body = serde_json::to_string(&target).unwrap();
        let (status, said) = ask(
            app.clone(),
            send("POST", "/api/v1/notifications/targets", body),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert!(!String::from_utf8_lossy(&said).contains("tk_secret"));
        let kept = json::<Target>(&said);
        // Sent back as read, its token is kept.
        let renamed = Target {
            name: "phone".into(),
            ..kept.clone()
        };
        let (status, _) = ask(
            app.clone(),
            send(
                "PUT",
                &format!("/api/v1/notifications/targets/{}", kept.id),
                serde_json::to_string(&renamed).unwrap(),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (_, said) = ask(app.clone(), get("/api/v1/notifications/targets")).await;
        let all = json::<Vec<Target>>(&said);
        assert_eq!(all[0].name, "phone");
        assert_eq!(
            all[0].service,
            Service::Ntfy {
                server: NTFY_SH.into(),
                topic: "mesh".into(),
                token: Secret {
                    value: None,
                    set: true
                },
            }
        );
        // Nowhere to reach: refused.
        let nowhere = Target {
            service: Service::Slack {
                url: "hooks.slack.com".into(),
            },
            ..target
        };
        let (status, _) = ask(
            app.clone(),
            send(
                "POST",
                "/api/v1/notifications/targets",
                serde_json::to_string(&nowhere).unwrap(),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        let (status, _) = ask(
            app,
            send(
                "DELETE",
                &format!("/api/v1/notifications/targets/{}", kept.id),
                String::new(),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
}
