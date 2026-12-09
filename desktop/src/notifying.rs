// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What a desktop's notifications of messages have alike, however each
//! system shows them: one for each conversation, by an id of its own, with
//! who wrote and where, and what it says; picked, the window shows on its
//! conversation.

use meshctl_api::{Language, Notification, Peer, RadioId};
use tauri::{AppHandle, Manager};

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
    if notification.link.is_some() {
        return format!("meshctl-{}-link", notification.radio);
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
        "link": notification.link.is_some(),
    })
    .to_string()
}

/// Who wrote, where, and through which radio; of the radio, its name.
pub fn title(notification: &Notification) -> String {
    meshctld::notice_words::title(notification)
}

/// What it says, in the interface's language if one was chosen, the
/// system's if not.
pub fn body(notification: &Notification, language: Option<Language>) -> String {
    meshctld::notice_words::body(
        notification,
        language.unwrap_or_else(crate::system_language),
    )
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
