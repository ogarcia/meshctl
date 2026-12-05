// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The scenarios a radio can have set up, declared once: each by name, with
//! its arguments, each of a kind, what it sets up and whether it can be
//! undone. The table checks what one is given, from the API or a node's
//! file, and writes it as the line the radio does: one way to do each.
//! A scenario brings what it needs; what it brings is marked as its run's,
//! for undoing it to take away.

use serde::Serialize;
use serde_json::{Map, Value};
use std::sync::{LazyLock, Mutex};

/// The scenarios set up and not undone, and the next run's id.
static RUNS: LazyLock<Mutex<(u32, Vec<Run>)>> = LazyLock::new(|| Mutex::new((0, Vec::new())));

fn runs_kept() -> std::sync::MutexGuard<'static, (u32, Vec<Run>)> {
    RUNS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A new run's id.
pub fn next_run() -> u32 {
    let mut kept = runs_kept();
    kept.0 += 1;
    kept.0
}

/// Keeps a run, to undo later.
pub fn keep(run: Run) {
    runs_kept().1.push(run);
}

/// The runs kept, the oldest first.
pub fn runs() -> Vec<Run> {
    runs_kept().1.clone()
}

/// Takes a run, to undo it.
pub fn take(id: u32) -> Option<Run> {
    let mut kept = runs_kept();
    let at = kept.1.iter().position(|run| run.id == id)?;
    Some(kept.1.remove(at))
}

/// Sets up a scenario, by its line, as `act` does it; kept, if it can be
/// undone. Its run's id, if kept, and what it did.
pub fn set_up(
    scenarios: &[Scenario],
    line: &str,
    act: impl FnOnce(&str, u32) -> String,
) -> (Option<u32>, String) {
    let name = line.split_whitespace().next().unwrap_or_default();
    let id = next_run();
    let said = act(line, id);
    let undoable = find(scenarios, name).is_some_and(|s| matches!(s.undo, Undo::Yes(_)));
    if !undoable {
        return (None, said);
    }
    keep(Run {
        id,
        scenario: name.to_owned(),
        line: line.to_owned(),
        at: crate::now(),
        said: said.clone(),
    });
    (Some(id), said)
}

/// A scenario a radio can have set up.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Scenario {
    pub name: &'static str,
    /// What it sets up, or what happens.
    pub help: &'static str,
    pub args: &'static [Arg],
    pub undo: Undo,
}

/// Whether a scenario can be undone.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "can", content = "what", rename_all = "snake_case")]
pub enum Undo {
    /// Yes: what undoing it takes away.
    Yes(&'static str),
    /// No: why not, as of what happens and is gone.
    No(&'static str),
}

/// A scenario set up, as the radio keeps it until it is undone: what was
/// asked, when, and what came of it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Run {
    /// Its id, which what it brought is marked with.
    pub id: u32,
    pub scenario: String,
    /// What it was given, as the line the radio did.
    pub line: String,
    /// When, in seconds since the epoch.
    pub at: u32,
    /// What it did, in words.
    pub said: String,
}

/// One of an action's arguments.
#[derive(Debug, Clone, Copy, Serialize)]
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
    /// A channel's slot, 0 to the radio's last.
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
    /// A node the radio sees, by its id, as the line has it: the commands
    /// take it by its id, short name or name.
    Node,
    /// Nodes it sees, by their ids, a space between: only the last
    /// argument, as text is.
    Nodes,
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

    /// Whether, left out, a value for what comes after it is told apart
    /// from it: it is a choice, and the value none of its words.
    pub fn skipped_for(&self, value: &Value) -> bool {
        match self.kind {
            Kind::Choice { values } => value.as_str().is_some_and(|word| !values.contains(&word)),
            _ => false,
        }
    }

    /// A value given for it, as a word of the line; or what is wrong with it.
    fn word(&self, value: &Value) -> Result<String, String> {
        let wrong = |what: &str| format!("{}: {what}", self.name);
        match self.kind {
            Kind::Slot => match value.as_i64() {
                Some(slot) if (0..i64::from(crate::slots())).contains(&slot) => {
                    Ok(slot.to_string())
                }
                _ => Err(wrong(&format!("a slot, {}", crate::slot_range()))),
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
            Kind::Text | Kind::Nodes => match value.as_str() {
                Some(text) if !text.contains('\n') => Ok(text.to_owned()),
                _ => Err(wrong("text, on one line")),
            },
            Kind::Node => match value.as_str() {
                Some(id) if !id.is_empty() && !id.contains(char::is_whitespace) => {
                    Ok(id.to_owned())
                }
                _ => Err(wrong("a node, by its id")),
            },
        }
    }
}

impl Scenario {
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
        let mut left_out: Option<&Arg> = None;
        for arg in self.args {
            let value = given.get(arg.name).filter(|value| !value.is_null());
            let Some(value) = value else {
                if !arg.optional {
                    return Err(format!("{}: needs {}", self.name, arg.name));
                }
                if arg.joined.is_none() {
                    left_out.get_or_insert(arg);
                }
                continue;
            };
            // A choice left out is told apart from what comes after it, if
            // that is none of its words.
            if let Some(gap) = left_out
                && !gap.skipped_for(value)
            {
                return Err(format!(
                    "{}: {} needs {} given too",
                    self.name, arg.name, gap.name
                ));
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

/// What a node's file has done as the radio starts: a scenario set up, by
/// its line, or a command, as the command line takes it.
#[derive(Debug, Clone, PartialEq)]
pub enum Start {
    Scenario(String),
    Do(String),
}

/// What a node's file has done as the radio starts, each a table with its
/// `scenario` and what it is given, or `do` and a command; or what is wrong
/// with one of them. A command named as a scenario is told to be done.
pub fn lines(
    scenarios: &[Scenario],
    commands: &[Scenario],
    start: &[toml::Table],
) -> Result<Vec<Start>, String> {
    start
        .iter()
        .enumerate()
        .map(|(at, table)| {
            let wrong = |what: String| format!("fake.start[{at}]: {what}");
            let mut given = table.clone();
            if let Some(line) = given.remove("do") {
                return match (line, given.is_empty()) {
                    (toml::Value::String(line), true) => Ok(Start::Do(line)),
                    _ => Err(wrong("do: a command, as a line, alone".into())),
                };
            }
            let name = match given.remove("scenario") {
                Some(toml::Value::String(name)) => name,
                _ => {
                    return Err(wrong(
                        "needs its scenario, by name, or do and a command".into(),
                    ));
                }
            };
            let Some(scenario) = find(scenarios, &name) else {
                if find(commands, &name).is_some() {
                    return Err(wrong(format!("{name} is a command: do = \"{name} …\"")));
                }
                return Err(wrong(format!("no scenario {name}")));
            };
            let given = match serde_json::to_value(toml::Value::Table(given)) {
                Ok(Value::Object(given)) => given,
                _ => return Err(wrong(format!("{name}: not what it takes"))),
            };
            scenario.line(&given).map(Start::Scenario).map_err(wrong)
        })
        .collect()
}

/// An action of these, by name.
pub fn find<'a>(actions: &'a [Scenario], name: &str) -> Option<&'a Scenario> {
    actions.iter().find(|action| action.name == name)
}

/// What a line it does not know is answered with: the lines it does.
pub fn usage(actions: &[Scenario]) -> String {
    let lines: Vec<String> = actions.iter().map(Scenario::usage).collect();
    format!("commands: {}", lines.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SCENARIOS: &[Scenario] = &[
        Scenario {
            name: "hear",
            help: "Someone writes on a channel.",
            args: &[
                Arg::new("slot", Kind::Slot, "The channel's slot."),
                Arg::optional("name", Kind::Text, "Who writes.").joined("|"),
                Arg::new("text", Kind::Text, "What."),
            ],
            undo: Undo::No("a test"),
        },
        Scenario {
            name: "advert",
            help: "A node advertises.",
            args: &[
                Arg::optional(
                    "kind",
                    Kind::Choice {
                        values: &["chat", "repeater"],
                    },
                    "Its kind.",
                ),
                Arg::optional(
                    "heard",
                    Kind::Choice {
                        values: &["direct"],
                    },
                    "How.",
                ),
            ],
            undo: Undo::No("a test"),
        },
        Scenario {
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
            undo: Undo::No("a test"),
        },
        Scenario {
            name: "drop",
            help: "The link drops.",
            args: &[],
            undo: Undo::No("a test"),
        },
    ];

    fn line(name: &str, given: Value) -> Result<String, String> {
        find(SCENARIOS, name)
            .unwrap()
            .line(given.as_object().unwrap())
    }

    #[test]
    fn usage_says_each_action_as_the_control_port_takes_it() {
        assert_eq!(
            usage(SCENARIOS),
            "commands: hear <slot> [<name>|]<text>, advert [chat|repeater] [direct], move <lat> <lon>, \
             drop"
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
        // A choice left out, told apart from the one after it.
        assert_eq!(
            line("advert", json!({"heard": "direct"})).unwrap(),
            "advert direct"
        );
        assert_eq!(
            line("advert", json!({"kind": "chat", "heard": "direct"})).unwrap(),
            "advert chat direct"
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
scenario = "advert"
kind = "chat"

[[start]]
do = "crowd 50"
"#,
        )
        .unwrap();
        let start: Vec<toml::Table> = file["start"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_table().unwrap().clone())
            .collect();
        let (scenarios, commands) = SCENARIOS.split_at(2);
        assert_eq!(
            lines(scenarios, commands, &start).unwrap(),
            [
                Start::Scenario("advert chat".into()),
                Start::Do("crowd 50".into())
            ]
        );
        let wrong: toml::Table = toml::from_str("scenario = \"fly\"").unwrap();
        assert!(
            lines(scenarios, commands, &[wrong])
                .unwrap_err()
                .contains("fake.start[0]: no scenario fly")
        );
        // A command named as a scenario: told to be done.
        let command: toml::Table = toml::from_str("scenario = \"move\"").unwrap();
        assert!(
            lines(scenarios, commands, &[command])
                .unwrap_err()
                .contains("move is a command: do = ")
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
