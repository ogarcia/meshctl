// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A node saying something in a conversation: heard by the radio as it
//! would be, from as far away as the node is, and kept in the conversation.
//! The API and the scenarios say things alike.

use crate::radio::{BROADCAST, Event, Radio, fresh_id, me};
use meshctl_fakes::api::Refusal;
use meshctl_fakes::chats::{self, ChatMessage, Named};
use meshctl_fakes::now;
use meshctl_proto::meshtastic::{self as pb, MeshPacket, PortNum, channel, mesh_packet};
use std::sync::atomic::AtomicU32;
use tokio::sync::broadcast;

/// Something a node says.
pub struct Said<'a> {
    /// The node that says it.
    pub from: u32,
    pub text: &'a str,
    /// The message it answers, by its id.
    pub reply_to: Option<u32>,
    /// Whether it is a reaction, `text` its emoji.
    pub emoji: bool,
    /// When it was heard; now, if not said.
    pub at: Option<u32>,
    /// The scenario's run that has it said, if one does.
    pub run: Option<u32>,
}

/// Has a node say something in a conversation, `channel-N` or the node's
/// own direct one: heard, and kept.
pub fn say(
    radio: &mut Radio,
    events: &broadcast::Sender<Event>,
    chat: &str,
    said: &Said,
) -> Result<ChatMessage, Refusal> {
    static NEXT_ID: AtomicU32 = AtomicU32::new(0x6800_0000);
    let named = chats::named(chat).ok_or_else(|| {
        Refusal::NotFound(format!("no conversation {chat}: channel-N or node-!id"))
    })?;
    let text = said.text.trim();
    if text.is_empty() || text.len() > 200 {
        return Err(Refusal::Invalid("text: 1 to 200 bytes".into()));
    }
    if said.emoji && said.reply_to.is_none() {
        return Err(Refusal::Invalid(
            "emoji: a reaction answers a message: reply_to".into(),
        ));
    }
    let (to, slot) = match named {
        Named::Channel(slot) => {
            let on = radio
                .channels
                .get(&(slot as i32))
                .is_some_and(|c| c.role != channel::Role::Disabled as i32);
            if !on {
                return Err(Refusal::NotFound(format!("no channel in slot {slot}")));
            }
            (BROADCAST, slot)
        }
        Named::Node(id) => {
            if crate::nodes::number(id) != Some(said.from) {
                return Err(Refusal::Invalid(format!(
                    "from: in a direct conversation, {id} says it"
                )));
            }
            (me(), 0)
        }
    };
    let peer = radio
        .peer(said.from)
        .ok_or_else(|| Refusal::NotFound(format!("no node !{:08x} the radio sees", said.from)))?;
    let name = peer
        .info
        .user
        .as_ref()
        .map_or_else(|| format!("!{:08x}", said.from), |u| u.long_name.clone());
    let hops = peer.info.hops_away.unwrap_or(0).min(7);
    let at = said.at.unwrap_or_else(now);
    let packet = MeshPacket {
        from: said.from,
        to,
        channel: slot,
        id: fresh_id(&NEXT_ID),
        rx_time: Some(at),
        rx_snr: peer.info.snr,
        hop_limit: 7 - hops,
        hop_start: 7,
        via_mqtt: peer.info.via_mqtt,
        payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
            portnum: PortNum::TextMessageApp as i32,
            payload: text.as_bytes().to_vec(),
            reply_id: said.reply_to.unwrap_or(0),
            emoji: u32::from(said.emoji),
            ..Default::default()
        })),
        ..Default::default()
    };
    let message = ChatMessage {
        id: packet.id,
        at,
        from: format!("!{:08x}", said.from),
        name,
        text: text.to_owned(),
        reply_to: said.reply_to,
        emoji: said.emoji,
        outgoing: false,
        status: None,
        run: said.run,
    };
    // A direct conversation is the node's.
    let chat = if to == me() {
        chats::node(&format!("!{:08x}", said.from))
    } else {
        chat.to_owned()
    };
    radio.chats.keep(&chat, message.clone());
    let _ = events.send(Event::Heard(packet));
    Ok(message)
}
