// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio: what it has and is set to, as the firmware keeps it.

use crate::frames::hex_of;
use meshctl_fakes::now;
use std::collections::VecDeque;

/// Where its GPS says it is, in millionths of a degree: the Tower of
/// Hercules.
pub const GPS_AT: (i32, i32) = (43_385_833, -8_406_389);

/// The frequencies, in kHz, on which the firmware lets a client repeat.
pub const REPEAT_FREQUENCIES: [u32; 3] = [433_000, 869_495, 918_000];

/// The radio's own key, as it started: its file's `key`, a ship's, or one
/// at random; once, before anything reads it. Its first four bytes are its
/// node number in meshctl.
static OWN_KEY: std::sync::RwLock<Option<[u8; 32]>> = std::sync::RwLock::new(None);

/// Its own key, as it started; before it is set, as in a test, the one the
/// fake radios always had.
pub fn me() -> [u8; 32] {
    OWN_KEY
        .read()
        .ok()
        .and_then(|key| *key)
        .unwrap_or([0xc0; 32])
}

/// Sets its own key, as it starts, or anew, reset from the factory.
pub fn set_me(key: [u8; 32]) {
    if let Ok(mut own) = OWN_KEY.write() {
        *own = Some(key);
    }
}
/// How many contacts and channel slots it says it has room for.
pub const MAX_CONTACTS: u16 = 350;
/// Where a board with no clock of its own counts from as it boots, as the
/// firmware's `VolatileRTCClock`: 15 May 2024, 10:52:31 UTC.
pub const BOOTS_AT: u32 = 1_715_770_351;
/// How far off the host's its clock starts, unless told: an hour behind,
/// for a client to set it forward.
pub const CLOCK_STARTS: Option<i64> = Some(-3600);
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

impl Contact {
    /// Whether a repeater still has a node among its neighbours.
    pub fn hears(&self, other: &Contact) -> bool {
        !self
            .ways
            .forgotten
            .iter()
            .any(|start| other.key.starts_with(start))
    }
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
    /// A repeater's or a sensor's read-only password, as firmware 1.19's:
    /// in to read, which a subscription to its telemetry takes; none if
    /// empty.
    pub read_only_password: String,
    /// A repeater's neighbours it was told to forget, by the start of
    /// their keys: an empty one, every one.
    pub forgotten: Vec<Vec<u8>>,
    /// What a companion tells the radio of its telemetry, asked, as the
    /// firmware's `TELEM_PERM_*` bits: its battery (without which it says
    /// nothing), where it is, its sensors. None by default, as a factory
    /// companion. Above them, 0x08, that it runs the radio's commands on its
    /// console, as the firmware's remote CLI bit for the radio has it.
    pub shares: u8,
    /// What a repeater or a sensor was asked to send of its own accord, if
    /// anything.
    pub subscription: Option<Subscription>,
    /// A room that says nothing to a wrong password, rather than letting in
    /// to read.
    pub strict: bool,
    /// A board with a GPS, whose battery reading's multiplier can be set
    /// too, as a T-Beam's: what its console says of them.
    pub board: Option<Board>,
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
    /// keys, if fixed; if not, through another repeater and Hércules Tower.
    pub route: Option<Vec<[u8; 32]>>,
    /// The scenario's run that brought it, if one did.
    pub run: Option<u32>,
    /// One of the crowd's, which `crowd` makes again.
    pub crowd: bool,
    /// A repeater's, a room's or a sensor's settings, as its console reads
    /// them: by their names there, its factory's until first asked.
    pub settings: std::collections::BTreeMap<String, String>,
    /// A repeater's, a room's or a sensor's access list: each by its key,
    /// and its bits; none until first asked, then the radio as its admin
    /// and a companion to read (a sensor's, told its low alerts too).
    pub acl: Option<Vec<([u8; 32], u8)>>,
    /// A repeater's, a room's or a sensor's regions, as its console keeps
    /// them; none until first asked, then those `regions` lists, each
    /// under the wildcard.
    pub region_map: Option<RegionMap>,
}

/// The regions a node's console keeps, as `RegionMap` does.
#[derive(Debug, Clone, Default)]
pub struct RegionMap {
    /// Each by its name as put, `#` and all, its parent's (none for the
    /// wildcard), and whether it floods in it.
    pub regions: Vec<(String, Option<String>, bool)>,
    pub wildcard_flood: bool,
    pub home: Option<String>,
    pub default: Option<String>,
}

/// A subscription to a repeater's or a sensor's telemetry, as firmware 1.19
/// keeps one: the tag it sends it by, until when by the radio's clock, the
/// readings watched, each its channel, its LPP type and how far it has to
/// move, and what each was as last sent; none before the first.
#[derive(Debug, Clone, PartialEq)]
pub struct Subscription {
    pub tag: [u8; 4],
    pub until: u32,
    pub watched: Vec<(u8, u8, f64)>,
    pub sent: Option<Vec<f64>>,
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

/// A board's GPS and battery reading, as its console sets them.
#[derive(Debug, Clone, Default)]
pub struct Board {
    pub gps_on: bool,
    /// How often its GPS looks for where it is, in seconds; 0, all the time.
    pub gps_period: u32,
    /// How long its GPS looks the first time, in seconds; 0, no limit.
    pub first_fix: u32,
    /// What its battery's reading is multiplied by; 0, its board's own.
    pub adc_multiplier: f32,
}

/// What a board with its own battery reading multiplies it by.
pub const BOARD_ADC_MULTIPLIER: f32 = 2.0;

/// What the radio is set to, and what it holds.
pub struct Radio {
    pub name: String,
    /// What it was at random as it started, as its file asked.
    pub at_random: meshctl_fakes::names::AtRandom,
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
    /// Whether it is built letting its private key out and in, as the
    /// firmware is unless built more securely.
    pub key_export: bool,
    /// The commands it holds before answering, for a test to have later
    /// ones wait behind them.
    pub stalls: Vec<Stall>,
    /// Its clock: an hour behind the host's unless told; set by a client
    /// only forward, as the firmware has it.
    pub clock: meshctl_fakes::clock::Clock,
    /// How busy it hears the channel besides, in percent, from when, and
    /// the seconds received that way so far.
    pub busy: (u32, u32, u32),
    /// What went wrong, as its figures tell it, a bit each, as the
    /// firmware's err_flags: 0 for nothing.
    pub errors: u16,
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
    /// When its repeaters last answered a discovery, by its clock: four in
    /// two minutes at most, as each repeater does, here for all of them.
    pub discovered: Vec<u32>,
    /// Its model, as it says it.
    pub model: String,
    /// The firmware it says it runs.
    pub firmware: String,
    /// Its Wi-Fi, as a Heltec V4 built with it keeps it: the network and
    /// its password, both empty until set, and whether it uses it. None,
    /// built without it, as most radios are.
    pub wifi: Option<Wifi>,
    /// What only its console sets, as the firmware keeps them: its BLE pin
    /// and name (empty, its prefix and its name), listen before talk,
    /// interference threshold, AGC reset interval (in fours of seconds),
    /// boosted receive gain, flood and direct transmit delay factors, time
    /// zone and how often its GPS wakes (0, always on).
    pub ble_pin: u32,
    pub ble_name: String,
    pub cad: bool,
    pub int_thresh: u8,
    pub agc_reset: u8,
    pub rx_gain: bool,
    pub tx_delay: f32,
    pub direct_tx_delay: f32,
    pub tz_offset: f32,
    pub gps_period: u32,
    /// How long its GPS looks for a first fix, in seconds: 0, no limit.
    pub gps_first_fix: u32,
    /// How many fixes its GPS got in a row, as it was on.
    pub gps_fixes: u32,
    /// Whether its LoRa FEM amplifies what it hears, as a Heltec V4 can.
    pub fem_rx_gain: bool,
    /// What its battery reading is multiplied by.
    pub adc_multiplier: f32,
    /// Its screen's settings.
    pub ui: crate::console::Ui,
}

/// A Heltec V4's ADC multiplier, as its board has it by default.
pub const ADC_MULTIPLIER: f32 = 5.42;

/// The Public channel's key, as the firmware has it (`PUBLIC_GROUP_PSK`,
/// `izOH6cXN6mrJ5e26oRXNcg==`).
pub const PUBLIC_KEY: [u8; 16] = [
    0x8b, 0x33, 0x87, 0xe9, 0xc5, 0xcd, 0xea, 0x6a, 0xc9, 0xe5, 0xed, 0xba, 0xa1, 0x15, 0xcd, 0x72,
];

/// A radio's Wi-Fi, as its console sets and tells it.
#[derive(Debug, Clone)]
pub struct Wifi {
    pub ssid: String,
    pub password: String,
    pub enabled: bool,
    /// Whether it joined its network as it started: what it was set to
    /// then, as the firmware applies it only on a reboot.
    pub joined: bool,
}

impl Default for Wifi {
    /// As built: no network, and on, to join one once it has it.
    fn default() -> Self {
        Self {
            ssid: String::new(),
            password: String::new(),
            enabled: true,
            joined: false,
        }
    }
}

impl Wifi {
    /// Whether it has joined its network, as it started.
    pub fn connected(&self) -> bool {
        self.joined
    }

    /// Starts again on what it is set to now.
    pub fn restart(&mut self) {
        self.joined = self.enabled && !self.ssid.is_empty();
    }
}

/// A key told apart by its first byte, the rest made up from it.
/// A command the radio holds before answering it, its link doing nothing
/// meanwhile, as the firmware's loop takes one frame at a time: those of a
/// code, or starting so, or both; for so long; so many times, or always.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stall {
    pub code: Option<u8>,
    pub raw_prefix: Vec<u8>,
    pub ms: u64,
    pub times: Option<u32>,
}

/// A stall as given: its `code` by the firmware's name or its number, its
/// `raw_prefix` in hex, the code among it.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StallGiven {
    pub code: Option<CodeGiven>,
    pub raw_prefix: Option<String>,
    pub ms: u64,
    pub times: Option<u32>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(untagged)]
pub enum CodeGiven {
    Number(u8),
    Name(String),
}

impl StallGiven {
    /// Stalls in short, as a command line has them, a comma between:
    /// `CMD_GET_CONTACT_BY_KEY/1e41:17000*1`, what it holds (a command by
    /// name or as 0x1e, a raw prefix in hex, or both, a `/` between), for how
    /// many milliseconds, and how many times (none, always).
    pub fn compact(text: &str) -> Result<Vec<Self>, String> {
        text.split(',')
            .map(str::trim)
            .filter(|one| !one.is_empty())
            .map(|one| {
                let usage = || format!("stall: {one}, as CMD_…/hex:ms*times");
                let (what, rest) = one.rsplit_once(':').ok_or_else(usage)?;
                let (ms, times) = match rest.split_once('*') {
                    Some((ms, times)) => (ms, Some(times.parse().map_err(|_| usage())?)),
                    None => (rest, None),
                };
                let ms = ms.parse().map_err(|_| usage())?;
                let (code, raw_prefix) = match what.split_once('/') {
                    Some((code, raw)) => (Some(code), Some(raw)),
                    None if what.starts_with("CMD_") || what.starts_with("0x") => {
                        (Some(what), None)
                    }
                    None => (None, Some(what)),
                };
                let code = code
                    .map(|code| match code.strip_prefix("0x") {
                        Some(hex) => u8::from_str_radix(hex, 16)
                            .map(CodeGiven::Number)
                            .map_err(|_| usage()),
                        None => Ok(CodeGiven::Name(code.to_owned())),
                    })
                    .transpose()?;
                Ok(Self {
                    code,
                    raw_prefix: raw_prefix.map(str::to_owned),
                    ms,
                    times,
                })
            })
            .collect()
    }

    /// The stall it says, or what is wrong with it.
    pub fn stall(&self) -> Result<Stall, String> {
        let code = match &self.code {
            None => None,
            Some(CodeGiven::Number(code)) => Some(*code),
            Some(CodeGiven::Name(name)) => Some(
                crate::link::command_code(name)
                    .ok_or_else(|| format!("stall: no command {name}"))?,
            ),
        };
        let raw = self.raw_prefix.as_deref().unwrap_or("").trim();
        let raw_prefix = (0..raw.len())
            .step_by(2)
            .map(|i| {
                raw.get(i..i + 2)
                    .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            })
            .collect::<Option<Vec<u8>>>()
            .filter(|_| raw.len().is_multiple_of(2))
            .ok_or("stall: raw_prefix, in hex")?;
        if code.is_none() && raw_prefix.is_empty() {
            return Err("stall: a code, a raw_prefix, or both".into());
        }
        if self.ms > 600_000 {
            return Err("stall: ms, up to 600000".into());
        }
        Ok(Stall {
            code,
            raw_prefix,
            ms: self.ms,
            times: self.times,
        })
    }
}

impl Radio {
    /// How long to hold a command, if a stall takes it: the first that
    /// does, one of its times spent, gone once they all are.
    pub fn stall_for(&mut self, command: &[u8]) -> Option<u64> {
        let at = self.stalls.iter().position(|stall| {
            stall.code.is_none_or(|code| command.first() == Some(&code))
                && command.starts_with(&stall.raw_prefix)
        })?;
        let stall = &mut self.stalls[at];
        let ms = stall.ms;
        if let Some(times) = stall.times.as_mut() {
            *times = times.saturating_sub(1);
            if *times == 0 {
                self.stalls.remove(at);
            }
        }
        Some(ms)
    }
}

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

/// A path out of so many hops, made up, a byte each: through Hércules Tower
/// first, as `lab` has it, another repeater after it; none known if none is
/// said.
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

/// A key made up from a word, as random as a real one looks, the same
/// every time: the SHA-256 of it.
pub fn seeded_key(seed: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(seed.as_bytes()).into()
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
        // As the firmware makes them on its first start: Public, with the
        // key everyone knows, and the rest free (the `lab` scenario brings
        // some).
        let mut channels = vec![(String::new(), [0u8; 16]); usize::from(MAX_CHANNELS)];
        channels[0] = ("Public".into(), PUBLIC_KEY);
        Self {
            // A ship of the Culture's, as Iain M. Banks named them: the one
            // its key is, or one picked as it starts; its file names it
            // otherwise.
            name: meshctl_fakes::names::ship_keyed(&me())
                .unwrap_or_else(meshctl_fakes::names::a_ship)
                .long
                .into(),
            at_random: meshctl_fakes::names::AtRandom::default(),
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
            key_export: true,
            stalls: Vec::new(),
            clock: meshctl_fakes::clock::Clock::new(CLOCK_STARTS, Some(BOOTS_AT)),
            busy: (0, at, 0),
            errors: 0,
            battery_mv: None,
            contacts: Vec::new(),
            chats: meshctl_fakes::chats::Chats::default(),
            channels,
            queued: VecDeque::new(),
            client_version: 0,
            adverts: 0,
            discovered: Vec::new(),
            model: "Heltec V4".into(),
            firmware: "v1.19.0-fake".into(),
            wifi: Some(Wifi::default()),
            ble_pin: 0,
            ble_name: String::new(),
            cad: false,
            int_thresh: 0,
            agc_reset: 0,
            rx_gain: false,
            tx_delay: 0.0,
            direct_tx_delay: 0.0,
            tz_offset: 0.0,
            gps_period: 0,
            gps_first_fix: 3_600,
            gps_fixes: 0,
            fem_rx_gain: true,
            adc_multiplier: ADC_MULTIPLIER,
            ui: crate::console::Ui::default(),
        }
    }

    /// Its clock, by the seconds.
    pub fn clock(&self) -> u32 {
        self.clock.now().unwrap_or(0)
    }

    /// As it reboots or powers off: what it queued, in memory, lost; its
    /// contacts and settings, saved, kept; its Wi-Fi as set, applied.
    pub fn going_down(&mut self) {
        self.queued.clear();
        // It starts again by its newest contact, a second after it changed,
        // as the firmware does as it loads them, its clock of its own too.
        if let Some(newest) = self
            .contacts
            .iter()
            .map(|c| c.last_modified)
            .filter(|at| *at > 0)
            .max()
        {
            let back =
                meshctl_fakes::now().saturating_add(crate::commands::REBOOT_DOWN.as_secs() as u32);
            self.clock.reboot_at(newest.saturating_add(1), back);
        }
        if let Some(wifi) = self.wifi.as_mut() {
            wifi.restart();
        }
    }

    /// Its file system formatted, as the firmware's FACTORY_RESET: a new
    /// key, named after its first four bytes, as it makes one on its first
    /// start, and nothing it kept; where it is in the world, and what the
    /// fake is told, stay.
    pub fn factory_reset(&mut self) {
        let key = meshctl_fakes::names::a_key();
        set_me(key);
        self.reset_keyed(&key);
    }

    /// Back as it came, keyed with `key`.
    fn reset_keyed(&mut self, key: &[u8; 32]) {
        let mut factory = Self::new();
        factory.name = key[..4].iter().map(|b| format!("{b:02X}")).collect();
        factory.at_random = self.at_random;
        (factory.lat, factory.lon) = (self.lat, self.lon);
        factory.echoes = self.echoes;
        factory.key_export = self.key_export;
        factory.stalls = std::mem::take(&mut self.stalls);
        factory.clock = self.clock.clone();
        factory.busy = self.busy;
        factory.errors = self.errors;
        factory.battery_mv = self.battery_mv;
        factory.model = std::mem::take(&mut self.model);
        factory.firmware = std::mem::take(&mut self.firmware);
        factory.wifi = self.wifi.as_ref().map(|_| Wifi::default());
        *self = factory;
    }

    /// The first contact of a kind it keeps: 1 chat, 2 repeater, 3 room, 4
    /// sensor.
    pub fn first_of_kind(&self, kind: u8) -> Option<usize> {
        self.contacts.iter().position(|c| c.kind == kind)
    }

    /// A contact's access list, as it starts the first time it is asked:
    /// the radio as its admin, and a companion it keeps to read.
    pub fn seed_acl(&mut self, at: usize) {
        if self.contacts[at].ways.acl.is_some() {
            return;
        }
        let mut acl = vec![(me(), 3)];
        if let Some(companion) = self.first_of_kind(1) {
            let alerts = if self.contacts[at].kind == 4 { 0x40 } else { 0 };
            acl.push((self.contacts[companion].key, 1 | alerts));
        }
        self.contacts[at].ways.acl = Some(acl);
    }

    /// As it starts empty, but for its own settings, channels and where it
    /// is: no contacts, no conversations nor messages waiting, how it goes
    /// as by default.
    pub fn reset(&mut self) {
        self.contacts.clear();
        self.chats = meshctl_fakes::chats::Chats::default();
        self.queued.clear();
        self.said.clear();
        self.stalls.clear();
        self.echoes = true;
        self.key_export = true;
    }

    /// A contact it keeps, by its key.
    pub fn keyed(&mut self, key: &[u8; 32]) -> Option<&mut Contact> {
        self.contacts.iter_mut().find(|c| c.key == *key)
    }
}

#[cfg(test)]
mod factory {
    use super::*;

    #[test]
    fn from_the_factory_it_keeps_nothing_but_what_the_fake_is_told() {
        let mut radio = Radio::new();
        radio.contacts = crate::crowd::crowd(3, now(), &Default::default());
        radio.channels[1] = ("#test".into(), [7; 16]);
        radio.tx_power = 10;
        radio.echoes = false;
        radio.battery_mv = Some(3_700);
        radio.wifi = None;
        let key = [
            0xab, 0x01, 0x02, 0x0c, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9,
            9, 9, 9, 9, 9, 9, 9,
        ];
        radio.reset_keyed(&key);
        assert_eq!(radio.name, "AB01020C");
        assert!(radio.contacts.is_empty());
        assert_eq!(radio.channels[1].0, "");
        assert_eq!(radio.channels[0].0, "Public");
        assert_eq!(radio.tx_power, 22);
        assert!(!radio.echoes && radio.battery_mv == Some(3_700) && radio.wifi.is_none());
    }
}

#[cfg(test)]
mod stalls {
    use super::*;

    fn given(json: serde_json::Value) -> Result<Stall, String> {
        serde_json::from_value::<StallGiven>(json)
            .map_err(|error| error.to_string())?
            .stall()
    }

    #[test]
    fn a_stall_holds_what_it_names_so_many_times() {
        let mut radio = Radio::new();
        radio.stalls = vec![
            given(serde_json::json!({"code": "CMD_GET_CONTACT_BY_KEY", "raw_prefix": "1e41", "ms": 1500, "times": 1}))
                .unwrap(),
            given(serde_json::json!({"code": 0x16, "ms": 10})).unwrap(),
        ];
        // Another contact's lookup: not this one's.
        assert_eq!(radio.stall_for(&[0x1e, 0x52, 0x59]), None);
        assert_eq!(radio.stall_for(&[0x1e, 0x41, 0x48]), Some(1500));
        // Its one time spent: gone.
        assert_eq!(radio.stall_for(&[0x1e, 0x41, 0x48]), None);
        // With no times, always.
        assert_eq!(radio.stall_for(&[0x16, 0x03]), Some(10));
        assert_eq!(radio.stall_for(&[0x16, 0x03]), Some(10));
    }

    #[test]
    fn stalls_are_given_in_short_as_a_command_line_has_them() {
        let short = StallGiven::compact("CMD_GET_CONTACT_BY_KEY/1e41:17000*1, 0x16:5, 1e52:10")
            .unwrap()
            .iter()
            .map(StallGiven::stall)
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            short[0],
            Stall {
                code: Some(0x1e),
                raw_prefix: vec![0x1e, 0x41],
                ms: 17_000,
                times: Some(1)
            }
        );
        assert_eq!(
            short[1],
            Stall {
                code: Some(0x16),
                raw_prefix: Vec::new(),
                ms: 5,
                times: None
            }
        );
        assert_eq!(
            short[2],
            Stall {
                code: None,
                raw_prefix: vec![0x1e, 0x52],
                ms: 10,
                times: None
            }
        );
        assert!(StallGiven::compact("CMD_DEVICE_QUERY").is_err());
    }

    #[test]
    fn a_stall_names_something_to_hold() {
        assert!(given(serde_json::json!({"ms": 10})).is_err());
        assert!(given(serde_json::json!({"code": "CMD_NOTHING", "ms": 10})).is_err());
        assert!(given(serde_json::json!({"raw_prefix": "1e4", "ms": 10})).is_err());
        assert_eq!(
            given(serde_json::json!({"raw_prefix": "1E41", "ms": 10}))
                .unwrap()
                .raw_prefix,
            vec![0x1e, 0x41]
        );
    }
}

/// Its private key, as it lets it out: unlike the firmware's, which makes
/// its public key from it, the fake's carries it in its second half, after
/// a first one made from it.
pub fn private_key() -> [u8; 64] {
    use sha2::{Digest, Sha256};
    let me = me();
    let mut key = [0; 64];
    let made = Sha256::new()
        .chain_update(b"private")
        .chain_update(me)
        .finalize();
    key[..32].copy_from_slice(&made);
    key[32..].copy_from_slice(&me);
    key
}

/// The public key a private one let in stands for, as the fake keys them;
/// none for one of zeros, which the firmware takes for no key.
pub fn public_of(private: &[u8; 64]) -> Option<[u8; 32]> {
    if private[..32].iter().all(|b| *b == 0) {
        return None;
    }
    private[32..].try_into().ok()
}
