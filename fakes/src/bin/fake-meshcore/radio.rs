// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio: what it has and is set to, as the firmware keeps it.

use crate::frames::{hex_of, key_prefix, region_key};
use meshctl_fakes::now;
use std::collections::VecDeque;

/// Where its GPS says it is, in millionths of a degree: the Tower of
/// Hercules.
pub const GPS_AT: (i32, i32) = (43_385_833, -8_406_389);

/// The frequencies, in kHz, on which the firmware lets a client repeat.
pub const REPEAT_FREQUENCIES: [u32; 3] = [433_000, 869_495, 918_000];

/// The radio's own key: its first four bytes are its node number in meshctl.
pub const ME: [u8; 32] = [0xc0; 32];
/// How many contacts and channel slots it says it has room for.
pub const MAX_CONTACTS: u16 = 350;
pub const MAX_CHANNELS: u8 = 40;

/// What the control port has happen to every client.
#[derive(Debug, Clone)]
pub enum Event {
    /// A frame the radio pushes on its own.
    Push(Vec<u8>),
    /// The link drops.
    Drop,
}

/// A contact the radio keeps.
#[derive(Debug, Clone)]
pub struct Contact {
    pub key: [u8; 32],
    /// 1 chat, 2 repeater, 3 room, 4 sensor.
    pub kind: u8,
    /// Its lowest bit, a favourite; the rest, what it may ask for of the
    /// radio's telemetry.
    pub flags: u8,
    /// Its path out as the firmware keeps it, as a client gave it: its
    /// length byte, each hop's hash size less one in its top two bits and
    /// the hops in the rest, or [`NO_PATH`] when none is known; and its
    /// bytes, the rest zero.
    pub out_path_len: u8,
    pub out_path: [u8; 64],
    pub name: String,
    pub last_advert: u32,
    /// In millionths of a degree.
    pub lat: i32,
    pub lon: i32,
    pub last_modified: u32,
    /// How it behaves, as its kind has it.
    pub ways: Ways,
}

/// How a contact behaves: whether it answers, and as its kind has it, its
/// passwords, a room's posts, what the radio logged in to it as.
#[derive(Debug, Clone, Default)]
pub struct Ways {
    /// Whether it answers: acknowledges, pings, requests, logins; as one
    /// reached, or not.
    pub answers: bool,
    /// Its admin's password: a repeater's, a room's, a sensor's.
    pub admin_password: String,
    /// Its guests' password: a room's lets in to write; a repeater's or a
    /// sensor's, in as a guest, none if empty.
    pub guest_password: String,
    /// A room that says nothing to a wrong password, rather than letting in
    /// to read.
    pub strict: bool,
    /// Listed by the radio but not found to log in to, as when a splitter
    /// in between keeps contacts of its own.
    pub missing: bool,
    /// What the radio logged in to it as, by its access list's bits.
    pub login: Option<u8>,
    /// A room's posts: who wrote each, by the first four bytes of their
    /// key, what, and when by its clock.
    pub posts: Vec<([u8; 4], String, u32)>,
    /// The newest of a room's posts the radio has, as it tells the room on
    /// logging in.
    pub synced: u32,
    /// The latest said between it and the radio, and when.
    pub said: Option<(String, u32)>,
    /// The regions a repeater or a room says it serves, and how far behind
    /// its clock is.
    pub regions: String,
    pub behind: u32,
    /// The way to it a path discovery finds, repeater by repeater, by their
    /// keys, if fixed; if not, through Hill and Tower.
    pub route: Option<Vec<[u8; 32]>>,
    /// The scenario's run that brought it, if one did.
    pub run: Option<u32>,
}

impl Ways {
    /// As a contact of a kind behaves when nothing else is said: it answers;
    /// a repeater, a room or a sensor takes `admin` as its admin's password,
    /// a room `guest` as its guests'.
    pub fn of_kind(kind: u8) -> Self {
        let mut ways = Self {
            answers: true,
            ..Self::default()
        };
        if matches!(kind, 2..=4) {
            ways.admin_password = "admin".into();
            ways.regions = "*,galicia,".into();
        }
        if kind == 3 {
            ways.guest_password = "guest".into();
        }
        ways
    }
}

/// What the radio is set to, and what it holds.
pub struct Radio {
    pub name: String,
    pub lat: i32,
    pub lon: i32,
    /// In kHz and Hz.
    pub frequency: u32,
    pub bandwidth: u32,
    pub spreading_factor: u8,
    pub coding_rate: u8,
    pub tx_power: i8,
    pub repeat: bool,
    pub manual_add: bool,
    pub telemetry: u8,
    pub location_policy: u8,
    pub multi_acks: u8,
    /// Each hop's hash size, less one: 0 to 2.
    pub path_hash_mode: u8,
    /// Its receive delay base and airtime factor, in thousandths.
    pub tuning: (u32, u32),
    /// Which kinds it adds by itself, as bits, and up to how far.
    pub autoadd: (u8, u8),
    /// The region what it floods is scoped to, name and key.
    pub default_scope: Option<(String, [u8; 16])>,
    /// Where it was told it is, kept while its GPS is on and says instead.
    pub told: Option<(i32, i32)>,
    /// The region what it floods next goes in, as a client set it: none for
    /// its default.
    pub send_scope: Option<SendScope>,
    /// The latest said on each channel, by whom, and by its sender's clock.
    pub said: std::collections::HashMap<u8, (String, String, u32)>,
    /// Whether repeaters are heard passing on what is sent on a channel.
    pub echoes: bool,
    /// Its clock, as an offset from the host's: it goes only forward.
    pub clock_offset: i64,
    /// When it started, for its uptime.
    pub started: u32,
    /// How busy it hears the channel besides, in percent, from when, and
    /// the seconds received that way so far.
    pub busy: (u32, u32, u32),
    /// Its battery's voltage, in millivolts, when told one: as it goes
    /// otherwise, a little different each time it is asked.
    pub battery_mv: Option<u16>,
    pub contacts: Vec<Contact>,
    /// Its conversations, as it goes.
    pub chats: meshctl_fakes::chats::Chats,
    /// Each slot's name and secret, both empty when unset.
    pub channels: Vec<(String, [u8; 16])>,
    /// Messages heard, waiting to be pulled, as the frames that carry them,
    /// in the newer form (v3).
    pub queued: VecDeque<Vec<u8>>,
    /// The protocol version the last client said it understands, in its
    /// DEVICE_QUERY, as the firmware keeps one for the radio
    /// (`app_target_ver`): 0 until one says, and below 3, messages go in
    /// the older form.
    pub client_version: u8,
    /// How many nodes not known before have advertised, each with a key of
    /// its own.
    pub adverts: u16,
    /// Its model, as it says it.
    pub model: String,
    /// The firmware it says it runs.
    pub firmware: String,
}

/// A key told apart by its first byte, the rest made up from it.
/// A contact's path length byte when none is known, the firmware's
/// OUT_PATH_UNKNOWN: messages to it flood.
pub const NO_PATH: u8 = 0xff;

impl Contact {
    /// Whether no path to it is known: what goes to it floods.
    pub fn flood(&self) -> bool {
        self.out_path_len == NO_PATH
    }

    /// Hops on the path known to it, if one is.
    pub fn hops(&self) -> Option<u8> {
        (!self.flood()).then_some(self.out_path_len & 63)
    }
}

/// A path out of so many hops, made up, a byte each: through Tower last,
/// Hill before it; none known if none is said.
pub fn made_path(hops: Option<u8>) -> (u8, [u8; 64]) {
    let mut path = [0u8; 64];
    let Some(hops) = hops.map(|hops| hops.min(63)) else {
        return (NO_PATH, path);
    };
    let count = usize::from(hops);
    for (i, hop) in path.iter_mut().take(count).enumerate() {
        *hop = if i + 1 == count {
            key(0x55)[0]
        } else {
            key(0x52)[0]
        };
    }
    (hops, path)
}

pub fn key(first: u8) -> [u8; 32] {
    let mut key = [0u8; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = first.wrapping_add(u8::try_from(i).unwrap_or(0).wrapping_mul(7));
    }
    key
}

/// The region a client set for what the radio floods next.
#[derive(Clone, Copy)]
pub enum SendScope {
    Key([u8; 16]),
    Unscoped,
}

impl Radio {
    /// The region what it floods now goes in, in words.
    pub fn scope_words(&self) -> String {
        match (&self.send_scope, &self.default_scope) {
            (Some(SendScope::Key(key)), _) => format!("scoped to key {}", hex_of(&key[..4])),
            (Some(SendScope::Unscoped), _) => "unscoped".to_owned(),
            (None, Some((name, _))) => format!("in its default {name:?}"),
            (None, None) => "unscoped, its default".to_owned(),
        }
    }

    pub fn new() -> Self {
        let at = now();
        let contact = |first, kind, hops: Option<u8>, name: &str, lat, lon| Contact {
            key: key(first),
            kind,
            flags: 0,
            out_path_len: made_path(hops).0,
            out_path: made_path(hops).1,
            name: name.into(),
            last_advert: at - 600,
            lat,
            lon,
            last_modified: at - 600,
            ways: Ways::of_kind(kind),
        };
        let mut channels = vec![(String::new(), [0u8; 16]); usize::from(MAX_CHANNELS)];
        // Galicia's, as a radio there has them: the first after the preset
        // the mesh there uses, and then the provinces'. Each a #name, kept
        // as the apps keep it, without its `#`, its secret the start of the
        // SHA-256 of `#name`.
        for (slot, name) in [
            "NarrowFast",
            "Iberia",
            "Galicia",
            "ACoruña",
            "Lugo",
            "Ourense",
            "Pontevedra",
        ]
        .into_iter()
        .enumerate()
        {
            channels[slot] = (name.into(), region_key(name));
        }
        Self {
            // A ship of the Culture's, as Iain M. Banks named them: Just Testing.
            name: "Solo probando".into(),
            lat: 43_362_300,
            lon: -8_411_500,
            frequency: 869_618,
            bandwidth: 62_500,
            spreading_factor: 8,
            coding_rate: 8,
            tx_power: 22,
            repeat: false,
            manual_add: false,
            telemetry: 0,
            location_policy: 1,
            multi_acks: 0,
            // As a real radio has them: two-byte hashes, every kind added
            // and the oldest overwritten, no scope.
            path_hash_mode: 1,
            tuning: (0, 1000),
            autoadd: (31, 0),
            default_scope: None,
            told: None,
            send_scope: None,
            said: std::collections::HashMap::new(),
            echoes: true,
            clock_offset: -3600,
            started: at,
            busy: (0, at, 0),
            battery_mv: None,
            contacts: defaults(at, contact),
            chats: meshctl_fakes::chats::Chats::default(),
            channels,
            queued: VecDeque::new(),
            client_version: 0,
            adverts: 0,
            model: "Heltec V4".into(),
            firmware: "v1.18.0-fake".into(),
        }
    }

    /// Its clock, by the seconds.
    pub fn clock(&self) -> u32 {
        u32::try_from(i64::from(now()) + self.clock_offset).unwrap_or(0)
    }

    /// The first contact of a kind it keeps: 1 chat, 2 repeater, 3 room, 4
    /// sensor.
    pub fn first_of_kind(&self, kind: u8) -> Option<usize> {
        self.contacts.iter().position(|c| c.kind == kind)
    }

    /// A contact it keeps, by its key.
    pub fn keyed(&mut self, key: &[u8; 32]) -> Option<&mut Contact> {
        self.contacts.iter_mut().find(|c| c.key == *key)
    }
}

/// The contacts a radio keeps when it is told none, around A Coruña: Ana, a
/// companion; Hill and Tower, repeaters; Coruña room, a room with posts of
/// its own; and a sensor. None is special: what each does is its kind's.
fn defaults(
    at: u32,
    contact: impl Fn(u8, u8, Option<u8>, &str, i32, i32) -> Contact,
) -> Vec<Contact> {
    let ana = contact(0x41, 1, Some(0), "Ana", 43_365_000, -8_405_000);
    let mut monte = contact(0x52, 2, Some(1), "Hill repeater", 43_340_000, -8_380_000);
    // Its clock far behind, as real ones often are, and regions of its own.
    monte.ways.regions = "*,europe,galicia".into();
    monte.ways.behind = 86_400 * 900;
    let mut room = contact(0x53, 3, Some(2), "Coruña room", 43_370_000, -8_396_000);
    room.ways.guest_password = "room".into();
    room.ways.regions = "coruna,galicia,".into();
    room.ways.behind = 86_400 * 3;
    room.ways.posts = vec![
        (
            key_prefix(&key(0x53)),
            "Welcome to Coruña room".into(),
            at - 7200,
        ),
        (
            key_prefix(&key(0x41)),
            "Anyone up for Saturday's meetup?".into(),
            at - 3600,
        ),
        (
            key_prefix(&key(0x77)),
            "Count me in, I'm bringing the new antenna".into(),
            at - 1800,
        ),
    ];
    let torre = contact(0x55, 2, Some(0), "Tower repeater", 43_386_000, -8_406_000);
    let sensor = contact(0x54, 4, None, "Lighthouse sensor", 43_385_800, -8_406_400);
    vec![ana, monte, room, torre, sensor]
}
