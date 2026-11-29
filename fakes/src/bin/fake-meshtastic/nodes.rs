// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The nodes the radio sees, as the API keeps them: the neighbour and the
//! repeater, built in, as the radio's behaviour and its scenarios use them;
//! the crowd's; those made through the API; and the contacts a client
//! added. Made or changed, a node is heard saying who it is and where, as
//! a real one is; gone, a client learns of it only when it reads the
//! radio's nodes again, as a real radio tells it nothing.

use crate::radio::{BROADCAST, Event, NEIGHBOUR, REPEATER, Radio, fresh_id};
use meshctl_fakes::api::Refusal;
use meshctl_fakes::now;
use meshctl_proto::meshtastic::{self as pb, MeshPacket, PortNum, config, mesh_packet};
use prost::Message;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::AtomicU32;
use tokio::sync::broadcast;

/// Where the numbers of the nodes made through the API start.
const MADE: u32 = 0x0e00_0000;

/// A node as the API is given it: what it is, said, and how it is heard.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Given {
    pub long_name: Option<String>,
    pub short_name: Option<String>,
    /// As the protobufs name the models, `HELTEC_V3`.
    pub hw_model: Option<String>,
    /// As the protobufs name the roles, `CLIENT`.
    pub role: Option<String>,
    /// How many hops away it is heard; none, not known.
    pub hops_away: Option<u32>,
    pub via_mqtt: Option<bool>,
    /// How well it is heard, in dB.
    pub snr: Option<f32>,
    /// Where it is, in degrees; both, or none.
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// In metres.
    pub alt: Option<i32>,
}

/// What the nodes made through the API are made of, field by field, as
/// `/node/schema` says a node's file.
pub fn schema() -> Value {
    let names = |name: &str| -> Vec<String> {
        meshctl_proto::descriptors()
            .get_enum_by_name(name)
            .map(|e| e.values().map(|v| v.name().to_owned()).collect())
            .unwrap_or_default()
    };
    let field = |key: &str, label: &str, kind: &str, default: Value| json!({"key": key, "label": label, "type": kind, "default": default, "secret": false, "repeated": false});
    let mut model = field("hw_model", "Model", "enum", json!("UNSET"));
    model["values"] = names("meshtastic.HardwareModel").into();
    let mut role = field("role", "Role", "enum", json!("CLIENT"));
    role["values"] = names("meshtastic.Config.DeviceConfig.Role").into();
    let mut hops = field(
        "hops_away",
        "Hops away (empty, not known)",
        "integer",
        Value::Null,
    );
    hops["min"] = 0.into();
    hops["max"] = 7.into();
    // What many can be given at once: not their names, nor where they are.
    for bulk in [&mut model, &mut role, &mut hops] {
        bulk["bulk"] = true.into();
    }
    let mut mqtt = field("via_mqtt", "Heard through MQTT", "boolean", json!(false));
    let mut snr = field("snr", "SNR, in dB", "decimal", json!(0));
    mqtt["bulk"] = true.into();
    snr["bulk"] = true.into();
    json!({"fields": [
        field("long_name", "Long name", "string", json!("")),
        field("short_name", "Short name", "string", json!("")),
        model,
        role,
        hops,
        mqtt,
        snr,
        field("lat", "Latitude", "decimal", Value::Null),
        field("lon", "Longitude", "decimal", Value::Null),
        field("alt", "Altitude, in metres", "integer", Value::Null),
    ]})
}

impl Given {
    /// A node as this says it: what is not given, as a new node has it.
    fn node(&self, num: u32) -> Result<pb::NodeInfo, String> {
        let model = match &self.hw_model {
            Some(name) => pb::HardwareModel::from_str_name(name)
                .ok_or_else(|| format!("hw_model: no such model: {name}"))?,
            None => pb::HardwareModel::Unset,
        };
        let role = match &self.role {
            Some(name) => config::device_config::Role::from_str_name(name)
                .ok_or_else(|| format!("role: no such role: {name}"))?,
            None => config::device_config::Role::Client,
        };
        if self.hops_away.is_some_and(|hops| hops > 7) {
            return Err("hops_away: 0 to 7".into());
        }
        let position = match (self.lat, self.lon) {
            (Some(lat), Some(lon))
                if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) =>
            {
                #[allow(clippy::cast_possible_truncation)]
                let scaled = |degrees: f64| (degrees * 1e7).round() as i32;
                Some(pb::Position {
                    latitude_i: Some(scaled(lat)),
                    longitude_i: Some(scaled(lon)),
                    altitude: self.alt,
                    location_source: pb::position::LocSource::LocInternal as i32,
                    precision_bits: 32,
                    ..Default::default()
                })
            }
            (None, None) => None,
            _ => return Err("lat, lon: both, within -90 to 90 and -180 to 180, or none".into()),
        };
        let long_name = self
            .long_name
            .clone()
            .unwrap_or_else(|| format!("Node {num:08x}"));
        let short_name = self
            .short_name
            .clone()
            .unwrap_or_else(|| format!("{:04x}", num & 0xffff));
        if short_name.chars().count() > 4 {
            return Err("short_name: four letters at most".into());
        }
        Ok(pb::NodeInfo {
            num,
            user: Some(pb::User {
                id: format!("!{num:08x}"),
                long_name,
                short_name,
                hw_model: model as i32,
                role: role as i32,
                // Made up, as all of it: no private key goes with it.
                public_key: num.to_be_bytes().repeat(8),
                ..Default::default()
            }),
            position,
            snr: self.snr.unwrap_or(0.0),
            last_heard: now(),
            hops_away: self.hops_away,
            via_mqtt: self.via_mqtt.unwrap_or(false),
            ..Default::default()
        })
    }
}

/// What kind of node a number is, on this radio.
fn kind(radio: &Radio, num: u32) -> Option<&'static str> {
    if num == NEIGHBOUR || num == REPEATER {
        Some("built_in")
    } else if radio.crowd.iter().any(|n| n.num == num) {
        Some(if crate::crowd::generated(num) {
            "crowd"
        } else {
            "made"
        })
    } else if radio.contacts.contains_key(&num) {
        Some("contact")
    } else {
        None
    }
}

/// A node as `/nodes` lists it.
pub fn shown(radio: &Radio, info: &pb::NodeInfo, kind: &str) -> Value {
    let user = info.user.as_ref();
    let name = |value: i32, of: &str| {
        meshctl_proto::descriptors()
            .get_enum_by_name(of)
            .and_then(|e| e.get_value(value))
            .map(|v| v.name().to_owned())
    };
    let position = info.position.as_ref();
    let degrees = |value: Option<i32>| value.map(|v| f64::from(v) / 1e7);
    json!({
        "id": format!("!{:08x}", info.num),
        "num": info.num,
        "origin": kind,
        "long_name": user.map(|u| u.long_name.clone()),
        "short_name": user.map(|u| u.short_name.clone()),
        "hw_model": user.and_then(|u| name(u.hw_model, "meshtastic.HardwareModel")),
        "role": user.and_then(|u| name(u.role, "meshtastic.Config.DeviceConfig.Role")),
        "hops_away": info.hops_away,
        "via_mqtt": info.via_mqtt,
        "snr": info.snr,
        "lat": position.and_then(|p| degrees(p.latitude_i)),
        "lon": position.and_then(|p| degrees(p.longitude_i)),
        "alt": position.and_then(|p| p.altitude),
        "favorite": radio.favorites.contains(&info.num),
    })
}

/// Every node the radio sees, but those a client had it forget.
pub fn all(radio: &Radio) -> Vec<Value> {
    let mut nodes = radio
        .configuration(0)
        .into_iter()
        .filter_map(|variant| match variant {
            pb::from_radio::PayloadVariant::NodeInfo(info) => Some(info),
            _ => None,
        });
    let mut out = Vec::new();
    // Its own node, first among them, is not one it sees.
    nodes.next();
    for info in nodes {
        if let Some(kind) = kind(radio, info.num) {
            out.push(shown(radio, &info, kind));
        }
    }
    out
}

/// The node an id names, `!1234abcd` or its number.
pub fn number(id: &str) -> Option<u32> {
    match id.strip_prefix('!') {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => id.parse().ok(),
    }
}

/// A node heard saying who it is, and where, as a real one is now and then.
fn announce(info: &pb::NodeInfo, events: &broadcast::Sender<Event>) {
    static NEXT_ID: AtomicU32 = AtomicU32::new(0x6000_0000);
    let hops = info.hops_away.unwrap_or(3).min(7);
    let heard = |port: PortNum, payload: Vec<u8>| MeshPacket {
        from: info.num,
        to: BROADCAST,
        channel: 0,
        id: fresh_id(&NEXT_ID),
        rx_time: Some(now()),
        rx_snr: info.snr,
        hop_limit: 7 - hops,
        hop_start: 7,
        via_mqtt: info.via_mqtt,
        payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
            portnum: port as i32,
            payload,
            ..Default::default()
        })),
        ..Default::default()
    };
    if let Some(user) = &info.user {
        let _ = events.send(Event::Heard(heard(
            PortNum::NodeinfoApp,
            user.encode_to_vec(),
        )));
    }
    if let Some(position) = &info.position {
        let _ = events.send(Event::Heard(heard(
            PortNum::PositionApp,
            position.encode_to_vec(),
        )));
    }
}

/// Makes a node; its id.
pub fn add(
    radio: &mut Radio,
    given: &Given,
    events: &broadcast::Sender<Event>,
) -> Result<String, String> {
    let num = (MADE..)
        .find(|num| kind(radio, *num).is_none() && !radio.removed.contains(num))
        .unwrap_or(MADE);
    let info = given.node(num)?;
    announce(&info, events);
    radio.crowd.push(info);
    Ok(format!("!{num:08x}"))
}

/// Has a node be as given, wholly: one of the crowd's or made, or a
/// client's contact, which then is heard as any other.
pub fn change(
    radio: &mut Radio,
    num: u32,
    given: &Given,
    events: &broadcast::Sender<Event>,
) -> Result<(), Refusal> {
    match kind(radio, num) {
        None => Err(Refusal::NotFound(format!("no node !{num:08x}"))),
        Some("built_in") => Err(Refusal::Invalid(
            "the neighbour and the repeater are built in: the radio's behaviour uses them".into(),
        )),
        Some(_) => {
            let info = given.node(num).map_err(Refusal::Invalid)?;
            announce(&info, events);
            radio.contacts.remove(&num);
            match radio.crowd.iter_mut().find(|n| n.num == num) {
                Some(kept) => *kept = info,
                None => radio.crowd.push(info),
            }
            Ok(())
        }
    }
}

/// Forgets a node.
pub fn remove(radio: &mut Radio, num: u32) -> Result<(), Refusal> {
    match kind(radio, num) {
        None => Err(Refusal::NotFound(format!("no node !{num:08x}"))),
        Some("built_in") => Err(Refusal::Invalid(
            "the neighbour and the repeater are built in: the radio's behaviour uses them".into(),
        )),
        Some(_) => {
            radio.crowd.retain(|n| n.num != num);
            radio.contacts.remove(&num);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_is_made_changed_and_forgotten() {
        let mut radio = Radio::new();
        let (events, mut heard) = broadcast::channel(16);
        let given = Given {
            long_name: Some("Nodo hecho".into()),
            short_name: Some("HECH".into()),
            role: Some("ROUTER".into()),
            hops_away: Some(2),
            lat: Some(43.36),
            lon: Some(-8.41),
            ..Given::default()
        };
        let id = add(&mut radio, &given, &events).unwrap();
        let num = number(&id).unwrap();
        // Heard saying who it is and where.
        assert!(matches!(heard.try_recv(), Ok(Event::Heard(_))));
        assert!(matches!(heard.try_recv(), Ok(Event::Heard(_))));
        let listed = all(&radio);
        let node = listed.iter().find(|n| n["num"] == num).unwrap();
        assert_eq!(node["origin"], "made");
        assert_eq!(node["role"], "ROUTER");
        assert_eq!(node["lat"], 43.36);
        let renamed = Given {
            long_name: Some("Otro".into()),
            ..Given::default()
        };
        change(&mut radio, num, &renamed, &events).unwrap();
        let node = all(&radio).into_iter().find(|n| n["num"] == num).unwrap();
        assert_eq!(node["long_name"], "Otro");
        // Wholly as given: no place now.
        assert!(node["lat"].is_null());
        remove(&mut radio, num).unwrap();
        assert!(all(&radio).iter().all(|n| n["num"] != num));
        assert!(matches!(remove(&mut radio, num), Err(Refusal::NotFound(_))));
        assert!(matches!(
            remove(&mut radio, NEIGHBOUR),
            Err(Refusal::Invalid(_))
        ));
    }

    #[test]
    fn what_a_node_is_given_wrong_is_said() {
        let wrong = |given: Given| given.node(1).unwrap_err();
        assert!(
            wrong(Given {
                role: Some("BOSS".into()),
                ..Given::default()
            })
            .contains("role")
        );
        assert!(
            wrong(Given {
                lat: Some(1.0),
                ..Given::default()
            })
            .contains("lat")
        );
        assert!(
            wrong(Given {
                short_name: Some("LARGO".into()),
                ..Given::default()
            })
            .contains("short_name")
        );
        assert!(
            wrong(Given {
                hops_away: Some(9),
                ..Given::default()
            })
            .contains("hops_away")
        );
    }
}
