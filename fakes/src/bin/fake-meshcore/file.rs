// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The node's file: a TOML of what a MeshCore companion is set to, named
//! and worded as meshcore-cli's `set` names and words it (MeshCore exports
//! no settings of its own to follow), and a `[fake]` section of what only a
//! pretend radio has. What is given is laid over the radio's own; the rest
//! stays.

use crate::frames::region_key;
use crate::radio::{MAX_CHANNELS, Radio};
use serde::Deserialize;

/// A node's file, as read.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeFile {
    /// Its name.
    pub name: Option<String>,
    /// Where it is, in degrees.
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// Its transmit power, in dBm.
    pub tx: Option<i8>,
    /// Whether it repeats what it hears, on the frequencies it may.
    pub repeat: Option<bool>,
    /// Whether contacts are added only by hand.
    pub manual_add_contacts: Option<bool>,
    /// Whether it sends its acknowledgements twice.
    pub multi_acks: Option<bool>,
    /// Who it shares its telemetry with, of each kind.
    pub telemetry_mode_base: Option<Share>,
    pub telemetry_mode_loc: Option<Share>,
    pub telemetry_mode_env: Option<Share>,
    /// Whether its adverts carry where it is.
    pub advert_loc_policy: Option<Location>,
    /// Each hop's hash size, less one: 0 to 2.
    pub path_hash_mode: Option<u8>,
    /// Which kinds of node it adds by itself, as bits.
    pub autoadd_config: Option<u8>,
    /// The region what it floods is scoped to, by name; empty for none.
    pub default_scope: Option<String>,
    /// Its LoRa.
    pub radio: Option<Lora>,
    /// Its receive delay and airtime factor.
    pub tuning: Option<Tuning>,
    /// Its channels, slot after slot from the first; the rest unset.
    pub channels: Option<Vec<Channel>>,
    /// What only a pretend radio has.
    #[serde(default)]
    pub fake: Fake,
}

/// Who a kind of telemetry is shared with.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Share {
    Never,
    Device,
    Always,
}

/// Whether adverts carry where the node is.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    None,
    Share,
}

/// A node's LoRa, as `set radio` takes it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lora {
    /// In MHz.
    pub freq: f64,
    /// In kHz.
    pub bw: f64,
    pub sf: u8,
    pub cr: u8,
}

/// Its receive delay base and airtime factor.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tuning {
    #[serde(default)]
    pub rx_delay: f64,
    #[serde(default = "one")]
    pub af: f64,
}

fn one() -> f64 {
    1.0
}

/// A channel: a hashtag one, its secret from its name, or a private one,
/// its secret given, in hex. With no name, the slot is unset.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub name: String,
    pub secret: Option<String>,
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
    /// Its battery's voltage, in millivolts; left out, it wanders.
    pub battery: Option<u16>,
    /// Its key, 64 hex digits, as it starts: a ship's, as its name, if
    /// left out.
    pub key: Option<String>,
    /// What it is at random as it starts: its key, `id`, its `name` (as a
    /// crowd's nodes are named, over `name`), or both.
    pub random: Option<Vec<String>>,
    /// Its model, as it says it.
    pub model: Option<String>,
    /// The firmware it says it runs.
    pub firmware: Option<String>,
    /// Whether it is built with Wi-Fi, as it is unless set: its console's
    /// wifi commands. With no network, as built.
    pub wifi: Option<bool>,
    /// What is done to it as it starts, before any client is there: each
    /// an action, as the API takes it, `action` its name.
    #[serde(default)]
    pub start: Vec<toml::Table>,
    /// Commands held before they are answered, as `PATCH /radio`'s
    /// `stall` takes them.
    #[serde(default)]
    pub stall: Vec<crate::radio::StallGiven>,
    /// A directory of scenarios as files, each a TOML, besides those it
    /// brings; where this file is, if not whole.
    pub scenarios: Option<std::path::PathBuf>,
    /// The contacts it keeps, `[[fake.node]]` each; none if left out, as
    /// it starts empty (the `lab` scenario brings a few).
    pub node: Option<Vec<crate::made::Given>>,
}

/// A key as a file gives it, 64 hex digits.
pub fn own_key(given: &str) -> Result<[u8; 32], String> {
    let given = given.trim();
    let bytes: Option<Vec<u8>> = (given.len() == 64)
        .then(|| {
            (0..32)
                .map(|i| u8::from_str_radix(given.get(2 * i..2 * i + 2)?, 16).ok())
                .collect()
        })
        .flatten();
    bytes
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .ok_or(format!("fake.key: {given}? 64 hex digits"))
}

impl NodeFile {
    /// Its key, if its file gives one: empty, none.
    fn given_key(&self) -> Option<&str> {
        self.fake
            .key
            .as_deref()
            .filter(|key| !key.trim().is_empty())
    }

    /// What it is to be at random as it starts.
    pub fn at_random(&self) -> Result<meshctl_fakes::names::AtRandom, String> {
        meshctl_fakes::names::AtRandom::listed(self.fake.random.as_deref().unwrap_or_default())
    }

    /// Its key as it starts: at random if told, its file's, or a ship's,
    /// the port's if stable.
    pub fn starting_key(&self, stable: Option<u16>) -> Result<[u8; 32], String> {
        use meshctl_fakes::names;
        if self.at_random()?.id {
            return Ok(names::a_key());
        }
        if let Some(key) = self.given_key() {
            return own_key(key);
        }
        Ok(stable.map_or_else(names::a_ship, names::ship_on).key())
    }

    /// Lays the file over a radio.
    pub fn apply(&self, radio: &mut Radio) -> Result<(), String> {
        // What it is as it starts, the same, or nothing changes.
        if let Some(key) = self.given_key()
            && !radio.at_random.id
            && own_key(key)? != crate::radio::me()
        {
            return Err(format!(
                "fake.key: only as it starts; it is {}",
                meshctl_fakes::hex(&crate::radio::me())
            ));
        }
        if self.fake.random.is_some() && self.at_random()? != radio.at_random {
            return Err("fake.random: only as it starts".into());
        }
        if let Some(name) = &self.name {
            radio.name.clone_from(name);
        }
        if let Some(lat) = self.lat {
            radio.lat = micro(lat);
        }
        if let Some(lon) = self.lon {
            radio.lon = micro(lon);
        }
        if let Some(tx) = self.tx {
            radio.tx_power = tx;
        }
        if let Some(repeat) = self.repeat {
            radio.repeat = repeat;
        }
        if let Some(manual) = self.manual_add_contacts {
            radio.manual_add = manual;
        }
        if let Some(twice) = self.multi_acks {
            radio.multi_acks = u8::from(twice);
        }
        // Two bits each: base, location and environment.
        for (share, shift) in [
            (self.telemetry_mode_base, 0),
            (self.telemetry_mode_loc, 2),
            (self.telemetry_mode_env, 4),
        ] {
            if let Some(share) = share {
                radio.telemetry = (radio.telemetry & !(0b11 << shift)) | ((share as u8) << shift);
            }
        }
        if let Some(policy) = self.advert_loc_policy {
            radio.location_policy = policy as u8;
        }
        if let Some(mode) = self.path_hash_mode {
            if mode > 2 {
                return Err(format!("path_hash_mode: 0 to 2, not {mode}"));
            }
            radio.path_hash_mode = mode;
        }
        if let Some(kinds) = self.autoadd_config {
            radio.autoadd.0 = kinds;
        }
        if let Some(scope) = &self.default_scope {
            let scope = scope.trim_start_matches('#');
            radio.default_scope =
                (!scope.is_empty()).then(|| (scope.to_owned(), region_key(scope)));
        }
        if let Some(lora) = &self.radio {
            radio.frequency = thousandths(lora.freq);
            radio.bandwidth = thousandths(lora.bw);
            radio.spreading_factor = lora.sf;
            radio.coding_rate = lora.cr;
        }
        if let Some(tuning) = &self.tuning {
            radio.tuning = (thousandths(tuning.rx_delay), thousandths(tuning.af));
        }
        if let Some(channels) = &self.channels {
            if channels.len() > usize::from(MAX_CHANNELS) {
                return Err(format!("channels: {MAX_CHANNELS} at most"));
            }
            for (slot, kept) in radio.channels.iter_mut().enumerate() {
                *kept = match channels.get(slot) {
                    Some(channel) if channel.name.is_empty() => (String::new(), [0; 16]),
                    Some(channel) => (
                        channel.name.trim_start_matches('#').to_owned(),
                        secret(channel)?,
                    ),
                    None => (String::new(), [0; 16]),
                };
            }
        }
        if let Some(battery) = self.fake.battery {
            radio.battery_mv = Some(battery);
        }
        radio.stalls = self
            .fake
            .stall
            .iter()
            .map(crate::radio::StallGiven::stall)
            .collect::<Result<_, _>>()?;
        if let Some(model) = &self.fake.model {
            radio.model.clone_from(model);
        }
        if let Some(contacts) = &self.fake.node {
            crate::made::from_file(radio, contacts)?;
        }
        if let Some(firmware) = &self.fake.firmware {
            radio.firmware.clone_from(firmware);
        }
        if self.fake.wifi == Some(false) {
            radio.wifi = None;
        }
        Ok(())
    }
}

/// The node a radio is, as its file says it; a private channel's secret
/// only if asked for (a hashtag one's is its name's). `ports` are the ones
/// it was started with.
pub fn export(radio: &Radio, secrets: bool, ports: (u16, Option<u16>)) -> serde_json::Value {
    use serde_json::{Map, Value, json};
    let share = |shift: u8| match (radio.telemetry >> shift) & 0b11 {
        0 => "never",
        1 => "device",
        _ => "always",
    };
    let used = radio
        .channels
        .iter()
        .rposition(|(name, _)| !name.is_empty())
        .map_or(0, |last| last + 1);
    let channels: Vec<Value> = radio.channels[..used]
        .iter()
        .map(|(name, secret)| {
            let mut channel = Map::new();
            channel.insert("name".into(), name.clone().into());
            if !name.is_empty() && *secret != region_key(name) && secrets {
                channel.insert("secret".into(), hex(secret).into());
            }
            Value::Object(channel)
        })
        .collect();
    let mut fake = Map::new();
    fake.insert("port".into(), ports.0.into());
    if let Some(api) = ports.1 {
        fake.insert("api".into(), api.into());
    }
    if let Some(battery) = radio.battery_mv {
        fake.insert("battery".into(), battery.into());
    }
    // Its key, as it started, but at random: so again, as copied.
    if !radio.at_random.id {
        fake.insert("key".into(), meshctl_fakes::hex(&crate::radio::me()).into());
    }
    if let Some(list) = radio.at_random.list() {
        fake.insert("random".into(), list.into());
    }
    fake.insert("model".into(), radio.model.clone().into());
    fake.insert("firmware".into(), radio.firmware.clone().into());
    fake.insert("wifi".into(), radio.wifi.is_some().into());
    // Its contacts, but the crowd's, which the scenario makes again.
    fake.insert(
        "node".into(),
        radio
            .contacts
            .iter()
            .filter(|contact| contact.key[0] != 0xcc)
            .map(crate::made::given)
            .collect::<Vec<_>>()
            .into(),
    );
    json!({
        "name": radio.name,
        "lat": f64::from(radio.lat) / 1e6,
        "lon": f64::from(radio.lon) / 1e6,
        "tx": radio.tx_power,
        "repeat": radio.repeat,
        "manual_add_contacts": radio.manual_add,
        "multi_acks": radio.multi_acks != 0,
        "telemetry_mode_base": share(0),
        "telemetry_mode_loc": share(2),
        "telemetry_mode_env": share(4),
        "advert_loc_policy": if radio.location_policy == 0 { "none" } else { "share" },
        "path_hash_mode": radio.path_hash_mode,
        "autoadd_config": radio.autoadd.0,
        "default_scope": radio.default_scope.as_ref().map_or("", |(name, _)| name.as_str()),
        "radio": {
            "freq": f64::from(radio.frequency) / 1000.0,
            "bw": f64::from(radio.bandwidth) / 1000.0,
            "sf": radio.spreading_factor,
            "cr": radio.coding_rate,
        },
        "tuning": {
            "rx_delay": f64::from(radio.tuning.0) / 1000.0,
            "af": f64::from(radio.tuning.1) / 1000.0,
        },
        "channels": channels,
        "fake": fake,
    })
}

/// What a node's file holds, section by section, as `/node/schema` says
/// it: each with its path in the file and its fields.
pub fn schema() -> serde_json::Value {
    use serde_json::json;
    let field = |key: &str, label: &str, kind: &str, default: serde_json::Value| json!({"key": key, "label": label, "type": kind, "default": default, "secret": false, "repeated": false});
    let choice = |key: &str, label: &str, values: &[&str]| {
        let mut out = field(key, label, "enum", json!(values[0]));
        out["values"] = json!(values);
        out
    };
    let range = |key: &str, label: &str, kind: &str, min: f64, max: f64| {
        let mut out = field(key, label, kind, json!(min));
        out["min"] = json!(min);
        out["max"] = json!(max);
        out
    };
    let share = ["never", "device", "always"];
    json!({
        "channel_url": false,
        "sections": [
            {"title": "Node", "path": [], "fields": [
                field("name", "Name", "string", json!("")),
                range("lat", "Latitude", "decimal", -90.0, 90.0),
                range("lon", "Longitude", "decimal", -180.0, 180.0),
                range("tx", "Transmit power, in dBm", "integer", -9.0, 30.0),
                field("repeat", "Repeats what it hears", "boolean", json!(false)),
                field("manual_add_contacts", "Contacts added only by hand", "boolean", json!(false)),
                field("multi_acks", "Acknowledgements sent twice", "boolean", json!(false)),
                choice("telemetry_mode_base", "Shares its base telemetry", &share),
                choice("telemetry_mode_loc", "Shares its location", &share),
                choice("telemetry_mode_env", "Shares its environment", &share),
                choice("advert_loc_policy", "Its adverts carry where it is", &["none", "share"]),
                range("path_hash_mode", "Each hop's hash size, less one", "integer", 0.0, 2.0),
                range("autoadd_config", "Kinds it adds by itself, as bits", "integer", 0.0, 255.0),
                field("default_scope", "Region its floods are scoped to", "string", json!("")),
            ]},
            {"title": "LoRa", "path": ["radio"], "fields": [
                range("freq", "Frequency, in MHz", "decimal", 150.0, 2500.0),
                range("bw", "Bandwidth, in kHz", "decimal", 7.8, 500.0),
                range("sf", "Spreading factor", "integer", 5.0, 12.0),
                range("cr", "Coding rate", "integer", 5.0, 8.0),
            ]},
            {"title": "Tuning", "path": ["tuning"], "fields": [
                range("rx_delay", "Receive delay base", "decimal", 0.0, 20.0),
                range("af", "Airtime factor", "decimal", 0.0, 9.0),
            ]},
            {"title": "Fake radio", "path": ["fake"], "fields": [
                json!({"key": "key", "label": "Its key, as it starts", "type": "string",
                       "default": "", "secret": false, "repeated": false, "readonly": true,
                       "help": "set in its file, [fake] key, or at random, [fake] random = [\"id\"]; a ship's if neither"}),
                range("battery", "Battery, in millivolts", "integer", 0.0, 5000.0),
                field("model", "Model it says it is", "string", json!("")),
                field("firmware", "Firmware it says it runs", "string", json!("")),
                field("wifi", "Built with Wi-Fi", "boolean", json!(true)),
            ]},
        ],
    })
}

/// Bytes in hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Degrees as the radio keeps them, in millionths.
#[allow(clippy::cast_possible_truncation)]
fn micro(degrees: f64) -> i32 {
    (degrees * 1e6).round() as i32
}

/// A figure in thousandths of it: MHz in kHz, kHz in Hz.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn thousandths(figure: f64) -> u32 {
    (figure * 1000.0).round().max(0.0) as u32
}

/// A channel's secret: given, in hex, or a hashtag channel's, from its name.
fn secret(channel: &Channel) -> Result<[u8; 16], String> {
    let name = channel.name.trim_start_matches('#');
    let Some(hex) = &channel.secret else {
        return Ok(region_key(name));
    };
    let wrong = || format!("channels: {name}: a secret is 32 hex digits");
    if hex.len() != 32 {
        return Err(wrong());
    }
    let mut secret = [0u8; 16];
    for (byte, pair) in secret.iter_mut().zip(hex.as_bytes().chunks(2)) {
        let pair = std::str::from_utf8(pair).map_err(|_| wrong())?;
        *byte = u8::from_str_radix(pair, 16).map_err(|_| wrong())?;
    }
    Ok(secret)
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

    #[test]
    fn a_node_is_set_as_meshcore_cli_words_it() {
        let radio = read(
            r##"
name = "Nodo de pruebas"
lat = 42.88
lon = -8.54
tx = 20
repeat = true
multi_acks = true
telemetry_mode_base = "always"
telemetry_mode_env = "device"
advert_loc_policy = "none"
default_scope = "#galicia"

[radio]
freq = 869.525
bw = 250
sf = 11
cr = 5

[tuning]
af = 2.5

[[channels]]
name = "Public"
secret = "8b3387e9c5cdea6ac9e5edbaa115cd72"

[[channels]]
name = "#Galicia"

[fake]
battery = 3700
model = "Heltec V3"
firmware = "v1.19.0"
wifi = false
"##,
        )
        .unwrap();
        assert_eq!(radio.name, "Nodo de pruebas");
        assert_eq!((radio.lat, radio.lon), (42_880_000, -8_540_000));
        assert_eq!(radio.tx_power, 20);
        assert!(radio.repeat);
        assert_eq!(radio.multi_acks, 1);
        assert_eq!(radio.telemetry, 0b01_00_10);
        assert_eq!(radio.location_policy, 0);
        assert_eq!(radio.default_scope.as_ref().unwrap().0, "galicia");
        assert_eq!(
            (
                radio.frequency,
                radio.bandwidth,
                radio.spreading_factor,
                radio.coding_rate
            ),
            (869_525, 250_000, 11, 5)
        );
        assert_eq!(radio.tuning, (0, 2500));
        assert_eq!(radio.channels[0].1[0], 0x8b);
        assert_eq!(
            radio.channels[1],
            ("Galicia".to_owned(), region_key("Galicia"))
        );
        assert_eq!(radio.channels[2].0, "");
        assert_eq!(radio.battery_mv, Some(3700));
        assert_eq!(radio.model, "Heltec V3");
        assert_eq!(radio.firmware, "v1.19.0");
        assert!(radio.wifi.is_none());
    }

    #[test]
    fn the_example_is_a_node() {
        let text = include_str!("../../../examples/meshcore.toml");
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
        // Its own three; the crowd's come with what it does as it starts.
        assert_eq!(radio.contacts.len(), 3);
        assert!(radio.contacts[2].ways.strict);
        assert_eq!(radio.contacts[1].ways.admin_password, "harbour");
        assert_eq!(radio.name, "Lab node");
        assert_eq!(radio.channels[2].0, "Lab");
        assert_eq!(radio.battery_mv, Some(3900));
    }

    #[test]
    fn a_radio_is_exported_as_its_file_and_read_back() {
        let radio = read(include_str!("../../../examples/meshcore.toml")).unwrap();
        let file = export(&radio, true, (5000, Some(7434)));
        assert_eq!(file["radio"]["freq"], 869.618);
        assert_eq!(file["telemetry_mode_env"], "always");
        assert_eq!(
            file["channels"][2]["secret"],
            "00112233445566778899aabbccddeeff"
        );
        // A hashtag channel's secret is its name's: none to say.
        assert!(file["channels"][1].get("secret").is_none());
        let again: NodeFile = serde_json::from_value(file.clone()).unwrap();
        let mut back = Radio::new();
        again.apply(&mut back).unwrap();
        assert_eq!(export(&back, true, (5000, Some(7434))), file);
        let bare = export(&radio, false, (5000, None));
        assert!(bare["channels"][2].get("secret").is_none());
    }

    #[test]
    fn a_slot_can_be_left_unset_in_between() {
        let radio = read(
            "[[channels]]\nname = \"A\"\n[[channels]]\nname = \"\"\n[[channels]]\nname = \"C\"",
        )
        .unwrap();
        assert_eq!(radio.channels[1].0, "");
        assert_eq!(radio.channels[2].0, "C");
    }

    #[test]
    fn what_is_not_given_stays() {
        let radio = read("name = \"Otro\"").unwrap();
        let kept = Radio::new();
        assert_eq!(radio.frequency, kept.frequency);
        assert_eq!(radio.channels, kept.channels);
    }

    #[test]
    fn what_a_file_gets_wrong_is_said() {
        let wrong = |text| read(text).err().unwrap();
        assert!(wrong("colour = \"red\"").contains("colour"));
        assert!(wrong("telemetry_mode_base = \"sometimes\"").contains("sometimes"));
        assert!(wrong("path_hash_mode = 3").contains("path_hash_mode"));
        assert!(wrong("[[channels]]\nname = \"X\"\nsecret = \"abc\"").contains("X"));
    }

    #[test]
    fn its_key_is_read_as_given() {
        let key = super::own_key(&"ab".repeat(32)).unwrap();
        assert_eq!(key, [0xab; 32]);
        assert!(super::own_key("abcd").is_err());
        assert!(super::own_key(&"zz".repeat(32)).is_err());
    }
}
