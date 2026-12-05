// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A crowd: many contacts the radio keeps, up to as many as it has room
//! for, for the list of nodes and the map to show many, and the radio to be
//! full. Made the same for the same number, so that what is seen once is
//! seen again.

use crate::radio::made_path;
use crate::radio::{Contact, Ways};
use meshctl_fakes::names::{named_but, near};

/// How far from its town a contact is, at most, in kilometres: each is
/// about the town it is named after, all over Galicia.
const SPREAD_KM: f64 = 8.0;

/// A number made of a contact's index and what it is for, always the same
/// for the same two: chance, but the same each time.
fn mix(index: u32, what: u32) -> u32 {
    let mut x = index.wrapping_mul(0x9e37_79b9) ^ what.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297a_2d39);
    x ^ (x >> 15)
}

/// A fraction from 0 to 1, as `mix`.
fn fraction(index: u32, what: u32) -> f64 {
    f64::from(mix(index, what)) / f64::from(u32::MAX)
}

/// How long ago a contact last advertised, in seconds: most within the
/// day, some days or weeks ago, a few longer ago than a month.
fn age(index: u32) -> u32 {
    let within = |most: u32| mix(index, 2) % most.max(1);
    match mix(index, 1) % 100 {
        0..40 => within(3 * 3_600),
        40..70 => 3 * 3_600 + within(21 * 3_600),
        70..85 => 86_400 + within(6 * 86_400),
        85..95 => 7 * 86_400 + within(23 * 86_400),
        _ => 30 * 86_400 + within(30 * 86_400),
    }
}

/// A key of its own for each, as random as a real one looks, the same
/// for the same index: none of a thousand shares its first four bytes,
/// which meshctl numbers a MeshCore node by, with another.
fn key_of(index: u32) -> [u8; 32] {
    crate::radio::seeded_key(&format!("crowd {index}"))
}

/// The crowd's contacts, `count` of them, as heard by the radio's clock at
/// `at`: six in ten companions, a quarter repeaters, the rest sensors and
/// rooms; most where they say, one in ten nowhere, at any distance, a path
/// known to most.
/// None is named as a contact the radio has, or itself, `taken`.
pub fn crowd(count: u32, at: u32, taken: &std::collections::HashSet<String>) -> Vec<Contact> {
    (0..count)
        .map(|i| {
            let named = named_but(i, taken);
            // A landmark is a repeater, where it really is.
            let kind = if named.landmark {
                2
            } else {
                match mix(i, 6) % 20 {
                    0..12 => 1,
                    12..17 => 2,
                    17..19 => 4,
                    _ => 3,
                }
            };
            let name = match kind {
                _ if named.landmark || named.ship => named.long,
                2 => format!("{} Repeater", named.long),
                3 => format!("{} Room", named.long),
                4 => format!("{} Sensor", named.long),
                _ => named.long,
            };
            let (lat, lon) = if named.landmark {
                named.about
            } else if mix(i, 3).is_multiple_of(10) {
                (0.0, 0.0)
            } else {
                near(named.about, SPREAD_KM, fraction(i, 4), fraction(i, 5))
            };
            #[allow(clippy::cast_possible_truncation)]
            let (lat, lon) = ((lat * 1e6).round() as i32, (lon * 1e6).round() as i32);
            let heard = at.saturating_sub(age(i));
            let hops = u8::try_from(mix(i, 7) % 5)
                .ok()
                .and_then(|n| n.checked_sub(1));
            Contact {
                key: key_of(i),
                kind,
                flags: 0,
                // No path known to one in five; up to three hops to the rest.
                out_path_len: made_path(hops).0,
                out_path: made_path(hops).1,
                name,
                last_advert: heard,
                lat,
                lon,
                // Changed when last heard, as the firmware marks it: what
                // meshctl takes for when it was heard.
                last_modified: heard,
                // Heard, all of them, but none answers.
                ways: Ways {
                    answers: false,
                    crowd: true,
                    ..Ways::of_kind(kind)
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn made_up_keys_look_random_and_none_shares_its_first_four_bytes() {
        let keys: Vec<[u8; 32]> = (0..1_000)
            .map(key_of)
            .chain((0..1_000).map(|n| crate::radio::seeded_key(&format!("made {n}"))))
            .chain((1..1_000).map(|n| crate::radio::seeded_key(&format!("advert {n}"))))
            .collect();
        let numbers: HashSet<[u8; 4]> = keys.iter().map(|k| [k[0], k[1], k[2], k[3]]).collect();
        assert_eq!(numbers.len(), keys.len());
        // Their first bytes, what apps colour a node by, all over.
        let firsts: HashSet<u8> = keys.iter().map(|k| k[0]).collect();
        assert!(firsts.len() > 200, "{}", firsts.len());
        // The same every time.
        assert_eq!(key_of(7), key_of(7));
    }
}
