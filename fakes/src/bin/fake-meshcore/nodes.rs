// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What the other nodes of its mesh do, as their kind has it: a room's
//! posts, a repeater's console, their status and what they hear.

use crate::radio::{Contact, Event, Radio, me};
use meshctl_fakes::{now, random};
use std::time::Duration;
use tokio::sync::broadcast;

/// A room's post, as the radio gives it: from the room, signed, with the
/// first four bytes of its author's key before its text, and the room's
/// clock when it was posted.
pub fn room_post(room: &Contact, author: [u8; 4], at: u32, text: &str) -> Vec<u8> {
    let snr = i8::try_from(20 + random(20)).unwrap_or(0);
    let mut frame = vec![0x10, snr.cast_unsigned(), 0, 0];
    frame.extend(&room.key[..6]);
    frame.extend([room.out_path_len, 2]);
    frame.extend(at.to_le_bytes());
    frame.extend(author);
    frame.extend(text.as_bytes());
    frame
}

/// The posts of a room the radio does not have yet, queued as the room
/// would send them to it, logged in, but not its own; and the newest kept
/// as had.
pub fn room_sync(radio: &mut Radio, key: &[u8; 32]) -> usize {
    let Some(room) = radio.contacts.iter().find(|c| c.key == *key).cloned() else {
        return 0;
    };
    let new: Vec<_> = room
        .ways
        .posts
        .iter()
        .filter(|(author, _, at)| *at > room.ways.synced && author[..] != me()[..4])
        .cloned()
        .collect();
    let mut synced = room.ways.synced;
    for (author, text, at) in &new {
        radio.queued.push_back(room_post(&room, *author, *at, text));
        synced = synced.max(*at);
    }
    if let Some(kept) = radio.keyed(key) {
        kept.ways.synced = synced;
    }
    new.len()
}

/// A command for the console of one of the radio's repeaters: answered, to
/// its admin only, after a moment, as a message of the console's kind.
pub fn console(radio: &mut Radio, data: &[u8], events: &broadcast::Sender<Event>) -> Vec<Vec<u8>> {
    let (Some(prefix), Some(text)) = (data.get(6..12), data.get(12..)) else {
        return vec![vec![0x01, 6]];
    };
    let Some(to) = radio
        .contacts
        .iter()
        .find(|c| &c.key[..6] == prefix)
        .cloned()
    else {
        return vec![vec![0x01, 2]];
    };
    let command = String::from_utf8_lossy(text).trim().to_owned();
    let admin = to.ways.answers && to.ways.login == Some(3);
    meshctl_fakes::say!(
        "console of {:?}: {command:?}, {}",
        to.name,
        if admin { "its admin" } else { "not its admin" }
    );
    let mut sent = vec![0x06, 0];
    sent.extend([0; 4]);
    sent.extend(4_000u32.to_le_bytes());
    if !admin {
        return vec![sent];
    }
    let mut words = command.split_whitespace();
    let answer = match (words.next(), words.next()) {
        (Some("ver"), _) => "v1.19.0-fake (Build: 3-Dec-2026)".to_owned(),
        (Some("clock"), None) => {
            let clock = radio.clock();
            format!(
                "{:02}:{:02} - fake clock UTC",
                clock / 3600 % 24,
                clock / 60 % 60
            )
        }
        (Some("get"), Some("name")) => to.name.clone(),
        (Some("get"), Some("radio")) => "869.618,62.5,8,8".to_owned(),
        (Some("get"), Some(other)) => format!("??: {other}"),
        (Some("set"), Some(_)) => "OK".to_owned(),
        (Some("neighbors"), _) => radio
            .contacts
            .iter()
            .filter(|c| c.kind == 2 && c.key != to.key)
            .map(|c| {
                format!(
                    "{:02X}{:02X}{:02X}{:02X}:120:28",
                    c.key[0], c.key[1], c.key[2], c.key[3]
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        (Some("advert"), _) => "OK - Advert sent".to_owned(),
        (Some("reboot"), _) => "OK - rebooting".to_owned(),
        (Some("password"), Some(new)) => format!("password now: {new}"),
        _ => "Unknown command".to_owned(),
    };
    let snr = i8::try_from(20 + random(20)).unwrap_or(0);
    let mut frame = vec![0x10, snr.cast_unsigned(), 0, 0];
    frame.extend(&to.key[..6]);
    frame.extend([to.out_path_len, 1]);
    frame.extend(now().to_le_bytes());
    frame.extend(answer.as_bytes());
    radio.queued.push_back(frame);
    let events = events.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(800 + random(800))).await;
        let _ = events.send(Event::Push(vec![0x83]));
    });
    vec![sent]
}

/// How a repeater or a room is doing, as the firmware's `RepeaterStats` or
/// `ServerStats` lay it out: figures that change a little each time.
pub fn node_status(node: &Contact, room: bool) -> Vec<u8> {
    let up = u32::try_from(random(400_000)).unwrap_or(0) + 86_400;
    let received = 20_000 + u32::try_from(random(5_000)).unwrap_or(0);
    let mut data = Vec::new();
    data.extend((3_900 + u16::try_from(random(300)).unwrap_or(0)).to_le_bytes());
    data.extend(u16::try_from(random(3)).unwrap_or(0).to_le_bytes());
    data.extend((-118i16 + i16::try_from(random(6)).unwrap_or(0)).to_le_bytes());
    data.extend((-80i16 - i16::try_from(random(30)).unwrap_or(0)).to_le_bytes());
    data.extend(received.to_le_bytes());
    data.extend((received / 2).to_le_bytes());
    data.extend((up / 90).to_le_bytes());
    data.extend(up.to_le_bytes());
    data.extend((received / 3).to_le_bytes());
    data.extend((received / 6).to_le_bytes());
    data.extend((received / 2).to_le_bytes());
    data.extend((received / 4).to_le_bytes());
    data.extend(0u16.to_le_bytes());
    data.extend((24i16 + i16::try_from(random(16)).unwrap_or(0)).to_le_bytes());
    data.extend(12u16.to_le_bytes());
    data.extend(u16::try_from(received / 10).unwrap_or(0).to_le_bytes());
    if room {
        data.extend(42u16.to_le_bytes());
        data.extend(97u16.to_le_bytes());
    } else {
        data.extend((up / 40).to_le_bytes());
        data.extend(u32::try_from(node.name.len()).unwrap_or(0).to_le_bytes());
    }
    data
}

/// What a node's sensors read, in Cayenne LPP: its voltage and temperature,
/// and to its admin a sensor's humidity and pressure as well.
pub fn node_telemetry(admin: bool) -> Vec<u8> {
    let volts = 395 + u16::try_from(random(20)).unwrap_or(0);
    let tenths = 180 + i16::try_from(random(60)).unwrap_or(0);
    let mut data = vec![1, 116];
    data.extend(volts.to_be_bytes());
    data.extend([1, 103]);
    data.extend(tenths.to_be_bytes());
    if admin {
        data.extend([2, 104, 130]);
        data.extend([2, 115]);
        data.extend(10_132u16.to_be_bytes());
    }
    data
}

/// What a companion tells the radio of its telemetry, asked, in Cayenne
/// LPP: as much as it shares, and as asked, its battery always first, where
/// it is if it shares it, its temperature if its sensors; nothing without
/// its battery.
pub fn companion_telemetry(node: &Contact, asked: u8) -> Option<Vec<u8>> {
    let shares = node.ways.shares & asked;
    if shares & 0x01 == 0 {
        return None;
    }
    let volts = 380 + u16::try_from(random(40)).unwrap_or(0);
    let mut data = vec![1, 116];
    data.extend(volts.to_be_bytes());
    if shares & 0x02 != 0 {
        // Ten-thousandths of a degree, and hundredths of a metre, three
        // bytes each.
        let three = |v: i32| v.to_be_bytes()[1..].to_vec();
        data.extend([1, 136]);
        data.extend(three(node.lat / 100));
        data.extend(three(node.lon / 100));
        data.extend(three(1_200));
    }
    if shares & 0x04 != 0 {
        let tenths = 190 + i16::try_from(random(40)).unwrap_or(0);
        data.extend([1, 103]);
        data.extend(tenths.to_be_bytes());
    }
    Some(data)
}

/// What a sensor kept over the last `seconds`: its clock, then its battery
/// and a sensor's temperature, each its lowest, highest and mean, wider
/// apart the longer back.
pub fn node_series(clock: u32, seconds: u32) -> Vec<u8> {
    let spread = u16::try_from((seconds / 3600).clamp(1, 168)).unwrap_or(1);
    let mut data = clock.to_le_bytes().to_vec();
    let volts = 400u16;
    data.extend([1, 116]);
    for value in [
        volts - spread.min(30),
        volts + spread.min(12),
        volts - spread.min(30) / 3,
    ] {
        data.extend(value.to_be_bytes());
    }
    let tenths = 160i16;
    let swing = i16::try_from(spread.min(120)).unwrap_or(0);
    data.extend([2, 103]);
    for value in [tenths - swing, tenths + swing, tenths + swing / 4] {
        data.extend(value.to_be_bytes());
    }
    data
}

/// How often a repeater or a sensor reads its sensors, and sends what moved
/// further than asked to the radio, if subscribed: firmware's
/// `SENSOR_READ_INTERVAL_SECS`.
pub const SENSOR_READ: Duration = Duration::from_secs(60);

/// The longest a subscription lasts: firmware's `TELEM_SUBSCRIBE_MAX_SECS`.
const SUBSCRIBE_MAX: u16 = 3600;

/// A subscription to a repeater's or a sensor's telemetry, as firmware 1.19
/// takes it: a tag, how long, a byte kept, and how many bytes of readings
/// watched follow, in LPP. Taken for an hour at most, and only with a region
/// to send it in, its first that is not the wildcard; answered with how
/// long, two bytes kept and the region's name, or with none at all.
pub fn subscribe(node: &mut Contact, asked: &[u8], clock: u32) -> Vec<u8> {
    let region = node
        .ways
        .regions
        .split(',')
        .map(str::trim)
        .find(|r| !r.is_empty() && *r != "*")
        .map(str::to_owned);
    let (Some(tag), Some(seconds), Some(&len)) = (
        asked.get(..4).and_then(|t| <[u8; 4]>::try_from(t).ok()),
        asked.get(4..6).map(|s| u16::from_le_bytes([s[0], s[1]])),
        asked.get(7),
    ) else {
        return vec![0; 4];
    };
    let watched = asked
        .get(8..8 + usize::from(len))
        .map(watched_of)
        .unwrap_or_default();
    let Some(region) = region.filter(|_| (3..=14).contains(&len) && !watched.is_empty()) else {
        meshctl_fakes::say!(
            "{:?} takes no subscription: no region, or nothing watched",
            node.name
        );
        return vec![0; 4];
    };
    let seconds = seconds.min(SUBSCRIBE_MAX);
    meshctl_fakes::say!(
        "{:?} sends its telemetry for {seconds} s, in {region}",
        node.name
    );
    node.ways.subscription = Some(crate::radio::Subscription {
        tag,
        until: clock + u32::from(seconds),
        watched,
        sent: None,
    });
    let mut said = seconds.to_le_bytes().to_vec();
    said.extend([0, 0]);
    said.extend(region.as_bytes());
    said
}

/// The readings watched, in LPP: each its channel, its type and how far, up
/// to one of a type not known.
fn watched_of(data: &[u8]) -> Vec<(u8, u8, f64)> {
    let mut watched = Vec::new();
    let mut at = 0;
    while let (Some(&channel), Some(&kind)) = (data.get(at), data.get(at + 1)) {
        // Its size and its divisor: a voltage, a temperature, a humidity, a
        // pressure.
        let (size, divisor) = match kind {
            116 => (2, 100.0),
            103 | 115 => (2, 10.0),
            104 => (1, 2.0),
            _ => break,
        };
        let Some(bytes) = data.get(at + 2..at + 2 + size) else {
            break;
        };
        let raw = bytes.iter().fold(0u32, |v, b| v << 8 | u32::from(*b));
        watched.push((channel, kind, f64::from(raw) / divisor));
        at += 2 + size;
    }
    watched
}

/// What a repeater's or a sensor's own sensors read now, by its clock: its
/// battery's voltage and its temperature, moving slowly up and down, each
/// node its own way.
fn sensed(clock: u32, node: &Contact) -> (f64, f64) {
    let shift = f64::from(node.key[0]) * 97.0;
    let t = f64::from(clock) + shift;
    let volts = 4.0 + 0.12 * (t / 900.0).sin();
    let degrees = 20.0 + 4.0 * (t / 1_500.0).sin();
    (volts, degrees)
}

/// What each subscribed repeater or sensor sends now, as it reads its
/// sensors: to the radio, if any reading watched moved further than asked
/// since it last sent, as the firmware compares; the first time, always.
/// Each, the packet as heard and the frame the radio gives its client:
/// the tag, its clock, and all its sensors read. Those run out are
/// forgotten.
pub fn sensed_pushes(radio: &mut Radio) -> Vec<(Vec<u8>, Vec<u8>)> {
    let clock = radio.clock();
    let mut pushes = Vec::new();
    for node in &mut radio.contacts {
        if node
            .ways
            .subscription
            .as_ref()
            .is_some_and(|s| clock > s.until)
        {
            node.ways.subscription = None;
        }
        let (volts, degrees) = sensed(clock, node);
        let Some(subscription) = node.ways.subscription.as_mut() else {
            continue;
        };
        if !node.ways.answers {
            continue;
        }
        let now: Vec<f64> = subscription
            .watched
            .iter()
            .map(|(channel, kind, _)| match (channel, kind) {
                (1, 116) => volts,
                (1, 103) => degrees,
                _ => 0.0,
            })
            .collect();
        let moved = subscription.sent.as_ref().is_none_or(|sent| {
            subscription
                .watched
                .iter()
                .zip(sent.iter().zip(&now))
                .any(|((_, _, far), (was, is))| (is - was).abs() > *far)
        });
        if !moved {
            continue;
        }
        subscription.sent = Some(now);
        let tag = subscription.tag;
        // Hundredths of a volt and tenths of a degree: well within range.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (hundredths, tenths) = (
            (volts * 100.0).round() as u16,
            (degrees * 10.0).round() as i16,
        );
        let mut lpp = vec![1, 116];
        lpp.extend(hundredths.to_be_bytes());
        lpp.extend([1, 103]);
        lpp.extend(tenths.to_be_bytes());
        let mut push = vec![0x8c, 0];
        push.extend(tag);
        push.extend(clock.to_le_bytes());
        push.extend(&lpp);
        let heard =
            crate::frames::heard_from(node, crate::frames::PAYLOAD_RESPONSE, &tag, 8 + lpp.len());
        pushes.push((heard, push));
    }
    pushes
}

/// Reads every repeater's and sensor's sensors, now and then, and sends
/// what moved to the radio's client, as subscribed: for as long as it runs.
pub async fn read_sensors(
    radio: std::sync::Arc<std::sync::Mutex<Radio>>,
    events: broadcast::Sender<Event>,
) {
    let mut every = tokio::time::interval(SENSOR_READ);
    every.tick().await;
    loop {
        every.tick().await;
        let pushes = sensed_pushes(&mut radio.lock().unwrap_or_else(|e| e.into_inner()));
        for (heard, push) in pushes {
            let _ = events.send(Event::Push(heard));
            let _ = events.send(Event::Push(push));
        }
    }
}

/// The nodes a repeater or a room hears straight: the radio's other
/// contacts but itself, each by the first four bytes of its key, the
/// strongest first.
pub fn node_neighbours(radio: &Radio, to: &Contact) -> Vec<u8> {
    let heard: Vec<&Contact> = radio
        .contacts
        .iter()
        .filter(|c| c.key != to.key && c.kind == 2)
        .collect();
    let count = u16::try_from(heard.len() + 1).unwrap_or(0);
    let mut data = Vec::new();
    data.extend(count.to_le_bytes());
    data.extend(count.to_le_bytes());
    for (i, contact) in heard.iter().enumerate() {
        data.extend(&contact.key[..4]);
        data.extend((u32::try_from(i).unwrap_or(0) * 900 + 30).to_le_bytes());
        data.push(i8::try_from(28 - 8 * i).unwrap_or(0).cast_unsigned());
    }
    // And the radio itself, as one it hears.
    data.extend(&me()[..4]);
    data.extend(120u32.to_le_bytes());
    data.push(18);
    data
}
