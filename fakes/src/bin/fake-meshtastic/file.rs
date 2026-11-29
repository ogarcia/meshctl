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
use prost_reflect::{DynamicMessage, MessageDescriptor, Value};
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
    /// Its control port.
    pub control: Option<u16>,
    /// Its model, by name, as `HELTEC_V3`.
    pub hw_model: Option<String>,
    /// The firmware it says it runs.
    pub firmware: Option<String>,
}

impl NodeFile {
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
        if let Some(model) = &self.fake.hw_model {
            let model = pb::HardwareModel::from_str_name(model)
                .ok_or_else(|| format!("fake.hw_model: no such model: {model}"))?;
            radio.owner.hw_model = model as i32;
        }
        if let Some(firmware) = &self.fake.firmware {
            radio.firmware.clone_from(firmware);
        }
        Ok(())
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
        let radio = read(include_str!("../../../examples/meshtastic.toml")).unwrap();
        assert_eq!(radio.owner.short_name, "LAB1");
        assert_eq!(radio.channels[&1].settings.as_ref().unwrap().name, "Lab");
        assert_eq!(radio.firmware, "2.7.15.fake");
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
}
