// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A notification in words, as the apps show it and the destinations are
//! told: who and where, and what, in a language, by the panel's
//! translations.

use meshctl_api::{Language, LinkNotice, Notification, WaypointEvent};

/// A notification's words, by their key in the panel's translations;
/// English's where the language has none, as the panel falls back.
fn said(key: &str, language: Language, name: Option<&str>) -> String {
    let text = meshctl_locales::panel().said(language, key).unwrap_or(key);
    match name {
        Some(name) => meshctl_locales::fill(text, &[("name", name)]),
        None => text.to_owned(),
    }
}

/// Who wrote, where, and through which radio; of the radio itself, its
/// name.
pub fn title(notification: &Notification) -> String {
    if notification.contacts_full || notification.link.is_some() {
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
/// waypoint, what happened to it, named if it may be; of the radio, what
/// happened to it.
pub fn body(notification: &Notification, language: Language) -> String {
    if notification.contacts_full {
        return said("notify_contacts_full", language, None);
    }
    match notification.link {
        Some(LinkNotice::Lost) => return said("notify_link_lost", language, None),
        Some(LinkNotice::Back) => return said("notify_link_back", language, None),
        None => {}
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

#[cfg(test)]
mod tests {
    use super::*;
    use meshctl_api::Peer;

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
            link: None,
        }
    }

    #[test]
    fn a_notification_is_said_in_the_interfaces_words() {
        assert_eq!(body(&notification(), Language::En), "New message");
        assert_eq!(body(&notification(), Language::Es), "Mensaje nuevo");
        let entered = Notification {
            text: Some("🏠 Home".into()),
            waypoint: Some(meshctl_api::WaypointNotice {
                id: 1,
                event: WaypointEvent::Entered,
            }),
            ..notification()
        };
        assert_eq!(body(&entered, Language::Es), "Entró en 🏠 Home");
        assert_eq!(body(&notification(), Language::Gl), "Mensaxe nova");
        assert_eq!(body(&notification(), Language::Pt), "Mensagem nova");
        let lost = Notification {
            link: Some(LinkNotice::Lost),
            ..notification()
        };
        assert_eq!(title(&lost), "Casa");
        assert_ne!(body(&lost, Language::Es), "notify_link_lost");
    }

    #[test]
    fn a_title_says_who_where_and_by_which_radio() {
        let on_channel = Notification {
            channel: Some("Galicia".into()),
            ..notification()
        };
        assert_eq!(title(&on_channel), "Ana · #Galicia · Casa");
        assert_eq!(title(&notification()), "Ana · Casa");
    }
}
