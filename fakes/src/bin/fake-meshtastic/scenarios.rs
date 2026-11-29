// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The scenarios the radio can have set up, as the API and a node's file's
//! `start` take them: each line `control` does. Each brings what it needs,
//! its own nodes among it, and counts on nothing the radio has. And the
//! commands of its own, which `control` does too, at once.

use meshctl_fakes::scenarios::{Arg, Kind, Scenario, Undo};

const SLOT: Arg = Arg::new("slot", Kind::Slot, "The channel's slot, 0 to 7.");

pub const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "chat",
        help: "Five nodes of its own talk on a channel, a message every 1.5 s, as \
               messages come every way: one heard directly, one through a hop, one three \
               hops of three, one two of seven, one through MQTT; after a client wrote, \
               the first answers its last text, and two react to it.",
        args: &[SLOT],
        undo: Undo::Yes("its five nodes, and what they said, from the radio's conversations"),
    },
    Scenario {
        name: "past",
        help: "A node of its own heard on a channel over the last year and more, in its \
               order, as days for a conversation to show.",
        args: &[SLOT],
        undo: Undo::Yes("its node, and what it said"),
    },
    Scenario {
        name: "dms",
        help: "Nine nodes of their own, some with long names, say who they are and write \
               to the radio directly.",
        args: &[],
        undo: Undo::Yes("its nine nodes, and what they wrote"),
    },
    Scenario {
        name: "waypoints",
        help: "Two nodes of its own share three waypoints on a channel, as the apps share \
               them: one open to all, fenced by a circle; one locked to who shared it, \
               fenced by a box; one that expires in an hour.",
        args: &[SLOT],
        undo: Undo::Yes(
            "its waypoints, deleted for everyone by whoever shared them, and its nodes",
        ),
    },
    Scenario {
        name: "history",
        help: "A weather station of its own, its telemetry and signal over the last so \
               many hours, as heard then, for charts to show.",
        args: &[Arg::new(
            "hours",
            Kind::Integer { min: 1, max: 8760 },
            "How many hours back.",
        )],
        undo: Undo::Yes("its node; what it sent, its clients keep"),
    },
    Scenario {
        name: "storeforward",
        help: "A Store & Forward router of its own: its heartbeat and its statistics.",
        args: &[],
        undo: Undo::Yes("its node"),
    },
];

/// What the radio can be had do at once, as commands: each a line
/// `control` does, as a scenario is, but no story and no undo.
pub const COMMANDS: &[Scenario] = &[
    Scenario {
        name: "crowd",
        help: "Many nodes heard about Madrid, at every distance, role and hop count, none \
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
               last so many hours (as 24h), stable, the same each time, or at random.",
        args: &[
            Arg::optional("node", Kind::Node, "Whose; the radio's, if none."),
            Arg::optional(
                "hours",
                Kind::Word,
                "How far back, as 24h or 3d; now, if none.",
            ),
            Arg::optional(
                "how",
                Kind::Choice {
                    values: &["stable", "random"],
                },
                "The same each time, or at random; stable, if none.",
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
               or the nearer ones, as many as it is hops away; the radio's clients hear it.",
        args: &[
            Arg::new("node", Kind::Node, "Who traces."),
            Arg::optional("via", Kind::Nodes, "The nodes on the way, in order."),
        ],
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
pub const STORIES: &[(&str, &str)] = &[];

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
}
