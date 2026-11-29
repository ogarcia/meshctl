// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The scenarios set up, and undone: each line a scenario, as its table
//! has it. What a scenario brings (its nodes, what they say, its waypoints)
//! is marked with its run, for undoing it to take that away, whatever the
//! radio has besides.

use crate::behaviour::{Answers, Origin, Peer, history};
use crate::nodes::{Given, number};
use crate::radio::{BROADCAST, Event, ME, Radio, fresh_id};
use crate::talk::{Said, say};
use meshctl_fakes::chats;
use meshctl_fakes::{now, random};
use meshctl_proto::meshtastic::{self as pb, MeshPacket, PortNum, mesh_packet};
use prost::Message;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast;

static NEXT_ID: AtomicU32 = AtomicU32::new(0x5000_0000);

/// A node a scenario brings, heard saying who it is: its number.
fn bring(
    radio: &mut Radio,
    events: &broadcast::Sender<Event>,
    run: u32,
    given: Given,
) -> Option<u32> {
    let id = crate::nodes::add(radio, &given, events).ok()?;
    let num = number(&id)?;
    if let Some(peer) = radio.peer_mut(num) {
        peer.run = Some(run);
    }
    Some(num)
}

fn given(long_name: &str, short_name: &str, hops: Option<u32>) -> Given {
    Given {
        long_name: Some(long_name.into()),
        short_name: Some(short_name.into()),
        hops_away: hops,
        ..Given::default()
    }
}

/// Something heard from a node, as it is far away.
fn heard(radio: &Radio, from: u32, channel: u32, port: PortNum, payload: Vec<u8>) -> MeshPacket {
    let peer = radio.peer(from);
    let hops = peer.and_then(|p| p.info.hops_away).unwrap_or(0).min(7);
    MeshPacket {
        from,
        to: BROADCAST,
        channel,
        id: fresh_id(&NEXT_ID),
        rx_time: Some(now()),
        rx_snr: peer.map_or(6.0, |p| p.info.snr),
        hop_limit: 7 - hops,
        hop_start: 7,
        payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
            portnum: port as i32,
            payload,
            ..Default::default()
        })),
        ..Default::default()
    }
}

/// Sets up the scenario a line says, as the run given; what it did.
pub fn control(
    line: &str,
    shared: &Arc<Mutex<Radio>>,
    events: &broadcast::Sender<Event>,
    run: u32,
) -> String {
    let mut words = line.split_whitespace();
    let slot = |word: Option<&str>| word.and_then(|w| w.parse::<u32>().ok()).filter(|s| *s < 8);
    let lock = || shared.lock().unwrap_or_else(|e| e.into_inner());
    match words.next() {
        Some("chat") => {
            let Some(slot) = slot(words.next()) else {
                return "usage: chat <slot>".into();
            };
            let chat = chats::channel(slot);
            let mut radio = lock();
            // As many ways as a message comes, each a node of its own.
            let voices = [
                (
                    Given {
                        snr: Some(9.5),
                        ..given("Directo al lado", "DIRE", Some(0))
                    },
                    "Hola, te oigo directo",
                ),
                (
                    given("Por aquí cerca", "CERC", Some(1)),
                    "Por aquí, a un salto",
                ),
                (
                    given("Llego justo", "JUST", Some(3)),
                    "Llego justo: tres saltos",
                ),
                (
                    given("De más lejos", "LEJO", Some(2)),
                    "Dos saltos, desde más lejos",
                ),
                (
                    Given {
                        via_mqtt: Some(true),
                        ..given("Desde internet", "MQTT", Some(0))
                    },
                    "Desde MQTT",
                ),
            ];
            let mut said: Vec<(u32, String, Option<u32>, bool)> = Vec::new();
            let mut first = None;
            for (who, text) in voices {
                let Some(num) = bring(&mut radio, events, run, who) else {
                    continue;
                };
                first.get_or_insert(num);
                said.push((num, text.into(), None, false));
            }
            // After a client wrote: an answer to its last text, and reactions.
            if let (Some(last), Some(first)) = (radio.last_text, first) {
                let second = said.get(1).map(|s| s.0);
                said.push((
                    first,
                    "Respondo a lo último que escribiste".into(),
                    Some(last),
                    false,
                ));
                said.push((first, "👍".into(), Some(last), true));
                if let Some(second) = second {
                    said.push((second, "❤️".into(), Some(last), true));
                }
            }
            let count = said.len();
            drop(radio);
            let (radio, events) = (Arc::clone(shared), events.clone());
            tokio::spawn(async move {
                for (from, text, reply_to, emoji) in said {
                    tokio::time::sleep(Duration::from_millis(1_500)).await;
                    let words = Said {
                        from,
                        text: &text,
                        reply_to,
                        emoji,
                        at: None,
                        run: Some(run),
                    };
                    // Undone meanwhile, its node is gone: nothing said.
                    let _ = say(
                        &mut radio.lock().unwrap_or_else(|e| e.into_inner()),
                        &events,
                        &chat,
                        &words,
                    );
                }
            });
            format!("{count} messages on slot {slot}, one every 1.5 s")
        }
        Some("past") => {
            let Some(slot) = slot(words.next()) else {
                return "usage: past <slot>".into();
            };
            let mut radio = lock();
            let Some(from) = bring(
                &mut radio,
                events,
                run,
                given("Voz del pasado", "PASA", Some(1)),
            ) else {
                return "no room for its node".into();
            };
            // Days ago, and the hour of that day, as it was heard then.
            let said = [
                (400, 9, "Hace más de un año"),
                (400, 18, "Aquel mismo día, por la tarde"),
                (20, 11, "Hace unas semanas"),
                (3, 8, "Hace unos días, por la mañana"),
                (3, 22, "Ese día, de noche"),
                (1, 13, "Ayer a mediodía"),
                (0, 0, "Hoy mismo"),
            ];
            let today = now() - now() % 86_400;
            let chat = chats::channel(slot);
            for (days, hour, text) in said {
                let at = if days == 0 {
                    now()
                } else {
                    today - days * 86_400 + hour * 3_600 + random(1_800) as u32
                };
                let words = Said {
                    from,
                    text,
                    reply_to: None,
                    emoji: false,
                    at: Some(at),
                    run: Some(run),
                };
                if let Err(refused) = say(&mut radio, events, &chat, &words) {
                    return format!("{refused:?}");
                }
            }
            format!("{} messages from the past on slot {slot}", said.len())
        }
        Some("dms") => {
            let nodes: [(&str, &str, &[&str]); 9] = [
                (
                    "Ana Coruña",
                    "ANA",
                    &["Hola, ¿me lees?", "Te oigo bien desde casa"],
                ),
                ("Bici de Bea", "BEA", &["Saliendo hacia el monte"]),
                (
                    "Repetidor Monte Xalo",
                    "XALO",
                    &["Batería al 80 %", "Todo en orden"],
                ),
                (
                    "Coche de Luis",
                    "LUIS",
                    &["En la autopista, llego en media hora"],
                ),
                ("Base Ferrol", "FERR", &["¿Alguien en la frecuencia?"]),
                (
                    "María",
                    "MAR",
                    &["Gracias por el aviso", "Nos vemos mañana", "👍"],
                ),
                ("Estación meteorológica", "METE", &["Mañana lluvia"]),
                (
                    "Un nodo con un nombre larguísimo para ver cómo se corta",
                    "LARG",
                    &["Probando nombres largos"],
                ),
                ("Pepe", "PEPE", &["¿Quedamos?"]),
            ];
            let mut radio = lock();
            let mut said = Vec::new();
            for (at, (name, short, texts)) in nodes.iter().enumerate() {
                let hops = Some(u32::try_from(at % 4).unwrap_or(0));
                let Some(num) = bring(&mut radio, events, run, given(name, short, hops)) else {
                    continue;
                };
                said.extend(texts.iter().map(|text| (num, (*text).to_owned())));
            }
            let count = said.len();
            drop(radio);
            let (radio, events) = (Arc::clone(shared), events.clone());
            tokio::spawn(async move {
                for (from, text) in said {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    let chat = chats::node(&format!("!{from:08x}"));
                    let words = Said {
                        from,
                        text: &text,
                        reply_to: None,
                        emoji: false,
                        at: None,
                        run: Some(run),
                    };
                    let _ = say(
                        &mut radio.lock().unwrap_or_else(|e| e.into_inner()),
                        &events,
                        &chat,
                        &words,
                    );
                }
            });
            format!("{count} direct messages from {} nodes", nodes.len())
        }
        Some("waypoints") => {
            let Some(slot) = slot(words.next()) else {
                return "usage: waypoints <slot>".into();
            };
            let mut radio = lock();
            let placed = |name: &str, short: &str, hops: u32, lat: f64, lon: f64| Given {
                lat: Some(lat),
                lon: Some(lon),
                ..given(name, short, Some(hops))
            };
            let Some(sharer) = bring(
                &mut radio,
                events,
                run,
                placed("Organizadora", "ORGA", 1, 40.4180, -3.7060),
            ) else {
                return "no room for its nodes".into();
            };
            let keeper = Given {
                role: Some("ROUTER".into()),
                unmessagable: Some(true),
                ..placed("Caseta del repetidor", "CASE", 2, 40.4330, -3.7120)
            };
            let Some(keeper) = bring(&mut radio, events, run, keeper) else {
                return "no room for its nodes".into();
            };
            let shared = [
                (
                    sharer,
                    pb::Waypoint {
                        id: 0x0000_cafe,
                        latitude_i: Some(404_200_000),
                        longitude_i: Some(-37_080_000),
                        name: "Punto de encuentro".into(),
                        description: "Junto a la fuente, a las diez".into(),
                        icon: 0x1F91D,
                        geofence_radius: 250,
                        notify_on_enter: true,
                        ..Default::default()
                    },
                ),
                (
                    keeper,
                    pb::Waypoint {
                        id: 0x0000_0de5,
                        latitude_i: Some(404_330_000),
                        longitude_i: Some(-37_120_000),
                        name: "Caseta del repetidor".into(),
                        description: "Llave en el bar de abajo".into(),
                        icon: 0x1F4E1,
                        locked_to: keeper,
                        bounding_box: Some(pb::BoundingBox {
                            longitude_west_i: -37_160_000,
                            latitude_south_i: 404_300_000,
                            longitude_east_i: -37_080_000,
                            latitude_north_i: 404_360_000,
                        }),
                        notify_on_exit: true,
                        ..Default::default()
                    },
                ),
                (
                    sharer,
                    pb::Waypoint {
                        id: 0x0000_beef,
                        latitude_i: Some(404_150_000),
                        longitude_i: Some(-37_000_000),
                        expire: now() + 3_600,
                        name: "Mercadillo".into(),
                        description: "Solo esta mañana".into(),
                        icon: 0x1F6D2,
                        ..Default::default()
                    },
                ),
            ];
            for (from, waypoint) in &shared {
                let packet = heard(
                    &radio,
                    *from,
                    slot,
                    PortNum::WaypointApp,
                    waypoint.encode_to_vec(),
                );
                let _ = events.send(Event::Heard(packet));
                radio.waypoints.push((run, *from, slot, waypoint.clone()));
            }
            format!("{} waypoints on slot {slot}", shared.len())
        }
        Some("history") => {
            let Some(hours) = words.next().and_then(|w| w.parse::<u32>().ok()) else {
                return "usage: history <hours>".into();
            };
            let mut radio = lock();
            let station = Given {
                role: Some("SENSOR".into()),
                hw_model: Some("RAK4631".into()),
                lat: Some(40.4500),
                lon: Some(-3.6900),
                alt: Some(720),
                ..given("Estación del monte", "ESTA", Some(1))
            };
            let Some(from) = bring(&mut radio, events, run, station) else {
                return "no room for its node".into();
            };
            drop(radio);
            let packets = history(from, hours, false);
            let count = packets.len();
            // A few at a time, as clients keep only so many events behind.
            let events = events.clone();
            tokio::spawn(async move {
                for packet in packets {
                    let _ = events.send(Event::Heard(packet));
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            });
            format!("{count} packets of the station's last {hours} hours, on their way")
        }
        Some("storeforward") => {
            use pb::store_and_forward::{Heartbeat, RequestResponse, Statistics, Variant};
            let mut radio = lock();
            let router = Given {
                role: Some("ROUTER".into()),
                unmessagable: Some(true),
                answers: Some("never".into()),
                ..given("Buzón del monte", "BUZO", Some(2))
            };
            let Some(from) = bring(&mut radio, events, run, router) else {
                return "no room for its node".into();
            };
            let said = [
                (
                    RequestResponse::RouterHeartbeat,
                    Variant::Heartbeat(Heartbeat {
                        period: 900,
                        secondary: 0,
                    }),
                ),
                (
                    RequestResponse::RouterStats,
                    Variant::Stats(Statistics {
                        messages_total: 1_200 + random(800) as u32,
                        messages_saved: 300 + random(200) as u32,
                        messages_max: 800,
                        up_time: 3_600 + random(86_400) as u32,
                        requests: 40 + random(40) as u32,
                        requests_history: 10 + random(20) as u32,
                        heartbeat: true,
                        return_max: 25,
                        return_window: 240,
                    }),
                ),
            ];
            for (rr, variant) in said {
                let payload = pb::StoreAndForward {
                    rr: rr as i32,
                    variant: Some(variant),
                    ..Default::default()
                };
                let packet = heard(
                    &radio,
                    from,
                    0,
                    PortNum::StoreForwardApp,
                    payload.encode_to_vec(),
                );
                let _ = events.send(Event::Heard(packet));
            }
            "a Store & Forward router beats, and tells its statistics".into()
        }
        Some("crowd") => {
            let Some(count) = words.next().and_then(|w| w.parse::<u32>().ok()) else {
                return format!("usage: crowd <nodes, up to {}>", crate::crowd::MOST);
            };
            let mut radio = lock();
            // In place of a crowd before; the nodes made stay.
            radio.nodes.retain(|peer| peer.origin != Origin::Crowd);
            let crowd = crate::crowd::crowd(count);
            let told = crowd.len();
            // Heard, all of them, but none answers what it is asked.
            radio.nodes.extend(crowd.into_iter().map(|info| Peer {
                origin: Origin::Crowd,
                answers: Answers::Never,
                run: Some(run),
                ..Peer::made(info)
            }));
            drop(radio);
            let _ = events.send(Event::Drop);
            format!("a crowd of {told}; dropped to have them read")
        }
        // A node's telemetry: now, or over the last so many hours, stable
        // (the same each time) or at random.
        Some("telemetry") if line.split_whitespace().nth(1).is_some() => {
            let usage = "usage: telemetry [<node> [<hours> [stable|random]]]";
            let Some(from) = words.next().and_then(number) else {
                return usage.into();
            };
            let radio = lock();
            let Some(peer) = radio.peer(from) else {
                return format!("telemetry: no node !{from:08x}");
            };
            let name = peer
                .info
                .user
                .as_ref()
                .map_or_else(|| format!("!{from:08x}"), |u| u.long_name.clone());
            let Some(span) = words.next() else {
                let now = now();
                let variants = [
                    pb::telemetry::Variant::DeviceMetrics(pb::DeviceMetrics {
                        battery_level: Some(60 + random(40) as u32),
                        voltage: Some(3.7 + random(50) as f32 / 100.0),
                        channel_utilization: Some(random(150) as f32 / 10.0),
                        air_util_tx: Some(random(30) as f32 / 10.0),
                        uptime_seconds: Some(3_600 + random(86_400) as u32),
                    }),
                    pb::telemetry::Variant::EnvironmentMetrics(pb::EnvironmentMetrics {
                        temperature: Some(15.0 + random(100) as f32 / 10.0),
                        relative_humidity: Some(40.0 + random(400) as f32 / 10.0),
                        barometric_pressure: Some(1_000.0 + random(300) as f32 / 10.0),
                        ..Default::default()
                    }),
                ];
                for variant in variants {
                    let payload = pb::Telemetry {
                        time: now,
                        variant: Some(variant),
                    };
                    let packet = heard(
                        &radio,
                        from,
                        0,
                        PortNum::TelemetryApp,
                        payload.encode_to_vec(),
                    );
                    let _ = events.send(Event::Heard(packet));
                }
                return format!("{name} tells its telemetry");
            };
            let Ok(span) = meshctl_fakes::stories::duration(span) else {
                return format!("telemetry: {span}, how far back, as 24h or 3d");
            };
            let hours = u32::try_from(span.as_secs() / 3600)
                .unwrap_or(8760)
                .clamp(1, 8760);
            let stable = match words.next() {
                None | Some("stable") => true,
                Some("random") => false,
                Some(_) => return usage.into(),
            };
            drop(radio);
            let packets = history(from, hours, stable);
            let count = packets.len();
            // A few at a time, as clients keep only so many events behind.
            let events = events.clone();
            tokio::spawn(async move {
                for packet in packets {
                    let _ = events.send(Event::Heard(packet));
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            });
            format!(
                "{count} packets of {name}'s last {hours} hours, {}, on their way",
                if stable { "stable" } else { "at random" }
            )
        }
        // A node tells where it is: where it was, or where it is now said
        // to be, which it keeps.
        Some("position") => {
            let usage = "usage: position <node> [<lat> <lon> [<alt>]]";
            let Some(from) = words.next().and_then(number) else {
                return usage.into();
            };
            let numbers: Option<Vec<f64>> = words.map(|w| w.parse().ok()).collect();
            let mut radio = lock();
            let Some(peer) = radio.peer_mut(from) else {
                return format!("position: no node !{from:08x}");
            };
            #[allow(clippy::cast_possible_truncation)]
            let degrees = |d: f64| (d * 1e7).round() as i32;
            match numbers.as_deref() {
                Some([]) => {}
                Some([lat, lon, rest @ ..])
                    if rest.len() <= 1
                        && (-90.0..=90.0).contains(lat)
                        && (-180.0..=180.0).contains(lon) =>
                {
                    #[allow(clippy::cast_possible_truncation)]
                    let altitude = rest.first().map(|alt| alt.round() as i32);
                    peer.info.position = Some(pb::Position {
                        latitude_i: Some(degrees(*lat)),
                        longitude_i: Some(degrees(*lon)),
                        altitude,
                        location_source: pb::position::LocSource::LocManual as i32,
                        precision_bits: 32,
                        ..Default::default()
                    });
                }
                _ => return usage.into(),
            }
            let name = peer
                .info
                .user
                .as_ref()
                .map_or_else(|| format!("!{from:08x}"), |u| u.long_name.clone());
            let Some(mut position) = peer.info.position else {
                return format!("{name} knows not where it is: give it a place");
            };
            position.time = now();
            let packet = heard(
                &radio,
                from,
                0,
                PortNum::PositionApp,
                position.encode_to_vec(),
            );
            let _ = events.send(Event::Heard(packet));
            format!("{name} tells where it is")
        }
        // A node shares a waypoint on a channel: its options first (icon=,
        // radius= in metres, expire= as 1h, locked, notify=enter|exit|both,
        // box=south,west,north,east), then its name, and, after a |, its
        // description. Undone, deleted for everyone by whoever shared it.
        Some("waypoint") => {
            let usage =
                "usage: waypoint <slot> <node> <lat> <lon> [options] <name> [| <description>]";
            let Some(slot) = slot(words.next()) else {
                return usage.into();
            };
            let Some(from) = words.next().and_then(number) else {
                return usage.into();
            };
            let place: Option<Vec<f64>> = words.by_ref().take(2).map(|w| w.parse().ok()).collect();
            let Some([lat, lon]) = place
                .as_deref()
                .map(|p| [p.first().copied(), p.get(1).copied()])
            else {
                return usage.into();
            };
            let (Some(lat), Some(lon)) = (lat, lon) else {
                return usage.into();
            };
            #[allow(clippy::cast_possible_truncation)]
            let degrees = |d: f64| (d * 1e7).round() as i32;
            let mut waypoint = pb::Waypoint {
                id: u32::try_from(random(u64::from(u32::MAX)))
                    .unwrap_or(1)
                    .max(1),
                latitude_i: Some(degrees(lat)),
                longitude_i: Some(degrees(lon)),
                ..Default::default()
            };
            let mut rest: Vec<&str> = words.collect();
            while let Some(option) = rest.first().copied() {
                match option.split_once('=') {
                    Some(("icon", icon)) => {
                        waypoint.icon = icon.chars().next().map_or(0, u32::from)
                    }
                    Some(("radius", radius)) => match radius.parse() {
                        Ok(radius) => waypoint.geofence_radius = radius,
                        Err(_) => return format!("waypoint: radius={radius}, in metres"),
                    },
                    Some(("expire", span)) => match meshctl_fakes::stories::duration(span) {
                        Ok(span) => {
                            waypoint.expire =
                                now() + u32::try_from(span.as_secs()).unwrap_or(u32::MAX / 2);
                        }
                        Err(wrong) => return format!("waypoint: expire={wrong}"),
                    },
                    Some(("notify", when)) => {
                        waypoint.notify_on_enter = matches!(when, "enter" | "both");
                        waypoint.notify_on_exit = matches!(when, "exit" | "both");
                    }
                    Some(("box", corners)) => {
                        let corners: Option<Vec<f64>> =
                            corners.split(',').map(|c| c.parse().ok()).collect();
                        let Some([south, west, north, east]) = corners
                            .as_deref()
                            .and_then(|c| <[f64; 4]>::try_from(c).ok())
                        else {
                            return "waypoint: box=south,west,north,east".into();
                        };
                        waypoint.bounding_box = Some(pb::BoundingBox {
                            longitude_west_i: degrees(west),
                            latitude_south_i: degrees(south),
                            longitude_east_i: degrees(east),
                            latitude_north_i: degrees(north),
                        });
                    }
                    None if option == "locked" => waypoint.locked_to = from,
                    _ => break,
                }
                rest.remove(0);
            }
            let text = rest.join(" ");
            let (name, description) = text.split_once('|').unwrap_or((&text, ""));
            waypoint.name = name.trim().to_owned();
            waypoint.description = description.trim().to_owned();
            if waypoint.name.is_empty() {
                return usage.into();
            }
            let mut radio = lock();
            if radio.peer(from).is_none() {
                return format!("waypoint: no node !{from:08x}");
            }
            let packet = heard(
                &radio,
                from,
                slot,
                PortNum::WaypointApp,
                waypoint.encode_to_vec(),
            );
            let _ = events.send(Event::Heard(packet));
            let said = format!("waypoint {} shared on slot {slot}", waypoint.name);
            radio.waypoints.push((run, from, slot, waypoint));
            said
        }
        // A Store & Forward router's heartbeat, and its statistics if asked.
        Some("heartbeat") => {
            use pb::store_and_forward::{Heartbeat, RequestResponse, Statistics, Variant};
            let Some(from) = words.next().and_then(number) else {
                return "usage: heartbeat <node> [stats]".into();
            };
            let stats = words.next() == Some("stats");
            let radio = lock();
            if radio.peer(from).is_none() {
                return format!("heartbeat: no node !{from:08x}");
            }
            let mut said = vec![(
                RequestResponse::RouterHeartbeat,
                Variant::Heartbeat(Heartbeat {
                    period: 900,
                    secondary: 0,
                }),
            )];
            if stats {
                said.push((
                    RequestResponse::RouterStats,
                    Variant::Stats(Statistics {
                        messages_total: 1_200 + random(800) as u32,
                        messages_saved: 300 + random(200) as u32,
                        messages_max: 800,
                        up_time: 3_600 + random(86_400) as u32,
                        requests: 40 + random(40) as u32,
                        requests_history: 10 + random(20) as u32,
                        heartbeat: true,
                        return_max: 25,
                        return_window: 240,
                    }),
                ));
            }
            for (rr, variant) in said {
                let payload = pb::StoreAndForward {
                    rr: rr as i32,
                    variant: Some(variant),
                    ..Default::default()
                };
                let packet = heard(
                    &radio,
                    from,
                    0,
                    PortNum::StoreForwardApp,
                    payload.encode_to_vec(),
                );
                let _ = events.send(Event::Heard(packet));
            }
            if stats {
                "a heartbeat, and its statistics".into()
            } else {
                "a heartbeat".into()
            }
        }
        Some("telemetry") => {
            // As the firmware tells its client now and then: its device
            // telemetry, sent to the mesh too, and how it hears it.
            // As it goes, as its state has it.
            let now = now();
            let metrics = lock().metrics;
            let uptime = meshctl_fakes::uptime();
            let variants = [
                pb::telemetry::Variant::DeviceMetrics(metrics.device(uptime)),
                pb::telemetry::Variant::LocalStats(pb::LocalStats {
                    uptime_seconds: uptime,
                    channel_utilization: metrics.channel,
                    air_util_tx: metrics.air,
                    num_packets_tx: 100 + random(900) as u32,
                    num_packets_rx: 1_000 + random(9_000) as u32,
                    num_packets_rx_bad: random(50) as u32,
                    num_online_nodes: 5 + random(30) as u32,
                    num_total_nodes: 40 + random(60) as u32,
                    noise_floor: -110 + random(15) as i32,
                    ..Default::default()
                }),
            ];
            for variant in variants {
                let to = if matches!(variant, pb::telemetry::Variant::LocalStats(_)) {
                    ME
                } else {
                    BROADCAST
                };
                let packet = MeshPacket {
                    from: ME,
                    to,
                    id: fresh_id(&NEXT_ID),
                    rx_time: Some(now),
                    payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
                        portnum: PortNum::TelemetryApp as i32,
                        payload: pb::Telemetry {
                            time: now,
                            variant: Some(variant),
                        }
                        .encode_to_vec(),
                        ..Default::default()
                    })),
                    ..Default::default()
                };
                let _ = events.send(Event::Heard(packet));
            }
            "its own telemetry and stats, told".into()
        }
        // A node traces its way to the radio: the traceroute heard, as it
        // came, through the nodes given or the nearer ones. The radio's
        // clients hear it.
        Some("trace") => {
            let Some(from) = words.next().and_then(number) else {
                return "usage: trace <node> [<nodes on the way>]".into();
            };
            let given: Option<Vec<u32>> = words.map(number).collect();
            let Some(given) = given else {
                return "trace: the nodes on the way, by their ids".into();
            };
            let radio = lock();
            let Some(peer) = radio.peer(from) else {
                return format!("trace: no node !{from:08x}");
            };
            let name = peer
                .info
                .user
                .as_ref()
                .map_or_else(|| format!("!{from:08x}"), |u| u.long_name.clone());
            let route = if given.is_empty() {
                let hops = peer.info.hops_away.unwrap_or(0);
                let mut nearer: Vec<&Peer> = radio
                    .nodes
                    .iter()
                    .filter(|other| {
                        other.num() != from && other.info.hops_away.is_some_and(|h| h < hops)
                    })
                    .collect();
                nearer.sort_by_key(|other| std::cmp::Reverse(other.info.hops_away));
                nearer
                    .iter()
                    .take(hops as usize)
                    .map(|other| other.num())
                    .collect()
            } else {
                given
            };
            drop(radio);
            let hops = u32::try_from(route.len()).unwrap_or(7).min(7);
            // Each leg's SNR in quarters of a dB, the last the radio's.
            let snrs = (0..=hops)
                .map(|_| -40 + random(80) as i32)
                .collect::<Vec<_>>();
            static NEXT_ID: AtomicU32 = AtomicU32::new(0x6800_0000);
            let packet = MeshPacket {
                from,
                to: ME,
                id: fresh_id(&NEXT_ID),
                rx_time: Some(now()),
                rx_snr: snrs.last().map_or(0.0, |s| *s as f32 / 4.0),
                hop_start: 7,
                hop_limit: 7 - hops,
                payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
                    portnum: PortNum::TracerouteApp as i32,
                    payload: pb::RouteDiscovery {
                        route: route.clone(),
                        snr_towards: snrs,
                        ..Default::default()
                    }
                    .encode_to_vec(),
                    want_response: true,
                    ..Default::default()
                })),
                ..Default::default()
            };
            let _ = events.send(Event::Heard(packet));
            let way: Vec<String> = route.iter().map(|n| format!("!{n:08x}")).collect();
            if way.is_empty() {
                format!("{name} traces the radio, straight")
            } else {
                format!("{name} traces the radio, through {}", way.join(", "))
            }
        }
        Some("drop") => {
            let _ = events.send(Event::Drop);
            "dropped".into()
        }
        _ => meshctl_fakes::scenarios::usage(crate::scenarios::SCENARIOS),
    }
}

/// Undoes what a scenario's run brought, as far as it is still there: its
/// waypoints, deleted for everyone by whoever shared them; what its nodes
/// said, from the radio's conversations; its nodes. What it did, in words.
pub fn undo(radio: &Arc<Mutex<Radio>>, events: &broadcast::Sender<Event>, run: u32) -> String {
    let mut radio = radio.lock().unwrap_or_else(|e| e.into_inner());
    let waypoints: Vec<_> = radio
        .waypoints
        .iter()
        .filter(|w| w.0 == run)
        .cloned()
        .collect();
    radio.waypoints.retain(|w| w.0 != run);
    for (_, from, slot, waypoint) in &waypoints {
        let gone = pb::Waypoint {
            id: waypoint.id,
            expire: 1,
            locked_to: waypoint.locked_to,
            ..Default::default()
        };
        let packet = heard(
            &radio,
            *from,
            *slot,
            PortNum::WaypointApp,
            gone.encode_to_vec(),
        );
        let _ = events.send(Event::Heard(packet));
    }
    let said = radio.chats.forget_run(run);
    let before = radio.nodes.len();
    radio.nodes.retain(|peer| peer.run != Some(run));
    let nodes = before - radio.nodes.len();
    if waypoints.is_empty() && said == 0 && nodes == 0 {
        return "nothing of it left to undo".into();
    }
    format!(
        "{nodes} nodes forgotten, {said} messages taken from the conversations, {} waypoints deleted",
        waypoints.len()
    )
}
