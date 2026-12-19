// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio as its API reaches it.

use crate::file::{NodeFile, export};
use crate::radio::{Event, Radio, me};
use meshctl_fakes::api::{Fake, Refusal};
use meshctl_fakes::chats::{self, ChatMessage, Named, Saying};
use meshctl_fakes::scenarios::Scenario;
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
        crate::radio::REBOOT_DOWN
    }

    fn going_down(&self) {
        // An edit left open is lost, as the firmware's in memory.
        self.radio().editing = false;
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
            return Err("fake.start: only as the radio starts; /scenarios sets them up now".into());
        }
        let file: NodeFile = serde_json::from_value(file).map_err(|error| error.to_string())?;
        // On a radio of its own first: nothing changes if any of it is wrong.
        let mut trial = Radio::new();
        trial.at_random = self.radio().at_random;
        file.apply(&mut trial)?;
        let mut radio = self.radio();
        let uplink = radio.mqtt_uplink.clone();
        if whole {
            radio.set_uplink(None);
            let fresh = Radio::new();
            radio.owner = fresh.owner;
            radio.configs = fresh.configs;
            radio.modules = fresh.modules;
            radio.channels = fresh.channels;
            radio.fixed = None;
            radio.canned_messages = fresh.canned_messages;
            radio.ringtone = fresh.ringtone;
            radio.firmware = fresh.firmware;
            radio.max_nodes = None;
        }
        if unfixed {
            radio.fixed = None;
            radio.fix(false);
        }
        file.apply(&mut radio)?;
        if radio.mqtt_uplink != uplink {
            radio.say_uplink();
        }
        // Told it holds fewer, the rest go at once.
        radio.trim_nodes();
        Ok(())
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
        let unheard = radio
            .contacts
            .keys()
            .filter(|num| !radio.removed.contains(num))
            .count();
        let mut state = json!({
            "node": format!("!{:08x}", me()),
            "name": radio.owner.long_name,
            "short_name": radio.owner.short_name,
            "position": position,
            // All it has, as /nodes lists them; of them, those it knows by
            // a contact a client added alone, never heard.
            "nodes": radio.nodes.iter().filter(|p| !radio.removed.contains(&p.num())).count() + unheard,
            "unheard": unheard,
            "favorites": radio.favorites.len(),
            "battery": radio.metrics.battery,
            "channel_utilization": hundredths(radio.metrics.channel),
            "air_util_tx": hundredths(radio.metrics.air),
            "duty_cycle_wait": radio.metrics.silent_minutes,
            "tx_queue_free": radio.metrics.queue_free,
            "mqtt": radio.mqtt_state,
            "mqtt_uplink": radio.mqtt_uplink,
            "max_nodes": radio.node_cap(),
            "kept_nodes": radio.kept_nodes() + 1,
            "pace_text": radio.metrics.paces.text,
            "pace_reports": radio.metrics.paces.reports,
            "pace_traceroute": radio.metrics.paces.traceroute,
            "channel_relayed": radio.channel_relayed,
            "reboots": radio.reboots,
        });
        if let Some(fields) = state.as_object_mut() {
            fields.extend(radio.clock.state().map(|(k, v)| (k.to_owned(), v)));
        }
        state
    }

    fn radio_schema(&self) -> Value {
        json!({"fields": [
            {"key": "battery", "label": "Battery, in percent", "type": "integer",
             "min": 0, "max": 101, "default": null, "secret": false, "repeated": false,
             "help": "101 as on USB, as the firmware says it; null, it wanders"},
            {"key": "channel_utilization", "label": "Channel heard busy, in percent", "type": "decimal",
             "min": 0, "max": 100, "default": 4.5, "secret": false, "repeated": false},
            {"key": "air_util_tx", "label": "Air time it sends, in percent", "type": "decimal",
             "min": 0, "max": 100, "default": 0.8, "secret": false, "repeated": false},
            {"key": "duty_cycle_wait", "label": "Duty cycle spent, minutes to wait", "type": "integer",
             "min": 1, "max": 60, "default": null, "secret": false, "repeated": false,
             "help": "what it sends to the mesh refused, as the firmware's duty cycle does, for so many minutes; null, it is not spent"},
            {"key": "tx_queue_free", "label": "Slots free in its queue to the air", "type": "integer",
             "min": 0, "max": 16, "default": null, "secret": false, "repeated": false,
             "help": "each packet for the mesh takes one, and none comes back until changed; at 0, what it sends to the mesh is refused as with its queue full; null, all 16 free, as always"},
            {"key": "pace_text", "label": "Seconds between a client's texts", "type": "decimal",
             "min": 0, "max": 600, "default": 2, "secret": false, "repeated": false,
             "help": "one sooner is refused, as the firmware paces each client; null, its 2"},
            {"key": "pace_reports", "label": "Seconds between a client's positions, waypoints, alerts or telemetry", "type": "decimal",
             "min": 0, "max": 600, "default": 10, "secret": false, "repeated": false,
             "help": "each kind on its own; null, the firmware's 10"},
            {"key": "max_nodes", "label": "Nodes its node list holds", "type": "integer",
             "min": 2, "max": 10000, "default": null, "secret": false, "repeated": false,
             "help": "its own among them; when full, the one heard longest ago goes, as the firmware has it; null, its board's (200 a Heltec V3's)"},
            {"key": "pace_traceroute", "label": "Seconds between a client's traceroutes", "type": "decimal",
             "min": 0, "max": 600, "default": 30, "secret": false, "repeated": false,
             "help": "null, the firmware's 30"},
            {"key": "channel_relayed", "label": "A neighbour passes on what it sends to a channel", "type": "boolean",
             "default": true, "secret": false, "repeated": false,
             "help": "heard, it says so; if not, after its tries it says nobody answered (MAX_RETRANSMIT), as the firmware does, whatever its own copy back from its MQTT broker said before"},
            {"key": "reboots", "label": "It reboots after a change the firmware reboots for", "type": "boolean",
             "default": true, "secret": false, "repeated": false,
             "help": "7 s after its owner, most settings, a module, an edit committed or a reset, as the firmware's admin does; if not, it only says it would"},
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
                "channel_utilization",
                "air_util_tx",
                "duty_cycle_wait",
                "tx_queue_free",
                "pace_text",
                "pace_reports",
                "pace_traceroute",
                "max_nodes",
                "mqtt_uplink",
                "channel_relayed",
                "reboots",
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
                    .and_then(|p| u32::try_from(p).ok())
                    .filter(|p| *p <= 101)
                    .ok_or("battery: a percent, 0 to 101, or null")?,
            )),
        };
        let percent = |key: &str| -> Result<Option<f32>, String> {
            match given.get(key) {
                None => Ok(None),
                Some(value) => value
                    .as_f64()
                    .filter(|p| (0.0..=100.0).contains(p))
                    .map(|p| Some(p as f32))
                    .ok_or(format!("{key}: a percent, 0 to 100")),
            }
        };
        let channel = percent("channel_utilization")?;
        let air = percent("air_util_tx")?;
        let wait = match given.get("duty_cycle_wait") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(value) => Some(Some(
                value
                    .as_u64()
                    .and_then(|m| u8::try_from(m).ok())
                    .filter(|m| (1..=60).contains(m))
                    .ok_or("duty_cycle_wait: minutes, 1 to 60, or null")?,
            )),
        };
        let queue_free = match given.get("tx_queue_free") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(value) => Some(Some(
                value
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n <= 16)
                    .ok_or("tx_queue_free: slots, 0 to 16, or null")?,
            )),
        };
        let firmwares = crate::radio::Paces::default();
        let pace = |key: &str, firmwares: f64| -> Result<Option<f64>, String> {
            match given.get(key) {
                None => Ok(None),
                Some(Value::Null) => Ok(Some(firmwares)),
                Some(value) => value
                    .as_f64()
                    .filter(|s| (0.0..=600.0).contains(s))
                    .map(Some)
                    .ok_or(format!("{key}: seconds, 0 to 600, or null")),
            }
        };
        let text = pace("pace_text", firmwares.text)?;
        let reports = pace("pace_reports", firmwares.reports)?;
        let traceroute = pace("pace_traceroute", firmwares.traceroute)?;
        let max_nodes = match given.get("max_nodes") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(value) => Some(Some(
                value
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| (2..=10_000).contains(n))
                    .ok_or("max_nodes: 2 to 10000, or null")?,
            )),
        };
        let uplink = match given.get("mqtt_uplink") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::String(named)) => Some(Some(named.clone())),
            Some(_) => return Err("mqtt_uplink: the broker it may publish to, or null".into()),
        };
        let relayed = match given.get("channel_relayed") {
            None => None,
            Some(Value::Bool(relayed)) => Some(*relayed),
            Some(_) => return Err("channel_relayed: true or false".into()),
        };
        let reboots = match given.get("reboots") {
            None => None,
            Some(Value::Bool(reboots)) => Some(*reboots),
            Some(_) => return Err("reboots: true or false".into()),
        };
        let clock = given
            .get("clock")
            .map(meshctl_fakes::clock::offset)
            .transpose()?;
        let mut radio = self.radio();
        if let Some(relayed) = relayed {
            radio.channel_relayed = relayed;
        }
        if let Some(reboots) = reboots {
            radio.reboots = reboots;
        }
        if let Some(clock) = clock {
            radio.clock.set(clock);
        }
        if let Some(uplink) = uplink
            && radio.set_uplink(uplink)
        {
            radio.say_uplink();
        }
        if let Some(max_nodes) = max_nodes {
            radio.max_nodes = max_nodes;
            radio.trim_nodes();
        }
        let paces = &mut radio.metrics.paces;
        paces.text = text.unwrap_or(paces.text);
        paces.reports = reports.unwrap_or(paces.reports);
        paces.traceroute = traceroute.unwrap_or(paces.traceroute);
        if let Some(wait) = wait {
            radio.metrics.silent_minutes = wait;
        }
        if let Some(queue_free) = queue_free {
            // Room again after it was full: its clients are told, unasked.
            let room = queue_free.unwrap_or(16);
            if radio.metrics.queue_free == Some(0) && room > 0 {
                let _ = self.events.send(Event::Room(room));
            }
            radio.metrics.queue_free = queue_free;
        }
        if let Some(battery) = battery {
            radio.metrics.battery = battery;
        }
        if let Some(channel) = channel {
            radio.metrics.channel = channel;
        }
        if let Some(air) = air {
            radio.metrics.air = air;
        }
        Ok(())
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
        if saying.name.is_some() {
            return Err(Refusal::Invalid(
                "name: only on a MeshCore channel; from, a node's id".into(),
            ));
        }
        if saying.via.is_some() {
            return Err(Refusal::Invalid(
                "via: only on a MeshCore channel, the repeaters it passes".into(),
            ));
        }
        // On a channel, whoever is given; directly, the node.
        let from = match (chats::named(chat), saying.from.as_deref()) {
            (Some(Named::Channel(_)), Some(from)) => from.to_owned(),
            (Some(Named::Channel(_)), None) => {
                return Err(Refusal::Invalid(
                    "from: who says it on a channel, a node's id".into(),
                ));
            }
            (Some(Named::Node(id)), from) => {
                if from.is_some_and(|from| from != id && !own(from)) {
                    return Err(Refusal::Invalid(format!(
                        "from: in a direct conversation, {id} or the radio (`me`) says it"
                    )));
                }
                from.filter(|from| own(from)).unwrap_or(id).to_owned()
            }
            (None, _) => return Err(Refusal::NotFound(format!("no conversation {chat}"))),
        };
        let from = if from == "me" {
            me()
        } else {
            crate::nodes::number(&from)
                .ok_or_else(|| Refusal::NotFound(format!("no node {from}")))?
        };
        let said = crate::talk::Said {
            from,
            text: &saying.text,
            reply_to: saying.reply_to,
            emoji: saying.emoji,
            at: saying.at,
            run,
        };
        crate::talk::say(&mut self.radio(), &self.events, chat, &said)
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

    fn add_node(&self, given: Value, run: Option<u32>) -> Result<String, String> {
        let given: crate::nodes::Given =
            serde_json::from_value(given).map_err(|error| error.to_string())?;
        let mut radio = self.radio();
        let id = crate::nodes::add(&mut radio, &given, &self.events)?;
        if let Some(peer) = crate::nodes::number(&id).and_then(|num| radio.peer_mut(num)) {
            peer.run = run;
        }
        Ok(id)
    }

    fn change_node(&self, id: &str, given: Value) -> Result<(), Refusal> {
        let num =
            crate::nodes::number(id).ok_or_else(|| Refusal::NotFound(format!("no node {id}")))?;
        let given: crate::nodes::Given =
            serde_json::from_value(given).map_err(|error| Refusal::Invalid(error.to_string()))?;
        crate::nodes::change(&mut self.radio(), num, &given, &self.events)
    }

    fn remove_node(&self, id: &str, _quiet: bool) -> Result<(), Refusal> {
        let num =
            crate::nodes::number(id).ok_or_else(|| Refusal::NotFound(format!("no node {id}")))?;
        crate::nodes::remove(&mut self.radio(), num)
    }
}

/// A percent as it was given, to the hundredth: not as a float keeps it.
fn hundredths(percent: f32) -> f64 {
    (f64::from(percent) * 100.0).round() / 100.0
}

/// The channels set, by slot: those not disabled.
fn set(radio: &Radio) -> Vec<u32> {
    radio
        .channels
        .iter()
        .filter(|(_, c)| c.role != channel::Role::Disabled as i32)
        .filter_map(|(slot, _)| u32::try_from(*slot).ok())
        .collect()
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

/// Whether who says something is the radio itself: `me`, or its own id.
fn own(from: &str) -> bool {
    from == "me" || crate::nodes::number(from) == Some(me())
}
