// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio's clients, each on a TCP link of its own: what they send it,
//! and what it sends them. Each packet a client sends is answered with a
//! QueueStatus, as the firmware's MeshService does, and paced per client,
//! as its PhoneAPI paces each connection (PhoneAPI.cpp,
//! `handleToRadioPacket`).

use crate::radio::{Event, Paces, Radio, me};
use meshctl_fakes::clock::Clock;
use meshctl_proto::frame::{self, FrameParser};
use meshctl_proto::meshtastic::{
    self as pb, AdminMessage, FromRadio, MeshPacket, PortNum, ToRadio, from_radio, mesh_packet,
    to_radio,
};
use prost::Message;
use prost_reflect::DynamicMessage;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::broadcast;

/// Sends a client something about what it sent, said as answered.
async fn send(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    radio: &Mutex<Radio>,
    reply: from_radio::PayloadVariant,
) -> std::io::Result<()> {
    write(writer, radio, reply, meshctl_fakes::Kind::Answered).await
}

/// Sends a client something, said as of its kind, unless a note: then
/// only sent, as each part of the configuration is. Its times by the
/// radio's clock.
async fn write(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    radio: &Mutex<Radio>,
    reply: from_radio::PayloadVariant,
    kind: meshctl_fakes::Kind,
) -> std::io::Result<()> {
    let clock = radio
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clock
        .clone();
    let message = FromRadio {
        id: 0,
        payload_variant: Some(by_clock(reply, &clock)),
    };
    let bytes = message.encode_to_vec();
    if kind != meshctl_fakes::Kind::Note {
        let text = format!(
            "{} {}",
            if kind == meshctl_fakes::Kind::Heard {
                "passed on"
            } else {
                "answered"
            },
            described_from(&message)
        );
        meshctl_fakes::told(
            kind,
            wire("meshtastic.FromRadio", &bytes, packet_of_from(&message)),
            text,
        );
    }
    let framed = frame::encode(&bytes).expect("fits");
    writer.write_all(&framed).await
}

/// What goes to a client by the radio's clock, which the fake stamps by the
/// host's: when it heard a packet, when it last heard a node, and when its
/// own position and telemetry were taken. Not knowing the time, as the
/// firmware: no time it heard a packet, and 0 for the rest.
fn by_clock(reply: from_radio::PayloadVariant, clock: &Clock) -> from_radio::PayloadVariant {
    let at = |host: u32| {
        if host == 0 {
            0
        } else {
            clock.at(host).unwrap_or(0)
        }
    };
    match reply {
        from_radio::PayloadVariant::Packet(mut packet) => {
            packet.rx_time = packet
                .rx_time
                .and_then(|t| if t == 0 { Some(0) } else { clock.at(t) });
            if packet.from == me()
                && let Some(mesh_packet::PayloadVariant::Decoded(data)) =
                    &mut packet.payload_variant
            {
                if data.portnum == PortNum::TelemetryApp as i32
                    && let Ok(mut telemetry) = pb::Telemetry::decode(data.payload.as_slice())
                {
                    telemetry.time = at(telemetry.time);
                    data.payload = telemetry.encode_to_vec();
                } else if data.portnum == PortNum::PositionApp as i32
                    && let Ok(mut position) = pb::Position::decode(data.payload.as_slice())
                {
                    position.time = at(position.time);
                    data.payload = position.encode_to_vec();
                }
            }
            from_radio::PayloadVariant::Packet(packet)
        }
        from_radio::PayloadVariant::NodeInfo(mut info) => {
            info.last_heard = at(info.last_heard);
            if info.num == me()
                && let Some(position) = info.position.as_mut()
            {
                position.time = at(position.time);
            }
            from_radio::PayloadVariant::NodeInfo(info)
        }
        other => other,
    }
}

/// A message as protobuf's JSON has it, by its full name: its fields by
/// their JSON names, enums by name, `bytes` in base64.
fn proto_json(name: &str, bytes: &[u8]) -> Value {
    meshctl_proto::descriptors()
        .get_message_by_name(name)
        .and_then(|descriptor| DynamicMessage::decode(descriptor, bytes).ok())
        .and_then(|message| serde_json::to_value(&message).ok())
        .unwrap_or(Value::Null)
}

/// What a decoded packet carries, read as its port has it: its text, or
/// its message as protobuf's JSON; none for a port not read here.
fn payload_json(data: &pb::Data) -> Option<Value> {
    let name = match PortNum::try_from(data.portnum).ok()? {
        PortNum::TextMessageApp | PortNum::AlertApp => {
            return Some(Value::String(
                String::from_utf8_lossy(&data.payload).into_owned(),
            ));
        }
        PortNum::RoutingApp => "meshtastic.Routing",
        PortNum::PositionApp => "meshtastic.Position",
        PortNum::NodeinfoApp => "meshtastic.User",
        PortNum::TelemetryApp => "meshtastic.Telemetry",
        PortNum::AdminApp => "meshtastic.AdminMessage",
        PortNum::TracerouteApp => "meshtastic.RouteDiscovery",
        PortNum::WaypointApp => "meshtastic.Waypoint",
        PortNum::NeighborinfoApp => "meshtastic.NeighborInfo",
        _ => return None,
    };
    Some(proto_json(name, &data.payload))
}

/// What is said of a message on the wire: `message`, as protobuf's JSON;
/// `raw`, its bytes in hex; and, for a decoded packet, its `payload` read.
fn wire(name: &str, bytes: &[u8], packet: Option<&MeshPacket>) -> Value {
    let mut said = json!({"message": proto_json(name, bytes), "raw": meshctl_fakes::hex(bytes)});
    if let Some(mesh_packet::PayloadVariant::Decoded(data)) =
        packet.and_then(|p| p.payload_variant.as_ref())
        && let Some(payload) = payload_json(data)
    {
        said["payload"] = payload;
    }
    said
}

fn packet_of_from(message: &FromRadio) -> Option<&MeshPacket> {
    match &message.payload_variant {
        Some(from_radio::PayloadVariant::Packet(packet)) => Some(packet),
        _ => None,
    }
}

/// What a packet is, in a few words.
fn described_packet(packet: &MeshPacket) -> String {
    let port = match &packet.payload_variant {
        Some(mesh_packet::PayloadVariant::Decoded(data)) => PortNum::try_from(data.portnum)
            .map_or_else(|_| data.portnum.to_string(), |p| p.as_str_name().to_owned()),
        _ => "encrypted".into(),
    };
    format!(
        "packet {} !{:08x} -> !{:08x} {port}",
        packet.id, packet.from, packet.to
    )
}

/// What a client was sent, in a few words.
fn described_from(message: &FromRadio) -> String {
    match &message.payload_variant {
        Some(from_radio::PayloadVariant::Packet(packet)) => described_packet(packet),
        Some(from_radio::PayloadVariant::QueueStatus(status)) => format!(
            "QueueStatus res {} free {} for {}",
            status.res, status.free, status.mesh_packet_id
        ),
        Some(from_radio::PayloadVariant::ClientNotification(told)) => {
            format!("notification {:?}", told.message)
        }
        Some(other) => format!("{other:?}").chars().take(60).collect(),
        None => "nothing".into(),
    }
}

/// What a client sent, in a few words.
fn described_to(message: &ToRadio) -> String {
    match &message.payload_variant {
        Some(to_radio::PayloadVariant::Packet(packet)) => described_packet(packet),
        Some(to_radio::PayloadVariant::WantConfigId(nonce)) => format!("want_config {nonce}"),
        Some(to_radio::PayloadVariant::Heartbeat(_)) => "heartbeat".into(),
        Some(to_radio::PayloadVariant::Disconnect(_)) => "disconnect".into(),
        Some(to_radio::PayloadVariant::MqttClientProxyMessage(m)) => {
            format!("MQTT from its client, {}", m.topic)
        }
        Some(other) => format!("{other:?}").chars().take(60).collect(),
        None => "nothing".into(),
    }
}

/// Says a packet a client sent refused, and why.
fn refused(received: u64, packet: &MeshPacket, reason: &str, text: String) {
    meshctl_fakes::tell!(
        Refused,
        {"of": received, "packet_id": packet.id, "reason": reason},
        "{text}"
    );
}

/// As many packets as the firmware's queue to the air holds (MAX_TX_QUEUE):
/// always all free, as the pretend radio sends nothing.
const TX_QUEUE: u32 = 16;

/// How many of a client's packet ids the firmware remembers, to drop one
/// sent again (`wasSeenRecently`).
const SEEN: usize = 20;

/// What a client's link remembers of what it sent, as a PhoneAPI does of
/// its connection: gone with it.
#[derive(Default)]
struct Pace {
    /// Its latest packet ids.
    seen: VecDeque<u32>,
    /// When it last sent on each paced port.
    last: HashMap<i32, Instant>,
}

/// What a packet from a client is refused as, and how the firmware says so.
enum Refused {
    /// Dropped without a word: one already sent.
    Again,
    /// Too soon after the last on its port: a QueueStatus that says queued,
    /// then a RATE_LIMIT_EXCEEDED for it; a traceroute's with a
    /// notification too.
    TooSoon(Option<(String, pb::client_notification::NotificationType)>),
    /// A traceroute to everyone over more than one hop: a notification, and
    /// a QueueStatus that says queued.
    Broadcast,
}

impl Pace {
    /// Whether a packet goes on, as the firmware's PhoneAPI checks it before
    /// the mesh; if it does, it is remembered.
    fn check(&mut self, packet: &MeshPacket, port: i32, paces: Paces) -> Result<(), Refused> {
        if packet.id > 0 {
            if self.seen.contains(&packet.id) {
                return Err(Refused::Again);
            }
            self.seen.push_back(packet.id);
            if self.seen.len() > SEEN {
                self.seen.pop_front();
            }
        }
        let soon = |within: f64| {
            self.last
                .get(&port)
                .is_some_and(|at| at.elapsed() < Duration::from_secs_f64(within))
        };
        match PortNum::try_from(port) {
            Ok(PortNum::TracerouteApp) if soon(paces.traceroute) => {
                return Err(Refused::TooSoon(Some((
                    format!(
                        "TraceRoute can only be sent once every {} seconds",
                        paces.traceroute
                    ),
                    pb::client_notification::NotificationType::TracerouteRateLimited,
                ))));
            }
            Ok(PortNum::TracerouteApp) if packet.to == u32::MAX && packet.hop_limit > 0 => {
                return Err(Refused::Broadcast);
            }
            Ok(
                PortNum::PositionApp
                | PortNum::WaypointApp
                | PortNum::AlertApp
                | PortNum::TelemetryApp,
            ) if soon(paces.reports) => return Err(Refused::TooSoon(None)),
            Ok(PortNum::TextMessageApp) if soon(paces.text) => return Err(Refused::TooSoon(None)),
            _ => {}
        }
        if matches!(
            PortNum::try_from(port),
            Ok(PortNum::TracerouteApp
                | PortNum::PositionApp
                | PortNum::WaypointApp
                | PortNum::AlertApp
                | PortNum::TelemetryApp
                | PortNum::TextMessageApp)
        ) {
            self.last.insert(port, Instant::now());
        }
        Ok(())
    }
}

/// What the firmware tells a client of a packet it sent: queued, its
/// queue as it is.
fn queued(packet: &MeshPacket, free: u32) -> from_radio::PayloadVariant {
    queue_status(0, free, packet.id)
}

/// The firmware's QueueStatus: how a packet went, by its id (0 for none),
/// and the slots free in its queue to the air.
fn queue_status(res: i32, free: u32, id: u32) -> from_radio::PayloadVariant {
    from_radio::PayloadVariant::QueueStatus(pb::QueueStatus {
        res,
        free,
        maxlen: TX_QUEUE,
        mesh_packet_id: id,
    })
}

/// The firmware's ERRNO_UNKNOWN, what its QueueStatus says of a packet its
/// full queue to the air had no room for, dropped.
const QUEUE_FULL: i32 = 32;

/// A notification to the client about a packet it sent, as the firmware's
/// `sendNotification`: a warning, naming the packet.
fn warning(
    packet: &MeshPacket,
    message: &str,
    kind: pb::client_notification::NotificationType,
) -> from_radio::PayloadVariant {
    from_radio::PayloadVariant::ClientNotification(pb::ClientNotification {
        reply_id: Some(packet.id),
        time: meshctl_fakes::now(),
        level: pb::log_record::Level::Warning as i32,
        message: message.to_owned(),
        r#type: kind as i32,
        ..Default::default()
    })
}

/// The radio's own routing error for a packet a client sent, as the
/// firmware's `sendRoutingErrorResponse`: from itself, to itself.
fn refusal(packet: &MeshPacket, error: pb::routing::Error) -> MeshPacket {
    MeshPacket {
        from: me(),
        to: me(),
        channel: packet.channel,
        payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
            portnum: PortNum::RoutingApp as i32,
            payload: pb::Routing {
                variant: Some(pb::routing::Variant::ErrorReason(error as i32)),
                ..Default::default()
            }
            .encode_to_vec(),
            request_id: packet.id,
            ..Default::default()
        })),
        ..Default::default()
    }
}

pub async fn serve(
    stream: TcpStream,
    radio: Arc<Mutex<Radio>>,
    sender: broadcast::Sender<Event>,
) -> std::io::Result<()> {
    let mut events = sender.subscribe();
    // What it says, for its debug logs, when they are on.
    // From now on, which nothing is too old for.
    let Ok((_, mut said)) = meshctl_fakes::following(None) else {
        return Ok(());
    };
    let (mut reader, mut writer) = stream.into_split();
    let mut parser = FrameParser::new();
    let mut buf = [0u8; 1024];
    let mut pace = Pace::default();
    loop {
        let n = tokio::select! {
            n = reader.read(&mut buf) => n?,
            one = said.recv() => {
                // Its debug logs, as its serial console sends them: here
                // over TCP too, where a real radio's never does.
                // Its lock let go first: writing takes it again.
                let to_clients = crate::syslog::to_clients(&radio.lock().unwrap());
                if let Ok(one) = one
                    && to_clients
                {
                    let record = crate::syslog::record(&one);
                    write(&mut writer, &radio, from_radio::PayloadVariant::LogRecord(record), meshctl_fakes::Kind::Note).await?;
                }
                continue;
            }
            event = events.recv() => {
                match event {
                    Ok(Event::Heard(packet)) => {
                        // The radio's own answer to what was sent, its
                        // routing to itself; what else, heard.
                        let own = packet.from == me() && packet.to == me() && matches!(
                            &packet.payload_variant,
                            Some(mesh_packet::PayloadVariant::Decoded(data))
                                if data.portnum == PortNum::RoutingApp as i32
                        );
                        let kind = if own {
                            meshctl_fakes::Kind::Answered
                        } else {
                            meshctl_fakes::Kind::Heard
                        };
                        write(&mut writer, &radio, from_radio::PayloadVariant::Packet(packet), kind).await?;
                    }
                    Ok(Event::Drop) => return Ok(()),
                    Ok(Event::Room(free)) => {
                        meshctl_fakes::tell!(QueueFreed, {"free": free}, "queue has room: {free} free");
                        write(&mut writer, &radio, queue_status(0, free, 0), meshctl_fakes::Kind::Note).await?;
                    }
                    Ok(Event::Proxied(message)) => {
                        meshctl_fakes::say!("mqtt: handed to the client, for {}", message.topic);
                        write(
                            &mut writer,
                            &radio,
                            from_radio::PayloadVariant::MqttClientProxyMessage(message),
                            meshctl_fakes::Kind::Note,
                        )
                        .await?;
                    }
                    Err(_) => {}
                }
                continue;
            }
        };
        if n == 0 {
            return Ok(());
        }
        for payload in parser.feed(&buf[..n]) {
            let Ok(message) = ToRadio::decode(payload.as_slice()) else {
                meshctl_fakes::tell!(
                    Received,
                    {"message": null, "raw": meshctl_fakes::hex(&payload)},
                    "received what is not a ToRadio"
                );
                continue;
            };
            let to_packet = match &message.payload_variant {
                Some(to_radio::PayloadVariant::Packet(packet)) => Some(packet),
                _ => None,
            };
            let received = meshctl_fakes::told(
                meshctl_fakes::Kind::Received,
                wire("meshtastic.ToRadio", &payload, to_packet),
                format!("received {}", described_to(&message)),
            );
            let replies: Vec<from_radio::PayloadVariant> = match message.payload_variant {
                // From its broker, through this client: to its MQTT link,
                // which drops it unless it goes through its clients.
                Some(to_radio::PayloadVariant::MqttClientProxyMessage(message)) => {
                    let payload = match message.payload_variant {
                        Some(pb::mqtt_client_proxy_message::PayloadVariant::Data(data)) => data,
                        Some(pb::mqtt_client_proxy_message::PayloadVariant::Text(text)) => {
                            text.into_bytes()
                        }
                        None => continue,
                    };
                    let proxied = radio.lock().unwrap().proxied.clone();
                    if let Some(proxied) = proxied {
                        let _ = proxied.send((message.topic, payload));
                    }
                    continue;
                }
                Some(to_radio::PayloadVariant::WantConfigId(nonce)) => {
                    meshctl_fakes::tell!(
                        ConfigAsked,
                        {"nonce": nonce, "of": received},
                        "configuration asked for, nonce {nonce}"
                    );
                    let configuration = radio.lock().unwrap().configuration(nonce);
                    let parts = configuration.len();
                    for part in configuration {
                        write(&mut writer, &radio, part, meshctl_fakes::Kind::Note).await?;
                    }
                    meshctl_fakes::say!("configuration sent, {parts} parts, nonce {nonce}");
                    continue;
                }
                Some(to_radio::PayloadVariant::Packet(packet)) => {
                    let Some(mesh_packet::PayloadVariant::Decoded(data)) =
                        packet.payload_variant.clone()
                    else {
                        continue;
                    };
                    // Paced first, as the firmware's PhoneAPI does before the
                    // mesh; then, its duty cycle spent, what goes to the mesh
                    // is refused, as its Router does, with a notification that
                    // says how long, a QueueStatus with its error, and the
                    // error for it; what is for itself is not.
                    let paces = radio.lock().unwrap().metrics.paces;
                    let paced = pace.check(&packet, data.portnum, paces);
                    let (spent, free) = {
                        let radio = radio.lock().unwrap();
                        (radio.metrics.silent_minutes, radio.metrics.queue_free)
                    };
                    let free_now = free.unwrap_or(TX_QUEUE);
                    if let (Ok(()), Some(minutes)) = (&paced, spent.filter(|_| packet.to != me())) {
                        refused(
                            received,
                            &packet,
                            "duty_cycle",
                            format!("duty cycle spent: packet {} refused", packet.id),
                        );
                        send(
                            &mut writer,
                            &radio,
                            warning(
                                &packet,
                                &format!(
                                    "Duty cycle limit exceeded. You can send again in {minutes} mins"
                                ),
                                pb::client_notification::NotificationType::DutyCycleLimitExceeded,
                            ),
                        )
                        .await?;
                        send(
                            &mut writer,
                            &radio,
                            queue_status(
                                pb::routing::Error::DutyCycleLimit as i32,
                                free_now,
                                packet.id,
                            ),
                        )
                        .await?;
                        let _ = sender.send(Event::Heard(refusal(
                            &packet,
                            pb::routing::Error::DutyCycleLimit,
                        )));
                        continue;
                    }
                    // On a channel it does not have, or disabled: no key to
                    // send it with, so refused as its Router does, with a
                    // QueueStatus and a routing error, NO_CHANNEL.
                    if paced.is_ok()
                        && packet.to != me()
                        && !radio.lock().unwrap().has_channel(packet.channel)
                    {
                        refused(
                            received,
                            &packet,
                            "no_channel",
                            format!(
                                "packet {} on channel {}: no such channel",
                                packet.id, packet.channel
                            ),
                        );
                        send(
                            &mut writer,
                            &radio,
                            queue_status(pb::routing::Error::NoChannel as i32, free_now, packet.id),
                        )
                        .await?;
                        let _ = sender.send(Event::Heard(refusal(
                            &packet,
                            pb::routing::Error::NoChannel,
                        )));
                        continue;
                    }
                    // Its queue to the air held full: what goes to the mesh
                    // is dropped, as the firmware drops what it has no room
                    // for, its own retries for it stopped, and only its
                    // QueueStatus says so; no routing error.
                    if paced.is_ok() && packet.to != me() && free == Some(0) {
                        refused(
                            received,
                            &packet,
                            "queue_full",
                            format!("queue full: packet {} dropped", packet.id),
                        );
                        send(&mut writer, &radio, queue_status(QUEUE_FULL, 0, packet.id)).await?;
                        continue;
                    }
                    match paced {
                        Ok(()) => {
                            meshctl_fakes::tell!(
                                Accepted,
                                {"of": received, "packet_id": packet.id},
                                "packet {} taken",
                                packet.id
                            );
                            // A slot taken, while they are counted.
                            let free = match free {
                                Some(free) if packet.to != me() => {
                                    let left = free - 1;
                                    radio.lock().unwrap().metrics.queue_free = Some(left);
                                    left
                                }
                                _ => free_now,
                            };
                            // Taken, it is done though the client is gone,
                            // as the firmware does what it has: a CLI's
                            // reboot, sent as it closes, among them.
                            let _ = send(&mut writer, &radio, queued(&packet, free)).await;
                        }
                        Err(Refused::Again) => {
                            refused(
                                received,
                                &packet,
                                "duplicate",
                                format!("packet {} sent again: dropped", packet.id),
                            );
                            continue;
                        }
                        Err(Refused::Broadcast) => {
                            refused(
                                received,
                                &packet,
                                "traceroute_broadcast",
                                "traceroute to everyone: refused".into(),
                            );
                            send(
                                &mut writer,
                                &radio,
                                warning(
                                    &packet,
                                    "Multi-hop traceroute to broadcast address is not allowed",
                                    pb::client_notification::NotificationType::TracerouteBroadcastRejected,
                                ),
                            )
                            .await?;
                            send(&mut writer, &radio, queued(&packet, free_now)).await?;
                            continue;
                        }
                        Err(Refused::TooSoon(told)) => {
                            refused(
                                received,
                                &packet,
                                "rate_limit",
                                format!("port {} sent too soon: refused", data.portnum),
                            );
                            if let Some((message, kind)) = told {
                                send(&mut writer, &radio, warning(&packet, &message, kind)).await?;
                            }
                            send(&mut writer, &radio, queued(&packet, free_now)).await?;
                            let _ = sender.send(Event::Heard(refusal(
                                &packet,
                                pb::routing::Error::RateLimitExceeded,
                            )));
                            continue;
                        }
                    }
                    // A position to its own node: where it is, from the
                    // client, as the firmware takes a phone's.
                    if data.portnum == PortNum::PositionApp as i32 && packet.to == me() {
                        if let Ok(position) = pb::Position::decode(data.payload.as_slice()) {
                            meshctl_fakes::say!(
                                "{}",
                                radio.lock().unwrap().told_position(position)
                            );
                        }
                        continue;
                    }
                    if data.portnum != PortNum::AdminApp as i32 {
                        // A text to everyone, to its broker too, if told.
                        if data.portnum == PortNum::TextMessageApp as i32 {
                            radio.lock().unwrap().uplink(&packet);
                        }
                        meshctl_fakes::say!(
                            "packet to !{:08x} on port {}, not sent anywhere",
                            packet.to,
                            data.portnum
                        );
                        // The node asked answers, in its own time, to every
                        // client, as heard over the air.
                        let answer = radio.lock().unwrap().ask(&packet, &data);
                        if let Some((delay, reply)) = answer {
                            meshctl_fakes::say!(
                                "!{:08x} answers in {} ms",
                                reply.from,
                                delay.as_millis()
                            );
                            let sender = sender.clone();
                            tokio::spawn(async move {
                                tokio::time::sleep(delay).await;
                                let _ = sender.send(Event::Heard(reply));
                            });
                        }
                        continue;
                    }
                    let Ok(admin) = AdminMessage::decode(data.payload.as_slice()) else {
                        continue;
                    };
                    // To a node the radio does not see, or one not reached,
                    // over the air: nobody answers, and the radio gives up
                    // soon, as after its tries.
                    let answer = (packet.to != me())
                        .then(|| radio.lock().unwrap().node_admin(&packet, admin.clone()));
                    if matches!(answer, Some(None)) {
                        meshctl_fakes::say!("admin to !{:08x}: nobody answers", packet.to);
                        let gave_up = MeshPacket {
                            from: me(),
                            to: me(),
                            payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
                                portnum: PortNum::RoutingApp as i32,
                                payload: pb::Routing {
                                    variant: Some(pb::routing::Variant::ErrorReason(
                                        pb::routing::Error::MaxRetransmit as i32,
                                    )),
                                    ..Default::default()
                                }
                                .encode_to_vec(),
                                request_id: packet.id,
                                ..Default::default()
                            })),
                            ..Default::default()
                        };
                        let sender = sender.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            let _ = sender.send(Event::Heard(gave_up));
                        });
                        continue;
                    }
                    // To a node reached, over the air: it answers in its time.
                    if let Some(answer) = answer {
                        if let Some((delay, reply)) = answer {
                            let sender = sender.clone();
                            tokio::spawn(async move {
                                tokio::time::sleep(delay).await;
                                let _ = sender.send(Event::Heard(reply));
                            });
                        }
                        continue;
                    }
                    let answer = radio.lock().unwrap().admin(admin);
                    // What has its own answer gets it; what does not, but
                    // wants one, an acknowledgement, as the firmware's admin
                    // module gives.
                    let (portnum, payload) = match answer {
                        Some(answer) => (PortNum::AdminApp, answer.encode_to_vec()),
                        None if data.want_response => (
                            PortNum::RoutingApp,
                            pb::Routing {
                                variant: Some(pb::routing::Variant::ErrorReason(
                                    pb::routing::Error::None as i32,
                                )),
                                ..Default::default()
                            }
                            .encode_to_vec(),
                        ),
                        None => continue,
                    };
                    vec![from_radio::PayloadVariant::Packet(MeshPacket {
                        from: me(),
                        to: me(),
                        payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
                            portnum: portnum as i32,
                            payload,
                            request_id: packet.id,
                            ..Default::default()
                        })),
                        ..Default::default()
                    })]
                }
                _ => continue,
            };
            for reply in replies {
                send(&mut writer, &radio, reply).await?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(id: u32, to: u32, hop_limit: u32) -> MeshPacket {
        MeshPacket {
            id,
            to,
            hop_limit,
            ..Default::default()
        }
    }

    impl Pace {
        fn check_firmwares(&mut self, packet: &MeshPacket, port: i32) -> Result<(), Refused> {
            self.check(packet, port, Paces::default())
        }
    }

    #[test]
    fn a_packet_sent_again_is_dropped() {
        let mut pace = Pace::default();
        let port = PortNum::PrivateApp as i32;
        assert!(pace.check_firmwares(&packet(7, 1, 3), port).is_ok());
        assert!(matches!(
            pace.check_firmwares(&packet(7, 1, 3), port),
            Err(Refused::Again)
        ));
        // No id, nothing to tell apart.
        assert!(pace.check_firmwares(&packet(0, 1, 3), port).is_ok());
        assert!(pace.check_firmwares(&packet(0, 1, 3), port).is_ok());
    }

    #[test]
    fn each_port_is_paced_as_the_firmware_paces_it() {
        let mut pace = Pace::default();
        let text = PortNum::TextMessageApp as i32;
        assert!(pace.check_firmwares(&packet(1, 1, 3), text).is_ok());
        assert!(matches!(
            pace.check_firmwares(&packet(2, 1, 3), text),
            Err(Refused::TooSoon(None))
        ));
        let alert = PortNum::AlertApp as i32;
        assert!(pace.check_firmwares(&packet(3, 1, 3), alert).is_ok());
        assert!(matches!(
            pace.check_firmwares(&packet(4, 1, 3), alert),
            Err(Refused::TooSoon(None))
        ));
        let trace = PortNum::TracerouteApp as i32;
        assert!(pace.check_firmwares(&packet(5, 1, 3), trace).is_ok());
        assert!(matches!(
            pace.check_firmwares(&packet(6, 1, 3), trace),
            Err(Refused::TooSoon(Some(_)))
        ));
        // Another port, its own pace.
        assert!(
            pace.check_firmwares(&packet(8, 1, 3), PortNum::PositionApp as i32)
                .is_ok()
        );
    }

    #[test]
    fn a_traceroute_to_everyone_over_hops_is_refused() {
        let mut pace = Pace::default();
        let trace = PortNum::TracerouteApp as i32;
        assert!(matches!(
            pace.check_firmwares(&packet(1, u32::MAX, 3), trace),
            Err(Refused::Broadcast)
        ));
        // To its neighbours alone, it goes.
        assert!(pace.check_firmwares(&packet(2, u32::MAX, 0), trace).is_ok());
    }
}

#[cfg(test)]
mod clock {
    use super::*;
    use meshctl_fakes::now;

    fn heard(from: u32, rx_time: Option<u32>, port: PortNum, payload: Vec<u8>) -> MeshPacket {
        MeshPacket {
            from,
            rx_time,
            payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
                portnum: port as i32,
                payload,
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    fn packet_of(reply: from_radio::PayloadVariant) -> MeshPacket {
        match reply {
            from_radio::PayloadVariant::Packet(packet) => packet,
            other => panic!("not a packet: {other:?}"),
        }
    }

    #[test]
    fn what_it_heard_is_stamped_by_its_clock_or_not_at_all() {
        let host = now();
        let packet = heard(
            0x1234,
            Some(host),
            PortNum::TextMessageApp,
            b"hola".to_vec(),
        );
        let behind = Clock::new(Some(-3600), None);
        let sent = packet_of(by_clock(
            from_radio::PayloadVariant::Packet(packet.clone()),
            &behind,
        ));
        assert_eq!(sent.rx_time, Some(host - 3600));
        let none = Clock::new(None, None);
        let sent = packet_of(by_clock(from_radio::PayloadVariant::Packet(packet), &none));
        assert_eq!(sent.rx_time, None);
    }

    #[test]
    fn its_own_telemetry_is_by_its_clock_anothers_by_its_own() {
        let host = now();
        let payload = pb::Telemetry {
            time: host,
            variant: None,
        }
        .encode_to_vec();
        let behind = Clock::new(Some(-60), None);
        let time = |from| {
            let packet = heard(from, Some(host), PortNum::TelemetryApp, payload.clone());
            let sent = packet_of(by_clock(
                from_radio::PayloadVariant::Packet(packet),
                &behind,
            ));
            let Some(mesh_packet::PayloadVariant::Decoded(data)) = sent.payload_variant else {
                panic!("decoded");
            };
            pb::Telemetry::decode(data.payload.as_slice()).unwrap().time
        };
        assert_eq!(time(me()), host - 60);
        assert_eq!(time(0x1234), host);
    }

    #[test]
    fn a_node_last_heard_by_its_clock_never_heard_stays_so() {
        let host = now();
        let behind = Clock::new(Some(-60), None);
        let info = |last_heard| {
            let sent = by_clock(
                from_radio::PayloadVariant::NodeInfo(pb::NodeInfo {
                    num: 0x1234,
                    last_heard,
                    ..Default::default()
                }),
                &behind,
            );
            match sent {
                from_radio::PayloadVariant::NodeInfo(info) => info.last_heard,
                other => panic!("not a node: {other:?}"),
            }
        };
        assert_eq!(info(host), host - 60);
        assert_eq!(info(0), 0);
    }
}
