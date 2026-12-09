// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Notifications told to the destinations set for them: each told, apart,
//! of the kinds of news it is set to be, of its radios, in the interface's
//! language, as its service takes them; a while again if it fails, and how
//! it last failed kept, to be said.

use crate::radios::Radios;
use crate::store::now;
use anyhow::{Context, Result, bail};
use meshctl_api::targets::{
    Auth, Delivery, Event, Failed, Kind, Method, Service, Target, TargetId, TelegramChat,
};
use meshctl_api::{Language, LinkNotice, Notification, WaypointEvent};
use serde_json::{Value as Json, json};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use ureq::Agent;

/// How long a service has to answer.
const WAIT: Duration = Duration::from_secs(10);

/// How long to wait before each new try, after one failed.
const AGAIN: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(30)];

/// The most of an error kept, in characters.
const ERROR_CHARS: usize = 300;

/// How each destination last failed, since it last went right.
fn failures() -> &'static Mutex<HashMap<TargetId, Failed>> {
    static FAILED: OnceLock<Mutex<HashMap<TargetId, Failed>>> = OnceLock::new();
    FAILED.get_or_init(Mutex::default)
}

/// How a destination last failed, if it did since it last went right.
pub fn failed(id: TargetId) -> Option<Failed> {
    failures()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
        .cloned()
}

fn keep(id: TargetId, outcome: &Result<()>) {
    let mut all = failures().lock().unwrap_or_else(|e| e.into_inner());
    match outcome {
        Ok(()) => {
            all.remove(&id);
        }
        Err(err) => {
            all.insert(
                id,
                Failed {
                    at: now(),
                    error: format!("{err:#}").chars().take(ERROR_CHARS).collect(),
                },
            );
        }
    }
}

/// Forgets how a destination failed, gone or changed.
pub fn forget(id: TargetId) {
    failures()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id);
}

fn agent() -> Agent {
    Agent::config_builder()
        .timeout_global(Some(WAIT))
        .http_status_as_error(false)
        .user_agent(concat!(
            "meshctl/",
            env!("CARGO_PKG_VERSION"),
            " (+https://meshctl.ogarcia.me)"
        ))
        .build()
        .into()
}

/// The kind of news a notification is.
pub fn event(notification: &Notification) -> Event {
    if notification.contacts_full {
        return Event::ContactsFull;
    }
    match (notification.link, &notification.waypoint) {
        (Some(LinkNotice::Lost), _) => Event::LinkLost,
        (Some(LinkNotice::Back), _) => Event::LinkBack,
        (None, Some(waypoint)) => match waypoint.event {
            WaypointEvent::Shared => Event::WaypointShared,
            WaypointEvent::Entered => Event::WaypointEntered,
            WaypointEvent::Left => Event::WaypointLeft,
        },
        (None, None) => Event::Message,
    }
}

/// A notification as a destination is told of it: its text only if it is
/// to be shown.
pub fn delivery(
    notification: &Notification,
    kind: Kind,
    show_text: bool,
    language: Language,
) -> Delivery {
    let mut notification = notification.clone();
    if !show_text {
        notification.text = None;
    }
    let about_radio = notification.contacts_full || notification.link.is_some();
    Delivery {
        kind,
        event: event(&notification),
        radio: notification.radio,
        radio_name: notification.radio_name.clone(),
        sender: (!about_radio).then(|| notification.sender.clone()),
        channel: notification.channel.clone(),
        text: notification.text.clone(),
        title: crate::notice_words::title(&notification),
        body: crate::notice_words::body(&notification, language),
        time: now(),
    }
}

/// Whether a destination is told of a kind of news, of a radio.
fn wants(target: &Target, kind: Kind, radio: meshctl_api::RadioId) -> bool {
    let kind = match kind {
        Kind::Message => target.messages,
        Kind::Waypoint => target.waypoints,
        Kind::System => target.system,
    };
    target.enabled && kind && target.radios.as_ref().is_none_or(|r| r.contains(&radio))
}

/// The interface's language, English if none was chosen: a server's has
/// no other to go by.
async fn language(radios: &Radios) -> Language {
    radios
        .preferences()
        .await
        .ok()
        .and_then(|p| p.language)
        .unwrap_or(Language::En)
}

/// Tells each destination that wants it, apart, without waiting for any.
pub async fn deliver(radios: &Radios, notification: &Notification, kind: Kind) {
    let targets = match radios.store.targets().await {
        Ok(targets) => targets,
        Err(err) => {
            tracing::warn!(error = format_args!("{err:#}"), "destinations");
            return;
        }
    };
    let wanted: Vec<Target> = targets
        .into_iter()
        .filter(|t| wants(t, kind, notification.radio))
        .collect();
    if wanted.is_empty() {
        return;
    }
    let language = language(radios).await;
    for target in wanted {
        let delivery = delivery(notification, kind, target.show_text, language);
        tokio::spawn(async move {
            let mut outcome = tell(&target.service, &delivery).await;
            for wait in AGAIN {
                if outcome.is_ok() {
                    break;
                }
                tokio::time::sleep(wait).await;
                outcome = tell(&target.service, &delivery).await;
            }
            if let Err(err) = &outcome {
                tracing::warn!(
                    target = target.id,
                    name = %target.name,
                    error = format_args!("{err:#}"),
                    "a destination was not told"
                );
            }
            keep(target.id, &outcome);
        });
    }
}

/// Tells a destination of a made-up notification, at once, once: how it
/// went.
pub async fn test(radios: &Radios, target: &Target) -> Result<()> {
    let language = language(radios).await;
    let notification = Notification {
        radio: 0,
        peer: meshctl_api::Peer::Channel { channel: 0 },
        message: 0,
        sender: "meshctl".to_owned(),
        radio_name: "meshctl".to_owned(),
        channel: Some("meshctl".to_owned()),
        text: meshctl_locales::panel()
            .said(language, "targets_test_text")
            .map(str::to_owned),
        waypoint: None,
        contacts_full: false,
        link: None,
    };
    let mut delivery = delivery(&notification, Kind::Message, true, language);
    delivery.title = "meshctl".to_owned();
    tell(&target.service, &delivery).await
}

/// What a service is sent: where, how, with which headers and what.
#[derive(Debug, PartialEq)]
struct Request {
    url: String,
    method: Method,
    headers: Vec<(String, String)>,
    body: Json,
}

/// The `Authorization` header of how a web address lets in, if it asks.
fn authorization(auth: Option<&Auth>) -> Option<(String, String)> {
    use base64::Engine as _;
    let value = match auth? {
        Auth::Basic { user, password } => {
            let both = format!("{user}:{}", password.get().unwrap_or_default());
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(both)
            )
        }
        Auth::Bearer { token } => format!("Bearer {}", token.get()?),
    };
    Some(("Authorization".to_owned(), value))
}

/// What each service is sent for a notification.
fn request(service: &Service, delivery: &Delivery) -> Result<Request> {
    let both = format!("{}\n{}", delivery.title, delivery.body);
    let post = |url: &str, body: Json| Request {
        url: url.to_owned(),
        method: Method::Post,
        headers: Vec::new(),
        body,
    };
    Ok(match service {
        Service::Generic { url, auth } => {
            let mut request = post(url, serde_json::to_value(delivery)?);
            request.headers.extend(authorization(auth.as_ref()));
            request
        }
        Service::Discord { url } => post(
            url,
            json!({
                "username": "meshctl",
                "embeds": [{ "title": delivery.title, "description": delivery.body }],
            }),
        ),
        Service::Slack { url } => post(
            url,
            json!({ "text": format!("*{}*\n{}", delivery.title, delivery.body) }),
        ),
        Service::Telegram { token, chat } => {
            let Some(token) = token.get() else {
                bail!("no bot token");
            };
            post(
                &format!("https://api.telegram.org/bot{token}/sendMessage"),
                json!({ "chat_id": chat, "text": both }),
            )
        }
        Service::Ntfy {
            server,
            topic,
            token,
        } => {
            let mut request = post(
                server.trim_end_matches('/'),
                json!({
                    "topic": topic,
                    "title": delivery.title,
                    "message": delivery.body,
                    "tags": ["satellite_antenna"],
                }),
            );
            if let Some(token) = token.get() {
                request
                    .headers
                    .push(("Authorization".to_owned(), format!("Bearer {token}")));
            }
            request
        }
        Service::Custom {
            url,
            method,
            auth,
            headers,
            fields,
            fixed,
        } => {
            let whole = serde_json::to_value(delivery)?;
            let mut body = serde_json::Map::new();
            for field in fields {
                let value = whole.get(field.field.key()).cloned().unwrap_or(Json::Null);
                let key = if field.key.trim().is_empty() {
                    field.field.key().to_owned()
                } else {
                    field.key.clone()
                };
                body.insert(key, value);
            }
            for fixed in fixed {
                body.insert(fixed.key.clone(), fixed.value.clone());
            }
            Request {
                url: url.clone(),
                method: *method,
                headers: authorization(auth.as_ref())
                    .into_iter()
                    .chain(
                        headers
                            .iter()
                            .filter(|h| !h.name.is_empty())
                            .filter_map(|h| Some((h.name.clone(), h.value.get()?.to_owned()))),
                    )
                    .collect(),
                body: Json::Object(body),
            }
        }
    })
}

/// Sends what a service is sent, and says how it went.
async fn tell(service: &Service, delivery: &Delivery) -> Result<()> {
    let request = request(service, delivery)?;
    tokio::task::spawn_blocking(move || send(&request))
        .await
        .context("sending")?
}

fn send(request: &Request) -> Result<()> {
    let agent = agent();
    let body = serde_json::to_vec(&request.body)?;
    let mut call = match request.method {
        Method::Post => agent.post(&request.url),
        Method::Put => agent.put(&request.url),
    }
    .header("Content-Type", "application/json");
    for (name, value) in &request.headers {
        call = call.header(name, value);
    }
    let mut response = call
        .send(&body[..])
        .map_err(|err| hide(err.into(), request))?;
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    let said = response.body_mut().read_to_string().unwrap_or_default();
    bail!("{status}: {}", said.trim())
}

/// An error without the request's address, which may carry a secret: a
/// Telegram bot's token, a webhook's.
fn hide(err: anyhow::Error, request: &Request) -> anyhow::Error {
    let said = format!("{err:#}");
    anyhow::anyhow!("{}", said.replace(&request.url, "<url>"))
}

/// The chats a Telegram bot was written from lately, newest first, once
/// each.
pub async fn telegram_chats(token: String) -> Result<Vec<TelegramChat>> {
    tokio::task::spawn_blocking(move || {
        let url = format!("https://api.telegram.org/bot{token}/getUpdates");
        let mut response = agent()
            .get(&url)
            .call()
            .map_err(|err| anyhow::anyhow!("{}", format!("{err:#}").replace(&url, "<url>")))?;
        let said = response.body_mut().read_to_string()?;
        let read: Json = serde_json::from_str(&said).context("Telegram's answer")?;
        if read["ok"] != Json::Bool(true) {
            bail!(
                "{}",
                read["description"].as_str().unwrap_or("Telegram said no")
            );
        }
        Ok(chats(&read))
    })
    .await
    .context("asking Telegram")?
}

/// The chats in Telegram's updates.
fn chats(read: &Json) -> Vec<TelegramChat> {
    let mut chats: Vec<TelegramChat> = Vec::new();
    let updates = read["result"].as_array().cloned().unwrap_or_default();
    for update in updates.iter().rev() {
        let Some(chat) = [
            "message",
            "channel_post",
            "my_chat_member",
            "edited_message",
        ]
        .iter()
        .find_map(|kind| update[kind]["chat"].as_object()) else {
            continue;
        };
        let Some(id) = chat.get("id").and_then(Json::as_i64) else {
            continue;
        };
        let name = ["title", "first_name", "username"]
            .iter()
            .find_map(|k| chat.get(*k).and_then(Json::as_str))
            .unwrap_or_default()
            .to_owned();
        let id = id.to_string();
        if !chats.iter().any(|c| c.id == id) {
            chats.push(TelegramChat { id, name });
        }
    }
    chats
}

#[cfg(test)]
mod tests {
    use super::*;
    use meshctl_api::targets::{Auth, Field, FieldName, Fixed, Header, Secret};

    fn delivery() -> Delivery {
        let notification = Notification {
            radio: 2,
            peer: meshctl_api::Peer::Channel { channel: 1 },
            message: 7,
            sender: "Ana".into(),
            radio_name: "Casa".into(),
            channel: Some("Galicia".into()),
            text: Some("Hola!".into()),
            waypoint: None,
            contacts_full: false,
            link: None,
        };
        let mut said = super::delivery(&notification, Kind::Message, true, Language::Es);
        said.time = 1_700_000_000;
        said
    }

    #[test]
    fn a_notification_is_delivered_in_words_and_parts() {
        let said = delivery();
        assert_eq!(said.event, Event::Message);
        assert_eq!(said.title, "Ana · #Galicia · Casa");
        assert_eq!(said.body, "Hola!");
        assert_eq!(said.sender.as_deref(), Some("Ana"));
        let notification = Notification {
            radio: 2,
            peer: meshctl_api::Peer::Channel { channel: 0 },
            message: 0,
            sender: "Casa".into(),
            radio_name: "Casa".into(),
            channel: None,
            text: Some("not to be shown".into()),
            waypoint: None,
            contacts_full: false,
            link: Some(LinkNotice::Lost),
        };
        let lost = super::delivery(&notification, Kind::System, false, Language::En);
        assert_eq!(lost.event, Event::LinkLost);
        assert_eq!(lost.sender, None);
        assert_eq!(lost.text, None);
        assert_eq!(lost.title, "Casa");
    }

    #[test]
    fn each_service_is_sent_its_own() {
        let said = delivery();
        let telegram = request(
            &Service::Telegram {
                token: Secret::new("1:x"),
                chat: "42".into(),
            },
            &said,
        )
        .unwrap();
        assert_eq!(telegram.url, "https://api.telegram.org/bot1:x/sendMessage");
        assert_eq!(telegram.body["text"], "Ana · #Galicia · Casa\nHola!");
        let ntfy = request(
            &Service::Ntfy {
                server: "https://ntfy.lan/".into(),
                topic: "mesh".into(),
                token: Secret::new("tk"),
            },
            &said,
        )
        .unwrap();
        assert_eq!(ntfy.url, "https://ntfy.lan");
        assert_eq!(ntfy.body["topic"], "mesh");
        assert_eq!(
            ntfy.headers,
            vec![("Authorization".to_owned(), "Bearer tk".to_owned())]
        );
        let custom = request(
            &Service::Custom {
                url: "https://n8n.lan/hook".into(),
                method: Method::Put,
                auth: Some(Auth::Bearer {
                    token: Secret::new("t"),
                }),
                headers: vec![Header {
                    name: "X-Key".into(),
                    value: Secret::new("k"),
                }],
                fields: vec![
                    Field {
                        field: FieldName::Text,
                        key: "message".into(),
                    },
                    Field {
                        field: FieldName::RadioName,
                        key: String::new(),
                    },
                ],
                fixed: vec![Fixed {
                    key: "priority".into(),
                    value: json!(5),
                }],
            },
            &said,
        )
        .unwrap();
        assert_eq!(custom.method, Method::Put);
        assert_eq!(
            custom.headers,
            vec![
                ("Authorization".to_owned(), "Bearer t".to_owned()),
                ("X-Key".to_owned(), "k".to_owned()),
            ]
        );
        assert_eq!(
            custom.body,
            json!({ "message": "Hola!", "radio_name": "Casa", "priority": 5 })
        );
        let generic = request(
            &Service::Generic {
                url: "https://hooks.lan/x".into(),
                auth: Some(Auth::Basic {
                    user: "ana".into(),
                    password: Secret::new("pw"),
                }),
            },
            &said,
        )
        .unwrap();
        assert_eq!(
            generic.headers,
            vec![("Authorization".to_owned(), "Basic YW5hOnB3".to_owned())]
        );
        assert_eq!(generic.body["event"], "message");
        assert_eq!(generic.body["time"], 1_700_000_000);
        assert!(
            request(
                &Service::Telegram {
                    token: Secret::default(),
                    chat: "1".into()
                },
                &said
            )
            .is_err()
        );
    }

    #[test]
    fn a_destination_wants_its_kinds_of_its_radios() {
        let target = Target {
            id: 1,
            name: "t".into(),
            enabled: true,
            service: Service::Slack { url: "u".into() },
            messages: true,
            waypoints: false,
            system: true,
            show_text: true,
            radios: Some(vec![2]),
            failed: None,
        };
        assert!(wants(&target, Kind::Message, 2));
        assert!(!wants(&target, Kind::Message, 3));
        assert!(!wants(&target, Kind::Waypoint, 2));
        let off = Target {
            enabled: false,
            ..target
        };
        assert!(!wants(&off, Kind::System, 2));
    }

    #[test]
    fn telegram_chats_are_found_once_newest_first() {
        let read = json!({ "ok": true, "result": [
            { "message": { "chat": { "id": 5, "first_name": "Ana" } } },
            { "message": { "chat": { "id": -100, "title": "Mesh" } } },
            { "message": { "chat": { "id": 5, "first_name": "Ana" } } },
        ]});
        let found = chats(&read);
        assert_eq!(
            found,
            vec![
                TelegramChat {
                    id: "5".into(),
                    name: "Ana".into()
                },
                TelegramChat {
                    id: "-100".into(),
                    name: "Mesh".into()
                },
            ]
        );
    }
}
