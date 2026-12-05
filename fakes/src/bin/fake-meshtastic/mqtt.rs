// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio's MQTT link, as the firmware's MQTT module has it (MQTT.cpp):
//! with its module on and a channel with its downlink on, it connects to
//! its broker, subscribes to `{root}/2/e/{channel}/+` for each such channel
//! and to `{root}/2/e/PKI/+`, and takes each packet that comes as heard
//! through MQTT, opened with its channel's key, but its own, those heard
//! already through another gateway, and those it is set to drop: from a
//! node ignored, or any with its LoRa's `ignore_mqtt` on.
//!
//! It publishes only if told to which broker, by its file or its API, and
//! only while its module's is that one, its uplink off otherwise, as a fake
//! radio on a real mesh's broker shows on its map: then, only the
//! texts its own clients write to everyone on a channel with its uplink
//! on, to `{root}/2/e/{channel}/!{its id}`, and who it is, its node info,
//! before the first on each link, and again if it changes; never its nodes', nor its
//! position or telemetry, nor anything on its own.
//!
//! With its module's `proxy_to_client_enabled` on, it never reaches the
//! broker itself, as the firmware: what it would publish it hands its
//! clients, as a `MqttClientProxyMessage`, and what one hands it back the
//! same way it takes as if from the broker. Whether a client links it to
//! the broker, and to which, and with TLS or not, is the client's.
//!
//! MQTT itself is lora-mqtt's, as meshctl's own link through a radio's
//! client.

use crate::radio::{BROADCAST, Event, Radio, me};
use aes::cipher::{Array, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes256};
use meshctl_proto::meshtastic::{self as pb, MeshPacket, config, module_config};
use prost::Message;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc};

/// The broker the firmware uses unless told, and its root.
const DEFAULT_SERVER: &str = "mqtt.meshtastic.org";
const DEFAULT_ROOT: &str = "msh";

/// The key a key of one byte, 1, stands for: the one everybody knows.
const DEFAULT_KEY: [u8; 16] = [
    0xd4, 0xf1, 0xbb, 0x3a, 0x20, 0x29, 0x07, 0x59, 0xf0, 0xbc, 0xff, 0xab, 0xcf, 0x4e, 0x69, 0x01,
];

/// How often it looks at how it is set, to connect, or again, as it changes.
const LOOK: Duration = Duration::from_secs(5);

/// How long the broker may go without hearing from it: lora-mqtt pings
/// it halfway.
const KEEP_ALIVE: Duration = Duration::from_secs(60);

/// How many packets it remembers, not to take one twice through two
/// gateways, as the firmware's router does with what it has seen.
const SEEN: usize = 256;

/// A channel it reads or publishes through MQTT: its index, its name as
/// the topic has it, its key as used, its hash, and which ways.
#[derive(Debug, Clone, PartialEq)]
struct Linked {
    index: u32,
    name: String,
    key: Vec<u8>,
    hash: u8,
    down: bool,
    up: bool,
}

/// How it is set to read MQTT, as it compares from one look to the next.
#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    host: String,
    port: u16,
    username: String,
    password: String,
    root: String,
    /// Whether what comes decoded, not encrypted, is to be dropped, and
    /// what it publishes, encrypted.
    encrypted_only: bool,
    channels: Vec<Linked>,
    /// Why it does not publish, told to: named for another broker.
    refused: Option<String>,
    /// Whether it goes through its clients, not to the broker itself.
    through_client: bool,
}

impl Wanted {
    /// What it subscribes to: none if it only publishes.
    fn topics(&self) -> Vec<String> {
        let mut topics: Vec<String> = self
            .channels
            .iter()
            .filter(|c| c.down)
            .map(|c| format!("{}/2/e/{}/+", self.root, c.name))
            .collect();
        if !topics.is_empty() {
            topics.push(format!("{}/2/e/PKI/+", self.root));
        }
        topics
    }
}

/// A key as the radio uses it: none for none or 0; the default one for 1,
/// and the simple ones, 2 to 255, as it with its last byte moved on.
fn key_in_use(psk: &[u8]) -> Vec<u8> {
    match psk {
        [] | [0] => Vec::new(),
        [n] => {
            let mut key = DEFAULT_KEY.to_vec();
            key[15] = key[15].wrapping_add(n - 1);
            key
        }
        key => key.to_vec(),
    }
}

/// A channel's hash, as the firmware has it: its name's bytes and its key's,
/// each xored together, then the two.
fn channel_hash(name: &str, key: &[u8]) -> u8 {
    let xor = |bytes: &[u8]| bytes.iter().fold(0u8, |a, b| a ^ b);
    xor(name.as_bytes()) ^ xor(key)
}

/// A preset's name, as an unnamed channel goes by: those the firmware
/// has given up too, as a radio may still be set so.
#[allow(deprecated)]
fn preset_name(lora: Option<&config::LoRaConfig>) -> &'static str {
    use config::lo_ra_config::ModemPreset as P;
    let Some(lora) = lora else { return "" };
    if !lora.use_preset {
        return "Custom";
    }
    match P::try_from(lora.modem_preset) {
        Ok(P::LongFast) => "LongFast",
        Ok(P::LongSlow) => "LongSlow",
        Ok(P::MediumSlow) => "MediumSlow",
        Ok(P::MediumFast) => "MediumFast",
        Ok(P::ShortSlow) => "ShortSlow",
        Ok(P::ShortFast) => "ShortFast",
        Ok(P::ShortTurbo) => "ShortTurbo",
        Ok(P::LongModerate) => "LongMod",
        Ok(P::LongTurbo) => "LongTurbo",
        Ok(P::LiteFast) => "LiteFast",
        Ok(P::LiteSlow) => "LiteSlow",
        Ok(P::NarrowFast) => "NarrowFast",
        Ok(P::NarrowSlow) => "NarrowSlow",
        Ok(P::TinyFast) => "TinyFast",
        Ok(P::TinySlow) => "TinySlow",
        Ok(P::MediumTurbo) => "MediumTurbo",
        Ok(P::VeryLongSlow) | Err(_) => "Invalid",
    }
}

/// How it is set to link to MQTT now; none if not: its module off, over
/// TLS, which this does not speak, or no channel with its downlink on, nor
/// with its uplink, its own uplink turned on.
fn wanted(radio: &Radio) -> Option<Wanted> {
    let mqtt = match radio
        .modules
        .get("mqtt")
        .and_then(|m| m.payload_variant.as_ref())
    {
        Some(module_config::PayloadVariant::Mqtt(mqtt))
            if mqtt.enabled && (mqtt.proxy_to_client_enabled || !mqtt.tls_enabled) =>
        {
            mqtt
        }
        _ => return None,
    };
    let lora = match radio
        .configs
        .get("lora")
        .and_then(|c| c.payload_variant.as_ref())
    {
        Some(config::PayloadVariant::Lora(lora)) => Some(lora),
        _ => None,
    };
    let address = if mqtt.address.is_empty() {
        DEFAULT_SERVER
    } else {
        &mqtt.address
    };
    let (host, port) = match address.rsplit_once(':') {
        Some((host, port)) => (host.to_owned(), port.parse().unwrap_or(1883)),
        None => (address.to_owned(), 1883),
    };
    // Its uplink, named for this broker, by its host, or its host and port.
    let refused = radio.mqtt_uplink.as_ref().and_then(|named| {
        let named = named.to_lowercase();
        let host = host.to_lowercase();
        (named != host && named != format!("{host}:{port}"))
            .then(|| format!("uplink named for {named}, its broker is {host}"))
    });
    let publishing = radio.mqtt_uplink.is_some() && refused.is_none();
    let channels: Vec<Linked> = radio
        .channels
        .values()
        .filter(|c| c.role != pb::channel::Role::Disabled as i32)
        .filter_map(|c| {
            let settings = c.settings.as_ref()?;
            let (down, up) = (
                settings.downlink_enabled,
                publishing && settings.uplink_enabled,
            );
            if !down && !up {
                return None;
            }
            let name = if settings.name.is_empty() {
                preset_name(lora).to_owned()
            } else {
                settings.name.clone()
            };
            let key = key_in_use(&settings.psk);
            Some(Linked {
                index: u32::try_from(c.index).unwrap_or(0),
                hash: channel_hash(&name, &key),
                name,
                key,
                down,
                up,
            })
        })
        .collect();
    if channels.is_empty() {
        return None;
    }
    let mut root = if mqtt.root.is_empty() {
        DEFAULT_ROOT.to_owned()
    } else {
        mqtt.root.clone()
    };
    // The default broker's convention: its root, its region after it.
    if host == DEFAULT_SERVER && root == DEFAULT_ROOT {
        let region = lora
            .and_then(|l| config::lo_ra_config::RegionCode::try_from(l.region).ok())
            .map_or("UNSET", |r| r.as_str_name());
        root = format!("{DEFAULT_ROOT}/{region}");
    }
    Some(Wanted {
        host,
        port,
        username: mqtt.username.clone(),
        password: mqtt.password.clone(),
        root,
        encrypted_only: mqtt.encryption_enabled,
        channels,
        refused,
        through_client: mqtt.proxy_to_client_enabled,
    })
}

/// Opens what a packet carries with its channel's key, AES in counter mode
/// as the firmware has it: its id and sender as the counter's start.
fn opened(key: &[u8], id: u32, from: u32, encrypted: &[u8]) -> Option<Vec<u8>> {
    let mut counter = [0u8; 16];
    counter[..8].copy_from_slice(&u64::from(id).to_le_bytes());
    counter[8..12].copy_from_slice(&from.to_le_bytes());
    let stream = |block: &mut [u8; 16]| -> Option<()> {
        let mut out = Array::from(*block);
        match key.len() {
            16 => Aes128::new(&Array::try_from(key).ok()?).encrypt_block(&mut out),
            32 => Aes256::new(&Array::try_from(key).ok()?).encrypt_block(&mut out),
            _ => return None,
        }
        *block = out.into();
        Some(())
    };
    let mut plain = Vec::with_capacity(encrypted.len());
    for chunk in encrypted.chunks(16) {
        let mut pad = counter;
        stream(&mut pad)?;
        plain.extend(chunk.iter().zip(pad).map(|(c, p)| c ^ p));
        // The whole counter, big-endian, one on.
        for byte in counter.iter_mut().rev() {
            *byte = byte.wrapping_add(1);
            if *byte != 0 {
                break;
            }
        }
    }
    Some(plain)
}

/// Its own packet back from the broker, as it published it: an answer to
/// its clients, as the firmware makes it, that someone got it (an
/// acknowledgement from itself, through MQTT), which stops none of its
/// tries on the air; none for anything else, or on a channel it does not
/// read.
fn echoed(wanted: &Wanted, envelope: &pb::ServiceEnvelope) -> Option<MeshPacket> {
    let packet = envelope.packet.as_ref()?;
    if envelope.gateway_id != format!("!{:08x}", me()) || packet.from != me() {
        return None;
    }
    let channel = wanted
        .channels
        .iter()
        .find(|c| c.down && c.name == envelope.channel_id)?;
    Some(MeshPacket {
        from: me(),
        to: me(),
        channel: channel.index,
        payload_variant: Some(pb::mesh_packet::PayloadVariant::Decoded(pb::Data {
            portnum: pb::PortNum::RoutingApp as i32,
            payload: pb::Routing {
                variant: Some(pb::routing::Variant::ErrorReason(
                    pb::routing::Error::None as i32,
                )),
                ..Default::default()
            }
            .encode_to_vec(),
            request_id: packet.id,
            ..Default::default()
        })),
        transport_mechanism: pb::mesh_packet::TransportMechanism::TransportMqtt as i32,
        ..Default::default()
    })
}

/// A packet as the radio takes it from MQTT: on the channel its hash names,
/// opened with its key, marked as heard through MQTT; none if it is not one
/// it reads, or not for it.
fn taken(wanted: &Wanted, envelope: pb::ServiceEnvelope) -> Option<MeshPacket> {
    let mut packet = envelope.packet?;
    if envelope.gateway_id == format!("!{:08x}", me()) || packet.from == me() {
        return None;
    }
    if packet.hop_limit > 7 || packet.hop_start > 7 {
        return None;
    }
    let pki = envelope.channel_id == "PKI";
    match packet.payload_variant.take() {
        // Sealed to one node: only if to it, and it cannot open it here.
        Some(pb::mesh_packet::PayloadVariant::Encrypted(_)) if pki => return None,
        Some(pb::mesh_packet::PayloadVariant::Encrypted(sealed)) => {
            let hash = u8::try_from(packet.channel).ok()?;
            let (channel, data) = wanted
                .channels
                .iter()
                .filter(|c| c.down && c.hash == hash && !c.key.is_empty())
                .find_map(|c| {
                    let plain = opened(&c.key, packet.id, packet.from, &sealed)?;
                    let data = pb::Data::decode(plain.as_slice()).ok()?;
                    (data.portnum != 0).then_some((c.index, data))
                })?;
            packet.channel = channel;
            packet.payload_variant = Some(pb::mesh_packet::PayloadVariant::Decoded(data));
        }
        // Decoded on the broker: dropped if only what is encrypted is
        // taken, and never an admin packet.
        Some(pb::mesh_packet::PayloadVariant::Decoded(data)) => {
            let channel = wanted
                .channels
                .iter()
                .find(|c| c.down && c.name == envelope.channel_id)?;
            if wanted.encrypted_only || data.portnum == pb::PortNum::AdminApp as i32 {
                return None;
            }
            packet.channel = channel.index;
            packet.payload_variant = Some(pb::mesh_packet::PayloadVariant::Decoded(data));
        }
        None => return None,
    }
    packet.via_mqtt = true;
    packet.transport_mechanism = pb::mesh_packet::TransportMechanism::TransportMqtt as i32;
    packet.rx_time = Some(meshctl_fakes::now());
    packet.rx_snr = 0.0;
    packet.rx_rssi = None;
    packet.pki_encrypted = false;
    Some(packet)
}

/// What it publishes for a text one of its clients sent to everyone: its
/// node info first, if it has not said who it is or is someone else now,
/// then the text, each as its topic and envelope, from it to everyone, as
/// its Router sends what it sends; or why nothing.
fn uplinked(
    wanted: &Wanted,
    radio: &mut Radio,
    packet: &MeshPacket,
) -> Result<Vec<(String, i32, MeshPacket, pb::ServiceEnvelope)>, String> {
    let Some(pb::mesh_packet::PayloadVariant::Decoded(text)) = &packet.payload_variant else {
        return Err("not a text".into());
    };
    if let Some(refused) = &wanted.refused {
        return Err(refused.clone());
    }
    let channel = wanted
        .channels
        .iter()
        .find(|c| c.up && i64::from(c.index) == i64::from(packet.channel))
        .ok_or(format!("channel {}'s uplink is off", packet.channel))?;
    let lora = match radio
        .configs
        .get("lora")
        .and_then(|c| c.payload_variant.as_ref())
    {
        Some(config::PayloadVariant::Lora(lora)) => Some(lora),
        _ => None,
    };
    let hops = lora.map_or(3, |l| if l.hop_limit > 0 { l.hop_limit } else { 3 });
    let ok_to_mqtt = u32::from(lora.is_some_and(|l| l.config_ok_to_mqtt));
    let gateway = format!("!{:08x}", me());
    let sent = |id: u32, data: pb::Data| {
        let data = pb::Data {
            bitfield: Some(ok_to_mqtt),
            ..data
        };
        let port = data.portnum;
        let payload = if wanted.encrypted_only && !channel.key.is_empty() {
            pb::mesh_packet::PayloadVariant::Encrypted(
                opened(&channel.key, id, me(), &data.encode_to_vec()).unwrap_or_default(),
            )
        } else {
            pb::mesh_packet::PayloadVariant::Decoded(data)
        };
        let packet = MeshPacket {
            from: me(),
            to: BROADCAST,
            id,
            channel: u32::from(channel.hash),
            hop_limit: hops,
            hop_start: hops,
            payload_variant: Some(payload),
            ..Default::default()
        };
        let envelope = pb::ServiceEnvelope {
            packet: Some(packet.clone()),
            channel_id: channel.name.clone(),
            gateway_id: gateway.clone(),
        };
        (
            format!("{}/2/e/{}/{gateway}", wanted.root, channel.name),
            port,
            packet,
            envelope,
        )
    };
    let fresh = || u32::try_from(meshctl_fakes::random(u64::from(u32::MAX - 1)) + 1).unwrap_or(1);
    let mut out = Vec::new();
    let mut user = radio.owner.clone();
    if user.id.is_empty() {
        user.id.clone_from(&gateway);
    }
    if radio.uplinked_as.as_ref() != Some(&user) {
        out.push(sent(
            fresh(),
            pb::Data {
                portnum: pb::PortNum::NodeinfoApp as i32,
                payload: user.encode_to_vec(),
                ..Default::default()
            },
        ));
        radio.uplinked_as = Some(user);
    }
    let id = if packet.id == 0 { fresh() } else { packet.id };
    out.push(sent(id, text.clone()));
    Ok(out)
}

/// Says how its MQTT is, for `/radio` to tell.
fn state(radio: &Mutex<Radio>, said: impl Into<String>) {
    radio.lock().unwrap_or_else(|e| e.into_inner()).mqtt_state = Some(said.into());
}

/// Links to its broker as it is set to, for as long as it runs: connected
/// while set so, again as how it is set changes, again a while after a
/// failure; what it is to publish meanwhile, not connected, is dropped.
pub async fn run(radio: Arc<Mutex<Radio>>, events: broadcast::Sender<Event>) {
    let (sender, mut uplinks) = mpsc::unbounded_channel();
    let (handed, mut proxied) = mpsc::unbounded_channel();
    {
        let mut radio = radio.lock().unwrap_or_else(|e| e.into_inner());
        radio.uplinks = Some(sender);
        radio.proxied = Some(handed);
    }
    let mut wait = Duration::from_secs(5);
    loop {
        while let Ok(packet) = uplinks.try_recv() {
            meshctl_fakes::say!("mqtt: not connected, packet {} not published", packet.id);
        }
        while let Ok((topic, _)) = proxied.try_recv() {
            meshctl_fakes::say!("mqtt: a client handed {topic}, not going through it, dropped");
        }
        let now = wanted(&radio.lock().unwrap_or_else(|e| e.into_inner()));
        let Some(now) = now else {
            radio.lock().unwrap_or_else(|e| e.into_inner()).mqtt_state = None;
            tokio::time::sleep(LOOK).await;
            continue;
        };
        let wire = if now.through_client {
            Wire::Client {
                events: events.clone(),
                handed: &mut proxied,
            }
        } else {
            match direct(&now).await {
                Ok(stream) => Wire::Direct(stream),
                Err(error) => {
                    meshctl_fakes::say!(
                        "mqtt {}:{}: {error}; again in {} s",
                        now.host,
                        now.port,
                        wait.as_secs()
                    );
                    state(&radio, format!("failed: {error}"));
                    tokio::time::sleep(wait).await;
                    wait = (wait * 2).min(Duration::from_secs(300));
                    continue;
                }
            }
        };
        match serve(&radio, &events, &now, &mut uplinks, wire).await {
            // Set otherwise: at once, as it is now.
            Ok(()) => wait = Duration::from_secs(5),
            Err(error) => {
                meshctl_fakes::say!(
                    "mqtt {}:{}: {error}; again in {} s",
                    now.host,
                    now.port,
                    wait.as_secs()
                );
                state(&radio, format!("failed: {error}"));
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(Duration::from_secs(300));
            }
        }
    }
}

/// Its way to the broker: its own link, or its clients.
enum Wire<'a> {
    Direct(Box<lora_mqtt::Client>),
    Client {
        events: broadcast::Sender<Event>,
        handed: &'a mut mpsc::UnboundedReceiver<(String, Vec<u8>)>,
    },
}

impl Wire<'_> {
    /// Publishes, at QoS 0: itself, as it next reads, or handed to its
    /// clients.
    fn publish(&mut self, topic: &str, payload: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Direct(client) => client
                .publish(topic, payload, false)
                .map_err(std::io::Error::other),
            Self::Client { events, .. } => {
                let _ = events.send(Event::Proxied(pb::MqttClientProxyMessage {
                    topic: topic.to_owned(),
                    retained: false,
                    payload_variant: Some(pb::mqtt_client_proxy_message::PayloadVariant::Data(
                        payload.to_vec(),
                    )),
                }));
                Ok(())
            }
        }
    }

    /// The next message published to it: its topic and payload, or none for
    /// what is not one. Its own link kept alive meanwhile; its clients
    /// keep theirs.
    async fn next(&mut self) -> std::io::Result<Option<(String, Vec<u8>)>> {
        match self {
            Self::Direct(client) => match client.next().await.map_err(std::io::Error::other)? {
                lora_mqtt::Event::Message(message) => Ok(Some((message.topic, message.payload))),
                lora_mqtt::Event::Refused { topic, reason } => {
                    meshctl_fakes::say!("mqtt: not subscribed to {topic}: {reason}");
                    Ok(None)
                }
                _ => Ok(None),
            },
            Self::Client { handed, .. } => match handed.recv().await {
                Some(handed) => Ok(Some(handed)),
                None => std::future::pending().await,
            },
        }
    }

    /// Leaves the broker, as it is set otherwise.
    async fn leave(self) {
        if let Self::Direct(client) = self {
            client.disconnect().await;
        }
    }

    fn name(&self, wanted: &Wanted) -> String {
        match self {
            Self::Direct(_) => format!("{}:{}", wanted.host, wanted.port),
            Self::Client { .. } => format!("{}:{} through its client", wanted.host, wanted.port),
        }
    }
}

/// Its own link to its broker, connected and subscribed, in MQTT 3.1.1 as
/// the firmware's.
async fn direct(wanted: &Wanted) -> std::io::Result<Box<lora_mqtt::Client>> {
    let client = format!(
        "meshctl-fake-{:08x}",
        meshctl_fakes::random(u64::from(u32::MAX))
    );
    let mut options = lora_mqtt::Options::new(client);
    options.version = lora_mqtt::Version::V311;
    options.username = Some(wanted.username.clone()).filter(|u| !u.is_empty());
    options.password = Some(wanted.password.clone()).filter(|p| !p.is_empty());
    options.keep_alive = KEEP_ALIVE;
    options.connect_timeout = Duration::from_secs(10);
    let broker = lora_mqtt::Broker::new(wanted.host.as_str(), wanted.port);
    let mut client = lora_mqtt::connect(&broker, &options)
        .await
        .map_err(std::io::Error::other)?;
    for topic in wanted.topics() {
        client.subscribe(&topic).map_err(std::io::Error::other)?;
    }
    Ok(Box::new(client))
}

/// Linked to its broker, reading it, until how it is set changes; an error
/// if the link fails.
async fn serve(
    radio: &Mutex<Radio>,
    events: &broadcast::Sender<Event>,
    wanted: &Wanted,
    uplinks: &mut mpsc::UnboundedReceiver<MeshPacket>,
    mut wire: Wire<'_>,
) -> std::io::Result<()> {
    // Who it is, said again on each link, before its first text: set
    // otherwise, as sealed now, or the broker's before.
    radio.lock().unwrap_or_else(|e| e.into_inner()).uplinked_as = None;
    let topics = wanted.topics();
    let linked = wire.name(wanted);
    let up: Vec<&str> = wanted
        .channels
        .iter()
        .filter(|c| c.up)
        .map(|c| c.name.as_str())
        .collect();
    let goes = |taken_in: u64, heard: u64, published: u64| {
        let mut goes = Vec::new();
        if !topics.is_empty() {
            goes.push(format!(
                "reading {}: {taken_in} taken of {heard}",
                topics.join(", ")
            ));
        }
        if !up.is_empty() {
            goes.push(format!(
                "PUBLISHING on {}: {published} published",
                up.join(", ")
            ));
        }
        if let Some(refused) = &wanted.refused {
            goes.push(format!("not publishing: {refused}"));
        }
        goes.join("; ")
    };
    meshctl_fakes::say!("mqtt {linked}: connected, {}", goes(0, 0, 0));
    state(radio, goes(0, 0, 0));
    let mut seen: VecDeque<(u32, u32)> = VecDeque::with_capacity(SEEN);
    let mut look = tokio::time::interval(LOOK);
    let (mut heard, mut taken_in, mut sent_out) = (0u64, 0u64, 0u64);
    loop {
        tokio::select! {
            Some(packet) = uplinks.recv() => {
                let out = uplinked(wanted, &mut radio.lock().unwrap_or_else(|e| e.into_inner()), &packet);
                let out = match out {
                    Ok(out) => out,
                    Err(why) => {
                        meshctl_fakes::say!("mqtt: packet {} not published: {why}", packet.id);
                        continue;
                    }
                };
                for (topic, port, sent, envelope) in out {
                    let payload = envelope.encode_to_vec();
                    wire.publish(&topic, &payload)?;
                    sent_out += 1;
                    let port = pb::PortNum::try_from(port).map_or("UNKNOWN_APP", |p| p.as_str_name());
                    meshctl_fakes::tell!(
                        Uplinked,
                        {"topic": topic, "packet_id": sent.id, "port": port, "raw": meshctl_fakes::hex(&payload)},
                        "mqtt: published {port} {} to {topic}",
                        sent.id
                    );
                }
                state(radio, goes(taken_in, heard, sent_out));
            }
            got = wire.next() => {
                let Some((_, payload)) = got? else { continue };
                heard += 1;
                let Ok(envelope) = pb::ServiceEnvelope::decode(payload.as_slice()) else { continue };
                if let Some(answer) = echoed(wanted, &envelope) {
                    meshctl_fakes::say!("mqtt: its own packet back from the broker: got by someone");
                    let _ = events.send(Event::Heard(answer));
                    continue;
                }
                let Some(packet) = taken(wanted, envelope) else { continue };
                // What the radio is set to drop: a node ignored, or MQTT.
                if radio.lock().unwrap_or_else(|e| e.into_inner()).drops_from_mqtt(packet.from) {
                    continue;
                }
                // Once, through whichever gateway it came first.
                let key = (packet.from, packet.id);
                if seen.contains(&key) {
                    continue;
                }
                if seen.len() == SEEN {
                    seen.pop_front();
                }
                seen.push_back(key);
                taken_in += 1;
                let _ = events.send(Event::Heard(packet));
            }
            _ = look.tick() => {
                let now = wanted_now(radio);
                state(radio, goes(taken_in, heard, sent_out));
                if now.as_ref() != Some(wanted) {
                    meshctl_fakes::say!("mqtt {linked}: set otherwise, left");
                    break;
                }
            }
        }
    }
    wire.leave().await;
    Ok(())
}

fn wanted_now(radio: &Mutex<Radio>) -> Option<Wanted> {
    wanted(&radio.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_channel_is_named_and_hashed_as_the_firmware_has_it() {
        let key = key_in_use(&[1]);
        assert_eq!(key, DEFAULT_KEY);
        // LongFast with the default key: 8, as every LongFast packet says.
        assert_eq!(channel_hash("LongFast", &key), 8);
        assert_eq!(key_in_use(&[2])[15], DEFAULT_KEY[15] + 1);
        assert!(key_in_use(&[0]).is_empty());
    }

    #[test]
    fn a_packet_is_opened_as_it_was_sealed() {
        // Counter mode: sealing and opening are the same.
        let data = pb::Data {
            portnum: pb::PortNum::TextMessageApp as i32,
            payload: b"hola, mundo, a text long enough to take two blocks".to_vec(),
            ..Default::default()
        }
        .encode_to_vec();
        let sealed = opened(&DEFAULT_KEY, 0x1234_5678, 0x0bad_cafe, &data).unwrap();
        assert_ne!(sealed, data);
        assert_eq!(
            opened(&DEFAULT_KEY, 0x1234_5678, 0x0bad_cafe, &sealed).unwrap(),
            data
        );
        // Another packet's counter opens nothing.
        assert_ne!(
            opened(&DEFAULT_KEY, 0x1234_5679, 0x0bad_cafe, &sealed).unwrap(),
            data
        );
    }

    #[test]
    fn what_comes_is_taken_on_its_channel_opened_and_marked() {
        let channel = Linked {
            index: 0,
            name: "LongFast".into(),
            key: DEFAULT_KEY.to_vec(),
            hash: 8,
            down: true,
            up: false,
        };
        let wanted = Wanted {
            host: "broker".into(),
            port: 1883,
            username: String::new(),
            password: String::new(),
            root: "msh/EU_868".into(),
            encrypted_only: false,
            channels: vec![channel],
            refused: None,
            through_client: false,
        };
        let data = pb::Data {
            portnum: pb::PortNum::TextMessageApp as i32,
            payload: b"from afar".to_vec(),
            ..Default::default()
        };
        let sealed = opened(&DEFAULT_KEY, 42, 0x0c0f_fee0, &data.encode_to_vec()).unwrap();
        let envelope = |from: u32, gateway: &str| pb::ServiceEnvelope {
            packet: Some(MeshPacket {
                from,
                to: u32::MAX,
                id: 42,
                channel: 8,
                hop_limit: 2,
                hop_start: 3,
                payload_variant: Some(pb::mesh_packet::PayloadVariant::Encrypted(sealed.clone())),
                ..Default::default()
            }),
            channel_id: "LongFast".into(),
            gateway_id: gateway.into(),
        };
        let packet = taken(&wanted, envelope(0x0c0f_fee0, "!0a0b0c0d")).unwrap();
        assert!(packet.via_mqtt);
        assert_eq!(packet.channel, 0);
        assert_eq!(
            packet.payload_variant,
            Some(pb::mesh_packet::PayloadVariant::Decoded(data))
        );
        // Its own, as it would publish it, never.
        assert!(taken(&wanted, envelope(me(), "!0a0b0c0d")).is_none());
        assert!(taken(&wanted, envelope(0x0c0f_fee0, &format!("!{:08x}", me()))).is_none());
        // Its own back, as it published it: someone got it, through MQTT.
        let mine = format!("!{:08x}", me());
        let answer = echoed(&wanted, &envelope(me(), &mine)).unwrap();
        assert_eq!((answer.from, answer.to), (me(), me()));
        assert_eq!(
            answer.transport_mechanism,
            pb::mesh_packet::TransportMechanism::TransportMqtt as i32
        );
        let Some(pb::mesh_packet::PayloadVariant::Decoded(said)) = answer.payload_variant else {
            panic!("an answer");
        };
        assert_eq!(said.request_id, 42);
        assert_eq!(said.portnum, pb::PortNum::RoutingApp as i32);
        assert!(echoed(&wanted, &envelope(0x0c0f_fee0, "!0a0b0c0d")).is_none());
        assert!(echoed(&wanted, &envelope(me(), "!0a0b0c0d")).is_none());
        // On a channel it only publishes on, nothing.
        let only_up = Wanted {
            channels: vec![Linked {
                down: false,
                up: true,
                ..wanted.channels[0].clone()
            }],
            ..wanted
        };
        assert!(taken(&only_up, envelope(0x0c0f_fee0, "!0a0b0c0d")).is_none());
        assert!(only_up.topics().is_empty());
    }

    /// A radio on a broker, its primary channel's down- and uplink on.
    fn on_a_broker(uplink: bool) -> Radio {
        let mut radio = Radio::new();
        radio.modules.insert(
            "mqtt".into(),
            pb::ModuleConfig {
                payload_variant: Some(module_config::PayloadVariant::Mqtt(
                    module_config::MqttConfig {
                        enabled: true,
                        address: "broker.example:1883".into(),
                        root: "msh/EU_868".into(),
                        encryption_enabled: true,
                        ..Default::default()
                    },
                )),
            },
        );
        let primary = radio.channels.get_mut(&0).unwrap();
        let settings = primary.settings.get_or_insert_default();
        settings.psk = vec![1];
        settings.downlink_enabled = true;
        settings.uplink_enabled = true;
        radio.mqtt_uplink = uplink.then(|| "broker.example".into());
        radio
    }

    #[test]
    fn it_publishes_only_with_its_uplink_turned_on() {
        let down_only = wanted(&on_a_broker(false)).unwrap();
        assert!(down_only.channels.iter().all(|c| c.down && !c.up));
        let both = wanted(&on_a_broker(true)).unwrap();
        assert!(both.channels.iter().any(|c| c.down && c.up));
        // Named for another broker, it does not, and says why.
        let mut radio = on_a_broker(true);
        radio.mqtt_uplink = Some("mqtt.meshtastic.org".into());
        let elsewhere = wanted(&radio).unwrap();
        assert!(elsewhere.channels.iter().all(|c| !c.up));
        assert!(elsewhere.refused.unwrap().contains("broker.example"));
        // By its host and port too, in any case.
        radio.mqtt_uplink = Some("Broker.Example:1883".into());
        assert!(wanted(&radio).unwrap().channels.iter().any(|c| c.up));
        // Its channel's uplink on is not enough, nor its own alone.
        let mut radio = on_a_broker(true);
        let settings = radio
            .channels
            .get_mut(&0)
            .unwrap()
            .settings
            .as_mut()
            .unwrap();
        settings.uplink_enabled = false;
        settings.downlink_enabled = false;
        assert!(wanted(&radio).is_none());
    }

    #[test]
    fn a_text_is_published_after_who_it_is_once_sealed_as_heard() {
        let mut radio = on_a_broker(true);
        let wanted = wanted(&radio).unwrap();
        let text = pb::Data {
            portnum: pb::PortNum::TextMessageApp as i32,
            payload: b"hola dende o fake".to_vec(),
            ..Default::default()
        };
        let packet = MeshPacket {
            from: 0,
            to: BROADCAST,
            id: 77,
            channel: 0,
            payload_variant: Some(pb::mesh_packet::PayloadVariant::Decoded(text.clone())),
            ..Default::default()
        };
        let out = uplinked(&wanted, &mut radio, &packet).unwrap();
        assert_eq!(out.len(), 2);
        let ports: Vec<i32> = out.iter().map(|o| o.1).collect();
        assert_eq!(
            ports,
            [
                pb::PortNum::NodeinfoApp as i32,
                pb::PortNum::TextMessageApp as i32
            ]
        );
        let (topic, _, sent, envelope) = &out[1];
        assert_eq!(topic, &format!("msh/EU_868/2/e/NarrowFast/!{:08x}", me()));
        assert_eq!(
            (sent.from, sent.to, sent.id, sent.channel),
            (me(), BROADCAST, 77, 21)
        );
        assert_eq!(envelope.gateway_id, format!("!{:08x}", me()));
        // Its own, never taken back as the broker hands it again; sealed
        // with its channel's key, as anybody else on it opens it.
        assert!(taken(&wanted, envelope.clone()).is_none());
        let Some(pb::mesh_packet::PayloadVariant::Encrypted(sealed)) =
            &envelope.packet.as_ref().unwrap().payload_variant
        else {
            panic!("sealed, its MQTT encryption on");
        };
        let data =
            pb::Data::decode(opened(&DEFAULT_KEY, 77, me(), sealed).unwrap().as_slice()).unwrap();
        assert_eq!((data.portnum, &data.payload), (text.portnum, &text.payload));
        // Who it is, once; again, once it is someone else.
        assert_eq!(uplinked(&wanted, &mut radio, &packet).unwrap().len(), 1);
        radio.owner.long_name = "Somebody Else Now".into();
        assert_eq!(uplinked(&wanted, &mut radio, &packet).unwrap().len(), 2);
        // On a channel with its uplink off, nothing.
        let elsewhere = MeshPacket {
            channel: 1,
            ..packet
        };
        assert!(uplinked(&wanted, &mut radio, &elsewhere).is_err());
    }
}
