// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The scenarios set up, and undone: each line a scenario, as its table
//! has it. What a scenario brings (its contacts, what is said) is marked
//! with its run, for undoing it to take that away.

use crate::frames::{contact, flooded, rx_log};
use crate::radio::{Contact, Event, MAX_CONTACTS, Radio, Ways, key};
use meshctl_core::meshcore::raw;
use meshctl_fakes::{now, random};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast;

/// The seconds received on a channel made busier, so far.
pub fn busy_secs(radio: &mut Radio) -> u32 {
    let at = now();
    let (percent, since, banked) = radio.busy;
    let banked = banked + (at - since) * percent / 100;
    radio.busy = (percent, at, banked);
    banked
}

/// A node not known before heard advertising, as the firmware takes one:
/// left out if its kind is not added by itself, or it is further than the
/// hops allowed, and only told of; added if there is room, or in place of
/// the contact changed longest ago if the radio may overwrite one; and if
/// not, told of, and the radio full. What happened, in words.
fn advertised(
    radio: &mut Radio,
    new: Contact,
    hops: u8,
    events: &broadcast::Sender<Event>,
) -> String {
    let name = new.name.clone();
    // Its kind's bit, as the auto-add settings have them.
    let bit = 1u8 << new.kind.min(4);
    let (config, most_hops) = radio.autoadd;
    let taken = !radio.manual_add || config & bit != 0;
    if !taken {
        let _ = events.send(Event::Push(contact(0x8a, &new)));
        return format!("{name} advertises, not added: its kind is not added by itself");
    }
    if most_hops > 0 && hops >= most_hops {
        let _ = events.send(Event::Push(contact(0x8a, &new)));
        return format!("{name} advertises, not added: {hops} hops away");
    }
    let mut told = format!("{name} advertises, added");
    if radio.contacts.len() >= usize::from(MAX_CONTACTS) {
        // The one changed longest ago goes, never a favourite.
        let oldest = radio
            .contacts
            .iter()
            .enumerate()
            .filter(|(_, c)| c.flags & 1 == 0)
            .min_by_key(|(_, c)| c.last_modified)
            .map(|(i, _)| i);
        match oldest {
            Some(i) if config & 0x01 != 0 => {
                let gone = radio.contacts.remove(i);
                let mut deleted = vec![0x8f];
                deleted.extend(gone.key);
                let _ = events.send(Event::Push(deleted));
                told = format!("{name} advertises, added in place of {}", gone.name);
            }
            _ => {
                let _ = events.send(Event::Push(contact(0x8a, &new)));
                let _ = events.send(Event::Push(vec![0x90]));
                return format!("{name} advertises, not added: the radio is full");
            }
        }
    }
    let mut advert = vec![0x80];
    advert.extend(new.key);
    let _ = events.send(Event::Push(advert));
    radio.contacts.push(new);
    told
}

/// Sets up the scenario a line says, as the run given; what it did.
pub fn control(
    line: &str,
    shared: &Arc<Mutex<Radio>>,
    events: &broadcast::Sender<Event>,
    run: u32,
) -> String {
    let mut words = line.split_whitespace();
    let mut radio = shared.lock().unwrap_or_else(|e| e.into_inner());
    match words.next() {
        Some("advert") => {
            let (mut kind, mut called, mut direct) = (1, "", false);
            for word in words {
                match word {
                    "chat" => (kind, called) = (1, ""),
                    "repeater" => (kind, called) = (2, " Repeater"),
                    "room" => (kind, called) = (3, " Room"),
                    "sensor" => (kind, called) = (4, " Sensor"),
                    "direct" => direct = true,
                    _ => return "usage: advert [chat|repeater|room|sensor] [direct]".into(),
                }
            }
            let at = now();
            radio.adverts = radio.adverts.wrapping_add(1);
            let n = radio.adverts;
            // Named as people name theirs, none as a contact it has or
            // itself, and keyed as random as a real one looks: the same
            // for the same advert, apart from the crowd's.
            let mut taken: std::collections::HashSet<String> =
                radio.contacts.iter().map(|c| c.name.clone()).collect();
            taken.insert(radio.name.clone());
            let name = format!("{}{called}", meshctl_fakes::names::a_name(&taken).long);
            let new_key = (u32::from(n)..)
                .map(|seed| crate::radio::seeded_key(&format!("advert {seed}")))
                .find(|key| !radio.contacts.iter().any(|c| c.key[..4] == key[..4]))
                .unwrap_or_default();
            let new = Contact {
                key: new_key,
                kind,
                flags: 0,
                // No way to it known, as the firmware adds one heard.
                out_path_len: crate::radio::NO_PATH,
                out_path: [0; 64],
                name,
                last_advert: at,
                lat: 43_350_000 + i32::try_from(random(40_000)).unwrap_or(0),
                lon: -8_420_000 + i32::try_from(random(40_000)).unwrap_or(0),
                last_modified: at,
                ways: Ways {
                    run: Some(run),
                    ..Ways::of_kind(kind)
                },
            };
            // Heard raw: straight from it, once, if direct; or flooded,
            // twice, through two repeaters and through one, the copy that
            // came the shortest way.
            let mut payload = new.key.to_vec();
            payload.extend(at.to_le_bytes());
            payload.extend([0; 64]);
            payload.push(0x80 | 0x10 | new.kind);
            payload.extend(new.lat.to_le_bytes());
            payload.extend(new.lon.to_le_bytes());
            payload.extend(new.name.as_bytes());
            if direct {
                let packet = flooded(raw::PAYLOAD_ADVERT, &[], None, &payload);
                let _ = events.send(Event::Push(rx_log(9, -78, &packet)));
                return advertised(&mut radio, new, 0, events);
            }
            let longer = flooded(raw::PAYLOAD_ADVERT, &[key(0x55), key(0x52)], None, &payload);
            let _ = events.send(Event::Push(rx_log(3, -101, &longer)));
            let packet = flooded(raw::PAYLOAD_ADVERT, &[key(0x52)], None, &payload);
            let _ = events.send(Event::Push(rx_log(5, -95, &packet)));
            advertised(&mut radio, new, 1, events)
        }
        Some("crowd") => {
            let Some(count) = words.next().and_then(|w| w.parse::<u32>().ok()) else {
                return format!("usage: crowd <contacts, up to {MAX_CONTACTS} in all>");
            };
            // In place of a crowd before.
            radio.contacts.retain(|c| !c.ways.crowd);
            let room = u32::from(MAX_CONTACTS)
                .saturating_sub(u32::try_from(radio.contacts.len()).unwrap_or(u32::MAX));
            let clock = radio.clock();
            // None named as a contact it has, or itself: no node twice.
            let mut taken: std::collections::HashSet<String> =
                radio.contacts.iter().map(|c| c.name.clone()).collect();
            taken.insert(radio.name.clone());
            let mut crowd = crate::crowd::crowd(count.min(room), clock, &taken);
            for contact in &mut crowd {
                contact.ways.run = Some(run);
            }
            let told = crowd.len();
            radio.contacts.extend(crowd);
            let all = radio.contacts.len();
            drop(radio);
            let _ = events.send(Event::Drop);
            format!(
                "a crowd of {told}, {all} contacts of {MAX_CONTACTS}; dropped to have them read"
            )
        }
        // Someone else's trace heard, raw: along the repeaters given, three
        // made up if none, by two bytes of each, all its hops but one gone;
        // then the last.
        Some("trace") => {
            let given: Option<Vec<[u8; 32]>> = words.map(crate::made::key_of).collect();
            let Some(mut hops) = given else {
                return "trace: the repeaters on the way, by their keys".into();
            };
            if hops.is_empty() {
                hops = vec![key(0x52), key(0x55), key(0x52)];
            }
            let tag = u32::try_from(random(u64::from(u32::MAX))).unwrap_or(7);
            let mut payload = tag.to_le_bytes().to_vec();
            payload.extend([0; 4]);
            payload.push(0x01);
            for hop in &hops {
                payload.extend(&hop[..2]);
            }
            let leg = |snrs: &[i8]| {
                let mut packet = vec![(raw::PAYLOAD_TRACE << 2) | raw::ROUTE_DIRECT];
                packet.push(u8::try_from(snrs.len()).unwrap_or(0));
                packet.extend(snrs.iter().map(|s| (s * 4).cast_unsigned()));
                packet.extend(&payload);
                packet
            };
            // An SNR heard at each hop, in dB, from -10 to 10 or so.
            let snrs: Vec<i8> = hops
                .iter()
                .map(|_| i8::try_from(random(21)).unwrap_or(0) - 10)
                .collect();
            let _ = events.send(Event::Push(rx_log(7, -88, &leg(&snrs[..snrs.len() - 1]))));
            let last = leg(&snrs);
            let events = events.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(700)).await;
                let _ = events.send(Event::Push(rx_log(4, -97, &last)));
            });
            format!("a trace goes by, along {} repeaters", hops.len())
        }
        Some("drop") => {
            let _ = events.send(Event::Drop);
            "dropped".into()
        }
        _ => meshctl_fakes::scenarios::usage(crate::scenarios::SCENARIOS),
    }
}

/// Undoes what a scenario's run brought, as far as it is still there: what
/// was said, from the radio's conversations; its contacts, its clients told
/// as the firmware tells them. What it did, in words.
pub fn undo(shared: &Arc<Mutex<Radio>>, events: &broadcast::Sender<Event>, run: u32) -> String {
    let mut radio = shared.lock().unwrap_or_else(|e| e.into_inner());
    let said = radio.chats.forget_run(run);
    let gone: Vec<[u8; 32]> = radio
        .contacts
        .iter()
        .filter(|c| c.ways.run == Some(run))
        .map(|c| c.key)
        .collect();
    radio.contacts.retain(|c| c.ways.run != Some(run));
    for key in &gone {
        let mut deleted = vec![0x8f];
        deleted.extend(key);
        let _ = events.send(Event::Push(deleted));
    }
    if said == 0 && gone.is_empty() {
        return "nothing of it left to undo".into();
    }
    format!(
        "{} contacts forgotten, {said} messages taken from the conversations",
        gone.len()
    )
}
