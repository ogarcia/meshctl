// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What can be done to a radio, declared once: each action by name, with
//! its arguments, each of a kind, and what it does. The table makes the
//! control port's usage, checks what an action is given, from the API or
//! from a node's file, and writes it as the control port's line, which the
//! radio then does as it does any line: one way to do each thing.

use serde::Serialize;
use serde_json::{Map, Value};

/// What can be done to a radio.
#[derive(Debug, Serialize)]
pub struct Action {
    pub name: &'static str,
    /// What it does.
    pub help: &'static str,
    pub args: &'static [Arg],
}

/// One of an action's arguments.
#[derive(Debug, Serialize)]
pub struct Arg {
    pub name: &'static str,
    pub kind: Kind,
    /// Whether it may be left out.
    pub optional: bool,
    pub help: &'static str,
    /// Written right before the next, after this, rather than a word of its
    /// own, as a MeshCore channel message's sender before its text.
    #[serde(skip)]
    pub joined: Option<&'static str>,
}

/// What an argument is.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    /// A channel's slot, 0 to 7.
    Slot,
    /// A whole number between these, both included.
    Integer { min: i64, max: i64 },
    /// A number between these, both included.
    Decimal { min: f64, max: f64 },
    /// One of these words.
    Choice { values: &'static [&'static str] },
    /// A word: no spaces.
    Word,
    /// Text, spaces and all: only the last argument.
    Text,
}

impl Arg {
    /// One that must be given.
    pub const fn new(name: &'static str, kind: Kind, help: &'static str) -> Self {
        Self {
            name,
            kind,
            optional: false,
            help,
            joined: None,
        }
    }

    /// One that may be left out.
    pub const fn optional(name: &'static str, kind: Kind, help: &'static str) -> Self {
        Self {
            name,
            kind,
            optional: true,
            help,
            joined: None,
        }
    }

    /// Written before the next with `with` between them.
    pub const fn joined(mut self, with: &'static str) -> Self {
        self.joined = Some(with);
        self
    }

    /// As usage shows it.
    fn shown(&self) -> String {
        let what = match self.kind {
            Kind::Choice { values } => values.join("|"),
            _ => format!("<{}>", self.name),
        };
        let what = match self.joined {
            Some(with) => format!("{what}{with}"),
            None => what,
        };
        if self.optional {
            format!("[{what}]")
        } else {
            what
        }
    }

    /// A value given for it, as a word of the line; or what is wrong with it.
    fn word(&self, value: &Value) -> Result<String, String> {
        let wrong = |what: &str| format!("{}: {what}", self.name);
        match self.kind {
            Kind::Slot => match value.as_i64() {
                Some(slot) if (0..8).contains(&slot) => Ok(slot.to_string()),
                _ => Err(wrong("a slot, 0 to 7")),
            },
            Kind::Integer { min, max } => match value.as_i64() {
                Some(n) if (min..=max).contains(&n) => Ok(n.to_string()),
                _ => Err(wrong(&format!("a whole number, {min} to {max}"))),
            },
            Kind::Decimal { min, max } => match value.as_f64() {
                Some(n) if (min..=max).contains(&n) => Ok(n.to_string()),
                _ => Err(wrong(&format!("a number, {min} to {max}"))),
            },
            Kind::Choice { values } => match value.as_str() {
                Some(word) if values.contains(&word) => Ok(word.to_owned()),
                _ => Err(wrong(&format!("one of {}", values.join(", ")))),
            },
            Kind::Word => match value {
                Value::String(word) if !word.is_empty() && !word.contains(char::is_whitespace) => {
                    Ok(word.clone())
                }
                Value::Number(n) => Ok(n.to_string()),
                _ => Err(wrong("a word, with no spaces")),
            },
            Kind::Text => match value.as_str() {
                Some(text) if !text.contains('\n') => Ok(text.to_owned()),
                _ => Err(wrong("text, on one line")),
            },
        }
    }
}

impl Action {
    /// As usage shows it.
    pub fn usage(&self) -> String {
        let mut usage = self.name.to_owned();
        let mut glued = false;
        for arg in self.args {
            if !glued {
                usage.push(' ');
            }
            usage.push_str(&arg.shown());
            glued = arg.joined.is_some();
        }
        usage
    }

    /// The control port's line for it, with what it is given, by name; or
    /// what is wrong with that.
    pub fn line(&self, given: &Map<String, Value>) -> Result<String, String> {
        if let Some(unknown) = given
            .keys()
            .find(|key| !self.args.iter().any(|arg| arg.name == *key))
        {
            return Err(format!("{}: takes no {unknown}", self.name));
        }
        let mut line = self.name.to_owned();
        let mut glued = false;
        let mut left_out = None;
        for arg in self.args {
            let value = given.get(arg.name).filter(|value| !value.is_null());
            let Some(value) = value else {
                if !arg.optional {
                    return Err(format!("{}: needs {}", self.name, arg.name));
                }
                if arg.joined.is_none() {
                    left_out.get_or_insert(arg.name);
                }
                continue;
            };
            if let Some(gap) = left_out {
                return Err(format!("{}: {} needs {gap} given too", self.name, arg.name));
            }
            if !glued {
                line.push(' ');
            }
            line.push_str(&arg.word(value)?);
            if let Some(with) = arg.joined {
                line.push_str(with);
            }
            glued = arg.joined.is_some();
        }
        Ok(line)
    }
}

/// The control port's lines for the actions a node's file has done as the
/// radio starts, each a table with its `action` and what it is given; or
/// what is wrong with one of them.
pub fn lines(actions: &[Action], start: &[toml::Table]) -> Result<Vec<String>, String> {
    start
        .iter()
        .enumerate()
        .map(|(at, table)| {
            let wrong = |what: String| format!("fake.start[{at}]: {what}");
            let mut given = table.clone();
            let name = match given.remove("action") {
                Some(toml::Value::String(name)) => name,
                _ => return Err(wrong("needs its action, by name".into())),
            };
            let action = find(actions, &name).ok_or_else(|| wrong(format!("no action {name}")))?;
            let given = match serde_json::to_value(toml::Value::Table(given)) {
                Ok(Value::Object(given)) => given,
                _ => return Err(wrong(format!("{name}: not what it takes"))),
            };
            action.line(&given).map_err(wrong)
        })
        .collect()
}

/// An action of these, by name.
pub fn find<'a>(actions: &'a [Action], name: &str) -> Option<&'a Action> {
    actions.iter().find(|action| action.name == name)
}

/// What a line it does not know is answered with: the lines it does.
pub fn usage(actions: &[Action]) -> String {
    let lines: Vec<String> = actions.iter().map(Action::usage).collect();
    format!("commands: {}", lines.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ACTIONS: &[Action] = &[
        Action {
            name: "hear",
            help: "Someone writes on a channel.",
            args: &[
                Arg::new("slot", Kind::Slot, "The channel's slot."),
                Arg::optional("name", Kind::Text, "Who writes.").joined("|"),
                Arg::new("text", Kind::Text, "What."),
            ],
        },
        Action {
            name: "advert",
            help: "A node advertises.",
            args: &[Arg::optional(
                "kind",
                Kind::Choice {
                    values: &["chat", "repeater"],
                },
                "Its kind.",
            )],
        },
        Action {
            name: "move",
            help: "Somewhere else.",
            args: &[
                Arg::new(
                    "lat",
                    Kind::Decimal {
                        min: -90.0,
                        max: 90.0,
                    },
                    "Latitude.",
                ),
                Arg::new(
                    "lon",
                    Kind::Decimal {
                        min: -180.0,
                        max: 180.0,
                    },
                    "Longitude.",
                ),
            ],
        },
        Action {
            name: "drop",
            help: "The link drops.",
            args: &[],
        },
    ];

    fn line(name: &str, given: Value) -> Result<String, String> {
        find(ACTIONS, name)
            .unwrap()
            .line(given.as_object().unwrap())
    }

    #[test]
    fn usage_says_each_action_as_the_control_port_takes_it() {
        assert_eq!(
            usage(ACTIONS),
            "commands: hear <slot> [<name>|]<text>, advert [chat|repeater], move <lat> <lon>, drop"
        );
    }

    #[test]
    fn what_an_action_is_given_is_its_line() {
        assert_eq!(
            line("hear", json!({"slot": 2, "text": "hola"})).unwrap(),
            "hear 2 hola"
        );
        assert_eq!(
            line(
                "hear",
                json!({"slot": 2, "name": "Ana", "text": "hola a todos"})
            )
            .unwrap(),
            "hear 2 Ana|hola a todos"
        );
        assert_eq!(line("advert", json!({})).unwrap(), "advert");
        assert_eq!(
            line("advert", json!({"kind": "repeater"})).unwrap(),
            "advert repeater"
        );
        assert_eq!(
            line("move", json!({"lat": 43.36, "lon": -8.41})).unwrap(),
            "move 43.36 -8.41"
        );
        assert_eq!(line("drop", json!({})).unwrap(), "drop");
    }

    #[test]
    fn a_files_start_is_lines() {
        let file: toml::Table = toml::from_str(
            r#"
[[start]]
action = "advert"
kind = "chat"

[[start]]
action = "drop"
"#,
        )
        .unwrap();
        let start: Vec<toml::Table> = file["start"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_table().unwrap().clone())
            .collect();
        assert_eq!(lines(ACTIONS, &start).unwrap(), ["advert chat", "drop"]);
        let wrong: toml::Table = toml::from_str("action = \"fly\"").unwrap();
        assert!(
            lines(ACTIONS, &[wrong])
                .unwrap_err()
                .contains("fake.start[0]: no action fly")
        );
    }

    #[test]
    fn what_an_action_is_given_wrong_is_said() {
        assert!(
            line("hear", json!({"text": "hola"}))
                .unwrap_err()
                .contains("slot")
        );
        assert!(
            line("hear", json!({"slot": 9, "text": "hola"}))
                .unwrap_err()
                .contains("0 to 7")
        );
        assert!(
            line("hear", json!({"slot": 1, "text": "a\nb"}))
                .unwrap_err()
                .contains("one line")
        );
        assert!(
            line("advert", json!({"kind": "toaster"}))
                .unwrap_err()
                .contains("chat, repeater")
        );
        assert!(
            line("move", json!({"lat": 91, "lon": 0}))
                .unwrap_err()
                .contains("lat")
        );
        assert!(
            line("drop", json!({"now": true}))
                .unwrap_err()
                .contains("now")
        );
    }
}
