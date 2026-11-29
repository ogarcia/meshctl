// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio as its API reaches it.

use crate::file::{Channel, NodeFile, export, hex};
use crate::frames::region_key;
use crate::radio::{Event, MAX_CHANNELS, Radio};
use meshctl_fakes::actions::Action;
use meshctl_fakes::api::Fake;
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
            "answers": radio.answers,
            "echoes": radio.echoes,
            "room": {
                "strict": radio.room_strict,
                "missing": radio.room_missing,
                "logged_in": radio.room_access.is_some(),
            },
        })
    }

    fn nodes(&self) -> Vec<Value> {
        self.radio()
            .contacts
            .iter()
            .map(|contact| {
                json!({
                    "key": hex(&contact.key),
                    "name": contact.name,
                    "kind": match contact.kind {
                        1 => "chat",
                        2 => "repeater",
                        3 => "room",
                        4 => "sensor",
                        _ => "unknown",
                    },
                    "favorite": contact.flags & 1 != 0,
                    "path_len": (contact.path_len >= 0).then_some(contact.path_len),
                    "lat": f64::from(contact.lat) / 1e6,
                    "lon": f64::from(contact.lon) / 1e6,
                    "last_advert": contact.last_advert,
                })
            })
            .collect()
    }
}
