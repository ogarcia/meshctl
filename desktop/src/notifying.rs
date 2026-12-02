// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What a desktop's notifications of messages have alike, however each
//! system shows them: one for each conversation, by an id of its own, with
//! who wrote and where, and what it says; picked, the window shows on its
//! conversation.

use meshctl_api::{Language, Notification, Peer, RadioId, WaypointEvent};
use std::collections::HashMap;
use std::sync::LazyLock;
use tauri::{AppHandle, Manager};

/// The panel's own words, each language's, as its translations have them:
/// those of notifications, said in no other place.
static WORDS: LazyLock<[HashMap<String, String>; 3]> = LazyLock::new(|| {
    let read = |json: &str| serde_json::from_str(json).unwrap_or_default();
    [
        read(include_str!("../../web/locales/en.json")),
        read(include_str!("../../web/locales/es.json")),
        read(include_str!("../../web/locales/gl.json")),
    ]
});

/// The system's language, among those the panel speaks; English if none.
fn system_language() -> Language {
    match sys_locale::get_locale() {
        Some(locale) if locale.starts_with("es") => Language::Es,
        Some(locale) if locale.starts_with("gl") => Language::Gl,
        _ => Language::En,
    }
}

/// A notification's words, by their key in the panel's translations, in a
/// language: the interface's if one was chosen, the system's if not;
/// English's where it has none, as the panel falls back.
fn said(key: &str, language: Option<Language>, name: Option<&str>) -> String {
    let words = match language.unwrap_or_else(system_language) {
        Language::En => &WORDS[0],
        Language::Es => &WORDS[1],
        Language::Gl => &WORDS[2],
    };
    let text = words
        .get(key)
        .or_else(|| WORDS[0].get(key))
        .cloned()
        .unwrap_or_else(|| key.to_owned());
    match name {
        Some(name) => text.replace("{name}", name),
        None => text,
    }
}

/// A conversation's notification's id: its radio, and its channel or node.
pub fn id(radio: RadioId, peer: Peer) -> String {
    match peer {
        Peer::Channel { channel } => format!("meshctl-{radio}-c{channel}"),
        Peer::Node { node } => format!("meshctl-{radio}-n{node}"),
    }
}

/// A notification's own id: its conversation's, but a waypoint's own, and
/// a full radio's, so that they do not take the place of a message's.
pub fn notice_id(notification: &Notification) -> String {
    if notification.contacts_full {
        return format!("meshctl-{}-full", notification.radio);
    }
    match &notification.waypoint {
        Some(waypoint) => format!("meshctl-{}-w{}", notification.radio, waypoint.id),
        None => id(notification.radio, notification.peer),
    }
}

/// A notification's conversation, as the panel takes it to open it: for a
/// waypoint, the waypoint, which opens on the map; for a full radio, its
/// settings.
pub fn chat(notification: &Notification) -> String {
    serde_json::json!({
        "radio": notification.radio,
        "peer": notification.peer,
        "waypoint": notification.waypoint.as_ref().map(|w| w.id),
        "full": notification.contacts_full,
    })
    .to_string()
}

/// Who wrote, where, and through which radio; a full radio, its name.
pub fn title(notification: &Notification) -> String {
    if notification.contacts_full {
        return notification.radio_name.clone();
    }
    let mut title = notification.sender.clone();
    if let Some(channel) = &notification.channel {
        title.push_str(&format!(" · #{channel}"));
    }
    title.push_str(&format!(" · {}", notification.radio_name));
    title
}

/// What it says, or, not to be shown, that there is a message; of a
/// waypoint, what happened to it, named if it may be: in the interface's
/// language, as the panel's translations say it.
pub fn body(notification: &Notification, language: Option<Language>) -> String {
    if notification.contacts_full {
        return said("notify_contacts_full", language, None);
    }
    if let Some(waypoint) = &notification.waypoint {
        let (key, named) = match waypoint.event {
            WaypointEvent::Shared => ("notify_waypoint_shared", "notify_waypoint_shared_named"),
            WaypointEvent::Entered => ("notify_waypoint_entered", "notify_waypoint_entered_named"),
            WaypointEvent::Left => ("notify_waypoint_left", "notify_waypoint_left_named"),
        };
        return match &notification.text {
            Some(name) => said(named, language, Some(name)),
            None => said(key, language, None),
        };
    }
    notification
        .text
        .clone()
        .unwrap_or_else(|| said("notify_new_message", language, None))
}

/// Shows the window, and tells its panel to open a conversation.
pub fn open(app: &AppHandle, chat: &str) {
    crate::show(app);
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let detail = serde_json::to_string(chat).unwrap_or_default();
    let _ = window.eval(format!(
        "window.dispatchEvent(new CustomEvent('meshctl-chat', {{ detail: {detail} }}))"
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification() -> Notification {
        Notification {
            radio: 1,
            peer: Peer::Channel { channel: 0 },
            message: 0,
            sender: "Ana".into(),
            radio_name: "Casa".into(),
            channel: None,
            text: None,
            waypoint: None,
            contacts_full: false,
        }
    }

    #[test]
    fn a_notification_is_said_in_the_interfaces_words() {
        assert_eq!(body(&notification(), Some(Language::En)), "New message");
        assert_eq!(body(&notification(), Some(Language::Es)), "Mensaje nuevo");
        let entered = Notification {
            text: Some("🏠 Home".into()),
            waypoint: Some(meshctl_api::WaypointNotice {
                id: 1,
                event: WaypointEvent::Entered,
            }),
            ..notification()
        };
        assert_eq!(body(&entered, Some(Language::Es)), "Entró en 🏠 Home");
        assert_eq!(body(&notification(), Some(Language::Gl)), "Mensaxe nova");
        let full = Notification {
            contacts_full: true,
            ..notification()
        };
        assert!(body(&full, Some(Language::En)).starts_with("Its list of contacts is full"));
    }
}
