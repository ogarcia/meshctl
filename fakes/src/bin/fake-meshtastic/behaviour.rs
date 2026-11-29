// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The nodes the radio sees, and how each behaves: what it answers when
//! asked, whether it takes the radio's key to be administered, its
//! firmware; and what one said over the last hours, for charts.

use meshctl_fakes::{now, random};
use meshctl_proto::meshtastic::{
    self as pb, AdminMessage, MeshPacket, PortNum, admin_message, config, mesh_packet,
};
use prost::Message;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicU32;
use std::time::{Duration, Instant};

use crate::radio::{BROADCAST, ME, NEIGHBOUR, NODE_PASSKEY, REPEATER, Radio, fresh_id, part_name};

/// A node's settings, which its admin reads and changes.
#[derive(Debug, Clone)]
pub struct NodeSettings {
    pub owner: pb::User,
    pub configs: BTreeMap<String, pb::Config>,
    pub modules: BTreeMap<String, pb::ModuleConfig>,
    pub channels: BTreeMap<i32, pb::Channel>,
    /// The nodes it knows, by number: whether a favourite, whether ignored.
    pub nodes: BTreeMap<u32, (bool, bool)>,
}

/// How a node answers: as one reached or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answers {
    /// Always, within a few seconds.
    Always,
    /// Most of the time, sometimes late.
    Sometimes,
    /// Never: as a node not reached.
    Never,
}

impl Answers {
    pub fn name(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Sometimes => "sometimes",
            Self::Never => "never",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        match name {
            "always" => Some(Self::Always),
            "sometimes" => Some(Self::Sometimes),
            "never" => Some(Self::Never),
            _ => None,
        }
    }
}

/// Where a node the radio sees came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Made: by the node's file, the API, or as the radio starts.
    Made,
    /// One of the `crowd` scenario's.
    Crowd,
}

/// A node the radio sees, and how it behaves.
#[derive(Debug, Clone)]
pub struct Peer {
    pub info: pb::NodeInfo,
    pub origin: Origin,
    pub answers: Answers,
    /// Whether it keeps from answering the same too often, as nodes do.
    pub limits: bool,
    /// Whether it takes the radio's key as an admin key.
    pub admin: bool,
    /// Whether its firmware is one from before status messages: asked for
    /// its own as its admin, it answers nothing.
    pub old_firmware: bool,
    /// Its own settings, once asked as its admin.
    pub settings: Option<NodeSettings>,
    /// When it last answered, by port.
    pub answered: BTreeMap<i32, Instant>,
    /// What it says of itself, its status message, if anything.
    pub status: Option<String>,
    /// The way to it a traceroute finds, node by node, if fixed; if not,
    /// the nearer nodes, as many as it is hops away.
    pub route: Option<Vec<u32>>,
    /// The scenario's run that brought it, if one did.
    pub run: Option<u32>,
}

impl Peer {
    /// A node made, that answers but takes no admin key.
    pub fn made(info: pb::NodeInfo) -> Self {
        Self {
            info,
            origin: Origin::Made,
            answers: Answers::Always,
            limits: true,
            admin: false,
            old_firmware: false,
            settings: None,
            answered: BTreeMap::new(),
            status: None,
            route: None,
            run: None,
        }
    }

    pub fn num(&self) -> u32 {
        self.info.num
    }
}

/// The nodes a radio sees when it is told none: a router heard directly,
/// which answers what it is asked and takes the radio's key; and a repeater
/// two hops away, which reads no messages and answers nothing.
pub fn defaults() -> Vec<Peer> {
    let neighbour = Peer {
        admin: true,
        ..Peer::made(pb::NodeInfo {
            num: NEIGHBOUR,
            user: Some(pb::User {
                id: format!("!{NEIGHBOUR:08x}"),
                long_name: "Fake neighbour".into(),
                short_name: "NBR".into(),
                hw_model: pb::HardwareModel::WismeshTag as i32,
                role: config::device_config::Role::Router as i32,
                // Made up, as all of it: no private key goes with it.
                public_key: (1..=32).collect(),
                ..Default::default()
            }),
            hops_away: Some(0),
            snr: 6.0,
            last_heard: now(),
            ..Default::default()
        })
    };
    let repeater = Peer {
        answers: Answers::Never,
        ..Peer::made(pb::NodeInfo {
            num: REPEATER,
            user: Some(pb::User {
                id: format!("!{REPEATER:08x}"),
                long_name: "Fake repeater".into(),
                short_name: "RPT".into(),
                hw_model: pb::HardwareModel::Rak4631 as i32,
                role: config::device_config::Role::Router as i32,
                public_key: (33..=64).collect(),
                is_unmessagable: Some(true),
                ..Default::default()
            }),
            // On a hill near the neighbour, Monte de San Pedro, to be on
            // the map.
            position: Some(pb::Position {
                latitude_i: Some(433_790_000),
                longitude_i: Some(-84_440_000),
                altitude: Some(140),
                location_source: pb::position::LocSource::LocManual as i32,
                precision_bits: 32,
                ..Default::default()
            }),
            hops_away: Some(2),
            last_heard: now().saturating_sub(600),
            ..Default::default()
        })
    };
    vec![neighbour, repeater]
}

impl Radio {
    /// What a node answers an admin request to it, and after how long, if
    /// it is reached, the request is sealed to it and it takes the radio's
    /// key: part of its settings, asked for; a change to them, with the
    /// passkey it gave out, acknowledged and kept. The routing error the
    /// firmware gives, if not; nothing, if it is not reached.
    pub fn node_admin(
        &mut self,
        packet: &MeshPacket,
        admin: AdminMessage,
    ) -> Option<(Duration, MeshPacket)> {
        use admin_message::PayloadVariant as A;
        let num = packet.to;
        let (answers, takes_key, old_firmware) = {
            let peer = self.peer(num)?;
            (peer.answers, peer.admin, peer.old_firmware)
        };
        if !reached(answers) {
            meshctl_fakes::say!("admin to !{num:08x}: it does not answer");
            return None;
        }
        let delay = Duration::from_millis(1_500 + random(3_000));
        let routed = |radio: &Self, error: pb::routing::Error| {
            let routing = pb::Routing {
                variant: Some(pb::routing::Variant::ErrorReason(error as i32)),
                ..Default::default()
            };
            Some((
                delay,
                radio.reply(packet, PortNum::RoutingApp, routing.encode_to_vec(), 6.0),
            ))
        };
        if !packet.pki_encrypted {
            meshctl_fakes::say!("!{num:08x} refuses admin: not sealed");
            return routed(self, pb::routing::Error::NotAuthorized);
        }
        if !takes_key {
            meshctl_fakes::say!("!{num:08x} refuses admin: not its admin key");
            return routed(self, pb::routing::Error::AdminPublicKeyUnauthorized);
        }
        // Its own settings, the radio's as they were when first asked, but
        // for who it is: its role its own, as its owner says, the same in
        // both as a node's are. The nodes it knows: the radio, and the rest
        // the radio sees.
        let fresh = {
            let owner = self.peer(num)?.info.user.clone().unwrap_or_default();
            let mut configs = self.configs.clone();
            if let Some(pb::Config {
                payload_variant: Some(config::PayloadVariant::Device(device)),
            }) = configs.get_mut("device")
            {
                device.role = owner.role;
            }
            let mut nodes = BTreeMap::from([(ME, (false, false))]);
            nodes.extend(
                self.nodes
                    .iter()
                    .filter(|other| other.num() != num)
                    .map(|other| (other.num(), (false, false))),
            );
            NodeSettings {
                owner,
                configs,
                modules: self.modules.clone(),
                channels: self.channels.clone(),
                nodes,
            }
        };
        let settings = self.peer_mut(num)?.settings.get_or_insert(fresh);
        // A part by its request's number, one less than the protobufs'.
        let part = |message: &str, number: i32| {
            meshctl_proto::descriptors()
                .get_message_by_name(message)?
                .get_field((number + 1) as u32)
                .map(|f| f.name().to_owned())
        };
        let asked = matches!(
            admin.payload_variant,
            Some(
                A::GetOwnerRequest(_)
                    | A::GetDeviceMetadataRequest(_)
                    | A::GetConfigRequest(_)
                    | A::GetModuleConfigRequest(_)
                    | A::GetChannelRequest(_)
            )
        );
        if !asked && admin.session_passkey != NODE_PASSKEY {
            meshctl_fakes::say!("!{num:08x} refuses admin: wrong passkey");
            // The settings borrowed above go unused.
            let _ = settings;
            return routed(self, pb::routing::Error::AdminBadSessionKey);
        }
        let answer = match admin.payload_variant? {
            A::GetOwnerRequest(_) => A::GetOwnerResponse(settings.owner.clone()),
            A::GetDeviceMetadataRequest(_) => A::GetDeviceMetadataResponse(pb::DeviceMetadata {
                firmware_version: "0.0.0.fake".into(),
                hw_model: settings.owner.hw_model,
                has_wifi: true,
                has_bluetooth: true,
                ..Default::default()
            }),
            A::GetConfigRequest(number) => A::GetConfigResponse(
                settings
                    .configs
                    .get(&part("meshtastic.Config", number)?)?
                    .clone(),
            ),
            A::GetModuleConfigRequest(number) => {
                let name = part("meshtastic.ModuleConfig", number)?;
                // A firmware from before status messages knows not what it
                // is asked for: nothing comes back.
                if old_firmware && name == "statusmessage" {
                    meshctl_fakes::say!(
                        "!{num:08x}, an old firmware, says nothing of a status message"
                    );
                    return None;
                }
                A::GetModuleConfigResponse(settings.modules.get(&name)?.clone())
            }
            A::GetChannelRequest(asked) => {
                let index = asked as i32 - 1;
                A::GetChannelResponse(settings.channels.get(&index).cloned().unwrap_or(
                    pb::Channel {
                        index,
                        ..Default::default()
                    },
                ))
            }
            // Changes, kept, and acknowledged by the neighbour itself.
            change => {
                match change {
                    A::SetOwner(owner) => {
                        meshctl_fakes::say!(
                            "!{num:08x} owner: {} / {}",
                            owner.long_name,
                            owner.short_name
                        );
                        settings.owner = owner;
                    }
                    A::SetConfig(config) => {
                        let name = part_name("meshtastic.Config", &config)?;
                        meshctl_fakes::say!("!{num:08x} config.{name}: {config:?}");
                        // Its role, its owner's too, as the firmware keeps it.
                        if let Some(config::PayloadVariant::Device(device)) =
                            &config.payload_variant
                        {
                            settings.owner.role = device.role;
                        }
                        settings.configs.insert(name, config);
                    }
                    A::SetModuleConfig(module) => {
                        let name = part_name("meshtastic.ModuleConfig", &module)?;
                        meshctl_fakes::say!("!{num:08x} module.{name}: {module:?}");
                        settings.modules.insert(name, module);
                    }
                    A::SetChannel(channel) => {
                        meshctl_fakes::say!(
                            "!{num:08x} channel {}: {:?}",
                            channel.index,
                            channel.settings.as_ref().map(|s| &s.name)
                        );
                        settings.channels.insert(channel.index, channel);
                    }
                    A::BeginEditSettings(_) => meshctl_fakes::say!("!{num:08x} begins an edit"),
                    A::RebootSeconds(seconds) => {
                        meshctl_fakes::say!("!{num:08x} reboots in {seconds} s")
                    }
                    A::ShutdownSeconds(seconds) => {
                        meshctl_fakes::say!("!{num:08x} shuts down in {seconds} s");
                    }
                    A::NodedbReset(_) => meshctl_fakes::say!("!{num:08x} forgets its nodes"),
                    A::SetFixedPosition(position) => meshctl_fakes::say!(
                        "!{num:08x} fixed at {:?}, {:?}, {:?} m",
                        position.latitude_i,
                        position.longitude_i,
                        position.altitude
                    ),
                    A::RemoveFixedPosition(_) => {
                        meshctl_fakes::say!("!{num:08x}'s fixed position removed")
                    }
                    A::FactoryResetConfig(_) => {
                        meshctl_fakes::say!("!{num:08x} goes back to its factory settings");
                        if let Some(peer) = self.peer_mut(num) {
                            peer.settings = None;
                        }
                        return routed(self, pb::routing::Error::None);
                    }
                    A::CommitEditSettings(_) => {
                        meshctl_fakes::say!(
                            "!{num:08x} commits the edit (a real node might reboot now)"
                        );
                    }
                    // Its own list of nodes, as the firmware keeps it: a
                    // contact a favourite but on a Client Base; a favourite,
                    // or any but a block, only of one it knows.
                    A::AddContact(contact) => {
                        let client_base = matches!(
                            settings.configs.get("device").and_then(|c| c.payload_variant.as_ref()),
                            Some(config::PayloadVariant::Device(d))
                                if d.role == config::device_config::Role::ClientBase as i32
                        );
                        let entry = settings.nodes.entry(contact.node_num).or_default();
                        if !client_base {
                            entry.0 = true;
                        }
                        meshctl_fakes::say!(
                            "!{num:08x} keeps !{:08x} as a contact{}",
                            contact.node_num,
                            if client_base {
                                ", a Client Base: no favourite"
                            } else {
                                ", a favourite"
                            }
                        );
                    }
                    A::SetFavoriteNode(other) => match settings.nodes.get_mut(&other) {
                        Some(entry) => {
                            entry.0 = true;
                            meshctl_fakes::say!("!{num:08x} favours !{other:08x}");
                        }
                        None => {
                            meshctl_fakes::say!("!{num:08x} knows no !{other:08x}: no favourite")
                        }
                    },
                    A::RemoveFavoriteNode(other) => {
                        if let Some(entry) = settings.nodes.get_mut(&other) {
                            entry.0 = false;
                        }
                        meshctl_fakes::say!("!{num:08x} no longer favours !{other:08x}");
                    }
                    A::SetIgnoredNode(other) => {
                        settings.nodes.entry(other).or_default().1 = true;
                        meshctl_fakes::say!("!{num:08x} ignores !{other:08x}");
                    }
                    A::RemoveIgnoredNode(other) => {
                        if let Some(entry) = settings.nodes.get_mut(&other) {
                            entry.1 = false;
                        }
                        meshctl_fakes::say!("!{num:08x} no longer ignores !{other:08x}");
                    }
                    A::RemoveByNodenum(other) => {
                        settings.nodes.remove(&other);
                        meshctl_fakes::say!("!{num:08x} forgets !{other:08x}");
                    }
                    other => meshctl_fakes::say!("!{num:08x} admin, ignored: {other:?}"),
                }
                return routed(self, pb::routing::Error::None);
            }
        };
        meshctl_fakes::say!("!{num:08x} answers admin in {} ms", delay.as_millis());
        let mut reply = self.reply(
            packet,
            PortNum::AdminApp,
            AdminMessage {
                session_passkey: NODE_PASSKEY.to_vec(),
                payload_variant: Some(answer),
            }
            .encode_to_vec(),
            6.0,
        );
        reply.pki_encrypted = true;
        Some((delay, reply))
    }

    /// Whether a client sent on a paced port too soon after the last time,
    /// as the firmware counts it (PhoneAPI.cpp): it drops such a packet,
    /// answering only a text, and a traceroute with a notification.
    pub fn too_soon(&mut self, port: i32) -> bool {
        let interval = match PortNum::try_from(port) {
            Ok(PortNum::TracerouteApp) => Duration::from_secs(30),
            Ok(PortNum::PositionApp | PortNum::TelemetryApp | PortNum::WaypointApp) => {
                Duration::from_secs(10)
            }
            Ok(PortNum::TextMessageApp) => Duration::from_secs(2),
            _ => return false,
        };
        if self
            .paced
            .get(&port)
            .is_some_and(|at| at.elapsed() < interval)
        {
            return true;
        }
        self.paced.insert(port, Instant::now());
        false
    }

    /// What the neighbour answers a packet sent to it that wants one, and
    /// after how long; none when it keeps from answering, or the radio
    /// dropped it.
    pub fn ask(&mut self, packet: &MeshPacket, data: &pb::Data) -> Option<(Duration, MeshPacket)> {
        use pb::telemetry::Variant as T;
        if self.too_soon(data.portnum) {
            // A text, a reaction among them, is refused out loud, as the
            // firmware does: a routing error for it, at once. A position,
            // a waypoint or telemetry, without a word.
            if data.portnum == PortNum::TextMessageApp as i32 {
                meshctl_fakes::say!("text sent too soon: refused");
                let routing = pb::Routing {
                    variant: Some(pb::routing::Variant::ErrorReason(
                        pb::routing::Error::RateLimitExceeded as i32,
                    )),
                    ..Default::default()
                };
                let mut refused =
                    self.reply(packet, PortNum::RoutingApp, routing.encode_to_vec(), 0.0);
                refused.from = ME;
                return Some((Duration::from_millis(50), refused));
            }
            meshctl_fakes::say!("port {} sent too soon: dropped", data.portnum);
            return None;
        }
        // A text that wants an acknowledgement gets one, as the firmware
        // gives it: on a channel, from the radio itself once it hears a
        // neighbour pass it on; to the neighbour, from the neighbour once it
        // has it; to anyone else, after its tries, that nobody answered. A
        // position on a channel, the same; to the neighbour, its own answers
        // it.
        // A text a client sends, kept in its conversation as sent.
        if data.portnum == PortNum::TextMessageApp as i32 {
            let chat = if packet.to == BROADCAST {
                meshctl_fakes::chats::channel(packet.channel)
            } else {
                meshctl_fakes::chats::node(&format!("!{:08x}", packet.to))
            };
            let message = meshctl_fakes::chats::ChatMessage {
                id: packet.id,
                at: now(),
                from: "radio".into(),
                name: self.owner.long_name.clone(),
                text: String::from_utf8_lossy(&data.payload).into_owned(),
                reply_to: (data.reply_id != 0).then_some(data.reply_id),
                emoji: data.emoji != 0,
                outgoing: true,
                status: Some("sent".into()),
                run: None,
            };
            self.chats.keep(&chat, message);
        }
        let acked = data.portnum == PortNum::TextMessageApp as i32
            || ((data.portnum == PortNum::PositionApp as i32
                || data.portnum == PortNum::WaypointApp as i32)
                && packet.to == u32::MAX);
        if data.portnum == PortNum::WaypointApp as i32
            && let Ok(waypoint) = pb::Waypoint::decode(data.payload.as_slice())
        {
            meshctl_fakes::say!(
                "waypoint {:08x} \"{}\" sent, expire {}, hop limit {}",
                waypoint.id,
                waypoint.name,
                waypoint.expire,
                packet.hop_limit
            );
        }
        if acked && packet.want_ack {
            // To a node reached, from it; on a channel, from the radio once
            // it hears it passed on.
            let reached_node = self
                .peer(packet.to)
                .is_some_and(|peer| reached(peer.answers));
            let (error, delay) = if reached_node || packet.to == BROADCAST {
                (
                    pb::routing::Error::None,
                    Duration::from_millis(800 + random(1_500)),
                )
            } else {
                (pb::routing::Error::MaxRetransmit, Duration::from_secs(8))
            };
            let routing = pb::Routing {
                variant: Some(pb::routing::Variant::ErrorReason(error as i32)),
                ..Default::default()
            };
            let mut ack = self.reply(packet, PortNum::RoutingApp, routing.encode_to_vec(), 6.0);
            if !reached_node {
                ack.from = ME;
            }
            if data.portnum == PortNum::TextMessageApp as i32 {
                let status = if error == pb::routing::Error::None {
                    "delivered"
                } else {
                    "failed"
                };
                self.chats.mark(packet.id, status);
            }
            meshctl_fakes::say!(
                "text to !{:08x}: {error:?} in {} ms",
                packet.to,
                delay.as_millis()
            );
            return Some((delay, ack));
        }
        if !data.want_response {
            return None;
        }
        let num = packet.to;
        let port = PortNum::try_from(data.portnum).ok()?;
        let peer = self.peer(num)?;
        // As nodes keep from answering the same too often, whoever asks.
        let quiet = match port {
            PortNum::NodeinfoApp => Duration::from_secs(60),
            PortNum::PositionApp | PortNum::NeighborinfoApp => Duration::from_secs(180),
            _ => Duration::ZERO,
        };
        if peer.limits
            && peer
                .answered
                .get(&data.portnum)
                .is_some_and(|at| at.elapsed() < quiet)
        {
            meshctl_fakes::say!("!{num:08x} answered port {} lately: quiet", data.portnum);
            return None;
        }
        let delay = match peer.answers {
            Answers::Never => {
                meshctl_fakes::say!("!{num:08x} does not answer");
                return None;
            }
            Answers::Always => Duration::from_millis(1_000 + random(5_000)),
            Answers::Sometimes => {
                if random(10) < 4 {
                    meshctl_fakes::say!("!{num:08x} does not answer, this time");
                    return None;
                }
                Duration::from_millis(1_000 + random(25_000))
            }
        };
        let hops = peer.info.hops_away.unwrap_or(0);
        let snr = 4.0 + random(80) as f32 / 10.0;
        let (port, payload) = match port {
            PortNum::NodeinfoApp => (
                port,
                peer.info.user.clone().unwrap_or_default().encode_to_vec(),
            ),
            PortNum::PositionApp => (
                port,
                // Where it is, or about A Coruña if it is nowhere.
                match peer.info.position {
                    Some(position) => pb::Position {
                        time: now(),
                        ..position
                    },
                    None => pb::Position {
                        latitude_i: Some(433_623_000 + random(2_000) as i32),
                        longitude_i: Some(-84_115_000 + random(2_000) as i32),
                        altitude: Some(30 + random(20) as i32),
                        time: now(),
                        location_source: pb::position::LocSource::LocInternal as i32,
                        precision_bits: 32,
                        ..Default::default()
                    },
                }
                .encode_to_vec(),
            ),
            PortNum::TelemetryApp => {
                let asked = pb::Telemetry::decode(data.payload.as_slice()).ok()?;
                let variant = match asked.variant? {
                    T::DeviceMetrics(_) => T::DeviceMetrics(pb::DeviceMetrics {
                        battery_level: Some(60 + random(40) as u32),
                        voltage: Some(3.7 + random(50) as f32 / 100.0),
                        channel_utilization: Some(random(150) as f32 / 10.0),
                        air_util_tx: Some(random(30) as f32 / 10.0),
                        uptime_seconds: Some(3_600 + random(86_400) as u32),
                    }),
                    T::EnvironmentMetrics(_) => T::EnvironmentMetrics(pb::EnvironmentMetrics {
                        temperature: Some(15.0 + random(100) as f32 / 10.0),
                        relative_humidity: Some(40.0 + random(400) as f32 / 10.0),
                        barometric_pressure: Some(1_000.0 + random(300) as f32 / 10.0),
                        ..Default::default()
                    }),
                    T::LocalStats(_) => T::LocalStats(pb::LocalStats {
                        uptime_seconds: 3_600 + random(86_400) as u32,
                        channel_utilization: random(150) as f32 / 10.0,
                        air_util_tx: random(30) as f32 / 10.0,
                        num_packets_tx: 100 + random(900) as u32,
                        num_packets_rx: 1_000 + random(9_000) as u32,
                        num_packets_rx_bad: random(50) as u32,
                        num_online_nodes: 5 + random(30) as u32,
                        num_total_nodes: 40 + random(60) as u32,
                        noise_floor: -110 + random(15) as i32,
                        ..Default::default()
                    }),
                    // No power sensors: nothing to answer with.
                    _ => {
                        let routing = pb::Routing {
                            variant: Some(pb::routing::Variant::ErrorReason(
                                pb::routing::Error::NoResponse as i32,
                            )),
                            ..Default::default()
                        };
                        return Some((
                            delay,
                            self.reply(packet, PortNum::RoutingApp, routing.encode_to_vec(), snr),
                        ));
                    }
                };
                (
                    port,
                    pb::Telemetry {
                        time: now(),
                        variant: Some(variant),
                    }
                    .encode_to_vec(),
                )
            }
            PortNum::NeighborinfoApp => (
                port,
                pb::NeighborInfo {
                    node_id: num,
                    last_sent_by_id: num,
                    node_broadcast_interval_secs: 900,
                    // The radio, if it hears it directly, and as many of the
                    // others as a busy router hears.
                    neighbors: (hops == 0)
                        .then_some(pb::Neighbor {
                            node_id: ME,
                            snr,
                            ..Default::default()
                        })
                        .into_iter()
                        .chain(
                            self.nodes
                                .iter()
                                .filter(|other| other.num() != num)
                                .take(8)
                                .map(|other| pb::Neighbor {
                                    node_id: other.num(),
                                    snr: -12.0 + random(180) as f32 / 10.0,
                                    ..Default::default()
                                }),
                        )
                        .collect(),
                }
                .encode_to_vec(),
            ),
            PortNum::TracerouteApp => {
                // Its way there as fixed; or through as many nodes as it is
                // hops away, the nearer first, made up if the radio sees
                // none so near.
                let fixed = self.peer(num).and_then(|peer| peer.route.clone());
                let route = fixed.unwrap_or_else(|| {
                    let mut relays: Vec<&Peer> = self
                        .nodes
                        .iter()
                        .filter(|other| {
                            other.num() != num && other.info.hops_away.is_some_and(|h| h < hops)
                        })
                        .collect();
                    relays.sort_by_key(|other| other.info.hops_away);
                    let mut route: Vec<u32> = relays.iter().map(|other| other.num()).collect();
                    route.truncate(hops as usize);
                    while route.len() < hops as usize {
                        route.push(0x0dec_0d00 + route.len() as u32);
                    }
                    route
                });
                let legs = u32::try_from(route.len()).unwrap_or(0);
                let snrs = |base: f32| -> Vec<i32> {
                    (0..=legs)
                        .map(|_| ((base + random(40) as f32 / 10.0 - 2.0) * 4.0) as i32)
                        .collect()
                };
                let mut back = route.clone();
                back.reverse();
                (
                    port,
                    pb::RouteDiscovery {
                        route,
                        snr_towards: snrs(snr),
                        route_back: back,
                        snr_back: snrs(snr - 1.0),
                    }
                    .encode_to_vec(),
                )
            }
            _ => return None,
        };
        if let Some(peer) = self.peer_mut(num) {
            peer.answered.insert(data.portnum, Instant::now());
        }
        Some((delay, self.reply(packet, port, payload, snr)))
    }

    /// The node asked's answer to a packet, heard from it as far away as it
    /// is.
    pub fn reply(
        &self,
        packet: &MeshPacket,
        port: PortNum,
        payload: Vec<u8>,
        snr: f32,
    ) -> MeshPacket {
        static NEXT_ID: AtomicU32 = AtomicU32::new(0x6000_0000);
        let hops = self
            .peer(packet.to)
            .and_then(|peer| peer.info.hops_away)
            .unwrap_or(0)
            .min(7);
        let start = hops.max(3);
        MeshPacket {
            from: packet.to,
            to: ME,
            channel: packet.channel,
            id: fresh_id(&NEXT_ID),
            rx_time: Some(now()),
            rx_snr: snr,
            rx_rssi: Some(-60 - random(40) as i32),
            hop_limit: start - hops,
            hop_start: start,
            payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
                portnum: port as i32,
                payload,
                request_id: packet.id,
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    /// A node the radio sees, by its number.
    pub fn peer(&self, num: u32) -> Option<&Peer> {
        self.nodes.iter().find(|peer| peer.num() == num)
    }

    pub fn peer_mut(&mut self, num: u32) -> Option<&mut Peer> {
        self.nodes.iter_mut().find(|peer| peer.num() == num)
    }
}

/// Whether a node that answers so is reached at all, this time.
fn reached(answers: Answers) -> bool {
    match answers {
        Answers::Always => true,
        Answers::Sometimes => random(10) >= 4,
        Answers::Never => false,
    }
}

/// A number from another, well mixed: the same for the same.
fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// What a node sent over the last so many hours, as heard then:
/// device telemetry every quarter of an hour, its battery running down and
/// charging by day, and environment telemetry every half hour, warmer by day.
/// `stable`, the same each time for the same node and the same hours, its
/// noise drawn from them; if not, at random.
pub fn history(from: u32, hours: u32, stable: bool) -> Vec<MeshPacket> {
    static NEXT_ID: AtomicU32 = AtomicU32::new(0x7000_0000);
    let step = 15 * 60;
    // On the quarter hours, so that the same hours are the same times.
    let now = now() / step * step;
    let steps = hours * 3600 / step;
    let mut packets = Vec::new();
    for i in (1..=steps).rev() {
        let at = now - i * step;
        // Noise below a number: drawn from the node, the time and what it
        // is for, if stable; at random, if not.
        let mut drawn = 0u64;
        let mut random = |below: u64| -> u64 {
            drawn += 1;
            if stable {
                splitmix(u64::from(from) << 32 ^ u64::from(at) ^ drawn << 56) % below.max(1)
            } else {
                random(below)
            }
        };
        // Hours into the day, and a wave over it: lowest at four, highest
        // at four in the afternoon.
        let hour = f64::from(at % 86_400) / 3600.0;
        let day = (std::f64::consts::TAU * (hour - 10.0) / 24.0).sin();
        let battery = (70.0 + 25.0 * day + random(4) as f64).clamp(5.0, 100.0);
        let snr = 6.0 + 3.0 * day + random(30) as f64 / 10.0 - 1.5;
        let telemetry = |variant| pb::Telemetry {
            time: at,
            variant: Some(variant),
        };
        let mut variants = vec![pb::telemetry::Variant::DeviceMetrics(pb::DeviceMetrics {
            battery_level: Some(battery as u32),
            voltage: Some((3.3 + battery / 100.0 * 0.9) as f32),
            channel_utilization: Some((4.0 + 3.0 * (day + 1.0) + random(20) as f64 / 10.0) as f32),
            air_util_tx: Some((0.5 + random(15) as f64 / 10.0) as f32),
            uptime_seconds: Some(at.saturating_sub(now - hours * 3600)),
        })];
        if i % 2 == 0 {
            variants.push(pb::telemetry::Variant::EnvironmentMetrics(
                pb::EnvironmentMetrics {
                    temperature: Some((17.0 + 6.0 * day + random(10) as f64 / 10.0) as f32),
                    relative_humidity: Some((60.0 - 15.0 * day + random(50) as f64 / 10.0) as f32),
                    barometric_pressure: Some(
                        (1015.0 + 4.0 * (f64::from(at) / 43_200.0).sin()) as f32,
                    ),
                    ..Default::default()
                },
            ));
        }
        for variant in variants {
            // Now and then it is heard through one or two others.
            let hops = if random(4) == 0 {
                1 + random(2) as u32
            } else {
                0
            };
            packets.push(MeshPacket {
                from,
                to: BROADCAST,
                id: fresh_id(&NEXT_ID),
                rx_time: Some(at),
                rx_snr: snr as f32,
                rx_rssi: Some(-75 - random(20) as i32),
                hop_limit: 3 - hops,
                hop_start: 3,
                payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
                    portnum: PortNum::TelemetryApp as i32,
                    payload: telemetry(variant).encode_to_vec(),
                    ..Default::default()
                })),
                ..Default::default()
            });
        }
    }
    packets
}
