// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Another MeshCore node's settings, a repeater's, a room's or a sensor's,
//! as its admin over the mesh: read and changed by its console, a command
//! each, in sections shown as a Meshtastic node's are. Each setting says
//! which console command reads it and which writes it, as the firmware's
//! `CommonCLI` and `CommonRadioPrefs` take them; one its firmware does not
//! know, answering `??:` or an error, is not shown.

use meshctl_api::{FieldKind, SettingsField, SettingsSection};
use serde_json::Value as Json;
use std::collections::{BTreeMap, HashMap};

/// What a node's console said to each command that reads a setting, by the
/// command: what follows its `> `, or none if it does not know it.
pub type Said = HashMap<String, Option<String>>;

/// One setting of a node, as its console reads and writes it.
#[derive(Debug, Clone, Copy)]
pub struct Field {
    /// The section's id it is in.
    pub section: &'static str,
    pub name: &'static str,
    /// What it is called, and what it does, in English.
    pub label: &'static str,
    pub about: &'static str,
    pub unit: Option<&'static str>,
    pub kind: FieldKind,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub choices: &'static [&'static str],
    /// A password: only ever written, and never shown.
    pub secret: bool,
    /// The command that reads it, if any does, and which of the values it
    /// says apart by commas it is, if one of several.
    pub get: Option<&'static str>,
    pub part: Option<usize>,
    /// What goes before its value to write it.
    pub set: &'static str,
}

/// The sections, by their ids, and their names, as the codes' catalog has
/// them under `section.`.
pub const SECTIONS: &[(&str, &str)] = &[
    (NODE, "mc_node"),
    (RADIO, "mc_radio"),
    (REPEAT, "mc_repeat"),
    (ACCESS, "mc_access"),
    (POWER, "power"),
];

pub const NODE: &str = "meshcore.node";
pub const RADIO: &str = "meshcore.radio";
pub const REPEAT: &str = "meshcore.repeat";
pub const ACCESS: &str = "meshcore.access";
pub const POWER: &str = "meshcore.power";

/// What reads the radio's four parameters at once, and writes them so.
const GET_RADIO: &str = "get radio";
const SET_RADIO: &str = "set radio";

const fn field(
    section: &'static str,
    name: &'static str,
    label: &'static str,
    about: &'static str,
    kind: FieldKind,
    get: &'static str,
    set: &'static str,
) -> Field {
    Field {
        section,
        name,
        label,
        about,
        unit: None,
        kind,
        min: None,
        max: None,
        choices: &[],
        secret: false,
        get: Some(get),
        part: None,
        set,
    }
}

const fn within(mut field: Field, min: f64, max: f64) -> Field {
    field.min = Some(min);
    field.max = Some(max);
    field
}

const fn unit(mut field: Field, unit: &'static str) -> Field {
    field.unit = Some(unit);
    field
}

const fn choices(mut field: Field, choices: &'static [&'static str]) -> Field {
    field.choices = choices;
    field
}

const fn part(mut field: Field, part: usize) -> Field {
    field.part = Some(part);
    field
}

const fn secret(mut field: Field, get: Option<&'static str>) -> Field {
    field.secret = true;
    field.get = get;
    field
}

use FieldKind::{Bool, Choice, Integer, Number, Text};

/// Every setting, section by section, in the order shown.
pub const FIELDS: &[Field] = &[
    field(
        NODE,
        "name",
        "Name",
        "What it advertises itself as.",
        Text,
        "get name",
        "set name",
    ),
    within(
        field(
            NODE,
            "latitude",
            "Latitude",
            "Where it says it is, in degrees north; 0 with longitude 0 for nowhere.",
            Number,
            "get lat",
            "set lat",
        ),
        -90.0,
        90.0,
    ),
    within(
        field(
            NODE,
            "longitude",
            "Longitude",
            "Where it says it is, in degrees east.",
            Number,
            "get lon",
            "set lon",
        ),
        -180.0,
        180.0,
    ),
    field(
        NODE,
        "owner_info",
        "Owner",
        "Who looks after it and how to reach them, as anyone may ask it.",
        Text,
        "get owner.info",
        "set owner.info",
    ),
    choices(
        field(
            NODE,
            "advert_location",
            "Location in adverts",
            "What its adverts say of where it is: nothing, what its GPS reads, or the latitude and longitude set here.",
            Choice,
            "get advert.loc",
            "set advert.loc",
        ),
        &["none", "share", "prefs"],
    ),
    unit(
        within(
            field(
                NODE,
                "advert_interval",
                "Local advert interval",
                "How often it says who it is to those that hear it directly, 60 to 240 minutes; 0, never. Below 60, any change turns it off.",
                Integer,
                "get advert.interval",
                "set advert.interval",
            ),
            0.0,
            240.0,
        ),
        "minutes",
    ),
    unit(
        within(
            field(
                NODE,
                "flood_advert_interval",
                "Flood advert interval",
                "How often it says who it is to the whole mesh, 3 to 168 hours; 0, never.",
                Integer,
                "get flood.advert.interval",
                "set flood.advert.interval",
            ),
            0.0,
            168.0,
        ),
        "hours",
    ),
    unit(
        within(
            part(
                field(
                    RADIO,
                    "frequency",
                    "Frequency",
                    "Changed with the rest of its radio's parameters, they take effect once it reboots: set them as the mesh around it has them, or it is lost to it.",
                    Number,
                    GET_RADIO,
                    SET_RADIO,
                ),
                0,
            ),
            150.0,
            2500.0,
        ),
        "MHz",
    ),
    unit(
        within(
            part(
                field(
                    RADIO,
                    "bandwidth",
                    "Bandwidth",
                    "",
                    Number,
                    GET_RADIO,
                    SET_RADIO,
                ),
                1,
            ),
            7.0,
            500.0,
        ),
        "kHz",
    ),
    within(
        part(
            field(
                RADIO,
                "spreading_factor",
                "Spreading factor",
                "",
                Integer,
                GET_RADIO,
                SET_RADIO,
            ),
            2,
        ),
        5.0,
        12.0,
    ),
    within(
        part(
            field(
                RADIO,
                "coding_rate",
                "Coding rate",
                "",
                Integer,
                GET_RADIO,
                SET_RADIO,
            ),
            3,
        ),
        5.0,
        8.0,
    ),
    unit(
        field(
            RADIO,
            "tx_power",
            "Transmit power",
            "As much as its board allows, at most.",
            Integer,
            "get tx",
            "set tx",
        ),
        "dBm",
    ),
    within(
        field(
            RADIO,
            "airtime_factor",
            "Airtime factor",
            "How long it stays quiet after sending, as a factor of what it sent took: 0 to 9.",
            Number,
            "get af",
            "set af",
        ),
        0.0,
        9.0,
    ),
    within(
        field(
            RADIO,
            "rx_delay",
            "Receive delay base",
            "How much longer it waits to repeat what came weaker, 0 to 20; 0, off.",
            Number,
            "get rxdelay",
            "set rxdelay",
        ),
        0.0,
        20.0,
    ),
    within(
        field(
            RADIO,
            "tx_delay",
            "Flood repeat delay",
            "How long it waits before repeating what is flooded, as a factor of its airtime: 0 to 2.",
            Number,
            "get txdelay",
            "set txdelay",
        ),
        0.0,
        2.0,
    ),
    within(
        field(
            RADIO,
            "direct_tx_delay",
            "Direct repeat delay",
            "The same for what is sent directly: 0 to 2.",
            Number,
            "get direct.txdelay",
            "set direct.txdelay",
        ),
        0.0,
        2.0,
    ),
    unit(
        field(
            RADIO,
            "interference_threshold",
            "Interference threshold",
            "How loud interference has to be for it to wait before sending, over the noise floor; 0, never.",
            Integer,
            "get int.thresh",
            "set int.thresh",
        ),
        "dB",
    ),
    unit(
        field(
            RADIO,
            "agc_reset_interval",
            "Gain reset interval",
            "How often its receiver's gain is set again; 0, never.",
            Integer,
            "get agc.reset.interval",
            "set agc.reset.interval",
        ),
        "seconds",
    ),
    within(
        field(
            RADIO,
            "multi_acks",
            "Extra acknowledgements",
            "How many more acknowledgements it sends of what reaches it.",
            Integer,
            "get multi.acks",
            "set multi.acks",
        ),
        0.0,
        1.0,
    ),
    within(
        field(
            RADIO,
            "path_hash_mode",
            "Path hash size",
            "How many bytes each hop's hash takes in what it sends, less one: 0 to 2.",
            Integer,
            "get path.hash.mode",
            "set path.hash.mode",
        ),
        0.0,
        2.0,
    ),
    field(
        RADIO,
        "cad",
        "Listen before sending",
        "Whether it listens for others sending before it sends (channel activity detection).",
        Bool,
        "get cad",
        "set cad",
    ),
    field(
        RADIO,
        "rx_gain",
        "Boosted receive gain",
        "Whether its receiver's boosted gain is on, where its radio has it.",
        Bool,
        "get radio.rxgain",
        "set radio.rxgain",
    ),
    field(
        REPEAT,
        "repeat",
        "Repeat",
        "Whether it passes on what it hears for others.",
        Bool,
        "get repeat",
        "set repeat",
    ),
    within(
        field(
            REPEAT,
            "flood_max",
            "Most hops flooded",
            "The most hops something flooded may have come through for it to pass it on: 0 to 64.",
            Integer,
            "get flood.max",
            "set flood.max",
        ),
        0.0,
        64.0,
    ),
    within(
        field(
            REPEAT,
            "flood_max_advert",
            "Most hops of an advert",
            "The same for adverts: 0 to 64.",
            Integer,
            "get flood.max.advert",
            "set flood.max.advert",
        ),
        0.0,
        64.0,
    ),
    within(
        field(
            REPEAT,
            "flood_max_unscoped",
            "Most hops with no region",
            "The same for what is flooded with no region: 0 to 64.",
            Integer,
            "get flood.max.unscoped",
            "set flood.max.unscoped",
        ),
        0.0,
        64.0,
    ),
    choices(
        field(
            REPEAT,
            "loop_detect",
            "Loop detection",
            "How readily it drops what seems to be going round in circles.",
            Choice,
            "get loop.detect",
            "set loop.detect",
        ),
        &["off", "minimal", "moderate", "strict"],
    ),
    secret(
        field(
            ACCESS,
            "admin_password",
            "Admin password",
            "What logs in to it as its admin, as now. Written down somewhere first: without it, only its serial port lets anyone in.",
            Text,
            "",
            "password",
        ),
        None,
    ),
    secret(
        field(
            ACCESS,
            "guest_password",
            "Guest password",
            "What logs in to it as a guest; empty, none. It has to differ from the others.",
            Text,
            "",
            "set guest.password",
        ),
        Some("get guest.password"),
    ),
    secret(
        field(
            ACCESS,
            "read_only_password",
            "Read-only password",
            "What logs in to it to read only; empty, none. It has to differ from the others.",
            Text,
            "",
            "set ro.password",
        ),
        Some("get ro.password"),
    ),
    field(
        ACCESS,
        "allow_read_only",
        "Let anyone read",
        "Whether a login with any password, or none, may read it.",
        Bool,
        "get allow.read.only",
        "set allow.read.only",
    ),
    field(
        POWER,
        "powersaving",
        "Power saving",
        "Whether it sleeps between packets, on boards that can.",
        Bool,
        "powersaving",
        "powersaving",
    ),
    field(
        POWER,
        "gps",
        "GPS",
        "Whether its GPS is on, on a board with one.",
        Bool,
        "gps",
        "gps",
    ),
    unit(
        field(
            POWER,
            "gps_period",
            "GPS period",
            "How often its GPS looks for where it is; 0, all the time.",
            Integer,
            "gps period",
            "gps period",
        ),
        "seconds",
    ),
    unit(
        field(
            POWER,
            "gps_first_fix",
            "GPS first fix",
            "How long its GPS looks the first time before it gives up; 0, for as long as it takes.",
            Integer,
            "gps firstfix",
            "gps firstfix",
        ),
        "seconds",
    ),
    field(
        POWER,
        "adc_multiplier",
        "Battery reading multiplier",
        "What its battery's reading is multiplied by; 0, its board's own.",
        Number,
        "get adc.multiplier",
        "set adc.multiplier",
    ),
];

/// The sections offered of a node of a role, by their ids: what repeats,
/// a repeater or a room, has its repeating too.
pub fn offered(role: &str) -> Vec<String> {
    SECTIONS
        .iter()
        .filter(|(id, _)| *id != REPEAT || matches!(role, "REPEATER" | "ROOM"))
        .map(|(id, _)| (*id).to_owned())
        .collect()
}

/// The commands that read a section's settings, each once.
pub fn reads(section: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for get in FIELDS
        .iter()
        .filter(|f| f.section == section)
        .filter_map(|f| f.get)
    {
        if !out.contains(&get) {
            out.push(get);
        }
    }
    out
}

/// What a console's answer to a command that reads a setting says of it:
/// what follows its `> `, as far as its first word where more follow, as
/// `0 (continuous)` or `on, active, …`; none for an error or a setting it
/// does not know. Power saving's alone comes with no `> `.
pub fn said(get: &str, reply: &str) -> Option<String> {
    let reply = reply.trim();
    if get == "powersaving" {
        return matches!(reply, "on" | "off").then(|| reply.to_owned());
    }
    let value = reply.strip_prefix(">")?.trim_start();
    Some(match get {
        "gps" => value
            .split(',')
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned(),
        "gps period" | "gps firstfix" => value
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned(),
        _ => value.to_owned(),
    })
}

/// A setting's value as said, as a field takes it; none if it does not
/// read as one.
fn value(field: &Field, said: &str) -> Option<Json> {
    let said = match field.part {
        Some(part) => said.split(',').nth(part)?.trim(),
        None => said,
    };
    match field.kind {
        Bool => match said {
            "on" => Some(Json::Bool(true)),
            "off" => Some(Json::Bool(false)),
            _ => None,
        },
        Integer => said
            .split_whitespace()
            .next()?
            .parse::<i64>()
            .ok()
            .map(Json::from),
        Number => said
            .split_whitespace()
            .next()?
            .parse::<f64>()
            .ok()
            .and_then(|n| serde_json::Number::from_f64(n).map(Json::Number)),
        // Its lines, which its console says apart by `|`.
        Text if field.name == "owner_info" => Some(Json::String(said.replace('|', "\n"))),
        Text => Some(Json::String(said.to_owned())),
        Choice => field
            .choices
            .contains(&said)
            .then(|| Json::String(said.to_owned())),
        FieldKind::Flags => None,
    }
}

/// A section of a node, as much of it as its console said: none if it
/// knows none of it.
pub fn section(id: &str, said: &Said) -> Option<SettingsSection> {
    let name = SECTIONS.iter().find(|(s, _)| *s == id)?.1;
    let fields: Vec<SettingsField> = FIELDS
        .iter()
        .filter(|f| f.section == id)
        // Its GPS's period and first fix, only with a GPS, whatever they say.
        .filter(|f| !f.name.starts_with("gps_") || said.get("gps").is_some_and(Option::is_some))
        .filter_map(|f| {
            let read = match f.get {
                Some(get) => Some(said.get(get)?.as_deref()?),
                None => None,
            };
            let (value, set) = if f.secret {
                (None, read.is_none_or(|r| !r.is_empty()))
            } else {
                let value = value(f, read?)?;
                (Some(value), true)
            };
            Some(SettingsField {
                name: f.name.to_owned(),
                label: Some(f.label.to_owned()),
                description: (!f.about.is_empty()).then(|| f.about.to_owned()),
                unit: f.unit.map(str::to_owned),
                kind: f.kind,
                min: f.min,
                max: f.max,
                choices: f.choices.iter().map(|c| (*c).to_owned()).collect(),
                secret: f.secret,
                diy_only: false,
                value,
                set,
            })
        })
        .collect();
    // Its passwords alone, with nothing read, are not a section it has.
    (!fields.is_empty()
        && fields
            .iter()
            .any(|f| !f.secret || f.name != "admin_password"))
    .then(|| SettingsSection {
        id: id.to_owned(),
        name: name.to_owned(),
        module: false,
        fields,
    })
}

/// A number as its console takes it: `0.5`, `2`, `869.525`.
fn decimal(n: f64) -> String {
    let text = format!("{n:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A value as its console takes it, checked against its field; none if it
/// does not fit.
fn written(field: &Field, value: &Json) -> Option<String> {
    let inside = |n: f64| field.min.is_none_or(|m| n >= m) && field.max.is_none_or(|m| n <= m);
    match field.kind {
        Bool => value
            .as_bool()
            .map(|on| if on { "on" } else { "off" }.to_owned()),
        Integer => value
            .as_i64()
            .filter(|n| inside(*n as f64))
            .map(|n| n.to_string()),
        Number => value.as_f64().filter(|n| inside(*n)).map(decimal),
        Text => {
            let text = value.as_str()?;
            // One line each, its console's; `|` apart for the owner's.
            let text = if field.name == "owner_info" {
                text.replace(['\r'], "").replace('\n', "|")
            } else {
                text.to_owned()
            };
            (!text.contains(['\n', '\r'])).then_some(text)
        }
        Choice => value
            .as_str()
            .filter(|c| field.choices.contains(c))
            .map(str::to_owned),
        FieldKind::Flags => None,
    }
}

/// Why a change cannot go: the field that does not take what was given.
#[derive(Debug, PartialEq, Eq)]
pub struct Invalid(pub String);

/// The console's commands that make a section's change, in order: its
/// radio's parameters together, from those said for the rest; nothing for
/// a value as it is.
pub fn commands(
    section: &str,
    values: &BTreeMap<String, Json>,
    said: &Said,
) -> Result<Vec<String>, Invalid> {
    let mut lines = Vec::new();
    let mut radio: Option<[String; 4]> = None;
    for (name, value) in values {
        let field = FIELDS
            .iter()
            .find(|f| f.section == section && f.name == name)
            .ok_or_else(|| Invalid(name.clone()))?;
        let text = written(field, value).ok_or_else(|| Invalid(name.clone()))?;
        if let Some(part) = field.part {
            let now = radio.get_or_insert_with(|| {
                let parts: Vec<String> = said
                    .get(GET_RADIO)
                    .and_then(Option::as_deref)
                    .unwrap_or_default()
                    .split(',')
                    .map(|p| p.trim().to_owned())
                    .collect();
                std::array::from_fn(|i| parts.get(i).cloned().unwrap_or_default())
            });
            now[part] = text;
            continue;
        }
        // The rest, only what differs from what it said.
        if !field.secret
            && let Some(get) = field.get
            && said
                .get(get)
                .and_then(Option::as_deref)
                .and_then(|s| value_of(field, s))
                == Some(text.clone())
        {
            continue;
        }
        // Empty, none: the guest's takes a space after it, the read-only's
        // nothing; an admin's never, which would let anyone in.
        lines.push(match (field.name, text.is_empty()) {
            ("admin_password", true) => return Err(Invalid(name.clone())),
            ("guest_password", true) => "set guest.password ".to_owned(),
            ("read_only_password", true) => "set ro.password".to_owned(),
            _ => format!("{} {text}", field.set),
        });
    }
    if let Some(radio) = radio {
        if radio.iter().any(String::is_empty) {
            return Err(Invalid("frequency".to_owned()));
        }
        let now = said.get(GET_RADIO).and_then(Option::as_deref);
        let wanted = radio.join(",");
        if now.map(|n| n.replace(' ', "")) != Some(wanted.clone()) {
            lines.push(format!("{SET_RADIO} {wanted}"));
        }
    }
    Ok(lines)
}

/// A setting as said, written as its console would take it back, to tell
/// a value that is the same.
fn value_of(field: &Field, said: &str) -> Option<String> {
    written(field, &value(field, said)?)
}

/// Whether a console's answer to a command that writes says it took it:
/// `OK…`, as most do, a password echoed, power saving's state.
pub fn took(command: &str, reply: &str) -> bool {
    let reply = reply.trim();
    let lower = reply.to_ascii_lowercase();
    lower.starts_with("ok")
        || command.starts_with("password ") && reply.starts_with("password now:")
        || command.starts_with("powersaving ") && (lower.starts_with("on") || lower == "off")
}

/// Whether what a console said to a change wants its node rebooted for it
/// to take effect, as its radio's parameters do.
pub fn reboots(reply: &str) -> bool {
    reply.to_ascii_lowercase().contains("reboot to apply")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn said(pairs: &[(&str, Option<&str>)]) -> Said {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.map(str::to_owned)))
            .collect()
    }

    #[test]
    fn answers_read_as_the_firmware_says_them() {
        assert_eq!(super::said("get name", "> Tower"), Some("Tower".to_owned()));
        assert_eq!(super::said("get name", "??: name"), None);
        assert_eq!(super::said("powersaving", "on"), Some("on".to_owned()));
        assert_eq!(super::said("powersaving", "Unknown command"), None);
        assert_eq!(
            super::said("gps", "> on, active, no fix, continuous"),
            Some("on".to_owned())
        );
        assert_eq!(
            super::said("gps period", "> 0 (continuous)"),
            Some("0".to_owned())
        );
        assert_eq!(
            super::said("get adc.multiplier", "Error: unsupported"),
            None
        );
    }

    #[test]
    fn a_section_shows_what_its_console_knows() {
        let read = said(&[
            ("get radio", Some("869.618,62.5,8,8")),
            ("get tx", Some("22")),
            ("get af", Some("1.0")),
            ("get cad", Some("off")),
            ("get radio.rxgain", None),
        ]);
        let radio = section(RADIO, &read).unwrap();
        let value = |name: &str| {
            radio
                .fields
                .iter()
                .find(|f| f.name == name)
                .and_then(|f| f.value.clone())
        };
        assert_eq!(value("frequency"), Some(json!(869.618)));
        assert_eq!(value("bandwidth"), Some(json!(62.5)));
        assert_eq!(value("spreading_factor"), Some(json!(8)));
        assert_eq!(value("tx_power"), Some(json!(22)));
        assert_eq!(value("cad"), Some(json!(false)));
        // Not known, or not asked: not there.
        assert!(radio.fields.iter().all(|f| f.name != "rx_gain"));
        assert!(radio.fields.iter().all(|f| f.name != "rx_delay"));
        assert!(section(POWER, &Said::new()).is_none());

        let access = section(
            ACCESS,
            &said(&[
                ("get guest.password", Some("")),
                ("get ro.password", Some("secret")),
                ("get allow.read.only", Some("off")),
            ]),
        )
        .unwrap();
        let field = |name: &str| access.fields.iter().find(|f| f.name == name).unwrap();
        assert!(field("admin_password").secret && field("admin_password").set);
        assert!(!field("guest_password").set);
        assert!(field("read_only_password").set && field("read_only_password").value.is_none());
    }

    #[test]
    fn a_change_is_what_differs_its_radio_all_at_once() {
        let read = said(&[
            ("get radio", Some("869.618,62.5,8,8")),
            ("get tx", Some("22")),
            ("get name", Some("Tower")),
            ("get owner.info", Some("Óscar|ham")),
        ]);
        let values: BTreeMap<String, Json> = [
            ("spreading_factor".to_owned(), json!(9)),
            ("tx_power".to_owned(), json!(22)),
        ]
        .into();
        assert_eq!(
            commands(RADIO, &values, &read).unwrap(),
            ["set radio 869.618,62.5,9,8"]
        );
        let values: BTreeMap<String, Json> = [
            ("name".to_owned(), json!("Torre")),
            ("owner_info".to_owned(), json!("Óscar\nham")),
        ]
        .into();
        assert_eq!(commands(NODE, &values, &read).unwrap(), ["set name Torre"]);
        let values: BTreeMap<String, Json> = [("flood_max".to_owned(), json!(65))].into();
        assert_eq!(
            commands(REPEAT, &values, &read),
            Err(Invalid("flood_max".to_owned()))
        );
        let values: BTreeMap<String, Json> = [
            ("admin_password".to_owned(), json!("new one")),
            ("guest_password".to_owned(), json!("")),
            ("read_only_password".to_owned(), json!("")),
        ]
        .into();
        assert_eq!(
            commands(ACCESS, &values, &read).unwrap(),
            ["password new one", "set guest.password ", "set ro.password"]
        );
    }

    #[test]
    fn what_a_console_says_to_a_change() {
        assert!(took("set name Torre", "OK"));
        assert!(took("set repeat off", "OK - repeat is now OFF"));
        assert!(took("password x", "password now: x"));
        assert!(took("powersaving on", "on - After 2 minutes"));
        assert!(!took("set flood.max 65", "Error, max 64"));
        assert!(!took("set foo 1", "unknown config: foo 1"));
        assert!(reboots("OK - reboot to apply"));
        assert!(!reboots("OK"));
    }
}
