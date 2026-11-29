// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The conversations a radio takes part in, as it goes: one for each
//! channel, by its slot, and one for each node it has written to or heard
//! from directly. What its nodes say and what its clients send, kept while
//! it runs, and gone with it: nothing of it is in its file.

use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;
use tokio::sync::broadcast;

/// What a client wrote in a conversation, as told to whoever waits for it.
#[derive(Debug, Clone)]
pub struct Written {
    pub chat: String,
    pub text: String,
    pub id: u32,
}

static WRITTEN: LazyLock<broadcast::Sender<Written>> = LazyLock::new(|| broadcast::channel(64).0);

/// What clients write from now on, as kept: no reactions.
pub fn written() -> broadcast::Receiver<Written> {
    WRITTEN.subscribe()
}

/// The most a conversation keeps: the oldest go first.
const MOST: usize = 500;

/// A message, as a conversation keeps it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ChatMessage {
    /// Its id: a Meshtastic radio's, its packet's.
    pub id: u32,
    /// When, in seconds since the epoch.
    pub at: u32,
    /// Who: a node's id, `radio` for its own, or, on a MeshCore channel,
    /// whoever's name it came under.
    pub from: String,
    /// Who, as they are called.
    pub name: String,
    pub text: String,
    /// The message it answers, by its id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<u32>,
    /// Whether it is a reaction, its text an emoji.
    pub emoji: bool,
    /// Whether the radio's clients sent it.
    pub outgoing: bool,
    /// What became of one sent: `sent`, `delivered`, or `failed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The scenario's run that said it, if one did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<u32>,
}

/// A conversation's id: `channel-2`, or `node-` and the node's id.
pub fn channel(slot: u32) -> String {
    format!("channel-{slot}")
}

pub fn node(id: &str) -> String {
    format!("node-{id}")
}

/// What a conversation's id names.
pub enum Named<'a> {
    Channel(u32),
    Node(&'a str),
}

pub fn named(chat: &str) -> Option<Named<'_>> {
    if let Some(slot) = chat.strip_prefix("channel-") {
        return slot
            .parse()
            .ok()
            .filter(|s| *s < u32::from(crate::slots()))
            .map(Named::Channel);
    }
    chat.strip_prefix("node-")
        .filter(|id| !id.is_empty())
        .map(Named::Node)
}

/// A conversation as the API shows it: its id, what it is, what it is
/// called, and its messages, or only its last and how many.
pub fn shown(chat: &str, title: &str, messages: &[ChatMessage], whole: bool) -> serde_json::Value {
    let kind = if chat.starts_with("channel-") {
        "channel"
    } else {
        "node"
    };
    let mut out = serde_json::json!({
        "id": chat,
        "kind": kind,
        "title": title,
        "count": messages.len(),
        "last": messages.last(),
    });
    if whole {
        out["messages"] = serde_json::to_value(messages).unwrap_or_default();
    }
    out
}

/// The conversations to list: those had, newest first, then every channel
/// the radio has set and nothing said on yet, as a radio's apps list them.
pub fn listed(
    chats: &Chats,
    set: &[u32],
    title: impl Fn(&str) -> String,
) -> Vec<serde_json::Value> {
    let had = chats.all();
    let mut out: Vec<_> = had
        .iter()
        .map(|(chat, messages)| shown(chat, &title(chat), messages, false))
        .collect();
    for slot in set {
        let chat = channel(*slot);
        if !had.iter().any(|(id, _)| **id == chat) {
            out.push(shown(&chat, &title(&chat), &[], false));
        }
    }
    out
}

/// A conversation's messages: those had, or none on a channel set.
pub fn of<'a>(chats: &'a Chats, set: &[u32], chat: &str) -> Option<&'a [ChatMessage]> {
    chats.get(chat).map(Vec::as_slice).or_else(|| {
        matches!(named(chat), Some(Named::Channel(slot)) if set.contains(&slot)).then_some(&[][..])
    })
}

/// What is said in a conversation, as the API is given it.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Saying {
    /// Who says it: a node's id. In a direct conversation, its node, if
    /// left out; on a MeshCore channel, a contact, or `name` instead.
    pub from: Option<String>,
    /// On a MeshCore channel, the name it comes under, for one not kept.
    pub name: Option<String>,
    pub text: String,
    /// The message it answers, by its id.
    pub reply_to: Option<u32>,
    /// Whether it is a reaction to `reply_to`, `text` its emoji.
    #[serde(default)]
    pub emoji: bool,
    /// When it was heard, in seconds since the epoch, as one heard before;
    /// now, if not given.
    pub at: Option<u32>,
    /// On a MeshCore channel, the repeaters it is heard passing through, by
    /// their keys, in order; twice through Hill and Tower, if not given.
    pub via: Option<Vec<String>>,
}

/// Every conversation a radio has had since it started.
#[derive(Debug, Default)]
pub struct Chats {
    kept: BTreeMap<String, Vec<ChatMessage>>,
    next: u32,
}

impl Chats {
    /// A message's id, where it has none of its own.
    pub fn fresh_id(&mut self) -> u32 {
        self.next = self.next.wrapping_add(1);
        0x4300_0000 | (self.next & 0x00ff_ffff)
    }

    /// Keeps a message in a conversation, said too.
    pub fn keep(&mut self, chat: &str, message: ChatMessage) {
        crate::say!(
            "chat {chat}: {} {}{}",
            message.name,
            message.text,
            if message.outgoing { " (sent)" } else { "" }
        );
        if message.outgoing && !message.emoji {
            let _ = WRITTEN.send(Written {
                chat: chat.to_owned(),
                text: message.text.clone(),
                id: message.id,
            });
        }
        let messages = self.kept.entry(chat.to_owned()).or_default();
        // In the order they were heard in, as a radio's apps list them: one
        // heard long ago (`at=-3d`) goes among those of its time, not last.
        let place = messages.partition_point(|m| m.at <= message.at);
        messages.insert(place, message);
        if messages.len() > MOST {
            messages.remove(0);
        }
    }

    /// What became of a message sent, by its id, wherever it is.
    pub fn mark(&mut self, id: u32, status: &str) {
        for messages in self.kept.values_mut() {
            if let Some(message) = messages.iter_mut().find(|m| m.id == id && m.outgoing) {
                message.status = Some(status.to_owned());
                return;
            }
        }
    }

    /// A message by its id, wherever it is.
    pub fn find(&self, id: u32) -> Option<&ChatMessage> {
        self.kept.values().flatten().find(|m| m.id == id)
    }

    /// The conversations, the latest first: each its id, and its messages.
    pub fn all(&self) -> Vec<(&String, &Vec<ChatMessage>)> {
        let mut all: Vec<_> = self.kept.iter().filter(|(_, m)| !m.is_empty()).collect();
        all.sort_by_key(|(_, messages)| std::cmp::Reverse(messages.last().map(|m| m.at)));
        all
    }

    /// A conversation's messages.
    pub fn get(&self, chat: &str) -> Option<&Vec<ChatMessage>> {
        self.kept.get(chat)
    }

    /// Forgets a conversation; whether there was one.
    pub fn forget(&mut self, chat: &str) -> bool {
        self.kept.remove(chat).is_some()
    }

    /// Forgets what a scenario's run said, wherever; how many it said.
    pub fn forget_run(&mut self, run: u32) -> usize {
        let mut gone = 0;
        for messages in self.kept.values_mut() {
            let before = messages.len();
            messages.retain(|m| m.run != Some(run));
            gone += before - messages.len();
        }
        self.kept.retain(|_, messages| !messages.is_empty());
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(id: u32, at: u32, outgoing: bool) -> ChatMessage {
        ChatMessage {
            id,
            at,
            from: "radio".into(),
            name: "Radio".into(),
            text: "hola".into(),
            reply_to: None,
            emoji: false,
            outgoing,
            status: outgoing.then(|| "sent".into()),
            run: None,
        }
    }

    #[test]
    fn conversations_keep_what_is_said_latest_first() {
        let mut chats = Chats::default();
        chats.keep(&channel(0), said(1, 10, false));
        chats.keep(&node("!0badcafe"), said(2, 20, true));
        let all = chats.all();
        assert_eq!(all[0].0, "node-!0badcafe");
        chats.mark(2, "delivered");
        assert_eq!(chats.find(2).unwrap().status.as_deref(), Some("delivered"));
        assert!(chats.forget("channel-0"));
        assert!(!chats.forget("channel-0"));
        assert!(matches!(named("channel-3"), Some(Named::Channel(3))));
        assert!(matches!(
            named("node-!0badcafe"),
            Some(Named::Node("!0badcafe"))
        ));
        assert!(named("channel-9").is_none());
        assert!(named("table-1").is_none());
    }

    #[test]
    fn a_conversation_keeps_so_many() {
        let mut chats = Chats::default();
        for at in 0..(MOST as u32 + 10) {
            chats.keep("channel-0", said(at, at, false));
        }
        let kept = chats.get("channel-0").unwrap();
        assert_eq!(kept.len(), MOST);
        assert_eq!(kept[0].at, 10);
    }
}
