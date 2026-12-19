// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio: what it is set to, as it would keep it, and what it hands
//! its clients.

use crate::behaviour::{Origin, Peer};
use meshctl_fakes::{now, random};
use meshctl_proto::descriptors;
use meshctl_proto::meshtastic::{
    self as pb, AdminMessage, MeshPacket, admin_message, config, from_radio, module_config,
};
use prost::Message;
use prost_reflect::{DynamicMessage, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};

/// Its own node number, as it started: its file's `id`, a ship's, or one
/// at random; once, before anything reads it.
static OWN_NUM: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

/// How long it is down as it reboots: a radio on Wi-Fi back on it.
pub const REBOOT_DOWN: std::time::Duration = std::time::Duration::from_secs(8);

/// The seconds its admin waits before it reboots, a change saved
/// (`DEFAULT_REBOOT_SECONDS`, configuration.h).
pub const REBOOT_SECONDS: i32 = 7;

/// How far off the host's its clock starts, unless told: not at all.
pub const CLOCK_STARTS: Option<i64> = Some(0);

/// The firmware's build, as its clock takes no time before it
/// (`BUILD_EPOCH`): 1 January 2026.
const BUILD_EPOCH: u32 = 1_767_225_600;

/// How long the firmware takes a phone's time again after it last did,
/// to correct its clock's drift: half an hour.
const PHONE_TIME_AGAIN: u32 = 30 * 60;

/// Its own node number, as it started; before it is set, as in a test, the
/// one the fake radios always had.
pub fn me() -> u32 {
    OWN_NUM.get().copied().unwrap_or(0x1234_abcd)
}

/// Sets its own node number, once, as it starts.
pub fn set_me(num: u32) {
    let _ = OWN_NUM.set(num);
}
pub const PASSKEY: [u8; 8] = [7; 8];
/// What the neighbour gives out to change its settings.
pub const NODE_PASSKEY: [u8; 8] = [9; 8];
pub const BROADCAST: u32 = 0xffff_ffff;
/// A want_config nonce asking only for the settings, its own node among
/// them, as the firmware's SPECIAL_NONCE_ONLY_CONFIG.
pub const ONLY_CONFIG: u32 = 69_420;
/// A want_config nonce asking only for the nodes, as the firmware's
/// SPECIAL_NONCE_ONLY_NODES.
pub const ONLY_NODES: u32 = 69_421;
/// How long, its node list full, between two nodes let in from what it
/// hears, as the firmware's NODEDB_FULL_EVICTION_INTERVAL_MS: invented
/// senders, or a busy broker, do not push its neighbours out at once.
const FULL_ADMIT: std::time::Duration = std::time::Duration::from_secs(2);

/// How many nodes a board's node list holds, its own among them, as the
/// firmware's MAX_NUM_NODES: an ESP32-S3's by its flash (100 under 8 MB,
/// 200 with 8, 250 with 16), 120 an nRF52840's and any other ESP32's.
pub fn board_nodes(model: i32) -> usize {
    use pb::HardwareModel as H;
    match pb::HardwareModel::try_from(model) {
        Ok(H::TDeck | H::StationG2) => 250,
        Ok(H::HeltecV3 | H::HeltecWslV3 | H::HeltecWirelessTracker | H::SeeedXiaoS3) => 200,
        _ => 120,
    }
}

/// Óscar Pastoriza, the neighbour `lab` brings: heard directly, as tests
/// have one.
#[cfg(test)]
pub const NEIGHBOUR: u32 = 0x0bad_cafe;

/// What the control port has happen to every client.
#[derive(Debug, Clone)]
pub enum Event {
    /// Something heard, passed on.
    Heard(MeshPacket),
    /// The link drops.
    Drop,
    /// Room in its queue to the air again, so many slots, after it was
    /// full: told to every client unasked, as the firmware's
    /// `MeshService::loop` tells it.
    Room(u32),
    /// What it would publish to its MQTT broker, handed to its clients, as
    /// it goes to MQTT through them.
    Proxied(pb::MqttClientProxyMessage),
}

/// What the radio is set to, as it would keep it.
pub struct Radio {
    /// How its MQTT downlink goes, while it is set to read one.
    pub mqtt_state: Option<String>,
    /// The broker what its own clients write on a channel may go to too,
    /// as on its channel's uplink: only while its MQTT module's is that
    /// one; none, nowhere. Set by its file or its API, never a command.
    pub mqtt_uplink: Option<String>,
    /// Where what it publishes goes, to its MQTT link.
    pub uplinks: Option<tokio::sync::mpsc::UnboundedSender<MeshPacket>>,
    /// Where what a client hands it from its MQTT broker goes, its topic
    /// and payload, to its MQTT link.
    pub proxied: Option<tokio::sync::mpsc::UnboundedSender<(String, Vec<u8>)>>,
    /// Who it last said it was on its broker, not to say it again.
    pub uplinked_as: Option<pb::User>,
    /// What it was at random as it started, as its file asked.
    pub at_random: meshctl_fakes::names::AtRandom,
    /// How many nodes its node list holds, its own among them, if not its
    /// board's.
    pub max_nodes: Option<usize>,
    /// When it last let in a node from what it heard, its list full.
    pub last_full_admit: Option<std::time::Instant>,
    pub owner: pb::User,
    pub configs: BTreeMap<String, pb::Config>,
    pub modules: BTreeMap<String, pb::ModuleConfig>,
    pub channels: BTreeMap<i32, pb::Channel>,
    /// The nodes marked favourites.
    pub favorites: std::collections::BTreeSet<u32>,
    /// The nodes a client had it forget: left out of its node list.
    pub removed: std::collections::BTreeSet<u32>,
    /// Where it was told it is, fixed, as its own node says.
    pub fixed: Option<pb::Position>,
    /// Where a client last said it is, as a phone's GPS: its own position,
    /// in memory, unless it is fixed.
    pub told: Option<pb::Position>,
    /// Contacts a client added, as nodes it keeps.
    pub contacts: BTreeMap<u32, pb::User>,
    /// The nodes it sees, each with how it behaves: those made, and the
    /// crowd's.
    pub nodes: Vec<Peer>,
    /// Its conversations, as it goes.
    pub chats: meshctl_fakes::chats::Chats,
    /// The waypoints scenarios shared: by which run, from whom, on which
    /// slot, which.
    pub waypoints: Vec<(u32, u32, u32, pb::Waypoint)>,
    /// The firmware it says it runs.
    pub firmware: String,
    /// Its canned messages, split by `|`.
    pub canned_messages: String,
    /// Its ringtone, in RTTTL.
    pub ringtone: String,
    /// How it goes, as its device telemetry tells it.
    pub metrics: Metrics,
    /// Whether a neighbour passes on what it sends to a channel, which it
    /// hears and says so; if not, it tries again and again, and gives up
    /// saying nobody answered, as the firmware does.
    pub channel_relayed: bool,
    /// Whether it reboots after a change saved that the firmware reboots
    /// for, as it does; if not, it only says it would.
    pub reboots: bool,
    /// Whether a client opened an edit, its changes saved, and its reboot
    /// put off, until it commits it.
    pub editing: bool,
    /// Whether a reboot was asked since it started, a change saved: for
    /// tests.
    pub reboot_asked: bool,
    /// Its clock: right unless told otherwise; set by a client as the
    /// firmware takes a phone's time.
    pub clock: meshctl_fakes::clock::Clock,
}

/// How the radio goes, as its device telemetry tells it: its battery and
/// how busy it hears the channel and itself on it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Metrics {
    /// In percent, 101 as on USB, as the firmware says it; none, wandering
    /// a little each time it is told.
    pub battery: Option<u32>,
    /// How much of the time the channel is heard busy, in percent.
    pub channel: f32,
    /// How much of the time it sends, in percent, over the last hour.
    pub air: f32,
    /// Minutes until it may send again, its duty cycle spent, as the
    /// firmware counts them; none while it is not.
    pub silent_minutes: Option<u8>,
    /// The slots left in its queue to the air, each packet for the mesh
    /// taking one, none coming back until changed; none while it is not
    /// held so, all of its 16 free.
    pub queue_free: Option<u32>,
    /// How long each client waits between two packets of a kind, as its
    /// firmware paces them; the firmware's unless changed, for a test to
    /// have one refused.
    pub paces: Paces,
}

/// How long a client waits between two of a kind, in seconds, as the
/// firmware's PhoneAPI has it: a text; a position, waypoint, alert or
/// telemetry; a traceroute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paces {
    pub text: f64,
    pub reports: f64,
    pub traceroute: f64,
}

impl Default for Paces {
    fn default() -> Self {
        Self {
            text: 2.0,
            reports: 10.0,
            traceroute: 30.0,
        }
    }
}

impl Metrics {
    /// As the firmware tells them: its battery, the voltage that goes with
    /// it, and the rest.
    pub fn device(&self, uptime: u32) -> pb::DeviceMetrics {
        let battery = self.battery.unwrap_or_else(|| 70 + random(25) as u32);
        let voltage = if battery > 100 {
            4.25
        } else {
            3.3 + 0.9 * battery as f32 / 100.0
        };
        pb::DeviceMetrics {
            battery_level: Some(battery),
            voltage: Some(voltage),
            channel_utilization: Some(self.channel),
            air_util_tx: Some(self.air),
            uptime_seconds: Some(uptime),
        }
    }
}

/// A packet's id from one of the counters, each with its own top byte: the
/// rest moved on by when this run started, so that a run does not use the
/// ids of the one before, which a client would take for the same packets
/// heard again.
pub fn fresh_id(counter: &AtomicU32) -> u32 {
    static SALT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let salt = *SALT.get_or_init(|| now().wrapping_mul(97) & 0x00ff_ffff);
    let next = counter.fetch_add(1, Ordering::Relaxed);
    (next & 0xff00_0000) | (next.wrapping_add(salt) & 0x00ff_ffff)
}

/// Whether a config set reboots the radio, as the firmware's
/// handleSetConfig has it: LoRa applies live, device, power and display
/// only for some fields changed, the rest always.
fn config_reboots(old: Option<&pb::Config>, new: &pb::Config) -> bool {
    use config::PayloadVariant as C;
    match (
        old.and_then(|c| c.payload_variant.as_ref()),
        new.payload_variant.as_ref(),
    ) {
        (_, Some(C::Lora(_) | C::DeviceUi(_)) | None) => false,
        (Some(C::Device(a)), Some(C::Device(b))) => {
            a.button_gpio != b.button_gpio
                || a.buzzer_gpio != b.buzzer_gpio
                || a.role != b.role
                || a.rebroadcast_mode != b.rebroadcast_mode
        }
        (Some(C::Power(a)), Some(C::Power(b))) => {
            a.device_battery_ina_address != b.device_battery_ina_address
                || a.is_power_saving != b.is_power_saving
                || a.ls_secs != b.ls_secs
                || a.min_wake_secs != b.min_wake_secs
                || a.on_battery_shutdown_after_secs != b.on_battery_shutdown_after_secs
                || a.sds_secs != b.sds_secs
                || a.wait_bluetooth_secs != b.wait_bluetooth_secs
        }
        (Some(C::Display(a)), Some(C::Display(b))) => {
            a.screen_on_secs != b.screen_on_secs
                || a.flip_screen != b.flip_screen
                || a.oled != b.oled
                || a.displaymode != b.displaymode
        }
        _ => true,
    }
}

/// The name of the one part a `Config` or `ModuleConfig` carries.
pub fn part_name<M: Message>(carrier: &str, message: &M) -> Option<String> {
    let descriptor = descriptors().get_message_by_name(carrier)?;
    let dynamic = DynamicMessage::decode(descriptor, message.encode_to_vec().as_slice()).ok()?;
    dynamic.fields().next().map(|(f, _)| f.name().to_owned())
}

/// One of each part a carrier can hold, empty: every section the firmware
/// these protobufs describe would send.
pub fn every_part<M: Message + Default>(carrier: &str) -> BTreeMap<String, M> {
    let descriptor = descriptors()
        .get_message_by_name(carrier)
        .expect("described");
    descriptor
        .oneofs()
        .flat_map(|oneof| oneof.fields().collect::<Vec<_>>())
        .filter_map(|field| {
            let prost_reflect::Kind::Message(part) = field.kind() else {
                return None;
            };
            let mut whole = DynamicMessage::new(descriptor.clone());
            whole.set_field(&field, Value::Message(DynamicMessage::new(part)));
            let message = M::decode(whole.encode_to_vec().as_slice()).ok()?;
            Some((field.name().to_owned(), message))
        })
        .collect()
}

impl Radio {
    pub fn new() -> Self {
        let mut configs: BTreeMap<String, pb::Config> = every_part("meshtastic.Config");
        configs.insert(
            "device".into(),
            pb::Config {
                payload_variant: Some(config::PayloadVariant::Device(config::DeviceConfig {
                    role: config::device_config::Role::Client as i32,
                    node_info_broadcast_secs: 10_800,
                    ..Default::default()
                })),
            },
        );
        configs.insert(
            "lora".into(),
            pb::Config {
                payload_variant: Some(config::PayloadVariant::Lora(config::LoRaConfig {
                    use_preset: true,
                    region: config::lo_ra_config::RegionCode::Eu868 as i32,
                    // 2.8's narrow preset, as a radio there is set to: the
                    // primary channel is named after it.
                    modem_preset: config::lo_ra_config::ModemPreset::NarrowFast as i32,
                    hop_limit: 3,
                    tx_enabled: true,
                    ..Default::default()
                })),
            },
        );
        let mut modules: BTreeMap<String, pb::ModuleConfig> = every_part("meshtastic.ModuleConfig");
        modules.insert(
            "mqtt".into(),
            pb::ModuleConfig {
                payload_variant: Some(module_config::PayloadVariant::Mqtt(
                    // Off, with the firmware's defaults (Default.h): its
                    // public server, and encryption on, what it publishes
                    // sealed, what comes open dropped.
                    module_config::MqttConfig {
                        address: "mqtt.meshtastic.org".into(),
                        username: "meshdev".into(),
                        password: "large4cats".into(),
                        encryption_enabled: true,
                        root: "msh".into(),
                        ..Default::default()
                    },
                )),
            },
        );
        // As a radio comes, reset: the primary, unnamed, with the default
        // key, and the other seven free (the `lab` scenario brings some).
        let channels = (0..8)
            .map(|index| {
                let (role, name, psk) = match index {
                    0 => (pb::channel::Role::Primary, "", vec![1]),
                    _ => (pb::channel::Role::Disabled, "", vec![]),
                };
                let channel = pb::Channel {
                    index,
                    role: role as i32,
                    settings: Some(pb::ChannelSettings {
                        name: name.into(),
                        psk,
                        ..Default::default()
                    }),
                };
                (index, channel)
            })
            .collect();
        // A ship of the Culture's, as Iain M. Banks named them: the one its
        // number is, or one picked as it starts; its file names it otherwise.
        let ship =
            meshctl_fakes::names::ship_numbered(me()).unwrap_or_else(meshctl_fakes::names::a_ship);
        let (long_name, short_name) = (ship.long, ship.short);
        Self {
            mqtt_state: None,
            mqtt_uplink: None,
            uplinks: None,
            proxied: None,
            uplinked_as: None,
            at_random: meshctl_fakes::names::AtRandom::default(),
            max_nodes: None,
            last_full_admit: None,
            owner: pb::User {
                id: format!("!{:08x}", me()),
                long_name: long_name.into(),
                short_name: short_name.into(),
                hw_model: pb::HardwareModel::HeltecV3 as i32,
                ..Default::default()
            },
            configs,
            modules,
            channels,
            favorites: std::collections::BTreeSet::new(),
            removed: std::collections::BTreeSet::new(),
            fixed: None,
            told: None,
            contacts: BTreeMap::new(),
            nodes: Vec::new(),
            chats: meshctl_fakes::chats::Chats::default(),
            waypoints: Vec::new(),
            firmware: "0.0.0.fake".into(),
            canned_messages: String::new(),
            ringtone: String::new(),
            metrics: Metrics {
                battery: None,
                channel: 4.5,
                air: 0.8,
                silent_minutes: None,
                queue_free: None,
                paces: Paces::default(),
            },
            channel_relayed: true,
            reboots: true,
            editing: false,
            reboot_asked: false,
            clock: meshctl_fakes::clock::Clock::new(CLOCK_STARTS, None),
        }
    }

    /// A change saved: it reboots in its seconds if the firmware would,
    /// unless an edit is open, which reboots as it commits.
    fn saved(&mut self, reboots: bool) {
        if reboots && !self.editing {
            self.reboot_now();
        }
    }

    /// Reboots in its seconds, as its admin does after a reset, edit open
    /// or not; or says it would, told not to.
    fn reboot_now(&mut self) {
        self.reboot_asked = true;
        // An edit left open is lost as it reboots.
        self.editing = false;
        if self.reboots {
            meshctl_fakes::say!("reboots in {REBOOT_SECONDS} s, its change saved");
            meshctl_fakes::later(REBOOT_SECONDS, Some(REBOOT_DOWN));
        } else {
            meshctl_fakes::say!("a real radio would reboot now, its change saved");
        }
    }

    /// Forgets its nodes, as the firmware's `resetNodes`: but its
    /// favourites, if it keeps them; where it is, if not fixed.
    fn forget_nodes(&mut self, keep_favorites: bool) {
        if !keep_favorites {
            self.favorites.clear();
        }
        let gone: Vec<u32> = self
            .nodes
            .iter()
            .map(|peer| peer.num())
            .chain(self.contacts.keys().copied())
            .filter(|num| !self.favorites.contains(num))
            .collect();
        self.removed.extend(gone);
        let favorites = &self.favorites;
        self.contacts.retain(|num, _| favorites.contains(num));
        if self.fixed.is_none() {
            self.told = None;
        }
    }

    /// Back to its factory settings, as the firmware's `factoryReset`: its
    /// owner named after its number, its settings, modules and channels as
    /// it came, no nodes; its number and what the fake is told stay.
    fn factory_reset(&mut self) {
        let factory = Self::new();
        let tail = me() & 0xffff;
        self.owner = pb::User {
            long_name: format!("Meshtastic {tail:04x}"),
            short_name: format!("{tail:04x}"),
            ..factory.owner
        };
        self.configs = factory.configs;
        self.modules = factory.modules;
        self.channels = factory.channels;
        self.canned_messages = factory.canned_messages;
        self.ringtone = factory.ringtone;
        self.fixed = None;
        self.forget_nodes(false);
    }

    /// Everything a client asking for its configuration gets.
    pub fn configuration(&self, nonce: u32) -> Vec<from_radio::PayloadVariant> {
        use from_radio::PayloadVariant as V;
        let mine = V::MyInfo(pb::MyNodeInfo {
            my_node_num: me(),
            ..Default::default()
        });
        // As a Heltec V3 says it: Wi-Fi and Bluetooth, no Ethernet.
        let metadata = V::Metadata(pb::DeviceMetadata {
            firmware_version: self.firmware.clone(),
            hw_model: self.owner.hw_model,
            has_wifi: true,
            has_bluetooth: true,
            has_ethernet: false,
            ..Default::default()
        });
        let own = V::NodeInfo(pb::NodeInfo {
            num: me(),
            user: Some(self.owner.clone()),
            position: self.fixed.or(self.told),
            device_metrics: Some(self.metrics.device(meshctl_fakes::uptime())),
            ..Default::default()
        });
        // The nodes it sees, each as it keeps it; then the contacts added
        // to it, as nodes not heard yet; but those it was told to forget,
        // until it is restarted. From 2.8, as the firmware keeps them since
        // (its NodeDB shrunk): their long names in 24 bytes at most, a
        // character cut by that as `?`s, and without where they are or
        // their device's telemetry, which come after, as packets.
        let slim = self.slim();
        let mut others: Vec<_> = self
            .nodes
            .iter()
            .filter(|peer| !self.removed.contains(&peer.num()))
            .map(|peer| {
                let mut info = pb::NodeInfo {
                    is_favorite: self.favorites.contains(&peer.num()),
                    ..peer.info.clone()
                };
                if slim {
                    info.position = None;
                    info.device_metrics = None;
                    if let Some(user) = &mut info.user {
                        user.long_name = clamped(&user.long_name);
                    }
                }
                V::NodeInfo(info)
            })
            .collect();
        others.extend(self.contacts.iter().map(|(num, user)| {
            V::NodeInfo(pb::NodeInfo {
                num: *num,
                user: Some(user.clone()),
                is_favorite: self.favorites.contains(num),
                ..Default::default()
            })
        }));
        others.retain(|v| !matches!(v, V::NodeInfo(n) if self.removed.contains(&n.num)));
        // In the firmware's order (PhoneAPI's states): who it is, its own
        // node, its metadata, channels, settings and modules, then the other
        // nodes. Its special nonces ask for less: only the settings, or only
        // the nodes.
        let mut out = Vec::new();
        if nonce == ONLY_NODES {
            out.push(own);
            out.extend(others);
        } else {
            out.push(mine);
            out.push(own);
            out.push(metadata);
            out.extend(self.channels.values().cloned().map(V::Channel));
            out.extend(self.configs.values().cloned().map(V::Config));
            out.extend(self.modules.values().cloned().map(V::ModuleConfig));
            if nonce != ONLY_CONFIG {
                out.extend(others);
            }
        }
        out.push(V::ConfigCompleteId(nonce));
        // From 2.8, unless only the settings were asked for: what each node
        // last told, replayed, as heard then.
        if slim && nonce != ONLY_CONFIG {
            out.extend(self.replayed().into_iter().map(V::Packet));
        }
        out
    }

    /// Whether the firmware it says it runs is 2.8 or later, whose node
    /// list is slim, and replays what its nodes told after a client's
    /// configuration.
    pub fn slim(&self) -> bool {
        let mut parts = self
            .firmware
            .split('.')
            .map(|p| p.parse::<u32>().unwrap_or(0));
        let major = parts.next().unwrap_or(0);
        let minor = parts.next().unwrap_or(0);
        (major, minor) >= (2, 8)
    }

    /// As it starts empty, but for its own settings, channels and where it
    /// is: no nodes, contacts or favourites, no conversations, how it goes
    /// as by default.
    pub fn reset(&mut self) {
        self.nodes.clear();
        self.removed.clear();
        self.contacts.clear();
        self.favorites.clear();
        self.chats = meshctl_fakes::chats::Chats::default();
        self.metrics.silent_minutes = None;
        self.metrics.queue_free = None;
        self.metrics.paces = Paces::default();
    }

    /// The broker it may publish to, or none; who it is said again before
    /// the next text, once changed. Whether it changed.
    pub fn set_uplink(&mut self, named: Option<String>) -> bool {
        let named = named.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
        if self.mqtt_uplink == named {
            return false;
        }
        self.mqtt_uplink = named;
        self.uplinked_as = None;
        true
    }

    /// Says how its uplink is set, once changed.
    pub fn say_uplink(&self) {
        match &self.mqtt_uplink {
            Some(broker) => meshctl_fakes::say!(
                "MQTT UPLINK ON for {broker}: what its clients write on a channel with its uplink on is published there, while its MQTT module's broker is that one, for everyone on it to see"
            ),
            None => meshctl_fakes::say!("MQTT uplink off"),
        }
    }

    /// A text one of its clients sent to everyone on a channel, to its
    /// MQTT broker too, if its uplink is on; whether its channel's is, its
    /// MQTT link says.
    pub fn uplink(&self, packet: &MeshPacket) {
        if self.mqtt_uplink.is_none() || packet.to != BROADCAST {
            return;
        }
        if let Some(uplinks) = &self.uplinks {
            let _ = uplinks.send(packet.clone());
        }
    }

    /// Whether it drops a packet from its MQTT downlink, as the firmware's
    /// `shouldDropMqttDownlink` does: from a node in its LoRa's
    /// `ignore_incoming`, from one it ignores, from broadcast, or anything
    /// at all with its LoRa's `ignore_mqtt` on.
    pub fn drops_from_mqtt(&self, from: u32) -> bool {
        let lora = match self
            .configs
            .get("lora")
            .and_then(|c| c.payload_variant.as_ref())
        {
            Some(config::PayloadVariant::Lora(lora)) => Some(lora),
            _ => None,
        };
        lora.is_some_and(|l| l.ignore_mqtt || l.ignore_incoming.contains(&from))
            || self.peer(from).is_some_and(|p| p.info.is_ignored)
            || from == BROADCAST
    }

    /// How many nodes its node list holds, its own among them.
    pub fn node_cap(&self) -> usize {
        self.max_nodes
            .unwrap_or_else(|| board_nodes(self.owner.hw_model))
    }

    /// The nodes it keeps, as many as its list has: not those forgotten.
    pub fn kept_nodes(&self) -> usize {
        self.nodes
            .iter()
            .filter(|p| !self.removed.contains(&p.num()))
            .count()
    }

    /// Room for one more node in its list: there, or made as the firmware
    /// makes it (`getOrCreateMeshNode`), the one heard longest ago gone,
    /// one with no key first, never a favourite, one ignored or one whose
    /// key was verified; `heard`, for one heard, not more than one every so
    /// often while full. Whether there is room.
    pub fn make_room(&mut self, heard: bool) -> bool {
        // Its own node among them.
        if self.kept_nodes() + 1 < self.node_cap() {
            return true;
        }
        if heard
            && self
                .last_full_admit
                .is_some_and(|at| at.elapsed() < FULL_ADMIT)
        {
            return false;
        }
        if !self.evict_one() {
            return false;
        }
        if heard {
            self.last_full_admit = Some(std::time::Instant::now());
        }
        true
    }

    /// Takes one node out of its list, as the firmware does to make room:
    /// the one heard longest ago, one with no key first, never a favourite,
    /// one ignored or one whose key was verified. Whether there was one.
    fn evict_one(&mut self) -> bool {
        let evictable = |p: &Peer| {
            !self.removed.contains(&p.num())
                && !self.favorites.contains(&p.num())
                && !p.info.is_ignored
        };
        let keyless = |p: &Peer| p.info.user.as_ref().is_none_or(|u| u.public_key.is_empty());
        let oldest = |boring: bool| {
            self.nodes
                .iter()
                .enumerate()
                .filter(|(_, p)| evictable(p))
                .filter(|(_, p)| {
                    if boring {
                        keyless(p)
                    } else {
                        !p.info.is_key_manually_verified
                    }
                })
                .min_by_key(|(_, p)| p.info.last_heard)
                .map(|(at, _)| at)
        };
        let Some(at) = oldest(true).or_else(|| oldest(false)) else {
            return false;
        };
        let gone = self.nodes.remove(at);
        meshctl_fakes::say!("node list full: !{:08x} out", gone.num());
        true
    }

    /// Its node list within what it holds, as when told it holds fewer: the
    /// rest out, as the firmware makes room.
    pub fn trim_nodes(&mut self) {
        while self.kept_nodes() + 1 > self.node_cap() && self.evict_one() {}
    }

    /// Whether it has a channel in a slot, one it can send on: one there
    /// and not disabled. The firmware has no key for one that is not, and
    /// refuses what goes on it (Channels.cpp, `getKey`).
    pub fn has_channel(&self, index: u32) -> bool {
        i32::try_from(index)
            .ok()
            .and_then(|index| self.channels.get(&index))
            .is_some_and(|channel| {
                channel.settings.is_some() && channel.role != pb::channel::Role::Disabled as i32
            })
    }

    /// What it learns of a node from a packet it hears from it, as the
    /// firmware's NodeDB and modules do with every packet received: when
    /// it was heard, how (its signal, hops, whether through MQTT), and what
    /// it says, who it is, where, its telemetry, its status. Not what is
    /// older than what it has, as a packet heard back in time, of a
    /// history. Of the nodes it has only, and not itself.
    pub fn heard(&mut self, packet: &MeshPacket) {
        if packet.from == me() {
            return;
        }
        let at = packet.rx_time.filter(|at| *at > 0).unwrap_or_else(now);
        // One not known before: made, as the firmware's node list makes one
        // it hears, room made for it as it makes it, one every so often
        // while full.
        // One forgotten, listed again, as one new.
        let unknown = self.peer(packet.from).is_none();
        if unknown || self.removed.contains(&packet.from) {
            if !self.make_room(true) {
                return;
            }
            self.removed.remove(&packet.from);
        }
        if unknown {
            self.nodes.push(Peer {
                origin: Origin::Heard,
                answers: crate::behaviour::Answers::Never,
                ..Peer::made(pb::NodeInfo {
                    num: packet.from,
                    ..Default::default()
                })
            });
        }
        let Some(peer) = self.peer_mut(packet.from) else {
            return;
        };
        if at < peer.info.last_heard {
            return;
        }
        let info = &mut peer.info;
        info.last_heard = at;
        // Its signal as heard here over the air: not through MQTT.
        if !packet.via_mqtt {
            info.snr = packet.rx_snr;
        }
        info.via_mqtt = packet.via_mqtt;
        if packet.hop_start > 0 {
            info.hops_away = Some(packet.hop_start.saturating_sub(packet.hop_limit));
        }
        let Some(pb::mesh_packet::PayloadVariant::Decoded(data)) = &packet.payload_variant else {
            return;
        };
        let payload = data.payload.as_slice();
        match pb::PortNum::try_from(data.portnum) {
            Ok(pb::PortNum::NodeinfoApp) => {
                if let Ok(user) = pb::User::decode(payload) {
                    info.user = Some(user);
                }
            }
            Ok(pb::PortNum::PositionApp) => {
                if let Ok(position) = pb::Position::decode(payload)
                    && (position.latitude_i.is_some() || position.longitude_i.is_some())
                {
                    info.position = Some(position);
                }
            }
            Ok(pb::PortNum::TelemetryApp) => {
                match pb::Telemetry::decode(payload).map(|t| t.variant) {
                    Ok(Some(pb::telemetry::Variant::DeviceMetrics(metrics))) => {
                        info.device_metrics = Some(metrics);
                    }
                    Ok(Some(pb::telemetry::Variant::EnvironmentMetrics(metrics))) => {
                        peer.environment = Some(metrics);
                    }
                    _ => {}
                }
            }
            Ok(pb::PortNum::NodeStatusApp) => {
                if let Ok(said) = pb::StatusMessage::decode(payload) {
                    peer.status = Some(said.status).filter(|status| !status.is_empty());
                }
            }
            _ => {}
        }
    }

    /// The hops what it sends may take, as its LoRa settings say; three, the
    /// firmware's default, if they say none.
    pub fn hop_limit(&self) -> u32 {
        match self
            .configs
            .get("lora")
            .and_then(|c| c.payload_variant.as_ref())
        {
            Some(config::PayloadVariant::Lora(lora)) if lora.hop_limit > 0 => lora.hop_limit,
            _ => 3,
        }
    }

    /// What its nodes last told, as the 2.8 firmware replays it after a
    /// client's configuration (PhoneAPI.cpp, `makeReplay…Packet`): where
    /// each is, then its device's telemetry, its environment's, and its
    /// status, each a packet from it to everyone, heard when it was last,
    /// with an id that stays the same as long as what it says does.
    fn replayed(&self) -> Vec<MeshPacket> {
        let hop_limit = self.hop_limit();
        let heard = |peer: &Peer, kind: u32, port: pb::PortNum, payload: Vec<u8>| {
            let info = &peer.info;
            let (hop_start, hop_limit) = match info.hops_away {
                Some(hops) => (hop_limit, hop_limit.saturating_sub(hops)),
                None => (0, 0),
            };
            MeshPacket {
                from: info.num,
                to: BROADCAST,
                id: replay_id(info.num, info.last_heard, kind),
                // Only a time that is one, as the firmware gives it.
                rx_time: (info.last_heard >= 1_577_836_800).then_some(info.last_heard),
                channel: info.channel,
                rx_snr: info.snr,
                via_mqtt: info.via_mqtt,
                hop_start,
                hop_limit,
                priority: pb::mesh_packet::Priority::Background as i32,
                transport_mechanism: pb::mesh_packet::TransportMechanism::TransportLora as i32,
                payload_variant: Some(pb::mesh_packet::PayloadVariant::Decoded(pb::Data {
                    portnum: port as i32,
                    payload,
                    ..Default::default()
                })),
                ..Default::default()
            }
        };
        let shown = || {
            self.nodes
                .iter()
                .filter(|peer| !self.removed.contains(&peer.num()))
        };
        let mut out: Vec<MeshPacket> = shown()
            .filter_map(|peer| {
                let position = peer.info.position?;
                Some(heard(
                    peer,
                    pb::PortNum::PositionApp as u32,
                    pb::PortNum::PositionApp,
                    position.encode_to_vec(),
                ))
            })
            .collect();
        out.extend(shown().filter_map(|peer| {
            let metrics = peer.info.device_metrics?;
            let telemetry = pb::Telemetry {
                time: peer.info.last_heard,
                variant: Some(pb::telemetry::Variant::DeviceMetrics(metrics)),
            };
            // The variant's own tag tells it from the environment's.
            Some(heard(
                peer,
                2,
                pb::PortNum::TelemetryApp,
                telemetry.encode_to_vec(),
            ))
        }));
        out.extend(shown().filter_map(|peer| {
            let metrics = peer.environment.clone()?;
            let telemetry = pb::Telemetry {
                time: peer.info.last_heard,
                variant: Some(pb::telemetry::Variant::EnvironmentMetrics(metrics)),
            };
            Some(heard(
                peer,
                3,
                pb::PortNum::TelemetryApp,
                telemetry.encode_to_vec(),
            ))
        }));
        out.extend(shown().filter_map(|peer| {
            let said = pb::StatusMessage {
                status: peer.status.clone()?,
            };
            Some(heard(
                peer,
                pb::PortNum::NodeStatusApp as u32,
                pb::PortNum::NodeStatusApp,
                said.encode_to_vec(),
            ))
        }));
        out
    }

    /// Takes where a client says it is, a position sent to its own node, as
    /// the firmware does: its own from then, in memory; but for its time,
    /// let be while its position is fixed. What it did, in words.
    pub fn told_position(&mut self, position: pb::Position) -> String {
        if self.fixed.is_some() {
            return "a position from the client, let be: the radio's is fixed".into();
        }
        let degrees = |value: Option<i32>| f64::from(value.unwrap_or(0)) * 1e-7;
        let said = format!(
            "where the client says the radio is: {:.5}, {:.5}",
            degrees(position.latitude_i),
            degrees(position.longitude_i)
        );
        self.told = Some(position);
        said
    }

    /// Has its position fixed, or no longer, as the firmware does along
    /// with setting or removing one.
    pub fn fix(&mut self, fixed: bool) {
        let entry = self
            .configs
            .entry("position".to_owned())
            .or_insert_with(|| pb::Config {
                payload_variant: Some(config::PayloadVariant::Position(
                    config::PositionConfig::default(),
                )),
            });
        if let Some(config::PayloadVariant::Position(position)) = &mut entry.payload_variant {
            position.fixed_position = fixed;
        }
    }

    /// Takes in an admin message; returns the answer, if it asks for one.
    pub fn admin(&mut self, admin: AdminMessage) -> Option<AdminMessage> {
        use admin_message::PayloadVariant as A;
        let answer = |variant| {
            Some(AdminMessage {
                session_passkey: PASSKEY.to_vec(),
                payload_variant: Some(variant),
            })
        };
        // From a client, as all of this is, it takes no passkey: the
        // firmware asks for it only of admin from another node, and has every
        // client's packet from 0 (AdminModule.cpp, MeshService.cpp).
        match admin.payload_variant? {
            A::GetOwnerRequest(_) => answer(A::GetOwnerResponse(self.owner.clone())),
            A::GetCannedMessageModuleMessagesRequest(_) => answer(
                A::GetCannedMessageModuleMessagesResponse(self.canned_messages.clone()),
            ),
            A::SetCannedMessageModuleMessages(messages) => {
                meshctl_fakes::say!("canned messages: {messages}");
                self.canned_messages = messages;
                None
            }
            A::GetRingtoneRequest(_) => answer(A::GetRingtoneResponse(self.ringtone.clone())),
            A::SetRingtoneMessage(ringtone) => {
                meshctl_fakes::say!("ringtone: {ringtone}");
                self.ringtone = ringtone;
                None
            }
            // As the firmware's handleSetOwner: an empty name left as it
            // was; saved, and rebooting, only if something changed.
            A::SetOwner(owner) => {
                meshctl_fakes::say!("owner: {} / {}", owner.long_name, owner.short_name);
                let mut new = self.owner.clone();
                if !owner.long_name.is_empty() {
                    new.long_name = owner.long_name;
                }
                if !owner.short_name.is_empty() {
                    new.short_name = owner.short_name;
                }
                new.is_licensed = owner.is_licensed;
                if owner.is_unmessagable.is_some() {
                    new.is_unmessagable = owner.is_unmessagable;
                }
                let changed = new != self.owner;
                self.owner = new;
                if changed {
                    self.saved(true);
                }
                None
            }
            A::SetConfig(config) => {
                let name = part_name("meshtastic.Config", &config)?;
                meshctl_fakes::say!("config.{name}: {config:?}");
                let reboots = config_reboots(self.configs.get(&name), &config);
                self.configs.insert(name, config);
                self.saved(reboots);
                None
            }
            // Every module reboots it, as the firmware's
            // handleSetModuleConfig, but its status message and beacon.
            A::SetModuleConfig(module) => {
                let name = part_name("meshtastic.ModuleConfig", &module)?;
                meshctl_fakes::say!("module.{name}: {module:?}");
                let reboots = !matches!(name.as_str(), "statusmessage" | "mesh_beacon");
                self.modules.insert(name, module);
                self.saved(reboots);
                None
            }
            A::SetChannel(channel) => {
                meshctl_fakes::say!(
                    "channel {}: {:?}",
                    channel.index,
                    channel.settings.as_ref().map(|s| &s.name)
                );
                self.channels.insert(channel.index, channel);
                None
            }
            A::SetFixedPosition(position) => {
                meshctl_fakes::say!(
                    "fixed position: {:?}, {:?}, {:?} m",
                    position.latitude_i,
                    position.longitude_i,
                    position.altitude
                );
                self.fixed = Some(position);
                self.fix(true);
                None
            }
            A::RemoveFixedPosition(_) => {
                meshctl_fakes::say!("fixed position removed");
                self.fixed = None;
                self.fix(false);
                None
            }
            A::BeginEditSettings(_) => {
                meshctl_fakes::say!("begin edit");
                self.editing = true;
                None
            }
            // Committed, it always reboots, as the firmware does.
            A::CommitEditSettings(_) => {
                meshctl_fakes::say!("commit edit");
                self.editing = false;
                self.saved(true);
                None
            }
            A::SetFavoriteNode(num) => {
                meshctl_fakes::say!("favourite: !{num:08x}");
                self.favorites.insert(num);
                None
            }
            // Kept as a favourite, so it is not the first to go, as the
            // firmware does, but on a Client Base, whose favourites mean
            // more.
            A::AddContact(contact) => {
                use config::device_config::Role;
                meshctl_fakes::say!("contact: !{:08x}", contact.node_num);
                if let Some(user) = contact.user {
                    self.removed.remove(&contact.node_num);
                    self.contacts.insert(contact.node_num, user);
                    let base = matches!(
                        self.configs
                            .get("device")
                            .and_then(|c| c.payload_variant.as_ref()),
                        Some(config::PayloadVariant::Device(device))
                            if device.role() == Role::ClientBase
                    );
                    if !base {
                        self.favorites.insert(contact.node_num);
                    }
                }
                None
            }
            A::RemoveByNodenum(num) => {
                meshctl_fakes::say!("forgotten: !{num:08x}");
                self.removed.insert(num);
                None
            }
            // As the firmware's admin does: after so many seconds, a
            // negative number calling off what was pending.
            A::RebootSeconds(seconds) => {
                meshctl_fakes::say!("reboots in {seconds} s");
                meshctl_fakes::later(seconds, Some(REBOOT_DOWN));
                None
            }
            A::ShutdownSeconds(seconds) => {
                meshctl_fakes::say!("shuts down in {seconds} s");
                meshctl_fakes::later(seconds, None);
                None
            }
            // Its favourites kept if asked, or always as a base or router,
            // which relay through them; then it reboots, as the firmware.
            A::NodedbReset(keep) => {
                use config::device_config::Role;
                let role = match self
                    .configs
                    .get("device")
                    .and_then(|c| c.payload_variant.as_ref())
                {
                    Some(config::PayloadVariant::Device(device)) => device.role(),
                    _ => Role::Client,
                };
                let keep =
                    keep || matches!(role, Role::ClientBase | Role::Router | Role::RouterLate);
                meshctl_fakes::say!(
                    "forgets its nodes{}",
                    if keep { ", but its favourites" } else { "" }
                );
                self.forget_nodes(keep);
                self.reboot_now();
                None
            }
            // Its key kept or not, the same here: the fake has none.
            A::FactoryResetConfig(_) | A::FactoryResetDevice(_) => {
                meshctl_fakes::say!("goes back to its factory settings");
                self.factory_reset();
                self.reboot_now();
                None
            }
            A::RemoveFavoriteNode(num) => {
                meshctl_fakes::say!("no longer favourite: !{num:08x}");
                self.favorites.remove(&num);
                None
            }
            // A node ignored, as the firmware marks it in its node list:
            // what comes from it through MQTT is dropped.
            A::SetIgnoredNode(num) => {
                meshctl_fakes::say!("ignored: !{num:08x}");
                if let Some(peer) = self.peer_mut(num) {
                    peer.info.is_ignored = true;
                }
                None
            }
            A::RemoveIgnoredNode(num) => {
                meshctl_fakes::say!("no longer ignored: !{num:08x}");
                if let Some(peer) = self.peer_mut(num) {
                    peer.info.is_ignored = false;
                }
                None
            }
            // A node muted, or no longer, as the firmware takes it: a toggle.
            A::ToggleMutedNode(num) => {
                meshctl_fakes::say!("muted toggled: !{num:08x}");
                if let Some(peer) = self.peer_mut(num) {
                    peer.info.is_muted = !peer.info.is_muted;
                }
                None
            }
            // A phone's time, as the firmware's perhapsSetRTC takes it, of
            // NTP's quality: if it knew none better, or again half an hour
            // after it last took one; never one before its build.
            A::SetTimeOnly(secs) => {
                let again = self
                    .clock
                    .told_at()
                    .is_none_or(|at| now().saturating_sub(at) >= PHONE_TIME_AGAIN);
                if secs < BUILD_EPOCH {
                    meshctl_fakes::say!("time {secs} ignored: before its build");
                } else if again {
                    self.clock.tell(secs);
                    meshctl_fakes::say!(
                        "clock set, {} s off now",
                        i64::from(secs) - i64::from(now())
                    );
                } else {
                    meshctl_fakes::say!("time {secs} ignored: set less than half an hour ago");
                }
                None
            }
            other => {
                meshctl_fakes::say!("admin, ignored: {other:?}");
                None
            }
        }
    }
}

/// A replayed packet's id, as the firmware makes it (`makeReplayPacketId`):
/// the same for the same node, time and kind, never 0.
pub fn replay_id(num: u32, at: u32, kind: u32) -> u32 {
    let id = num
        .wrapping_mul(2_654_435_761)
        .wrapping_add(at)
        .wrapping_mul(2_654_435_761)
        .wrapping_add(kind);
    id.max(1)
}

/// A long name as the 2.8 firmware keeps it (`clampLongName`): 24 bytes at
/// most, and a character the cut falls in, each of its bytes left as a
/// `?`, as `sanitizeUtf8` does (firmware issue #12551).
pub fn clamped(name: &str) -> String {
    const MOST: usize = 24;
    let bytes = name.as_bytes();
    if bytes.len() <= MOST {
        return name.to_owned();
    }
    let cut = &bytes[..MOST];
    let whole = match std::str::from_utf8(cut) {
        Ok(_) => MOST,
        Err(error) => error.valid_up_to(),
    };
    let mut kept = String::from_utf8_lossy(&cut[..whole]).into_owned();
    kept.extend(std::iter::repeat_n('?', MOST - whole));
    kept
}

#[cfg(test)]
mod slim {
    use super::{clamped, replay_id};

    #[test]
    fn a_long_name_is_cut_as_the_firmware_cuts_it() {
        assert_eq!(clamped("Short"), "Short");
        // 21 bytes and a 4-byte emoji: 25, cut within the emoji.
        assert_eq!(
            clamped("OASIS Netrunner Fijo \u{1f4e1}"),
            "OASIS Netrunner Fijo ???"
        );
        assert_eq!(
            clamped("abcdefghijklmnopqrstuvwxyz"),
            "abcdefghijklmnopqrstuvwx"
        );
    }

    #[test]
    fn a_replayed_id_is_the_firmwares() {
        let h = 0x1234_abcd_u32
            .wrapping_mul(2_654_435_761)
            .wrapping_add(1_000);
        assert_eq!(
            replay_id(0x1234_abcd, 1_000, 3),
            h.wrapping_mul(2_654_435_761).wrapping_add(3)
        );
        assert_ne!(replay_id(1, 2, 3), replay_id(1, 2, 4));
    }
}

#[cfg(test)]
mod learning {
    use super::*;

    /// A packet heard from the neighbour, on a port, at a time.
    fn from_neighbour(port: pb::PortNum, payload: Vec<u8>, at: u32) -> MeshPacket {
        MeshPacket {
            from: NEIGHBOUR,
            to: BROADCAST,
            rx_time: Some(at),
            rx_snr: 4.5,
            hop_start: 3,
            hop_limit: 2,
            payload_variant: Some(pb::mesh_packet::PayloadVariant::Decoded(pb::Data {
                portnum: port as i32,
                payload,
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    /// A radio that hears its neighbour, as `lab` has it.
    fn with_neighbour() -> Radio {
        let mut radio = Radio::new();
        radio.nodes.push(Peer::made(pb::NodeInfo {
            num: NEIGHBOUR,
            last_heard: now(),
            ..Default::default()
        }));
        radio
    }

    fn telemetry(variant: pb::telemetry::Variant, at: u32) -> Vec<u8> {
        pb::Telemetry {
            time: at,
            variant: Some(variant),
        }
        .encode_to_vec()
    }

    #[test]
    fn what_a_node_says_is_learnt_as_it_is_heard() {
        let mut radio = with_neighbour();
        let at = now() + 60;
        let battery = pb::telemetry::Variant::DeviceMetrics(pb::DeviceMetrics {
            battery_level: Some(42),
            ..Default::default()
        });
        let warm = pb::telemetry::Variant::EnvironmentMetrics(pb::EnvironmentMetrics {
            temperature: Some(21.5),
            ..Default::default()
        });
        let status = pb::StatusMessage {
            status: "On the hill".into(),
        };
        radio.heard(&from_neighbour(
            pb::PortNum::TelemetryApp,
            telemetry(battery, at),
            at,
        ));
        radio.heard(&from_neighbour(
            pb::PortNum::TelemetryApp,
            telemetry(warm, at),
            at,
        ));
        radio.heard(&from_neighbour(
            pb::PortNum::NodeStatusApp,
            status.encode_to_vec(),
            at,
        ));
        let peer = radio.peer(NEIGHBOUR).unwrap();
        assert_eq!(peer.info.last_heard, at);
        assert_eq!(peer.info.hops_away, Some(1));
        assert_eq!(peer.info.snr, 4.5);
        assert_eq!(peer.info.device_metrics.unwrap().battery_level, Some(42));
        assert_eq!(peer.environment.as_ref().unwrap().temperature, Some(21.5));
        assert_eq!(peer.status.as_deref(), Some("On the hill"));
        // Heard back in time, as a history: what it has is newer.
        let old = pb::telemetry::Variant::DeviceMetrics(pb::DeviceMetrics {
            battery_level: Some(90),
            ..Default::default()
        });
        radio.heard(&from_neighbour(
            pb::PortNum::TelemetryApp,
            telemetry(old, at - 3_600),
            at - 3_600,
        ));
        let peer = radio.peer(NEIGHBOUR).unwrap();
        assert_eq!(peer.info.device_metrics.unwrap().battery_level, Some(42));
        assert_eq!(peer.info.last_heard, at);
    }

    #[test]
    fn the_replay_tells_each_kind_in_the_firmwares_order() {
        let mut radio = with_neighbour();
        let at = now() + 60;
        let warm = pb::telemetry::Variant::EnvironmentMetrics(pb::EnvironmentMetrics {
            temperature: Some(21.5),
            ..Default::default()
        });
        radio.heard(&from_neighbour(
            pb::PortNum::TelemetryApp,
            telemetry(warm, at),
            at,
        ));
        let status = pb::StatusMessage {
            status: "On the hill".into(),
        };
        radio.heard(&from_neighbour(
            pb::PortNum::NodeStatusApp,
            status.encode_to_vec(),
            at,
        ));
        // The neighbour's, by port, in the order replayed.
        let ports: Vec<i32> = radio
            .replayed()
            .iter()
            .filter(|packet| packet.from == NEIGHBOUR)
            .filter_map(|packet| match &packet.payload_variant {
                Some(pb::mesh_packet::PayloadVariant::Decoded(data)) => Some(data.portnum),
                _ => None,
            })
            .collect();
        let telemetry_at = ports
            .iter()
            .rposition(|p| *p == pb::PortNum::TelemetryApp as i32);
        let status_at = ports
            .iter()
            .position(|p| *p == pb::PortNum::NodeStatusApp as i32);
        assert!(telemetry_at.is_some() && status_at.is_some(), "{ports:?}");
        assert!(telemetry_at < status_at, "{ports:?}");
        // Its environment's, an id of its own, apart from its device's.
        let environment = radio.replayed().into_iter().find(|packet| {
            packet.from == NEIGHBOUR
                && matches!(&packet.payload_variant,
                    Some(pb::mesh_packet::PayloadVariant::Decoded(data))
                        if data.portnum == pb::PortNum::TelemetryApp as i32
                            && matches!(pb::Telemetry::decode(data.payload.as_slice()).map(|t| t.variant),
                                Ok(Some(pb::telemetry::Variant::EnvironmentMetrics(_)))))
        });
        assert_eq!(environment.map(|p| p.id), Some(replay_id(NEIGHBOUR, at, 3)));
    }

    #[test]
    fn what_comes_through_mqtt_is_dropped_as_the_firmware_drops_it() {
        let mut radio = with_neighbour();
        assert!(!radio.drops_from_mqtt(NEIGHBOUR));
        assert!(radio.drops_from_mqtt(BROADCAST));
        // A node ignored, then not.
        radio.admin(AdminMessage {
            payload_variant: Some(admin_message::PayloadVariant::SetIgnoredNode(NEIGHBOUR)),
            ..Default::default()
        });
        assert!(radio.drops_from_mqtt(NEIGHBOUR));
        radio.admin(AdminMessage {
            payload_variant: Some(admin_message::PayloadVariant::RemoveIgnoredNode(NEIGHBOUR)),
            ..Default::default()
        });
        assert!(!radio.drops_from_mqtt(NEIGHBOUR));
        // Its LoRa's lists: one node, or MQTT whole.
        let lora = |radio: &mut Radio| match radio
            .configs
            .get_mut("lora")
            .and_then(|c| c.payload_variant.as_mut())
        {
            Some(config::PayloadVariant::Lora(lora)) => lora.clone(),
            _ => panic!("a LoRa config"),
        };
        let mut set = lora(&mut radio);
        set.ignore_incoming = vec![0x0c0f_fee0];
        radio.configs.insert(
            "lora".into(),
            pb::Config {
                payload_variant: Some(config::PayloadVariant::Lora(set.clone())),
            },
        );
        assert!(radio.drops_from_mqtt(0x0c0f_fee0));
        assert!(!radio.drops_from_mqtt(NEIGHBOUR));
        set.ignore_mqtt = true;
        radio.configs.insert(
            "lora".into(),
            pb::Config {
                payload_variant: Some(config::PayloadVariant::Lora(set)),
            },
        );
        assert!(radio.drops_from_mqtt(NEIGHBOUR));
    }

    /// A node of its own, heard at a time, with a key or none.
    fn node(num: u32, heard: u32, keyed: bool) -> Peer {
        Peer::made(pb::NodeInfo {
            num,
            last_heard: heard,
            user: Some(pb::User {
                public_key: if keyed { vec![1; 32] } else { Vec::new() },
                ..Default::default()
            }),
            ..Default::default()
        })
    }

    #[test]
    fn its_node_list_holds_as_its_board_does_or_as_told() {
        let mut radio = Radio::new();
        assert_eq!(radio.node_cap(), 200, "a Heltec V3's");
        radio.owner.hw_model = pb::HardwareModel::Rak4631 as i32;
        assert_eq!(radio.node_cap(), 120);
        radio.max_nodes = Some(600);
        assert_eq!(radio.node_cap(), 600);
    }

    #[test]
    fn a_full_node_list_makes_room_as_the_firmware_does() {
        let mut radio = Radio::new();
        // Four, its own among them: three of others.
        radio.max_nodes = Some(4);
        radio.nodes = vec![node(1, 100, true), node(2, 300, false), node(3, 200, true)];
        // One with no key goes first, though not the oldest.
        assert!(radio.make_room(false));
        assert!(radio.peer(2).is_none() && radio.peer(1).is_some());
        // Then the oldest, but never a favourite, an ignored or a verified.
        radio.nodes.push(node(4, 50, true));
        radio.favorites.insert(4);
        radio.peer_mut(1).unwrap().info.is_key_manually_verified = true;
        assert!(radio.make_room(false));
        assert!(radio.peer(3).is_none());
        assert!(radio.peer(1).is_some() && radio.peer(4).is_some());
        // Nobody to make room of: none.
        radio.nodes.push(node(5, 10, true));
        radio.peer_mut(5).unwrap().info.is_ignored = true;
        assert!(!radio.make_room(false));
        // Told it holds fewer: within it at once, as far as it can.
        radio.max_nodes = Some(3);
        radio.trim_nodes();
        assert_eq!(
            radio.kept_nodes() + 1,
            4,
            "the favourite, the verified and the ignored stay"
        );
    }

    #[test]
    fn a_full_node_list_lets_in_what_it_hears_only_every_so_often() {
        let mut radio = Radio::new();
        radio.max_nodes = Some(3);
        radio.nodes = vec![node(1, 100, false), node(2, 200, false)];
        let heard = |from: u32| MeshPacket {
            from,
            to: BROADCAST,
            rx_time: Some(now()),
            via_mqtt: true,
            rx_snr: 9.0,
            ..Default::default()
        };
        radio.heard(&heard(7));
        assert!(radio.peer(7).is_some() && radio.peer(1).is_none());
        // At once after: not let in.
        radio.heard(&heard(8));
        assert!(radio.peer(8).is_none());
        // Through MQTT: no signal of its own.
        assert_eq!(radio.peer(7).unwrap().info.snr, 0.0);
    }

    #[test]
    fn only_a_channel_it_has_can_be_sent_on() {
        let radio = Radio::new();
        assert!(radio.has_channel(0));
        assert!(!radio.has_channel(7));
        assert!(!radio.has_channel(9));
    }

    #[test]
    fn a_way_out_has_one_relay_at_each_hop_or_one_not_known() {
        let mut radio = Radio::new();
        let at = |num: u32, hops: u32| {
            let mut peer = node(num, 100, true);
            peer.info.hops_away = Some(hops);
            peer
        };
        // Two heard directly, one two hops away, none at one: the target
        // four hops away.
        radio.nodes = vec![at(1, 0), at(2, 0), at(3, 2), at(9, 4)];
        let way = radio.way_out(9, 4);
        assert_eq!(way.len(), 4);
        assert!(way[0] == 1 || way[0] == 2, "one heard directly first");
        assert_eq!(way[1], crate::behaviour::UNKNOWN_HOP, "none at one hop");
        assert_eq!(way[2], 3);
        assert_eq!(
            way[3],
            crate::behaviour::UNKNOWN_HOP,
            "the target is no relay"
        );
        assert_eq!(radio.way_out(9, 4), way, "the same each time");
        assert!(radio.way_out(1, 0).is_empty());
        assert_eq!(
            crate::behaviour::leg_snr(Some(crate::behaviour::UNKNOWN_HOP), 5.0),
            -128
        );
        assert_eq!(crate::behaviour::leg_snr(Some(1), -40.0), -127);
        assert_eq!(crate::behaviour::leg_snr(None, 2.5), 10);
    }

    #[test]
    fn a_traceroute_answer_tells_the_way_as_the_node_has_it() {
        use crate::behaviour::UNKNOWN_HOP;
        let mut radio = Radio::new();
        let mut far = node(9, 100, true);
        far.info.hops_away = Some(2);
        far.info.via_mqtt = true;
        far.route = Some(vec![1, UNKNOWN_HOP]);
        far.route_back = Some(vec![3, 1]);
        radio.nodes = vec![far];
        let data = pb::Data {
            portnum: pb::PortNum::TracerouteApp as i32,
            want_response: true,
            ..Default::default()
        };
        let asked = MeshPacket {
            from: me(),
            to: 9,
            id: 77,
            ..Default::default()
        };
        let answer = |radio: &mut Radio| {
            let (_, packet) = radio.ask(&asked, &data).expect("an answer");
            let Some(pb::mesh_packet::PayloadVariant::Decoded(data)) = &packet.payload_variant
            else {
                panic!("not decoded");
            };
            assert_eq!(data.request_id, 77);
            (
                packet.via_mqtt,
                pb::RouteDiscovery::decode(data.payload.as_slice()).unwrap(),
            )
        };
        let (via_mqtt, route) = answer(&mut radio);
        assert!(via_mqtt, "heard through MQTT");
        assert_eq!(route.route, [1, UNKNOWN_HOP]);
        assert_eq!(route.snr_towards.len(), 3);
        assert_eq!(route.snr_towards[1], -128, "a hop not known");
        assert_eq!(route.route_back, [3, 1]);
        assert_eq!(route.snr_back.len(), 3);
        // Not telling the way back: an incomplete trace.
        radio.peer_mut(9).unwrap().way_back = false;
        let (_, route) = answer(&mut radio);
        assert!(route.route_back.is_empty() && route.snr_back.is_empty());
    }

    fn told(radio: &mut Radio, variant: admin_message::PayloadVariant) -> bool {
        radio.reboot_asked = false;
        radio.admin(AdminMessage {
            payload_variant: Some(variant),
            ..Default::default()
        });
        radio.reboot_asked
    }

    fn device(radio: &Radio) -> config::DeviceConfig {
        match radio.configs["device"].payload_variant.clone() {
            Some(config::PayloadVariant::Device(device)) => device,
            _ => panic!("a device config"),
        }
    }

    #[test]
    fn it_reboots_after_a_change_as_the_firmware_does() {
        use admin_message::PayloadVariant as A;
        let config = |variant| pb::Config {
            payload_variant: Some(variant),
        };
        let mut radio = Radio::new();
        // LoRa applies live; a device the same, too; its role changed, not.
        let lora = radio.configs["lora"].clone();
        assert!(!told(&mut radio, A::SetConfig(lora)));
        let same = device(&radio);
        assert!(!told(
            &mut radio,
            A::SetConfig(config(config::PayloadVariant::Device(same.clone())))
        ));
        let routed = config::DeviceConfig {
            role: config::device_config::Role::Router as i32,
            ..same
        };
        assert!(told(
            &mut radio,
            A::SetConfig(config(config::PayloadVariant::Device(routed)))
        ));
        let position = config(config::PayloadVariant::Position(Default::default()));
        assert!(told(&mut radio, A::SetConfig(position.clone())));
        // Modules, but its status message; channels never.
        let module = |variant| pb::ModuleConfig {
            payload_variant: Some(variant),
        };
        assert!(told(
            &mut radio,
            A::SetModuleConfig(module(module_config::PayloadVariant::Mqtt(
                Default::default()
            )))
        ));
        assert!(!told(
            &mut radio,
            A::SetModuleConfig(module(module_config::PayloadVariant::Statusmessage(
                Default::default()
            )))
        ));
        let channel = radio.channels[&1].clone();
        assert!(!told(&mut radio, A::SetChannel(channel)));
        // Its owner, only changed; an empty name left as it was.
        let owner = radio.owner.clone();
        assert!(!told(&mut radio, A::SetOwner(owner.clone())));
        let renamed = pb::User {
            long_name: "Otro".into(),
            short_name: String::new(),
            ..owner.clone()
        };
        assert!(told(&mut radio, A::SetOwner(renamed)));
        assert_eq!(
            (radio.owner.long_name.as_str(), &radio.owner.short_name),
            ("Otro", &owner.short_name)
        );
        // Within an edit, none; committed, always.
        assert!(!told(&mut radio, A::BeginEditSettings(true)));
        assert!(!told(&mut radio, A::SetConfig(position)));
        assert!(told(&mut radio, A::CommitEditSettings(true)));
        assert!(!radio.editing);
    }

    #[test]
    fn a_contact_is_kept_as_a_favourite_but_on_a_client_base() {
        use admin_message::PayloadVariant as A;
        let contact = |num: u32| {
            A::AddContact(pb::SharedContact {
                node_num: num,
                user: Some(pb::User {
                    long_name: "Ana".into(),
                    ..Default::default()
                }),
                ..Default::default()
            })
        };
        let mut radio = with_neighbour();
        told(&mut radio, contact(9));
        assert!(radio.contacts.contains_key(&9) && radio.favorites.contains(&9));
        let mut base = device(&radio);
        base.role = config::device_config::Role::ClientBase as i32;
        radio.configs.insert(
            "device".into(),
            pb::Config {
                payload_variant: Some(config::PayloadVariant::Device(base)),
            },
        );
        told(&mut radio, contact(10));
        assert!(radio.contacts.contains_key(&10) && !radio.favorites.contains(&10));
    }

    #[test]
    fn its_resets_forget_as_the_firmware_does_and_reboot() {
        use admin_message::PayloadVariant as A;
        let mut radio = with_neighbour();
        radio.nodes.push(node(9, now(), true));
        radio.favorites.insert(9);
        let listed = |radio: &Radio| -> Vec<u32> {
            radio
                .nodes
                .iter()
                .map(|p| p.num())
                .filter(|n| !radio.removed.contains(n))
                .collect()
        };
        // Its favourites kept, as asked.
        assert!(told(&mut radio, A::NodedbReset(true)));
        assert_eq!(listed(&radio), vec![9]);
        // Not asked, but kept as a router.
        radio.removed.clear();
        let mut routed = device(&radio);
        routed.role = config::device_config::Role::Router as i32;
        radio.configs.insert(
            "device".into(),
            pb::Config {
                payload_variant: Some(config::PayloadVariant::Device(routed)),
            },
        );
        assert!(told(&mut radio, A::NodedbReset(false)));
        assert_eq!(listed(&radio), vec![9]);
        // From the factory: no nodes, no favourites, its name its number's.
        radio.removed.clear();
        radio.owner.long_name = "Otro".into();
        assert!(told(&mut radio, A::FactoryResetConfig(1)));
        assert!(listed(&radio).is_empty() && radio.favorites.is_empty());
        assert_eq!(
            radio.owner.long_name,
            format!("Meshtastic {:04x}", me() & 0xffff)
        );
        assert_eq!(device(&radio).role(), config::device_config::Role::Client);
        // Heard again, a node comes back.
        let back = from_neighbour(pb::PortNum::TextMessageApp, b"hola".to_vec(), now());
        radio.heard(&back);
        assert_eq!(listed(&radio), vec![NEIGHBOUR]);
    }
}

#[cfg(test)]
mod clock {
    use super::*;

    fn set_time(radio: &mut Radio, secs: u32) {
        radio.admin(AdminMessage {
            payload_variant: Some(admin_message::PayloadVariant::SetTimeOnly(secs)),
            ..Default::default()
        });
    }

    #[test]
    fn a_phones_time_is_taken_then_not_again_for_half_an_hour() {
        let mut radio = Radio::new();
        radio.clock.set(Some(-7200));
        set_time(&mut radio, now());
        assert_eq!(radio.clock.offset(), Some(0));
        // Too soon after: its drift is not corrected yet.
        set_time(&mut radio, now() + 600);
        assert_eq!(radio.clock.offset(), Some(0));
    }

    #[test]
    fn without_a_clock_it_knows_the_time_once_told() {
        let mut radio = Radio::new();
        radio.clock.set(None);
        assert_eq!(radio.clock.now(), None);
        set_time(&mut radio, now() - 60);
        assert_eq!(radio.clock.offset(), Some(-60));
    }

    #[test]
    fn a_time_before_its_build_is_not_taken() {
        let mut radio = Radio::new();
        radio.clock.set(None);
        set_time(&mut radio, BUILD_EPOCH - 1);
        assert!(!radio.clock.known());
    }
}
