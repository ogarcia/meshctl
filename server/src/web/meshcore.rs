// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What only MeshCore radios have: their own settings, which are not
//! Meshtastic's, and their figures, asked for now.

use super::AppState;
use super::settings::{Removal, refused};
use crate::radios::LoginFailure;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use meshctl_api::{
    Advert, ChannelOrder, CommandReply, Contact, Discover, Discovery, Error, ErrorCode,
    MeshcoreAir, MeshcoreChannelChange, MeshcoreChannelScope, MeshcoreChannels,
    MeshcoreManualRegions, MeshcoreRegions, MeshcoreSettings, MeshcoreStatus, MeshcoreWifi,
    MeshcoreWifiChange, MeshcoreWifiPassword, NewCommand, NewNodeLogin, NodeLogin, NodeRoute,
    RadioId, TelemetryAccess, TelemetryWatch, TelemetryWatchChange,
};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(settings, change_settings))
        .routes(routes!(status))
        .routes(routes!(air))
        .routes(routes!(wifi, change_wifi))
        .routes(routes!(wifi_password))
        .routes(routes!(channels))
        .routes(routes!(reorder_channels))
        .routes(routes!(set_channel, remove_channel))
        .routes(routes!(channel_link))
        .routes(routes!(channel_scope))
        .routes(routes!(reset_path))
        .routes(routes!(set_route))
        .routes(routes!(keep_contact))
        .routes(routes!(advert))
        .routes(routes!(discover))
        .routes(routes!(regions))
        .routes(routes!(search_regions))
        .routes(routes!(manual_regions))
        .routes(routes!(node_login, log_in_node, forget_node_password))
        .routes(routes!(node_command))
        .routes(routes!(telemetry_watch, watch_telemetry, unwatch_telemetry))
        .routes(routes!(telemetry_access, set_telemetry_access))
}

pub(super) fn login_failed(failure: LoginFailure) -> Response {
    let (status, error) = match failure {
        LoginFailure::NoSuchRadio => (StatusCode::NOT_FOUND, ErrorCode::NotFound),
        LoginFailure::NoLogin => (StatusCode::NOT_FOUND, ErrorCode::NoLogin),
        LoginFailure::NotOnRadio => (StatusCode::CONFLICT, ErrorCode::NotOnRadio),
        LoginFailure::NotConnected => (StatusCode::CONFLICT, ErrorCode::RadioNotConnected),
        LoginFailure::WrongPassword => (StatusCode::UNPROCESSABLE_ENTITY, ErrorCode::WrongPassword),
        LoginFailure::NotAdmin => (StatusCode::FORBIDDEN, ErrorCode::NotAdmin),
        LoginFailure::Invalid => (StatusCode::UNPROCESSABLE_ENTITY, ErrorCode::BadRequest),
        LoginFailure::NoAnswer => (StatusCode::GATEWAY_TIMEOUT, ErrorCode::RadioDidNotAnswer),
        LoginFailure::Refused(why) => {
            tracing::info!(why, "a login refused by the radio");
            (StatusCode::BAD_GATEWAY, ErrorCode::RadioRefused)
        }
        LoginFailure::Failed(err) => {
            tracing::error!(error = format_args!("{err:#}"), "login");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    (status, Json(Error { error })).into_response()
}

/// A node's login
///
/// The radio's login to a MeshCore node that takes one: a room, which sends
/// its posts only to those logged in, or a repeater or a sensor, which tell
/// what they are asked only to them. What it was let in as since it last
/// connected, if it logged in, and whether a password is kept for it.
#[utoipa::path(
    get,
    path = "/radios/{radio}/nodes/{node}/login",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = u32, Path, description = "The node's number"),
    ),
    responses(
        (status = 200, description = "The login", body = NodeLogin),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio, or it knows no such node that takes logins: `no_login`", body = Error),
    )
)]
async fn node_login(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, u32)>,
) -> Response {
    match state.radios.node_login(radio, node).await {
        Ok(login) => Json(login).into_response(),
        Err(failure) => login_failed(failure),
    }
}

/// Log in to a node
///
/// Logs the radio in to a MeshCore room, repeater or sensor, over the air:
/// with the password given, kept for the next login once known to be right;
/// with none, with the one kept, or as a guest. A room then sends the radio
/// the posts it does not have, which arrive as messages from the room, each
/// with its `author`. A room that does not take the password says no, or, if
/// it lets nobody in to read, nothing, as a repeater or a sensor does; and
/// then the radio stops waiting.
#[utoipa::path(
    post,
    path = "/radios/{radio}/nodes/{node}/login",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = u32, Path, description = "The node's number"),
    ),
    request_body = NewNodeLogin,
    responses(
        (status = 200, description = "Logged in", body = NodeLogin),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio, or it knows no such node that takes logins: `no_login`", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`; or no longer has the node, which meshctl alone keeps: `not_on_radio`, with nothing sent", body = Error),
        (status = 422, description = "The node did not take the password: `wrong_password`", body = Error),
        (status = 502, description = "The radio would not send it: `radio_refused`", body = Error),
        (status = 504, description = "The node did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn log_in_node(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, u32)>,
    Json(login): Json<NewNodeLogin>,
) -> Response {
    match state
        .radios
        .log_in_node(radio, node, login.password, login.search)
        .await
    {
        Ok(login) => Json(login).into_response(),
        Err(failure) => login_failed(failure),
    }
}

/// Send a command to a node's console
///
/// Runs a command on the console of a MeshCore repeater, room or sensor,
/// over the air, as its firmware's CLI takes them: as its admin, logged in
/// to first with the password kept if the radio has not since it
/// connected. Its answer, waited for (seconds, up to 45), comes back, and
/// on the event stream too, as `console` with the command it answers; none
/// if the node said nothing, as to a `reboot`, or it never came. Sent with
/// a prefix the node says back (firmware 1.10 on), to tell its answer from
/// any other. To the radio's own node, from firmware 14 on, it runs on its
/// own console, with no login and nothing sent over the air.
#[utoipa::path(
    post,
    path = "/radios/{radio}/nodes/{node}/console",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = u32, Path, description = "The node's number"),
    ),
    request_body = NewCommand,
    responses(
        (status = 200, description = "Its answer", body = CommandReply),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 403, description = "The radio is logged in to it as less than its admin: `not_admin`", body = Error),
        (status = 404, description = "There is no such radio, or it knows no such node that takes logins: `no_login`", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`; or no longer has the node: `not_on_radio`", body = Error),
        (status = 422, description = "Not a command: empty, or longer than 197 bytes: `bad_request`; or the node did not take the password kept: `wrong_password`", body = Error),
        (status = 504, description = "The node did not answer the login: `radio_did_not_answer`", body = Error),
    )
)]
async fn node_command(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, u32)>,
    Json(new): Json<NewCommand>,
) -> Response {
    match state.radios.node_command(radio, node, &new.command).await {
        Ok(reply) => Json(CommandReply {
            command: new.command.trim().to_owned(),
            reply,
        })
        .into_response(),
        Err(failure) => login_failed(failure),
    }
}

/// Forget a node's password
///
/// Forgets the password kept for a MeshCore node; a login made with it
/// stays.
#[utoipa::path(
    delete,
    path = "/radios/{radio}/nodes/{node}/login",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = u32, Path, description = "The node's number"),
    ),
    responses(
        (status = 200, description = "Forgotten", body = NodeLogin),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio, or it knows no such node that takes logins: `no_login`", body = Error),
    )
)]
async fn forget_node_password(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, u32)>,
) -> Response {
    match state.radios.forget_node_password(radio, node).await {
        Ok(login) => Json(login).into_response(),
        Err(failure) => login_failed(failure),
    }
}

/// A node's telemetry followed
///
/// Whether a radio follows a MeshCore repeater's or sensor's telemetry, and
/// how it goes: `null` if it does not. See `PUT` for what it takes.
#[utoipa::path(
    get,
    path = "/radios/{radio}/nodes/{node}/telemetry-watch",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = u32, Path, description = "The node's number"),
    ),
    responses(
        (status = 200, description = "How it goes, or `null` if not followed", body = Option<TelemetryWatch>),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio, or it knows no such repeater or sensor: `no_login`", body = Error),
    )
)]
async fn telemetry_watch(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, u32)>,
) -> Response {
    match state.radios.telemetry_watch(radio, node) {
        Ok(watch) => Json(watch).into_response(),
        Err(failure) => login_failed(failure),
    }
}

/// Follow a node's telemetry
///
/// Has a MeshCore repeater or sensor send its telemetry of its own accord
/// each time a reading watched moves further than said: its battery's
/// voltage, its temperature, or both. Each comes as a `request` event of
/// kind `telemetry`, `pushed`, kept with what it was asked. Kept, and asked
/// of it at once if the radio is connected, and whenever it connects; again
/// before the hour it takes it for is up. It takes it from firmware 1.19 on,
/// only from one logged in to it to read at least (with its read-only
/// password or its admin's: meshctl logs in with the one kept), and only
/// with a region to send it in. How that goes comes as `telemetry_watch`
/// events. Given again, what is watched changes.
#[utoipa::path(
    put,
    path = "/radios/{radio}/nodes/{node}/telemetry-watch",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = u32, Path, description = "The node's number"),
    ),
    request_body = TelemetryWatchChange,
    responses(
        (status = 200, description = "Followed", body = TelemetryWatch),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio, or it knows no such repeater or sensor: `no_login`", body = Error),
        (status = 422, description = "Nothing to watch, or out of bounds: `bad_request`", body = Error),
    )
)]
async fn watch_telemetry(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, u32)>,
    Json(change): Json<TelemetryWatchChange>,
) -> Response {
    match state.radios.watch_telemetry(radio, node, change).await {
        Ok(watch) => Json(watch).into_response(),
        Err(failure) => login_failed(failure),
    }
}

/// Stop following a node's telemetry
///
/// Forgets it, and asks the node to stop sending it if the radio is
/// connected; what it sends after, if anything, is not kept.
#[utoipa::path(
    delete,
    path = "/radios/{radio}/nodes/{node}/telemetry-watch",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = u32, Path, description = "The node's number"),
    ),
    responses(
        (status = 204, description = "No longer followed"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio, or it knows no such repeater or sensor: `no_login`", body = Error),
    )
)]
async fn unwatch_telemetry(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, u32)>,
) -> Response {
    match state.radios.unwatch_telemetry(radio, node).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => login_failed(failure),
    }
}

/// MeshCore regions
///
/// The regions a MeshCore radio's repeaters and rooms said they repeat
/// floods scoped to, each as it last said: every region with how many serve
/// it, and how many of those the radio hears straight, which are what
/// anything it floods reaches first; and whether it is asking them now.
#[utoipa::path(
    get,
    path = "/radios/{radio}/meshcore/regions",
    tag = "nodes",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 200, description = "The regions", body = MeshcoreRegions),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`", body = Error),
    )
)]
async fn regions(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.meshcore_regions(radio).await {
        Ok(regions) => Json(regions).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Search for regions
///
/// Asks a MeshCore radio's repeaters and rooms which regions they repeat
/// on: those it knows a path to, up to two hops away, the nearest first,
/// one at a time and spaced out, in the background. Each answer comes as
/// the request it is, and the regions are read again as it ends, told as
/// `synced`. Those that answered in the last ten minutes are not asked
/// again. This goes on the air, a direct request to each.
#[utoipa::path(
    post,
    path = "/radios/{radio}/meshcore/regions/search",
    tag = "nodes",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 202, description = "Searching, or nothing left to ask", body = MeshcoreRegions),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`", body = Error),
    )
)]
async fn search_regions(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.search_regions(radio).await {
        Ok(regions) => (StatusCode::ACCEPTED, Json(regions)).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Set the regions added by hand
///
/// The regions added by hand to a MeshCore radio, all of them: offered to
/// flood in beside those its repeaters said, for one no repeater heard said,
/// as a repeater may hear the radio and not be heard by it. Each by its name,
/// a `#` before or not, up to 30 bytes, no `*` nor commas; up to 32. Kept by
/// meshctl, nothing is written to the radio. Told as `synced`.
#[utoipa::path(
    put,
    path = "/radios/{radio}/meshcore/regions/manual",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    request_body = MeshcoreManualRegions,
    responses(
        (status = 200, description = "Kept, and the regions now", body = MeshcoreRegions),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 422, description = "Not a region, or too many: `invalid_settings`; not a MeshCore radio: `unsupported_kind`", body = Error),
    )
)]
async fn manual_regions(
    State(state): State<AppState>,
    Path(radio): Path<RadioId>,
    Json(wanted): Json<MeshcoreManualRegions>,
) -> Response {
    match state
        .radios
        .set_manual_regions(radio, &wanted.regions)
        .await
    {
        Ok(regions) => Json(regions).into_response(),
        Err(failure) => refused(failure),
    }
}

/// MeshCore channels
///
/// A MeshCore radio's channels, each by its kind: `Public`, every radio's;
/// a `#name`, whose secret its name gives; or one with a secret of its own.
/// Secrets are never shown here: a channel's link has its own.
#[utoipa::path(
    get,
    path = "/radios/{radio}/meshcore/channels",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 200, description = "The channels", body = MeshcoreChannels),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`", body = Error),
    )
)]
async fn channels(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.meshcore_channels(radio).await {
        Ok(channels) => Json(channels).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Reorder MeshCore channels
///
/// Puts the radio's channels in another order, given as the slots they have
/// now, every one once: to the first slots, the rest emptied. Secrets and
/// all go with each channel, and so does its history in meshctl. Read back
/// from the radio after, and told as `synced`.
#[utoipa::path(
    put,
    path = "/radios/{radio}/meshcore/channels/order",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    request_body = ChannelOrder,
    responses(
        (status = 204, description = "Reordered, and read back"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not every channel the radio has, once each: `invalid_settings`; not a MeshCore radio: `unsupported_kind`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn reorder_channels(
    State(state): State<AppState>,
    Path(radio): Path<RadioId>,
    Json(order): Json<ChannelOrder>,
) -> Response {
    match state
        .radios
        .reorder_meshcore_channels(radio, &order.order)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// Set a MeshCore channel
///
/// Puts a channel in a slot, a new one or in place of the one there. Its
/// secret, 16 bytes in hex, or left out: a `#name` takes its name's, and
/// any other a new random one, unless it keeps the name it had, and with it
/// its secret. Read back from the radio after, and told as `synced`.
#[utoipa::path(
    put,
    path = "/radios/{radio}/meshcore/channels/{index}",
    tag = "settings",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("index" = u32, Path, description = "The channel's slot"),
    ),
    request_body = MeshcoreChannelChange,
    responses(
        (status = 204, description = "Set, and read back"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a channel the radio can have: `invalid_settings`; the very same as another, name and secret: `duplicate_channel`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn set_channel(
    State(state): State<AppState>,
    Path((radio, index)): Path<(RadioId, u32)>,
    Json(wanted): Json<MeshcoreChannelChange>,
) -> Response {
    match state
        .radios
        .set_meshcore_channel(radio, index, &wanted)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// Remove a MeshCore channel
///
/// Empties its slot; the others stay where they are. Its conversation waits
/// for it, in no slot, and is back should the very same channel come back
/// (name and secret); or, with `history=forget`, is forgotten.
#[utoipa::path(
    delete,
    path = "/radios/{radio}/meshcore/channels/{index}",
    tag = "settings",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("index" = u32, Path, description = "The channel's slot"),
        Removal,
    ),
    responses(
        (status = 204, description = "Removed, and read back"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "No channel in that slot: `invalid_settings`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn remove_channel(
    State(state): State<AppState>,
    Path((radio, index)): Path<(RadioId, u32)>,
    Query(removal): Query<Removal>,
) -> Response {
    let forget = removal.history == meshctl_api::ChannelHistory::Forget;
    match state
        .radios
        .remove_meshcore_channel(radio, index, forget)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// Set a MeshCore channel's region
///
/// The region what is sent on a channel floods in, or `*` for none, or none
/// for the radio's default: kept by meshctl for the channel, whichever slot
/// it is in, as the radio keeps none per channel. Nothing is written to the
/// radio. Told as `synced`.
#[utoipa::path(
    put,
    path = "/radios/{radio}/meshcore/channels/{index}/scope",
    tag = "settings",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("index" = u32, Path, description = "The channel's slot"),
    ),
    request_body = MeshcoreChannelScope,
    responses(
        (status = 204, description = "Kept"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "No channel in that slot, or not a region: `invalid_settings`; not a MeshCore radio: `unsupported_kind`", body = Error),
    )
)]
async fn channel_scope(
    State(state): State<AppState>,
    Path((radio, index)): Path<(RadioId, u32)>,
    Json(wanted): Json<MeshcoreChannelScope>,
) -> Response {
    match state
        .radios
        .set_meshcore_channel_scope(radio, index, wanted.scope.as_deref())
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// MeshCore channel link
///
/// A channel's link, as the MeshCore apps read it, its secret in it: to
/// share it, in a QR or as text.
#[utoipa::path(
    get,
    path = "/radios/{radio}/meshcore/channels/{index}/link",
    tag = "secrets",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("index" = u32, Path, description = "The channel's slot"),
    ),
    responses(
        (status = 200, description = "The link", body = Contact),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "No channel in that slot: `invalid_settings`", body = Error),
    )
)]
async fn channel_link(
    State(state): State<AppState>,
    Path((radio, index)): Path<(RadioId, u32)>,
) -> Response {
    match state.radios.meshcore_channel_link(radio, index).await {
        Ok(url) => Json(Contact { url }).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Reset a node's path
///
/// Has a MeshCore radio forget the path it knows to a node: the next message
/// to it floods to find one. Nothing goes on the air now.
#[utoipa::path(
    post,
    path = "/radios/{radio}/nodes/{node}/reset-path",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = String, Path, description = "The node's id or number", example = "!90cda275"),
    ),
    responses(
        (status = 204, description = "Forgotten"),
        (status = 400, description = "That is neither a node id nor a number", body = Error),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`; not one of its contacts: `invalid_settings`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn reset_path(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, String)>,
) -> Response {
    let Some(num) = super::radios::node_num(&node) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(Error {
                error: ErrorCode::BadRequest,
            }),
        )
            .into_response();
    };
    match state.radios.reset_path(radio, num).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// What a contact may ask for of the radio's telemetry
///
/// What a MeshCore contact may ask the radio for of its telemetry, as the
/// radio keeps it with the contact: its battery, where it is, what its
/// sensors read. Each counts for a kind the radio shares with `allowed`
/// contacts only, in its settings. Read from the radio now.
#[utoipa::path(
    get,
    path = "/radios/{radio}/nodes/{node}/telemetry-access",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = u32, Path, description = "The node's number"),
    ),
    responses(
        (status = 200, description = "What it may ask for", body = TelemetryAccess),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`; not one of its contacts: `invalid_settings`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn telemetry_access(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, u32)>,
) -> Response {
    match state.radios.telemetry_access(radio, node).await {
        Ok(access) => Json(access).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Let a contact ask for the radio's telemetry
///
/// Lets a MeshCore contact ask the radio for what of its telemetry is said,
/// and no more; the rest of the contact, its favourite among it, as the
/// radio has it. Read back.
#[utoipa::path(
    put,
    path = "/radios/{radio}/nodes/{node}/telemetry-access",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = u32, Path, description = "The node's number"),
    ),
    request_body = TelemetryAccess,
    responses(
        (status = 200, description = "What it may ask for now", body = TelemetryAccess),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`; not one of its contacts: `invalid_settings`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn set_telemetry_access(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, u32)>,
    Json(access): Json<TelemetryAccess>,
) -> Response {
    match state.radios.set_telemetry_access(radio, node, access).await {
        Ok(access) => Json(access).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Set a node's route
///
/// Has a MeshCore radio go to a node along a route given by hand: through
/// those repeaters, each by the start of its key, in order from the radio
/// out; straight to it, with no hops. It keeps it until it learns another,
/// or is told to forget it. Nothing goes on the air now.
#[utoipa::path(
    put,
    path = "/radios/{radio}/nodes/{node}/route",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = String, Path, description = "The node's id or number", example = "!90cda275"),
    ),
    request_body = NodeRoute,
    responses(
        (status = 204, description = "Set"),
        (status = 400, description = "That is neither a node id nor a number", body = Error),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`; not one of its contacts, the radio's own, or not a route (hashes of 1 to 3 bytes in hex, 64 bytes at most): `invalid_settings`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn set_route(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, String)>,
    Json(route): Json<NodeRoute>,
) -> Response {
    let Some(num) = super::radios::node_num(&node) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(Error {
                error: ErrorCode::BadRequest,
            }),
        )
            .into_response();
    };
    match state.radios.set_route(radio, num, &route).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// Keep a node as a contact
///
/// Has a MeshCore radio keep a node it does not have among its contacts,
/// which it was heard of: one that advertised and the radio did not add
/// (contacts added by hand, not of a kind it adds, too far, or its list
/// full), or one it was had forget. Its key, kind and name, no path known.
/// Or one that answered a discovery and was never heard advertising: its
/// key and kind as it answered, straight, its id for a name until it
/// advertises, as its advert then names it and says where it is.
///
/// A Meshtastic radio is given the node as a shared contact, as its apps
/// send it before a direct message: who it is and its key, as meshctl keeps
/// them. Its firmware makes it a favourite, so it is not the first to go,
/// but on a Client Base; its node list is read again a while after.
#[utoipa::path(
    post,
    path = "/radios/{radio}/nodes/{node}/keep",
    tag = "nodes",
    params(
        ("radio" = RadioId, Path, description = "The radio's id"),
        ("node" = String, Path, description = "The node's id or number", example = "!90cda275"),
    ),
    responses(
        (status = 204, description = "Kept"),
        (status = 400, description = "That is neither a node id nor a number", body = Error),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "No such node, or not one heard with its key: `invalid_settings`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn keep_contact(
    State(state): State<AppState>,
    Path((radio, node)): Path<(RadioId, String)>,
) -> Response {
    let Some(num) = super::radios::node_num(&node) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(Error {
                error: ErrorCode::BadRequest,
            }),
        )
            .into_response();
    };
    match state.radios.keep_contact(radio, num).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// Advertise
///
/// Has a MeshCore radio say who it is: to those it hears directly, or with
/// `flood`, to the whole mesh. This goes on the air.
#[utoipa::path(
    post,
    path = "/radios/{radio}/advert",
    tag = "nodes",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    request_body = Advert,
    responses(
        (status = 204, description = "Sent"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn advert(
    State(state): State<AppState>,
    Path(radio): Path<RadioId>,
    Json(advert): Json<Advert>,
) -> Response {
    match state.radios.advert(radio, advert.flood).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// Discover nodes
///
/// Has a MeshCore radio ask the nodes it hears straight, its repeaters, its
/// sensors or both, who they are: zero hop, repeated by none. This goes on
/// the air. Each that answers comes on the event stream as `discovered`,
/// with the tag answered here, late and at random, up to a minute on: a
/// repeater answers four of these every two minutes at most, and none if
/// hidden or not repeating. A node not yet heard of is known by its key
/// alone, until it advertises.
#[utoipa::path(
    post,
    path = "/radios/{radio}/discover",
    tag = "nodes",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    request_body = Discover,
    responses(
        (status = 200, description = "Sent", body = Discovery),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Neither repeaters nor sensors: `invalid_settings`; not a MeshCore radio, or its firmware is before 1.19: `unsupported_kind`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn discover(
    State(state): State<AppState>,
    Path(radio): Path<RadioId>,
    Json(asked): Json<Discover>,
) -> Response {
    match state
        .radios
        .discover(radio, asked.repeaters, asked.sensors)
        .await
    {
        Ok(tag) => Json(Discovery { tag }).into_response(),
        Err(failure) => refused(failure),
    }
}

/// MeshCore settings
///
/// A MeshCore radio's own settings, as it last said them. Only while it is
/// connected.
#[utoipa::path(
    get,
    path = "/radios/{radio}/meshcore/settings",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 200, description = "The settings", body = MeshcoreSettings),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`", body = Error),
    )
)]
async fn settings(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.meshcore_settings(radio) {
        Ok(settings) => Json(settings).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Change MeshCore settings
///
/// Replaces them. Each that changes is sent as the radio takes it, and
/// applied at once, its LoRa settings too, with no reboot; then they are read
/// back from it, and arrive as `synced` on the event stream. A refusal
/// stops there: what was changed before it stays changed.
///
/// - `name`: up to 31 bytes.
/// - `frequency`: 150000 to 2500000 kHz; `bandwidth`: 7000 to 500000 Hz;
///   `spreading_factor`: 5 to 12; `coding_rate`: 5 to 8.
/// - `tx_power`: -9 to `max_tx_power` dBm.
/// - `repeat`: only on firmware that has it, and only on 433.000, 869.495
///   or 918.000 MHz.
#[utoipa::path(
    put,
    path = "/radios/{radio}/meshcore/settings",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    request_body = MeshcoreSettings,
    responses(
        (status = 204, description = "Changed, and read back"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not settings the radio can have: `invalid_settings`; not a MeshCore radio: `unsupported_kind`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn change_settings(
    State(state): State<AppState>,
    Path(radio): Path<RadioId>,
    Json(wanted): Json<MeshcoreSettings>,
) -> Response {
    match state.radios.change_meshcore_settings(radio, &wanted).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// MeshCore status
///
/// A MeshCore radio's battery, storage and figures, asked of it now: how
/// long it has been on, how busy and noisy it hears the air, what it has
/// sent and received. Each is none if its firmware does not say it.
#[utoipa::path(
    get,
    path = "/radios/{radio}/meshcore/status",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 200, description = "The figures", body = MeshcoreStatus),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn status(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.meshcore_status(radio).await {
        Ok(status) => Json(status).into_response(),
        Err(failure) => refused(failure),
    }
}

/// MeshCore air
///
/// How a MeshCore radio hears the air now, and nothing else: its noise
/// floor, the last packet's signal and its airtime. Light enough to ask
/// every second or two while charting it live, as its firmware measures its
/// noise floor anew every two seconds. `null` if its firmware does not say.
#[utoipa::path(
    get,
    path = "/radios/{radio}/meshcore/air",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 200, description = "How it hears the air, or `null`", body = Option<MeshcoreAir>),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn air(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.meshcore_air(radio).await {
        Ok(air) => Json(air).into_response(),
        Err(failure) => refused(failure),
    }
}

/// MeshCore Wi-Fi
///
/// A MeshCore radio's Wi-Fi, asked of its console now: the network it
/// joins, and whether it has, and where. `null` on firmware with none, as
/// it is built, or before 1.18.0. Only while it is connected.
#[utoipa::path(
    get,
    path = "/radios/{radio}/meshcore/wifi",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 200, description = "Its Wi-Fi, or `null`", body = Option<MeshcoreWifi>),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn wifi(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.meshcore_wifi(radio).await {
        Ok(wifi) => Json(wifi).into_response(),
        Err(failure) => refused(failure),
    }
}

/// Change MeshCore Wi-Fi
///
/// Changes what is given of a MeshCore radio's Wi-Fi, and nothing else. The
/// radio joins the network so changed only once it starts again, which
/// `reboot` has it do then: its link drops a moment, and for good if it
/// was over that Wi-Fi.
#[utoipa::path(
    put,
    path = "/radios/{radio}/meshcore/wifi",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    request_body = MeshcoreWifiChange,
    responses(
        (status = 204, description = "Changed"),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "A network or password it cannot keep: `invalid_settings`; not a MeshCore radio, or one with no Wi-Fi: `unsupported_kind`", body = Error),
        (status = 502, description = "The radio would not: `radio_refused`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn change_wifi(
    State(state): State<AppState>,
    Path(radio): Path<RadioId>,
    Json(change): Json<MeshcoreWifiChange>,
) -> Response {
    match state.radios.change_meshcore_wifi(radio, &change).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => refused(failure),
    }
}

/// MeshCore Wi-Fi password
///
/// The password of a MeshCore radio's Wi-Fi, asked of it on its own, as it
/// is wanted to be shown.
#[utoipa::path(
    get,
    path = "/radios/{radio}/meshcore/wifi/password",
    tag = "settings",
    params(("radio" = RadioId, Path, description = "The radio's id")),
    responses(
        (status = 200, description = "The password", body = MeshcoreWifiPassword),
        (status = 401, description = "The access token is missing or wrong", body = Error),
        (status = 404, description = "There is no such radio, or it has no Wi-Fi", body = Error),
        (status = 409, description = "The radio is not connected: `radio_not_connected`", body = Error),
        (status = 422, description = "Not a MeshCore radio: `unsupported_kind`", body = Error),
        (status = 504, description = "The radio did not answer: `radio_did_not_answer`", body = Error),
    )
)]
async fn wifi_password(State(state): State<AppState>, Path(radio): Path<RadioId>) -> Response {
    match state.radios.meshcore_wifi_password(radio).await {
        Ok(Some(password)) => Json(MeshcoreWifiPassword { password }).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(Error {
                error: ErrorCode::NotFound,
            }),
        )
            .into_response(),
        Err(failure) => refused(failure),
    }
}
