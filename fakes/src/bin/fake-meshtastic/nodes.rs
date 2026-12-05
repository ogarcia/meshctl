// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The nodes the radio sees, as its file and the API give them: who each
//! is, how it is heard, and how it behaves. None is special: what answers,
//! what takes the radio's key, is each node's own. Made or changed, a node
//! is heard saying who it is and where, as a real one is; gone, a client
//! learns of it only when it reads the radio's nodes again, as a real radio
//! tells it nothing. The contacts a client added are listed too, to forget.

use crate::behaviour::{Answers, Origin, Peer};
use crate::radio::{BROADCAST, Event, Radio, fresh_id, me};
use meshctl_fakes::api::Refusal;
use meshctl_fakes::now;
use meshctl_proto::meshtastic::{self as pb, MeshPacket, PortNum, config, mesh_packet};
use prost::Message;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::AtomicU32;
use tokio::sync::broadcast;

/// Where the numbers of the nodes made without one start.
const MADE: u32 = 0x0e00_0000;

/// A node as the file and the API give it: who it is, how it is heard, how
/// it behaves.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Given {
    /// Its number, `!1234abcd`; the next free one if not given.
    pub id: Option<String>,
    pub long_name: Option<String>,
    pub short_name: Option<String>,
    /// As the protobufs name the models, `HELTEC_V3`.
    pub hw_model: Option<String>,
    /// As the protobufs name the roles, `CLIENT`.
    pub role: Option<String>,
    /// Whether it says nobody reads what is sent to it, as a repeater.
    pub unmessagable: Option<bool>,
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
    /// `always`, `sometimes` or `never`: as reached, or not.
    pub answers: Option<String>,
    /// Whether it keeps from answering the same too often.
    pub limits: Option<bool>,
    /// Whether it takes the radio's key as an admin key.
    pub admin: Option<bool>,
    /// `new`, or `old`: from before status messages.
    pub firmware: Option<String>,
    /// What it says of itself, its status message.
    pub status: Option<String>,
    /// The way to it a traceroute finds, node by node, by their ids; none,
    /// one the radio hears at each hop, or a hop not known.
    pub route: Option<Vec<String>>,
    /// The way back from it, node by node; none, the way there turned
    /// round.
    pub route_back: Option<Vec<String>>,
    /// Whether its traceroute answers tell the way back; not, as an
    /// incomplete trace.
    pub way_back: Option<bool>,
    /// When it was last heard: so long ago, as `10m` or `3d` (a `-` before
    /// it, or not), over `last_heard`, in seconds since the epoch; now if
    /// neither is given.
    pub heard: Option<String>,
    pub last_heard: Option<u32>,
    /// Its device's telemetry, as last heard: its battery, 0 to 101 (101,
    /// on power), and its voltage.
    pub battery: Option<u32>,
    pub voltage: Option<f32>,
    /// Its environment's telemetry, as last heard: in °C, %, hPa.
    pub temperature: Option<f32>,
    pub humidity: Option<f32>,
    pub pressure: Option<f32>,
    /// Whether the radio keeps it as a favourite, never dropped to make
    /// room; left as it is if not said, but on a node made.
    pub favorite: Option<bool>,
    /// Whether the radio ignores it, dropping what it hears from it; left as
    /// it is if not said, but on a node made.
    pub ignored: Option<bool>,
}

/// What a node is made of, field by field, as `/node/schema` says a file.
pub fn schema() -> Value {
    // What a field is for, beyond its name, shown as its hint: names kept
    // short, not to take two lines.
    let helped = |mut field: Value, help: &str| {
        field["help"] = help.into();
        field
    };
    let names = |name: &str| -> Vec<String> {
        meshctl_proto::descriptors()
            .get_enum_by_name(name)
            .map(|e| e.values().map(|v| v.name().to_owned()).collect())
            .unwrap_or_default()
    };
    let field = |key: &str, label: &str, kind: &str, default: Value| json!({"key": key, "label": label, "type": kind, "default": default, "secret": false, "repeated": false});
    let choice = |key: &str, label: &str, values: Vec<String>, default: &str| {
        let mut out = field(key, label, "enum", json!(default));
        out["values"] = values.into();
        out
    };
    let repeated = |mut field: Value| {
        field["repeated"] = true.into();
        field
    };
    let bulk = |mut field: Value| {
        field["bulk"] = true.into();
        field
    };
    let mut hops = helped(
        field("hops_away", "Hops away", "integer", Value::Null),
        "Empty, not known",
    );
    hops["min"] = 0.into();
    hops["max"] = 7.into();
    let words = |values: &[&str]| values.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
    json!({"fields": [
        helped(field("id", "Number", "string", json!("")), "As !1234abcd; empty, the next free one"),
        field("long_name", "Long name", "string", json!("")),
        field("short_name", "Short name", "string", json!("")),
        bulk(choice("hw_model", "Model", names("meshtastic.HardwareModel"), "UNSET")),
        bulk(choice("role", "Role", names("meshtastic.Config.DeviceConfig.Role"), "CLIENT")),
        bulk(field("unmessagable", "Reads no messages", "boolean", json!(false))),
        bulk(hops),
        bulk(field("via_mqtt", "Heard through MQTT", "boolean", json!(false))),
        bulk(field("snr", "SNR, in dB", "decimal", json!(0))),
        field("lat", "Latitude", "decimal", Value::Null),
        field("lon", "Longitude", "decimal", Value::Null),
        field("alt", "Altitude, in metres", "integer", Value::Null),
        bulk(choice("answers", "Answers what it is asked", words(&["always", "sometimes", "never"]), "always")),
        bulk(field("limits", "Keeps from answering too often", "boolean", json!(true))),
        bulk(field("admin", "Takes the radio's key as an admin key", "boolean", json!(false))),
        bulk(choice("firmware", "Firmware", words(&["new", "old"]), "new")),
        helped(field("status", "Status message", "string", json!("")), "What it says of itself"),
        bulk(helped(field("heard", "Last heard, ago", "string", json!("")), "So long ago, as 10m or 3d; empty, now; over last heard")),
        helped(field("last_heard", "Last heard", "integer", Value::Null), "Seconds since the epoch"),
        helped(field("battery", "Battery, in %", "integer", Value::Null), "As last told; 101, on power"),
        helped(field("voltage", "Voltage", "decimal", Value::Null), "As last told"),
        helped(field("temperature", "Temperature, in °C", "decimal", Value::Null), "As last told"),
        helped(field("humidity", "Humidity, in %", "decimal", Value::Null), "As last told"),
        helped(field("pressure", "Pressure, in hPa", "decimal", Value::Null), "As last told"),
        repeated(helped(field("route", "Traceroute route", "string", json!([])), "Node ids in order, !ffffffff not known; none, one heard at each hop")),
        repeated(helped(field("route_back", "Traceroute way back", "string", json!([])), "Node ids in order; none, the route turned round")),
        bulk(helped(field("way_back", "Traceroute tells the way back", "boolean", json!(true)), "Off, an incomplete trace")),
        bulk(helped(field("favorite", "Favourite", "boolean", json!(false)), "Never dropped to make room")),
        bulk(helped(field("ignored", "Ignored", "boolean", json!(false)), "What it says, dropped")),
    ]})
}

/// The node an id names, `!1234abcd` or its number.
pub fn number(id: &str) -> Option<u32> {
    match id.strip_prefix('!') {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => id.parse().ok(),
    }
}

impl Given {
    /// A node as this says it, with this number: what is not given, as a
    /// new node has it.
    pub fn peer(&self, num: u32) -> Result<Peer, String> {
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
        let answers = match &self.answers {
            Some(name) => Answers::named(name)
                .ok_or_else(|| format!("answers: always, sometimes or never, not {name}"))?,
            None => Answers::Always,
        };
        let old_firmware = match self.firmware.as_deref() {
            None | Some("new") => false,
            Some("old") => true,
            Some(other) => return Err(format!("firmware: new or old, not {other}")),
        };
        let last_heard = match self.heard.as_deref().map(str::trim) {
            Some(ago) if !ago.is_empty() => {
                let ago = meshctl_fakes::stories::duration(ago.trim_start_matches('-'))
                    .map_err(|wrong| format!("heard: {wrong}"))?;
                now().saturating_sub(u32::try_from(ago.as_secs()).unwrap_or(u32::MAX))
            }
            _ => self.last_heard.unwrap_or_else(now),
        };
        if self.battery.is_some_and(|battery| battery > 101) {
            return Err("battery: 0 to 101".into());
        }
        let device_metrics =
            (self.battery.is_some() || self.voltage.is_some()).then(|| pb::DeviceMetrics {
                battery_level: self.battery,
                voltage: self.voltage,
                ..Default::default()
            });
        let environment =
            (self.temperature.is_some() || self.humidity.is_some() || self.pressure.is_some())
                .then(|| pb::EnvironmentMetrics {
                    temperature: self.temperature,
                    relative_humidity: self.humidity,
                    barometric_pressure: self.pressure,
                    ..Default::default()
                });
        let info = pb::NodeInfo {
            num,
            user: Some(pb::User {
                id: format!("!{num:08x}"),
                long_name,
                short_name,
                hw_model: model as i32,
                role: role as i32,
                is_unmessagable: self.unmessagable.filter(|u| *u),
                // Made up, as all of it: no private key goes with it.
                public_key: num.to_be_bytes().repeat(8),
                ..Default::default()
            }),
            position,
            snr: self.snr.unwrap_or(0.0),
            last_heard,
            device_metrics,
            hops_away: self.hops_away,
            via_mqtt: self.via_mqtt.unwrap_or(false),
            is_ignored: self.ignored.unwrap_or(false),
            ..Default::default()
        };
        let status = self.status.clone().filter(|s| !s.trim().is_empty());
        if status.as_ref().is_some_and(|s| s.len() > 80) {
            return Err("status: 80 bytes at most".into());
        }
        let way = |key: &str, ids: &Option<Vec<String>>| -> Result<Option<Vec<u32>>, String> {
            let way = match ids {
                None => None,
                Some(ids) if ids.is_empty() => None,
                Some(ids) => Some(
                    ids.iter()
                        .map(|id| number(id).ok_or_else(|| format!("{key}: {id}, not a node's id")))
                        .collect::<Result<Vec<u32>, String>>()?,
                ),
            };
            if way.as_ref().is_some_and(|way| way.len() > 7) {
                return Err(format!("{key}: seven nodes at most"));
            }
            Ok(way)
        };
        let route = way("route", &self.route)?;
        let route_back = way("route_back", &self.route_back)?;
        Ok(Peer {
            answers,
            limits: self.limits.unwrap_or(true),
            admin: self.admin.unwrap_or(false),
            old_firmware,
            status,
            route,
            route_back,
            way_back: self.way_back.unwrap_or(true),
            environment,
            ..Peer::made(info)
        })
    }

    /// Has the radio keep the node as a favourite, or not, as said.
    fn mark(&self, radio: &mut Radio, num: u32) {
        match self.favorite {
            Some(true) => {
                radio.favorites.insert(num);
            }
            Some(false) => {
                radio.favorites.remove(&num);
            }
            None => {}
        }
    }
}

/// A node as `/nodes` lists it, and as a file and the API give it: every
/// field `Given` has, and its `origin` and `num`.
pub fn shown(radio: &Radio, peer: Option<&Peer>, info: &pb::NodeInfo, origin: &str) -> Value {
    let user = info.user.as_ref();
    let name = |value: i32, of: &str| {
        meshctl_proto::descriptors()
            .get_enum_by_name(of)
            .and_then(|e| e.get_value(value))
            .map(|v| v.name().to_owned())
    };
    let position = info.position.as_ref();
    let degrees = |value: Option<i32>| value.map(|v| f64::from(v) / 1e7);
    let mut out = json!({
        "id": format!("!{:08x}", info.num),
        "num": info.num,
        "origin": origin,
        "long_name": user.map(|u| u.long_name.clone()),
        "short_name": user.map(|u| u.short_name.clone()),
        "hw_model": user.and_then(|u| name(u.hw_model, "meshtastic.HardwareModel")),
        "role": user.and_then(|u| name(u.role, "meshtastic.Config.DeviceConfig.Role")),
        "unmessagable": user.and_then(|u| u.is_unmessagable).unwrap_or(false),
        "hops_away": info.hops_away,
        "via_mqtt": info.via_mqtt,
        "snr": info.snr,
        "lat": position.and_then(|p| degrees(p.latitude_i)),
        "lon": position.and_then(|p| degrees(p.longitude_i)),
        "alt": position.and_then(|p| p.altitude),
        "favorite": radio.favorites.contains(&info.num),
        "ignored": info.is_ignored,
        "last_heard": info.last_heard,
        "battery": info.device_metrics.and_then(|m| m.battery_level),
        "voltage": info.device_metrics.and_then(|m| m.voltage),
    });
    if let Some(peer) = peer {
        out["answers"] = peer.answers.name().into();
        out["limits"] = peer.limits.into();
        out["admin"] = peer.admin.into();
        out["firmware"] = if peer.old_firmware { "old" } else { "new" }.into();
        out["status"] = peer.status.clone().into();
        let environment = peer.environment.as_ref();
        out["temperature"] = environment.and_then(|e| e.temperature).into();
        out["humidity"] = environment.and_then(|e| e.relative_humidity).into();
        out["pressure"] = environment.and_then(|e| e.barometric_pressure).into();
        let ids = |way: &Option<Vec<u32>>| -> Value {
            way.as_ref()
                .map(|way| {
                    way.iter()
                        .map(|num| format!("!{num:08x}"))
                        .collect::<Vec<_>>()
                })
                .into()
        };
        out["route"] = ids(&peer.route);
        out["route_back"] = ids(&peer.route_back);
        out["way_back"] = peer.way_back.into();
    }
    out
}

/// A node as a file gives it again: what `shown` says of it that `Given`
/// takes, nothing not set.
pub fn given(radio: &Radio, peer: &Peer) -> Value {
    let mut node = shown(radio, Some(peer), &peer.info, "made");
    if let Some(fields) = node.as_object_mut() {
        fields.remove("num");
        fields.remove("origin");
        // A favourite, or one ignored, said only if so.
        for key in ["favorite", "ignored"] {
            if fields.get(key) == Some(&Value::Bool(false)) {
                fields.remove(key);
            }
        }
        fields.retain(|_, value| !value.is_null());
    }
    node
}

/// Every node the radio sees, but those a client had it forget; and the
/// contacts a client added.
pub fn all(radio: &Radio) -> Vec<Value> {
    let mut out: Vec<Value> = radio
        .nodes
        .iter()
        .filter(|peer| !radio.removed.contains(&peer.num()))
        .map(|peer| {
            let origin = match peer.origin {
                Origin::Made => "made",
                Origin::Crowd => "crowd",
                Origin::Heard => "heard",
            };
            shown(radio, Some(peer), &peer.info, origin)
        })
        .collect();
    out.extend(
        radio
            .contacts
            .iter()
            .filter(|(num, _)| !radio.removed.contains(num))
            .map(|(num, user)| {
                let info = pb::NodeInfo {
                    num: *num,
                    user: Some(user.clone()),
                    ..Default::default()
                };
                shown(radio, None, &info, "added")
            }),
    );
    out
}

/// A node heard saying who it is, where, and what it says of itself, as a
/// real one is now and then.
fn announce(peer: &Peer, events: &broadcast::Sender<Event>) {
    let info = &peer.info;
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
    if let Some(status) = &peer.status {
        let said = pb::StatusMessage {
            status: status.clone(),
        };
        let _ = events.send(Event::Heard(heard(
            PortNum::NodeStatusApp,
            said.encode_to_vec(),
        )));
    }
}

/// Whether a number is taken: the radio's own, a node's, a contact's.
fn taken(radio: &Radio, num: u32) -> bool {
    num == me()
        || num == BROADCAST
        || radio.peer(num).is_some()
        || radio.contacts.contains_key(&num)
}

/// The number a node is given, or the next free one.
fn number_for(radio: &Radio, given: &Given) -> Result<u32, String> {
    match &given.id {
        Some(id) => {
            let num = number(id).ok_or_else(|| format!("id: not a node's number: {id}"))?;
            if taken(radio, num) {
                return Err(format!("id: !{num:08x} is taken"));
            }
            Ok(num)
        }
        // Spread over the three bytes its colour comes from, as a real
        // node's number is: an odd number times a count, one to one.
        None => Ok((0u32..)
            .map(|k| MADE | (k.wrapping_mul(0x009e_3779).wrapping_add(0x003c_5a3c) & 0x00ff_ffff))
            .find(|num| !taken(radio, *num) && !radio.removed.contains(num))
            .unwrap_or(MADE)),
    }
}

/// The nodes a file gives, in place of those the radio has.
pub fn from_file(radio: &mut Radio, nodes: &[Given]) -> Result<(), String> {
    radio.nodes.clear();
    for (at, given) in nodes.iter().enumerate() {
        let num = number_for(radio, given).map_err(|why| format!("fake.node[{at}]: {why}"))?;
        let peer = given
            .peer(num)
            .map_err(|why| format!("fake.node[{at}]: {why}"))?;
        given.mark(radio, num);
        radio.nodes.push(peer);
    }
    Ok(())
}

/// Makes a node; its id.
pub fn add(
    radio: &mut Radio,
    given: &Given,
    events: &broadcast::Sender<Event>,
) -> Result<String, String> {
    let num = number_for(radio, given)?;
    let peer = given.peer(num)?;
    // Heard as it is made: room for it as the firmware makes some.
    if !radio.make_room(false) {
        return Err(format!(
            "its node list is full, {} nodes, none of them to make room of",
            radio.node_cap()
        ));
    }
    announce(&peer, events);
    given.mark(radio, num);
    radio.nodes.push(peer);
    Ok(format!("!{num:08x}"))
}

/// Has a node be as given, wholly, but its number: one the radio sees, or a
/// client's contact, which then is one it sees.
pub fn change(
    radio: &mut Radio,
    num: u32,
    given: &Given,
    events: &broadcast::Sender<Event>,
) -> Result<(), Refusal> {
    if let Some(id) = &given.id
        && number(id) != Some(num)
    {
        return Err(Refusal::Invalid(
            "id: a node's number does not change".into(),
        ));
    }
    let mut peer = given.peer(num).map_err(Refusal::Invalid)?;
    if radio.peer(num).is_none() {
        if radio.contacts.remove(&num).is_none() {
            return Err(Refusal::NotFound(format!("no node !{num:08x}")));
        }
        announce(&peer, events);
        given.mark(radio, num);
        radio.nodes.push(peer);
        return Ok(());
    }
    given.mark(radio, num);
    if let Some(kept) = radio.peer_mut(num) {
        // Its origin, and what its admin changed, are its own still; and
        // whether ignored, if not said.
        peer.origin = kept.origin;
        if given.ignored.is_none() {
            peer.info.is_ignored = kept.info.is_ignored;
        }
        peer.settings = kept.settings.take().map(|mut settings| {
            settings.owner = peer.info.user.clone().unwrap_or_default();
            settings
        });
        announce(&peer, events);
        *kept = peer;
    }
    Ok(())
}

/// Forgets a node.
pub fn remove(radio: &mut Radio, num: u32) -> Result<(), Refusal> {
    let before = radio.nodes.len();
    radio.nodes.retain(|peer| peer.num() != num);
    if radio.nodes.len() == before && radio.contacts.remove(&num).is_none() {
        return Err(Refusal::NotFound(format!("no node !{num:08x}")));
    }
    Ok(())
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
            admin: Some(true),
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
        assert_eq!(node["admin"], true);
        assert_eq!(node["lat"], 43.36);
        let renamed = Given {
            long_name: Some("Otro".into()),
            answers: Some("never".into()),
            ..Given::default()
        };
        change(&mut radio, num, &renamed, &events).unwrap();
        let node = all(&radio).into_iter().find(|n| n["num"] == num).unwrap();
        assert_eq!(node["long_name"], "Otro");
        assert_eq!(node["answers"], "never");
        // Wholly as given: no place now, no admin key.
        assert!(node["lat"].is_null());
        assert_eq!(node["admin"], false);
        remove(&mut radio, num).unwrap();
        assert!(all(&radio).iter().all(|n| n["num"] != num));
        assert!(matches!(remove(&mut radio, num), Err(Refusal::NotFound(_))));
        // It starts with none.
        assert!(Radio::new().nodes.is_empty());
    }

    #[test]
    fn a_node_is_made_a_favourite_or_ignored_and_kept_so() {
        let mut radio = Radio::new();
        let (events, _heard) = broadcast::channel(16);
        let given = Given {
            favorite: Some(true),
            ignored: Some(true),
            ..Given::default()
        };
        let num = number(&add(&mut radio, &given, &events).unwrap()).unwrap();
        assert!(radio.favorites.contains(&num));
        assert!(radio.peer(num).unwrap().info.is_ignored);
        let node = all(&radio).into_iter().find(|n| n["num"] == num).unwrap();
        assert_eq!(
            (&node["favorite"], &node["ignored"]),
            (&json!(true), &json!(true))
        );
        // Changed with neither said: both as they were.
        change(&mut radio, num, &Given::default(), &events).unwrap();
        assert!(radio.favorites.contains(&num));
        assert!(radio.peer(num).unwrap().info.is_ignored);
        // A file gives them only if so.
        assert_eq!(given_back(&radio, num)["favorite"], true);
        let undone = Given {
            favorite: Some(false),
            ignored: Some(false),
            ..Given::default()
        };
        change(&mut radio, num, &undone, &events).unwrap();
        assert!(!radio.favorites.contains(&num));
        assert!(!radio.peer(num).unwrap().info.is_ignored);
        assert!(given_back(&radio, num).get("favorite").is_none());
        assert!(given_back(&radio, num).get("ignored").is_none());
    }

    fn given_back(radio: &Radio, num: u32) -> Value {
        given(radio, radio.peer(num).unwrap())
    }

    #[test]
    fn a_node_can_be_given_its_number() {
        let mut radio = Radio::new();
        let (events, _heard) = broadcast::channel(16);
        let given = Given {
            id: Some("!0000beef".into()),
            ..Given::default()
        };
        assert_eq!(add(&mut radio, &given, &events).unwrap(), "!0000beef");
        assert!(
            add(&mut radio, &given, &events)
                .unwrap_err()
                .contains("taken")
        );
    }

    #[test]
    fn what_a_node_is_given_wrong_is_said() {
        let wrong = |given: Given| given.peer(1).unwrap_err();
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
        assert!(
            wrong(Given {
                answers: Some("maybe".into()),
                ..Given::default()
            })
            .contains("answers")
        );
        assert!(
            wrong(Given {
                firmware: Some("ancient".into()),
                ..Given::default()
            })
            .contains("firmware")
        );
    }
}
