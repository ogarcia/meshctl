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
/// a crowd, by its index, a node as any other, about anywhere.
const SHIPS: [(u32, &str, &str); 11] = [
    (13, "Problem Child", "PRCH"),
    (29, "So Much For Subtlety", "SMFS"),
    (61, "Just Testing", "JUST"),
    (97, "Arbitrary", "ARBT"),
    (131, "Sleeper Service", "SLPR"),
    (173, "Killing Time", "KILL"),
    (211, "Zero Gravitas", "ZERO"),
    (263, "Honest Mistake", "OOPS"),
    (307, "Warm, Considering", "WARM"),
    (349, "You Call This Clean?", "CLEN"),
    (401, "Little Rascal", "RSCL"),
];

/// A ship of the Culture's, its long name and its four letters, picked at
/// random: what a radio is named as it starts, unless its file names it.
pub fn a_ship() -> (&'static str, &'static str) {
    let (_, long, short) = SHIPS[crate::random(SHIPS.len() as u64) as usize];
    (long, short)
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
    if let Some((_, long, short)) = SHIPS.iter().find(|s| s.0 == index && !taken.contains(s.1)) {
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
    fn a_radio_is_named_after_any_ship() {
        let picked: HashSet<&str> = (0..500).map(|_| a_ship().0).collect();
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
}
