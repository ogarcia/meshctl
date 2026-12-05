// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Names for a crowd, Galician as its mesh is: a person's name, a real
//! town's, an adjective in English, two of them together, as people name
//! their nodes. Over fourteen hundred, none twice, with no numbers; the same
//! for the same index, and each where its town is.

use std::collections::HashSet;

/// A node of a crowd as named: its long name, its four letters, and where
/// it is about, in degrees.
pub struct Named {
    pub long: String,
    pub short: String,
    pub about: (f64, f64),
    /// Whether it is a landmark of its own, a repeater where it really is.
    pub landmark: bool,
    /// Whether it is a ship of the Culture: its name kept as it is, with
    /// nothing after it.
    pub ship: bool,
    /// Whether its name says its town: then it is about it, and nowhere
    /// else.
    pub town: bool,
}

/// Names of people, as in Galicia.
const PEOPLE: [&str; 20] = [
    "Uxía", "Xoán", "Antía", "Brais", "Iria", "Lois", "Sabela", "Breixo", "Noa", "Xiana", "Anxo",
    "Carme", "Duarte", "Martiño", "Icía", "Roi", "Xela", "Fiz", "Olalla", "Uxío",
];

/// Real towns, each where it is.
const TOWNS: [(&str, f64, f64); 24] = [
    ("A Coruña", 43.3623, -8.4115),
    ("Ourense", 42.3358, -7.8639),
    ("Pontevedra", 42.4310, -8.6444),
    ("Lugo", 43.0097, -7.5568),
    ("Vigo", 42.2406, -8.7207),
    ("Santiago", 42.8782, -8.5448),
    ("Ferrol", 43.4832, -8.2369),
    ("Arteixo", 43.3044, -8.5075),
    ("Betanzos", 43.2804, -8.2147),
    ("Carballo", 43.2131, -8.6911),
    ("Oleiros", 43.3333, -8.3167),
    ("Lalín", 42.6611, -8.1108),
    ("Monforte", 42.5214, -7.5139),
    ("Viveiro", 43.6617, -7.5947),
    ("Ribadeo", 43.5367, -7.0406),
    ("Cambados", 42.5144, -8.8136),
    ("Sanxenxo", 42.4000, -8.8072),
    ("Muros", 42.7756, -9.0603),
    ("Noia", 42.7850, -8.8878),
    ("Fisterra", 42.9050, -9.2636),
    ("Cee", 42.9558, -9.1886),
    ("Ortigueira", 43.6861, -7.8508),
    ("Mondoñedo", 43.4286, -7.3628),
    ("Ribadavia", 42.2881, -8.1428),
];

/// What one may call oneself, or one's town, in English.
const ADJECTIVES: [&str; 24] = [
    "Brave",
    "Quiet",
    "Swift",
    "Silent",
    "Bright",
    "Rusty",
    "Lucky",
    "Misty",
    "Salty",
    "Windy",
    "Sunny",
    "Wild",
    "Hidden",
    "Little",
    "Old",
    "Green",
    "Stormy",
    "Sleepy",
    "Steady",
    "Clever",
    "Rainy",
    "Golden",
    "Lonely",
    "Wandering",
];

/// Landmarks among the crowd, by index: repeaters where they really are,
/// one every four among the first fifty, for a crowd as the examples start
/// with to have them all.
const LANDMARKS: [(u32, &str, &str, f64, f64); 12] = [
    (3, "Hércules Tower", "HERC", 43.3859, -8.4065),
    (7, "Santiago Cathedral", "XACO", 42.8806, -8.5446),
    (11, "Farum Finisterrae", "FINI", 42.8823, -9.2719),
    (15, "Lucus Augusti", "LUCU", 43.0113, -7.5571),
    // At the monastery of Santa Cristina, over the Sil.
    (19, "Ribeira Sacra", "SACR", 42.4104, -7.5933),
    // Ourense's, over the Miño.
    (23, "Millennium Bridge", "MILE", 42.3452, -7.8725),
    // Its granaries by the sea, on the ría of Pontevedra.
    (27, "Combarro", "COMB", 42.4325, -8.7058),
    // Over the mouth of the Miño, at A Guarda.
    (31, "Santa Trega", "TREG", 41.8925, -8.8742),
    // The province of Pontevedra's highest, at Rodeiro.
    (35, "Monte Faro", "FARO", 42.6225, -7.9206),
    (39, "Cabeza de Manzaneda", "MANZ", 42.2633, -7.2617),
    // Galicia's highest, where Ourense meets León and Zamora.
    (43, "Pena Trevinca", "TREV", 42.2425, -6.7942),
    // Its pallozas, in Os Ancares.
    (47, "O Piornedo", "PIOR", 42.8336, -6.8811),
];

/// Ships of the Culture, as Iain M. Banks named them, that fit a node's
/// long name as firmware 2.8 keeps it (24 bytes): one here and there among
/// a crowd, by its index, a node as any other, about anywhere; and each, a
/// radio as it starts, with its own number, in hexspeak.
const SHIPS: [(u32, &str, &str, u32); 11] = [
    (13, "Problem Child", "PRCH", 0xbaad_f00d),
    (29, "So Much For Subtlety", "SMFS", 0xdead_beef),
    (61, "Just Testing", "JUST", 0xacce_55ed),
    (97, "Arbitrary", "ARBT", 0xd15e_a5e5),
    (131, "Sleeper Service", "SLPR", 0xfeed_face),
    (173, "Killing Time", "KILL", 0xdead_c0de),
    (211, "Zero Gravitas", "ZERO", 0xf005_ba11),
    (263, "Honest Mistake", "OOPS", 0xc0de_babe),
    (307, "Warm, Considering", "WARM", 0xcafe_babe),
    (349, "You Call This Clean?", "CLEN", 0x5ca1_ab1e),
    (401, "Little Rascal", "RSCL", 0xba5e_ba11),
];

/// A ship of the Culture's a radio is as it starts: its long name, its four
/// letters, and its number, a Meshtastic radio's node number and, eight
/// times over, a MeshCore radio's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ship {
    pub long: &'static str,
    pub short: &'static str,
    pub num: u32,
}

impl Ship {
    /// Its number as a MeshCore radio's key: its four bytes, eight times.
    pub fn key(&self) -> [u8; 32] {
        let mut key = [0; 32];
        for chunk in key.chunks_mut(4) {
            chunk.copy_from_slice(&self.num.to_be_bytes());
        }
        key
    }
}

fn ship(at: usize) -> Ship {
    let (_, long, short, num) = SHIPS[at];
    Ship { long, short, num }
}

/// A ship of the Culture's, picked at random: what a radio is as it starts,
/// named and numbered, unless its file says otherwise.
pub fn a_ship() -> Ship {
    ship(crate::random(SHIPS.len() as u64) as usize)
}

/// The ship a radio on a port always is, for one started stable: the same
/// every time, another on the next port.
pub fn ship_on(port: u16) -> Ship {
    ship(usize::from(port) % SHIPS.len())
}

/// The ship a node number is, if any.
pub fn ship_numbered(num: u32) -> Option<Ship> {
    (0..SHIPS.len()).map(ship).find(|s| s.num == num)
}

/// The ship a key is, if any.
pub fn ship_keyed(key: &[u8; 32]) -> Option<Ship> {
    (0..SHIPS.len()).map(ship).find(|s| s.key() == *key)
}

/// A node number at random, for a radio told to be one: none the firmware
/// keeps for itself (0 to 3, and everyone's), nor a ship's.
pub fn a_number() -> u32 {
    loop {
        let num = u32::try_from(crate::random(u64::from(u32::MAX))).unwrap_or(0);
        if num > 3 && num != u32::MAX && ship_numbered(num).is_none() {
            return num;
        }
    }
}

/// A key at random, for a MeshCore radio told to be one: none a ship's, nor
/// one a crowd's contacts start with (0xcc).
pub fn a_key() -> [u8; 32] {
    loop {
        let mut key = [0u8; 32];
        for byte in &mut key {
            *byte = u8::try_from(crate::random(256)).unwrap_or(0);
        }
        if key[0] != 0xcc && ship_keyed(&key).is_none() {
            return key;
        }
    }
}

/// A name at random, as a crowd's nodes are named, for a radio told to be
/// one: never a landmark's or a ship's, nor one `taken`.
pub fn a_name(taken: &HashSet<String>) -> Named {
    loop {
        let index = u32::try_from(crate::random(MANY as u64)).unwrap_or(0);
        let named = chosen(index, taken);
        if !named.landmark && !named.ship && !taken.contains(&named.long) {
            return named;
        }
    }
}

/// What a radio's file asks to be at random as it starts, `[fake] random`:
/// its `id` (a MeshCore radio's key), its `name`, or both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AtRandom {
    pub id: bool,
    pub name: bool,
}

impl AtRandom {
    /// As its file lists them; none other.
    pub fn listed(list: &[String]) -> Result<Self, String> {
        let mut out = Self::default();
        for one in list {
            match one.as_str() {
                "id" => out.id = true,
                "name" => out.name = true,
                other => return Err(format!("fake.random: {other}? id or name")),
            }
        }
        Ok(out)
    }

    /// As its file lists them, for its export; none if neither.
    pub fn list(self) -> Option<Vec<&'static str>> {
        let list: Vec<&str> = [("id", self.id), ("name", self.name)]
            .into_iter()
            .filter_map(|(what, on)| on.then_some(what))
            .collect();
        (!list.is_empty()).then_some(list)
    }
}

/// A step through each way of naming, and where it starts, one to one with
/// its size (sharing no factor with it), about its golden section, for
/// those one after the other not to look alike: by 299 through the 480
/// pairs of names and towns, and of adjectives and names, by 355 through
/// the 576 of adjectives and towns.
const STEPS: [(usize, usize); 3] = [(299, 0), (355, 137), (299, 211)];

/// The pair a way takes at its turn `at`: its `k`th, in a step that goes
/// through all its pairs before any again.
fn pair(way: usize, at: usize, size: usize) -> usize {
    let (step, start) = STEPS[way];
    ((at % size) * step + start) % size
}

/// How many names there are, none twice: the three ways taken in turn,
/// as many times as the smallest of them has pairs.
pub const MANY: usize = 3 * min(
    PEOPLE.len() * TOWNS.len(),
    min(
        ADJECTIVES.len() * TOWNS.len(),
        ADJECTIVES.len() * PEOPLE.len(),
    ),
);

const fn min(a: usize, b: usize) -> usize {
    if a < b { a } else { b }
}

/// The name of a crowd's node, by its index; past [`MANY`], over again
/// with its index after it.
pub fn named(index: u32) -> Named {
    named_but(index, &HashSet::new())
}

/// The name of a crowd's node, by its index, but one a node there has
/// already, `taken` (the radio's own among them): a landmark or a ship of
/// that name is named as any other node in its place, and such a name taken
/// too has a number after it, the first free.
pub fn named_but(index: u32, taken: &HashSet<String>) -> Named {
    let mut named = chosen(index, taken);
    if taken.contains(&named.long) {
        let base = named.long.clone();
        named.long = (2..)
            .map(|n| format!("{base} {n}"))
            .find(|long| !taken.contains(long))
            .unwrap_or(base);
    }
    named
}

/// The name of a crowd's node, by its index: a landmark's or a ship's not
/// taken, or else as the crowd names any other.
fn chosen(index: u32, taken: &HashSet<String>) -> Named {
    if let Some((_, long, short, lat, lon)) = LANDMARKS
        .iter()
        .find(|l| l.0 == index && !taken.contains(l.1))
    {
        return Named {
            long: (*long).into(),
            short: (*short).into(),
            about: (*lat, *lon),
            landmark: true,
            ship: false,
            town: true,
        };
    }
    if let Some((_, long, short, _)) = SHIPS.iter().find(|s| s.0 == index && !taken.contains(s.1)) {
        // About anywhere, as one with no town in its name.
        let town = TOWNS[(index as usize * 7 + 5) % TOWNS.len()];
        return Named {
            long: (*long).into(),
            short: (*short).into(),
            about: (town.1, town.2),
            landmark: false,
            ship: true,
            town: false,
        };
    }
    let i = index as usize;
    // Three ways, taken in turn; within each, all its pairs before any is
    // taken again.
    let way = i % 3;
    let at = i / 3;
    let (first, second, town) = match way {
        0 => {
            let k = pair(0, at, PEOPLE.len() * TOWNS.len());
            let town = TOWNS[k % TOWNS.len()];
            (PEOPLE[k / TOWNS.len()], town.0, town)
        }
        1 => {
            let k = pair(1, at, ADJECTIVES.len() * TOWNS.len());
            let town = TOWNS[k % TOWNS.len()];
            (ADJECTIVES[k / TOWNS.len()], town.0, town)
        }
        _ => {
            let k = pair(2, at, ADJECTIVES.len() * PEOPLE.len());
            // One with no town in its name lives in any, as it falls.
            let town = TOWNS[(k * 7 + 5) % TOWNS.len()];
            (ADJECTIVES[k / PEOPLE.len()], PEOPLE[k % PEOPLE.len()], town)
        }
    };
    let mut long = format!("{first} {second}");
    if i >= MANY {
        long = format!("{long} {}", i / MANY + 1);
    }
    let last = second.rsplit(' ').next().unwrap_or(second);
    Named {
        long,
        short: format!("{}{}", letters(first), letters(last)),
        about: (town.1, town.2),
        landmark: false,
        ship: false,
        town: way != 2,
    }
}

/// A word's first two letters, as a short name has them: capitals, no
/// accents.
fn letters(word: &str) -> String {
    word.chars()
        .map(|c| match c {
            'á' | 'Á' => 'A',
            'é' | 'É' => 'E',
            'í' | 'Í' => 'I',
            'ó' | 'Ó' => 'O',
            'ú' | 'Ú' => 'U',
            'ñ' | 'Ñ' => 'N',
            c => c.to_ascii_uppercase(),
        })
        .take(2)
        .collect()
}

/// Where a node is, about its town: up to `km` from it, as `fraction`
/// gives two numbers from 0 to 1, always the same for the same node.
pub fn near(about: (f64, f64), km: f64, angle: f64, far: f64) -> (f64, f64) {
    let angle = angle * std::f64::consts::TAU;
    let km = far.sqrt() * km;
    (
        about.0 + km * angle.sin() / 111.32,
        about.1 + km * angle.cos() / (111.32 * about.0.to_radians().cos()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_is_named_twice() {
        let names: HashSet<String> = (0..MANY as u32 + 50).map(|i| named(i).long).collect();
        assert_eq!(names.len(), MANY + 50);
    }

    #[test]
    fn the_landmarks_are_there() {
        assert_eq!(named(3).long, "Hércules Tower");
        assert!(named(3).landmark);
        assert_eq!(named(11).long, "Farum Finisterrae");
        // All within the crowd the examples start with.
        assert!(LANDMARKS.iter().all(|l| l.0 < 50));
        assert_eq!(
            (0..50).filter(|i| named(*i).landmark).count(),
            LANDMARKS.len()
        );
    }

    #[test]
    fn ships_go_among_the_crowd_but_the_radios_own() {
        assert_eq!(named(13).long, "Problem Child");
        assert_eq!(named(13).short, "PRCH");
        assert!(named(13).ship && !named(13).landmark && !named(13).town);
        // The radio's own name: not a ship of it, but a node as any other.
        let taken = HashSet::from(["Problem Child".to_owned()]);
        let own = named_but(13, &taken);
        assert_ne!(own.long, "Problem Child");
        assert!(!own.ship);
        assert_eq!(named_but(29, &taken).long, "So Much For Subtlety");
        // As firmware 2.8 keeps a long name, whole.
        assert!(SHIPS.iter().all(|s| s.1.len() <= 24 && s.2.len() == 4));
        // Apart from the landmarks.
        assert!(SHIPS.iter().all(|s| LANDMARKS.iter().all(|l| l.0 != s.0)));
    }

    #[test]
    fn a_stable_radio_is_the_same_ship_on_the_same_port() {
        assert_eq!(ship_on(4403), ship_on(4403));
        assert_ne!(ship_on(4403), ship_on(4404));
        assert_eq!(ship_on(0), ship(0));
    }

    #[test]
    fn a_radio_is_named_after_any_ship() {
        let picked: HashSet<&str> = (0..500).map(|_| a_ship().long).collect();
        assert!(picked.len() > 5, "{picked:?}");
        assert!(picked.iter().all(|long| SHIPS.iter().any(|s| s.1 == *long)));
    }

    #[test]
    fn a_name_a_node_has_already_is_not_given_again() {
        // A landmark a scenario brings: a node as any other in its place,
        // where its name says.
        let taken = HashSet::from(["Hércules Tower".to_owned()]);
        let there = named_but(3, &taken);
        assert!(!there.landmark && there.town);
        assert_ne!(there.long, "Hércules Tower");
        // A name as the crowd gives any, taken by hand: a number after it.
        let taken = HashSet::from(["Uxía A Coruña".to_owned()]);
        assert_eq!(named_but(0, &taken).long, "Uxía A Coruña 2");
        let taken = HashSet::from(["Uxía A Coruña".to_owned(), "Uxía A Coruña 2".to_owned()]);
        assert_eq!(named_but(0, &taken).long, "Uxía A Coruña 3");
    }

    #[test]
    fn names_fit_a_meshcore_contact_with_its_kind() {
        // 32 bytes with its NUL; " Repeater" the longest added.
        for i in 0..MANY as u32 {
            let named = named(i);
            assert!(named.long.len() + " Repeater".len() < 32, "{}", named.long);
            assert_eq!(named.short.chars().count(), 4, "{}", named.long);
        }
    }

    #[test]
    fn short_names_are_as_one_would_pick() {
        let named = named(0);
        assert_eq!(named.long, "Uxía A Coruña");
        assert_eq!(named.short, "UXCO");
    }

    #[test]
    fn each_ship_is_numbered_its_own_and_keyed_so() {
        let ships: Vec<Ship> = (0..SHIPS.len()).map(ship).collect();
        let nums: HashSet<u32> = ships.iter().map(|s| s.num).collect();
        assert_eq!(nums.len(), ships.len());
        assert!(ships.iter().all(|s| s.num > 3 && s.num != u32::MAX));
        let deadbeef = ship_numbered(0xdead_beef).unwrap();
        assert_eq!(deadbeef.long, "So Much For Subtlety");
        assert_eq!(&deadbeef.key()[..6], &[0xde, 0xad, 0xbe, 0xef, 0xde, 0xad]);
        assert_eq!(ship_keyed(&deadbeef.key()), Some(deadbeef));
        // Never a crowd's contact's, on MeshCore.
        assert!(ships.iter().all(|s| s.key()[0] != 0xcc));
        // At random, none of them.
        assert!((0..200).all(|_| ship_numbered(a_number()).is_none()));
        assert!((0..50).all(|_| a_key()[0] != 0xcc));
        let named = a_name(&HashSet::new());
        assert!(!named.landmark && !named.ship && named.short.chars().count() <= 4);
    }

    #[test]
    fn what_is_at_random_is_listed_as_given() {
        let both = AtRandom::listed(&["id".into(), "name".into()]).unwrap();
        assert_eq!(
            both,
            AtRandom {
                id: true,
                name: true
            }
        );
        assert_eq!(both.list(), Some(vec!["id", "name"]));
        assert_eq!(AtRandom::listed(&[]).unwrap().list(), None);
        assert!(AtRandom::listed(&["key".into()]).is_err());
    }
}
