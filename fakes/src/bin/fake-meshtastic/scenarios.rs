// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The scenarios the radio can have set up, as the API and a node's file's
//! `start` take them: each line `control` does. Each brings what it needs,
//! its own nodes among it, and counts on nothing the radio has. And the
//! commands of its own, which `control` does too, at once.

use meshctl_fakes::scenarios::{Arg, Kind, Scenario, Undo};

pub const SCENARIOS: &[Scenario] = &[];

/// What the radio can be had do at once, as commands: each a line
/// `control` does, as a scenario is, but no story and no undo.
pub const COMMANDS: &[Scenario] = &[
    Scenario {
        name: "crowd",
        help: "Many nodes heard all over Galicia, each about the town it is named after, of \
               every role and hop count, none \
               answering; the same for the same number, in place of a crowd before. The \
               link drops to have them read; 0, none.",
        args: &[Arg::new(
            "nodes",
            Kind::Integer {
                min: 0,
                max: crate::crowd::MOST as i64,
            },
            "How many.",
        )],
        undo: Undo::No("a command"),
    },
    Scenario {
        name: "telemetry",
        help: "The radio tells its clients its own device telemetry and how it hears the \
               mesh, as it does now and then; or a node tells its own, now, or over the \
               last so many hours (as 24h), stable, the same each time, or at random; \
               or now, as given in its place: battery=42 voltage=3.9 channel_utilization=5 \
               air_util_tx=1 uptime=3600 temperature=21.5 humidity=60 pressure=1013, \
               each kind only if one of its values is.",
        args: &[
            Arg::optional(
                "node",
                Kind::Node,
                "Whose; the radio's, if none or its own (now only).",
            ),
            Arg::optional(
                "hours",
                Kind::Word,
                "How far back, as 24h or 3d; now, if none; or a value, as battery=42.",
            ),
            Arg::optional(
                "how",
                Kind::Text,
                "stable, the same each time, or random; stable, if none; or more values.",
            ),
        ],
        undo: Undo::No("a command"),
    },
    Scenario {
        name: "position",
        help: "A node tells where it is: where it was, or where it is said to be now, \
               which it keeps.",
        args: &[
            Arg::new("node", Kind::Node, "Who."),
            Arg::optional(
                "lat",
                Kind::Decimal {
                    min: -90.0,
                    max: 90.0,
                },
                "Its latitude.",
            ),
            Arg::optional(
                "lon",
                Kind::Decimal {
                    min: -180.0,
                    max: 180.0,
                },
                "Its longitude.",
            ),
            Arg::optional(
                "alt",
                Kind::Integer {
                    min: -500,
                    max: 9000,
                },
                "Its altitude, in metres.",
            ),
        ],
        undo: Undo::No("a command"),
    },
    Scenario {
        name: "waypoint",
        help: "A node shares a waypoint on a channel: its options first (icon=🤝, radius= in \
               metres, expire= as 1h, locked, notify=enter|exit|both, \
               box=south,west,north,east), then its name and, after a |, its description. \
               Undone with its scenario, deleted for everyone by whoever shared it.",
        args: &[
            Arg::new("slot", Kind::Slot, "The channel's slot, 0 to 7."),
            Arg::new("node", Kind::Node, "Who shares it."),
            Arg::new(
                "lat",
                Kind::Decimal {
                    min: -90.0,
                    max: 90.0,
                },
                "Its latitude.",
            ),
            Arg::new(
                "lon",
                Kind::Decimal {
                    min: -180.0,
                    max: 180.0,
                },
                "Its longitude.",
            ),
            Arg::new(
                "name",
                Kind::Text,
                "Its options, its name, and | its description.",
            ),
        ],
        undo: Undo::No("a command"),
    },
    Scenario {
        name: "heartbeat",
        help: "A Store & Forward router's heartbeat, and its statistics if asked.",
        args: &[
            Arg::new("node", Kind::Node, "The router."),
            Arg::optional(
                "stats",
                Kind::Choice { values: &["stats"] },
                "Its statistics too.",
            ),
        ],
        undo: Undo::No("a command"),
    },
    Scenario {
        name: "trace",
        help: "A node traces its way to the radio, as a traceroute: through the nodes given, \
               or one the radio hears at each hop on the way, a hop not known where it hears \
               none; the radio's clients hear it.",
        args: &[
            Arg::new("node", Kind::Node, "Who traces."),
            Arg::optional("via", Kind::Nodes, "The nodes on the way, in order."),
        ],
        undo: Undo::No("a command"),
    },
    Scenario {
        name: "traceroute",
        help: "The radio traces a node, as when a client asks it to: the node's answer, the \
               way there and back as its route, route_back and way_back say, through MQTT if \
               it is heard so, given to the radio's clients when it comes; none if it does \
               not answer.",
        args: &[Arg::new("node", Kind::Node, "Whom it traces.")],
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
        include_str!("../../../scenarios/meshtastic/chat.toml"),
    ),
    (
        "past.toml",
        include_str!("../../../scenarios/meshtastic/past.toml"),
    ),
    (
        "dms.toml",
        include_str!("../../../scenarios/meshtastic/dms.toml"),
    ),
    (
        "waypoints.toml",
        include_str!("../../../scenarios/meshtastic/waypoints.toml"),
    ),
    (
        "history.toml",
        include_str!("../../../scenarios/meshtastic/history.toml"),
    ),
    (
        "storeforward.toml",
        include_str!("../../../scenarios/meshtastic/storeforward.toml"),
    ),
    (
        "lab.toml",
        include_str!("../../../scenarios/meshtastic/lab.toml"),
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::control;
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
        radio.lock().unwrap().nodes.clear();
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
            if matches!(scenario.undo, Undo::Yes(_)) {
                let undone = crate::control::undo(&radio, &events, run);
                assert!(!undone.contains("nothing"), "{line}: {undone}");
            }
        }
    }

    /// The names in each slot, as the radio tells them.
    fn names(fake: &Arc<dyn meshctl_fakes::api::Fake>) -> Vec<String> {
        fake.channels(false)
            .iter()
            .map(|channel| match channel["role"].as_str() {
                Some("DISABLED") => String::new(),
                _ => channel["settings"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            })
            .collect()
    }

    #[tokio::test]
    async fn lab_brings_its_channels_and_takes_back_only_those_as_left() {
        let _ = meshctl_fakes::stories::load(STORIES, None);
        let (events, _kept) = broadcast::channel(4096);
        let fake: Arc<dyn meshctl_fakes::api::Fake> = Arc::new(crate::api::Api {
            radio: Arc::new(Mutex::new(Radio::new())),
            events,
            ports: (0, None),
        });
        // From the factory, the primary alone.
        assert_eq!(names(&fake), ["", "", "", "", "", "", "", ""]);
        let (run, said) = meshctl_fakes::stories::set_up(&fake, "lab");
        assert!(said.starts_with("6 channels, 4 nodes"), "{said}");
        assert_eq!(
            names(&fake),
            [
                "",
                "Iberia",
                "Galicia",
                "ACoruña",
                "Lugo",
                "Ourense",
                "Pontevedra",
                ""
            ]
        );
        let iberia = &fake.channels(true)[1];
        assert_eq!(iberia["role"], "SECONDARY");
        assert_eq!(iberia["settings"]["psk"], "AQ==");
        // One changed since, kept as it is.
        fake.set_channel(2, json!({"settings": {"name": "Mine", "psk": "AQ=="}}))
            .unwrap();
        let said = meshctl_fakes::stories::undo(fake.as_ref(), run.unwrap());
        assert!(said.starts_with("5 channels freed"), "{said}");
        assert_eq!(names(&fake), ["", "", "Mine", "", "", "", "", ""]);
        // With few slots free, those it fits, and said so.
        for slot in 3..7 {
            fake.set_channel(slot, json!({"settings": {"name": "Taken", "psk": "AQ=="}}))
                .unwrap();
        }
        let (run, said) = meshctl_fakes::stories::set_up(&fake, "lab");
        assert!(
            said.starts_with("2 channels, 4 nodes brought, 4 not"),
            "{said}"
        );
        assert_eq!(names(&fake)[1], "Iberia");
        assert_eq!(names(&fake)[7], "Galicia");
        meshctl_fakes::stories::undo(fake.as_ref(), run.unwrap());
        assert_eq!(names(&fake)[1], "");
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
