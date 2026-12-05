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
            let node = crate::nodes::number(id);
            if said.from == me() {
                let to = node.ok_or_else(|| Refusal::NotFound(format!("no node {id}")))?;
                (to, 0)
            } else if node != Some(said.from) {
                return Err(Refusal::Invalid(format!(
                    "from: in a direct conversation, {id} or the radio says it"
                )));
            } else {
                (me(), 0)
            }
        }
    };
    if said.from == me() {
        return Ok(typed(radio, events, chat, said, to, slot, text));
    }
    // One the radio does not know yet is heard for the first time, as
    // from a node new to the mesh: a hop away, with no name, which it
    // learns as the firmware does from what it hears.
    if said.from == BROADCAST || said.from == 0 {
        return Err(Refusal::Invalid(format!(
            "from: !{:08x} is no other node",
            said.from
        )));
    }
    let peer = radio.peer(said.from);
    let name = peer
        .and_then(|peer| peer.info.user.as_ref())
        .map_or_else(|| format!("!{:08x}", said.from), |u| u.long_name.clone());
    let hops = peer.map_or(1, |peer| peer.info.hops_away.unwrap_or(0).min(7));
    let (snr, via_mqtt) = peer.map_or((2.5, false), |peer| (peer.info.snr, peer.info.via_mqtt));
    let at = said.at.unwrap_or_else(now);
    let packet = MeshPacket {
        from: said.from,
        to,
        channel: slot,
        id: fresh_id(&NEXT_ID),
        rx_time: Some(at),
        rx_snr: snr,
        hop_limit: 7 - hops,
        hop_start: 7,
        via_mqtt,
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

/// Something typed on the radio itself, on its keyboard or as a canned
/// message: sent to the mesh, and its clients given a copy, as the firmware
/// does (`sendToMesh`, `ccToPhone`); kept as sent.
fn typed(
    radio: &mut Radio,
    events: &broadcast::Sender<Event>,
    chat: &str,
    said: &Said,
    to: u32,
    slot: u32,
    text: &str,
) -> ChatMessage {
    static NEXT_ID: AtomicU32 = AtomicU32::new(0x6c00_0000);
    let hops = radio.hop_limit();
    let at = said.at.unwrap_or_else(now);
    let packet = MeshPacket {
        from: me(),
        to,
        channel: slot,
        id: fresh_id(&NEXT_ID),
        rx_time: Some(at),
        hop_limit: hops,
        hop_start: hops,
        want_ack: to != BROADCAST,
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
        from: "radio".into(),
        name: radio.owner.long_name.clone(),
        text: text.to_owned(),
        reply_to: said.reply_to,
        emoji: said.emoji,
        outgoing: true,
        status: Some("sent".into()),
        run: said.run,
    };
    radio.chats.keep(chat, message.clone());
    let _ = events.send(Event::Heard(packet));
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(from: u32, text: &str) -> Said<'_> {
        Said {
            from,
            text,
            reply_to: None,
            emoji: false,
            at: None,
            run: None,
        }
    }

    #[test]
    fn a_node_not_known_is_heard_for_the_first_time() {
        let mut radio = Radio::new();
        let (events, mut heard) = broadcast::channel(16);
        let message = say(
            &mut radio,
            &events,
            "channel-0",
            &said(0x0bad_f00d, "hola\u{7}"),
        )
        .unwrap();
        assert_eq!(
            (message.name.as_str(), message.outgoing),
            ("!0badf00d", false)
        );
        let Ok(Event::Heard(packet)) = heard.try_recv() else {
            panic!("not heard");
        };
        assert_eq!(
            (packet.from, packet.hop_start - packet.hop_limit),
            (0x0bad_f00d, 1)
        );
        let Some(mesh_packet::PayloadVariant::Decoded(data)) = packet.payload_variant else {
            panic!("not a text");
        };
        assert_eq!(data.payload, b"hola\x07");
        assert!(say(&mut radio, &events, "channel-0", &said(BROADCAST, "x")).is_err());
    }

    #[test]
    fn what_is_typed_on_the_radio_goes_out_from_it() {
        let mut radio = Radio::new();
        let (events, mut heard) = broadcast::channel(16);
        let message = say(&mut radio, &events, "channel-0", &said(me(), "aquí")).unwrap();
        assert!(message.outgoing);
        assert_eq!(message.status.as_deref(), Some("sent"));
        let Ok(Event::Heard(packet)) = heard.try_recv() else {
            panic!("not given to its clients");
        };
        assert_eq!((packet.from, packet.to), (me(), BROADCAST));
        assert_eq!(packet.hop_start, packet.hop_limit);
        // Directly, to the node of the conversation, asking it to answer.
        say(&mut radio, &events, "node-!0000beef", &said(me(), "hola")).unwrap();
        let Ok(Event::Heard(packet)) = heard.try_recv() else {
            panic!("not given to its clients");
        };
        assert_eq!((packet.to, packet.want_ack), (0xbeef, true));
        assert_eq!(radio.chats.forget_run(0), 0);
    }
}
