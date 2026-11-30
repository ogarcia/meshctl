// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio's MQTT downlink, read only, as the firmware's MQTT module has
//! it (MQTT.cpp): with its module on and a channel with its downlink on, it
//! connects to its broker, subscribes to `{root}/2/e/{channel}/+` for each
//! such channel and to `{root}/2/e/PKI/+`, and takes each packet that comes
//! as heard through MQTT, opened with its channel's key, but its own,
//! those heard already through another gateway, and those it is set to
//! drop: from a node ignored, or any with its LoRa's `ignore_mqtt` on. It never publishes: a fake
//! radio on a real mesh's broker would show on its map.
//!
//! MQTT 3.1.1 as little as it takes, written here: CONNECT, SUBSCRIBE, a
//! PUBLISH received at QoS 0 or 1, and PINGREQ.

use crate::radio::{Event, ME, Radio};
use aes::cipher::{Array, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes256};
use meshctl_proto::meshtastic::{self as pb, MeshPacket, config, module_config};
use prost::Message;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::broadcast;

/// The broker the firmware uses unless told, and its root.
const DEFAULT_SERVER: &str = "mqtt.meshtastic.org";
const DEFAULT_ROOT: &str = "msh";

/// The key a key of one byte, 1, stands for: the one everybody knows.
const DEFAULT_KEY: [u8; 16] = [
    0xd4, 0xf1, 0xbb, 0x3a, 0x20, 0x29, 0x07, 0x59, 0xf0, 0xbc, 0xff, 0xab, 0xcf, 0x4e, 0x69, 0x01,
];

/// How often it looks at how it is set, to connect, or again, as it changes.
const LOOK: Duration = Duration::from_secs(5);

/// How often it tells the broker it is there, half its keep-alive.
const KEEP_ALIVE: u16 = 60;

/// How many packets it remembers, not to take one twice through two
/// gateways, as the firmware's router does with what it has seen.
const SEEN: usize = 256;

/// A channel it reads through MQTT: its index, its name as the topic has
/// it, its key as used, and its hash.
#[derive(Debug, Clone, PartialEq)]
struct Downlink {
    index: u32,
    name: String,
    key: Vec<u8>,
    hash: u8,
}

/// How it is set to read MQTT, as it compares from one look to the next.
#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    host: String,
    port: u16,
    username: String,
    password: String,
    root: String,
    /// Whether what comes decoded, not encrypted, is to be dropped.
    encrypted_only: bool,
    channels: Vec<Downlink>,
}

impl Wanted {
    fn topics(&self) -> Vec<String> {
        let mut topics: Vec<String> = self
            .channels
            .iter()
            .map(|c| format!("{}/2/e/{}/+", self.root, c.name))
            .collect();
        topics.push(format!("{}/2/e/PKI/+", self.root));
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

/// How it is set to read MQTT now; none if not: its module off, over TLS,
/// which this does not speak, or no channel with its downlink on.
fn wanted(radio: &Radio) -> Option<Wanted> {
    let mqtt = match radio
        .modules
        .get("mqtt")
        .and_then(|m| m.payload_variant.as_ref())
    {
        Some(module_config::PayloadVariant::Mqtt(mqtt)) if mqtt.enabled && !mqtt.tls_enabled => {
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
    let channels: Vec<Downlink> = radio
        .channels
        .values()
        .filter(|c| c.role != pb::channel::Role::Disabled as i32)
        .filter_map(|c| {
            let settings = c.settings.as_ref()?;
            if !settings.downlink_enabled {
                return None;
            }
            let name = if settings.name.is_empty() {
                preset_name(lora).to_owned()
            } else {
                settings.name.clone()
            };
            let key = key_in_use(&settings.psk);
            Some(Downlink {
                index: u32::try_from(c.index).unwrap_or(0),
                hash: channel_hash(&name, &key),
                name,
                key,
            })
        })
        .collect();
    if channels.is_empty() {
        return None;
    }
    let address = if mqtt.address.is_empty() {
        DEFAULT_SERVER
    } else {
        &mqtt.address
    };
    let (host, port) = match address.rsplit_once(':') {
        Some((host, port)) => (host.to_owned(), port.parse().unwrap_or(1883)),
        None => (address.to_owned(), 1883),
    };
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

/// A packet as the radio takes it from MQTT: on the channel its hash names,
/// opened with its key, marked as heard through MQTT; none if it is not one
/// it reads, or not for it.
fn taken(wanted: &Wanted, envelope: pb::ServiceEnvelope) -> Option<MeshPacket> {
    let mut packet = envelope.packet?;
    if envelope.gateway_id == format!("!{ME:08x}") || packet.from == ME {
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
                .filter(|c| c.hash == hash && !c.key.is_empty())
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
                .find(|c| c.name == envelope.channel_id)?;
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

/// An MQTT packet's remaining length, as it is written.
fn length(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let mut byte = u8::try_from(n % 128).unwrap_or(0);
        n /= 128;
        if n > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if n == 0 {
            return out;
        }
    }
}

/// A string, as MQTT writes one: its length, then its bytes.
fn string(text: &str) -> Vec<u8> {
    let mut out = u16::try_from(text.len())
        .unwrap_or(u16::MAX)
        .to_be_bytes()
        .to_vec();
    out.extend(text.as_bytes());
    out
}

/// An MQTT packet, its first byte and the rest.
fn packet(first: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![first];
    out.extend(length(body.len()));
    out.extend(body);
    out
}

/// CONNECT: a clean session, its client id, and the user and password
/// given.
fn connect(wanted: &Wanted, client: &str) -> Vec<u8> {
    let mut flags = 0x02;
    let mut payload = string(client);
    if !wanted.username.is_empty() {
        flags |= 0x80;
        payload.extend(string(&wanted.username));
        if !wanted.password.is_empty() {
            flags |= 0x40;
            payload.extend(string(&wanted.password));
        }
    }
    let mut body = string("MQTT");
    body.extend([4, flags]);
    body.extend(KEEP_ALIVE.to_be_bytes());
    body.extend(payload);
    packet(0x10, &body)
}

/// SUBSCRIBE to every topic, at QoS 0.
fn subscribe(topics: &[String]) -> Vec<u8> {
    let mut body = 1u16.to_be_bytes().to_vec();
    for topic in topics {
        body.extend(string(topic));
        body.push(0);
    }
    packet(0x82, &body)
}

/// Reads one MQTT packet: its first byte and the rest.
async fn read(stream: &mut TcpStream) -> std::io::Result<(u8, Vec<u8>)> {
    let first = stream.read_u8().await?;
    let mut size = 0usize;
    for shift in (0..4).map(|i| 7 * i) {
        let byte = stream.read_u8().await?;
        size |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            break;
        }
    }
    let mut body = vec![0; size];
    stream.read_exact(&mut body).await?;
    Ok((first, body))
}

/// A PUBLISH's topic and payload, and its packet id if it wants an answer.
fn published(first: u8, body: &[u8]) -> Option<(String, Option<u16>, &[u8])> {
    let qos = (first >> 1) & 3;
    let len = usize::from(u16::from_be_bytes([*body.first()?, *body.get(1)?]));
    let topic = String::from_utf8_lossy(body.get(2..2 + len)?).into_owned();
    let mut at = 2 + len;
    let id = if qos > 0 {
        let id = u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]);
        at += 2;
        Some(id)
    } else {
        None
    };
    Some((topic, id, body.get(at..)?))
}

/// Says how its MQTT is, for `/radio` to tell.
fn state(radio: &Mutex<Radio>, said: impl Into<String>) {
    radio.lock().unwrap_or_else(|e| e.into_inner()).mqtt_state = Some(said.into());
}

/// Reads its broker as it is set to, for as long as it runs: connected while
/// set so, again as how it is set changes, again a while after a failure.
pub async fn run(radio: Arc<Mutex<Radio>>, events: broadcast::Sender<Event>) {
    let mut wait = Duration::from_secs(5);
    loop {
        let now = wanted(&radio.lock().unwrap_or_else(|e| e.into_inner()));
        let Some(now) = now else {
            radio.lock().unwrap_or_else(|e| e.into_inner()).mqtt_state = None;
            tokio::time::sleep(LOOK).await;
            continue;
        };
        match serve(&radio, &events, &now).await {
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

/// Connected to its broker, reading it, until how it is set changes; an
/// error if the link fails.
async fn serve(
    radio: &Mutex<Radio>,
    events: &broadcast::Sender<Event>,
    wanted: &Wanted,
) -> std::io::Result<()> {
    let timeout = |what: &str| std::io::Error::new(std::io::ErrorKind::TimedOut, what.to_owned());
    let mut stream = tokio::time::timeout(
        Duration::from_secs(10),
        TcpStream::connect((wanted.host.as_str(), wanted.port)),
    )
    .await
    .map_err(|_| timeout("no answer"))??;
    let client = format!(
        "meshctl-fake-{:08x}",
        meshctl_fakes::random(u64::from(u32::MAX))
    );
    stream.write_all(&connect(wanted, &client)).await?;
    let (first, body) = tokio::time::timeout(Duration::from_secs(10), read(&mut stream))
        .await
        .map_err(|_| timeout("no CONNACK"))??;
    if first >> 4 != 2 || body.get(1) != Some(&0) {
        return Err(std::io::Error::other(format!(
            "refused, code {}",
            body.get(1).copied().unwrap_or(0xff)
        )));
    }
    let topics = wanted.topics();
    stream.write_all(&subscribe(&topics)).await?;
    meshctl_fakes::say!(
        "mqtt {}:{}: connected, reading {}",
        wanted.host,
        wanted.port,
        topics.join(", ")
    );
    state(radio, format!("reading {}", topics.join(", ")));
    let mut seen: VecDeque<(u32, u32)> = VecDeque::with_capacity(SEEN);
    let mut ping = tokio::time::interval(Duration::from_secs(u64::from(KEEP_ALIVE / 2)));
    let mut look = tokio::time::interval(LOOK);
    let (mut heard, mut taken_in) = (0u64, 0u64);
    loop {
        tokio::select! {
            got = read(&mut stream) => {
                let (first, body) = got?;
                if first >> 4 != 3 {
                    continue;
                }
                let Some((_, id, payload)) = published(first, &body) else { continue };
                if let Some(id) = id {
                    let mut ack = vec![0x40, 2];
                    ack.extend(id.to_be_bytes());
                    stream.write_all(&ack).await?;
                }
                heard += 1;
                let Ok(envelope) = pb::ServiceEnvelope::decode(payload) else { continue };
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
            _ = ping.tick() => stream.write_all(&[0xc0, 0]).await?,
            _ = look.tick() => {
                let now = wanted_now(radio);
                state(radio, format!("reading {}: {taken_in} taken of {heard}", topics.join(", ")));
                if now.as_ref() != Some(wanted) {
                    meshctl_fakes::say!("mqtt {}:{}: set otherwise, left", wanted.host, wanted.port);
                    let _ = stream.write_all(&[0xe0, 0]).await;
                    return Ok(());
                }
            }
        }
    }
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
    fn an_mqtt_packet_is_written_and_read_as_the_protocol_has_it() {
        assert_eq!(length(0), vec![0]);
        assert_eq!(length(127), vec![127]);
        assert_eq!(length(128), vec![0x80, 1]);
        assert_eq!(length(16_383), vec![0xff, 0x7f]);
        let mut body = string("msh/EU_868/2/e/LongFast/!abcd");
        body.extend(7u16.to_be_bytes());
        body.extend(b"payload");
        let (topic, id, payload) = published(0x32, &body).unwrap();
        assert_eq!(topic, "msh/EU_868/2/e/LongFast/!abcd");
        assert_eq!((id, payload), (Some(7), &b"payload"[..]));
    }

    #[test]
    fn what_comes_is_taken_on_its_channel_opened_and_marked() {
        let channel = Downlink {
            index: 0,
            name: "LongFast".into(),
            key: DEFAULT_KEY.to_vec(),
            hash: 8,
        };
        let wanted = Wanted {
            host: "broker".into(),
            port: 1883,
            username: String::new(),
            password: String::new(),
            root: "msh/EU_868".into(),
            encrypted_only: false,
            channels: vec![channel],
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
        assert!(taken(&wanted, envelope(ME, "!0a0b0c0d")).is_none());
        assert!(taken(&wanted, envelope(0x0c0f_fee0, &format!("!{ME:08x}"))).is_none());
    }
}
