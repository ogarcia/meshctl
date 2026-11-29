// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The contacts the radio keeps, as the API keeps them: Ana, the room, the
//! repeaters and the sensor, built in, as the radio's behaviour and its
//! scenarios use them; the crowd's; and those made through the API. Made
//! or changed, a contact is told to the radio's clients as an advert is;
//! gone, as the firmware tells them one deleted.

use crate::file::hex;
use crate::radio::{Contact, Event, MAX_CONTACTS, Radio};
use meshctl_fakes::api::Refusal;
use meshctl_fakes::now;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

/// The first bytes of the built-in contacts' keys: Ana, Monte, the room,
/// the sensor, Torre.
const BUILT_IN: [u8; 5] = [0x41, 0x52, 0x53, 0x54, 0x55];
/// The first byte of the crowd's keys.
const CROWD: u8 = 0xcc;
/// The first byte of the keys of those made through the API.
const MADE: u8 = 0xee;

const KINDS: [&str; 4] = ["chat", "repeater", "room", "sensor"];

/// A contact as the API is given it.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Given {
    pub name: Option<String>,
    /// `chat`, `repeater`, `room` or `sensor`.
    pub kind: Option<String>,
    /// Hops on the path known to it; none, no path known.
    pub path_len: Option<i8>,
    /// Where it is, in degrees; both, or none.
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub favorite: Option<bool>,
}

/// What a contact made through the API is made of, field by field.
pub fn schema() -> Value {
    let field = |key: &str, label: &str, kind: &str, default: Value| json!({"key": key, "label": label, "type": kind, "default": default, "secret": false, "repeated": false});
    let mut kind = field("kind", "Kind", "enum", json!("chat"));
    kind["values"] = json!(KINDS);
    let mut path = field(
        "path_len",
        "Hops on its path (empty, none known)",
        "integer",
        Value::Null,
    );
    path["min"] = 0.into();
    path["max"] = 63.into();
    // What many can be given at once: not their names, nor where they are.
    let mut favorite = field("favorite", "Favourite", "boolean", json!(false));
    for bulk in [&mut kind, &mut path, &mut favorite] {
        bulk["bulk"] = true.into();
    }
    json!({"fields": [
        field("name", "Name", "string", json!("")),
        kind,
        path,
        field("lat", "Latitude", "decimal", Value::Null),
        field("lon", "Longitude", "decimal", Value::Null),
        favorite,
    ]})
}

impl Given {
    /// A contact with this key, as this says it.
    fn contact(&self, key: [u8; 32]) -> Result<Contact, String> {
        let kind = match &self.kind {
            Some(name) => KINDS
                .iter()
                .position(|kind| kind == name)
                .ok_or_else(|| format!("kind: one of {}", KINDS.join(", ")))?,
            None => 0,
        };
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| format!("Nodo {}", hex(&key[..2])));
        if name.is_empty() || name.len() > 31 {
            return Err("name: 1 to 31 bytes".into());
        }
        if self.path_len.is_some_and(|hops| !(0..=63).contains(&hops)) {
            return Err("path_len: 0 to 63, or none".into());
        }
        #[allow(clippy::cast_possible_truncation)]
        let micro = |degrees: f64| (degrees * 1e6).round() as i32;
        let (lat, lon) = match (self.lat, self.lon) {
            (Some(lat), Some(lon))
                if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) =>
            {
                (micro(lat), micro(lon))
            }
            (None, None) => (0, 0),
            _ => return Err("lat, lon: both, within -90 to 90 and -180 to 180, or none".into()),
        };
        let at = now();
        Ok(Contact {
            key,
            kind: u8::try_from(kind + 1).unwrap_or(1),
            flags: u8::from(self.favorite.unwrap_or(false)),
            path_len: self.path_len.unwrap_or(-1),
            name,
            last_advert: at,
            lat,
            lon,
            last_modified: at,
        })
    }
}

/// What kind of contact a key is.
fn kind(key: &[u8; 32]) -> &'static str {
    match key[0] {
        first if BUILT_IN.contains(&first) && *key == crate::radio::key(first) => "built_in",
        CROWD => "crowd",
        _ => "made",
    }
}

/// Every contact the radio keeps, as `/nodes` lists them.
pub fn all(radio: &Radio) -> Vec<Value> {
    radio
        .contacts
        .iter()
        .map(|contact| {
            json!({
                "id": hex(&contact.key),
                "origin": kind(&contact.key),
                "name": contact.name,
                "kind": KINDS.get(usize::from(contact.kind.max(1)) - 1).copied().unwrap_or("chat"),
                "path_len": (contact.path_len >= 0).then_some(contact.path_len),
                "lat": (contact.lat != 0 || contact.lon != 0).then(|| f64::from(contact.lat) / 1e6),
                "lon": (contact.lat != 0 || contact.lon != 0).then(|| f64::from(contact.lon) / 1e6),
                "favorite": contact.flags & 1 != 0,
                "last_advert": contact.last_advert,
            })
        })
        .collect()
}

/// The contact an id names: its key in hex, or enough of its start to tell
/// it from the rest.
fn find(radio: &Radio, id: &str) -> Result<usize, Refusal> {
    let id = id.to_lowercase();
    let found: Vec<usize> = radio
        .contacts
        .iter()
        .enumerate()
        .filter(|(_, contact)| id.len() >= 8 && hex(&contact.key).starts_with(&id))
        .map(|(at, _)| at)
        .collect();
    match found.as_slice() {
        [at] => Ok(*at),
        [] => Err(Refusal::NotFound(format!("no contact {id}"))),
        _ => Err(Refusal::Invalid(format!(
            "{id}: more than one contact starts so"
        ))),
    }
}

/// Told to the radio's clients, as an advert of it.
fn advertised(key: &[u8; 32], events: &broadcast::Sender<Event>) {
    let mut push = vec![0x80];
    push.extend(key);
    let _ = events.send(Event::Push(push));
}

/// Makes a contact; its id.
pub fn add(
    radio: &mut Radio,
    given: &Given,
    events: &broadcast::Sender<Event>,
) -> Result<String, String> {
    if radio.contacts.len() >= usize::from(MAX_CONTACTS) {
        return Err(format!("the radio is full: {MAX_CONTACTS} contacts"));
    }
    let made = radio.contacts.iter().filter(|c| c.key[0] == MADE).count();
    let mut key = crate::radio::key(MADE);
    let mut serial = u32::try_from(made).unwrap_or(0);
    loop {
        key[1..5].copy_from_slice(&serial.to_be_bytes());
        if !radio.contacts.iter().any(|c| c.key[..4] == key[..4]) {
            break;
        }
        serial += 1;
    }
    let contact = given.contact(key)?;
    radio.contacts.push(contact);
    advertised(&key, events);
    Ok(hex(&key))
}

/// Has a contact be as given, wholly, but its key.
pub fn change(
    radio: &mut Radio,
    id: &str,
    given: &Given,
    events: &broadcast::Sender<Event>,
) -> Result<(), Refusal> {
    let at = find(radio, id)?;
    let key = radio.contacts[at].key;
    if kind(&key) == "built_in" {
        return Err(Refusal::Invalid(
            "Ana, the room, the repeaters and the sensor are built in: the radio's behaviour uses them".into(),
        ));
    }
    radio.contacts[at] = given.contact(key).map_err(Refusal::Invalid)?;
    advertised(&key, events);
    Ok(())
}

/// Forgets a contact, and tells its clients, as the firmware does.
pub fn remove(
    radio: &mut Radio,
    id: &str,
    events: &broadcast::Sender<Event>,
) -> Result<(), Refusal> {
    let at = find(radio, id)?;
    let key = radio.contacts[at].key;
    if kind(&key) == "built_in" {
        return Err(Refusal::Invalid(
            "Ana, the room, the repeaters and the sensor are built in: the radio's behaviour uses them".into(),
        ));
    }
    radio.contacts.remove(at);
    let mut deleted = vec![0x8f];
    deleted.extend(key);
    let _ = events.send(Event::Push(deleted));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contact_is_made_changed_and_forgotten() {
        let mut radio = Radio::new();
        let (events, mut told) = broadcast::channel(16);
        let given = Given {
            name: Some("Repetidor nuevo".into()),
            kind: Some("repeater".into()),
            path_len: Some(1),
            lat: Some(43.36),
            lon: Some(-8.41),
            ..Given::default()
        };
        let id = add(&mut radio, &given, &events).unwrap();
        assert!(matches!(told.try_recv(), Ok(Event::Push(push)) if push[0] == 0x80));
        let listed = all(&radio);
        let contact = listed.iter().find(|c| c["id"] == id.as_str()).unwrap();
        assert_eq!(contact["origin"], "made");
        assert_eq!(contact["kind"], "repeater");
        // Found by enough of its key.
        let renamed = Given {
            name: Some("Otro".into()),
            ..Given::default()
        };
        change(&mut radio, &id[..10], &renamed, &events).unwrap();
        let contact = all(&radio)
            .into_iter()
            .find(|c| c["id"] == id.as_str())
            .unwrap();
        assert_eq!(contact["name"], "Otro");
        assert_eq!(contact["kind"], "chat");
        let _ = told.try_recv();
        remove(&mut radio, &id, &events).unwrap();
        assert!(matches!(told.try_recv(), Ok(Event::Push(push)) if push[0] == 0x8f));
        assert!(matches!(
            remove(&mut radio, &id, &events),
            Err(Refusal::NotFound(_))
        ));
        let ana = hex(&crate::radio::key(0x41));
        assert!(matches!(
            remove(&mut radio, &ana, &events),
            Err(Refusal::Invalid(_))
        ));
    }

    #[test]
    fn what_a_contact_is_given_wrong_is_said() {
        let wrong = |given: Given| given.contact([1; 32]).unwrap_err();
        assert!(
            wrong(Given {
                kind: Some("toaster".into()),
                ..Given::default()
            })
            .contains("kind")
        );
        assert!(
            wrong(Given {
                lon: Some(1.0),
                ..Given::default()
            })
            .contains("lat")
        );
        assert!(
            wrong(Given {
                path_len: Some(70),
                ..Given::default()
            })
            .contains("path_len")
        );
    }
}
