// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The API both pretend radios answer on their control port, documented at
//! `/docs`: what can be done to the radio and its doing (`/actions`), what
//! it says as it goes (`/events`), the node it is (`/node`, in its file's
//! shape, and its channels), and how it is now (`/radio`, `/nodes`). Each
//! radio is a [`Fake`]; what is the same for both is here.

use crate::scenarios::{Kind, Scenario};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::{Json, Router};
use futures_util::{Stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::convert::Infallible;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use utoipa::{IntoParams, OpenApi, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use utoipa_scalar::Scalar;

/// A pretend radio, as its API reaches it.
pub trait Fake: Send + Sync + 'static {
    /// Its binary's name, as `fake-meshtastic`.
    fn name(&self) -> &'static str;
    /// Its mesh's icon, an SVG.
    fn icon(&self) -> &'static str;
    /// The scenarios it can have set up.
    fn scenarios(&self) -> &'static [Scenario];
    /// The commands of its own, declared as scenarios are, which `act`
    /// does too, at once and with no undo.
    fn commands(&self) -> &'static [Scenario] {
        &[]
    }
    /// Sets up a scenario, or does one of its commands, by its line, as a
    /// run; what it did, in words.
    fn act(&self, line: &str, run: u32) -> String;
    /// Undoes what a run brought, as far as it is still there; what it did.
    fn undo(&self, run: u32) -> String;
    /// The node it is, in its file's shape; its secrets left out unless
    /// asked for.
    fn node(&self, secrets: bool) -> Value;
    /// What its file holds, section by section and field by field.
    fn schema(&self) -> Value;
    /// The link to its channels and LoRa, as the apps share them, on a
    /// radio that has one.
    fn channel_url(&self) -> Option<String> {
        None
    }
    /// Sets its channels and LoRa from such a link.
    fn set_channel_url(&self, _url: &str) -> Result<(), String> {
        Err("no link to channels on this radio".into())
    }
    /// Lays part of a node's file over it, or, `whole`, has it be exactly
    /// that file; nothing if any of it is wrong, which is said.
    fn change(&self, file: Value, whole: bool) -> Result<(), String>;
    /// Its channels, slot by slot.
    fn channels(&self, secrets: bool) -> Vec<Value>;
    /// Sets the channel in a slot.
    fn set_channel(&self, slot: u8, channel: Value) -> Result<(), String>;
    /// Frees a slot.
    fn clear_channel(&self, slot: u8) -> Result<(), String>;
    /// How it is now.
    fn radio(&self) -> Value;
    /// What of how it is can be changed, field by field.
    fn radio_schema(&self) -> Value {
        serde_json::json!({"fields": []})
    }
    /// Changes how it is, as `radio_schema` says; nothing if any of it is
    /// wrong, which is said.
    fn change_radio(&self, _given: Value) -> Result<(), String> {
        Err("nothing of how this radio is can be changed".into())
    }
    /// The nodes it knows, each with its `id`, its `origin` and how it
    /// behaves.
    fn nodes(&self) -> Vec<Value>;
    /// What a node is made of, field by field, as `schema` says a file.
    fn node_schema(&self) -> Value;
    /// Makes a node, marked as a run's if one brings it; its id.
    fn add_node(&self, given: Value, run: Option<u32>) -> Result<String, String>;
    /// Has a node be as given.
    fn change_node(&self, id: &str, given: Value) -> Result<(), Refusal>;
    /// Forgets a node.
    fn remove_node(&self, id: &str) -> Result<(), Refusal>;
    /// Its conversations, the latest first, each with its last message.
    fn chats(&self) -> Vec<Value>;
    /// A conversation, with its messages.
    fn chat(&self, chat: &str) -> Option<Value>;
    /// Has a node say something in a conversation, heard by the radio as it
    /// would be; one not had before begins with it.
    /// What is said is marked as a run's if one has it said.
    fn say(
        &self,
        chat: &str,
        saying: crate::chats::Saying,
        run: Option<u32>,
    ) -> Result<crate::chats::ChatMessage, Refusal>;
    /// Forgets a conversation; whether there was one.
    fn forget_chat(&self, chat: &str) -> bool;
}

type Shared = Arc<dyn Fake>;

/// Why something asked of a radio was not done.
#[derive(Debug)]
pub enum Refusal {
    /// What it was asked of is not there.
    NotFound(String),
    /// It cannot be, as said.
    Invalid(String),
}

impl Refusal {
    fn answer(self) -> Response {
        match self {
            Self::NotFound(what) => refused(StatusCode::NOT_FOUND, what),
            Self::Invalid(why) => refused(StatusCode::UNPROCESSABLE_ENTITY, why),
        }
    }
}

/// What went wrong.
#[derive(Serialize, ToSchema)]
struct Error {
    error: String,
}

fn refused(status: StatusCode, error: impl Into<String>) -> Response {
    (
        status,
        Json(Error {
            error: error.into(),
        }),
    )
        .into_response()
}

/// A scenario, as `/scenarios` lists it.
#[derive(Serialize, ToSchema)]
struct ScenarioDoc {
    name: String,
    /// What it does.
    help: String,
    /// What it takes, by name, in order.
    args: Vec<ArgDoc>,
    /// As a line, in short.
    usage: String,
    /// Whether it can be undone: `{"can": "yes", "what": …}`, what undoing
    /// it takes away; `{"can": "no", "what": …}`, why not.
    #[schema(value_type = Object)]
    undo: crate::scenarios::Undo,
    /// Whether it is one of the user's own, from the `[fake] scenarios`
    /// directory, rather than one the radio brings.
    own: bool,
}

/// One of an action's arguments.
#[derive(Serialize, ToSchema)]
struct ArgDoc {
    name: String,
    /// What it is: `slot` (0 to the radio's last), `integer` or `decimal` (between `min`
    /// and `max`), `choice` (one of `values`), `word` (no spaces) or
    /// `text`.
    #[serde(rename = "type")]
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    values: Option<Vec<String>>,
    /// Whether it may be left out.
    optional: bool,
    help: String,
}

impl From<&Scenario> for ScenarioDoc {
    #[allow(clippy::cast_precision_loss)]
    fn from(action: &Scenario) -> Self {
        Self {
            name: action.name.into(),
            help: action.help.into(),
            usage: action.usage(),
            undo: action.undo,
            own: crate::stories::own(action.name),
            args: action
                .args
                .iter()
                .map(|arg| {
                    let (kind, min, max, values) = match arg.kind {
                        Kind::Slot => {
                            ("slot", Some(0.0), Some(f64::from(crate::slots() - 1)), None)
                        }
                        Kind::Integer { min, max } => {
                            ("integer", Some(min as f64), Some(max as f64), None)
                        }
                        Kind::Decimal { min, max } => ("decimal", Some(min), Some(max), None),
                        Kind::Choice { values } => (
                            "choice",
                            None,
                            None,
                            Some(values.iter().map(|v| (*v).to_owned()).collect()),
                        ),
                        Kind::Word => ("word", None, None, None),
                        Kind::Text => ("text", None, None, None),
                        Kind::Node => ("node", None, None, None),
                        Kind::Nodes => ("nodes", None, None, None),
                    };
                    ArgDoc {
                        name: arg.name.into(),
                        kind: kind.into(),
                        min,
                        max,
                        values,
                        optional: arg.optional,
                        help: arg.help.into(),
                    }
                })
                .collect(),
        }
    }
}

/// What setting up a scenario did.
#[derive(Serialize, ToSchema)]
struct Done {
    /// The line it was.
    line: String,
    /// What it did, in words.
    said: String,
    /// Its run, if it can be undone.
    run: Option<u32>,
}

#[derive(Deserialize, IntoParams)]
struct Secrets {
    /// With its secrets: keys, passwords, its channels' link.
    #[serde(default)]
    secrets: bool,
}

/// The scenarios it can have set up
///
/// Each by name, what it takes, in order, what it sets up, and whether it
/// can be undone (`undo.can`, `yes` and what undoing it takes away, or
/// `no` and why not). What a scenario needs, it brings.
#[utoipa::path(get, path = "/scenarios", tag = "scenarios",
    responses((status = 200, body = Vec<ScenarioDoc>)))]
async fn scenarios(State(fake): State<Shared>) -> Json<Vec<ScenarioDoc>> {
    Json(fake.scenarios().iter().map(ScenarioDoc::from).collect())
}

/// Sets up a scenario
///
/// What it takes, by name, as `/scenarios` says, as a JSON object; nothing,
/// or `{}`, for one that takes nothing. What it did comes back, and, if it
/// can be undone, its run, to undo at `/scenarios/runs/{id}`.
#[utoipa::path(post, path = "/scenarios/{name}", tag = "scenarios",
    params(("name" = String, Path, description = "The scenario's name")),
    request_body(content = Object, description = "What it takes, by name: `{}` for nothing"),
    responses(
        (status = 200, body = Done),
        (status = 404, description = "No such scenario", body = Error),
        (status = 422, description = "Not what it takes, as said", body = Error),
    ))]
async fn set_up(
    State(fake): State<Shared>,
    Path(name): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    let Some(scenario) = crate::scenarios::find(fake.scenarios(), &name) else {
        return refused(StatusCode::NOT_FOUND, format!("no scenario {name}"));
    };
    let given = if body.iter().all(u8::is_ascii_whitespace) {
        Map::new()
    } else {
        match serde_json::from_slice::<Map<String, Value>>(&body) {
            Ok(given) => given,
            Err(error) => {
                return refused(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("not a JSON object: {error}"),
                );
            }
        }
    };
    match scenario.line(&given) {
        Ok(line) => {
            let (run, said) = crate::stories::set_up(&fake, &line);
            crate::say!("scenario: {line} -> {said}");
            Json(Done { line, said, run }).into_response()
        }
        Err(wrong) => refused(StatusCode::UNPROCESSABLE_ENTITY, wrong),
    }
}

/// The scenarios set up
///
/// Those that can be undone and are not yet, the oldest first.
#[utoipa::path(get, path = "/scenarios/runs", tag = "scenarios",
    responses((status = 200, body = Vec<crate::scenarios::Run>)))]
async fn runs() -> Json<Vec<crate::scenarios::Run>> {
    Json(crate::scenarios::runs())
}

/// Undoes a scenario set up
///
/// What it brought, as far as it is still there: what was changed or gone
/// meanwhile is let be. What it did comes back.
#[utoipa::path(delete, path = "/scenarios/runs/{id}", tag = "scenarios",
    params(("id" = u32, Path, description = "The run's id")),
    responses(
        (status = 200, body = Undone),
        (status = 404, description = "No such run", body = Error),
    ))]
async fn undo(State(fake): State<Shared>, Path(id): Path<u32>) -> Response {
    let Some(run) = crate::scenarios::take(id) else {
        return refused(StatusCode::NOT_FOUND, format!("no run {id}"));
    };
    let said = fake.undo(id);
    crate::say!("scenario undone: {} -> {said}", run.line);
    Json(Undone { said }).into_response()
}

/// A line to do, as the command line writes it.
#[derive(Deserialize, ToSchema, IntoParams)]
struct Line {
    /// The line: a command, or `run` and a scenario and what it takes;
    /// `help` has them all.
    line: String,
}

/// What a command did.
#[derive(Serialize, ToSchema)]
struct Did {
    said: String,
}

/// Does a line
///
/// `run` and a scenario and what it takes, in order (`run chat 1`), one of
/// the radio's own commands (`crowd 60`), or a command: `say #1 as HOP1
/// hello`, `reply #1 as HOP1 I read you`, `react #1 👍 as HOP1`; `node Ana*
/// answers=always`, `node add long_name=Ana short_name=ANA`, `node forget
/// origin:crowd`, `node list`; `radio name "New node" NN`, `radio pos 43.36
/// -8.41`, `radio battery=55 config.lora.hopLimit=5`; `clear #1`, `undo 3`,
/// `help`. A conversation is `#slot`, `#channel` or `@node`; nodes are
/// picked by id, short name or name, a glob (`Ana*`), a `field:value`
/// (`role:ROUTER`) or `*`; what has spaces goes in quotes. `GET /commands`
/// has them all.
#[utoipa::path(post, path = "/command", tag = "commands", request_body = Line,
    responses(
        (status = 200, description = "Done", body = Did),
        (status = 422, description = "Not done, as said", body = Error),
    ))]
async fn command(State(fake): State<Shared>, Json(given): Json<Line>) -> Response {
    match crate::commands::run(&fake, &given.line) {
        Ok(said) => Json(Did { said }).into_response(),
        Err(wrong) => refused(StatusCode::UNPROCESSABLE_ENTITY, wrong),
    }
}

/// What a line can do
///
/// The commands every radio has, each its usage, what it does and lines
/// that use it; the radio's own, each with what it takes; its scenarios,
/// set up with `run`; and how nodes, conversations and values are written:
/// for help to be shown.
#[utoipa::path(get, path = "/commands", tag = "commands",
    responses((status = 200, body = Object)))]
async fn commands(State(fake): State<Shared>) -> Json<Value> {
    Json(crate::commands::listed(fake.as_ref()))
}

/// How a line may go on
///
/// The word being written, completed, or what comes next: each as the
/// line would read, ready for what follows, how it is shown and what it
/// does. One with the line as it is only says what comes.
#[utoipa::path(get, path = "/command/complete", tag = "commands", params(Line),
    responses((status = 200, body = Vec<crate::commands::Suggestion>)))]
async fn complete(
    State(fake): State<Shared>,
    Query(given): Query<Line>,
) -> Json<Vec<crate::commands::Suggestion>> {
    Json(crate::commands::complete(fake.as_ref(), &given.line))
}

/// What undoing a scenario did.
#[derive(Serialize, ToSchema)]
struct Undone {
    said: String,
}

/// What the radio says
///
/// Server-sent events, one for each thing the radio says it did or saw
/// done to it, as printed on its output: clients come and go, what they
/// ask and change, what is done to it. Each has its number as its event's
/// id. The last 500 said are kept: they come first, those after the one
/// `Last-Event-ID` gives, as a browser asks on following again, or all of
/// them.
#[utoipa::path(get, path = "/events", tag = "events",
    params(("Last-Event-ID" = Option<u64>, Header, description = "The last one had")),
    responses((status = 200, description = "A stream of them, each JSON", body = crate::Said,
        content_type = "text/event-stream")))]
async fn events(headers: HeaderMap) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let after = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok());
    let (past, live) = crate::following(after);
    let event = |(n, one): crate::Numbered| {
        Ok(Event::default()
            .id(n.to_string())
            .json_data(&one)
            .unwrap_or_default())
    };
    let live = futures_util::stream::unfold(live, |mut said| async move {
        loop {
            match said.recv().await {
                Ok(one) => return Some((one, said)),
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return None,
            }
        }
    });
    let stream = futures_util::stream::iter(past).chain(live).map(event);
    Sse::new(stream).keep_alive(KeepAlive::default())
}

/// How the radio is now
///
/// What it has besides what it is set to: its clients, its battery, the
/// nodes it knows, how its neighbours answer.
#[utoipa::path(get, path = "/radio", tag = "state",
    responses((status = 200, body = Object)))]
async fn radio(State(fake): State<Shared>) -> Json<Value> {
    let mut radio = fake.radio();
    if let Value::Object(fields) = &mut radio {
        fields.insert("clients".into(), crate::clients().into());
    }
    Json(radio)
}

/// What of how it is can be changed
///
/// Field by field, as `/node/schema` says a node's file: what it does as
/// it goes, as a MeshCore radio's battery, rather than what it is set to.
#[utoipa::path(get, path = "/radio/schema", tag = "state",
    responses((status = 200, body = Object)))]
async fn radio_schema(State(fake): State<Shared>) -> Json<Value> {
    Json(fake.radio_schema())
}

/// Changes how it is
///
/// Only what is given, as `/radio/schema` says.
#[utoipa::path(patch, path = "/radio", tag = "state",
    request_body(content = Object, description = "What of how it is to change"),
    responses(
        (status = 204, description = "Changed"),
        (status = 422, description = "Not what can be changed, as said: nothing changed", body = Error),
    ))]
async fn change_radio(State(fake): State<Shared>, Json(given): Json<Value>) -> Response {
    match fake.change_radio(given) {
        Ok(()) => {
            crate::say!("how the radio is changed through the API");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(wrong) => refused(StatusCode::UNPROCESSABLE_ENTITY, wrong),
    }
}

/// The nodes the radio knows
///
/// Each with its `id` and its `origin`: `made`, by the node's file, the API
/// or as the radio starts; `crowd`, of that scenario; on Meshtastic,
/// `contact`, a client's. And how it behaves: what it answers, its admin
/// key or passwords, as `/nodes/schema` says. None is special.
#[utoipa::path(get, path = "/nodes", tag = "nodes",
    responses((status = 200, body = Vec<Object>)))]
async fn nodes(State(fake): State<Shared>) -> Json<Vec<Value>> {
    Json(fake.nodes())
}

/// What a node is made of
///
/// Field by field, as `/node/schema` says a node's file.
#[utoipa::path(get, path = "/nodes/schema", tag = "nodes",
    responses((status = 200, body = Object)))]
async fn node_schema(State(fake): State<Shared>) -> Json<Value> {
    Json(fake.node_schema())
}

/// A node made
#[derive(Serialize, ToSchema)]
struct Made {
    id: String,
}

/// Makes a node
///
/// Heard at once, as it would be: on Meshtastic saying who it is and
/// where; on MeshCore advertising.
#[utoipa::path(post, path = "/nodes", tag = "nodes",
    request_body(content = Object, description = "The node, as `/nodes/schema` says"),
    responses(
        (status = 201, body = Made),
        (status = 422, description = "Not a node, as said", body = Error),
    ))]
async fn add_node(State(fake): State<Shared>, Json(given): Json<Value>) -> Response {
    match fake.add_node(given, None) {
        Ok(id) => {
            crate::say!("node {id} made through the API");
            (StatusCode::CREATED, Json(Made { id })).into_response()
        }
        Err(wrong) => refused(StatusCode::UNPROCESSABLE_ENTITY, wrong),
    }
}

/// A node
#[utoipa::path(get, path = "/nodes/{id}", tag = "nodes",
    params(("id" = String, Path, description = "Its id, as `/nodes` says it")),
    responses(
        (status = 200, body = Object),
        (status = 404, description = "No such node", body = Error),
    ))]
async fn node_by_id(State(fake): State<Shared>, Path(id): Path<String>) -> Response {
    match fake
        .nodes()
        .into_iter()
        .find(|node| node["id"] == id.as_str())
    {
        Some(node) => Json(node).into_response(),
        None => refused(StatusCode::NOT_FOUND, format!("no node {id}")),
    }
}

/// Changes a node
///
/// Wholly as given: what is not, as a new node has it. Heard at once, as
/// when made.
#[utoipa::path(put, path = "/nodes/{id}", tag = "nodes",
    params(("id" = String, Path, description = "Its id, as `/nodes` says it")),
    request_body(content = Object, description = "The node, as `/nodes/schema` says"),
    responses(
        (status = 204, description = "Changed"),
        (status = 404, description = "No such node", body = Error),
        (status = 422, description = "Not a node, as said", body = Error),
    ))]
async fn change_node(
    State(fake): State<Shared>,
    Path(id): Path<String>,
    Json(given): Json<Value>,
) -> Response {
    match fake.change_node(&id, given) {
        Ok(()) => {
            crate::say!("node {id} changed through the API");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(refusal) => refusal.answer(),
    }
}

/// Changes part of a node
///
/// Only what is given, over what it is: a field set to `null` as one not
/// given to a new node (on Meshtastic, `hops_away` not known). As the
/// panel changes many at once, the fields `/nodes/schema` marks `bulk`.
#[utoipa::path(patch, path = "/nodes/{id}", tag = "nodes",
    params(("id" = String, Path, description = "Its id, as `/nodes` says it")),
    request_body(content = Object, description = "Part of the node, as `/nodes/schema` says"),
    responses(
        (status = 204, description = "Changed"),
        (status = 404, description = "No such node", body = Error),
        (status = 422, description = "Not a node, as said", body = Error),
    ))]
async fn patch_seen_node(
    State(fake): State<Shared>,
    Path(id): Path<String>,
    Json(given): Json<Map<String, Value>>,
) -> Response {
    match change_some(fake.as_ref(), &id, given) {
        Ok(()) => {
            crate::say!("node {id} changed through the API");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(refusal) => refusal.answer(),
    }
}

/// Changes only what is given of a node, over what it is: a field given
/// `null` taken away. For the API and the commands alike.
pub fn change_some(fake: &dyn Fake, id: &str, given: Map<String, Value>) -> Result<(), Refusal> {
    let Some(node) = fake.nodes().into_iter().find(|node| node["id"] == id) else {
        return Err(Refusal::NotFound(format!("no node {id}")));
    };
    // What it is, as a node is given: only the fields its schema has.
    let schema = fake.node_schema();
    let keys: Vec<&str> = schema["fields"]
        .as_array()
        .map(|fields| fields.iter().filter_map(|f| f["key"].as_str()).collect())
        .unwrap_or_default();
    if let Some(unknown) = given.keys().find(|key| !keys.contains(&key.as_str())) {
        return Err(Refusal::Invalid(format!("unknown field `{unknown}`")));
    }
    let mut whole: Map<String, Value> = node
        .as_object()
        .map(|fields| {
            fields
                .iter()
                .filter(|(key, value)| keys.contains(&key.as_str()) && !value.is_null())
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default();
    for (key, value) in given {
        if value.is_null() {
            whole.remove(&key);
        } else {
            whole.insert(key, value);
        }
    }
    fake.change_node(id, Value::Object(whole))
}

/// Forgets a node
///
/// On MeshCore, its clients are told, as the firmware tells them; on
/// Meshtastic, as there, they learn of it only when they read the radio's
/// nodes again (`drop`).
#[utoipa::path(delete, path = "/nodes/{id}", tag = "nodes",
    params(("id" = String, Path, description = "Its id, as `/nodes` says it")),
    responses(
        (status = 204, description = "Forgotten"),
        (status = 404, description = "No such node", body = Error),
    ))]
async fn remove_node(State(fake): State<Shared>, Path(id): Path<String>) -> Response {
    match fake.remove_node(&id) {
        Ok(()) => {
            crate::say!("node {id} forgotten through the API");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(refusal) => refusal.answer(),
    }
}

/// The node it is
///
/// In its file's shape, as JSON; its secrets left out unless asked for.
#[utoipa::path(get, path = "/node", tag = "node", params(Secrets),
    responses((status = 200, body = Object)))]
async fn node(State(fake): State<Shared>, Query(asked): Query<Secrets>) -> Json<Value> {
    Json(fake.node(asked.secrets))
}

/// Changes part of the node
///
/// Only what is given, in its file's shape, laid over what it is field by
/// field, as its file is as it starts: a key, a section, or many. `null`
/// takes away what can be (its fixed location). Its clients are not told,
/// as a real radio's are not of another app's change; `drop` has them read
/// it.
#[utoipa::path(patch, path = "/node", tag = "node",
    request_body(content = Object, description = "Part of a node's file"),
    responses(
        (status = 204, description = "Changed"),
        (status = 422, description = "Not a node's file, as said: nothing changed", body = Error),
    ))]
async fn patch_node(State(fake): State<Shared>, Json(file): Json<Value>) -> Response {
    changed(fake.change(file, false))
}

/// Has the node be exactly this
///
/// As if it started with this file: what is not given is as a radio
/// starts with nothing.
#[utoipa::path(put, path = "/node", tag = "node",
    request_body(content = Object, description = "A node's file"),
    responses(
        (status = 204, description = "Changed"),
        (status = 422, description = "Not a node's file, as said: nothing changed", body = Error),
    ))]
async fn put_node(State(fake): State<Shared>, Json(file): Json<Value>) -> Response {
    changed(fake.change(file, true))
}

fn changed(done: Result<(), String>) -> Response {
    match done {
        Ok(()) => {
            crate::say!("the node changed through the API");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(wrong) => refused(StatusCode::UNPROCESSABLE_ENTITY, wrong),
    }
}

/// What the node's file holds
///
/// Section by section, each with its path in the file (`[]` for the top,
/// `["config", "lora"]`) and its fields: each its key, label, type
/// (`string`, `integer`, `decimal`, `boolean`, `enum` with its `values`,
/// `bytes` in base64, or `object` with its own `fields`), its default,
/// range, unit and help as said, whether it is a secret, or a list.
/// `channel_url` says whether the radio has a link to its channels.
#[utoipa::path(get, path = "/node/schema", tag = "node",
    responses((status = 200, body = Object)))]
async fn schema(State(fake): State<Shared>) -> Json<Value> {
    Json(fake.schema())
}

/// A link to channels and LoRa, as the apps share them.
#[derive(Serialize, Deserialize, ToSchema)]
struct ChannelUrl {
    #[schema(example = "https://meshtastic.org/e/#CgMSAQE…")]
    url: String,
}

/// The link to its channels
///
/// Its channels, each on in order, and its LoRa, as the apps share them
/// (`https://meshtastic.org/e/#…`): a secret, its keys in it.
#[utoipa::path(get, path = "/node/channel-url", tag = "node",
    responses(
        (status = 200, body = ChannelUrl),
        (status = 404, description = "No such link on this radio", body = Error),
    ))]
async fn channel_url(State(fake): State<Shared>) -> Response {
    match fake.channel_url() {
        Some(url) => Json(ChannelUrl { url }).into_response(),
        None => refused(StatusCode::NOT_FOUND, "no link to channels on this radio"),
    }
}

/// Sets its channels from a link
///
/// Every channel, and its LoRa, as the link has them: those it does not
/// have, freed.
#[utoipa::path(put, path = "/node/channel-url", tag = "node",
    request_body = ChannelUrl,
    responses(
        (status = 204, description = "Set"),
        (status = 404, description = "No such link on this radio", body = Error),
        (status = 422, description = "Not a link to channels", body = Error),
    ))]
async fn set_channel_url(State(fake): State<Shared>, Json(link): Json<ChannelUrl>) -> Response {
    if fake.channel_url().is_none() {
        return refused(StatusCode::NOT_FOUND, "no link to channels on this radio");
    }
    changed(fake.set_channel_url(&link.url))
}

/// The node as a file
///
/// How it is now, as a node's file, secrets and all: to start the radio
/// as it is later, with `--config`.
#[utoipa::path(get, path = "/node.toml", tag = "node",
    responses((status = 200, description = "The file", body = String, content_type = "application/toml")))]
async fn node_toml(State(fake): State<Shared>) -> Response {
    match toml::to_string(&fake.node(true)) {
        Ok(file) => ([(header::CONTENT_TYPE, "application/toml")], file).into_response(),
        Err(error) => refused(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// Its channels
///
/// Slot by slot, every one; their keys left out unless asked for.
#[utoipa::path(get, path = "/node/channels", tag = "node", params(Secrets),
    responses((status = 200, body = Vec<Object>)))]
async fn channels(State(fake): State<Shared>, Query(asked): Query<Secrets>) -> Json<Vec<Value>> {
    Json(fake.channels(asked.secrets))
}

fn slot_of(slot: u8, fake: &Shared, secrets: bool) -> Option<Value> {
    fake.channels(secrets).into_iter().nth(usize::from(slot))
}

/// A channel
#[utoipa::path(get, path = "/node/channels/{slot}", tag = "node",
    params(("slot" = u8, Path, description = "Its slot, from 0"), Secrets),
    responses(
        (status = 200, body = Object),
        (status = 404, description = "No such slot", body = Error),
    ))]
async fn channel(
    State(fake): State<Shared>,
    Path(slot): Path<u8>,
    Query(asked): Query<Secrets>,
) -> Response {
    match slot_of(slot, &fake, asked.secrets) {
        Some(channel) => Json(channel).into_response(),
        None => refused(StatusCode::NOT_FOUND, format!("no slot {slot}")),
    }
}

/// Sets a channel
///
/// The channel in a slot, as `/node/channels` shows one.
#[utoipa::path(put, path = "/node/channels/{slot}", tag = "node",
    params(("slot" = u8, Path, description = "Its slot, from 0")),
    request_body(content = Object, description = "The channel"),
    responses(
        (status = 204, description = "Set"),
        (status = 404, description = "No such slot", body = Error),
        (status = 422, description = "Not a channel, as said", body = Error),
    ))]
async fn set_channel(
    State(fake): State<Shared>,
    Path(slot): Path<u8>,
    Json(channel): Json<Value>,
) -> Response {
    if slot_of(slot, &fake, false).is_none() {
        return refused(StatusCode::NOT_FOUND, format!("no slot {slot}"));
    }
    changed(fake.set_channel(slot, channel))
}

/// Frees a slot
#[utoipa::path(delete, path = "/node/channels/{slot}", tag = "node",
    params(("slot" = u8, Path, description = "Its slot, from 0")),
    responses(
        (status = 204, description = "Freed"),
        (status = 404, description = "No such slot", body = Error),
        (status = 422, description = "One that cannot be, as said", body = Error),
    ))]
async fn clear_channel(State(fake): State<Shared>, Path(slot): Path<u8>) -> Response {
    if slot_of(slot, &fake, false).is_none() {
        return refused(StatusCode::NOT_FOUND, format!("no slot {slot}"));
    }
    changed(fake.clear_channel(slot))
}

/// Its conversations
///
/// One for each channel, `channel-` and its slot, and one for each node it
/// has written to or heard from directly, `node-` and its id; the latest
/// first, each with its last message and how many it has. Kept while the
/// radio runs, and gone with it.
#[utoipa::path(get, path = "/chats", tag = "chats",
    responses((status = 200, body = Vec<Object>)))]
async fn chats(State(fake): State<Shared>) -> Json<Vec<Value>> {
    Json(fake.chats())
}

/// A conversation
#[utoipa::path(get, path = "/chats/{chat}", tag = "chats",
    params(("chat" = String, Path, description = "Its id: `channel-2`, `node-` and a node's id")),
    responses(
        (status = 200, body = Object),
        (status = 404, description = "No such conversation", body = Error),
    ))]
async fn chat(State(fake): State<Shared>, Path(chat): Path<String>) -> Response {
    match fake.chat(&chat) {
        Some(chat) => Json(chat).into_response(),
        None => refused(StatusCode::NOT_FOUND, format!("no conversation {chat}")),
    }
}

/// Says something in a conversation
///
/// A node says it, heard by the radio as it would be, and passed on to its
/// clients: on a channel, whoever is given; in a direct conversation, its
/// node. One not had before begins with it. A reaction is an emoji in
/// answer to a message.
#[utoipa::path(post, path = "/chats/{chat}/messages", tag = "chats",
    params(("chat" = String, Path, description = "Its id: `channel-2`, `node-` and a node's id")),
    request_body = crate::chats::Saying,
    responses(
        (status = 201, body = crate::chats::ChatMessage),
        (status = 404, description = "No such channel or node", body = Error),
        (status = 422, description = "Not what can be said, as said", body = Error),
    ))]
async fn say(
    State(fake): State<Shared>,
    Path(chat): Path<String>,
    Json(saying): Json<crate::chats::Saying>,
) -> Response {
    match fake.say(&chat, saying, None) {
        Ok(message) => (StatusCode::CREATED, Json(message)).into_response(),
        Err(refusal) => refusal.answer(),
    }
}

/// Forgets a conversation
///
/// Only the radio's record of it: its clients keep theirs, as a real
/// radio's do.
#[utoipa::path(delete, path = "/chats/{chat}", tag = "chats",
    params(("chat" = String, Path, description = "Its id")),
    responses(
        (status = 204, description = "Forgotten"),
        (status = 404, description = "No such conversation", body = Error),
    ))]
async fn forget_chat(State(fake): State<Shared>, Path(chat): Path<String>) -> Response {
    if fake.forget_chat(&chat) {
        crate::say!("chat {chat} forgotten through the API");
        StatusCode::NO_CONTENT.into_response()
    } else {
        refused(StatusCode::NOT_FOUND, format!("no conversation {chat}"))
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        description = "A pretend radio, to work on meshctl without one: what can be done to it, \
                       what it says as it goes, the node it is and how it is now. It transmits \
                       nothing, anywhere.",
        license(name = "GPL-3.0-or-later", identifier = "GPL-3.0-or-later"),
    ),
    tags(
        (name = "scenarios", description = "What it can have set up, and undo"),
        (name = "commands", description = "What it can be had do, in a line"),
        (name = "events", description = "What it says as it goes"),
        (name = "node", description = "The node it is, as its file says it"),
        (name = "nodes", description = "The nodes it sees"),
        (name = "chats", description = "Its conversations, as it goes"),
        (name = "state", description = "How it is now"),
    )
)]
struct Doc;

/// The panel: the API, to use by hand, at `/`.
const PANEL: &str = include_str!("panel.html");

/// Scalar's page, pinned, under the radio's name and its mesh's icon.
const PAGE: &str = r##"<!doctype html>
<html lang="en">
  <head>
    <title>$name API</title>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <link rel="icon" type="image/svg+xml" href="/favicon.svg" />
  </head>
  <body>
    <script id="api-reference" type="application/json" data-configuration='{"showDeveloperTools":"never","agent":{"disabled":true}}'>$spec</script>
    <script src="https://cdn.jsdelivr.net/npm/@scalar/api-reference@1.76.4"></script>
  </body>
</html>
"##;

/// The API of a pretend radio, its reference at `/docs` and the document
/// behind it at `/openapi.json`.
pub fn router(fake: Shared) -> Router {
    let (router, mut doc) = OpenApiRouter::with_openapi(Doc::openapi())
        .routes(routes!(scenarios))
        .routes(routes!(set_up))
        .routes(routes!(runs))
        .routes(routes!(undo))
        .routes(routes!(command))
        .routes(routes!(commands))
        .routes(routes!(complete))
        .routes(routes!(events))
        .routes(routes!(radio, change_radio))
        .routes(routes!(radio_schema))
        .routes(routes!(nodes, add_node))
        .routes(routes!(node_schema))
        .routes(routes!(
            node_by_id,
            change_node,
            patch_seen_node,
            remove_node
        ))
        .routes(routes!(chats))
        .routes(routes!(chat, forget_chat))
        .routes(routes!(say))
        .routes(routes!(node, patch_node, put_node))
        .routes(routes!(node_toml))
        .routes(routes!(schema))
        .routes(routes!(channel_url, set_channel_url))
        .routes(routes!(channels))
        .routes(routes!(channel, set_channel, clear_channel))
        .with_state(Arc::clone(&fake))
        .split_for_parts();
    doc.info.title = fake.name().to_owned();
    doc.info.version = env!("CARGO_PKG_VERSION").to_owned();
    let page = Scalar::new(doc.clone())
        .custom_html(PAGE.replace("$name", fake.name()))
        .to_html();
    let icon = fake.icon();
    // Its icon in the page, to take the theme's colour, its comments left out.
    let svg = icon.find("<svg").map_or(icon, |at| &icon[at..]);
    let panel = PANEL.replace("$name", fake.name()).replace("$icon", svg);
    router
        .route("/", axum::routing::get(move || async move { Html(panel) }))
        .route(
            "/docs",
            axum::routing::get(move || async move { Html(page) }),
        )
        .route(
            "/openapi.json",
            axum::routing::get(move || async move { Json(doc) }),
        )
        .route(
            "/favicon.svg",
            axum::routing::get(
                move || async move { ([(header::CONTENT_TYPE, "image/svg+xml")], icon) },
            ),
        )
        // Leaflet, meshctl's own copy, for the panel's map of where it is.
        .route(
            "/leaflet.js",
            axum::routing::get(|| async {
                ([(header::CONTENT_TYPE, "text/javascript")], LEAFLET_JS)
            }),
        )
        .route(
            "/leaflet.css",
            axum::routing::get(|| async { ([(header::CONTENT_TYPE, "text/css")], LEAFLET_CSS) }),
        )
}

const LEAFLET_JS: &str = include_str!("../../web/vendor/leaflet-1.9.4/dist/leaflet.js");
const LEAFLET_CSS: &str = include_str!("../../web/vendor/leaflet-1.9.4/dist/leaflet.css");
