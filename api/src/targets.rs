// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Where notifications go besides the apps and the panel: services on the
//! web, each told of the kinds of news it is set to be, of the radios it
//! is, whether notifications are on in the apps and the panel or not.

use crate::RadioId;
use serde::{Deserialize, Serialize};

/// A destination's id.
pub type TargetId = i64;

/// The public ntfy server, where a topic goes unless another is given.
pub const NTFY_SH: &str = "https://ntfy.sh";

/// A destination of notifications.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Target {
    /// Its id; whatever is sent is not taken.
    #[serde(default)]
    pub id: TargetId,
    #[cfg_attr(feature = "openapi", schema(example = "Telegram"))]
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// The service, and how to reach it.
    pub service: Service,
    /// Whether it is told of messages, where they are notified of.
    #[serde(default = "yes")]
    pub messages: bool,
    /// Of waypoints shared, and nodes going in or out of their fences.
    #[serde(default = "yes")]
    pub waypoints: bool,
    /// Of the radios themselves: a MeshCore radio full, a radio's link lost
    /// a while, and back.
    #[serde(default = "yes")]
    pub system: bool,
    /// Whether it is told what a message says, or only who wrote it and
    /// where: on a service of others, what the mesh says leaves meshctl.
    #[serde(default = "yes")]
    pub show_text: bool,
    /// The radios it is told of; every one, those to come too, if none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radios: Option<Vec<RadioId>>,
    /// How telling it last went wrong, if it did since it last went right;
    /// only said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<Failed>,
}

fn yes() -> bool {
    true
}

/// How telling a destination went wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Failed {
    /// When, in seconds since the epoch.
    pub at: i64,
    /// What the service, or the network, said.
    pub error: String,
}

/// Something only written, never read back: read, it says only whether it
/// is set. Written, a value sets it; none keeps it if it says it is set,
/// clears it otherwise.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Secret {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default)]
    pub set: bool,
}

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            value: Some(value.into()),
            set: true,
        }
    }

    /// What it holds, if anything.
    pub fn get(&self) -> Option<&str> {
        self.value.as_deref().filter(|v| !v.is_empty())
    }

    /// As it is read: whether it is set, not what.
    pub fn hidden(&self) -> Self {
        Self {
            value: None,
            set: self.get().is_some(),
        }
    }

    /// As written over `kept`: kept if not given but said set.
    pub fn over(self, kept: &Secret) -> Self {
        match self.value {
            Some(value) if !value.is_empty() => Self::new(value),
            _ if self.set => kept.clone(),
            _ => Self::default(),
        }
    }
}

/// A header sent with each request.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Header {
    #[cfg_attr(feature = "openapi", schema(example = "Authorization"))]
    pub name: String,
    #[serde(default)]
    pub value: Secret,
}

/// How a web address asks to be let in: sent as `Authorization`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Auth {
    /// A user and password, as `Basic`.
    Basic {
        user: String,
        #[serde(default)]
        password: Secret,
    },
    /// A token, as `Bearer`.
    Bearer {
        #[serde(default)]
        token: Secret,
    },
}

/// A service told of notifications, and how to reach it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Service {
    /// Any web address, sent a [`Delivery`] by `POST`, as JSON.
    Generic {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth: Option<Auth>,
    },
    /// A Discord channel's webhook.
    Discord { url: String },
    /// A Slack incoming webhook.
    Slack { url: String },
    /// A Telegram chat, by a bot of the user's own.
    Telegram {
        /// The bot's token, as BotFather gives it.
        #[serde(default)]
        token: Secret,
        /// The chat's id, or a public channel's `@name`.
        chat: String,
    },
    /// An ntfy topic.
    Ntfy {
        #[serde(default = "ntfy_sh")]
        server: String,
        topic: String,
        /// An access token, for a topic that asks for one.
        #[serde(default)]
        token: Secret,
    },
    /// Any web address, sent what is picked, under the keys given, as JSON.
    Custom {
        url: String,
        #[serde(default)]
        method: Method,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth: Option<Auth>,
        /// Other headers, besides `auth`.
        #[serde(default)]
        headers: Vec<Header>,
        #[serde(default)]
        fields: Vec<Field>,
        /// Fixed keys, sent as they are, after the fields.
        #[serde(default)]
        fixed: Vec<Fixed>,
    },
}

fn ntfy_sh() -> String {
    NTFY_SH.to_owned()
}

impl Service {
    /// As it is read: its secrets only said set.
    pub fn hidden(&self) -> Self {
        let mut shown = self.clone();
        shown.each_secret(|secret| *secret = secret.hidden());
        shown
    }

    /// As written over what was kept: its secrets not given, kept, if of
    /// the same service, and its headers, by their names.
    pub fn over(mut self, kept: &Service) -> Self {
        let mut kept_secrets = Vec::new();
        let mut kept = kept.clone();
        kept.each_named_secret(|name, secret| kept_secrets.push((name, secret.clone())));
        if std::mem::discriminant(&self) != std::mem::discriminant(&kept) {
            kept_secrets.clear();
        }
        self.each_named_secret(|name, secret| {
            let old = kept_secrets
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, s)| s.clone())
                .unwrap_or_default();
            *secret = std::mem::take(secret).over(&old);
        });
        self
    }

    fn each_secret(&mut self, mut each: impl FnMut(&mut Secret)) {
        self.each_named_secret(|_, secret| each(secret));
    }

    /// The secret of how it is let in, named by how.
    fn each_auth_secret(auth: &mut Option<Auth>, each: &mut impl FnMut(String, &mut Secret)) {
        match auth {
            Some(Auth::Basic { password, .. }) => each("auth:basic".to_owned(), password),
            Some(Auth::Bearer { token }) => each("auth:bearer".to_owned(), token),
            None => {}
        }
    }

    /// Each secret, named so as to be found again.
    fn each_named_secret(&mut self, mut each: impl FnMut(String, &mut Secret)) {
        match self {
            Service::Generic { auth, .. } => Self::each_auth_secret(auth, &mut each),
            Service::Discord { .. } | Service::Slack { .. } => {}
            Service::Telegram { token, .. } | Service::Ntfy { token, .. } => {
                each("token".to_owned(), token);
            }
            Service::Custom { auth, headers, .. } => {
                Self::each_auth_secret(auth, &mut each);
                for header in headers {
                    each(format!("header:{}", header.name), &mut header.value);
                }
            }
        }
    }
}

/// How a custom destination is sent to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    #[default]
    Post,
    Put,
}

/// Something of a notification, sent under a key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Field {
    pub field: FieldName,
    #[cfg_attr(feature = "openapi", schema(example = "message"))]
    pub key: String,
}

/// What of a notification can be sent: as [`Delivery`] has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum FieldName {
    Kind,
    Event,
    Radio,
    RadioName,
    Sender,
    Channel,
    Text,
    Title,
    Body,
    Time,
}

impl FieldName {
    pub const ALL: [FieldName; 10] = [
        FieldName::Title,
        FieldName::Body,
        FieldName::Kind,
        FieldName::Event,
        FieldName::Radio,
        FieldName::RadioName,
        FieldName::Sender,
        FieldName::Channel,
        FieldName::Text,
        FieldName::Time,
    ];

    /// Its key in a [`Delivery`].
    pub fn key(self) -> &'static str {
        match self {
            FieldName::Kind => "kind",
            FieldName::Event => "event",
            FieldName::Radio => "radio",
            FieldName::RadioName => "radio_name",
            FieldName::Sender => "sender",
            FieldName::Channel => "channel",
            FieldName::Text => "text",
            FieldName::Title => "title",
            FieldName::Body => "body",
            FieldName::Time => "time",
        }
    }
}

/// A key sent as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Fixed {
    #[cfg_attr(feature = "openapi", schema(example = "priority"))]
    pub key: String,
    #[cfg_attr(feature = "openapi", schema(value_type = Object, example = 5))]
    pub value: serde_json::Value,
}

/// The kinds of news a destination may be told of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Message,
    Waypoint,
    System,
}

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Message,
    WaypointShared,
    WaypointEntered,
    WaypointLeft,
    ContactsFull,
    LinkLost,
    LinkBack,
}

/// What a generic destination is sent, as JSON: a notification, in the
/// words the apps would show it with, in the interface's language, and
/// what it is made of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Delivery {
    pub kind: Kind,
    pub event: Event,
    /// The radio's id.
    pub radio: RadioId,
    #[cfg_attr(feature = "openapi", schema(example = "Casa"))]
    pub radio_name: String,
    /// Who wrote the message, or shared the waypoint, or went in or out
    /// of its fence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(example = "Ana"))]
    pub sender: Option<String>,
    /// The channel's name, on a channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(example = "Galicia"))]
    pub channel: Option<String>,
    /// What the message says, or the waypoint's emoji and name, if the
    /// destination is told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Who and where, as the apps title it.
    #[cfg_attr(feature = "openapi", schema(example = "Ana · #Galicia · Casa"))]
    pub title: String,
    /// What, as the apps say it.
    #[cfg_attr(feature = "openapi", schema(example = "Hola!"))]
    pub body: String,
    /// When, in seconds since the epoch.
    pub time: i64,
}

/// A Telegram chat the bot was written from, to pick as its destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TelegramChat {
    #[cfg_attr(feature = "openapi", schema(example = "123456789"))]
    pub id: String,
    #[cfg_attr(feature = "openapi", schema(example = "Ana"))]
    pub name: String,
}

/// The chats a Telegram bot was written from lately: by its token, or a
/// destination's, kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TelegramChatsRequest {
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub target: Option<TargetId>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_kept_unless_given_or_cleared() {
        let kept = Service::Telegram {
            token: Secret::new("123:abc"),
            chat: "1".into(),
        };
        let shown = kept.hidden();
        assert_eq!(
            shown,
            Service::Telegram {
                token: Secret {
                    value: None,
                    set: true
                },
                chat: "1".into()
            }
        );
        // Sent back as read: kept.
        assert_eq!(shown.clone().over(&kept), kept);
        // A new one.
        let new = Service::Telegram {
            token: Secret::new("456:def"),
            chat: "1".into(),
        };
        assert_eq!(new.clone().over(&kept), new);
        // Cleared.
        let cleared = Service::Telegram {
            token: Secret::default(),
            chat: "1".into(),
        };
        assert_eq!(cleared.clone().over(&kept), cleared);
        // Of another service, nothing is kept.
        let ntfy = Service::Ntfy {
            server: NTFY_SH.into(),
            topic: "t".into(),
            token: Secret {
                value: None,
                set: true,
            },
        };
        assert_eq!(
            ntfy.over(&kept),
            Service::Ntfy {
                server: NTFY_SH.into(),
                topic: "t".into(),
                token: Secret::default()
            }
        );
    }

    #[test]
    fn headers_keep_their_values_by_name() {
        let kept = Service::Custom {
            url: "https://n8n.lan/hook".into(),
            method: Method::Post,
            auth: Some(Auth::Basic {
                user: "ana".into(),
                password: Secret::new("pw"),
            }),
            headers: vec![Header {
                name: "Authorization".into(),
                value: Secret::new("Bearer x"),
            }],
            fields: Vec::new(),
            fixed: Vec::new(),
        };
        let shown = kept.hidden();
        assert_eq!(shown.clone().over(&kept), kept);
        // A token where there was a password: nothing kept.
        let Service::Custom {
            url,
            method,
            headers,
            fields,
            fixed,
            ..
        } = shown
        else {
            unreachable!()
        };
        let other = Service::Custom {
            url,
            method,
            auth: Some(Auth::Bearer {
                token: Secret {
                    value: None,
                    set: true,
                },
            }),
            headers,
            fields,
            fixed,
        };
        let Service::Custom { auth, .. } = other.over(&kept) else {
            unreachable!()
        };
        assert_eq!(
            auth,
            Some(Auth::Bearer {
                token: Secret::default()
            })
        );
    }
}
