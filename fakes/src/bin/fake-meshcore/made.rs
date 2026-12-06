// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The contacts the radio keeps, as its file and the API give them: who
//! each is, how it is reached, and how it behaves, as its kind has it. None
//! is special: a room is a room, a repeater a repeater, by its kind. Made
//! or changed, a contact is told to the radio's clients as an advert is;
//! gone, as the firmware tells them one deleted.

use crate::file::hex;
use crate::radio::{Contact, Event, MAX_CONTACTS, Radio, Ways};
use crate::radio::{NO_PATH, made_path};
use meshctl_fakes::api::Refusal;
use meshctl_fakes::now;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

const KINDS: [&str; 4] = ["chat", "repeater", "room", "sensor"];

/// A contact as the file and the API give it.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Given {
    /// Its key, in hex; one made up if not given.
    pub id: Option<String>,
    pub name: Option<String>,
    /// `chat`, `repeater`, `room` or `sensor`.
    pub kind: Option<String>,
    /// Hops on the path known to it; none, no path known. A path of so
    /// many hops is made up, a byte each, unless `out_path` gives it.
    pub path_len: Option<i8>,
    /// Its path out's length byte, as the firmware keeps it, over
    /// `path_len`: each hop's hash size less one in its top two bits, the
    /// hops in the rest; 255, none known.
    pub out_path_len: Option<u8>,
    /// Its path out: its bytes, in hex, 64 at most; or its hops, each a
    /// repeater's key in hex (a scenario's `{alias}` among them), of which
    /// it takes `path_hash_size` bytes, its length byte made of them.
    pub out_path: Option<PathGiven>,
    /// How many bytes of each hop's key a path given by its hops takes, as
    /// the firmware's path hash mode does: 1, 2 or 3; 1 if not said.
    pub path_hash_size: Option<u8>,
    /// Its flags, as the firmware keeps them, over which `favorite` says
    /// its lowest bit.
    pub flags: Option<u8>,
    /// When it last changed, and when it last advertised, in seconds since
    /// the epoch; now if not given.
    pub last_modified: Option<u32>,
    pub last_advert: Option<u32>,
    /// Where it is, in degrees; both, or none.
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub favorite: Option<bool>,
    /// Whether it answers: acknowledges, pings, requests, logins.
    pub answers: Option<bool>,
    /// Its admin's password: a repeater's, a room's, a sensor's.
    pub admin_password: Option<String>,
    /// Its guests' password: a room's to write; a repeater's or a sensor's
    /// to come in as a guest, none if empty.
    pub guest_password: Option<String>,
    /// A repeater's or a sensor's read-only password, to come in to read, as
    /// firmware 1.19 has; none if empty.
    pub read_only_password: Option<String>,
    /// What a companion tells the radio of its telemetry, asked: `base`,
    /// `location`, `environment`, a comma between; none, by default. And
    /// `console`: it runs the radio's commands on its console.
    pub shares_telemetry: Option<String>,
    /// A room that says nothing to a wrong password.
    pub strict: Option<bool>,
    /// Listed but not found to log in to.
    pub missing: Option<bool>,
    /// The way to it a path discovery finds, by the keys of the repeaters
    /// on it, in hex; none, through another repeater and Hércules Tower.
    pub route: Option<Vec<String>>,
    /// The regions a repeater or a room says it serves, as its CLI lists
    /// them, a comma between.
    pub regions: Option<String>,
    /// How far behind its clock is, as `900d` or `3h`; none, on time.
    pub clock_behind: Option<String>,
}

/// A contact's path out as given: its bytes, or its hops.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum PathGiven {
    Bytes(String),
    Hops(Vec<String>),
}

/// Bytes from their hex, as many as there are.
fn bytes_of(hex: &str) -> Option<Vec<u8>> {
    let hex = hex.trim();
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| {
            hex.get(i..i + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
        })
        .collect()
}

/// A path made of its hops, each so many bytes of a key, as the firmware
/// lays it: its length byte, the hash size less one in its top two bits,
/// the hops in the rest; and its bytes. Four bytes a hop is reserved, and
/// a path takes 64 bytes at most, as the firmware checks it.
fn path_of_hops(hops: &[String], size: u8) -> Result<(u8, [u8; 64]), String> {
    if !(1..=3).contains(&size) {
        return Err("path_hash_size: 1, 2 or 3".into());
    }
    let size = usize::from(size);
    if hops.len() > 63 || hops.len() * size > 64 {
        return Err(format!(
            "out_path: {} bytes a hop, {} hops at most",
            size,
            64 / size
        ));
    }
    let mut path = [0u8; 64];
    for (i, hop) in hops.iter().enumerate() {
        let key = bytes_of(hop)
            .filter(|key| key.len() >= size)
            .ok_or_else(|| format!("out_path: {hop}, a key in hex, {size} bytes at least"))?;
        path[i * size..(i + 1) * size].copy_from_slice(&key[..size]);
    }
    let count = u8::try_from(hops.len()).unwrap_or(63);
    let size = u8::try_from(size).unwrap_or(1);
    Ok((((size - 1) << 6) | count, path))
}

/// What a contact is made of, field by field.
pub fn schema() -> Value {
    // What a field is for, beyond its name, shown as its hint: names kept
    // short, not to take two lines.
    let helped = |mut field: Value, help: &str| {
        field["help"] = help.into();
        field
    };
    let field = |key: &str, label: &str, kind: &str, default: Value| json!({"key": key, "label": label, "type": kind, "default": default, "secret": false, "repeated": false});
    let repeated = |mut field: Value| {
        field["repeated"] = true.into();
        field
    };
    let bulk = |mut field: Value| {
        field["bulk"] = true.into();
        field
    };
    let mut kind = field("kind", "Kind", "enum", json!("chat"));
    kind["values"] = json!(KINDS);
    let mut path = helped(
        field("path_len", "Hops on its path", "integer", Value::Null),
        "A path of so many hops made up, through Hércules Tower then another repeater; empty, none known",
    );
    path["min"] = 0.into();
    path["max"] = 63.into();
    json!({"fields": [
        helped(field("id", "Key, in hex", "string", json!("")), "Empty, one made up"),
        field("name", "Name", "string", json!("")),
        bulk(kind),
        bulk(path),
        field("lat", "Latitude", "decimal", Value::Null),
        field("lon", "Longitude", "decimal", Value::Null),
        helped(field("out_path_len", "Path length byte", "integer", Value::Null), "As the firmware keeps it: the hash size less one in its top two bits, the hops in the rest; 255, none known; over its hops"),
        helped(field("out_path", "Path out", "string", json!("")), "Its bytes in hex, or its hops, a list of the repeaters' keys; empty, made up of its hops"),
        helped(field("path_hash_size", "Path hash size", "integer", Value::Null), "Bytes of each hop's key a path given by its hops takes: 1, 2 or 3"),
        helped(field("flags", "Flags byte", "integer", Value::Null), "As the firmware keeps it: its lowest bit, a favourite"),
        helped(field("last_modified", "Last changed", "integer", Value::Null), "Seconds since the epoch; empty, now"),
        helped(field("last_advert", "Last advertised", "integer", Value::Null), "Seconds since the epoch; empty, now"),
        bulk(field("favorite", "Favourite", "boolean", json!(false))),
        bulk(helped(field("answers", "Answers", "boolean", json!(true)), "Acknowledges, pings, requests, logins")),
        helped(field("admin_password", "Admin's password", "string", json!("")), "A repeater's, a room's or a sensor's"),
        helped(field("guest_password", "Guests' password", "string", json!("")), "Empty, none"),
        helped(field("read_only_password", "Read-only password", "string", json!("")), "A repeater's or a sensor's, to read, as firmware 1.19 has; empty, none"),
        helped(field("shares_telemetry", "Telemetry it tells", "string", json!("")), "A companion's, asked: base, location, environment, a comma between; empty, none. console: it runs the radio's commands on its console (firmware 1.19)"),
        bulk(field("strict", "A room that says nothing to a wrong password", "boolean", json!(false))),
        bulk(field("missing", "Listed but not found to log in to", "boolean", json!(false))),
        repeated(helped(field("route", "Discovered route", "string", json!([])), "What a path discovery finds: repeater keys in order; none, another repeater and Hércules Tower")),
        helped(field("regions", "Regions", "string", json!("")), "Those a repeater or a room serves, a comma between"),
        helped(field("clock_behind", "Clock behind", "string", json!("")), "How far behind its clock is, as 900d or 3h; empty, on time"),
    ]})
}

/// A key from its hex.
pub fn key_of(id: &str) -> Option<[u8; 32]> {
    let id = id.trim().to_lowercase();
    if id.len() != 64 {
        return None;
    }
    let mut key = [0u8; 32];
    for (byte, pair) in key.iter_mut().zip(id.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(key)
}

impl Given {
    /// A contact with this key, as this says it; what it does not say, as
    /// its kind has it, or, changing one, as `before` had it.
    fn contact(&self, key: [u8; 32], before: Option<&Ways>) -> Result<Contact, String> {
        let kind = match &self.kind {
            Some(name) => KINDS
                .iter()
                .position(|kind| kind == name)
                .ok_or_else(|| format!("kind: one of {}", KINDS.join(", ")))?,
            None => 0,
        };
        let kind = u8::try_from(kind + 1).unwrap_or(1);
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
        // What it did as the radio kept it (logged in, its posts), but what
        // it is given anew.
        let mut ways = before.cloned().unwrap_or_else(|| Ways::of_kind(kind));
        let fresh = Ways::of_kind(kind);
        ways.answers = self.answers.unwrap_or(fresh.answers);
        ways.admin_password = self.admin_password.clone().unwrap_or(fresh.admin_password);
        ways.guest_password = self.guest_password.clone().unwrap_or(fresh.guest_password);
        ways.read_only_password = self
            .read_only_password
            .clone()
            .unwrap_or(fresh.read_only_password);
        ways.shares = match &self.shares_telemetry {
            None => fresh.shares,
            Some(given) => shares_of(given)?,
        };
        ways.strict = self.strict.unwrap_or(false);
        ways.missing = self.missing.unwrap_or(false);
        ways.route = match &self.route {
            None => None,
            Some(keys) if keys.is_empty() => None,
            Some(keys) => Some(
                keys.iter()
                    .map(|id| key_of(id).ok_or_else(|| format!("route: {id}, not a contact's key")))
                    .collect::<Result<Vec<_>, String>>()?,
            ),
        };
        if ways.route.as_ref().is_some_and(|route| route.len() > 8) {
            return Err("route: eight repeaters at most".into());
        }
        ways.regions = match &self.regions {
            Some(regions) => regions.clone(),
            None if ways.regions.is_empty() => fresh.regions,
            None => ways.regions,
        };
        ways.behind = match self.clock_behind.as_deref().map(str::trim) {
            None => ways.behind,
            Some("") => 0,
            Some(behind) => {
                let behind = meshctl_fakes::stories::duration(behind)
                    .map_err(|wrong| format!("clock_behind: {wrong}"))?;
                u32::try_from(behind.as_secs()).unwrap_or(u32::MAX)
            }
        };
        // Its path: as given, byte for byte, or made up of its hops.
        let hops = self.path_len.and_then(|hops| u8::try_from(hops).ok());
        let (made_len, made) = made_path(hops);
        let (out_path_len, out_path) = match &self.out_path {
            // By its hops: its length byte made of them.
            Some(PathGiven::Hops(hops)) => path_of_hops(hops, self.path_hash_size.unwrap_or(1))?,
            Some(PathGiven::Bytes(given)) if !given.trim().is_empty() => {
                let bytes = bytes_of(given)
                    .filter(|bytes| bytes.len() <= 64)
                    .ok_or("out_path: up to 64 bytes, in hex")?;
                let mut path = [0u8; 64];
                path[..bytes.len()].copy_from_slice(&bytes);
                (self.out_path_len.unwrap_or(made_len), path)
            }
            _ => (self.out_path_len.unwrap_or(made_len), made),
        };
        if out_path_len != NO_PATH && out_path_len >> 6 == 3 {
            return Err(
                "out_path_len: a hash of 4 bytes is reserved, as the firmware has it".into(),
            );
        }
        let mut flags = self.flags.unwrap_or(0);
        if let Some(favorite) = self.favorite {
            flags = (flags & !1) | u8::from(favorite);
        }
        let at = now();
        Ok(Contact {
            key,
            kind,
            flags,
            out_path_len,
            out_path,
            name,
            last_advert: self.last_advert.unwrap_or(at),
            lat,
            lon,
            last_modified: self.last_modified.unwrap_or(at),
            ways,
        })
    }
}

/// How many of a contact's path bytes say something: as many as its length
/// byte says, its hops by its hash size; with none known, up to the last
/// that is not zero.
fn path_bytes(contact: &Contact) -> usize {
    match contact.hops() {
        Some(hops) => (usize::from(hops) * (usize::from(contact.out_path_len >> 6) + 1)).min(64),
        None => contact
            .out_path
            .iter()
            .rposition(|&b| b != 0)
            .map_or(0, |at| at + 1),
    }
}

/// Where a contact comes from: the crowd's, or made.
fn origin(contact: &Contact) -> &'static str {
    if contact.ways.crowd { "crowd" } else { "made" }
}

/// A contact as `/nodes` lists it, and, but `origin` and `last_advert`, as
/// the file and the API give it.
fn shown(contact: &Contact) -> Value {
    let placed = contact.lat != 0 || contact.lon != 0;
    json!({
        "id": hex(&contact.key),
        "origin": origin(contact),
        "name": contact.name,
        "kind": KINDS.get(usize::from(contact.kind.max(1)) - 1).copied().unwrap_or("chat"),
        "path_len": contact.hops(),
        "out_path_len": contact.out_path_len,
        // As many bytes as its length byte says, but all of them when it
        // says none and some were given.
        "out_path": hex(&contact.out_path[..path_bytes(contact)]),
        "flags": contact.flags,
        "last_modified": contact.last_modified,
        "lat": placed.then(|| f64::from(contact.lat) / 1e6),
        "lon": placed.then(|| f64::from(contact.lon) / 1e6),
        "favorite": contact.flags & 1 != 0,
        "answers": contact.ways.answers,
        "admin_password": contact.ways.admin_password,
        "guest_password": contact.ways.guest_password,
        "read_only_password": contact.ways.read_only_password,
        "shares_telemetry": shares_named(contact.ways.shares),
        "strict": contact.ways.strict,
        "missing": contact.ways.missing,
        "route": contact.ways.route.as_ref().map(|route| route.iter().map(|key| hex(key)).collect::<Vec<_>>()),
        "last_advert": contact.last_advert,
        "regions": contact.ways.regions,
        "clock_behind": (contact.ways.behind > 0).then(|| format!("{}s", contact.ways.behind)),
    })
}

/// The telemetry a companion tells, by name, as the firmware's bits.
const SHARED: [(&str, u8); 4] = [
    ("base", 0x01),
    ("location", 0x02),
    ("environment", 0x04),
    ("console", 0x08),
];

/// What a companion tells, as given: its names, a comma between.
fn shares_of(given: &str) -> Result<u8, String> {
    given
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .try_fold(0, |bits, name| {
            SHARED
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, bit)| bits | bit)
                .ok_or_else(|| {
                    format!("shares_telemetry: {name}: base, location, environment or console")
                })
        })
}

/// What a companion tells, as given back.
fn shares_named(bits: u8) -> String {
    SHARED
        .iter()
        .filter(|(_, bit)| bits & bit != 0)
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(",")
}

/// Every contact the radio keeps, as `/nodes` lists them.
pub fn all(radio: &Radio) -> Vec<Value> {
    radio.contacts.iter().map(shown).collect()
}

/// A contact as a file gives it again.
pub fn given(contact: &Contact) -> Value {
    let mut out = shown(contact);
    if let Some(fields) = out.as_object_mut() {
        fields.remove("origin");
        fields.retain(|_, value| !value.is_null());
    }
    out
}

/// The contact an id names: its key in hex, or enough of its start to tell
/// it from the rest.
pub fn find(radio: &Radio, id: &str) -> Result<usize, Refusal> {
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

/// The key a contact is given, or one made up, its first four bytes, its
/// number, its own.
fn key_for(radio: &Radio, given: &Given) -> Result<[u8; 32], String> {
    if let Some(id) = &given.id {
        let key = key_of(id).ok_or_else(|| format!("id: a key is 64 hex digits, not {id}"))?;
        if radio.contacts.iter().any(|c| c.key[..4] == key[..4]) {
            return Err(format!("id: {} is taken", hex(&key[..4])));
        }
        return Ok(key);
    }
    // As random as a real one looks, the same for the same contacts.
    let mut serial = u32::try_from(radio.contacts.len()).unwrap_or(0);
    loop {
        let key = crate::radio::seeded_key(&format!("made {serial}"));
        if !radio.contacts.iter().any(|c| c.key[..4] == key[..4]) {
            return Ok(key);
        }
        serial += 1;
    }
}

/// The contacts a file gives, in place of those the radio keeps.
pub fn from_file(radio: &mut Radio, contacts: &[Given]) -> Result<(), String> {
    if contacts.len() > usize::from(MAX_CONTACTS) {
        return Err(format!("fake.node: {MAX_CONTACTS} at most"));
    }
    radio.contacts.clear();
    for (at, given) in contacts.iter().enumerate() {
        let key = key_for(radio, given).map_err(|why| format!("fake.node[{at}]: {why}"))?;
        let contact = given
            .contact(key, None)
            .map_err(|why| format!("fake.node[{at}]: {why}"))?;
        radio.contacts.push(contact);
    }
    Ok(())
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
    let key = key_for(radio, given)?;
    let contact = given.contact(key, None)?;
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
    if let Some(id) = &given.id
        && key_of(id) != Some(key)
    {
        return Err(Refusal::Invalid(
            "id: a contact's key does not change".into(),
        ));
    }
    let before = radio.contacts[at].ways.clone();
    radio.contacts[at] = given
        .contact(key, Some(&before))
        .map_err(Refusal::Invalid)?;
    advertised(&key, events);
    Ok(())
}

/// Forgets a contact, and tells its clients, as the firmware does, given
/// how; not, as when a client of its own forgets it behind the others'
/// backs.
pub fn remove(
    radio: &mut Radio,
    id: &str,
    events: Option<&broadcast::Sender<Event>>,
) -> Result<(), Refusal> {
    let at = find(radio, id)?;
    let key = radio.contacts.remove(at).key;
    if let Some(events) = events {
        let mut deleted = vec![0x8f];
        deleted.extend(key);
        let _ = events.send(Event::Push(deleted));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_made_of_its_hops_as_the_firmware_lays_it() {
        let hops = vec![
            "555c636a71787f868d949ba2a9b0b7be".to_owned(),
            "525960676e757c838a91989fa6adb4bb".to_owned(),
        ];
        let (len, path) = path_of_hops(&hops, 1).unwrap();
        assert_eq!((len, &path[..3]), (2, &[0x55, 0x52, 0][..]));
        let (len, path) = path_of_hops(&hops, 3).unwrap();
        assert_eq!(len, (2 << 6) | 2);
        assert_eq!(&path[..7], &[0x55, 0x5c, 0x63, 0x52, 0x59, 0x60, 0]);
        // Four bytes a hop is reserved; 22 hops of three do not fit in 64.
        assert!(path_of_hops(&hops, 4).is_err());
        assert!(path_of_hops(&vec![hops[0].clone(); 22], 3).is_err());
        assert!(path_of_hops(&vec![hops[0].clone(); 21], 3).is_ok());
        // A key too short for its hash.
        assert!(path_of_hops(&["55".to_owned()], 2).is_err());
    }

    #[test]
    fn a_contact_is_made_changed_and_forgotten() {
        let mut radio = Radio::new();
        let (events, mut told) = broadcast::channel(16);
        let given = Given {
            name: Some("New repeater".into()),
            kind: Some("repeater".into()),
            path_len: Some(1),
            lat: Some(43.36),
            lon: Some(-8.41),
            admin_password: Some("clave".into()),
            ..Given::default()
        };
        let id = add(&mut radio, &given, &events).unwrap();
        assert!(matches!(told.try_recv(), Ok(Event::Push(push)) if push[0] == 0x80));
        let listed = all(&radio);
        let contact = listed.iter().find(|c| c["id"] == id.as_str()).unwrap();
        assert_eq!(contact["origin"], "made");
        assert_eq!(contact["kind"], "repeater");
        assert_eq!(contact["admin_password"], "clave");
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
        remove(&mut radio, &id, Some(&events)).unwrap();
        assert!(matches!(told.try_recv(), Ok(Event::Push(push)) if push[0] == 0x8f));
        assert!(matches!(
            remove(&mut radio, &id, Some(&events)),
            Err(Refusal::NotFound(_))
        ));
        // Quietly, nobody told.
        let quiet = add(
            &mut radio,
            &Given {
                name: Some("Quiet".into()),
                ..Given::default()
            },
            &events,
        )
        .unwrap();
        while told.try_recv().is_ok() {}
        remove(&mut radio, &quiet, None).unwrap();
        assert!(told.try_recv().is_err());
        // It starts with none.
        assert!(Radio::new().contacts.is_empty());
    }

    #[test]
    fn a_room_made_is_a_room() {
        let mut radio = Radio::new();
        let (events, _told) = broadcast::channel(16);
        let given = Given {
            name: Some("New room".into()),
            kind: Some("room".into()),
            ..Given::default()
        };
        let id = add(&mut radio, &given, &events).unwrap();
        let room = all(&radio)
            .into_iter()
            .find(|c| c["id"] == id.as_str())
            .unwrap();
        assert_eq!(room["admin_password"], "admin");
        assert_eq!(room["guest_password"], "guest");
    }

    #[test]
    fn what_a_contact_is_given_wrong_is_said() {
        let wrong = |given: Given| given.contact([1; 32], None).unwrap_err();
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
