// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio as its API reaches it.

use crate::file::{NodeFile, export};
use crate::radio::{BROADCAST, Event, ME, NEIGHBOUR, REPEATER, Radio};
use meshctl_fakes::actions::Action;
use meshctl_fakes::api::Fake;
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
            "crowd": radio.crowd.len(),
            "contacts": radio.contacts.len(),
            "favorites": radio.favorites.len(),
            "neighbour": {
                "answers": format!("{:?}", radio.answers).to_lowercase(),
                "limits": radio.limits,
                "admin_key": radio.admin_key,
                "old_firmware": radio.old_firmware,
            },
        })
    }

    fn nodes(&self) -> Vec<Value> {
        let radio = self.radio();
        let user = |num: u32, user: Option<&pb::User>, hops: Option<u32>| {
            (
                num,
                json!({
                    "num": num,
                    "id": format!("!{num:08x}"),
                    "long_name": user.map(|u| u.long_name.clone()),
                    "short_name": user.map(|u| u.short_name.clone()),
                    "hops_away": hops,
                    "favorite": radio.favorites.contains(&num),
                }),
            )
        };
        let mut nodes = vec![
            user(NEIGHBOUR, Some(&crate::neighbour::neighbour()), Some(0)),
            user(REPEATER, None, None),
        ];
        nodes.extend(
            radio
                .contacts
                .iter()
                .map(|(num, contact)| user(*num, Some(contact), None)),
        );
        nodes.extend(
            radio
                .crowd
                .iter()
                .map(|node| user(node.num, node.user.as_ref(), node.hops_away)),
        );
        // Those a client had it forget are not on its list.
        nodes
            .into_iter()
            .filter(|(num, _)| *num != BROADCAST && !radio.removed.contains(num))
            .map(|(_, node)| node)
            .collect()
    }
}
