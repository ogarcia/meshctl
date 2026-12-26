// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Talking to the daemon: the API for reading and changing, the event stream
//! for following along, and the token when it asks for one.

use crate::traces::{Traceroute, TracerouteId};
use futures_util::lock::Mutex;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use gloo_net::http::{Request, RequestBuilder, Response};
use gloo_net::websocket::Message as Frame;
use gloo_net::websocket::futures::WebSocket;
use meshctl_api::events::{ClientMessage, EVENTS_PATH, Hello, ServerMessage};
use meshctl_api::{
    API_V1, Channel, ChannelHistory, ChannelOrder, ChannelSecret, Conversation, Error, ErrorCode,
    MapView, Message, MessageHit, MessageId, NewMessage, Node, NodeSettings, NodeSettingsChange,
    Packet, PacketFilter, Peer, Preferences, Radio, RadioId, RadioOrder, RadioSettings,
    SearchOrder, SectionChange, SectionSecret, SettingsApplied, SettingsSection, SightingId,
    Status, TOKEN_HEADER,
};
use serde::de::DeserializeOwned;
use std::rc::Rc;

/// Where the token is kept in the browser, once given.
const TOKEN_KEY: &str = "meshctl.token";

/// Where the radio last looked at is kept, to come back to it.
const RADIO_KEY: &str = "meshctl.radio";

/// Why the daemon did not do what it was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// It asks for a token, and the one we have (if any) is not it.
    Unauthorized,
    /// It cannot be reached, or stopped answering, or failed.
    Unreachable,
    /// It refused, and said why.
    Rejected(ErrorCode),
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn stored(key: &str) -> Option<String> {
    storage()?.get_item(key).ok()?.filter(|v| !v.is_empty())
}

fn store(key: &str, value: &str) {
    if let Some(storage) = storage() {
        let _ = storage.set_item(key, value);
    }
}

pub fn token() -> Option<String> {
    stored(TOKEN_KEY)
}

pub fn set_token(token: &str) {
    store(TOKEN_KEY, token);
}

pub fn last_radio() -> Option<RadioId> {
    stored(RADIO_KEY)?.parse().ok()
}

pub fn set_last_radio(radio: RadioId) {
    store(RADIO_KEY, &radio.to_string());
}

fn with_token(request: RequestBuilder) -> RequestBuilder {
    match token() {
        Some(token) => request.header(TOKEN_HEADER, &token),
        None => request,
    }
}

/// What is answering, and its version.
pub async fn version() -> Result<meshctl_api::Version, Failure> {
    get("/version").await
}

/// Whether the daemon takes this token: asked of it before it is kept,
/// with a call that needs one. Unreachable when it cannot be told.
pub async fn check_token(token: &str) -> Result<bool, Failure> {
    let response = Request::get(&url("/version"))
        .header(TOKEN_HEADER, token)
        .send()
        .await
        .map_err(|_| Failure::Unreachable)?;
    match response.status() {
        200..=299 => Ok(true),
        401 => Ok(false),
        _ => Err(Failure::Unreachable),
    }
}

fn url(path: &str) -> String {
    format!("{API_V1}{path}")
}

/// What an answer means: its body when it is a success, why not otherwise.
async fn answer(response: Result<Response, gloo_net::Error>) -> Result<Response, Failure> {
    let response = response.map_err(|_| Failure::Unreachable)?;
    match response.status() {
        200..=299 => Ok(response),
        401 => Err(Failure::Unauthorized),
        400..=499 => Err(response
            .json::<Error>()
            .await
            .map_or(Failure::Unreachable, |e| Failure::Rejected(e.error))),
        // The radio would not, or did not answer: the daemon says which.
        502 | 504 => Err(response
            .json::<Error>()
            .await
            .map_or(Failure::Unreachable, |e| Failure::Rejected(e.error))),
        _ => Err(Failure::Unreachable),
    }
}

/// As `answer`, and which setting it was, where the daemon says one it
/// would not have.
async fn answer_with_setting(
    response: Result<Response, gloo_net::Error>,
) -> Result<Response, (Failure, Option<String>)> {
    let response = response.map_err(|_| (Failure::Unreachable, None))?;
    if response.status() == 422 {
        return Err(response
            .json::<Error>()
            .await
            .map_or((Failure::Unreachable, None), |e| {
                (Failure::Rejected(e.error), e.setting)
            }));
    }
    answer(Ok(response))
        .await
        .map_err(|failure| (failure, None))
}

async fn get<T: DeserializeOwned>(path: &str) -> Result<T, Failure> {
    let response = answer(with_token(Request::get(&url(path))).send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

pub async fn radios() -> Result<Vec<Radio>, Failure> {
    get("/radios").await
}

pub async fn status(radio: RadioId) -> Result<Status, Failure> {
    get(&format!("/radios/{radio}/status")).await
}

/// The link that shares the radio's own node, as its kind's apps open it.
pub async fn contact(radio: RadioId) -> Result<meshctl_api::Contact, Failure> {
    get(&format!("/radios/{radio}/contact")).await
}

/// The link that shares a node the radio knows of, as its kind's apps open
/// it.
pub async fn node_contact(radio: RadioId, node: u32) -> Result<meshctl_api::Contact, Failure> {
    get(&format!("/radios/{radio}/nodes/{node}/contact")).await
}

pub async fn nodes(radio: RadioId) -> Result<Vec<Node>, Failure> {
    get(&format!("/radios/{radio}/nodes")).await
}

pub async fn channels(radio: RadioId) -> Result<Vec<Channel>, Failure> {
    get(&format!("/radios/{radio}/channels")).await
}

pub async fn conversations(radio: RadioId) -> Result<Vec<Conversation>, Failure> {
    get(&format!("/radios/{radio}/conversations")).await
}

/// The newest messages of a conversation, oldest first.
pub async fn messages(radio: RadioId, peer: Peer) -> Result<Vec<Message>, Failure> {
    let which = match peer {
        Peer::Channel { channel } => format!("channel={channel}"),
        Peer::Node { node } => format!("node={node}"),
    };
    get(&format!(
        "/radios/{radio}/messages?{which}&limit={THREAD_PAGE}"
    ))
    .await
}

/// How many messages of a conversation are read at a time.
pub const THREAD_PAGE: usize = 200;

/// Where in a conversation to read, from a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    Before(MessageId),
    After(MessageId),
    Around(MessageId),
}

/// A page of a conversation's messages, oldest first: before a message,
/// after one, or around one, half on each side.
pub async fn messages_in(radio: RadioId, peer: Peer, span: Span) -> Result<Vec<Message>, Failure> {
    let which = match peer {
        Peer::Channel { channel } => format!("channel={channel}"),
        Peer::Node { node } => format!("node={node}"),
    };
    let from = match span {
        Span::Before(id) => format!("before={id}"),
        Span::After(id) => format!("after={id}"),
        Span::Around(id) => format!("around={id}"),
    };
    get(&format!(
        "/radios/{radio}/messages?{which}&{from}&limit={THREAD_PAGE}"
    ))
    .await
}

/// How many messages found a page of them has: fewer, and there are no more.
pub const SEARCH_PAGE: usize = 50;

/// What to search a radio's messages for, and which page of what is found.
#[derive(Debug, Clone, Copy)]
pub struct SearchQuery<'a> {
    /// The words, each to be in the text.
    pub text: &'a str,
    /// Only in these conversations; in any, if none.
    pub peers: &'a [Peer],
    /// Only those this node wrote.
    pub author: Option<u32>,
    /// Only those whose sender gave this name.
    pub sender: Option<&'a str>,
    pub order: SearchOrder,
    /// Older than this one, the newest first, for the next page.
    pub before: Option<MessageId>,
    /// Past so many, the most relevant first, for the next page.
    pub offset: usize,
}

/// The messages a radio keeps with every word looked for, as a query says.
pub async fn search_messages(
    radio: RadioId,
    search: &SearchQuery<'_>,
) -> Result<Vec<MessageHit>, Failure> {
    let mut query = format!(
        "q={}&limit={SEARCH_PAGE}",
        String::from(js_sys::encode_uri_component(search.text))
    );
    let channels: Vec<String> = search
        .peers
        .iter()
        .filter_map(|peer| match peer {
            Peer::Channel { channel } => Some(channel.to_string()),
            Peer::Node { .. } => None,
        })
        .collect();
    let nodes: Vec<String> = search
        .peers
        .iter()
        .filter_map(|peer| match peer {
            Peer::Node { node } => Some(node.to_string()),
            Peer::Channel { .. } => None,
        })
        .collect();
    if !channels.is_empty() {
        query.push_str(&format!("&channels={}", channels.join(",")));
    }
    if !nodes.is_empty() {
        query.push_str(&format!("&nodes={}", nodes.join(",")));
    }
    if let Some(author) = search.author {
        query.push_str(&format!("&author={author}"));
    }
    if let Some(sender) = search.sender {
        query.push_str(&format!(
            "&sender={}",
            String::from(js_sys::encode_uri_component(sender))
        ));
    }
    if search.order == SearchOrder::Relevance {
        query.push_str("&order=relevance");
    }
    if let Some(before) = search.before {
        query.push_str(&format!("&before={before}"));
    }
    if search.offset > 0 {
        query.push_str(&format!("&offset={}", search.offset));
    }
    get(&format!("/radios/{radio}/messages/search?{query}")).await
}

pub async fn send_message(radio: RadioId, message: &NewMessage) -> Result<Message, Failure> {
    let request = with_token(Request::post(&url(&format!("/radios/{radio}/messages"))))
        .json(message)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Sends where the radio is to a channel or a node.
pub async fn share_position(
    radio: RadioId,
    share: &meshctl_api::PositionShare,
) -> Result<Message, Failure> {
    let request = with_token(Request::post(&url(&format!("/radios/{radio}/positions"))))
        .json(share)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// What a link holds, against what the radio has.
pub async fn read_link(
    radio: RadioId,
    address: &str,
) -> Result<meshctl_api::LinkContents, Failure> {
    let link = meshctl_api::Link {
        url: address.to_owned(),
        mode: meshctl_api::LinkMode::Add,
        lora: false,
    };
    let request = with_token(Request::post(&url(&format!("/radios/{radio}/links/read"))))
        .json(&link)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Adds what a link holds to the radio, or for channels puts them in place
/// of its own, as the link says.
/// What a web page says of itself, for its address in a message.
pub async fn link_preview(url: &str) -> Result<meshctl_api::LinkPreview, Failure> {
    get(&format!(
        "/link-preview?url={}",
        String::from(js_sys::encode_uri_component(url))
    ))
    .await
}

pub async fn add_link(radio: RadioId, link: &meshctl_api::Link) -> Result<(), Failure> {
    let request = with_token(Request::post(&url(&format!("/radios/{radio}/links"))))
        .json(link)
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Reads a conversation up to a message, never back.
pub async fn mark_read(
    radio: RadioId,
    peer: meshctl_api::Peer,
    up_to: meshctl_api::MessageId,
) -> Result<(), Failure> {
    let (channel, node) = match peer {
        meshctl_api::Peer::Channel { channel } => (Some(channel), None),
        meshctl_api::Peer::Node { node } => (None, Some(node)),
    };
    let read = meshctl_api::ConversationRead {
        channel,
        node,
        up_to,
    };
    let request = with_token(Request::post(&url(&format!(
        "/radios/{radio}/conversations/read"
    ))))
    .json(&read)
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Silences a conversation of a radio, or no longer.
pub async fn set_muted(
    radio: RadioId,
    peer: meshctl_api::Peer,
    muted: bool,
) -> Result<(), Failure> {
    let (channel, node) = match peer {
        meshctl_api::Peer::Channel { channel } => (Some(channel), None),
        meshctl_api::Peer::Node { node } => (None, Some(node)),
    };
    let mute = meshctl_api::ConversationMute {
        channel,
        node,
        muted,
    };
    let request = with_token(Request::post(&url(&format!(
        "/radios/{radio}/conversations/mute"
    ))))
    .json(&mute)
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// The packet that carried a message, as the radio heard or sent it.
pub async fn message_packet(
    radio: RadioId,
    id: meshctl_api::MessageId,
) -> Result<meshctl_api::Packet, Failure> {
    get(&format!("/radios/{radio}/messages/{id}/packet")).await
}

/// The ways a message came: each copy heard through a MeshCore radio.
pub async fn message_routes(
    radio: RadioId,
    id: meshctl_api::MessageId,
) -> Result<Vec<meshctl_api::MessageRoute>, Failure> {
    get(&format!("/radios/{radio}/messages/{id}/routes")).await
}

/// The ways a packet a MeshCore radio heard came, each copy.
pub async fn packet_routes(
    radio: RadioId,
    id: meshctl_api::SightingId,
) -> Result<Vec<meshctl_api::MessageRoute>, Failure> {
    get(&format!("/radios/{radio}/packets/{id}/routes")).await
}

/// Forgets a message the radio keeps, and the reactions to it: only in
/// meshctl, not on the mesh.
pub async fn forget_message(radio: RadioId, id: meshctl_api::MessageId) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!(
        "/radios/{radio}/messages/{id}"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// Forgets a conversation's messages, only in meshctl: a channel's,
/// which stays on the radio, or those exchanged with a node.
pub async fn forget_conversation(radio: RadioId, peer: meshctl_api::Peer) -> Result<(), Failure> {
    let which = match peer {
        meshctl_api::Peer::Channel { channel } => format!("channel={channel}"),
        meshctl_api::Peer::Node { node } => format!("node={node}"),
    };
    let request = with_token(Request::delete(&url(&format!(
        "/radios/{radio}/messages?{which}"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// The radio's login to a room.
pub async fn node_login(radio: RadioId, node: u32) -> Result<meshctl_api::NodeLogin, Failure> {
    get(&format!("/radios/{radio}/nodes/{node}/login")).await
}

/// Logs the radio in to a room: with a password, or with the one kept.
pub async fn log_in_node(
    radio: RadioId,
    node: u32,
    password: Option<String>,
    search: bool,
) -> Result<meshctl_api::NodeLogin, Failure> {
    let request = with_token(Request::post(&url(&format!(
        "/radios/{radio}/nodes/{node}/login"
    ))))
    .json(&meshctl_api::NewNodeLogin { password, search })
    .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Sends a command to a node's console, as its admin.
pub async fn node_command(radio: RadioId, node: u32, command: &str) -> Result<(), Failure> {
    let request = with_token(Request::post(&url(&format!(
        "/radios/{radio}/nodes/{node}/console"
    ))))
    .json(&meshctl_api::NewCommand {
        command: command.to_owned(),
    })
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Forgets the password kept for a room.
pub async fn forget_node_password(
    radio: RadioId,
    node: u32,
) -> Result<meshctl_api::NodeLogin, Failure> {
    let request = with_token(Request::delete(&url(&format!(
        "/radios/{radio}/nodes/{node}/login"
    ))));
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// What a MeshCore contact may ask the radio for of its telemetry.
pub async fn telemetry_access(
    radio: RadioId,
    node: u32,
) -> Result<meshctl_api::TelemetryAccess, Failure> {
    get(&format!("/radios/{radio}/nodes/{node}/telemetry-access")).await
}

/// Lets a MeshCore contact ask the radio for what of its telemetry is said.
pub async fn set_telemetry_access(
    radio: RadioId,
    node: u32,
    access: meshctl_api::TelemetryAccess,
) -> Result<meshctl_api::TelemetryAccess, Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/nodes/{node}/telemetry-access"
    ))))
    .json(&access)
    .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Whether the radio follows a MeshCore node's telemetry, and how it goes.
pub async fn telemetry_watch(
    radio: RadioId,
    node: u32,
) -> Result<Option<meshctl_api::TelemetryWatch>, Failure> {
    get(&format!("/radios/{radio}/nodes/{node}/telemetry-watch")).await
}

/// Follows a MeshCore node's telemetry, watching what is said, or changes
/// what.
pub async fn watch_telemetry(
    radio: RadioId,
    node: u32,
    change: meshctl_api::TelemetryWatchChange,
) -> Result<meshctl_api::TelemetryWatch, Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/nodes/{node}/telemetry-watch"
    ))))
    .json(&change)
    .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Stops following a MeshCore node's telemetry.
pub async fn unwatch_telemetry(radio: RadioId, node: u32) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!(
        "/radios/{radio}/nodes/{node}/telemetry-watch"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// Sends again one of ours on a MeshCore channel no repeater was heard
/// passing on: the same packet, kept as it was.
pub async fn resend_message(radio: RadioId, id: meshctl_api::MessageId) -> Result<(), Failure> {
    let request = with_token(Request::post(&url(&format!(
        "/radios/{radio}/messages/{id}/resend"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// Where whose settings are in the API: the radio's own, or another
/// node's, read and changed over the mesh as its admin.
fn at(radio: RadioId, node: Option<u32>) -> String {
    match node {
        Some(node) => format!("/radios/{radio}/nodes/{node}"),
        None => format!("/radios/{radio}"),
    }
}

/// Whose settings: a node's asked of it anew if `fresh`.
/// A radio's settings, or another node's: of a node's, only the parts
/// asked for are asked of it, if meshctl has them not or `fresh`, and what
/// meshctl has of the rest comes too.
pub async fn settings(
    radio: RadioId,
    node: Option<u32>,
    parts: &[String],
    fresh: bool,
) -> Result<NodeSettings, Failure> {
    let parts = parts.join(",");
    get(&format!(
        "{}/settings?parts={parts}&fresh={fresh}",
        at(radio, node)
    ))
    .await
}

/// A node's status message, asked of it apart from the rest of its settings:
/// none if its firmware has none, or it did not say.
pub async fn node_status(radio: RadioId, node: u32) -> Result<Option<String>, Failure> {
    get::<meshctl_api::NodeStatusMessage>(&format!("/radios/{radio}/nodes/{node}/settings/status"))
        .await
        .map(|answer| answer.status)
}

/// Tells a node administered over the mesh what to do with a node of its
/// own list: done once it acknowledges it.
pub async fn change_node_db(
    radio: RadioId,
    node: u32,
    change: &meshctl_api::NodeDbChange,
) -> Result<(), Failure> {
    let request = with_token(Request::post(&url(&format!(
        "/radios/{radio}/nodes/{node}/settings/nodes"
    ))))
    .json(change)
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

pub async fn change_settings(
    radio: RadioId,
    node: Option<u32>,
    change: &NodeSettingsChange,
) -> Result<SettingsApplied, (Failure, Option<String>)> {
    let request = with_token(Request::put(&url(&format!("{}/settings", at(radio, node)))))
        .json(change)
        .map_err(|_| (Failure::Unreachable, None))?;
    let response = answer_with_setting(request.send().await).await?;
    response
        .json()
        .await
        .map_err(|_| (Failure::Unreachable, None))
}

/// A secret of a section of the settings: asked for only to be shown, and
/// not kept.
pub async fn section_secret(
    radio: RadioId,
    node: Option<u32>,
    section: &str,
    field: &str,
) -> Result<SectionSecret, Failure> {
    get(&format!(
        "{}/secrets/sections/{section}/{field}",
        at(radio, node)
    ))
    .await
}

/// A channel's key itself: asked for only to be shown, and not kept.
pub async fn channel_secret(
    radio: RadioId,
    node: Option<u32>,
    index: u32,
) -> Result<ChannelSecret, Failure> {
    get(&format!("{}/secrets/channels/{index}", at(radio, node))).await
}

pub async fn sections(radio: RadioId) -> Result<Vec<SettingsSection>, Failure> {
    get(&format!("/radios/{radio}/sections")).await
}

/// Has whose node do something, as its admin.
pub async fn act(
    radio: RadioId,
    node: Option<u32>,
    action: meshctl_api::NodeAction,
) -> Result<(), Failure> {
    let request = with_token(Request::post(&url(&format!("{}/actions", at(radio, node)))))
        .json(&meshctl_api::ActionRequest { action })
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// The keys the radio takes admin requests from, over the mesh.
pub async fn admin_keys(
    radio: RadioId,
    node: Option<u32>,
) -> Result<meshctl_api::AdminKeys, Failure> {
    get(&format!("{}/admin-keys", at(radio, node))).await
}

/// Sets the keys the radio takes admin requests from: all of them.
pub async fn change_admin_keys(
    radio: RadioId,
    node: Option<u32>,
    keys: &meshctl_api::AdminKeys,
) -> Result<SettingsApplied, Failure> {
    let request = with_token(Request::put(&url(&format!(
        "{}/admin-keys",
        at(radio, node)
    ))))
    .json(keys)
    .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// The sections another node can be asked for, as its admin: asked of it,
/// over the mesh.
pub async fn node_sections(radio: RadioId, node: u32) -> Result<Vec<String>, Failure> {
    get(&format!("/radios/{radio}/nodes/{node}/sections")).await
}

/// One section of another node's settings, asked of it over the mesh; a
/// MeshCore node's, as meshctl read it before unless `fresh`.
pub async fn node_section(
    radio: RadioId,
    node: u32,
    section: &str,
    fresh: bool,
) -> Result<SettingsSection, Failure> {
    get(&format!(
        "/radios/{radio}/nodes/{node}/sections/{section}?fresh={fresh}"
    ))
    .await
}

pub async fn change_section(
    radio: RadioId,
    node: Option<u32>,
    section: &str,
    values: std::collections::BTreeMap<String, serde_json::Value>,
    fixed_position: Option<meshctl_api::FixedPosition>,
) -> Result<SettingsApplied, Failure> {
    let request = with_token(Request::put(&url(&format!(
        "{}/sections/{section}",
        at(radio, node)
    ))))
    .json(&SectionChange {
        values,
        fixed_position,
    })
    .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// A radio's latest traceroutes, to any node: requests of their kind.
pub async fn traceroutes(radio: RadioId) -> Result<Vec<Traceroute>, Failure> {
    let requests: Vec<meshctl_api::Request> = get(&format!(
        "/radios/{radio}/requests?kind=traceroute&limit=100"
    ))
    .await?;
    Ok(requests.iter().filter_map(Traceroute::of).collect())
}

/// Traces the route to a node, on a channel: a request of its kind; on a
/// MeshCore radio, along the route given, if any, rather than its own.
pub async fn trace(
    radio: RadioId,
    node: u32,
    channel: u32,
    route: Option<meshctl_api::NodeRoute>,
) -> Result<Traceroute, Failure> {
    let new = meshctl_api::NewRequest {
        node,
        kind: meshctl_api::RequestKind::Traceroute,
        channel,
        seconds: None,
        route,
    };
    let request = ask(radio, &new).await?;
    Traceroute::of(&request).ok_or(Failure::Unreachable)
}

/// What a node was asked for through a radio, the newest first.
pub async fn requests(radio: RadioId, node: u32) -> Result<Vec<meshctl_api::Request>, Failure> {
    get(&format!("/radios/{radio}/requests?node={node}&limit=50")).await
}

/// Marks a node a favourite of a radio, or no longer.
pub async fn set_favorite(radio: RadioId, node: u32, favorite: bool) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/nodes/{node}/favorite"
    ))))
    .json(&meshctl_api::NodeFavorite { favorite })
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Ignores a node, or no longer.
pub async fn set_ignored(radio: RadioId, node: u32, ignored: bool) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/nodes/{node}/ignored"
    ))))
    .json(&meshctl_api::NodeIgnored { ignored })
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Has the radio stay silent as a node writes to it, or no longer.
pub async fn set_node_muted(radio: RadioId, node: u32, muted: bool) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/nodes/{node}/muted"
    ))))
    .json(&meshctl_api::NodeMuted { muted })
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Has the radio forget a node, and with `everything`, meshctl all it kept
/// of it besides; once the radio says it did.
pub async fn remove_node(radio: RadioId, node: u32, how: Forget) -> Result<(), Failure> {
    let query = match how {
        Forget::Radio => "",
        Forget::Everything => "?everything=true",
        Forget::Meshctl => "?history=true",
    };
    let request = with_token(Request::delete(&url(&format!(
        "/radios/{radio}/nodes/{node}{query}"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// How much of a node to forget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forget {
    /// The radio forgets it; meshctl keeps it, as no longer on the radio.
    Radio,
    /// The radio forgets it, and meshctl all it kept of it.
    Everything,
    /// meshctl alone forgets all it kept of it, and reads it again from the
    /// radio.
    Meshctl,
}

/// A node's telemetry over the latest so many seconds.
pub async fn node_telemetry(
    radio: RadioId,
    node: u32,
    window: u32,
) -> Result<meshctl_api::NodeTelemetry, Failure> {
    get(&format!(
        "/radios/{radio}/nodes/{node}/telemetry?window={window}"
    ))
    .await
}

/// A node's page as a ZIP to keep, over the latest `window` seconds: the
/// name the daemon gives it, and its bytes.
pub async fn export_node(
    radio: RadioId,
    node: u32,
    window: u32,
    lang: &str,
) -> Result<(String, Vec<u8>), Failure> {
    let path = format!("/radios/{radio}/nodes/{node}/export?window={window}&lang={lang}");
    let response = answer(with_token(Request::get(&url(&path))).send().await).await?;
    let name = response
        .headers()
        .get("content-disposition")
        .and_then(|d| {
            d.split("filename=\"")
                .nth(1)
                .map(|n| n.trim_end_matches('"').to_owned())
        })
        .unwrap_or_else(|| format!("meshctl-{node:08x}.zip"));
    let bytes = response.binary().await.map_err(|_| Failure::Unreachable)?;
    Ok((name, bytes))
}

/// What a node last told a radio of each kind.
pub async fn node_latest(radio: RadioId, node: u32) -> Result<meshctl_api::NodeLatest, Failure> {
    get(&format!("/radios/{radio}/nodes/{node}/latest")).await
}

/// What is amiss with a node a radio knows of.
pub async fn node_checks(
    radio: RadioId,
    node: u32,
) -> Result<Vec<meshctl_api::NodeCheck>, Failure> {
    get(&format!("/radios/{radio}/nodes/{node}/checks")).await
}

/// A page of the traceroutes to a node, the newest first: those before one,
/// for older pages.
pub async fn traceroutes_to(
    radio: RadioId,
    node: u32,
    before: Option<TracerouteId>,
) -> Result<Vec<Traceroute>, Failure> {
    let before = before.map_or_else(String::new, |id| format!("&before={id}"));
    let requests: Vec<meshctl_api::Request> = get(&format!(
        "/radios/{radio}/requests?node={node}&kind=traceroute&limit={TRACES_PAGE}{before}"
    ))
    .await?;
    Ok(requests.iter().filter_map(Traceroute::of).collect())
}

/// A page of what a node was asked for, the newest first: those before one,
/// for older pages.
pub async fn requests_page(
    radio: RadioId,
    node: u32,
    before: Option<meshctl_api::RequestId>,
) -> Result<Vec<meshctl_api::Request>, Failure> {
    let before = before.map_or_else(String::new, |id| format!("&before={id}"));
    get(&format!(
        "/radios/{radio}/requests?node={node}&limit={REQUESTS_PAGE}{before}"
    ))
    .await
}

/// Forgets what a node was asked for, but what still waits.
pub async fn forget_requests(radio: RadioId, node: u32) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!(
        "/radios/{radio}/requests?node={node}"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// Forgets the routes traced to a node but the latest, and those waiting.
pub async fn forget_traceroutes(radio: RadioId, node: u32) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!(
        "/radios/{radio}/requests?node={node}&kind=traceroute"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// How many requests a page of a node's has.
pub const REQUESTS_PAGE: usize = 20;

/// How many traceroutes a page of a node's has.
pub const TRACES_PAGE: usize = 20;

/// How long until a radio sends each paced kind of thing again.
pub async fn waits(radio: RadioId) -> Result<meshctl_api::Waits, Failure> {
    get(&format!("/radios/{radio}/waits")).await
}

pub async fn ask(
    radio: RadioId,
    new: &meshctl_api::NewRequest,
) -> Result<meshctl_api::Request, Failure> {
    let request = with_token(Request::post(&url(&format!("/radios/{radio}/requests"))))
        .json(new)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// How many packets a page of them has: fewer, and there are no more.
pub const PACKETS_PAGE: usize = 200;

/// The packets a radio heard that a filter lets through, the newest first:
/// before one, for older pages.
pub async fn packets(
    radio: RadioId,
    before: Option<SightingId>,
    filter: &PacketFilter,
) -> Result<Vec<Packet>, Failure> {
    // An enum as the query has it: its name, as JSON gives it.
    let name = |value: serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    let mut query = format!("limit={PACKETS_PAGE}");
    let mut add = |key: &str, value: Option<String>| {
        if let Some(value) = value {
            query.push_str(&format!("&{key}={value}"));
        }
    };
    add("before", before.map(|id| id.to_string()));
    add(
        "kind",
        filter
            .kind
            .and_then(|k| serde_json::to_value(k).ok())
            .map(name),
    );
    add("channel", filter.channel.map(|c| c.to_string()));
    add(
        "reach",
        filter
            .reach
            .and_then(|r| serde_json::to_value(r).ok())
            .map(name),
    );
    add("node", filter.node.map(|n| n.to_string()));
    add("not_from", filter.not_from.map(|n| n.to_string()));
    get(&format!("/radios/{radio}/packets?{query}")).await
}

pub async fn preferences() -> Result<Preferences, Failure> {
    get("/preferences").await
}

pub async fn save_preferences(preferences: &Preferences) -> Result<Preferences, Failure> {
    let request = with_token(Request::put(&url("/preferences")))
        .json(preferences)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// The emojis picked in the interface, the most used first.
pub async fn emojis() -> Result<Vec<String>, Failure> {
    get("/preferences/emojis").await
}

/// Counts an emoji picked; the emojis most used, as they are now.
pub async fn use_emoji(emoji: &str) -> Result<Vec<String>, Failure> {
    let used = meshctl_api::EmojiUsed {
        emoji: emoji.to_owned(),
    };
    let request = with_token(Request::post(&url("/preferences/emojis")))
        .json(&used)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// A MeshCore radio's own settings.
pub async fn meshcore_settings(radio: RadioId) -> Result<meshctl_api::MeshcoreSettings, Failure> {
    get(&format!("/radios/{radio}/meshcore/settings")).await
}

/// Changes a MeshCore radio's own settings, whole. If refused, which
/// setting it was, where the daemon says.
pub async fn set_meshcore_settings(
    radio: RadioId,
    settings: &meshctl_api::MeshcoreSettings,
) -> Result<(), (Failure, Option<String>)> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/meshcore/settings"
    ))))
    .json(settings)
    .map_err(|_| (Failure::Unreachable, None))?;
    answer_with_setting(request.send().await).await.map(|_| ())
}

/// A MeshCore radio's Wi-Fi, asked of it now: none if it has none.
pub async fn meshcore_wifi(radio: RadioId) -> Result<Option<meshctl_api::MeshcoreWifi>, Failure> {
    get(&format!("/radios/{radio}/meshcore/wifi")).await
}

/// A Meshtastic radio's log, as meshctl takes it, and where the radio
/// sends it.
pub async fn radio_log(radio: RadioId) -> Result<meshctl_api::RadioLog, Failure> {
    get(&format!("/radios/{radio}/log")).await
}

/// Has a Meshtastic radio send meshctl its log, or puts back where it sent
/// it before.
pub async fn set_radio_log(radio: RadioId, enabled: bool) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!("/radios/{radio}/log"))))
        .json(&meshctl_api::RadioLogChange { enabled })
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Changes a MeshCore radio's Wi-Fi: what is given of it.
pub async fn set_meshcore_wifi(
    radio: RadioId,
    change: &meshctl_api::MeshcoreWifiChange,
) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/meshcore/wifi"
    ))))
    .json(change)
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// A MeshCore radio's Wi-Fi password, asked for on its own.
pub async fn meshcore_wifi_password(
    radio: RadioId,
) -> Result<meshctl_api::MeshcoreWifiPassword, Failure> {
    get(&format!("/radios/{radio}/meshcore/wifi/password")).await
}

/// A MeshCore radio's figures, asked of it now.
pub async fn meshcore_status(radio: RadioId) -> Result<meshctl_api::MeshcoreStatus, Failure> {
    get(&format!("/radios/{radio}/meshcore/status")).await
}

/// How a MeshCore radio hears the air now, alone; none if its firmware does
/// not say.
pub async fn meshcore_air(radio: RadioId) -> Result<Option<meshctl_api::MeshcoreAir>, Failure> {
    get(&format!("/radios/{radio}/meshcore/air")).await
}

/// A MeshCore radio's channels, by their kind.
pub async fn meshcore_channels(radio: RadioId) -> Result<meshctl_api::MeshcoreChannels, Failure> {
    get(&format!("/radios/{radio}/meshcore/channels")).await
}

/// Puts a channel in a MeshCore radio's slot.
pub async fn set_meshcore_channel(
    radio: RadioId,
    index: u32,
    change: &meshctl_api::MeshcoreChannelChange,
) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/meshcore/channels/{index}"
    ))))
    .json(change)
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Puts a MeshCore radio's channels in another order, by their slots now.
pub async fn reorder_meshcore_channels(radio: RadioId, order: &[u32]) -> Result<(), Failure> {
    let order = ChannelOrder {
        order: order.to_vec(),
    };
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/meshcore/channels/order"
    ))))
    .json(&order)
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Keeps a MeshCore channel's region, or none for the radio's.
pub async fn set_channel_scope(
    radio: RadioId,
    index: u32,
    scope: Option<String>,
) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/meshcore/channels/{index}/scope"
    ))))
    .json(&meshctl_api::MeshcoreChannelScope { scope })
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Empties a MeshCore radio's slot, its messages kept aside or forgotten.
pub async fn remove_meshcore_channel(
    radio: RadioId,
    index: u32,
    history: ChannelHistory,
) -> Result<(), Failure> {
    let history = match history {
        ChannelHistory::Keep => "keep",
        ChannelHistory::Forget => "forget",
    };
    let request = with_token(Request::delete(&url(&format!(
        "/radios/{radio}/meshcore/channels/{index}?history={history}"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// A MeshCore channel's link, its secret in it.
/// A channel's link, to share it, as its radio's apps read it.
pub async fn channel_link(
    radio: RadioId,
    node: Option<u32>,
    index: u32,
) -> Result<meshctl_api::Contact, Failure> {
    get(&format!("{}/channels/{index}/link", at(radio, node))).await
}

pub async fn meshcore_channel_link(
    radio: RadioId,
    index: u32,
) -> Result<meshctl_api::Contact, Failure> {
    get(&format!("/radios/{radio}/meshcore/channels/{index}/link")).await
}

/// The regions a MeshCore radio's repeaters said they repeat on.
pub async fn meshcore_regions(radio: RadioId) -> Result<meshctl_api::MeshcoreRegions, Failure> {
    get(&format!("/radios/{radio}/meshcore/regions")).await
}

/// Has a MeshCore radio ask its repeaters their regions.
pub async fn search_regions(radio: RadioId) -> Result<meshctl_api::MeshcoreRegions, Failure> {
    let request = with_token(Request::post(&url(&format!(
        "/radios/{radio}/meshcore/regions/search"
    ))));
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Keeps the regions added by hand to a MeshCore radio as these.
pub async fn set_manual_regions(
    radio: RadioId,
    regions: Vec<String>,
) -> Result<meshctl_api::MeshcoreRegions, Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/meshcore/regions/manual"
    ))))
    .json(&meshctl_api::MeshcoreManualRegions { regions })
    .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Has a MeshCore radio forget its path to a node.
pub async fn reset_path(radio: RadioId, node: u32) -> Result<(), Failure> {
    let request = with_token(Request::post(&url(&format!(
        "/radios/{radio}/nodes/{node}/reset-path"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// Has a MeshCore radio go to a node along a route given by hand.
pub async fn set_route(
    radio: RadioId,
    node: u32,
    route: &meshctl_api::NodeRoute,
) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/nodes/{node}/route"
    ))))
    .json(route)
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Has a MeshCore radio keep a node it was heard of as one of its contacts.
pub async fn keep_contact(radio: RadioId, node: u32) -> Result<(), Failure> {
    let request = with_token(Request::post(&url(&format!(
        "/radios/{radio}/nodes/{node}/keep"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// Has a MeshCore radio say who it is: nearby, or to the whole mesh.
pub async fn advert(radio: RadioId, flood: bool) -> Result<(), Failure> {
    let request = with_token(Request::post(&url(&format!("/radios/{radio}/advert"))))
        .json(&meshctl_api::Advert { flood })
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Has a MeshCore radio ask the nodes it hears straight who they are: the
/// tag their answers come with on the event stream.
pub async fn discover(radio: RadioId, repeaters: bool, sensors: bool) -> Result<u32, Failure> {
    let request = with_token(Request::post(&url(&format!("/radios/{radio}/discover"))))
        .json(&meshctl_api::Discover { repeaters, sensors })
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    let sent: meshctl_api::Discovery = response.json().await.map_err(|_| Failure::Unreachable)?;
    Ok(sent.tag)
}

/// What meshctl keeps, and how much room it takes.
pub async fn kept() -> Result<meshctl_api::Storage, Failure> {
    get("/storage").await
}

/// How long what meshctl keeps is kept.
pub async fn retention() -> Result<meshctl_api::Retention, Failure> {
    get("/storage/retention").await
}

/// Changes how long what meshctl keeps is kept; the daemon cleans at once.
pub async fn set_retention(
    retention: &meshctl_api::Retention,
) -> Result<meshctl_api::Retention, Failure> {
    let request = with_token(Request::put(&url("/storage/retention")))
        .json(retention)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Asks the daemon for a cleaning without a body, at `path`; what went.
async fn cleaning(path: &str) -> Result<meshctl_api::Cleaned, Failure> {
    let request = with_token(Request::post(&url(path)));
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Cleans away now what is kept for longer than it is kept.
pub async fn clean() -> Result<meshctl_api::Cleaned, Failure> {
    cleaning("/storage/clean").await
}

/// Forgets the conversations of channels no radio has any more.
pub async fn forget_gone_channels() -> Result<meshctl_api::Cleaned, Failure> {
    cleaning("/storage/gone-channels").await
}

/// Forgets the direct conversations with nodes meshctl no longer keeps.
pub async fn forget_gone_directs() -> Result<meshctl_api::Cleaned, Failure> {
    cleaning("/storage/gone-directs").await
}

/// Forgets the terrain tiles kept for radio links.
pub async fn forget_terrain() -> Result<(), Failure> {
    let request = with_token(Request::delete(&url("/storage/terrain")));
    answer(request.send().await).await.map(|_| ())
}

/// The room the maps' tiles may take.
pub async fn map_cache() -> Result<meshctl_api::MapCache, Failure> {
    get("/storage/map-cache").await
}

/// Changes the room the maps' tiles may take; 0 keeps none.
pub async fn set_map_cache(
    cache: &meshctl_api::MapCache,
) -> Result<meshctl_api::MapCache, Failure> {
    let request = with_token(Request::put(&url("/storage/map-cache")))
        .json(cache)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Forgets the maps' tiles kept: fetched again as they are seen.
pub async fn forget_map_cache() -> Result<(), Failure> {
    let request = with_token(Request::delete(&url("/storage/map-cache")));
    answer(request.send().await).await.map(|_| ())
}

/// Places by their name, to download their maps, named in a language.
pub async fn search_places(
    name: &str,
    language: &str,
) -> Result<Vec<meshctl_api::MapPlace>, Failure> {
    get(&format!(
        "/maps/search?q={}&lang={}",
        String::from(js_sys::encode_uri_component(name)),
        String::from(js_sys::encode_uri_component(language)),
    ))
    .await
}

/// What downloading a part of the world would be.
pub async fn plan_zone(
    draft: &meshctl_api::MapZoneDraft,
) -> Result<meshctl_api::MapZonePlan, Failure> {
    let request = with_token(Request::post(&url("/maps/zones/plan")))
        .json(draft)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// The zones of maps downloaded, or being.
pub async fn map_zones() -> Result<Vec<meshctl_api::MapZone>, Failure> {
    get("/maps/zones").await
}

/// Begins downloading a zone of maps.
pub async fn add_zone(ask: &meshctl_api::MapZoneAsk) -> Result<meshctl_api::MapZone, Failure> {
    let request = with_token(Request::post(&url("/maps/zones")))
        .json(ask)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Downloads a zone of maps again, or what it lacks.
pub async fn update_zone(id: u32) -> Result<meshctl_api::MapZone, Failure> {
    let request = with_token(Request::post(&url(&format!("/maps/zones/{id}/update"))));
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Removes a zone of maps.
pub async fn remove_zone(id: u32) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!("/maps/zones/{id}"))));
    answer(request.send().await).await.map(|_| ())
}

/// What lies between two ends of a radio link, and what likely gets across.
pub async fn link_profile(
    ask: &meshctl_api::link::LinkAsk,
) -> Result<meshctl_api::link::LinkProfile, Failure> {
    let request = with_token(Request::post(&url("/link/profile")))
        .json(ask)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Every coverage kept, the newest first.
pub async fn coverages() -> Result<Vec<meshctl_api::link::Coverage>, Failure> {
    get("/coverage").await
}

/// Works a coverage out, kept and shown: it takes a while.
pub async fn work_out_coverage(
    ask: &meshctl_api::link::CoverageAsk,
) -> Result<meshctl_api::link::Coverage, Failure> {
    let request = with_token(Request::post(&url("/coverage")))
        .json(ask)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Renames a coverage, or shows it or hides it.
pub async fn change_coverage(
    id: i64,
    change: &meshctl_api::link::CoverageChange,
) -> Result<meshctl_api::link::Coverage, Failure> {
    let request = with_token(Request::patch(&url(&format!("/coverage/{id}"))))
        .json(change)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Forgets a coverage.
pub async fn forget_coverage(id: i64) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!("/coverage/{id}"))));
    answer(request.send().await).await.map(|_| ())
}

/// A coverage's image, as PNG.
pub async fn coverage_image(id: i64) -> Result<Vec<u8>, Failure> {
    let request = with_token(Request::get(&url(&format!("/coverage/{id}/image"))));
    let response = answer(request.send().await).await?;
    response.binary().await.map_err(|_| Failure::Unreachable)
}

/// Adds a radio, or changes one when given its id.
pub async fn save_radio(
    radio: Option<RadioId>,
    settings: &RadioSettings,
) -> Result<Radio, Failure> {
    let request = match radio {
        Some(id) => Request::put(&url(&format!("/radios/{id}"))),
        None => Request::post(&url("/radios")),
    };
    let request = with_token(request)
        .json(settings)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Where the map was left for a radio, if it ever was moved.
pub async fn map_view(radio: RadioId) -> Result<Option<MapView>, Failure> {
    get(&format!("/radios/{radio}/map-view")).await
}

/// Keeps where the map was left for a radio.
/// Keeps how long ago a radio's nodes have to have been heard to be on its
/// map: none for every node.
pub async fn set_map_max_age(radio: RadioId, max_age: Option<u32>) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!("/radios/{radio}/map-max-age"))))
        .json(&meshctl_api::MapMaxAge { max_age })
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Keeps what a radio's links and coverages are worked out with, where
/// changed.
pub async fn set_link_params(
    radio: RadioId,
    params: &meshctl_api::link::LinkParams,
) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!("/radios/{radio}/link-params"))))
        .json(params)
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Where this device is, for radios set to be told.
pub async fn device_position(position: &meshctl_api::DevicePosition) -> Result<(), Failure> {
    let request = with_token(Request::put(&url("/device/position")))
        .json(position)
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Keeps whether a radio is told where the device is.
pub async fn set_share_location(radio: RadioId, share: bool) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/share-location"
    ))))
    .json(&meshctl_api::RadioShareLocation { share })
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Keeps whether a radio's MQTT broker has its certificate checked.
pub async fn set_mqtt_verify(radio: RadioId, verify: bool) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!("/radios/{radio}/mqtt-verify"))))
        .json(&meshctl_api::RadioMqttVerify { verify })
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Keeps a radio's battery settings.
pub async fn set_battery(
    radio: RadioId,
    battery: meshctl_api::BatterySettings,
) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!("/radios/{radio}/battery"))))
        .json(&battery)
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Keeps whether a radio's map shows its waypoints.
pub async fn set_map_waypoints(radio: RadioId, shown: bool) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/map-waypoints"
    ))))
    .json(&meshctl_api::waypoints::MapWaypoints { shown })
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Where a node was heard to be over the latest `window` seconds.
pub async fn node_track(
    radio: RadioId,
    node: u32,
    window: i64,
) -> Result<meshctl_api::NodeTrack, Failure> {
    get(&format!(
        "/radios/{radio}/nodes/{node}/track?window={window}"
    ))
    .await
}

/// Keeps whether a radio's map draws a node's track.
pub async fn set_map_track(radio: RadioId, node: u32, shown: bool) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/nodes/{node}/track"
    ))))
    .json(&meshctl_api::MapTrack { shown })
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// A radio's waypoints, those not gone.
pub async fn waypoints(radio: RadioId) -> Result<Vec<meshctl_api::waypoints::Waypoint>, Failure> {
    get(&format!("/radios/{radio}/waypoints")).await
}

/// Shares a waypoint through a radio, or changes one already shared.
pub async fn send_waypoint(
    radio: RadioId,
    id: Option<u32>,
    waypoint: &meshctl_api::waypoints::NewWaypoint,
) -> Result<meshctl_api::waypoints::Waypoint, Failure> {
    let request = match id {
        Some(id) => Request::put(&url(&format!("/radios/{radio}/waypoints/{id}"))),
        None => Request::post(&url(&format!("/radios/{radio}/waypoints"))),
    };
    let request = with_token(request)
        .json(waypoint)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Deletes a waypoint, for everyone or in meshctl alone.
/// The regions a MeshCore node knows, asked of its console.
pub async fn node_regions(radio: RadioId, node: u32) -> Result<meshctl_api::NodeRegions, Failure> {
    get(&format!("/radios/{radio}/nodes/{node}/regions")).await
}

/// Takes a MeshCore node's regions to those given; what it has after.
pub async fn change_node_regions(
    radio: RadioId,
    node: u32,
    wanted: &meshctl_api::NodeRegions,
) -> Result<meshctl_api::NodeRegions, Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/nodes/{node}/regions"
    ))))
    .json(wanted)
    .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Lets a node the radio knows log in to a MeshCore node as the bits say.
pub async fn change_access(
    radio: RadioId,
    node: u32,
    member: u32,
    bits: u8,
) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/nodes/{node}/access-list/{member}"
    ))))
    .json(&meshctl_api::AccessChange { bits })
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Takes one out of a MeshCore node's access list, by the start of its key.
pub async fn remove_access(radio: RadioId, node: u32, key_start: &str) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!(
        "/radios/{radio}/nodes/{node}/access-list/{key_start}"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// Has a MeshCore repeater forget a neighbour, or every one with none.
pub async fn forget_neighbours(
    radio: RadioId,
    node: u32,
    neighbour: Option<u32>,
) -> Result<(), Failure> {
    let path = match neighbour {
        Some(n) => format!("/radios/{radio}/nodes/{node}/neighbors/{n}"),
        None => format!("/radios/{radio}/nodes/{node}/neighbors"),
    };
    let request = with_token(Request::delete(&url(&path)));
    answer(request.send().await).await.map(|_| ())
}

pub async fn delete_waypoint(radio: RadioId, id: u32, everyone: bool) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!(
        "/radios/{radio}/waypoints/{id}?everyone={everyone}"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// Watches a waypoint's fence, or no longer.
pub async fn watch_waypoint(radio: RadioId, id: u32, watched: bool) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/waypoints/{id}/watched"
    ))))
    .json(&serde_json::json!({ "watched": watched }))
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

pub async fn save_map_view(radio: RadioId, view: &MapView) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!("/radios/{radio}/map-view"))))
        .json(view)
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// Puts the radios in this order, which names each of them once.
pub async fn order_radios(radios: &[RadioId]) -> Result<(), Failure> {
    let order = RadioOrder {
        radios: radios.to_vec(),
    };
    let request = with_token(Request::put(&url("/radios/order")))
        .json(&order)
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

pub async fn remove_radio(radio: RadioId) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!("/radios/{radio}"))));
    answer(request.send().await).await.map(|_| ())
}

/// Puts a radio's channels in another order, by the slots they have now.
pub async fn reorder_channels(
    radio: RadioId,
    node: Option<u32>,
    order: &[u32],
) -> Result<SettingsApplied, Failure> {
    let order = ChannelOrder {
        order: order.to_vec(),
    };
    let request = with_token(Request::put(&url(&format!(
        "{}/channels/order",
        at(radio, node)
    ))))
    .json(&order)
    .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Takes a channel off a radio, its messages kept aside or forgotten.
pub async fn remove_channel(
    radio: RadioId,
    node: Option<u32>,
    index: u32,
    history: ChannelHistory,
) -> Result<SettingsApplied, Failure> {
    let history = match history {
        ChannelHistory::Keep => "keep",
        ChannelHistory::Forget => "forget",
    };
    let request = with_token(Request::delete(&url(&format!(
        "{}/channels/{index}?history={history}",
        at(radio, node)
    ))));
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// The event stream, already past hello and ready.
pub struct Events {
    stream: SplitStream<WebSocket>,
}

/// The event stream's other way: what this page tells the daemon.
#[derive(Clone)]
pub struct Teller(Rc<Mutex<SplitSink<WebSocket, Frame>>>);

impl Teller {
    /// Tells the daemon something; lost if the stream is gone, as a new one
    /// is told again.
    pub async fn tell(&self, message: &ClientMessage) {
        let text = serde_json::to_string(message).expect("client messages serialize");
        let _ = self.0.lock().await.send(Frame::Text(text)).await;
    }
}

impl Events {
    pub async fn open() -> Result<(Self, Teller), Failure> {
        let location = web_sys::window().ok_or(Failure::Unreachable)?.location();
        let scheme = match location.protocol().as_deref() {
            Ok("https:") => "wss",
            _ => "ws",
        };
        let host = location.host().map_err(|_| Failure::Unreachable)?;
        let url = format!("{scheme}://{host}{API_V1}{EVENTS_PATH}");

        let mut socket = WebSocket::open(&url).map_err(|_| Failure::Unreachable)?;
        let hello = serde_json::to_string(&Hello { token: token() }).expect("hello serializes");
        socket
            .send(Frame::Text(hello))
            .await
            .map_err(|_| Failure::Unreachable)?;

        let (sink, stream) = socket.split();
        let mut events = Self { stream };
        match events.next().await {
            Some(ServerMessage::Ready) => Ok((events, Teller(Rc::new(Mutex::new(sink))))),
            Some(ServerMessage::Error {
                error: ErrorCode::Unauthorized,
            }) => Err(Failure::Unauthorized),
            _ => Err(Failure::Unreachable),
        }
    }

    /// The next message, or `None` once the stream is closed.
    pub async fn next(&mut self) -> Option<ServerMessage> {
        loop {
            match self.stream.next().await? {
                Ok(Frame::Text(text)) => {
                    if let Ok(message) = serde_json::from_str(&text) {
                        return Some(message);
                    }
                }
                Ok(Frame::Bytes(_)) => {}
                Err(_) => return None,
            }
        }
    }
}

/// The automatic replies, in the order they are tried in.
pub async fn auto_replies() -> Result<Vec<meshctl_api::AutoReply>, Failure> {
    get("/auto-replies").await
}

/// Changes an automatic reply, or adds one when given none.
pub async fn save_auto_reply(
    reply: Option<meshctl_api::AutoReplyId>,
    settings: &meshctl_api::AutoReplySettings,
) -> Result<meshctl_api::AutoReply, Failure> {
    let request = match reply {
        Some(id) => Request::put(&url(&format!("/auto-replies/{id}"))),
        None => Request::post(&url("/auto-replies")),
    };
    let request = with_token(request)
        .json(settings)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

pub async fn remove_auto_reply(reply: meshctl_api::AutoReplyId) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!("/auto-replies/{reply}"))));
    answer(request.send().await).await.map(|_| ())
}

pub async fn order_auto_replies(order: &[meshctl_api::AutoReplyId]) -> Result<(), Failure> {
    let order = meshctl_api::AutoReplyOrder {
        auto_replies: order.to_vec(),
    };
    let request = with_token(Request::put(&url("/auto-replies/order")))
        .json(&order)
        .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// What holds every automatic reply back.
pub async fn auto_reply_limits() -> Result<meshctl_api::AutoReplyLimits, Failure> {
    get("/auto-replies/limits").await
}

pub async fn save_auto_reply_limits(
    limits: &meshctl_api::AutoReplyLimits,
) -> Result<meshctl_api::AutoReplyLimits, Failure> {
    let request = with_token(Request::put(&url("/auto-replies/limits")))
        .json(limits)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// How busy each radio hears its channel, as it last said.
pub async fn channels_busy() -> Result<Vec<meshctl_api::ChannelBusy>, Failure> {
    get("/auto-replies/busy").await
}

/// What the app meshctl runs within lets be set: nothing outside one.
pub async fn app_settings() -> Result<meshctl_api::AppSettings, Failure> {
    get("/preferences/app").await
}

/// Has the app meshctl runs within save a file, asking the person where,
/// the window asking it saying `title`: true if saved, false if they
/// picked nowhere.
pub async fn save_in_app(
    name: &str,
    kind: &str,
    title: &str,
    bytes: &[u8],
) -> Result<bool, Failure> {
    #[derive(serde::Deserialize)]
    struct Outcome {
        saved: bool,
    }
    let path = format!(
        "/app/save?name={}&title={}",
        js_sys::encode_uri_component(name),
        js_sys::encode_uri_component(title)
    );
    let request = with_token(Request::post(&url(&path)))
        .header("Content-Type", kind)
        .body(js_sys::Uint8Array::from(bytes))
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    let outcome: Outcome = response.json().await.map_err(|_| Failure::Unreachable)?;
    Ok(outcome.saved)
}

pub async fn save_app_settings(
    settings: &meshctl_api::AppSettings,
) -> Result<meshctl_api::AppSettings, Failure> {
    let request = with_token(Request::put(&url("/preferences/app")))
        .json(settings)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// What meshctl notifies of.
pub async fn notifications() -> Result<meshctl_api::Notifications, Failure> {
    get("/preferences/notifications").await
}

pub async fn save_notifications(
    notifications: &meshctl_api::Notifications,
) -> Result<meshctl_api::Notifications, Failure> {
    let request = with_token(Request::put(&url("/preferences/notifications")))
        .json(notifications)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// The radios plugged in where the daemon runs.
pub async fn plugged() -> Result<Vec<meshctl_api::PluggedRadio>, Failure> {
    get("/devices").await
}

/// Asks the user, within an app that opens radios by USB, for leave to use
/// one; whether meshctl has it now.
pub async fn ask_plugged(address: &str) -> Result<bool, Failure> {
    let asked = meshctl_api::PluggedAsk {
        address: address.to_owned(),
    };
    let request = with_token(Request::post(&url("/devices/ask")))
        .json(&asked)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// The ways meshctl reaches radios here, beyond the network and serial
/// ports.
pub async fn ways() -> Result<meshctl_api::ConnectionWays, Failure> {
    get("/devices/ways").await
}

/// Looks for radios nearby by Bluetooth, a few seconds.
pub async fn bluetooth() -> Result<meshctl_api::NearbyRadios, Failure> {
    get("/devices/bluetooth").await
}

/// A file the daemon hands over: the name it gives it, and its bytes.
async fn attachment(path: &str, or: &str) -> Result<(String, Vec<u8>), Failure> {
    let response = answer(with_token(Request::get(&url(path))).send().await).await?;
    let name = response
        .headers()
        .get("content-disposition")
        .and_then(|d| {
            d.split("filename=\"")
                .nth(1)
                .map(|n| n.trim_end_matches('"').to_owned())
        })
        .unwrap_or_else(|| or.to_owned());
    let bytes = response.binary().await.map_err(|_| Failure::Unreachable)?;
    Ok((name, bytes))
}

/// Sends a file's bytes as they are.
fn with_bytes(request: RequestBuilder, bytes: &[u8]) -> Result<Request, Failure> {
    request
        .header("Content-Type", "application/octet-stream")
        .body(js_sys::Uint8Array::from(bytes))
        .map_err(|_| Failure::Unreachable)
}

/// A copy of a radio's own settings, made now: its name and its bytes.
pub async fn backup(radio: RadioId) -> Result<(String, Vec<u8>), Failure> {
    attachment(&format!("/radios/{radio}/backup"), "meshctl-backup").await
}

/// What putting a copy back on a radio would change.
pub async fn backup_preview(
    radio: RadioId,
    bytes: &[u8],
) -> Result<meshctl_api::BackupPreview, Failure> {
    let request = with_bytes(
        with_token(Request::post(&url(&format!(
            "/radios/{radio}/backup/preview"
        )))),
        bytes,
    )?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// Puts a copy back on a radio, its private key with it if `identity`.
pub async fn restore(radio: RadioId, bytes: &[u8], identity: bool) -> Result<(), Failure> {
    let request = with_bytes(
        with_token(Request::post(&url(&format!(
            "/radios/{radio}/backup/restore?identity={identity}"
        )))),
        bytes,
    )?;
    answer(request.send().await).await.map(|_| ())
}

/// The copies kept of a radio, and how often one is made on its own.
pub async fn backups(radio: RadioId) -> Result<meshctl_api::Backups, Failure> {
    get(&format!("/radios/{radio}/backups")).await
}

/// Makes a copy of a radio now, kept by the daemon.
pub async fn keep_backup(radio: RadioId) -> Result<meshctl_api::KeptBackup, Failure> {
    let request = with_token(Request::post(&url(&format!("/radios/{radio}/backups"))));
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

/// How often a copy of a radio is made on its own, and how many kept.
pub async fn set_backup_schedule(
    radio: RadioId,
    schedule: &meshctl_api::BackupSchedule,
) -> Result<(), Failure> {
    let request = with_token(Request::put(&url(&format!(
        "/radios/{radio}/backups/schedule"
    ))))
    .json(schedule)
    .map_err(|_| Failure::Unreachable)?;
    answer(request.send().await).await.map(|_| ())
}

/// A copy kept of a radio, by its name: its bytes.
pub async fn kept_backup(radio: RadioId, name: &str) -> Result<Vec<u8>, Failure> {
    attachment(&format!("/radios/{radio}/backups/{name}"), name)
        .await
        .map(|(_, bytes)| bytes)
}

/// Removes a copy kept of a radio.
pub async fn remove_backup(radio: RadioId, name: &str) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!(
        "/radios/{radio}/backups/{name}"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// Where notifications go besides the apps and the panel.
pub async fn targets() -> Result<Vec<meshctl_api::targets::Target>, Failure> {
    get("/notifications/targets").await
}

/// Keeps a destination: new, without an id; changed, with its own.
pub async fn save_target(
    target: &meshctl_api::targets::Target,
) -> Result<meshctl_api::targets::Target, Failure> {
    let request = if target.id == 0 {
        Request::post(&url("/notifications/targets"))
    } else {
        Request::put(&url(&format!("/notifications/targets/{}", target.id)))
    };
    let request = with_token(request)
        .json(target)
        .map_err(|_| Failure::Unreachable)?;
    let response = answer(request.send().await).await?;
    response.json().await.map_err(|_| Failure::Unreachable)
}

pub async fn delete_target(id: meshctl_api::targets::TargetId) -> Result<(), Failure> {
    let request = with_token(Request::delete(&url(&format!(
        "/notifications/targets/{id}"
    ))));
    answer(request.send().await).await.map(|_| ())
}

/// What a service, or the network, said when it would not: a destination
/// tried, a Telegram bot asked for its chats.
async fn said_no(response: Response) -> Result<String, Failure> {
    response
        .json::<meshctl_api::targets::Failed>()
        .await
        .map(|failed| failed.error)
        .map_err(|_| Failure::Unreachable)
}

/// Tries a destination: whether it took it, or what it said if not.
pub async fn test_target(
    target: &meshctl_api::targets::Target,
) -> Result<Result<(), String>, Failure> {
    let response = with_token(Request::post(&url("/notifications/targets/test")))
        .json(target)
        .map_err(|_| Failure::Unreachable)?
        .send()
        .await
        .map_err(|_| Failure::Unreachable)?;
    if response.status() == 502 {
        return Ok(Err(said_no(response).await?));
    }
    answer(Ok(response)).await.map(|_| Ok(()))
}

/// The chats a Telegram bot was written from lately: by its token, or a
/// destination's, kept; or what Telegram said if not.
pub async fn telegram_chats(
    request: &meshctl_api::targets::TelegramChatsRequest,
) -> Result<Result<Vec<meshctl_api::targets::TelegramChat>, String>, Failure> {
    let response = with_token(Request::post(&url("/notifications/telegram-chats")))
        .json(request)
        .map_err(|_| Failure::Unreachable)?
        .send()
        .await
        .map_err(|_| Failure::Unreachable)?;
    if response.status() == 502 {
        return Ok(Err(said_no(response).await?));
    }
    let response = answer(Ok(response)).await?;
    response
        .json()
        .await
        .map(Ok)
        .map_err(|_| Failure::Unreachable)
}
