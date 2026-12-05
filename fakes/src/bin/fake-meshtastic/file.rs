// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The node's file: a TOML in the shape of what the official Meshtastic CLI
//! exports (`--export-config`, a YAML, turned into TOML by any tool), its
//! keys as the CLI takes them back, and a `[fake]` section of what only a
//! pretend radio has. Each part given is laid over the radio's own, as the
//! CLI's `--configure` lays it over a real one's; the rest stays.

use crate::radio::Radio;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use meshctl_proto::meshtastic::{self as pb, ChannelSet, channel, config};
use prost::Message;
use prost_reflect::{DynamicMessage, MessageDescriptor, ReflectMessage, Value};
use serde::Deserialize;
use std::collections::BTreeMap;

/// A node's file, as read.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeFile {
    /// Its long name.
    pub owner: Option<String>,
    /// Its short name.
    #[serde(alias = "ownerShort")]
    pub owner_short: Option<String>,
    /// Its channels, and its LoRa, as the apps share them
    /// (`https://meshtastic.org/e/#…`).
    #[serde(alias = "channelUrl")]
    pub channel_url: Option<String>,
    /// The canned messages, one after another, split by `|`.
    pub canned_messages: Option<String>,
    /// The ringtone, in RTTTL.
    pub ringtone: Option<String>,
    /// Where it is, fixed.
    pub location: Option<Location>,
    /// Sections of its settings, by name: `device`, `lora`, `position`…
    pub config: Option<toml::Table>,
    /// Sections of its modules' settings, by name: `mqtt`, `telemetry`…
    pub module_config: Option<toml::Table>,
    /// What only a pretend radio has.
    #[serde(default)]
    pub fake: Fake,
}

/// Where a node is, fixed: missing figures are naught, as the CLI takes
/// them.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Location {
    #[serde(default)]
    pub lat: f64,
    #[serde(default)]
    pub lon: f64,
    #[serde(default)]
    pub alt: i32,
}

/// What only a pretend radio has.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fake {
    /// The port its clients reach it on.
    pub port: Option<u16>,
    /// The port its API listens on: the one after its own if not given; 0,
    /// none.
    pub api: Option<u16>,
    /// Where its API listens: on this machine only, unless told, as
    /// `0.0.0.0` for every address.
    pub listen: Option<std::net::IpAddr>,
    /// Whether it serves one client at a time, as a real radio's TCP API
    /// does: one connecting closes the one before. Off unless set, for
    /// meshctl and an app, or a panel, to share it at once.
    pub one_client: Option<bool>,
    /// How many nodes its node list holds, its own among them, over its
    /// board's (200 a Heltec V3's, as the firmware has it); 0, its board's.
    pub max_nodes: Option<usize>,
    /// The MQTT broker what its clients write on a channel with its uplink
    /// on may be published to, by its host (or host and port), only while
    /// its MQTT module's is that one: named, not just on, as a file copied
    /// to another, or its module set to another broker, publishes nothing.
    /// Empty, nowhere.
    pub mqtt_uplink: Option<String>,
    /// Its node number, as `!deadbeef`, as it starts: a ship's, as its
    /// name, if left out.
    pub id: Option<String>,
    /// What it is at random as it starts: its `id`, its `name` (long and
    /// short, as a crowd's nodes are named, over `owner`), or both.
    pub random: Option<Vec<String>>,
    /// Its model, by name, as `HELTEC_V3`.
    pub hw_model: Option<String>,
    /// The firmware it says it runs.
    pub firmware: Option<String>,
    /// What is done to it as it starts, before any client is there: each
    /// an action, as the API takes it, `action` its name.
    #[serde(default)]
    pub start: Vec<toml::Table>,
    /// A directory of scenarios as files, each a TOML, besides those it
    /// brings; where this file is, if not whole.
    pub scenarios: Option<std::path::PathBuf>,
    /// The nodes it sees, `[[fake.node]]` each; none if left out, as it
    /// starts empty (the `lab` scenario brings a few).
    pub node: Option<Vec<crate::nodes::Given>>,
}

/// A node number as a file gives it, `!deadbeef` or `deadbeef`: none the
/// firmware keeps for itself, 0 to 3 and everyone's.
pub fn node_num(given: &str) -> Result<u32, String> {
    let hex = given.trim().trim_start_matches('!');
    let num = u32::from_str_radix(hex, 16)
        .ok()
        .filter(|_| (1..=8).contains(&hex.len()))
        .ok_or(format!("fake.id: {given}? a node number, as !deadbeef"))?;
    if num <= 3 || num == u32::MAX {
        return Err(format!("fake.id: {given} is the firmware's own"));
    }
    Ok(num)
}

impl NodeFile {
    /// Its node number, if its file gives one: empty, none.
    fn given_id(&self) -> Option<&str> {
        self.fake.id.as_deref().filter(|id| !id.trim().is_empty())
    }

    /// What it is to be at random as it starts.
    pub fn at_random(&self) -> Result<meshctl_fakes::names::AtRandom, String> {
        meshctl_fakes::names::AtRandom::listed(self.fake.random.as_deref().unwrap_or_default())
    }

    /// Its node number as it starts: at random if told, its file's, or a
    /// ship's, the port's if stable.
    pub fn starting_num(&self, stable: Option<u16>) -> Result<u32, String> {
        use meshctl_fakes::names;
        if self.at_random()?.id {
            return Ok(names::a_number());
        }
        match self.given_id() {
            Some(id) => node_num(id),
            None => Ok(stable.map_or_else(names::a_ship, names::ship_on).num),
        }
    }

    /// Lays the file over a radio, in the order the CLI does: its owner,
    /// its channels, its canned messages and ringtone, where it is, then
    /// its settings, which win over the LoRa its channels came with.
    pub fn apply(&self, radio: &mut Radio) -> Result<(), String> {
        if let Some(name) = &self.owner {
            radio.owner.long_name.clone_from(name);
        }
        if let Some(name) = &self.owner_short {
            radio.owner.short_name.clone_from(name);
        }
        if let Some(url) = &self.channel_url {
            channels(radio, url)?;
        }
        if let Some(messages) = &self.canned_messages {
            radio.canned_messages.clone_from(messages);
        }
        if let Some(ringtone) = &self.ringtone {
            radio.ringtone.clone_from(ringtone);
        }
        if let Some(location) = &self.location
            && (location.lat != 0.0 || location.lon != 0.0 || location.alt != 0)
        {
            radio.fixed = Some(pb::Position {
                latitude_i: Some(scaled(location.lat)),
                longitude_i: Some(scaled(location.lon)),
                altitude: Some(location.alt),
                ..Default::default()
            });
            radio.fix(true);
        }
        if let Some(sections) = &self.config {
            lay(&mut radio.configs, "meshtastic.Config", "config", sections)?;
        }
        if let Some(sections) = &self.module_config {
            lay(
                &mut radio.modules,
                "meshtastic.ModuleConfig",
                "module_config",
                sections,
            )?;
        }
        // What it is as it starts, the same, or nothing changes.
        if let Some(id) = self.given_id()
            && !radio.at_random.id
            && node_num(id)? != crate::radio::me()
        {
            return Err(format!(
                "fake.id: only as it starts; it is !{:08x}",
                crate::radio::me()
            ));
        }
        if self.fake.random.is_some() && self.at_random()? != radio.at_random {
            return Err("fake.random: only as it starts".into());
        }
        if let Some(max) = self.fake.max_nodes {
            if max != 0 && !(2..=10_000).contains(&max) {
                return Err(format!(
                    "fake.max_nodes: 2 to 10000, or 0 for its board's, not {max}"
                ));
            }
            radio.max_nodes = (max != 0).then_some(max);
        }
        if let Some(named) = &self.fake.mqtt_uplink {
            radio.set_uplink(Some(named.clone()));
        }
        if let Some(model) = &self.fake.hw_model {
            let model = pb::HardwareModel::from_str_name(model)
                .ok_or_else(|| format!("fake.hw_model: no such model: {model}"))?;
            radio.owner.hw_model = model as i32;
        }
        if let Some(nodes) = &self.fake.node {
            crate::nodes::from_file(radio, nodes)?;
        }
        if let Some(firmware) = &self.fake.firmware {
            radio.firmware.clone_from(firmware);
        }
        Ok(())
    }
}

/// The node a radio is, as its file says it: what it is set to, in the
/// shape the CLI exports, the sections with nothing set left out as it
/// leaves them; its secrets (keys, passwords, its channels' link) only if
/// asked for. `ports` are the ones it was started with.
pub fn export(radio: &Radio, secrets: bool, ports: (u16, Option<u16>)) -> serde_json::Value {
    use serde_json::{Map, Value, json};
    let mut file = Map::new();
    file.insert("owner".into(), radio.owner.long_name.clone().into());
    file.insert("owner_short".into(), radio.owner.short_name.clone().into());
    if secrets {
        file.insert("channel_url".into(), channel_url(radio).into());
    }
    if !radio.canned_messages.is_empty() {
        file.insert(
            "canned_messages".into(),
            radio.canned_messages.clone().into(),
        );
    }
    if !radio.ringtone.is_empty() {
        file.insert("ringtone".into(), radio.ringtone.clone().into());
    }
    if let Some(fixed) = radio.fixed {
        let degrees = |value: Option<i32>| f64::from(value.unwrap_or(0)) / 1e7;
        file.insert(
            "location".into(),
            json!({
                "lat": degrees(fixed.latitude_i),
                "lon": degrees(fixed.longitude_i),
                "alt": fixed.altitude.unwrap_or(0),
            }),
        );
    }
    file.insert(
        "config".into(),
        sections(&radio.configs, "meshtastic.Config", secrets).into(),
    );
    file.insert(
        "module_config".into(),
        sections(&radio.modules, "meshtastic.ModuleConfig", secrets).into(),
    );
    let mut fake = Map::new();
    fake.insert("port".into(), ports.0.into());
    if let Some(api) = ports.1 {
        fake.insert("api".into(), api.into());
    }
    // Its number, as it started, but at random: so again, as copied.
    if !radio.at_random.id {
        fake.insert("id".into(), format!("!{:08x}", crate::radio::me()).into());
    }
    if let Some(list) = radio.at_random.list() {
        fake.insert("random".into(), list.into());
    }
    if let Ok(model) = pb::HardwareModel::try_from(radio.owner.hw_model) {
        fake.insert("hw_model".into(), model.as_str_name().into());
    }
    if let Some(max) = radio.max_nodes {
        fake.insert("max_nodes".into(), max.into());
    }
    if let Some(named) = &radio.mqtt_uplink {
        fake.insert("mqtt_uplink".into(), named.clone().into());
    }
    fake.insert("firmware".into(), radio.firmware.clone().into());
    // Its nodes, but the crowd's, which the scenario makes again.
    fake.insert(
        "node".into(),
        radio
            .nodes
            .iter()
            .filter(|peer| peer.origin == crate::behaviour::Origin::Made)
            .map(|peer| crate::nodes::given(radio, peer))
            .collect::<Vec<_>>()
            .into(),
    );
    file.insert("fake".into(), Value::Object(fake));
    Value::Object(file)
}

/// The link to a radio's channels, as the apps share them all: each on, in
/// order, with its LoRa.
pub fn channel_url(radio: &Radio) -> String {
    let lora = match radio
        .configs
        .get("lora")
        .and_then(|c| c.payload_variant.clone())
    {
        Some(config::PayloadVariant::Lora(lora)) => Some(lora),
        _ => None,
    };
    let set = ChannelSet {
        settings: radio
            .channels
            .values()
            .filter(|channel| channel.role != channel::Role::Disabled as i32)
            .filter_map(|channel| channel.settings.clone())
            .collect(),
        lora_config: lora,
    };
    format!(
        "https://meshtastic.org/e/#{}",
        URL_SAFE_NO_PAD.encode(set.encode_to_vec())
    )
}

/// Sections as the CLI exports them, by their field's name: their fields in
/// camel case, those not set left out, bytes marked `base64:`, secrets only
/// if asked for; a section with nothing set, not at all.
fn sections<M: Message>(
    parts: &BTreeMap<String, M>,
    carrier: &str,
    secrets: bool,
) -> serde_json::Map<String, serde_json::Value> {
    use serde_json::Value;
    let carrier = meshctl_proto::descriptors()
        .get_message_by_name(carrier)
        .expect("described");
    let mut out = serde_json::Map::new();
    for (name, kept) in parts {
        let Ok(whole) = DynamicMessage::decode(carrier.clone(), kept.encode_to_vec().as_slice())
        else {
            continue;
        };
        let Some(field) = carrier.get_field_by_name(name) else {
            continue;
        };
        let Some(part) = whole.get_field(&field).as_message().cloned() else {
            continue;
        };
        let Ok(Value::Object(mut fields)) = serde_json::to_value(&part) else {
            continue;
        };
        for inner in part.descriptor().fields() {
            let key = inner.json_name();
            if !secrets && crate::schema::said(&inner).secret {
                fields.remove(key);
                continue;
            }
            if inner.kind() == prost_reflect::Kind::Bytes
                && let Some(value) = fields.get_mut(key)
            {
                mark(value);
            }
        }
        if !fields.is_empty() {
            out.insert(field.json_name().to_owned(), Value::Object(fields));
        }
    }
    out
}

/// Bytes, as base64, marked `base64:` as the CLI marks them.
fn mark(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => *text = format!("base64:{text}"),
        serde_json::Value::Array(items) => items.iter_mut().for_each(mark),
        _ => {}
    }
}

/// Degrees as a position keeps them, in units of 1e-7.
#[allow(clippy::cast_possible_truncation)]
fn scaled(degrees: f64) -> i32 {
    (degrees * 1e7).round() as i32
}

/// Its channels from a link, one after another from the primary, the rest
/// off; and the LoRa it came with.
fn channels(radio: &mut Radio, url: &str) -> Result<(), String> {
    let wrong = || format!("channel_url: not a link to channels: {url}");
    let (_, data) = url.split_once('#').ok_or_else(wrong)?;
    let data = data
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_");
    let bytes = URL_SAFE_NO_PAD.decode(data).map_err(|_| wrong())?;
    let set = ChannelSet::decode(bytes.as_slice()).map_err(|_| wrong())?;
    if set.settings.is_empty() || set.settings.len() > 8 {
        return Err(wrong());
    }
    for index in 0..8 {
        let settings = set.settings.get(index as usize).cloned();
        let role = match (index, &settings) {
            (_, None) => channel::Role::Disabled,
            (0, _) => channel::Role::Primary,
            _ => channel::Role::Secondary,
        };
        radio.channels.insert(
            index,
            pb::Channel {
                index,
                role: role as i32,
                settings,
            },
        );
    }
    if let Some(lora) = set.lora_config {
        radio.configs.insert(
            "lora".into(),
            pb::Config {
                payload_variant: Some(config::PayloadVariant::Lora(lora)),
            },
        );
    }
    Ok(())
}

/// Lays sections over the radio's own, field by field: each part, a message
/// in `carrier`'s oneof, named as its field is, in snake or camel case.
fn lay<M: Message + Default>(
    parts: &mut BTreeMap<String, M>,
    carrier: &str,
    whose: &str,
    sections: &toml::Table,
) -> Result<(), String> {
    let carrier = meshctl_proto::descriptors()
        .get_message_by_name(carrier)
        .expect("described");
    for (name, given) in sections {
        let field = field_named(&carrier, name)
            .filter(|field| field.containing_oneof().is_some())
            .ok_or_else(|| format!("{whose}.{name}: no such section"))?;
        let prost_reflect::Kind::Message(part) = field.kind() else {
            return Err(format!("{whose}.{name}: no such section"));
        };
        let toml::Value::Table(given) = given else {
            return Err(format!("{whose}.{name}: not a table"));
        };
        let new = DynamicMessage::deserialize(part.clone(), toml::Value::Table(unprefixed(given)))
            .map_err(|error| format!("{whose}.{name}: {error}"))?;
        // What the radio has in it, so that what is not given stays.
        let mut whole = parts
            .get(field.name())
            .map(|kept| DynamicMessage::decode(carrier.clone(), kept.encode_to_vec().as_slice()))
            .transpose()
            .map_err(|error| format!("{whose}.{name}: {error}"))?
            .unwrap_or_else(|| DynamicMessage::new(carrier.clone()));
        let mut kept = match whole.get_field(&field).as_message() {
            Some(kept) => kept.clone(),
            None => DynamicMessage::new(part.clone()),
        };
        for key in given.keys() {
            let inner = field_named(&part, key)
                .ok_or_else(|| format!("{whose}.{name}.{key}: no such setting"))?;
            kept.set_field(&inner, new.get_field(&inner).into_owned());
        }
        whole.set_field(&field, Value::Message(kept));
        let message = M::decode(whole.encode_to_vec().as_slice())
            .map_err(|error| format!("{whose}.{name}: {error}"))?;
        parts.insert(field.name().to_owned(), message);
    }
    Ok(())
}

/// A message's field by its name or its JSON name, as the CLI takes either.
fn field_named(message: &MessageDescriptor, name: &str) -> Option<prost_reflect::FieldDescriptor> {
    message
        .get_field_by_name(name)
        .or_else(|| message.get_field_by_json_name(name))
}

/// A table with its keys, as the CLI marks them, of `base64:` taken off:
/// protobuf's JSON, which reads it, has them bare.
fn unprefixed(table: &toml::Table) -> toml::Table {
    fn bare(value: &toml::Value) -> toml::Value {
        match value {
            toml::Value::String(text) => {
                toml::Value::String(text.strip_prefix("base64:").unwrap_or(text).to_owned())
            }
            toml::Value::Array(items) => toml::Value::Array(items.iter().map(bare).collect()),
            toml::Value::Table(table) => toml::Value::Table(unprefixed(table)),
            other => other.clone(),
        }
    }
    table
        .iter()
        .map(|(key, value)| (key.clone(), bare(value)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Radio, String> {
        let file: NodeFile = toml::from_str(text).map_err(|e| e.to_string())?;
        let mut radio = Radio::new();
        file.apply(&mut radio)?;
        Ok(radio)
    }

    fn lora(radio: &Radio) -> config::LoRaConfig {
        match &radio.configs["lora"].payload_variant {
            Some(config::PayloadVariant::Lora(lora)) => lora.clone(),
            _ => panic!("no LoRa"),
        }
    }

    #[test]
    fn an_export_turned_into_toml_is_laid_over_the_radio() {
        let radio = read(
            r#"
owner = "Usuario"
owner_short = "USR1"
canned_messages = "Hola|Adiós"
ringtone = "24:d=32,o=5,b=565:f6"

[location]
lat = 43.33
lon = -8.46
alt = 153

[config.lora]
modemPreset = "NARROW_FAST"
region = "EU_N_868"
hopLimit = 5
txEnabled = false

[config.device]
role = "CLIENT_BASE"

[config.security]
adminKey = ["base64:qkeQASRxoD4uM0VocZ7y9NY7K/hVbsHK7vvXRJNE62w="]

[module_config.mqtt]
enabled = true

[module_config.mqtt.mapReportSettings]
positionPrecision = 13

[fake]
hw_model = "TRACKER_T1000_E"
firmware = "2.7.15"
"#,
        )
        .unwrap();
        assert_eq!(radio.owner.long_name, "Usuario");
        assert_eq!(radio.owner.short_name, "USR1");
        assert_eq!(radio.canned_messages, "Hola|Adiós");
        assert_eq!(radio.ringtone, "24:d=32,o=5,b=565:f6");
        assert_eq!(radio.fixed.unwrap().latitude_i, Some(433_300_000));
        let lora = lora(&radio);
        assert_eq!(
            lora.modem_preset,
            config::lo_ra_config::ModemPreset::NarrowFast as i32
        );
        assert_eq!(lora.region, config::lo_ra_config::RegionCode::EuN868 as i32);
        assert_eq!(lora.hop_limit, 5);
        // Set off, over the radio's own on.
        assert!(!lora.tx_enabled);
        // Not given, as the radio had it.
        assert!(lora.use_preset);
        let Some(config::PayloadVariant::Security(security)) =
            &radio.configs["security"].payload_variant
        else {
            panic!("no security");
        };
        assert_eq!(security.admin_key[0].len(), 32);
        assert_eq!(
            radio.owner.hw_model,
            pb::HardwareModel::TrackerT1000E as i32
        );
        assert_eq!(radio.firmware, "2.7.15");
    }

    #[test]
    fn the_example_is_a_node() {
        let text = include_str!("../../../examples/meshtastic.toml");
        let radio = read(text).unwrap();
        let file: NodeFile = toml::from_str(text).unwrap();
        let start = meshctl_fakes::scenarios::lines(
            crate::scenarios::SCENARIOS,
            crate::scenarios::COMMANDS,
            &file.fake.start,
        )
        .unwrap();
        // Nothing done as it starts: its crowd and `lab` left commented.
        assert!(start.is_empty());
        assert_eq!(radio.owner.short_name, "LAB1");
        assert_eq!(radio.nodes.len(), 2);
        assert!(radio.nodes[0].admin);
        assert_eq!(radio.nodes[1].answers, crate::behaviour::Answers::Never);
        assert_eq!(radio.channels[&1].settings.as_ref().unwrap().name, "Lab");
        assert_eq!(radio.firmware, "2.7.15.fake");
    }

    #[test]
    fn a_radio_is_exported_as_its_file_and_read_back() {
        let radio = read(include_str!("../../../examples/meshtastic.toml")).unwrap();
        let file = export(&radio, true, (4403, Some(7435)));
        assert_eq!(file["owner_short"], "LAB1");
        // LONG_FAST, naught, is left out, as the CLI leaves it.
        assert_eq!(file["config"]["lora"]["region"], "EU_868");
        assert!(
            file["config"]["security"]["adminKey"][0]
                .as_str()
                .unwrap()
                .starts_with("base64:")
        );
        assert_eq!(file["location"]["lat"], 43.3623);
        // Read back, the very same radio.
        let again: NodeFile = serde_json::from_value(file.clone()).unwrap();
        let mut back = Radio::new();
        again.apply(&mut back).unwrap();
        assert_eq!(export(&back, true, (4403, Some(7435))), file);
        // Without its secrets, none of them.
        let bare = export(&radio, false, (4403, None));
        assert!(bare.get("channel_url").is_none());
        assert!(bare["config"]["network"].get("wifiPsk").is_none());
        assert!(bare["module_config"]["mqtt"].get("password").is_none());
        // An admin key is a public one: no secret.
        assert!(bare["config"]["security"].get("adminKey").is_some());
    }

    #[test]
    fn its_channels_come_from_their_link() {
        let set = ChannelSet {
            settings: vec![
                pb::ChannelSettings {
                    psk: vec![1],
                    ..Default::default()
                },
                pb::ChannelSettings {
                    psk: vec![1],
                    name: "Iberia".into(),
                    ..Default::default()
                },
            ],
            lora_config: Some(config::LoRaConfig {
                use_preset: true,
                hop_limit: 5,
                ..Default::default()
            }),
        };
        let url = format!(
            "https://meshtastic.org/e/#{}",
            URL_SAFE_NO_PAD.encode(set.encode_to_vec())
        );
        let radio = read(&format!("channel_url = \"{url}\"")).unwrap();
        assert_eq!(radio.channels[&0].role, channel::Role::Primary as i32);
        assert_eq!(radio.channels[&1].settings.as_ref().unwrap().name, "Iberia");
        assert_eq!(radio.channels[&2].role, channel::Role::Disabled as i32);
        assert_eq!(lora(&radio).hop_limit, 5);
    }

    #[test]
    fn what_a_file_gets_wrong_is_said() {
        let wrong = |text| read(text).err().unwrap();
        assert!(wrong("colour = \"red\"").contains("colour"));
        assert!(wrong("[config.lorra]\nregion = \"EU_868\"").contains("config.lorra"));
        assert!(wrong("[config.lora]\nregoin = \"EU_868\"").contains("regoin"));
        assert!(wrong("[config.lora]\nregion = \"MARS\"").contains("config.lora"));
        assert!(wrong("channel_url = \"https://meshtastic.org/e/#!!\"").contains("channel_url"));
        assert!(wrong("[fake]\nhw_model = \"TOASTER\"").contains("TOASTER"));
    }

    #[test]
    fn its_number_is_read_as_given_but_the_firmwares_own() {
        assert_eq!(super::node_num("!0badcafe"), Ok(0x0bad_cafe));
        assert_eq!(super::node_num("deadbeef"), Ok(0xdead_beef));
        assert!(super::node_num("!3").is_err());
        assert!(super::node_num("!ffffffff").is_err());
        assert!(super::node_num("!123456789").is_err());
        assert!(super::node_num("Óscar").is_err());
    }
}
