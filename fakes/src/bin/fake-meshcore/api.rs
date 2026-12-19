// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio as its API reaches it.

use crate::file::{Channel, NodeFile, export, hex};
use crate::frames::region_key;
use crate::radio::{Event, MAX_CHANNELS, Radio};
use meshctl_fakes::api::{Fake, Refusal};
use meshctl_fakes::chats::{self, ChatMessage, Named, Saying};
use meshctl_fakes::scenarios::Scenario;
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

    fn scenarios(&self) -> &'static [Scenario] {
        meshctl_fakes::stories::scenarios(crate::scenarios::SCENARIOS)
    }

    fn commands(&self) -> &'static [Scenario] {
        crate::scenarios::COMMANDS
    }

    fn act(&self, line: &str, run: u32) -> String {
        crate::control::control(line, &self.radio, &self.events, run)
    }

    fn undo(&self, run: u32) -> String {
        crate::control::undo(&self.radio, &self.events, run)
    }

    fn reboot_down(&self) -> std::time::Duration {
        crate::commands::REBOOT_DOWN
    }

    fn going_down(&self) {
        // Its queue, in memory, lost; its settings, saved; its Wi-Fi applied.
        self.radio().going_down();
    }

    fn reset(&self) -> String {
        self.radio().reset();
        // Read anew, as nothing of what they had is there.
        let _ = self.events.send(crate::radio::Event::Drop);
        "emptied, its clients dropped to read it anew".into()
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
            return Err("fake.start: only as the radio starts; /scenarios sets them up now".into());
        }
        let file: NodeFile = serde_json::from_value(file).map_err(|error| error.to_string())?;
        // On a radio of its own first: nothing changes if any of it is wrong.
        let mut trial = Radio::new();
        trial.at_random = self.radio().at_random;
        file.apply(&mut trial)?;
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
        let mut state = json!({
            "name": radio.name,
            "key": hex(&crate::radio::me()),
            "battery_mv": radio.battery_mv,
            "contacts": radio.contacts.len(),
            "favorites": radio.contacts.iter().filter(|c| c.flags & 1 != 0).count(),
            "queued": radio.queued.len(),
            "busy": busy,
            "busy_secs": crate::control::busy_secs(&mut radio),
            "errors": radio.errors,
            "echoes": radio.echoes,
            "wifi": radio.wifi.is_some(),
            "key_export": radio.key_export,
            "stall": radio.stalls.iter().map(|stall| json!({
                "code": stall.code.map(crate::link::command_name),
                "raw_prefix": crate::frames::hex_of(&stall.raw_prefix),
                "ms": stall.ms,
                "times": stall.times,
            })).collect::<Vec<_>>(),
        });
        if let Some(fields) = state.as_object_mut() {
            fields.extend(radio.clock.state().map(|(k, v)| (k.to_owned(), v)));
        }
        state
    }

    fn chats(&self) -> Vec<Value> {
        let radio = self.radio();
        chats::listed(&radio.chats, &set(&radio), |chat| title(&radio, chat))
    }

    fn chat(&self, chat: &str) -> Option<Value> {
        let radio = self.radio();
        let messages = chats::of(&radio.chats, &set(&radio), chat)?;
        Some(chats::shown(chat, &title(&radio, chat), messages, true))
    }

    fn say(&self, chat: &str, saying: Saying, run: Option<u32>) -> Result<ChatMessage, Refusal> {
        let said = crate::talk::Said {
            from: saying.from.as_deref(),
            name: saying.name.as_deref(),
            text: &saying.text,
            reply_to: saying.reply_to,
            emoji: saying.emoji,
            at: saying.at,
            via: match &saying.via {
                None => None,
                Some(keys) => Some(
                    keys.iter()
                        .map(|id| {
                            crate::made::key_of(id).ok_or_else(|| {
                                Refusal::Invalid(format!("via: {id}, not a contact's key"))
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                ),
            },
            run,
        };
        crate::talk::say(&mut self.radio(), &self.events, chat, &said)
    }

    fn forget_chat(&self, chat: &str) -> bool {
        self.radio().chats.forget(chat)
    }

    fn radio_schema(&self) -> Value {
        json!({"fields": [
            {"key": "battery", "label": "Battery, in millivolts", "type": "integer",
             "min": 0, "max": 5000, "default": null, "secret": false, "repeated": false,
             "help": "4200 or more, as on USB; under 2000, as with none it can measure; null, it wanders"},
            {"key": "busy", "label": "Channel busier, in percent", "type": "integer",
             "min": 0, "max": 95, "default": 0, "secret": false, "repeated": false},
            {"key": "errors", "label": "Error flags, a bit each", "type": "integer",
             "min": 0, "max": 65535, "default": 0, "secret": false, "repeated": false,
             "help": "as the firmware's err_flags its figures tell: 1 out of packet buffers, 2 channel too busy to send, 4 radio stuck out of receive, 8 restarted by its watchdog, 256 a malformed text"},
            {"key": "echoes", "label": "Repeaters heard passing on what it sends on a channel",
             "type": "boolean", "default": true, "secret": false, "repeated": false},
            {"key": "wifi", "label": "Built with Wi-Fi", "type": "boolean", "default": true,
             "secret": false, "repeated": false,
             "help": "its console's wifi commands, as firmware 1.18.0 built with it; off, it knows none of them, as most radios; on again, with no network"},
            {"key": "key_export", "label": "Built letting its private key out and in",
             "type": "boolean", "default": true, "secret": false, "repeated": false,
             "help": "off, it answers RESP_CODE_DISABLED to exporting or importing it, as firmware built more securely"},
            {"key": "stall", "label": "Commands held before they are answered", "type": "json",
             "default": [], "secret": false, "repeated": false,
             "help": "each {code: CMD_… or its number, raw_prefix: hex, ms, times}, or in short, a comma between, CMD_GET_CONTACT_BY_KEY/1e41:17000*1: those of the code, or starting so, held so long, so many times (none, always), nothing else done meanwhile; [] or null, none"},
            meshctl_fakes::clock::field(crate::radio::CLOCK_STARTS),
        ]})
    }

    fn change_radio(&self, given: Value) -> Result<(), String> {
        let Some(given) = given.as_object() else {
            return Err("an object".into());
        };
        if let Some(key) = given.keys().find(|k| {
            ![
                "battery",
                "busy",
                "errors",
                "echoes",
                "wifi",
                "key_export",
                "stall",
                "clock",
            ]
            .contains(&k.as_str())
        }) {
            return Err(format!("unknown field `{key}`"));
        }
        let battery = match given.get("battery") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(value) => Some(Some(
                value
                    .as_u64()
                    .and_then(|mv| u16::try_from(mv).ok())
                    .filter(|mv| *mv <= 5000)
                    .ok_or("battery: millivolts, 0 to 5000, or null")?,
            )),
        };
        let busy = match given.get("busy") {
            None => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .and_then(|p| u32::try_from(p).ok())
                    .filter(|p| *p <= 95)
                    .ok_or("busy: a percent, 0 to 95")?,
            ),
        };
        let errors = match given.get("errors") {
            None => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .and_then(|e| u16::try_from(e).ok())
                    .ok_or("errors: bits, 0 to 65535")?,
            ),
        };
        let echoes = match given.get("echoes") {
            None => None,
            Some(value) => Some(value.as_bool().ok_or("echoes: true or false")?),
        };
        let wifi = match given.get("wifi") {
            None => None,
            Some(value) => Some(value.as_bool().ok_or("wifi: true or false")?),
        };
        let key_export = match given.get("key_export") {
            None => None,
            Some(value) => Some(value.as_bool().ok_or("key_export: true or false")?),
        };
        let stalls = match given.get("stall") {
            None => None,
            Some(Value::Null) => Some(Vec::new()),
            Some(value) => Some(
                match value.as_str() {
                    // In short, as a command line gives them.
                    Some(text) => crate::radio::StallGiven::compact(text)?,
                    None => serde_json::from_value::<Vec<crate::radio::StallGiven>>(value.clone())
                        .map_err(|error| format!("stall: {error}"))?,
                }
                .iter()
                .map(crate::radio::StallGiven::stall)
                .collect::<Result<Vec<_>, _>>()?,
            ),
        };
        let clock = given
            .get("clock")
            .map(meshctl_fakes::clock::offset)
            .transpose()?;
        let mut radio = self.radio();
        if let Some(stalls) = stalls {
            radio.stalls = stalls;
        }
        if let Some(battery) = battery {
            radio.battery_mv = battery;
        }
        if let Some(busy) = busy {
            crate::control::busy_secs(&mut radio);
            radio.busy.0 = busy;
        }
        if let Some(errors) = errors {
            radio.errors = errors;
        }
        if let Some(echoes) = echoes {
            radio.echoes = echoes;
        }
        if let Some(key_export) = key_export {
            radio.key_export = key_export;
        }
        if let Some(clock) = clock {
            radio.clock.set(clock);
        }
        // What it has kept stays, as long as it is built with it.
        match wifi {
            Some(false) => radio.wifi = None,
            Some(true) if radio.wifi.is_none() => radio.wifi = Some(Default::default()),
            _ => {}
        }
        Ok(())
    }

    fn nodes(&self) -> Vec<Value> {
        crate::made::all(&self.radio())
    }

    fn node_schema(&self) -> Value {
        crate::made::schema()
    }

    fn add_node(&self, given: Value, run: Option<u32>) -> Result<String, String> {
        let given: crate::made::Given =
            serde_json::from_value(given).map_err(|error| error.to_string())?;
        let mut radio = self.radio();
        let key = crate::made::add(&mut radio, &given, &self.events)?;
        if let Some(contact) = radio
            .contacts
            .iter_mut()
            .find(|c| crate::file::hex(&c.key) == key)
        {
            contact.ways.run = run;
        }
        Ok(key)
    }

    fn change_node(&self, id: &str, given: Value) -> Result<(), Refusal> {
        let given: crate::made::Given =
            serde_json::from_value(given).map_err(|error| Refusal::Invalid(error.to_string()))?;
        crate::made::change(&mut self.radio(), id, &given, &self.events)
    }

    fn remove_node(&self, id: &str, quiet: bool) -> Result<(), Refusal> {
        crate::made::remove(&mut self.radio(), id, (!quiet).then_some(&self.events))
    }
}

/// The channels set, by slot: those with a name.
fn set(radio: &Radio) -> Vec<u32> {
    (0u32..)
        .zip(&radio.channels)
        .filter(|(_, (name, _))| !name.is_empty())
        .map(|(slot, _)| slot)
        .collect()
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
