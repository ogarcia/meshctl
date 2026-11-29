// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What can be done to the radio, as the control port, the API and a node's
//! file's `start` take it: each line `control` does.

use meshctl_fakes::actions::{Action, Arg, Kind};

const SLOT: Arg = Arg::new("slot", Kind::Slot, "The channel's slot, 0 to 7.");
const ON_OFF: Kind = Kind::Choice {
    values: &["on", "off"],
};

pub const ACTIONS: &[Action] = &[
    Action {
        name: "hear",
        help: "The neighbour sends that on a channel.",
        args: &[SLOT, Arg::new("text", Kind::Text, "What it says.")],
    },
    Action {
        name: "past",
        help: "Messages on a channel heard over the last year and more, in their order.",
        args: &[SLOT],
    },
    Action {
        name: "chat",
        help: "Messages on a channel that come every way: directly, through hops, through MQTT; \
               after a client wrote, a reply to its last text and reactions to it.",
        args: &[SLOT],
    },
    Action {
        name: "dms",
        help: "Nodes that say who they are and write to the radio directly.",
        args: &[],
    },
    Action {
        name: "fill",
        help: "Every slot a channel, and the link dropped to have them read.",
        args: &[],
    },
    Action {
        name: "twin",
        help: "The channel in one slot copied into another, as another app may leave it.",
        args: &[
            Arg::new("from", Kind::Slot, "The slot copied."),
            Arg::new("to", Kind::Slot, "The slot it goes in."),
        ],
    },
    Action {
        name: "off",
        help: "The channel in a slot switched off.",
        args: &[Arg::new(
            "slot",
            Kind::Integer { min: 1, max: 7 },
            "The channel's slot, 1 to 7: the primary stays.",
        )],
    },
    Action {
        name: "crowd",
        help: "Many nodes heard about Madrid, at every distance, role and hop count; the same for \
               the same number. The link drops to have them read; 0, none.",
        args: &[Arg::new(
            "nodes",
            Kind::Integer {
                min: 0,
                max: crate::crowd::MOST as i64,
            },
            "How many.",
        )],
    },
    Action {
        name: "own",
        help: "The radio tells its clients its own device telemetry and how it hears the mesh.",
        args: &[],
    },
    Action {
        name: "place",
        help: "The neighbour says where it is, as when asked.",
        args: &[],
    },
    Action {
        name: "move",
        help: "The neighbour somewhere else, as its position says.",
        args: &[
            Arg::new(
                "lat",
                Kind::Decimal {
                    min: -90.0,
                    max: 90.0,
                },
                "Its latitude, in degrees.",
            ),
            Arg::new(
                "lon",
                Kind::Decimal {
                    min: -180.0,
                    max: 180.0,
                },
                "Its longitude, in degrees.",
            ),
        ],
    },
    Action {
        name: "status",
        help: "The neighbour says that of itself, as its status message; with no text, nothing.",
        args: &[Arg::optional("text", Kind::Text, "Its status.")],
    },
    Action {
        name: "waypoints",
        help: "Waypoints shared on a channel by the neighbour and the repeater: one open, fenced by a \
               circle; one locked, fenced by a box; one that expires in an hour.",
        args: &[SLOT],
    },
    Action {
        name: "unwaypoint",
        help: "A waypoint deleted for everyone by whoever shared it.",
        args: &[Arg::new("id", Kind::Word, "Its id, in hex.")],
    },
    Action {
        name: "history",
        help: "The neighbour's telemetry and signal over the last so many hours, for charts.",
        args: &[Arg::new(
            "hours",
            Kind::Integer { min: 1, max: 8760 },
            "How many hours back.",
        )],
    },
    Action {
        name: "storeforward",
        help: "The repeater heard as a Store & Forward router: its heartbeat and its statistics.",
        args: &[],
    },
    Action {
        name: "answers",
        help: "How the neighbour answers: always within one to six seconds; sometimes, four times \
               in ten not at all and otherwise within up to 26 seconds; or never.",
        args: &[Arg::new(
            "how",
            Kind::Choice {
                values: &["always", "sometimes", "never"],
            },
            "How.",
        )],
    },
    Action {
        name: "limits",
        help: "Whether the neighbour keeps from answering too often.",
        args: &[Arg::new("limits", ON_OFF, "On or off.")],
    },
    Action {
        name: "admin",
        help: "Whether the neighbour takes the radio's key as an admin key.",
        args: &[Arg::new(
            "key",
            Kind::Choice {
                values: &["allow", "deny"],
            },
            "Allowed or denied.",
        )],
    },
    Action {
        name: "firmware",
        help: "Whether the neighbour's firmware is one from before status messages.",
        args: &[Arg::new(
            "firmware",
            Kind::Choice {
                values: &["old", "new"],
            },
            "Old or new.",
        )],
    },
    Action {
        name: "drop",
        help: "The link to every client drops, which reads it all anew.",
        args: &[],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::control;
    use crate::radio::Radio;
    use meshctl_fakes::actions::Kind;
    use serde_json::{Map, Value, json};
    use std::sync::Mutex;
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
        }
    }

    #[tokio::test]
    async fn every_action_is_one_the_radio_does() {
        let radio = Mutex::new(Radio::new());
        let (events, _kept) = broadcast::channel(4096);
        for action in ACTIONS {
            let given: Map<String, Value> = action
                .args
                .iter()
                .map(|arg| (arg.name.to_owned(), sample(arg.kind)))
                .collect();
            let line = action.line(&given).unwrap();
            let said = control(&line, &radio, &events);
            assert!(
                !said.starts_with("usage") && !said.starts_with("commands"),
                "{line}: {said}"
            );
        }
    }
}
