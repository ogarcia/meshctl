// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio as its API reaches it.

use crate::file::{Channel, NodeFile, export, hex};
use crate::frames::region_key;
use crate::radio::{Event, MAX_CHANNELS, Radio};
use meshctl_fakes::actions::Action;
use meshctl_fakes::api::{Fake, Refusal};
use meshctl_fakes::chats::{self, ChatMessage, Named, Saying};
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

impl Fake for Api {
    fn name(&self) -> &'static str {
        "fake-meshcore"
    }

    fn icon(&self) -> &'static str {
        include_str!("../../../../web/icons/meshcore.svg")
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
        crate::file::schema()
    }

    fn change(&self, mut file: Value, whole: bool) -> Result<(), String> {
        let Some(fields) = file.as_object_mut() else {
            return Err("not a node's file: an object".into());
        };
        // Taken away, what can be: its default scope; nothing else is. A
        // whole file has nothing to take away from.
        if fields.get("default_scope").is_some_and(Value::is_null) {
            fields.insert("default_scope".into(), "".into());
        }
        if whole {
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
            radio.name = fresh.name;
            radio.lat = fresh.lat;
            radio.lon = fresh.lon;
            radio.frequency = fresh.frequency;
            radio.bandwidth = fresh.bandwidth;
            radio.spreading_factor = fresh.spreading_factor;
            radio.coding_rate = fresh.coding_rate;
            radio.tx_power = fresh.tx_power;
            radio.repeat = fresh.repeat;
            radio.manual_add = fresh.manual_add;
            radio.telemetry = fresh.telemetry;
            radio.location_policy = fresh.location_policy;
            radio.multi_acks = fresh.multi_acks;
            radio.path_hash_mode = fresh.path_hash_mode;
            radio.tuning = fresh.tuning;
            radio.autoadd = fresh.autoadd;
            radio.default_scope = fresh.default_scope;
            radio.channels = fresh.channels;
            radio.battery_mv = fresh.battery_mv;
            radio.model = fresh.model;
            radio.firmware = fresh.firmware;
        }
        file.apply(&mut radio)
    }

    fn channels(&self, secrets: bool) -> Vec<Value> {
        self.radio()
            .channels
            .iter()
            .enumerate()
            .map(|(index, (name, secret))| {
                let mut channel = json!({"index": index, "name": name});
                // A hashtag channel's secret is its name's; a private one's,
                // only if asked for.
                if !name.is_empty() {
                    let hashtag = *secret == region_key(name);
                    channel["hashtag"] = hashtag.into();
                    if secrets {
                        channel["secret"] = hex(secret).into();
                    }
                }
                channel
            })
            .collect()
    }

    fn set_channel(&self, slot: u8, given: Value) -> Result<(), String> {
        let given: Channel =
            serde_json::from_value(given).map_err(|error| format!("not a channel: {error}"))?;
        if given.name.trim_start_matches('#').is_empty() {
            return Err("name: a channel has one; DELETE frees its slot".into());
        }
        let mut file = NodeFile::default();
        let mut channels: Vec<Channel> = self
            .radio()
            .channels
            .iter()
            .map(|(name, secret)| Channel {
                name: name.clone(),
                secret: (!name.is_empty()).then(|| hex(secret)),
            })
            .collect();
        channels[usize::from(slot)] = given;
        file.channels = Some(channels);
        file.apply(&mut Radio::new())?;
        file.apply(&mut self.radio())
    }

    fn clear_channel(&self, slot: u8) -> Result<(), String> {
        if slot >= MAX_CHANNELS {
            return Err(format!("no slot {slot}"));
        }
        self.radio().channels[usize::from(slot)] = (String::new(), [0; 16]);
        Ok(())
    }

    fn radio(&self) -> Value {
        let mut radio = self.radio();
        let busy = radio.busy.0;
        json!({
            "name": radio.name,
            "key": hex(&crate::radio::ME),
            "battery_mv": radio.battery_mv,
            "contacts": radio.contacts.len(),
            "queued": radio.queued.len(),
            "busy": busy,
            "busy_secs": crate::control::busy_secs(&mut radio),
            "echoes": radio.echoes,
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
        use crate::frames::{channel_message, direct_message_at, reaction_hash};
        let named = chats::named(chat).ok_or_else(|| {
            Refusal::NotFound(format!(
                "no conversation {chat}: channel-N or node- and a key"
            ))
        })?;
        let text = saying.text.trim().to_owned();
        if text.is_empty() || text.len() > 150 {
            return Err(Refusal::Invalid("text: 1 to 150 bytes".into()));
        }
        let mut radio = self.radio();
        // What it answers, if anything: its name, its text and when.
        let answered = match saying.reply_to {
            Some(id) => Some(
                radio
                    .chats
                    .find(id)
                    .map(|m| (m.name.clone(), m.text.clone(), m.at))
                    .ok_or_else(|| Refusal::NotFound(format!("reply_to: no message {id}")))?,
            ),
            None if saying.emoji => {
                return Err(Refusal::Invalid(
                    "emoji: a reaction answers a message: reply_to".into(),
                ));
            }
            None => None,
        };
        let at = meshctl_fakes::now();
        let (chat, from, name, said) = match named {
            Named::Channel(slot) => {
                let slot_u8 = u8::try_from(slot).unwrap_or(0);
                if radio
                    .channels
                    .get(usize::from(slot_u8))
                    .is_none_or(|(n, _)| n.is_empty())
                {
                    return Err(Refusal::NotFound(format!("no channel in slot {slot}")));
                }
                // A contact it keeps, or any name, as a channel's sender is.
                let (from, name) = match (&saying.from, &saying.name) {
                    (Some(id), None) => {
                        let at = crate::made::find(&radio, id)?;
                        let contact = &radio.contacts[at];
                        (crate::file::hex(&contact.key), contact.name.clone())
                    }
                    (None, Some(name)) if !name.trim().is_empty() => {
                        (name.trim().to_owned(), name.trim().to_owned())
                    }
                    _ => {
                        return Err(Refusal::Invalid(
                            "from, a contact's key, or name, whoever it comes under: one of them"
                                .into(),
                        ));
                    }
                };
                // A reaction or a reply as MeshCore One writes them.
                let said = match &answered {
                    Some((to, text, when)) if saying.emoji => {
                        format!(
                            "@[{to}]{}\n{}",
                            saying.text.trim(),
                            reaction_hash(text, *when)
                        )
                    }
                    Some((to, _, _)) => format!("@[{to}] {text}"),
                    None => text.clone(),
                };
                radio.said.insert(slot_u8, (name.clone(), said.clone(), at));
                radio
                    .queued
                    .push_back(channel_message(slot_u8, at, &name, &said));
                (chat.to_owned(), from, name, said)
            }
            Named::Node(id) => {
                if saying.name.is_some() {
                    return Err(Refusal::Invalid("name: only on a channel".into()));
                }
                let index = crate::made::find(&radio, id)?;
                let key = crate::file::hex(&radio.contacts[index].key);
                if saying
                    .from
                    .as_deref()
                    .is_some_and(|from| !key.starts_with(&from.to_lowercase()))
                {
                    return Err(Refusal::Invalid(format!(
                        "from: in a direct conversation, {id} says it"
                    )));
                }
                let said = match &answered {
                    Some((_, text, when)) if saying.emoji => {
                        format!("{}\n{}", saying.text.trim(), reaction_hash(text, *when))
                    }
                    _ => text.clone(),
                };
                let contact = &mut radio.contacts[index];
                contact.ways.said = Some((said.clone(), at));
                let frame = direct_message_at(contact, at, &said);
                let name = contact.name.clone();
                radio.queued.push_back(frame);
                (chats::node(&key), key, name, said)
            }
        };
        let message = ChatMessage {
            id: radio.chats.fresh_id(),
            at,
            from,
            name,
            text: if saying.emoji {
                saying.text.trim().to_owned()
            } else {
                said
            },
            reply_to: saying.reply_to,
            emoji: saying.emoji,
            outgoing: false,
            status: None,
        };
        radio.chats.keep(&chat, message.clone());
        let _ = self.events.send(Event::Push(vec![0x83]));
        Ok(message)
    }

    fn forget_chat(&self, chat: &str) -> bool {
        self.radio().chats.forget(chat)
    }

    fn nodes(&self) -> Vec<Value> {
        crate::made::all(&self.radio())
    }

    fn node_schema(&self) -> Value {
        crate::made::schema()
    }

    fn add_node(&self, given: Value) -> Result<String, String> {
        let given: crate::made::Given =
            serde_json::from_value(given).map_err(|error| error.to_string())?;
        crate::made::add(&mut self.radio(), &given, &self.events)
    }

    fn change_node(&self, id: &str, given: Value) -> Result<(), Refusal> {
        let given: crate::made::Given =
            serde_json::from_value(given).map_err(|error| Refusal::Invalid(error.to_string()))?;
        crate::made::change(&mut self.radio(), id, &given, &self.events)
    }

    fn remove_node(&self, id: &str) -> Result<(), Refusal> {
        crate::made::remove(&mut self.radio(), id, &self.events)
    }
}

/// What a conversation is called: a channel's name, or its slot's; a
/// contact's name, or its key.
fn title(radio: &Radio, chat: &str) -> String {
    match chats::named(chat) {
        Some(Named::Channel(slot)) => radio
            .channels
            .get(slot as usize)
            .map(|(name, _)| name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("Channel {slot}")),
        Some(Named::Node(id)) => radio
            .contacts
            .iter()
            .find(|c| hex(&c.key) == id)
            .map_or_else(|| id.to_owned(), |c| c.name.clone()),
        None => chat.to_owned(),
    }
}
