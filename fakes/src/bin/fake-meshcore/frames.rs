// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The frames the radio sends its clients, made, and what is read from
//! theirs.

use crate::radio::{Contact, MAX_CHANNELS, MAX_CONTACTS, Radio, me};
use meshctl_core::meshcore::raw;
use meshctl_fakes::random;

/// A fixed field: the text, cut or padded with zeros to `len`.
pub fn field(text: &str, len: usize) -> Vec<u8> {
    let mut field = vec![0u8; len];
    let bytes = text.as_bytes();
    let n = bytes.len().min(len);
    field[..n].copy_from_slice(&bytes[..n]);
    field
}

pub fn self_info(radio: &Radio) -> Vec<u8> {
    let mut frame = vec![0x05, 1, radio.tx_power.cast_unsigned(), 22];
    frame.extend(me());
    frame.extend(radio.lat.to_le_bytes());
    frame.extend(radio.lon.to_le_bytes());
    frame.extend([
        radio.multi_acks,
        radio.location_policy,
        radio.telemetry,
        u8::from(radio.manual_add),
    ]);
    frame.extend(radio.frequency.to_le_bytes());
    frame.extend(radio.bandwidth.to_le_bytes());
    frame.extend([radio.spreading_factor, radio.coding_rate]);
    frame.extend(radio.name.as_bytes());
    frame
}

pub fn device_info(radio: &Radio) -> Vec<u8> {
    let mut frame = vec![
        0x0d,
        14,
        u8::try_from(MAX_CONTACTS / 2).unwrap_or(0),
        MAX_CHANNELS,
    ];
    // The BLE pin, as kept.
    frame.extend(radio.ble_pin.to_le_bytes());
    frame.extend(field("23 Nov 2026", 12));
    // A model of those it could be, as the panel shows it.
    frame.extend(field(&radio.model, 40));
    frame.extend(field(&radio.firmware, 20));
    // Repeat (v9+) and the path's hash size, less one (v10+).
    frame.extend([u8::from(radio.repeat), radio.path_hash_mode]);
    frame
}

/// An error, by the firmware's code: 1 unsupported, 2 not found, 6 an
/// illegal argument.
pub fn error(code: u8) -> Vec<Vec<u8>> {
    vec![vec![0x01, code]]
}

pub fn ok() -> Vec<Vec<u8>> {
    vec![vec![0x00]]
}

pub fn u32_in(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at + 4)?
        .try_into()
        .ok()
        .map(u32::from_le_bytes)
}

pub fn i32_in(data: &[u8], at: usize) -> Option<i32> {
    data.get(at..at + 4)?
        .try_into()
        .ok()
        .map(i32::from_le_bytes)
}

/// A contact, as listed (0x03) or as pushed when first heard (0x8a).
pub fn contact(code: u8, contact: &Contact) -> Vec<u8> {
    let mut frame = vec![code];
    frame.extend(contact.key);
    // Its path out as kept, as the firmware gives it back.
    frame.extend([contact.kind, contact.flags, contact.out_path_len]);
    frame.extend(contact.out_path);
    frame.extend(field(&contact.name, 32));
    frame.extend(contact.last_advert.to_le_bytes());
    frame.extend(contact.lat.to_le_bytes());
    frame.extend(contact.lon.to_le_bytes());
    frame.extend(contact.last_modified.to_le_bytes());
    frame
}

pub fn channel_info(index: u8, name: &str, secret: &[u8; 16]) -> Vec<u8> {
    let mut frame = vec![0x12, index];
    frame.extend(field(name, 32));
    frame.extend(secret);
    frame
}

/// Bytes in hex, to say them.
pub fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A whole key, from a command's bytes.
pub fn key_in(data: &[u8]) -> Option<[u8; 32]> {
    data.get(..32)?.try_into().ok()
}

/// The first four bytes of a key, as a room's post names its author by.
pub fn key_prefix(key: &[u8; 32]) -> [u8; 4] {
    [key[0], key[1], key[2], key[3]]
}

pub fn direct_message_at(from: &Contact, at: u32, text: &str) -> Vec<u8> {
    let snr = i8::try_from(20 + random(20)).unwrap_or(0);
    let mut frame = vec![0x10, snr.cast_unsigned(), 0, 0];
    frame.extend(&from.key[..6]);
    frame.extend([from.out_path_len, 0]);
    frame.extend(at.to_le_bytes());
    frame.extend(text.as_bytes());
    frame
}

/// MeshCore One's hash of a message, which its reactions name it by: the
/// first 40 bits of the SHA-256 of its text and its sender's clock, in
/// lowercase Crockford base32.
pub fn reaction_hash(text: &str, at: u32) -> String {
    use sha2::{Digest, Sha256};
    const BASE32: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let digest = Sha256::new()
        .chain_update(text.trim_matches([' ', '\t']).as_bytes())
        .chain_update(at.to_le_bytes())
        .finalize();
    let bits = digest[..5]
        .iter()
        .fold(0u64, |acc, b| (acc << 8) | u64::from(*b));
    (0..8)
        .rev()
        .map(|i| BASE32[usize::try_from((bits >> (i * 5)) & 0x1f).unwrap_or(0)] as char)
        .collect()
}

/// A channel message, in the newer form: its sender only in its text; as
/// heard, its SNR in dB and its packet's path length byte, as the firmware
/// gives them (its hash size in the top two bits, its hops in the rest).
pub fn channel_message(
    slot: u8,
    at: u32,
    sender: &str,
    text: &str,
    snr: i8,
    path_len: u8,
) -> Vec<u8> {
    let snr = snr.saturating_mul(4);
    let mut frame = vec![0x11, snr.cast_unsigned(), 0, 0, slot, path_len, 0];
    frame.extend(at.to_le_bytes());
    frame.extend(format!("{sender}: {text}").as_bytes());
    frame
}

/// A response to a request, as the firmware types its payload.
pub const PAYLOAD_RESPONSE: u8 = 0x01;
/// A path sent back, as the firmware types its payload.
pub const PAYLOAD_PATH: u8 = 0x08;

/// A packet heard from a contact, raw, as the radio logs it before what
/// it says comes of it: straight, by the way known to it, its path used up
/// on the way; or flooded, through two hops made up, if none is known.
/// Addressed to the radio from it by a byte of each key, `sealed` bytes
/// sealed standing as bytes made up from `seed`; an ACK, its four bytes.
pub fn heard_from(from: &Contact, payload_type: u8, seed: &[u8], sealed: usize) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let (route, hops, snr, rssi) = match from.hops() {
        Some(0) => (raw::ROUTE_DIRECT, 0, 9, -78),
        Some(_) => (raw::ROUTE_DIRECT, 0, 4, -97),
        None => (raw::ROUTE_FLOOD, 2, 3, -101),
    };
    let mut packet = vec![(payload_type << 2) | route, 0x40 | hops];
    if hops == 2 {
        packet.extend(&crate::radio::key(0x52)[..2]);
        packet.extend(&crate::radio::key(0x55)[..2]);
    }
    if payload_type == raw::PAYLOAD_ACK {
        packet.extend(seed.iter().take(4));
    } else {
        packet.extend([me()[0], from.key[0]]);
        let digest = Sha256::digest(seed);
        // Its MAC, then what is sealed, in blocks of 16.
        packet.extend((0..2 + sealed.div_ceil(16) * 16).map(|i| digest[i % 32]));
    }
    rx_log(snr, rssi, &packet)
}

/// A packet heard, raw, as the radio logs it: its SNR in quarters of a dB,
/// its RSSI, and the packet.
pub fn rx_log(snr: i8, rssi: i8, packet: &[u8]) -> Vec<u8> {
    let mut frame = vec![0x88, (snr * 4).cast_unsigned(), rssi.cast_unsigned()];
    frame.extend(packet);
    frame
}

/// A flooded packet, its path the hashes of those it went through, two
/// bytes each; in a region by its key, if given.
pub fn flooded(
    payload_type: u8,
    hops: &[[u8; 32]],
    region: Option<&[u8; 16]>,
    payload: &[u8],
) -> Vec<u8> {
    let route = if region.is_some() {
        raw::ROUTE_TRANSPORT_FLOOD
    } else {
        raw::ROUTE_FLOOD
    };
    let mut packet = vec![(payload_type << 2) | route];
    if let Some(key) = region {
        packet.extend(raw::transport_code(key, payload_type, payload).to_le_bytes());
        packet.extend([0, 0]);
    }
    packet.push(0x40 | u8::try_from(hops.len()).unwrap_or(0));
    for hop in hops {
        packet.extend(&hop[..2]);
    }
    packet.extend(payload);
    packet
}

/// The key of a region, by its name: the start of the SHA-256 of `#name`.
pub fn region_key(name: &str) -> [u8; 16] {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("#{name}").as_bytes());
    digest[..16].try_into().unwrap_or_default()
}
