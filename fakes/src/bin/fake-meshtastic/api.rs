// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio as its API reaches it.

use crate::file::{NodeFile, export};
use crate::radio::{Event, ME, Radio};
use meshctl_fakes::actions::Action;
use meshctl_fakes::api::{Fake, Refusal};
use meshctl_fakes::chats::{self, ChatMessage, Named, Saying};
use meshctl_proto::meshtastic::{self as pb, channel};
use prost::Message;
use prost_reflect::DynamicMessage;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::broadcast;

/// The radio, its clients' events, and the ports it was started with.
pub struct Api {
    pub radio: Arc<Mutex<Radio>>,
    pub events: broadcast::Sender<Event>,
    pub ports: (u16, Option<u16>),
}

impl Api {
    fn radio(&self) -> MutexGuard<'_, Radio> {
        self.radio.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A channel as protobuf's JSON has it, its key only if asked for.
fn channel_json(kept: &pb::Channel, secrets: bool) -> Value {
    let descriptor = meshctl_proto::descriptors()
        .get_message_by_name("meshtastic.Channel")
        .expect("described");
    let Ok(dynamic) = DynamicMessage::decode(descriptor, kept.encode_to_vec().as_slice()) else {
        return Value::Null;
    };
    let mut channel = serde_json::to_value(&dynamic).unwrap_or(Value::Null);
    if let Some(fields) = channel.as_object_mut() {
        // The primary is slot 0, which protobuf's JSON leaves out.
        fields.insert("index".into(), kept.index.into());
        fields.entry("role").or_insert_with(|| "DISABLED".into());
        if !secrets && let Some(Value::Object(settings)) = fields.get_mut("settings") {
            settings.remove("psk");
        }
    }
    channel
}

impl Fake for Api {
    fn name(&self) -> &'static str {
        "fake-meshtastic"
    }

    fn icon(&self) -> &'static str {
        include_str!("../../../../web/icons/meshtastic.svg")
    }

    fn actions(&self) -> &'static [Action] {
        crate::actions::ACTIONS
    }

    fn act(&self, line: &str) -> String {
        crate::control::control(line, &self.radio, &self.events)
    }

    fn node(&self, secrets: bool) -> Value {
        export(&self.radio(), secrets, self.ports)
    }

    fn schema(&self) -> Value {
        crate::schema::schema()
    }

    fn channel_url(&self) -> Option<String> {
        Some(crate::file::channel_url(&self.radio()))
    }

    fn set_channel_url(&self, url: &str) -> Result<(), String> {
        let file = NodeFile {
            channel_url: Some(url.to_owned()),
            ..NodeFile::default()
        };
        file.apply(&mut Radio::new())?;
        file.apply(&mut self.radio())
    }

    fn change(&self, mut file: Value, whole: bool) -> Result<(), String> {
        let Some(fields) = file.as_object_mut() else {
            return Err("not a node's file: an object".into());
        };
        // Taken away, what can be: its fixed location; nothing else is. A
        // whole file has nothing to take away from.
        let unfixed = !whole && fields.get("location").is_some_and(Value::is_null);
        if unfixed || whole {
            fields.retain(|_, value| !value.is_null());
        }
        if let Some(key) = fields
            .iter()
            .find(|(_, v)| v.is_null())
            .map(|(k, _)| k.clone())
        {
            return Err(format!("{key}: cannot be taken away"));
        }
        if fields
            .get("fake")
            .and_then(|fake| fake.get("start"))
            .is_some()
        {
            return Err("fake.start: only as the radio starts; /actions does them now".into());
        }
        let file: NodeFile = serde_json::from_value(file).map_err(|error| error.to_string())?;
        // On a radio of its own first: nothing changes if any of it is wrong.
        file.apply(&mut Radio::new())?;
        let mut radio = self.radio();
        if whole {
            let fresh = Radio::new();
            radio.owner = fresh.owner;
            radio.configs = fresh.configs;
            radio.modules = fresh.modules;
            radio.channels = fresh.channels;
            radio.fixed = None;
            radio.canned_messages = fresh.canned_messages;
            radio.ringtone = fresh.ringtone;
            radio.firmware = fresh.firmware;
        }
        if unfixed {
            radio.fixed = None;
            radio.fix(false);
        }
        file.apply(&mut radio)
    }

    fn channels(&self, secrets: bool) -> Vec<Value> {
        self.radio()
            .channels
            .values()
            .map(|kept| channel_json(kept, secrets))
            .collect()
    }

    fn set_channel(&self, slot: u8, given: Value) -> Result<(), String> {
        let descriptor = meshctl_proto::descriptors()
            .get_message_by_name("meshtastic.Channel")
            .expect("described");
        let dynamic = DynamicMessage::deserialize(descriptor, given)
            .map_err(|error| format!("not a channel: {error}"))?;
        let mut channel = pb::Channel::decode(dynamic.encode_to_vec().as_slice())
            .map_err(|error| error.to_string())?;
        channel.index = i32::from(slot);
        let primary = channel::Role::Primary as i32;
        if channel.role == channel::Role::Disabled as i32 {
            channel.role = if slot == 0 {
                primary
            } else {
                channel::Role::Secondary as i32
            };
        }
        if (slot == 0) != (channel.role == primary) {
            return Err("the primary channel is slot 0, and only it".into());
        }
        self.radio().channels.insert(i32::from(slot), channel);
        Ok(())
    }

    fn clear_channel(&self, slot: u8) -> Result<(), String> {
        if slot == 0 {
            return Err("the primary channel, slot 0, is always there".into());
        }
        self.radio().channels.insert(
            i32::from(slot),
            pb::Channel {
                index: i32::from(slot),
                role: channel::Role::Disabled as i32,
                settings: None,
            },
        );
        Ok(())
    }

    fn radio(&self) -> Value {
        let radio = self.radio();
        let position = radio.fixed.or(radio.told).map(|position| {
            json!({
                "lat": f64::from(position.latitude_i.unwrap_or(0)) / 1e7,
                "lon": f64::from(position.longitude_i.unwrap_or(0)) / 1e7,
                "fixed": radio.fixed.is_some(),
            })
        });
        json!({
            "node": format!("!{ME:08x}"),
            "name": radio.owner.long_name,
            "short_name": radio.owner.short_name,
            "position": position,
            "nodes": radio.nodes.len(),
            "contacts": radio.contacts.len(),
            "favorites": radio.favorites.len(),
        })
    }

    fn chats(&self) -> Vec<Value> {
        let radio = self.radio();
        radio
            .chats
            .all()
            .into_iter()
            .map(|(chat, messages)| chats::shown(chat, &title(&radio, chat), messages, false))
            .collect()
    }

    fn chat(&self, chat: &str) -> Option<Value> {
        let radio = self.radio();
        let messages = radio.chats.get(chat)?;
        Some(chats::shown(chat, &title(&radio, chat), messages, true))
    }

    fn say(&self, chat: &str, saying: Saying) -> Result<ChatMessage, Refusal> {
        use meshctl_proto::meshtastic::{MeshPacket, PortNum, mesh_packet};
        use std::sync::atomic::AtomicU32;
        static NEXT_ID: AtomicU32 = AtomicU32::new(0x6800_0000);
        let named = chats::named(chat).ok_or_else(|| {
            Refusal::NotFound(format!("no conversation {chat}: channel-N or node-!id"))
        })?;
        if saying.name.is_some() {
            return Err(Refusal::Invalid(
                "name: only on a MeshCore channel; from, a node's id".into(),
            ));
        }
        let text = saying.text.trim().to_owned();
        if text.is_empty() || text.len() > 200 {
            return Err(Refusal::Invalid("text: 1 to 200 bytes".into()));
        }
        if saying.emoji && saying.reply_to.is_none() {
            return Err(Refusal::Invalid(
                "emoji: a reaction answers a message: reply_to".into(),
            ));
        }
        let mut radio = self.radio();
        let (to, slot, from) = match named {
            Named::Channel(slot) => {
                let on = radio
                    .channels
                    .get(&(slot as i32))
                    .is_some_and(|c| c.role != channel::Role::Disabled as i32);
                if !on {
                    return Err(Refusal::NotFound(format!("no channel in slot {slot}")));
                }
                let from = saying.from.as_deref().ok_or_else(|| {
                    Refusal::Invalid("from: who says it on a channel, a node's id".into())
                })?;
                (crate::radio::BROADCAST, slot, from.to_owned())
            }
            Named::Node(id) => {
                if saying.from.as_deref().is_some_and(|from| from != id) {
                    return Err(Refusal::Invalid(format!(
                        "from: in a direct conversation, {id} says it"
                    )));
                }
                (ME, 0, id.to_owned())
            }
        };
        let num = crate::nodes::number(&from)
            .ok_or_else(|| Refusal::NotFound(format!("no node {from}")))?;
        let peer = radio
            .peer(num)
            .ok_or_else(|| Refusal::NotFound(format!("no node {from} the radio sees")))?;
        let name = peer
            .info
            .user
            .as_ref()
            .map_or_else(|| from.clone(), |u| u.long_name.clone());
        let hops = peer.info.hops_away.unwrap_or(0).min(7);
        let packet = MeshPacket {
            from: num,
            to,
            channel: slot,
            id: crate::radio::fresh_id(&NEXT_ID),
            rx_time: Some(meshctl_fakes::now()),
            rx_snr: peer.info.snr,
            hop_limit: 7 - hops,
            hop_start: 7,
            via_mqtt: peer.info.via_mqtt,
            payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
                portnum: PortNum::TextMessageApp as i32,
                payload: text.as_bytes().to_vec(),
                reply_id: saying.reply_to.unwrap_or(0),
                emoji: u32::from(saying.emoji),
                ..Default::default()
            })),
            ..Default::default()
        };
        let message = ChatMessage {
            id: packet.id,
            at: meshctl_fakes::now(),
            from: format!("!{num:08x}"),
            name,
            text,
            reply_to: saying.reply_to,
            emoji: saying.emoji,
            outgoing: false,
            status: None,
        };
        // A direct conversation is the node's, whoever it is to.
        let chat = if to == ME {
            chats::node(&format!("!{num:08x}"))
        } else {
            chat.to_owned()
        };
        radio.chats.keep(&chat, message.clone());
        let _ = self.events.send(Event::Heard(packet));
        Ok(message)
    }

    fn forget_chat(&self, chat: &str) -> bool {
        self.radio().chats.forget(chat)
    }

    fn nodes(&self) -> Vec<Value> {
        crate::nodes::all(&self.radio())
    }

    fn node_schema(&self) -> Value {
        crate::nodes::schema()
    }

    fn add_node(&self, given: Value) -> Result<String, String> {
        let given: crate::nodes::Given =
            serde_json::from_value(given).map_err(|error| error.to_string())?;
        crate::nodes::add(&mut self.radio(), &given, &self.events)
    }

    fn change_node(&self, id: &str, given: Value) -> Result<(), Refusal> {
        let num =
            crate::nodes::number(id).ok_or_else(|| Refusal::NotFound(format!("no node {id}")))?;
        let given: crate::nodes::Given =
            serde_json::from_value(given).map_err(|error| Refusal::Invalid(error.to_string()))?;
        crate::nodes::change(&mut self.radio(), num, &given, &self.events)
    }

    fn remove_node(&self, id: &str) -> Result<(), Refusal> {
        let num =
            crate::nodes::number(id).ok_or_else(|| Refusal::NotFound(format!("no node {id}")))?;
        crate::nodes::remove(&mut self.radio(), num)
    }
}

/// What a conversation is called: a channel's name, or its slot's; a node's
/// long name, or its id.
fn title(radio: &Radio, chat: &str) -> String {
    match chats::named(chat) {
        Some(Named::Channel(slot)) => radio
            .channels
            .get(&(slot as i32))
            .and_then(|c| c.settings.as_ref())
            .map(|s| s.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| {
                if slot == 0 {
                    "Primary".into()
                } else {
                    format!("Channel {slot}")
                }
            }),
        Some(Named::Node(id)) => crate::nodes::number(id)
            .and_then(|num| {
                radio
                    .peer(num)
                    .and_then(|p| p.info.user.as_ref())
                    .map(|u| u.long_name.clone())
                    .or_else(|| radio.contacts.get(&num).map(|u| u.long_name.clone()))
            })
            .unwrap_or_else(|| id.to_owned()),
        None => chat.to_owned(),
    }
}
