// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What can be done to the radio, as the control port, the API and a node's
//! file's `start` take it: each line `control` does.

use crate::radio::MAX_CONTACTS;
use meshctl_fakes::actions::{Action, Arg, Kind};

const SLOT: Arg = Arg::new("slot", Kind::Slot, "The channel's slot, 0 to 7.");
const ON_OFF: Kind = Kind::Choice {
    values: &["on", "off"],
};

pub const ACTIONS: &[Action] = &[
    Action {
        name: "hear",
        help: "Someone writes that on a channel, as MeshCore clients do, `NAME: text`: the one \
               named, or anyone.",
        args: &[
            SLOT,
            Arg::optional("name", Kind::Text, "Who writes; anyone, left out.").joined("|"),
            Arg::new("text", Kind::Text, "What they write."),
        ],
    },
    Action {
        name: "dm",
        help: "Ana writes to the radio directly.",
        args: &[Arg::new("text", Kind::Text, "What she writes.")],
    },
    Action {
        name: "react",
        help: "Someone reacts to the latest said on a channel, as MeshCore One does.",
        args: &[SLOT, Arg::new("emoji", Kind::Word, "The reaction.")],
    },
    Action {
        name: "dmreact",
        help: "Ana reacts to the latest between her and the radio.",
        args: &[Arg::new("emoji", Kind::Word, "The reaction.")],
    },
    Action {
        name: "post",
        help: "Someone posts in Sala Coruña: Ana, or someone the radio does not know, by turns.",
        args: &[Arg::new("text", Kind::Text, "What they post.")],
    },
    Action {
        name: "room",
        help: "Sala Coruña listed but not found to log in to; saying nothing to a wrong password; \
               or letting them in to read.",
        args: &[Arg::new(
            "room",
            Kind::Choice {
                values: &["missing", "strict", "open"],
            },
            "Missing, strict or open.",
        )],
    },
    Action {
        name: "advert",
        help: "A node not known before advertises, flooded, and the radio takes it as the firmware \
               does: told of, added, in place of the oldest, or full.",
        args: &[Arg::optional(
            "kind",
            Kind::Choice {
                values: &["chat", "repeater", "room", "sensor"],
            },
            "Its kind; a companion, left out.",
        )],
    },
    Action {
        name: "crowd",
        help: "Many contacts about A Coruña, as many as asked for and the radio has room for; the \
               same for the same number. The link drops to have them read; 0, none.",
        args: &[Arg::new(
            "contacts",
            Kind::Integer {
                min: 0,
                max: MAX_CONTACTS as i64,
            },
            "How many.",
        )],
    },
    Action {
        name: "trace",
        help: "Someone else's trace heard going by, raw, along Monte, Torre and Monte again.",
        args: &[],
    },
    Action {
        name: "answers",
        help: "Whether pings come back and requests are answered.",
        args: &[Arg::new("answers", ON_OFF, "On or off.")],
    },
    Action {
        name: "busy",
        help: "The channel that much busier than it was, as the radio's airtime says; 0, as it was.",
        args: &[Arg::new(
            "percent",
            Kind::Integer { min: 0, max: 95 },
            "How much busier, in percent.",
        )],
    },
    Action {
        name: "battery",
        help: "The radio's battery at that voltage, as it says when asked: 4200 or more, as on USB; \
               under 2000, as with none it can measure. random, a little different each time.",
        args: &[Arg::new(
            "millivolts",
            Kind::Word,
            "Its voltage, in millivolts; or random.",
        )],
    },
    Action {
        name: "echoes",
        help: "Whether repeaters are heard passing on what the radio sends on a channel.",
        args: &[Arg::new("echoes", ON_OFF, "On or off.")],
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
