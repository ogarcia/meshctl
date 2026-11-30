// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The scenarios the radio can have set up, as the API and a node's file's
//! `start` take them: each line `control` does. Each brings what it needs
//! and counts on nothing the radio keeps. And the commands of its own,
//! which `control` does too, at once.

use crate::radio::MAX_CONTACTS;
use meshctl_fakes::scenarios::{Arg, Kind, Scenario, Undo};

pub const SCENARIOS: &[Scenario] = &[];

/// What the radio can be had do at once, as commands: each a line
/// `control` does, as a scenario is, but no story and no undo.
pub const COMMANDS: &[Scenario] = &[
    Scenario {
        name: "advert",
        help: "A node not known before advertises, flooded, and the radio takes it as the \
               firmware does: told of, added, in place of the oldest, or full.",
        args: &[Arg::optional(
            "kind",
            Kind::Choice {
                values: &["chat", "repeater", "room", "sensor"],
            },
            "Its kind; a companion, left out.",
        )],
        undo: Undo::No("a command"),
    },
    Scenario {
        name: "crowd",
        help: "Many contacts all over Galicia, each about the town it is named after, as many as asked for and the radio has room \
               for, none answering; the same for the same number, in place of a crowd \
               before. The link drops to have them read; 0, none.",
        args: &[Arg::new(
            "contacts",
            Kind::Integer {
                min: 0,
                max: MAX_CONTACTS as i64,
            },
            "How many.",
        )],
        undo: Undo::No("a command"),
    },
    Scenario {
        name: "trace",
        help: "Someone else's trace heard going by, raw, along the repeaters given, three \
               made up if none.",
        args: &[Arg::optional(
            "via",
            Kind::Nodes,
            "The repeaters it goes along, in order.",
        )],
        undo: Undo::No("a command"),
    },
    Scenario {
        name: "drop",
        help: "The link to every client drops, which reads it all anew.",
        args: &[],
        undo: Undo::No("a command"),
    },
];

/// The scenarios it brings as files, each its name and its text, as one
/// in a directory would be.
pub const STORIES: &[(&str, &str)] = &[
    (
        "chat.toml",
        include_str!("../../../scenarios/meshcore/chat.toml"),
    ),
    (
        "lab.toml",
        include_str!("../../../scenarios/meshcore/lab.toml"),
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::{control, undo};
    use crate::radio::Radio;
    use serde_json::{Map, Value, json};
    use std::sync::{Arc, Mutex};
    use tokio::sync::broadcast;

    /// Something an argument of a kind takes.
    fn sample(kind: Kind) -> Value {
        match kind {
            Kind::Slot => json!(1),
            Kind::Integer { min, .. } => json!(min.max(1)),
            Kind::Decimal { min, max } => json!((min + max) / 2.0),
            Kind::Choice { values } => json!(values[0]),
            Kind::Word => json!("1"),
            Kind::Text => json!("hola"),
            // None the radio is told of: said so, not done.
            Kind::Node => json!("!0badcafe"),
            Kind::Nodes => json!(""),
        }
    }

    #[tokio::test]
    async fn every_scenario_is_one_the_radio_sets_up_and_undoes() {
        let radio = Arc::new(Mutex::new(Radio::new()));
        let (events, _kept) = broadcast::channel(4096);
        // With nothing of its own: a scenario counts on nothing.
        {
            let mut radio = radio.lock().unwrap();
            radio.contacts.clear();
            // Contacts it adds by itself, of every kind, as many hops away.
            radio.manual_add = false;
            radio.autoadd = (31, 0);
        }
        for (run, scenario) in SCENARIOS.iter().chain(COMMANDS).enumerate() {
            let given: Map<String, Value> = scenario
                .args
                .iter()
                .map(|arg| (arg.name.to_owned(), sample(arg.kind)))
                .collect();
            let line = scenario.line(&given).unwrap();
            let run = u32::try_from(run).unwrap() + 1;
            let said = control(&line, &radio, &events, run);
            assert!(
                !said.starts_with("usage") && !said.starts_with("commands"),
                "{line}: {said}"
            );
            // What it says comes in its time: chat's, after a while.
            if scenario.name == "chat" {
                tokio::time::sleep(std::time::Duration::from_millis(1_700)).await;
            }
            if matches!(scenario.undo, Undo::Yes(_)) {
                let undone = undo(&radio, &events, run);
                assert!(!undone.contains("nothing"), "{line}: {undone}");
            }
        }
    }

    #[test]
    fn every_scenario_file_reads_and_does_what_the_radio_does() {
        for (file, text) in STORIES {
            let lines = meshctl_fakes::stories::check(text)
                .unwrap_or_else(|wrong| panic!("{file}: {wrong}"));
            for line in lines {
                let word = line.split_whitespace().next().unwrap_or_default();
                assert!(
                    meshctl_fakes::commands::known(word) || COMMANDS.iter().any(|c| c.name == word),
                    "{file}: {line}"
                );
            }
        }
    }
}
