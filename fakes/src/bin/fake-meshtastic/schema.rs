// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What a node's file holds, field by field, for a form to be made of it:
//! read from the protobufs, with what they say of each field (its label,
//! what it is, its unit and range, whether it is a secret), so that it
//! follows them as they change.

use prost_reflect::{FieldDescriptor, Kind, MessageDescriptor, Value as Proto};
use serde_json::{Map, Value, json};

/// What the protobufs say of a field.
#[derive(Default)]
pub struct Said {
    pub label: Option<String>,
    pub description: Option<String>,
    pub unit: Option<String>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub secret: bool,
    pub deprecated: bool,
}

/// What the protobufs say of a field, in their options and Meshtastic's
/// metadata on it.
pub fn said(field: &FieldDescriptor) -> Said {
    let options = field.options();
    let deprecated = options
        .get_field_by_name("deprecated")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let Some(extension) =
        meshctl_proto::descriptors().get_extension_by_name("meshtastic.field_metadata")
    else {
        return Said {
            deprecated,
            ..Said::default()
        };
    };
    if !options.has_extension(&extension) {
        return Said {
            deprecated,
            ..Said::default()
        };
    }
    let Proto::Message(metadata) = options.get_extension(&extension).into_owned() else {
        return Said::default();
    };
    let get = |name: &str| {
        metadata
            .has_field_by_name(name)
            .then(|| metadata.get_field_by_name(name))
            .flatten()
            .map(std::borrow::Cow::into_owned)
    };
    let text = |name: &str| {
        get(name)
            .and_then(|v| v.as_str().map(str::to_owned))
            .filter(|s| !s.is_empty())
    };
    let number = |name: &str| get(name).and_then(|v| v.as_f64());
    let flag = |name: &str| get(name).and_then(|v| v.as_bool()).unwrap_or(false);
    Said {
        label: text("label"),
        description: text("description"),
        unit: text("unit"),
        min: number("min_value"),
        max: number("max_value"),
        secret: flag("sensitive"),
        deprecated: deprecated || flag("deprecated"),
    }
}

/// A name as words: `node_info_broadcast_secs`, `Node info broadcast secs`;
/// a section's, as Meshtastic writes it.
pub fn words(name: &str) -> String {
    match name {
        "lora" => return "LoRa".into(),
        "mqtt" => return "MQTT".into(),
        "store_forward" => return "Store & Forward".into(),
        "device_ui" => return "Device UI".into(),
        _ => {}
    }
    let spaced = name.replace('_', " ");
    let mut chars = spaced.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The range a protobuf integer holds.
#[allow(clippy::cast_precision_loss)]
fn range(kind: &Kind) -> (f64, f64) {
    match kind {
        Kind::Int32 | Kind::Sint32 | Kind::Sfixed32 => (f64::from(i32::MIN), f64::from(i32::MAX)),
        Kind::Uint32 | Kind::Fixed32 => (0.0, f64::from(u32::MAX)),
        Kind::Uint64 | Kind::Fixed64 => (0.0, 9.0e15),
        _ => (-9.0e15, 9.0e15),
    }
}

/// A message's fields, as a form has them: nested ones one level deep, no
/// deeper, and none deprecated or a map.
fn fields(message: &MessageDescriptor, nested: bool) -> Vec<Value> {
    message
        .fields()
        .filter_map(|field| {
            let said = said(&field);
            if said.deprecated || field.is_map() {
                return None;
            }
            let mut out = Map::new();
            out.insert("key".into(), field.json_name().into());
            out.insert(
                "label".into(),
                said.label
                    .clone()
                    .unwrap_or_else(|| words(field.name()))
                    .into(),
            );
            if let Some(help) = said.description {
                out.insert("help".into(), help.into());
            }
            if let Some(unit) = said.unit {
                out.insert("unit".into(), unit.into());
            }
            out.insert("secret".into(), said.secret.into());
            out.insert("repeated".into(), field.is_list().into());
            let (kind, default) = match field.kind() {
                Kind::Bool => ("boolean", json!(false)),
                Kind::String => ("string", json!("")),
                Kind::Bytes => ("bytes", json!("")),
                Kind::Float | Kind::Double => ("decimal", json!(0)),
                Kind::Enum(values) => {
                    out.insert(
                        "values".into(),
                        values.values().map(|v| v.name().to_owned()).collect(),
                    );
                    ("enum", json!(values.default_value().name()))
                }
                Kind::Message(inner) => {
                    if nested {
                        return None;
                    }
                    out.insert("fields".into(), fields(&inner, true).into());
                    ("object", json!({}))
                }
                integer => {
                    let (min, max) = range(&integer);
                    out.insert("min".into(), said.min.unwrap_or(min).into());
                    out.insert("max".into(), said.max.unwrap_or(max).into());
                    ("integer", json!(0))
                }
            };
            out.insert("type".into(), kind.into());
            out.insert("default".into(), default);
            Some(Value::Object(out))
        })
        .collect()
}

/// The sections of a carrier's oneof: `config`'s or `module_config`'s.
fn sections(carrier: &str, under: &str) -> Vec<Value> {
    let carrier = meshctl_proto::descriptors()
        .get_message_by_name(carrier)
        .expect("described");
    carrier
        .oneofs()
        .flat_map(|oneof| oneof.fields().collect::<Vec<_>>())
        .filter_map(|field| {
            let Kind::Message(part) = field.kind() else {
                return None;
            };
            let fields = fields(&part, false);
            (!fields.is_empty()).then(|| {
                json!({
                    "title": words(field.name()),
                    "path": [under, field.json_name()],
                    "fields": fields,
                })
            })
        })
        .collect()
}

/// A field of the file's own, not of the protobufs'.
fn plain(key: &str, label: &str, kind: &str, default: Value) -> Value {
    json!({"key": key, "label": label, "type": kind, "default": default, "secret": false, "repeated": false})
}

/// The whole of a node's file, section by section, each with the path to
/// it in the file and its fields.
pub fn schema() -> Value {
    let models: Vec<String> = meshctl_proto::descriptors()
        .get_enum_by_name("meshtastic.HardwareModel")
        .map(|models| models.values().map(|v| v.name().to_owned()).collect())
        .unwrap_or_default();
    let mut all = vec![
        json!({
            "title": "User",
            "path": [],
            "fields": [
                plain("owner", "Long name", "string", json!("")),
                plain("owner_short", "Short name", "string", json!("")),
                plain("canned_messages", "Canned messages, split by |", "string", json!("")),
                plain("ringtone", "Ringtone, in RTTTL", "string", json!("")),
            ],
        }),
        json!({
            "title": "Fixed position",
            "path": ["location"],
            "removable": true,
            "fields": [
                plain("lat", "Latitude", "decimal", json!(0)),
                plain("lon", "Longitude", "decimal", json!(0)),
                plain("alt", "Altitude, in metres", "integer", json!(0)),
            ],
        }),
    ];
    all.extend(sections("meshtastic.Config", "config"));
    all.extend(sections("meshtastic.ModuleConfig", "module_config"));
    let mut model = plain("hw_model", "Model", "enum", json!("UNSET"));
    model["values"] = models.into();
    all.push(json!({
        "title": "Fake radio",
        "path": ["fake"],
        "fields": [
            json!({"key": "id", "label": "Its node number, as it starts", "type": "string",
                   "default": "", "secret": false, "repeated": false, "readonly": true,
                   "help": "set in its file, [fake] id, or at random, [fake] random = [\"id\"]; a ship's if neither"}),
            model,
            plain("firmware", "Firmware it says it runs", "string", json!("")),
            json!({"key": "max_nodes", "label": "Nodes its node list holds", "type": "integer",
                   "default": 0, "secret": false, "repeated": false,
                   "help": "its own among them, 2 to 10000; 0, its board's (200 a Heltec V3's)"}),
            json!({"key": "mqtt_uplink", "label": "MQTT broker it may publish to", "type": "string",
                   "default": "", "secret": false, "repeated": false, "api_only": true,
                   "warn": "⚠ A real broker: everyone on it sees this radio, who it is, and what its clients write on channels with their uplink on. Only while its MQTT module's broker is this one (its host, or host:port); empty, nowhere.",
                   "help": "what its clients write on a channel with its uplink on, and who it is, published for everyone on it to see; only while its MQTT module's broker is this one (its host, or host:port); empty, nowhere; never from a command or scenario"}),
        ],
    }));
    json!({"channel_url": true, "sections": all})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schema_says_every_section_with_its_fields() {
        let schema = schema();
        let sections = schema["sections"].as_array().unwrap();
        let lora = sections
            .iter()
            .find(|s| s["path"] == json!(["config", "lora"]))
            .unwrap();
        assert_eq!(lora["title"], "LoRa");
        let preset = lora["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["key"] == "modemPreset")
            .unwrap();
        assert_eq!(preset["type"], "enum");
        assert_eq!(preset["default"], "LONG_FAST");
        let mqtt = sections
            .iter()
            .find(|s| s["path"] == json!(["module_config", "mqtt"]))
            .unwrap();
        let password = mqtt["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["key"] == "password")
            .unwrap();
        assert_eq!(password["secret"], true);
        // Nested, one level deep.
        assert!(
            mqtt["fields"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["key"] == "mapReportSettings" && f["type"] == "object")
        );
        assert_eq!(sections.last().unwrap()["path"], json!(["fake"]));
    }
}
