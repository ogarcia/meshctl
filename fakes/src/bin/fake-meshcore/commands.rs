// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What the radio answers each command a client sends it, as the firmware
//! does.

use crate::control::busy_secs;
use crate::frames::{
    PAYLOAD_PATH, PAYLOAD_RESPONSE, channel_info, contact, device_info, error, field, flooded,
    heard_from, i32_in, key_in, key_prefix, ok, rx_log, self_info, u32_in,
};
use crate::nodes::{console, node_neighbours, node_series, node_status, node_telemetry, room_sync};
use crate::radio::{
    Contact, Event, MAX_CONTACTS, REPEAT_FREQUENCIES, Radio, SendScope, Ways, key, me,
};
use meshctl_core::meshcore::raw;
use meshctl_fakes::{now, random};
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::broadcast;

/// The most a text is, with the sender's name before it, as the firmware's
/// MAX_TEXT_LEN.
const MAX_TEXT_LEN: usize = 160;

/// What the radio answers a command, and what it pushes after a while.
/// A message frame, made in the newer form (v3: CONTACT_MSG_RECV_V3,
/// CHANNEL_MSG_RECV_V3, with the SNR and two bytes reserved after the
/// code), as a client of `version` takes it: below 3, in the older form
/// (CONTACT_MSG_RECV, CHANNEL_MSG_RECV, with neither), as the firmware's
/// `queueMessage` and `onChannelMessageRecv` write them.
pub fn for_version(frame: Vec<u8>, version: u8) -> Vec<u8> {
    let older = match frame.first() {
        Some(0x10) => 0x07,
        Some(0x11) => 0x08,
        _ => return frame,
    };
    if version >= 3 || frame.len() < 4 {
        return frame;
    }
    let mut old = vec![older];
    old.extend(&frame[4..]);
    old
}

pub fn answer(
    command: &[u8],
    radio: &Mutex<Radio>,
    events: &broadcast::Sender<Event>,
) -> Vec<Vec<u8>> {
    let Some((&code, data)) = command.split_first() else {
        return Vec::new();
    };
    let mut radio = radio.lock().unwrap_or_else(|e| e.into_inner());
    match code {
        // APP_START
        0x01 => vec![self_info(&radio)],
        // SEND_TEXT: to the contact its key prefix names.
        0x02 => {
            meshctl_fakes::say!(
                "direct text, {}: {:?}",
                radio.scope_words(),
                data.get(12..)
                    .map(String::from_utf8_lossy)
                    .unwrap_or_default()
            );
            // A command for a node's console: answered to its admin only, as
            // the firmware does, and acknowledged never; of a companion's
            // kind, to a companion that lets the radio.
            if let Some(kind @ (1 | 3)) = data.first() {
                return console(&mut radio, data, events, *kind == 3);
            }
            // Kept with whoever it is to, for them to react to.
            if let (Some(at), Some(prefix), Some(text)) =
                (u32_in(data, 2), data.get(6..12), data.get(12..))
                && let Some(to) = radio.contacts.iter_mut().find(|c| &c.key[..6] == prefix)
            {
                to.ways.said = Some((String::from_utf8_lossy(text).into_owned(), at));
            }
            let Some(prefix) = data.get(6..12) else {
                return vec![vec![0x01, 2]];
            };
            let Some(to) = radio
                .contacts
                .iter()
                .find(|c| &c.key[..6] == prefix)
                .cloned()
            else {
                return vec![vec![0x01, 2]];
            };
            let tag: [u8; 4] = u32::try_from(random(u64::from(u32::MAX)))
                .unwrap_or(1)
                .to_le_bytes();
            // Flooded with no path known to it, as the firmware says.
            let mut sent = vec![0x06, u8::from(to.flood())];
            sent.extend(tag);
            sent.extend(8_000u32.to_le_bytes());
            // Kept in its conversation: delivered to one that answers, as
            // its acknowledgement comes; a room's, if it takes it.
            {
                let taken =
                    to.ways.answers && (to.kind != 3 || to.ways.login.is_some_and(|acl| acl >= 2));
                let id = radio.chats.fresh_id();
                let message = meshctl_fakes::chats::ChatMessage {
                    id,
                    at: now(),
                    from: "radio".into(),
                    name: radio.name.clone(),
                    text: String::from_utf8_lossy(data.get(12..).unwrap_or_default()).into_owned(),
                    reply_to: None,
                    emoji: false,
                    outgoing: true,
                    status: Some(if taken { "delivered" } else { "sent" }.into()),
                    run: None,
                };
                let chat = meshctl_fakes::chats::node(&crate::file::hex(&to.key));
                radio.chats.keep(&chat, message);
            }
            // To a room: a post, taken and acknowledged only from one let in
            // to write; from any other, not even acknowledged.
            if to.kind == 3 {
                if to.ways.answers
                    && to.ways.login.is_some_and(|acl| acl >= 2)
                    && let (Some(at), Some(text)) = (u32_in(data, 2), data.get(12..))
                {
                    let text = String::from_utf8_lossy(text).into_owned();
                    meshctl_fakes::say!("posted to {}: {text}", to.name);
                    if let Some(room) = radio.keyed(&to.key) {
                        room.ways.posts.push((key_prefix(&me()), text, at));
                    }
                    let events = events.clone();
                    let heard = heard_from(&to, raw::PAYLOAD_ACK, &tag, 0);
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(900)).await;
                        let _ = events.send(Event::Push(heard));
                        let mut ack = vec![0x82];
                        ack.extend(tag);
                        let _ = events.send(Event::Push(ack));
                    });
                } else {
                    meshctl_fakes::say!("not taken by the room: not let in to write");
                }
                return vec![sent];
            }
            // Delivered after a moment, acknowledged, as a node reached does;
            // never answered on its own, as no node writes unless someone
            // does (`say`, a scenario). To one that does not answer, never
            // acknowledged.
            if !to.ways.answers {
                return vec![sent];
            }
            let events = events.clone();
            let heard = heard_from(&to, raw::PAYLOAD_ACK, &tag, 0);
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(800 + random(2_000))).await;
                let _ = events.send(Event::Push(heard));
                let mut ack = vec![0x82];
                ack.extend(tag);
                let _ = events.send(Event::Push(ack));
            });
            vec![sent]
        }
        // SEND_LOGIN: a key, then a password. A room takes its admin's and
        // its guests' passwords, and lets in to read any other unless strict,
        // when it says nothing; then sends the posts the radio does not
        // have. A repeater or a sensor takes its admin's, its read-only one
        // (by default none) to read, and its guests' (by default none) as a
        // guest's. Any other node answers no; one that
        // does not answer, nothing.
        0x1a => {
            let Some(key) = key_in(data) else {
                return error(6);
            };
            let Some(to) = radio
                .contacts
                .iter()
                .find(|c| c.key == key && !c.ways.missing)
                .cloned()
            else {
                return error(2);
            };
            let password = String::from_utf8_lossy(data.get(32..).unwrap_or_default()).into_owned();
            meshctl_fakes::say!("login to {}", to.name);
            let tag: [u8; 4] = key_prefix(&key);
            let mut sent = vec![0x06, u8::from(to.flood())];
            sent.extend(tag);
            sent.extend(4_000u32.to_le_bytes());
            let room = to.kind == 3;
            let repeater = matches!(to.kind, 2 | 4);
            let ways = &to.ways;
            // With no password, as its access list has the radio, as the
            // firmware: whatever its passwords.
            let listed = password
                .is_empty()
                .then(|| ways.acl.as_ref()?.iter().find(|(k, _)| *k == me()))
                .flatten()
                .map(|(_, bits)| bits & 3)
                .filter(|role| *role > 0);
            let acl = if !ways.answers {
                None
            } else if let Some(role) = listed.filter(|_| room || repeater) {
                Some(role)
            } else if (room || repeater) && password == ways.admin_password {
                Some(3)
            } else if room && !ways.guest_password.is_empty() && password == ways.guest_password {
                Some(2)
            } else if repeater
                && !ways.read_only_password.is_empty()
                && password == ways.read_only_password
            {
                Some(1)
            } else if (room && !ways.strict) || (repeater && password == ways.guest_password) {
                Some(0)
            } else if room || repeater {
                None
            } else {
                Some(0xff)
            };
            let clock = radio.clock();
            let events = events.clone();
            // Its answer heard, raw, as it comes: a response, and the posts
            // a room sends after it. To a login flooded, as the radio knew
            // no way to it, a room or a repeater answers with a path back:
            // the way there in it, which the radio keeps for it and tells
            // its client of, and the way back as it comes.
            let mut heard = heard_from(&to, PAYLOAD_RESPONSE, &tag, 12);
            let mut path_back = None;
            if to.flood() && (room || repeater) && acl.is_some() {
                let there: Vec<[u8; 32]> = to
                    .ways
                    .route
                    .clone()
                    .unwrap_or_else(|| vec![self::key(0x52), self::key(0x55)]);
                let back: Vec<[u8; 32]> = there.iter().rev().copied().collect();
                let mut payload = vec![me()[0], to.key[0]];
                // Its MAC and what is sealed, made up.
                payload.extend(tag.iter().cycle().take(2 + 32));
                heard = rx_log(3, -101, &flooded(PAYLOAD_PATH, &back, None, &payload));
                if let Some(kept) = radio.keyed(&key) {
                    kept.out_path_len = 0x40 | u8::try_from(there.len()).unwrap_or(0);
                    kept.out_path = [0; 64];
                    for (at, hop) in there.iter().enumerate().take(32) {
                        kept.out_path[at * 2..at * 2 + 2].copy_from_slice(&hop[..2]);
                    }
                    kept.last_modified = clock;
                }
                let mut updated = vec![0x81];
                updated.extend(key);
                path_back = Some(updated);
            }
            match acl {
                // Not a room: refused.
                Some(0xff) => {
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(900)).await;
                        let _ = events.send(Event::Push(heard));
                        let mut refused = vec![0x86, 0];
                        refused.extend(&key[..6]);
                        let _ = events.send(Event::Push(refused));
                    });
                }
                Some(acl) => {
                    // In by the admin's password, kept in its access list
                    // as its admin for good, as the firmware.
                    if acl == 3
                        && !password.is_empty()
                        && let Some(at) = radio.contacts.iter().position(|c| c.key == key)
                    {
                        radio.seed_acl(at);
                        let list = radio.contacts[at].ways.acl.get_or_insert_with(Vec::new);
                        match list.iter_mut().find(|(k, _)| *k == me()) {
                            Some((_, bits)) => *bits = (*bits & !3) | 3,
                            None => list.push((me(), 3)),
                        }
                    }
                    if let Some(logged) = radio.keyed(&key) {
                        logged.ways.login = Some(acl);
                    }
                    let waiting = if room { room_sync(&mut radio, &key) } else { 0 };
                    let posts: Vec<Vec<u8>> = (0..waiting)
                        .map(|n| {
                            let seed = [&tag[..], &n.to_le_bytes()].concat();
                            heard_from(&to, raw::PAYLOAD_TXT_MSG, &seed, 40)
                        })
                        .collect();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(900)).await;
                        let _ = events.send(Event::Push(heard));
                        if let Some(updated) = path_back {
                            let _ = events.send(Event::Push(updated));
                        }
                        let mut taken = vec![0x85, u8::from(acl == 3)];
                        taken.extend(&key[..6]);
                        taken.extend(clock.to_le_bytes());
                        // Its firmware's level, as each kind says it: a
                        // repeater's 2, as it tells its owner; others' 1.
                        taken.extend([acl, if to.kind == 2 { 2 } else { 1 }]);
                        let _ = events.send(Event::Push(taken));
                        if waiting > 0 {
                            tokio::time::sleep(Duration::from_millis(1_500)).await;
                            for post in posts {
                                let _ = events.send(Event::Push(post));
                            }
                            let _ = events.send(Event::Push(vec![0x83]));
                        }
                    });
                }
                None => {}
            }
            vec![sent]
        }
        // SEND_ANON_REQ: a key, then the request: what it asks, and the way
        // back. Sent direct on a known path, or flooded without one, which
        // a repeater does not answer; one with a path answers its regions,
        // if it answers at all.
        0x39 => {
            let Some(key) = key_in(data) else {
                return error(6);
            };
            let Some(to) = radio.contacts.iter().find(|c| c.key == key).cloned() else {
                return error(3);
            };
            let tag: [u8; 4] = u32::try_from(random(u64::from(u32::MAX)))
                .unwrap_or(1)
                .to_le_bytes();
            let flood = to.flood();
            let mut sent = vec![0x06, u8::from(flood)];
            sent.extend(tag);
            sent.extend(2_500u32.to_le_bytes());
            let regions = data.get(32) == Some(&0x01);
            let owner = data.get(32) == Some(&0x02);
            meshctl_fakes::say!(
                "anonymous request {:?} to {:?}, {}",
                data.get(32),
                to.name,
                if flood { "flooded" } else { "direct" }
            );
            if owner && !flood && to.kind == 2 && to.ways.answers {
                let events = events.clone();
                let said = format!("{}\nmeshctl, A Coruña", to.name);
                let heard = heard_from(&to, PAYLOAD_RESPONSE, &tag, 8 + said.len());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(600 + random(900))).await;
                    let _ = events.send(Event::Push(heard));
                    let mut answer = vec![0x8c, 0];
                    answer.extend(tag);
                    answer.extend(now().to_le_bytes());
                    answer.extend(said.as_bytes());
                    let _ = events.send(Event::Push(answer));
                });
            }
            if regions && !flood && to.kind == 2 && to.ways.answers {
                let events = events.clone();
                // Each its own, and its clock as far behind as it is.
                let said = to.ways.regions.clone().into_bytes();
                let behind = to.ways.behind;
                let heard = heard_from(&to, PAYLOAD_RESPONSE, &tag, 12 + said.len());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(600 + random(1_200))).await;
                    let _ = events.send(Event::Push(heard));
                    let mut answer = vec![0x8c, 0];
                    answer.extend(tag);
                    // A repeater's clock, behind as real ones often are.
                    answer.extend((now() - behind).to_le_bytes());
                    answer.extend(&said);
                    answer.extend([0; 4]);
                    let _ = events.send(Event::Push(answer));
                });
            }
            vec![sent]
        }
        // RUN_CLI_COMMAND: its own console, answered at once with what it
        // says, as firmware 14 does.
        0x42 => {
            // Only what goes before it is skipped, as the firmware does: a
            // value goes to the line's end, spaces and all.
            let command = String::from_utf8_lossy(data).trim_start().to_owned();
            meshctl_fakes::say!("own console: {command:?}");
            if let Some(answer) = wifi_console(&mut radio, &command) {
                let mut reply = vec![0x1d];
                reply.extend(answer.as_bytes());
                return vec![reply];
            }
            // It starts again, or goes off, saying nothing.
            match command.as_str() {
                "reboot" => {
                    reboot(&mut radio);
                    return Vec::new();
                }
                "poweroff" | "shutdown" => {
                    radio.going_down();
                    meshctl_fakes::power_off();
                    return Vec::new();
                }
                _ => {}
            }
            let answer = crate::console::answer(&mut radio, &command);
            let mut reply = vec![0x1d];
            reply.extend(answer.as_bytes());
            vec![reply]
        }
        // SEND_STATUS_REQ: a key; the status, as SEND_BINARY_REQ's, asked
        // the old way, which apps still take: told by the start of its key,
        // not by a tag, as the firmware does.
        0x1b => {
            let Some(key) = key_in(data) else {
                return error(6);
            };
            let Some(to) = radio.contacts.iter().find(|c| c.key == key).cloned() else {
                return error(2);
            };
            let tag: [u8; 4] = u32::try_from(random(u64::from(u32::MAX)))
                .unwrap_or(1)
                .to_le_bytes();
            let mut sent = vec![0x06, u8::from(to.flood())];
            sent.extend(tag);
            sent.extend(3_000u32.to_le_bytes());
            meshctl_fakes::say!(
                "status asked of {:?}, logged in as {:?}",
                to.name,
                to.ways.login
            );
            let answers = to.ways.answers && to.ways.login.is_some() && matches!(to.kind, 2 | 3);
            if answers {
                let status = node_status(&to, to.kind == 3);
                let events = events.clone();
                let heard = heard_from(&to, PAYLOAD_RESPONSE, &tag, 4 + status.len());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(700 + random(1_000))).await;
                    let _ = events.send(Event::Push(heard));
                    let mut push = vec![0x87, 0];
                    push.extend(&key[..6]);
                    push.extend(status);
                    let _ = events.send(Event::Push(push));
                });
            }
            vec![sent]
        }
        // SEND_BINARY_REQ: a key, then a request to a node logged in to.
        // Its repeaters and its room answer as the firmware does, as far as
        // the login lets: nothing to one not logged in, the access list
        // only to its admin, a guest only its own telemetry.
        0x32 => {
            let Some(key) = key_in(data) else {
                return error(6);
            };
            let Some(to) = radio.contacts.iter().find(|c| c.key == key).cloned() else {
                return error(2);
            };
            let tag: [u8; 4] = u32::try_from(random(u64::from(u32::MAX)))
                .unwrap_or(1)
                .to_le_bytes();
            let mut sent = vec![0x06, u8::from(to.flood())];
            sent.extend(tag);
            sent.extend(3_000u32.to_le_bytes());
            let acl = to.ways.login;
            let what = data.get(32).copied().unwrap_or(0);
            meshctl_fakes::say!("request {what:#04x} to {:?}, logged in as {acl:?}", to.name);
            // A companion takes no login: it tells its telemetry as it
            // shares it, masked as asked, or nothing.
            let companion = (to.kind == 1 && what == 0x03 && to.ways.answers)
                .then(|| {
                    crate::nodes::companion_telemetry(&to, !data.get(33).copied().unwrap_or(0))
                })
                .flatten();
            let answer = match (acl.filter(|_| to.ways.answers), what) {
                _ if to.kind == 1 => companion,
                (None, _) => None,
                (Some(_), 0x01) if matches!(to.kind, 2 | 3) => Some(node_status(&to, to.kind == 3)),
                (Some(acl), 0x03) => Some(node_telemetry(acl & 3 >= 1)),
                (Some(_), 0x06) if to.kind == 2 => Some(node_neighbours(&radio, &to)),
                // A sensor's kept readings, over the seconds asked.
                (Some(acl), 0x04) if to.kind == 4 && acl & 3 >= 1 => {
                    let seconds = u32_in(data, 33).unwrap_or(86_400);
                    Some(node_series(radio.clock(), seconds))
                }
                (Some(_), 0x07) if to.kind == 2 => {
                    Some(format!("v1.19.0-fake\n{}\nmeshctl, A Coruña", to.name).into_bytes())
                }
                // Its access list, as its admin changes it: by the first six
                // bytes of each key, none with no bits.
                (Some(3), 0x05) => {
                    let at = radio.contacts.iter().position(|c| c.key == key);
                    let mut list = Vec::new();
                    if let Some(at) = at {
                        radio.seed_acl(at);
                        for (key, bits) in radio.contacts[at].ways.acl.iter().flatten() {
                            if *bits != 0 {
                                list.extend(&key[..6]);
                                list.push(*bits);
                            }
                        }
                    }
                    Some(list)
                }
                // A subscription to its telemetry, from firmware 1.19: a
                // repeater's or a sensor's, logged in to read at least; a
                // guest's, nothing.
                (Some(acl), 0x08) if acl & 3 >= 1 && matches!(to.kind, 2 | 4) => {
                    let clock = radio.clock();
                    let asked = data.get(33..).unwrap_or_default();
                    radio
                        .keyed(&key)
                        .map(|node| crate::nodes::subscribe(node, asked, clock))
                }
                (Some(acl), 0x09) if acl & 3 >= 1 && matches!(to.kind, 2 | 4) => {
                    if let Some(node) = radio.keyed(&key) {
                        node.ways.subscription = None;
                    }
                    // Nothing to say, and two bytes of chance.
                    let mut said = vec![0; 8];
                    said.extend(u16::try_from(random(0xffff)).unwrap_or(0).to_le_bytes());
                    Some(said)
                }
                _ => None,
            };
            if let Some(answer) = answer {
                let events = events.clone();
                let heard = heard_from(&to, PAYLOAD_RESPONSE, &tag, 4 + answer.len());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(700 + random(1_000))).await;
                    let _ = events.send(Event::Push(heard));
                    let mut push = vec![0x8c, 0];
                    push.extend(tag);
                    push.extend(answer);
                    let _ = events.send(Event::Push(push));
                });
            }
            vec![sent]
        }
        // SEND_TRACE_PATH: a tag, an auth code, flags and a path of hashes.
        // A contact heard straight whose hash is the path passes it back
        // with the SNR it heard the radio at; anything else, nothing.
        // SEND_PATH_DISCOVERY_REQ: flooded; the way found comes back after
        // a while, there by the contact's route, through another repeater and Hércules Tower if
        // it has none, and back the other way round, by two bytes of each;
        // none comes when answers are off.
        0x34 => {
            let Some(key) = data.get(1..).and_then(key_in) else {
                return error(6);
            };
            let Some(sought) = radio.contacts.iter().find(|c| c.key == key) else {
                return error(2);
            };
            let answers = sought.ways.answers;
            let heard = heard_from(sought, PAYLOAD_PATH, &key, 4 + 64);
            // Its way as fixed, or through another repeater and Hércules Tower; back, the
            // other way round.
            let there: Vec<[u8; 32]> = sought
                .ways
                .route
                .clone()
                .unwrap_or_else(|| vec![self::key(0x52), self::key(0x55)]);
            let tag: [u8; 4] = u32::try_from(random(u64::from(u32::MAX)))
                .unwrap_or(1)
                .to_le_bytes();
            let mut sent = vec![0x06, 1];
            sent.extend(tag);
            sent.extend(4_000u32.to_le_bytes());
            meshctl_fakes::say!("path discovery to {:02x?}", &key[..4]);
            if answers {
                let events = events.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(1_500 + random(1_000))).await;
                    let _ = events.send(Event::Push(heard));
                    // Each way its length, by two bytes a hop, and the hops.
                    let mut push = vec![0x8d, 0];
                    push.extend(&key[..6]);
                    push.push(0x40 | u8::try_from(there.len()).unwrap_or(0));
                    for hop in &there {
                        push.extend(&hop[..2]);
                    }
                    push.push(0x40 | u8::try_from(there.len()).unwrap_or(0));
                    for hop in there.iter().rev() {
                        push.extend(&hop[..2]);
                    }
                    let _ = events.send(Event::Push(push));
                });
            }
            vec![sent]
        }
        0x24 => {
            let (Some(tag), Some(&flags)) = (data.get(..4), data.get(8)) else {
                return error(6);
            };
            let tag: [u8; 4] = tag.try_into().unwrap_or_default();
            let path = data.get(9..).unwrap_or_default().to_vec();
            let size = 1usize << (flags & 0x03);
            let mut sent = vec![0x06, 0];
            sent.extend(tag);
            sent.extend(1_500u32.to_le_bytes());
            // A ping to one heard straight, or a traceroute there and back
            // through relays: the hops odd, as long the one way as the other.
            let hops = path.len() / size;
            let pinged = path.len() == size
                && radio
                    .contacts
                    .iter()
                    .any(|c| c.hops() == Some(0) && c.ways.answers && c.key[..size] == path[..]);
            let back = pinged || hops >= 3 && hops % 2 == 1;
            meshctl_fakes::say!(
                "trace along {path:02x?}, {}",
                if back { "back" } else { "lost" }
            );
            if back {
                let events = events.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(300 + random(600))).await;
                    // Each hop's SNR in quarters of a dB, from -10 to 10 or so,
                    // and the radio's of the last.
                    let snr = || (i8::try_from(random(80)).unwrap_or(0) - 40).cast_unsigned();
                    let mut push = vec![0x89, 0, u8::try_from(path.len()).unwrap_or(0), flags];
                    push.extend(tag);
                    push.extend([0; 4]);
                    push.extend(&path);
                    push.extend((0..hops).map(|_| snr()));
                    push.push(snr());
                    let _ = events.send(Event::Push(push));
                });
            }
            vec![sent]
        }
        // SET_FLOOD_SCOPE_KEY: 0 and a key, 0 alone for its default, 1 for
        // none at all.
        0x36 => match data.first() {
            Some(0) => {
                radio.send_scope = data
                    .get(1..17)
                    .and_then(|k| k.try_into().ok())
                    .map(SendScope::Key);
                ok()
            }
            Some(1) => {
                radio.send_scope = Some(SendScope::Unscoped);
                ok()
            }
            _ => error(6),
        },
        // SEND_CHANNEL_TEXT: plain text only, on a slot there is, one
        // empty among them; taken, and nothing ever said of it again.
        0x03 => {
            if data.first().is_some_and(|&kind| kind != 0) {
                return error(1);
            }
            let slot = data.get(1).copied().unwrap_or(0);
            if slot >= crate::radio::MAX_CHANNELS {
                return error(2);
            }
            // Cut, as the firmware cuts it, to 160 bytes with the radio's
            // name before it, `name: ` and all, a character cut or not.
            let room = MAX_TEXT_LEN.saturating_sub(radio.name.len() + 2);
            let data = &data[..data.len().min(6 + room)];
            meshctl_fakes::say!(
                "channel text on slot {slot}, {}: {:?}",
                radio.scope_words(),
                data.get(6..)
                    .map(String::from_utf8_lossy)
                    .unwrap_or_default()
            );
            // Kept, and heard back as two repeaters pass it on: Hércules
            // Tower, then another repeater from it.
            if let (Some(at), Some(text)) = (u32_in(data, 2), data.get(6..)) {
                let text = String::from_utf8_lossy(text).into_owned();
                let name = radio.name.clone();
                radio.said.insert(slot, (name.clone(), text.clone(), at));
                let id = radio.chats.fresh_id();
                let message = meshctl_fakes::chats::ChatMessage {
                    id,
                    at: now(),
                    from: "radio".into(),
                    name: name.clone(),
                    text: text.clone(),
                    reply_to: None,
                    emoji: false,
                    outgoing: true,
                    status: Some("sent".into()),
                    run: None,
                };
                radio
                    .chats
                    .keep(&meshctl_fakes::chats::channel(u32::from(slot)), message);
                if let (true, Some((_, secret))) =
                    (radio.echoes, radio.channels.get(usize::from(slot)))
                {
                    let payload = raw::seal_channel_text(secret, at, &format!("{name}: {text}"));
                    let first = flooded(raw::PAYLOAD_GRP_TXT, &[key(0x55)], None, &payload);
                    let second = flooded(
                        raw::PAYLOAD_GRP_TXT,
                        &[key(0x55), key(0x52)],
                        None,
                        &payload,
                    );
                    let events = events.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(700)).await;
                        let _ = events.send(Event::Push(rx_log(7, -88, &first)));
                        tokio::time::sleep(Duration::from_millis(900)).await;
                        let _ = events.send(Event::Push(rx_log(2, -104, &second)));
                    });
                }
            }
            vec![vec![0x00]]
        }
        // GET_CONTACTS is its link's, which lists them one at a time.
        0x04 => listing(&radio, data).start(),
        // SYNC_NEXT_MESSAGE, in the form the client understands.
        0x0a => {
            let version = radio.client_version;
            vec![
                radio
                    .queued
                    .pop_front()
                    .map(|frame| for_version(frame, version))
                    .unwrap_or_else(|| vec![0x0a]),
            ]
        }
        // GET_DEVICE_TIME
        0x05 => {
            let mut frame = vec![0x09];
            frame.extend(radio.clock().to_le_bytes());
            vec![frame]
        }
        // SET_DEVICE_TIME: only forward.
        0x06 => match u32_in(data, 0) {
            Some(secs) if secs >= radio.clock() => {
                radio.clock.tell(secs);
                meshctl_fakes::say!(
                    "clock set, {} s off now",
                    i64::from(secs) - i64::from(now())
                );
                ok()
            }
            _ => error(6),
        },
        // SET_ADVERT_NAME: 31 bytes kept.
        0x08 if !data.is_empty() => {
            let name = &data[..data.len().min(31)];
            radio.name = String::from_utf8_lossy(name).into_owned();
            meshctl_fakes::say!("named {:?}", radio.name);
            ok()
        }
        // SET_RADIO_PARAMS, client repeat with them.
        0x0b => {
            let (Some(frequency), Some(bandwidth), Some(&sf), Some(&cr)) =
                (u32_in(data, 0), u32_in(data, 4), data.get(8), data.get(9))
            else {
                return error(6);
            };
            let repeat = data.get(10).is_some_and(|&r| r != 0);
            if repeat && !REPEAT_FREQUENCIES.contains(&frequency) {
                return error(6);
            }
            if !(150_000..=2_500_000).contains(&frequency)
                || !(7_000..=500_000).contains(&bandwidth)
                || !(5..=12).contains(&sf)
                || !(5..=8).contains(&cr)
            {
                return error(6);
            }
            (radio.frequency, radio.bandwidth) = (frequency, bandwidth);
            (radio.spreading_factor, radio.coding_rate) = (sf, cr);
            radio.repeat = repeat;
            meshctl_fakes::say!(
                "radio {frequency} kHz, {bandwidth} Hz, SF{sf} CR{cr}, repeat {repeat}"
            );
            ok()
        }
        // SET_RADIO_TX_POWER
        0x0c => match data.first().map(|&p| p.cast_signed()) {
            Some(dbm @ -9..=22) => {
                radio.tx_power = dbm;
                meshctl_fakes::say!("tx power {dbm} dBm");
                ok()
            }
            _ => error(6),
        },
        // SET_ADVERT_LATLON
        0x0e => match (i32_in(data, 0), i32_in(data, 4)) {
            (Some(lat), Some(lon))
                if (-90_000_000..=90_000_000).contains(&lat)
                    && (-180_000_000..=180_000_000).contains(&lon) =>
            {
                // With the GPS on, it says where the radio is all the same.
                if radio.told.is_some() {
                    radio.told = Some((lat, lon));
                    meshctl_fakes::say!("told {lat}, {lon}, but the GPS says where");
                } else {
                    (radio.lat, radio.lon) = (lat, lon);
                    meshctl_fakes::say!("at {lat}, {lon}");
                }
                ok()
            }
            _ => error(6),
        },
        // REBOOT, "reboot" after it, as the firmware asks: it says
        // nothing, and goes down; what it queued, in memory, lost.
        0x13 if data.starts_with(b"reboot") => {
            reboot(&mut radio);
            Vec::new()
        }
        // FACTORY_RESET, "reset" after it: the firmware turns its link off
        // first, so its OK reaches no one, formats its file system and
        // reboots a second later, keyed anew.
        0x33 if data.starts_with(b"reset") => {
            meshctl_fakes::say!("formats its file system, back from the factory");
            radio.factory_reset();
            radio.going_down();
            meshctl_fakes::reboot(REBOOT_DOWN + std::time::Duration::from_secs(1));
            Vec::new()
        }
        // SET_DEVICE_PIN: 0, the one it is built with, or six digits.
        0x25 => match u32_in(data, 0) {
            Some(pin) if pin == 0 || (100_000..=999_999).contains(&pin) => {
                radio.ble_pin = pin;
                ok()
            }
            _ => error(6),
        },
        // EXPORT_PRIVATE_KEY, unless built without it.
        0x17 if !radio.key_export => vec![vec![0x0f]],
        0x17 => {
            let mut frame = vec![0x0e];
            frame.extend(crate::radio::private_key());
            vec![frame]
        }
        // IMPORT_PRIVATE_KEY: it is another node from now on, its
        // contacts kept.
        0x18 if !radio.key_export => vec![vec![0x0f]],
        0x18 => match data
            .get(..64)
            .and_then(|key| <&[u8; 64]>::try_from(key).ok())
            .and_then(crate::radio::public_of)
        {
            Some(key) => {
                meshctl_fakes::say!("keyed anew, {}", crate::frames::hex_of(&key[..4]));
                crate::radio::set_me(key);
                ok()
            }
            None => error(6),
        },
        // SEND_TELEMETRY_REQ: three bytes kept for later, alone for the
        // radio's own telemetry, told at once; then a contact's key, for its
        // own, asked of it over the air as SEND_BINARY_REQ's telemetry is,
        // and told as it comes, by the first six bytes of its key.
        0x27 if data.len() == 3 => {
            let millivolts = radio
                .battery_mv
                .unwrap_or_else(|| u16::try_from(3_900 + random(250)).unwrap_or(4_000));
            let mut push = vec![0x8b, 0];
            push.extend(&crate::radio::me()[..6]);
            push.extend(own_telemetry(millivolts));
            meshctl_fakes::say!("own telemetry, {millivolts} mV");
            vec![push]
        }
        0x27 => {
            let Some(key) = data.get(3..).and_then(key_in) else {
                return error(6);
            };
            let Some(to) = radio.contacts.iter().find(|c| c.key == key).cloned() else {
                return error(2);
            };
            let tag: [u8; 4] = u32::try_from(random(u64::from(u32::MAX)))
                .unwrap_or(1)
                .to_le_bytes();
            let mut sent = vec![0x06, u8::from(to.flood())];
            sent.extend(tag);
            sent.extend(3_000u32.to_le_bytes());
            meshctl_fakes::say!("telemetry asked of {:?}", to.name);
            // A companion tells what it shares; another, only to one
            // logged in to it, as for SEND_BINARY_REQ.
            let answer = if !to.ways.answers {
                None
            } else if to.kind == 1 {
                crate::nodes::companion_telemetry(&to, 0xff)
            } else {
                to.ways.login.map(|acl| node_telemetry(acl & 3 >= 1))
            };
            if let Some(answer) = answer {
                let events = events.clone();
                let heard = heard_from(&to, PAYLOAD_RESPONSE, &tag, 4 + answer.len());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(700 + random(1_000))).await;
                    let _ = events.send(Event::Push(heard));
                    let mut push = vec![0x8b, 0];
                    push.extend(&key[..6]);
                    push.extend(answer);
                    let _ = events.send(Event::Push(push));
                });
            }
            vec![sent]
        }
        // GET_BATT_AND_STORAGE
        0x14 => {
            let mut frame = vec![0x0c];
            let millivolts = radio
                .battery_mv
                .unwrap_or_else(|| u16::try_from(3_900 + random(250)).unwrap_or(4_000));
            frame.extend(millivolts.to_le_bytes());
            frame.extend(118u32.to_le_bytes());
            frame.extend(1_408u32.to_le_bytes());
            vec![frame]
        }
        // DEVICE_QUERY, which says what version of the protocol the client
        // understands.
        0x16 => {
            radio.client_version = data.first().copied().unwrap_or(0);
            vec![device_info(&radio)]
        }
        // SET_TUNING_PARAMS, in thousandths, kept within the firmware's.
        0x15 => {
            let (Some(rx), Some(af)) = (u32_in(data, 0), u32_in(data, 4)) else {
                return error(6);
            };
            radio.tuning = (rx.min(20_000), af.min(9_000));
            meshctl_fakes::say!("tuning {:?}", radio.tuning);
            ok()
        }
        // GET_CUSTOM_VARS: its GPS, on or off.
        0x28 => {
            let on = if radio.told.is_some() { "1" } else { "0" };
            let mut frame = vec![0x15];
            frame.extend(format!("gps:{on}").as_bytes());
            vec![frame]
        }
        // SET_CUSTOM_VAR: `gps:0` or `gps:1`, and `gps_interval`, taken.
        0x29 => match String::from_utf8_lossy(data).split_once(':') {
            Some(("gps", on)) => {
                crate::console::gps_on(&mut radio, on == "1");
                ok()
            }
            Some(("gps_interval", secs)) if secs.parse::<u32>().is_ok() => {
                radio.gps_period = secs.parse().unwrap_or(0);
                meshctl_fakes::say!("GPS every {secs} s");
                ok()
            }
            _ => error(6),
        },
        // GET_TUNING_PARAMS
        0x2b => {
            let mut frame = vec![0x17];
            frame.extend(radio.tuning.0.to_le_bytes());
            frame.extend(radio.tuning.1.to_le_bytes());
            vec![frame]
        }
        // SET_AUTOADD_CONFIG: hops 64 at most.
        0x3a if !data.is_empty() => {
            radio.autoadd.0 = data[0];
            if let Some(&hops) = data.get(1) {
                radio.autoadd.1 = hops.min(64);
            }
            meshctl_fakes::say!("auto-add {:05b}, hops {}", radio.autoadd.0, radio.autoadd.1);
            ok()
        }
        // GET_AUTOADD_CONFIG
        0x3b => vec![vec![0x19, radio.autoadd.0, radio.autoadd.1]],
        // GET_ALLOWED_REPEAT_FREQ
        0x3c => {
            let mut frame = vec![0x1a];
            for khz in REPEAT_FREQUENCIES {
                frame.extend(khz.to_le_bytes());
                frame.extend(khz.to_le_bytes());
            }
            vec![frame]
        }
        // SET_PATH_HASH_MODE: a reserved zero, then 0 to 2.
        0x3d if data.first() == Some(&0) && data.len() >= 2 => {
            if data[1] >= 3 {
                return error(6);
            }
            radio.path_hash_mode = data[1];
            meshctl_fakes::say!("path hashes of {} bytes", data[1] + 1);
            ok()
        }
        // SET_DEFAULT_FLOOD_SCOPE: a name up to 30 bytes and a key, or none.
        0x3f => {
            if data.len() >= 31 + 16 {
                let end = data[..31].iter().position(|&b| b == 0).unwrap_or(31);
                if end == 0 || end >= 31 {
                    return error(6);
                }
                let name = String::from_utf8_lossy(&data[..end]).into_owned();
                let key: [u8; 16] = data[31..47].try_into().unwrap_or_default();
                meshctl_fakes::say!("default scope {name:?}");
                radio.default_scope = Some((name, key));
            } else {
                meshctl_fakes::say!("no default scope");
                radio.default_scope = None;
            }
            ok()
        }
        // GET_DEFAULT_FLOOD_SCOPE
        0x40 => match &radio.default_scope {
            Some((name, key)) => {
                let mut frame = vec![0x1c];
                frame.extend(field(name, 31));
                frame.extend(key);
                vec![frame]
            }
            None => vec![vec![0x1c]],
        },
        // SET_OTHER_PARAMS
        0x26 if !data.is_empty() => {
            radio.manual_add = data[0] != 0;
            if let Some(&telemetry) = data.get(1) {
                radio.telemetry = telemetry & 0x3f;
            }
            if let Some(&policy) = data.get(2) {
                radio.location_policy = policy;
            }
            if let Some(&acks) = data.get(3) {
                radio.multi_acks = acks;
            }
            meshctl_fakes::say!(
                "manual add {}, telemetry {:06b}, location {}, acks {}",
                radio.manual_add,
                radio.telemetry,
                radio.location_policy,
                radio.multi_acks
            );
            ok()
        }
        // GET_STATS, by kind.
        0x38 => {
            let up = meshctl_fakes::uptime();
            match data.first() {
                Some(0) => {
                    let mut frame = vec![0x18, 0];
                    frame.extend(
                        u16::try_from(3_900 + random(250))
                            .unwrap_or(4_000)
                            .to_le_bytes(),
                    );
                    frame.extend(up.to_le_bytes());
                    frame.extend(radio.errors.to_le_bytes());
                    frame.push(0);
                    vec![frame]
                }
                Some(1) => {
                    let mut frame = vec![0x18, 1];
                    let noise = -115 + i16::try_from(random(8)).unwrap_or(0);
                    frame.extend(noise.to_le_bytes());
                    frame.push((-70 - i8::try_from(random(30)).unwrap_or(0)).cast_unsigned());
                    frame.push(i8::try_from(random(40)).unwrap_or(0).cast_unsigned());
                    frame.extend((up / 400).to_le_bytes());
                    frame.extend((up / 25 + busy_secs(&mut radio)).to_le_bytes());
                    vec![frame]
                }
                Some(2) => {
                    let mut frame = vec![0x18, 2];
                    let received = up / 9;
                    for n in [
                        received,
                        up / 60,
                        up / 120,
                        up / 120,
                        received / 2,
                        received / 2,
                        3,
                    ] {
                        frame.extend(n.to_le_bytes());
                    }
                    vec![frame]
                }
                _ => error(6),
            }
        }
        // GET_CHANNEL: past the last slot, an error.
        0x1f => {
            let index = data.first().copied().unwrap_or(0);
            match radio.channels.get(usize::from(index)) {
                Some((name, secret)) => vec![channel_info(index, name, secret)],
                None => vec![vec![0x01, 2]],
            }
        }
        // SET_CHANNEL: a name of 32 and a secret of 16; only 128 bits.
        0x20 => {
            let (Some(&index), Some(name), Some(secret)) =
                (data.first(), data.get(1..33), data.get(33..49))
            else {
                return error(6);
            };
            if data.len() >= 1 + 32 + 32 {
                return error(1);
            }
            let Some(slot) = radio.channels.get_mut(usize::from(index)) else {
                return error(2);
            };
            let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            let name = String::from_utf8_lossy(&name[..end]).into_owned();
            let secret: [u8; 16] = secret.try_into().unwrap_or_default();
            meshctl_fakes::say!("channel {index}: {name:?}");
            *slot = (name, secret);
            ok()
        }
        // SEND_SELF_ADVERT: said, to nobody here.
        0x07 => {
            let flood = data.first() == Some(&1);
            meshctl_fakes::say!("advert, {}", if flood { "flooded" } else { "zero hop" });
            ok()
        }
        // SEND_CONTROL_DATA: sent zero hop. A discovery, of the kinds its
        // filter's bits say, is answered by each contact heard straight of
        // those, that answers, and by those heard straight that never
        // advertised here, at random waits as the firmware's: each the SNR it
        // heard it at, the tag and its whole key, pushed as heard. The
        // repeaters four times in two minutes at most.
        0x37 => {
            let Some(&first) = data.first().filter(|first| *first & 0x80 != 0) else {
                return error(6);
            };
            let (Some(&filter), Some(tag)) = (data.get(1), data.get(2..6)) else {
                meshctl_fakes::say!("control data {first:#04x}, to nobody here");
                return ok();
            };
            if first & 0xf0 != 0x80 {
                return ok();
            }
            let at = radio.clock();
            radio
                .discovered
                .retain(|then| at.saturating_sub(*then) < 120);
            let repeaters = filter & 1 << 2 != 0 && radio.discovered.len() < 4;
            if repeaters {
                radio.discovered.push(at);
            }
            let wanted = |kind: u8| kind == 2 && repeaters || kind == 4 && filter & 1 << 4 != 0;
            let mut answering: Vec<(u8, [u8; 32])> = radio
                .contacts
                .iter()
                .filter(|c| c.hops() == Some(0) && c.ways.answers && wanted(c.kind))
                .map(|c| (c.kind, c.key))
                .collect();
            // Those heard straight that never advertised here: two repeaters
            // and a sensor, while the radio does not keep them.
            for (kind, seed) in [
                (2, "never advertised"),
                (2, "never advertised either"),
                (4, "never advertised sensor"),
            ] {
                let key = crate::radio::seeded_key(seed);
                if wanted(kind) && !radio.contacts.iter().any(|c| c.key == key) {
                    answering.push((kind, key));
                }
            }
            meshctl_fakes::say!("discovery of {filter:#04x}: {} answer", answering.len());
            let tag = tag.to_vec();
            for (kind, key) in answering {
                let events = events.clone();
                let tag = tag.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(500 + random(4_000))).await;
                    // SNRs from -8 to 12 dB, in quarters; RSSI from -110.
                    let snr = |spread: u64| {
                        (i8::try_from(random(spread)).unwrap_or(0) - 32).cast_unsigned()
                    };
                    let rssi = (-110 + i8::try_from(random(50)).unwrap_or(0)).cast_unsigned();
                    let mut push = vec![0x8e, snr(80), rssi, 0, 0x90 | kind, snr(80)];
                    push.extend(&tag);
                    push.extend(key);
                    let _ = events.send(Event::Push(push));
                });
            }
            ok()
        }
        // ADD_UPDATE_CONTACT: added, or the one with its key updated.
        // GET_CONTACT_BY_KEY: one contact as it is now, or not found.
        0x1e => match key_in(data).and_then(|k| radio.contacts.iter().find(|c| c.key == k)) {
            Some(found) => vec![contact(0x03, found)],
            None => error(2),
        },
        0x09 if data.len() >= 32 + 3 + 64 + 32 + 4 => {
            let Some(key) = key_in(data) else {
                return error(6);
            };
            let name_field = &data[99..131];
            let end = name_field.iter().position(|&b| b == 0).unwrap_or(32);
            let at = radio.clock();
            // When it changed, as given, or now.
            let contact = Contact {
                key,
                kind: data[32],
                flags: data[33],
                // Its path as given, verbatim, as the firmware copies it.
                out_path_len: data[34],
                out_path: data[35..99].try_into().unwrap_or([0; 64]),
                name: String::from_utf8_lossy(&name_field[..end]).into_owned(),
                last_advert: u32_in(data, 131).unwrap_or(at),
                lat: i32_in(data, 135).unwrap_or(0),
                lon: i32_in(data, 139).unwrap_or(0),
                last_modified: u32_in(data, 143).unwrap_or(at),
                // As it behaved, if kept already; as its kind does, if new.
                ways: radio
                    .contacts
                    .iter()
                    .find(|c| c.key == key)
                    .map_or_else(|| Ways::of_kind(data[32]), |c| c.ways.clone()),
            };
            meshctl_fakes::say!(
                "contact {:?} kept{}",
                contact.name,
                if contact.flags & 1 == 0 {
                    ""
                } else {
                    ", a favourite"
                }
            );
            if let Some(known) = radio.contacts.iter_mut().find(|c| c.key == key) {
                *known = contact;
            } else if radio.contacts.len() < usize::from(MAX_CONTACTS) {
                radio.contacts.push(contact);
            } else {
                return error(3);
            }
            ok()
        }
        // RESET_PATH
        0x0d => match key_in(data).and_then(|k| radio.contacts.iter_mut().find(|c| c.key == k)) {
            Some(contact) => {
                contact.out_path_len = crate::radio::NO_PATH;
                meshctl_fakes::say!("path to {:?} forgotten", contact.name);
                ok()
            }
            None => error(2),
        },
        // REMOVE_CONTACT
        0x0f => {
            let Some(key) = key_in(data) else {
                return error(2);
            };
            let before = radio.contacts.len();
            radio.contacts.retain(|c| c.key != key);
            if radio.contacts.len() == before {
                return error(2);
            }
            meshctl_fakes::say!("contact removed");
            ok()
        }
        // Anything else, not known yet: as the firmware does a command it
        // lacks.
        other => {
            meshctl_fakes::say!("command 0x{other:02x} refused, not known yet");
            vec![vec![0x01, 1]]
        }
    }
}

/// A contact listing, GET_CONTACTS answered as the firmware answers it: its
/// start, saying how many the radio has, all of them, not those it lists;
/// then each contact changed since the time asked, one at a time, as its
/// loop sends them; and its end, with the newest change among those sent.
pub struct Listing {
    total: u32,
    pub contacts: std::collections::VecDeque<Vec<u8>>,
    pub newest: u32,
}

impl Listing {
    /// Its first frame.
    pub fn start(&self) -> Vec<Vec<u8>> {
        let mut start = vec![0x02];
        start.extend(self.total.to_le_bytes());
        vec![start]
    }

    /// Its last frame.
    pub fn end(&self) -> Vec<u8> {
        let mut end = vec![0x04];
        end.extend(self.newest.to_le_bytes());
        end
    }
}

/// The contacts listed for a GET_CONTACTS, as it asks: those changed since
/// a time, if it gives one.
/// How long it is down as it reboots: a companion on Wi-Fi back on it.
pub const REBOOT_DOWN: std::time::Duration = std::time::Duration::from_secs(5);

/// The radio's own telemetry, in Cayenne LPP, as the firmware tells it: on
/// its own channel, 1, its battery, in hundredths of a volt, and its
/// microcontroller's temperature, in tenths of a degree, as an ESP32's or
/// an nRF52's is; a Heltec V4 has no other sensor of its own.
fn own_telemetry(millivolts: u16) -> Vec<u8> {
    let mut data = vec![1, 116];
    data.extend((millivolts / 10).to_be_bytes());
    let tenths = 320 + i16::try_from(random(60)).unwrap_or(0);
    data.extend([1, 103]);
    data.extend(tenths.to_be_bytes());
    data
}

/// Reboots it, as the firmware does: what it queued, in memory, lost; its
/// contacts and settings, saved, kept.
fn reboot(radio: &mut Radio) {
    radio.going_down();
    meshctl_fakes::reboot(REBOOT_DOWN);
}

pub fn listing(radio: &Radio, data: &[u8]) -> Listing {
    let since = data
        .get(..4)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u32::from_le_bytes);
    let changed: Vec<&Contact> = radio
        .contacts
        .iter()
        .filter(|c| c.last_modified > since)
        .collect();
    Listing {
        total: u32::try_from(radio.contacts.len()).unwrap_or(u32::MAX),
        contacts: changed.iter().map(|c| contact(0x03, c)).collect(),
        newest: changed.iter().map(|c| c.last_modified).max().unwrap_or(0),
    }
}

#[cfg(test)]
mod older_clients {
    use super::for_version;

    #[test]
    fn a_message_goes_in_the_form_the_client_understands() {
        // A direct message, v3: code, SNR, two reserved, then the rest.
        let direct = vec![0x10, 40, 0, 0, 1, 2, 3];
        assert_eq!(for_version(direct.clone(), 3), direct);
        assert_eq!(for_version(direct, 1), vec![0x07, 1, 2, 3]);
        let channel = vec![0x11, 40, 0, 0, 5, 2, 0];
        assert_eq!(for_version(channel, 0), vec![0x08, 5, 2, 0]);
        // Anything else as it is.
        assert_eq!(for_version(vec![0x0a], 1), vec![0x0a]);
    }
}

#[cfg(test)]
mod as_the_firmware {
    use super::*;

    fn radio() -> (Mutex<Radio>, broadcast::Sender<Event>) {
        (Mutex::new(Radio::new()), broadcast::channel(64).0)
    }

    /// An ADD_UPDATE_CONTACT, its path two 2-byte hashes, and every field.
    fn add_contact(key: [u8; 32]) -> Vec<u8> {
        let mut frame = vec![0x09];
        frame.extend(key);
        frame.extend([1, 0b1010_0001, (1 << 6) | 2]);
        let mut path = [0u8; 64];
        path[..4].copy_from_slice(&[0xaa, 0xbb, 0xcc, 0xdd]);
        frame.extend(path);
        let mut name = [0u8; 32];
        name[..4].copy_from_slice(b"Kept");
        frame.extend(name);
        frame.extend(1_700_000_000u32.to_le_bytes());
        frame.extend(43_000_000i32.to_le_bytes());
        frame.extend((-8_000_000i32).to_le_bytes());
        frame.extend(1_700_000_123u32.to_le_bytes());
        frame
    }

    #[test]
    fn its_bluetooth_pin_is_six_digits_or_none_and_said_as_kept() {
        let (radio, events) = radio();
        let pin = |pin: u32| {
            let mut frame = vec![0x25];
            frame.extend(pin.to_le_bytes());
            answer(&frame, &radio, &events)[0].clone()
        };
        assert_eq!(pin(42), vec![0x01, 6]);
        assert_eq!(pin(654_321), vec![0x00]);
        let info = answer(&[0x16, 8], &radio, &events)[0].clone();
        assert_eq!(info[4..8], 654_321u32.to_le_bytes());
        assert_eq!(pin(0), vec![0x00]);
    }

    #[test]
    fn its_private_key_goes_out_and_in_unless_built_without() {
        let (radio, events) = radio();
        let was = crate::radio::me();
        let out = answer(&[0x17], &radio, &events)[0].clone();
        assert_eq!(out.len(), 65);
        assert_eq!(out[0], 0x0e);
        assert_eq!(out[33..], was);
        // Another's, and it is that one.
        let mut other = [7u8; 64];
        other[32..].copy_from_slice(&[0xab; 32]);
        let mut frame = vec![0x18];
        frame.extend(other);
        assert_eq!(answer(&frame, &radio, &events)[0], vec![0x00]);
        assert_eq!(crate::radio::me(), [0xab; 32]);
        // No key at all, refused.
        let mut zeros = vec![0x18];
        zeros.extend([0u8; 64]);
        assert_eq!(answer(&zeros, &radio, &events)[0], vec![0x01, 6]);
        radio.lock().unwrap().key_export = false;
        assert_eq!(answer(&[0x17], &radio, &events)[0], vec![0x0f]);
        assert_eq!(answer(&frame, &radio, &events)[0], vec![0x0f]);
        crate::radio::set_me(was);
    }

    #[tokio::test]
    async fn it_reboots_only_told_reboot_saying_nothing_its_queue_lost() {
        let (radio, events) = radio();
        radio.lock().unwrap().queued.push_back(vec![0x07]);
        // Bare, as the firmware takes it: a command it does not know.
        assert_eq!(answer(&[0x13], &radio, &events)[0][0], 0x01);
        assert!(meshctl_fakes::powered());
        assert!(answer(b"\x13reboot", &radio, &events).is_empty());
        assert!(!meshctl_fakes::powered());
        assert!(radio.lock().unwrap().queued.is_empty());
        assert!(meshctl_fakes::power_on());
        assert!(meshctl_fakes::powered());
    }

    #[tokio::test]
    async fn telemetry_is_told_of_the_radio_at_once_and_of_a_contact_asked() {
        let (radio, events) = radio();
        radio.lock().unwrap().battery_mv = Some(3_870);
        // Its own: at once, by its key, its battery and its temperature.
        let told = answer(&[0x27, 0, 0, 0], &radio, &events);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0][..2], [0x8b, 0]);
        // Its key, the first six bytes: not compared, as another test may
        // import another meanwhile.
        assert_eq!(told[0].len(), 2 + 6 + 4 + 4);
        assert_eq!(told[0][8..12], [1, 116, 0x01, 0x83]);
        assert_eq!(told[0][12..14], [1, 103]);
        // A contact's: sent, as a request is; one not kept, not found.
        let key = [0x43; 32];
        let ask = [&[0x27, 0, 0, 0][..], &key].concat();
        assert_eq!(answer(&ask, &radio, &events), error(2));
        answer(&add_contact(key), &radio, &events);
        let sent = answer(&ask, &radio, &events);
        assert_eq!(sent[0][0], 0x06);
        assert_eq!(sent[0].len(), 10);
    }

    #[tokio::test]
    async fn a_status_asked_the_old_way_is_told_by_the_start_of_its_key() {
        let (radio, events) = radio();
        let mut heard = events.subscribe();
        let key = [0x56; 32];
        let ask = [&[0x1b][..], &key].concat();
        // One not kept: not found.
        assert_eq!(answer(&ask, &radio, &events), error(2));
        answer(&add_contact(key), &radio, &events);
        {
            let mut radio = radio.lock().unwrap();
            let repeater = radio.keyed(&key).unwrap();
            repeater.kind = 2;
            repeater.ways = Ways::of_kind(2);
        }
        // Not logged in: sent, and nothing comes back.
        assert_eq!(answer(&ask, &radio, &events)[0][0], 0x06);
        answer(&[&[0x1a][..], &key].concat(), &radio, &events);
        while let Ok(Event::Push(frame)) = heard.try_recv() {
            assert_ne!(frame[0], 0x87);
        }
        // Logged in: its status, by the first six bytes of its key; its
        // figures as live, each time others.
        let sent = answer(&ask, &radio, &events);
        assert_eq!(sent[0][0], 0x06);
        assert_eq!(sent[0].len(), 10);
        let status = loop {
            if let Event::Push(frame) = heard.recv().await.unwrap()
                && frame[0] == 0x87
            {
                break frame;
            }
        };
        assert_eq!(status[..8], [&[0x87, 0][..], &key[..6]].concat());
        let repeater = radio.lock().unwrap().keyed(&key).unwrap().clone();
        assert_eq!(status.len() - 8, node_status(&repeater, false).len());
    }

    #[tokio::test]
    async fn a_login_flooded_to_a_repeater_comes_back_as_a_path_kept() {
        let (radio, events) = radio();
        let mut heard = events.subscribe();
        let key = [0x54; 32];
        answer(&add_contact(key), &radio, &events);
        {
            let mut radio = radio.lock().unwrap();
            let repeater = radio.keyed(&key).unwrap();
            repeater.kind = 2;
            repeater.ways = Ways::of_kind(2);
            repeater.out_path_len = crate::radio::NO_PATH;
        }
        let login = [&[0x1a][..], &key].concat();
        assert_eq!(answer(&login, &radio, &events)[0][..2], [0x06, 1]);
        // The way there kept at once: through two hops, two bytes each.
        let kept = radio.lock().unwrap().keyed(&key).unwrap().clone();
        assert_eq!(kept.out_path_len, 0x42);
        // Heard: the path back, flooded the other way round, to the radio
        // from it; the path told of; and the login taken.
        let mut next = async || match heard.recv().await.unwrap() {
            Event::Push(frame) => frame,
            _ => Vec::new(),
        };
        let back = next().await;
        assert_eq!(back[0], 0x88);
        let packet = raw::RawPacket::parse(&back[3..]).unwrap();
        assert_eq!(packet.payload_type, PAYLOAD_PATH);
        assert!(packet.flooded());
        assert_eq!(packet.path_len, 0x42);
        assert_eq!(packet.path[..2], kept.out_path[2..4]);
        assert_eq!(packet.path[2..4], kept.out_path[..2]);
        assert_eq!(packet.payload[..2], [me()[0], key[0]]);
        assert_eq!(next().await, [&[0x81][..], &key].concat());
        // Taken, saying a repeater's firmware level: 2, as it tells its
        // owner.
        let taken = next().await;
        assert_eq!(taken[0], 0x85);
        assert_eq!(taken.last(), Some(&2));
    }

    #[tokio::test]
    async fn a_repeater_sends_its_telemetry_to_one_let_in_to_read() {
        let (radio, events) = radio();
        let key = [0x52; 32];
        answer(&add_contact(key), &radio, &events);
        {
            let mut radio = radio.lock().unwrap();
            let repeater = radio.keyed(&key).unwrap();
            repeater.kind = 2;
            repeater.ways = Ways::of_kind(2);
            repeater.ways.read_only_password = "leer".into();
        }
        let subscribe = || {
            let mut frame = vec![0x32];
            frame.extend(key);
            frame.push(0x08);
            frame.extend([9, 8, 7, 0x86]);
            frame.extend(7200u16.to_le_bytes());
            // Its voltage, by a tenth of a volt.
            frame.extend([0, 4, 1, 116, 0, 10]);
            frame
        };
        let subscribed = |radio: &Mutex<Radio>| {
            radio
                .lock()
                .unwrap()
                .keyed(&key)
                .unwrap()
                .ways
                .subscription
                .clone()
        };
        // A guest, with its guests' password, none: nothing taken.
        let login = |password: &str| [&[0x1a][..], &key, password.as_bytes()].concat();
        answer(&login(""), &radio, &events);
        answer(&subscribe(), &radio, &events);
        assert_eq!(subscribed(&radio), None);
        // In to read: taken, for an hour at most, by its clock.
        answer(&login("leer"), &radio, &events);
        answer(&subscribe(), &radio, &events);
        let clock = radio.lock().unwrap().clock();
        let taken = subscribed(&radio).unwrap();
        assert_eq!(taken.tag, [9, 8, 7, 0x86]);
        assert!(taken.until <= clock + 3600 && taken.until + 5 >= clock + 3600);
        assert_eq!(taken.watched, vec![(1, 116, 0.1)]);
        // Read: sent the first time, by its tag; then not, as nothing moved
        // that far meanwhile.
        let pushes = crate::nodes::sensed_pushes(&mut radio.lock().unwrap());
        assert_eq!(pushes.len(), 1);
        assert_eq!(pushes[0].1[..6], [0x8c, 0, 9, 8, 7, 0x86]);
        assert_eq!(pushes[0].1[10..12], [1, 116]);
        assert!(crate::nodes::sensed_pushes(&mut radio.lock().unwrap()).is_empty());
        // Asked to stop: forgotten.
        let stop = [&[0x32][..], &key, &[0x09]].concat();
        answer(&stop, &radio, &events);
        assert_eq!(subscribed(&radio), None);
        // With no region to send it in, it takes none.
        radio.lock().unwrap().keyed(&key).unwrap().ways.regions = "*".into();
        answer(&subscribe(), &radio, &events);
        assert_eq!(subscribed(&radio), None);
    }

    #[test]
    fn a_companion_tells_what_it_shares_as_asked() {
        let (radio, events) = radio();
        let key = [0x43; 32];
        answer(&add_contact(key), &radio, &events);
        let mut radio = radio.lock().unwrap();
        let companion = radio.keyed(&key).unwrap();
        // As from the factory: nothing.
        assert_eq!(crate::nodes::companion_telemetry(companion, 0xff), None);
        // Its battery and its sensors: both, or its battery alone, as
        // asked; never without its battery.
        companion.ways.shares = 0x05;
        let told = crate::nodes::companion_telemetry(companion, 0xff).unwrap();
        assert_eq!(told[..2], [1, 116]);
        assert_eq!(told[4..6], [1, 103]);
        let battery = crate::nodes::companion_telemetry(companion, 0x01).unwrap();
        assert_eq!(battery.len(), 4);
        assert_eq!(crate::nodes::companion_telemetry(companion, 0x04), None);
        // Where it is, three bytes each.
        companion.ways.shares = 0x03;
        let placed = crate::nodes::companion_telemetry(companion, 0xff).unwrap();
        assert_eq!(placed[4..6], [1, 136]);
        assert_eq!(placed.len(), 4 + 2 + 9);
    }

    #[test]
    fn a_contact_is_kept_and_listed_byte_for_byte() {
        let (radio, events) = radio();
        let key = [0x77; 32];
        let added = add_contact(key);
        assert_eq!(answer(&added, &radio, &events), vec![vec![0x00]]);
        let radio = radio.lock().unwrap();
        let kept = radio.contacts.iter().find(|c| c.key == key).unwrap();
        assert_eq!(kept.out_path_len, (1 << 6) | 2);
        assert_eq!(kept.hops(), Some(2));
        // Listed as it came, but for its code: 0x03 for 0x09.
        let listed = contact(0x03, kept);
        assert_eq!(listed[1..], added[1..]);
    }

    #[test]
    fn a_listing_says_how_many_it_has_and_its_newest_sent() {
        let (radio, events) = radio();
        let (key, old) = ([0x77; 32], [0x41; 32]);
        answer(&add_contact(old), &radio, &events);
        answer(&add_contact(key), &radio, &events);
        let mut radio = radio.lock().unwrap();
        // Two: one changed long ago, the one added.
        radio
            .contacts
            .iter_mut()
            .find(|c| c.key == old)
            .unwrap()
            .last_modified = 1_600_000_000;
        // Changed since a while before the one added: only it listed, but
        // both counted, and its change the newest.
        let listed = listing(&radio, &1_700_000_000u32.to_le_bytes());
        assert_eq!(listed.contacts.len(), 1);
        assert_eq!(listed.start(), vec![vec![0x02, 2, 0, 0, 0]]);
        assert_eq!(
            listed.end(),
            [vec![0x04], 1_700_000_123u32.to_le_bytes().to_vec()].concat()
        );
        // None changed since: none listed, both counted, none the newest.
        let none = listing(&radio, &1_700_000_123u32.to_le_bytes());
        assert!(none.contacts.is_empty());
        assert_eq!(none.start(), vec![vec![0x02, 2, 0, 0, 0]]);
        assert_eq!(none.end(), vec![0x04, 0, 0, 0, 0]);
    }

    #[test]
    fn a_channel_text_is_plain_on_a_slot_there_is_and_cut() {
        let (radio, events) = radio();
        // Its echoes are a task's, and there is none to run them here.
        radio.lock().unwrap().echoes = false;
        let text = |kind: u8, slot: u8, text: &str| {
            let mut frame = vec![0x03, kind, slot];
            frame.extend(1_700_000_000u32.to_le_bytes());
            frame.extend(text.as_bytes());
            frame
        };
        assert_eq!(
            answer(&text(1, 0, "signed"), &radio, &events),
            vec![vec![0x01, 1]]
        );
        assert_eq!(
            answer(&text(0, 40, "too far"), &radio, &events),
            vec![vec![0x01, 2]]
        );
        // An empty slot, as the firmware has one: taken.
        assert_eq!(
            answer(&text(0, 39, "empty"), &radio, &events),
            vec![vec![0x00]]
        );
        let long = "x".repeat(300);
        assert_eq!(
            answer(&text(0, 0, &long), &radio, &events),
            vec![vec![0x00]]
        );
        let radio = radio.lock().unwrap();
        let (name, said, _) = radio.said.get(&0).unwrap();
        assert_eq!(name.len() + 2 + said.len(), MAX_TEXT_LEN);
    }

    #[test]
    fn its_wifi_is_applied_only_as_it_reboots_and_a_bare_reset_refused() {
        let (radio, events) = radio();
        let console = |line: &str| {
            let mut frame = vec![0x42];
            frame.extend(line.as_bytes());
            String::from_utf8(answer(&frame, &radio, &events)[0][1..].to_vec()).unwrap()
        };
        console("set wifi.ssid Casa");
        assert_eq!(console("get wifi.status"), "> disconnected");
        radio.lock().unwrap().going_down();
        assert_eq!(console("get wifi.status"), "> connected");
        console("set wifi.enabled 0");
        assert_eq!(console("get wifi.status"), "> connected");
        radio.lock().unwrap().going_down();
        assert_eq!(console("get wifi.status"), "> disconnected");
        // FACTORY_RESET without "reset", as the firmware: not known.
        assert_eq!(answer(&[0x33], &radio, &events)[0][0], 0x01);
    }
}

/// The console's Wi-Fi commands, as firmware 1.18.0 answers them: built
/// without it, as one it does not know. None for any other command.
fn wifi_console(radio: &mut Radio, command: &str) -> Option<String> {
    let ours = ["set wifi.", "get wifi."]
        .iter()
        .any(|start| command.starts_with(start));
    if !ours {
        return None;
    }
    let Some(wifi) = radio.wifi.as_mut() else {
        return Some("Unknown command".to_owned());
    };
    if let Some(ssid) = command.strip_prefix("set wifi.ssid ") {
        wifi.ssid = ssid.chars().take(32).collect();
        return Some(format!(
            "> wifi.ssid is now {} (set wifi.pwd too, then reboot)",
            wifi.ssid
        ));
    }
    if let Some(password) = command.strip_prefix("set wifi.pwd ") {
        wifi.password = password.chars().take(63).collect();
        return Some("> wifi.pwd updated (reboot to apply)".to_owned());
    }
    if let Some(enabled) = command.strip_prefix("set wifi.enabled ") {
        wifi.enabled = enabled.trim().parse::<i32>().unwrap_or(0) != 0;
        return Some(format!(
            "> wifi.enabled is now {} (reboot to apply)",
            u8::from(wifi.enabled)
        ));
    }
    Some(match command {
        "set wifi.clear" => {
            wifi.ssid.clear();
            wifi.password.clear();
            "> wifi config cleared (reboot to apply)".to_owned()
        }
        "get wifi.ssid" if wifi.ssid.is_empty() => "> (not set)".to_owned(),
        "get wifi.ssid" => format!("> {}", wifi.ssid),
        "get wifi.pwd" => format!("> {}", wifi.password),
        "get wifi.enabled" => format!("> {}", u8::from(wifi.enabled)),
        "get wifi.status" if wifi.connected() => "> connected".to_owned(),
        "get wifi.status" => "> disconnected".to_owned(),
        "get wifi.ip" if wifi.connected() => "> 192.168.1.77".to_owned(),
        "get wifi.ip" => "> (not connected)".to_owned(),
        _ => "Unknown command".to_owned(),
    })
}
