// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Someone saying something in a conversation: heard by the radio as it
//! would be, and kept. On a channel, a contact or anyone, by name, heard
//! passing through repeaters; in a room, a post by whoever is given, sent
//! to the radio once logged in; directly, the contact. The API and the
//! scenarios say things alike.

use crate::file::hex;
use crate::frames::{
    channel_message, direct_message_at, flooded, key_prefix, reaction_hash, region_key, rx_log,
};
use crate::nodes::room_sync;
use crate::radio::{Event, Radio, key};
use meshctl_core::meshcore::raw;
use meshctl_fakes::api::Refusal;
use meshctl_fakes::chats::{self, ChatMessage, Named};
use meshctl_fakes::now;
use std::time::Duration;
use tokio::sync::broadcast;

/// Something said.
pub struct Said<'a> {
    /// Who says it: a contact's key, or enough of its start.
    pub from: Option<&'a str>,
    /// Or, on a channel or in a room, whoever's name it comes under.
    pub name: Option<&'a str>,
    pub text: &'a str,
    /// The message it answers, by its id.
    pub reply_to: Option<u32>,
    /// Whether it is a reaction, `text` its emoji.
    pub emoji: bool,
    /// When it was heard; now, if not said.
    pub at: Option<u32>,
    /// On a channel, the repeaters it is heard passing through, in order;
    /// twice through Hércules Tower and another repeater, if none.
    pub via: Option<Vec<[u8; 32]>>,
    /// The scenario's run that has it said, if one does.
    pub run: Option<u32>,
}

/// Who says something, as a contact or a name: their key's hex or name,
/// their name, and the four bytes a room's post is signed with.
fn who(radio: &Radio, said: &Said) -> Result<(String, String, [u8; 4]), Refusal> {
    match (said.from, said.name) {
        (Some(id), None) => {
            let at = crate::made::find(radio, id)?;
            let contact = &radio.contacts[at];
            Ok((
                hex(&contact.key),
                contact.name.clone(),
                key_prefix(&contact.key),
            ))
        }
        (None, Some(name)) if !name.trim().is_empty() => {
            let name = name.trim().to_owned();
            // One not kept: four bytes of its own, made up from its name.
            let mut sign = key(0x77);
            for (at, byte) in name.bytes().enumerate() {
                sign[at % 4] ^= byte;
            }
            Ok((name.clone(), name, key_prefix(&sign)))
        }
        _ => Err(Refusal::Invalid(
            "from, a contact's key, or name, whoever it comes under: one of them".into(),
        )),
    }
}

/// Has someone say something in a conversation: heard, and kept.
pub fn say(
    radio: &mut Radio,
    events: &broadcast::Sender<Event>,
    chat: &str,
    said: &Said,
) -> Result<ChatMessage, Refusal> {
    let named = chats::named(chat).ok_or_else(|| {
        Refusal::NotFound(format!(
            "no conversation {chat}: channel-N or node- and a key"
        ))
    })?;
    let text = said.text.trim().to_owned();
    if text.is_empty() || text.len() > 150 {
        return Err(Refusal::Invalid("text: 1 to 150 bytes".into()));
    }
    // What it answers, if anything: its name, its text and when.
    let answered = match said.reply_to {
        Some(id) => Some(
            radio
                .chats
                .find(id)
                .map(|m| (m.name.clone(), m.text.clone(), m.at))
                .ok_or_else(|| Refusal::NotFound(format!("reply_to: no message {id}")))?,
        ),
        None if said.emoji => {
            return Err(Refusal::Invalid(
                "emoji: a reaction answers a message: reply_to".into(),
            ));
        }
        None => None,
    };
    let at = said.at.unwrap_or_else(now);
    let (chat, from, name, words) = match named {
        Named::Channel(slot) => {
            let slot = u8::try_from(slot).unwrap_or(0);
            let Some((channel, secret)) = radio
                .channels
                .get(usize::from(slot))
                .filter(|(n, _)| !n.is_empty())
                .cloned()
            else {
                return Err(Refusal::NotFound(format!("no channel in slot {slot}")));
            };
            let (from, name, _) = who(radio, said)?;
            // A reaction or a reply as MeshCore One writes them.
            let words = match &answered {
                Some((to, said_then, when)) if said.emoji => {
                    format!("@[{to}]{text}\n{}", reaction_hash(said_then, *when))
                }
                Some((to, _, _)) => format!("@[{to}] {text}"),
                None => text.clone(),
            };
            radio.said.insert(slot, (name.clone(), words.clone(), at));
            // As the first copy heard came: through the repeaters given, or
            // through another repeater and Hércules Tower; its path and its
            // SNR, the same in the message as in its packet logged.
            let hops = said.via.as_ref().map_or(2, Vec::len);
            let path_len = 0x40 | u8::try_from(hops.min(63)).unwrap_or(63);
            radio
                .queued
                .push_back(channel_message(slot, at, &name, &words, 6, path_len));
            // Heard passing through the repeaters given, once; or, if none,
            // twice through Hércules Tower and another repeater, if echoes are heard. On
            // Galicia, in its region.
            if let Some(via) = &said.via {
                let payload = raw::seal_channel_text(&secret, at, &format!("{name}: {words}"));
                let region = (channel == "Galicia").then(|| region_key("galicia"));
                let heard = flooded(raw::PAYLOAD_GRP_TXT, via, region.as_ref(), &payload);
                let _ = events.send(Event::Push(rx_log(6, -92, &heard)));
            } else if radio.echoes {
                let payload = raw::seal_channel_text(&secret, at, &format!("{name}: {words}"));
                let region = (channel == "Galicia").then(|| region_key("galicia"));
                let first = flooded(
                    raw::PAYLOAD_GRP_TXT,
                    &[key(0x52), key(0x55)],
                    region.as_ref(),
                    &payload,
                );
                let second = flooded(
                    raw::PAYLOAD_GRP_TXT,
                    &[key(0x53), key(0x55)],
                    region.as_ref(),
                    &payload,
                );
                let _ = events.send(Event::Push(rx_log(6, -92, &first)));
                let events = events.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(900)).await;
                    let _ = events.send(Event::Push(rx_log(3, -101, &second)));
                });
            }
            (chat.to_owned(), from, name, words)
        }
        Named::Node(id) => {
            let index = crate::made::find(radio, id)?;
            let contact = radio.contacts[index].clone();
            let key = hex(&contact.key);
            if contact.kind == 3 {
                // A room: a post, by whoever is given.
                let (from, name, sign) = who(radio, said)?;
                let room = &mut radio.contacts[index];
                room.ways.posts.push((sign, text.clone(), at));
                let logged = room.ways.login.is_some();
                if logged {
                    room_sync(radio, &contact.key);
                }
                (chats::node(&key), from, name, text.clone())
            } else {
                if said.name.is_some()
                    || said
                        .from
                        .is_some_and(|from| !key.starts_with(&from.to_lowercase()))
                {
                    return Err(Refusal::Invalid(format!(
                        "from: in a direct conversation, {} says it",
                        contact.name
                    )));
                }
                let words = match &answered {
                    Some((_, said_then, when)) if said.emoji => {
                        format!("{text}\n{}", reaction_hash(said_then, *when))
                    }
                    _ => text.clone(),
                };
                radio.contacts[index].ways.said = Some((words.clone(), at));
                // Heard raw first, as the radio logs it, then queued.
                let seed = [&at.to_le_bytes()[..], words.as_bytes()].concat();
                let _ = events.send(Event::Push(crate::frames::heard_from(
                    &contact,
                    raw::PAYLOAD_TXT_MSG,
                    &seed,
                    5 + words.len(),
                )));
                radio
                    .queued
                    .push_back(direct_message_at(&contact, at, &words));
                (chats::node(&key), key, contact.name.clone(), words)
            }
        }
    };
    let message = ChatMessage {
        id: radio.chats.fresh_id(),
        at,
        from,
        name,
        text: if said.emoji { text } else { words },
        reply_to: said.reply_to,
        emoji: said.emoji,
        outgoing: false,
        status: None,
        run: said.run,
    };
    radio.chats.keep(&chat, message.clone());
    let _ = events.send(Event::Push(vec![0x83]));
    Ok(message)
}
