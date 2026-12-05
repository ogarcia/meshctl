// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The scenarios set up, and undone: each line a scenario, as its table
//! has it. What a scenario brings (its nodes, what they say, its waypoints)
//! is marked with its run, for undoing it to take that away, whatever the
//! radio has besides.

use crate::behaviour::{Answers, Origin, Peer, history, leg_snr};
use crate::nodes::number;
use crate::radio::{BROADCAST, Event, Radio, fresh_id, me};
use meshctl_fakes::{now, random};
use meshctl_proto::meshtastic::{self as pb, MeshPacket, PortNum, mesh_packet};
use prost::Message;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast;

static NEXT_ID: AtomicU32 = AtomicU32::new(0x5000_0000);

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
        Some("crowd") => {
            let Some(count) = words.next().and_then(|w| w.parse::<u32>().ok()) else {
                return format!("usage: crowd <nodes, up to {}>", crate::crowd::MOST);
            };
            let mut radio = lock();
            // In place of a crowd before; the nodes made stay.
            radio.nodes.retain(|peer| peer.origin != Origin::Crowd);
            // None named as a node it has, or itself: no node twice.
            let mut taken: std::collections::HashSet<String> = radio
                .nodes
                .iter()
                .filter_map(|peer| peer.info.user.as_ref().map(|u| u.long_name.clone()))
                .chain(radio.contacts.values().map(|u| u.long_name.clone()))
                .collect();
            taken.insert(radio.owner.long_name.clone());
            let crowd = crate::crowd::crowd(count, &taken);
            // Heard, all of them, but none answers what it is asked; let in
            // as its node list lets them, room made as the firmware makes it.
            let mut told = 0;
            for info in crowd {
                if !radio.make_room(false) {
                    break;
                }
                radio.nodes.push(Peer {
                    origin: Origin::Crowd,
                    answers: Answers::Never,
                    run: Some(run),
                    ..Peer::made(info)
                });
                told += 1;
            }
            let cap = radio.node_cap();
            let full = radio.kept_nodes() + 1 >= cap;
            drop(radio);
            let _ = events.send(Event::Drop);
            if full {
                format!(
                    "a crowd of {told}, its node list full at {cap} nodes, those heard longest ago out; dropped to have them read"
                )
            } else {
                format!("a crowd of {told}; dropped to have them read")
            }
        }
        // A node's telemetry: now, at random or as given, or over the last
        // so many hours, stable (the same each time) or at random.
        Some("telemetry")
            if line
                .split_whitespace()
                .nth(1)
                .is_some_and(|word| number(word) != Some(me())) =>
        {
            let usage = "usage: telemetry [<node> [<hours> [stable|random] | <key>=<value>…]]";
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
            // As given, now: only the kinds its values are of.
            if words.clone().next().is_some_and(|word| word.contains('=')) {
                let given: Vec<&str> = words.collect();
                let variants = match told_telemetry(&given) {
                    Ok(variants) => variants,
                    Err(wrong) => return format!("telemetry: {wrong}"),
                };
                let now = now();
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
                return format!("{name} tells its telemetry: {}", given.join(" "));
            }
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
        // The radio's own, with no node or its own id: only now, as the
        // firmware never tells its past.
        Some("telemetry") => {
            if words.nth(1).is_some() {
                return "telemetry: the radio tells only its telemetry now, no history nor values given".into();
            }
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
                    me()
                } else {
                    BROADCAST
                };
                let packet = MeshPacket {
                    from: me(),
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
        // The radio traces a node, as when a client asks it to: the answer,
        // there and back, given to its clients.
        Some("traceroute") => {
            let Some(to) = words.next().and_then(number) else {
                return "usage: traceroute <node>".into();
            };
            static ASKED: AtomicU32 = AtomicU32::new(0x6900_0000);
            let data = pb::Data {
                portnum: PortNum::TracerouteApp as i32,
                payload: pb::RouteDiscovery::default().encode_to_vec(),
                want_response: true,
                ..Default::default()
            };
            let asked = MeshPacket {
                from: me(),
                to,
                id: fresh_id(&ASKED),
                want_ack: true,
                payload_variant: Some(mesh_packet::PayloadVariant::Decoded(data.clone())),
                ..Default::default()
            };
            let mut radio = lock();
            if radio.peer(to).is_none() {
                return format!("trace: no node !{to:08x}");
            }
            let Some((delay, answer)) = radio.ask(&asked, &data) else {
                return format!("!{to:08x} traced, but it does not answer");
            };
            drop(radio);
            let events = events.clone();
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                let _ = events.send(Event::Heard(answer));
            });
            format!(
                "!{to:08x} traced; its answer in {:.1} s",
                delay.as_secs_f32()
            )
        }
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
            // Its way here: one relay at each hop, the nearest to it first,
            // those the radio hears none at not known; or as given.
            let route = if given.is_empty() {
                let mut way = radio.way_out(from, peer.info.hops_away.unwrap_or(0));
                way.reverse();
                way
            } else {
                given
            };
            drop(radio);
            let hops = u32::try_from(route.len()).unwrap_or(7).min(7);
            // Each hop's SNR as it heard the packet, the last the radio's.
            let snrs = (0..=route.len())
                .map(|at| leg_snr(route.get(at).copied(), -10.0 + random(200) as f32 / 10.0))
                .collect::<Vec<_>>();
            static NEXT_ID: AtomicU32 = AtomicU32::new(0x6800_0000);
            let packet = MeshPacket {
                from,
                to: me(),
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
            let way: Vec<String> = route
                .iter()
                .map(|n| match *n {
                    crate::behaviour::UNKNOWN_HOP => "a hop not known".into(),
                    n => format!("!{n:08x}"),
                })
                .collect();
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

/// Telemetry as given, `key=value` each: its device's (`battery`, 0 to 101,
/// `voltage`, `channel_utilization`, `air_util_tx`, `uptime`) and its
/// environment's (`temperature`, `humidity`, `pressure`), each kind only if
/// any of its values is given.
fn told_telemetry(given: &[&str]) -> Result<Vec<pb::telemetry::Variant>, String> {
    let mut device = pb::DeviceMetrics::default();
    let mut environment = pb::EnvironmentMetrics::default();
    let (mut has_device, mut has_environment) = (false, false);
    for word in given {
        let (key, value) = word
            .split_once('=')
            .ok_or_else(|| format!("{word}: key=value"))?;
        let number = || {
            value
                .parse::<f32>()
                .map_err(|_| format!("{key}: a number, not {value}"))
        };
        let whole = || {
            value
                .parse::<u32>()
                .map_err(|_| format!("{key}: a whole number, not {value}"))
        };
        match key {
            "battery" => {
                device.battery_level = Some(whole()?.min(101));
                has_device = true;
            }
            "voltage" => {
                device.voltage = Some(number()?);
                has_device = true;
            }
            "channel_utilization" => {
                device.channel_utilization = Some(number()?);
                has_device = true;
            }
            "air_util_tx" => {
                device.air_util_tx = Some(number()?);
                has_device = true;
            }
            "uptime" => {
                device.uptime_seconds = Some(whole()?);
                has_device = true;
            }
            "temperature" => {
                environment.temperature = Some(number()?);
                has_environment = true;
            }
            "humidity" => {
                environment.relative_humidity = Some(number()?);
                has_environment = true;
            }
            "pressure" => {
                environment.barometric_pressure = Some(number()?);
                has_environment = true;
            }
            other => {
                return Err(format!(
                    "{other}: battery, voltage, channel_utilization, air_util_tx, uptime, temperature, humidity or pressure"
                ));
            }
        }
    }
    let mut variants = Vec::new();
    if has_device {
        variants.push(pb::telemetry::Variant::DeviceMetrics(device));
    }
    if has_environment {
        variants.push(pb::telemetry::Variant::EnvironmentMetrics(environment));
    }
    Ok(variants)
}

#[cfg(test)]
mod given_telemetry {
    use super::*;

    #[test]
    fn telemetry_is_told_as_given_each_kind_only_if_given() {
        let device = told_telemetry(&["battery=42", "voltage=3.9"]).unwrap();
        assert!(matches!(
            device.as_slice(),
            [pb::telemetry::Variant::DeviceMetrics(m)]
                if m.battery_level == Some(42) && m.voltage == Some(3.9)
        ));
        let both = told_telemetry(&["temperature=21.5", "battery=150"]).unwrap();
        assert_eq!(both.len(), 2);
        assert!(
            matches!(&both[0], pb::telemetry::Variant::DeviceMetrics(m) if m.battery_level == Some(101))
        );
        assert!(told_telemetry(&["colour=blue"]).is_err());
        assert!(told_telemetry(&["battery=lots"]).is_err());
    }

    #[test]
    fn the_radio_tells_its_own_telemetry_by_its_id_too_but_only_now() {
        let shared = Arc::new(Mutex::new(Radio::new()));
        let (events, mut heard) = broadcast::channel(16);
        let own = format!("!{:08x}", me());
        let said = control(&format!("telemetry {own}"), &shared, &events, 1);
        assert_eq!(said, "its own telemetry and stats, told");
        assert!(matches!(heard.try_recv(), Ok(Event::Heard(p)) if p.from == me()));
        let refused = control(&format!("telemetry {own} 24h"), &shared, &events, 1);
        assert!(refused.contains("only its telemetry now"), "{refused}");
        assert!(control("telemetry !00000bad", &shared, &events, 1).contains("no node"));
    }
}
