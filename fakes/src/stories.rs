// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Scenarios written as files: what a scenario takes, the nodes it brings,
//! commands at times from when it is set up (some again and again), and
//! commands done when a client writes in a conversation. All it brings is
//! marked as its run's, and goes when it is undone.
//!
//! ```toml
//! name = "hello"
//! help = "Two nodes greet each other on a channel."
//!
//! [[arg]]
//! name = "slot"
//! type = "slot"
//!
//! [[channel]]       # in the first slot free, as PUT /node/channels/{slot}
//! name = "#Hola"    # takes it (here MeshCore's)
//!
//! [[node]]          # as a node's file has [[fake.node]]; `as`, its name here
//! as = "ana"
//! long_name = "Ana"
//!
//! [[step]]          # at a time; every so often, so many times, if wished
//! at = "1.5s"
//! do = "say #{slot} as {ana} hola"
//!
//! [[on]]            # when a client writes there: {text}, what it wrote
//! heard = "#{slot}"
//! do = ["reply #{slot} as {ana} ¿{text}?"]
//! ```

use crate::api::Fake;
use crate::scenarios::{self, Arg, Kind, Run, Scenario, Undo};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// A scenario as its file has it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Story {
    pub name: String,
    pub help: String,
    /// What undoing it takes away, in words; what it brought, if not said.
    pub undo: Option<String>,
    #[serde(default)]
    pub arg: Vec<StoryArg>,
    /// The channels it brings, each in the first slot free, as
    /// `PUT /node/channels/{slot}` takes it.
    #[serde(default)]
    pub channel: Vec<toml::Table>,
    /// The nodes it brings, as a node's file has them, `as` the name its
    /// commands call each by, in braces.
    #[serde(default)]
    pub node: Vec<toml::Table>,
    #[serde(default)]
    pub step: Vec<Step>,
    #[serde(default)]
    pub on: Vec<On>,
}

/// What a scenario takes, as its file has it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoryArg {
    pub name: String,
    /// `slot`, `integer`, `decimal`, `choice`, `word`, `text`, `node` or
    /// `nodes`.
    #[serde(rename = "type")]
    pub kind: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// A choice's words.
    pub values: Option<Vec<String>>,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub help: String,
}

/// Commands at a time from when it is set up: once, or every so often, so
/// many times or until it is undone.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// As `1.5s`, `2m`, `1h`; at once, if not said.
    pub at: Option<String>,
    pub every: Option<String>,
    /// How many times, with `every`; until undone, if not said.
    pub times: Option<u32>,
    #[serde(rename = "do")]
    pub lines: Lines,
}

/// Commands done when something happens: a client writes in a
/// conversation (`heard`), with words in it if `contains` is given, or a
/// client connects (`connected`); `after` so long, if said.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct On {
    /// The conversation, as a command names it: `#{slot}`, `@{ana}`.
    pub heard: Option<String>,
    /// Words what is written has to have, any case.
    pub contains: Option<String>,
    /// When a client connects.
    #[serde(default)]
    pub connected: bool,
    /// How long after, as `3s`: a client connecting has its configuration
    /// to read first.
    pub after: Option<String>,
    #[serde(rename = "do")]
    pub lines: Lines,
}

/// One command, or several in order.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Lines {
    One(String),
    Many(Vec<String>),
}

impl Lines {
    fn all(&self) -> &[String] {
        match self {
            Self::One(line) => std::slice::from_ref(line),
            Self::Many(lines) => lines,
        }
    }
}

/// The scenarios from files, each as a scenario is declared and as its
/// file has it.
static STORIES: OnceLock<Vec<(&'static Scenario, Story)>> = OnceLock::new();
/// The radio's scenarios: those of its code, and those from files.
static ALL: OnceLock<&'static [Scenario]> = OnceLock::new();
/// The names of those from the directory given: the user's own.
static OWN: OnceLock<Vec<String>> = OnceLock::new();

/// Whether a scenario is one of the user's own, from the directory given,
/// rather than one the radio brings.
pub fn own(name: &str) -> bool {
    OWN.get().is_some_and(|own| own.iter().any(|n| n == name))
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// How long, as `500ms`, `1.5s`, `2m`, `1h` or `3d`; seconds if a number
/// alone.
pub fn duration(text: &str) -> Result<Duration, String> {
    let text = text.trim();
    let split = text
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f64 = number
        .trim()
        .parse()
        .map_err(|_| format!("{text}: a time, as 1.5s or 2m"))?;
    let seconds = match unit {
        "ms" => number / 1000.0,
        "" | "s" => number,
        "m" => number * 60.0,
        "h" => number * 3600.0,
        "d" => number * 86_400.0,
        _ => return Err(format!("{text}: ms, s, m, h or d")),
    };
    Duration::try_from_secs_f64(seconds).map_err(|_| format!("{text}: not a time"))
}

impl Story {
    /// It as a scenario is declared, for as long as the radio runs; or
    /// what is wrong with it.
    fn declared(&self) -> Result<Scenario, String> {
        let wrong = |what: String| format!("{}: {what}", self.name);
        if self.name.is_empty() || self.name.contains(char::is_whitespace) {
            return Err(wrong("a name, one word".into()));
        }
        let mut args = Vec::new();
        for arg in &self.arg {
            let range = |what: &str| -> Result<(f64, f64), String> {
                match (arg.min, arg.max) {
                    (Some(min), Some(max)) if min <= max => Ok((min, max)),
                    _ => Err(wrong(format!("{}: {what} needs min and max", arg.name))),
                }
            };
            #[allow(clippy::cast_possible_truncation)]
            let kind = match arg.kind.as_str() {
                "slot" => Kind::Slot,
                "integer" => {
                    let (min, max) = range("an integer")?;
                    Kind::Integer {
                        min: min as i64,
                        max: max as i64,
                    }
                }
                "decimal" => {
                    let (min, max) = range("a decimal")?;
                    Kind::Decimal { min, max }
                }
                "choice" => {
                    let values: Vec<&'static str> = arg
                        .values
                        .iter()
                        .flatten()
                        .map(|v| leak(v.clone()))
                        .collect();
                    if values.is_empty() {
                        return Err(wrong(format!("{}: a choice needs values", arg.name)));
                    }
                    Kind::Choice {
                        values: Box::leak(values.into_boxed_slice()),
                    }
                }
                "word" => Kind::Word,
                "text" => Kind::Text,
                "node" => Kind::Node,
                "nodes" => Kind::Nodes,
                other => return Err(wrong(format!("{}: no type {other}", arg.name))),
            };
            let name = leak(arg.name.clone());
            let help = leak(arg.help.clone());
            args.push(if arg.optional {
                Arg::optional(name, kind, help)
            } else {
                Arg::new(name, kind, help)
            });
        }
        for step in &self.step {
            for time in [&step.at, &step.every].into_iter().flatten() {
                duration(time).map_err(&wrong)?;
            }
        }
        for on in &self.on {
            if on.heard.is_some() == on.connected {
                return Err(wrong(
                    "each [[on]], heard = a conversation or connected = true".into(),
                ));
            }
            if on.contains.is_some() && on.heard.is_none() {
                return Err(wrong("contains goes with heard".into()));
            }
            if let Some(after) = &on.after {
                duration(after).map_err(&wrong)?;
            }
        }
        Ok(Scenario {
            name: leak(self.name.clone()),
            help: leak(self.help.clone()),
            args: Box::leak(args.into_boxed_slice()),
            undo: Undo::Yes(leak(
                self.undo
                    .clone()
                    .unwrap_or_else(|| "what it brought".into()),
            )),
        })
    }
}

/// A scenario's file, read and checked as it would be loaded: the commands
/// it does, as written, its names not yet filled in.
pub fn check(text: &str) -> Result<Vec<String>, String> {
    let story: Story = toml::from_str(text).map_err(|error| error.to_string())?;
    story.declared()?;
    Ok(story
        .step
        .iter()
        .flat_map(|step| step.lines.all().iter().cloned())
        .chain(
            story
                .on
                .iter()
                .flat_map(|on| on.lines.all().iter().cloned()),
        )
        .collect())
}

/// Reads the scenarios from files, those the radio brings and those in a
/// directory if one is given, once, before any is asked for; what is wrong
/// with one of them, by its file.
pub fn load(builtin: &[(&str, &str)], dir: Option<&Path>) -> Result<(), String> {
    let mut texts: Vec<(String, String, bool)> = builtin
        .iter()
        .map(|(name, text)| ((*name).to_owned(), (*text).to_owned(), false))
        .collect();
    if let Some(dir) = dir {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .map_err(|error| format!("{}: {error}", dir.display()))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == "toml"))
            .collect();
        files.sort();
        for path in files {
            let text = std::fs::read_to_string(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            texts.push((path.display().to_string(), text, true));
        }
    }
    let mut stories = Vec::new();
    let mut own = Vec::new();
    for (file, text, mine) in texts {
        let story: Story = toml::from_str(&text).map_err(|error| format!("{file}: {error}"))?;
        let scenario = story
            .declared()
            .map_err(|error| format!("{file}: {error}"))?;
        if stories
            .iter()
            .any(|(other, _): &(&Scenario, Story)| other.name == scenario.name)
        {
            return Err(format!("{file}: a scenario {} already", scenario.name));
        }
        if mine {
            own.push(scenario.name.to_owned());
        }
        stories.push((&*Box::leak(Box::new(scenario)), story));
    }
    let _ = OWN.set(own);
    STORIES
        .set(stories)
        .map_err(|_| "scenarios read twice".to_owned())
}

/// The radio's scenarios, by name: those of its code and those from files,
/// but none of a name its code has.
pub fn scenarios(code: &'static [Scenario]) -> &'static [Scenario] {
    ALL.get_or_init(|| {
        let mut all: Vec<Scenario> = code.to_vec();
        for (scenario, _) in STORIES.get().into_iter().flatten() {
            if !all.iter().any(|s| s.name == scenario.name) {
                all.push(**scenario);
            }
        }
        // By name: anyone may add their own, and that order holds for all.
        all.sort_by_key(|s| s.name.to_lowercase());
        Box::leak(all.into_boxed_slice())
    })
}

/// A scenario from a file, by its name.
fn story(name: &str) -> Option<&'static Story> {
    STORIES
        .get()?
        .iter()
        .find(|(scenario, _)| scenario.name == name)
        .map(|(_, story)| story)
}

/// Sets up a scenario by its line: one from a file, as its file says; one
/// of the radio's code, as it does it. Its run, if kept, and what it did.
pub fn set_up(fake: &Arc<dyn Fake>, line: &str) -> (Option<u32>, String) {
    let name = line.split_whitespace().next().unwrap_or_default();
    match (story(name), scenarios::find(fake.scenarios(), name)) {
        (Some(story), Some(scenario)) => start(fake, story, scenario, line),
        _ => scenarios::set_up(fake.scenarios(), line, |line, run| fake.act(line, run)),
    }
}

/// What a line gives each argument, by name: the words in order, the last
/// of text or nodes taking the rest.
fn given(scenario: &Scenario, line: &str) -> BTreeMap<String, String> {
    let words: Vec<&str> = line.split_whitespace().skip(1).collect();
    let mut out = BTreeMap::new();
    for (at, arg) in scenario.args.iter().enumerate() {
        let value = if matches!(arg.kind, Kind::Text | Kind::Nodes) {
            words.get(at..).map(|rest| rest.join(" "))
        } else {
            words.get(at).map(|w| (*w).to_owned())
        };
        out.insert(arg.name.to_owned(), value.unwrap_or_default());
    }
    out
}

/// A text with `{name}` filled in, as given; what is not given, left.
fn filled(text: &str, names: &BTreeMap<String, String>) -> String {
    let mut out = text.to_owned();
    for (name, value) in names {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// A value of a node's table with its names filled in, in its strings.
fn filled_value(value: &toml::Value, names: &BTreeMap<String, String>) -> toml::Value {
    match value {
        toml::Value::String(text) => toml::Value::String(filled(text, names)),
        toml::Value::Array(values) => {
            toml::Value::Array(values.iter().map(|v| filled_value(v, names)).collect())
        }
        other => other.clone(),
    }
}

/// The channels each run brought: its run, its slot, and the channel as
/// the radio had it then, to take away only if it is so still.
static CHANNELS: Mutex<Vec<(u32, u8, Value)>> = Mutex::new(Vec::new());

/// Whether a slot is free: a Meshtastic one disabled, a MeshCore one with
/// no name.
fn free(channel: &Value) -> bool {
    match channel.get("role") {
        Some(role) => role == "DISABLED",
        None => channel["name"].as_str().is_none_or(str::is_empty),
    }
}

/// Brings a channel to the first slot free; its slot.
fn bring_channel(fake: &dyn Fake, run: u32, given: Value) -> Result<u8, String> {
    let slot = fake
        .channels(false)
        .iter()
        .position(free)
        .and_then(|slot| u8::try_from(slot).ok())
        .ok_or_else(|| "no slot free for a channel".to_owned())?;
    fake.set_channel(slot, given)?;
    let kept = fake.channels(true).into_iter().nth(usize::from(slot));
    if let Some(kept) = kept {
        CHANNELS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((run, slot, kept));
    }
    Ok(slot)
}

/// Undoes a run: the channels it brought, those still as it left them,
/// its clients then dropped to read the radio anew; and what else it
/// brought, as the radio undoes it. What it did, in words.
pub fn undo(fake: &dyn Fake, run: u32) -> String {
    let brought: Vec<(u32, u8, Value)> = {
        let mut kept = CHANNELS.lock().unwrap_or_else(|e| e.into_inner());
        let (mine, rest) = kept.drain(..).partition(|(of, _, _)| *of == run);
        *kept = rest;
        mine
    };
    let now = fake.channels(true);
    let mut freed = 0;
    for (_, slot, channel) in brought {
        if now.get(usize::from(slot)) == Some(&channel) && fake.clear_channel(slot).is_ok() {
            freed += 1;
        }
    }
    let said = fake.undo(run);
    if freed == 0 {
        return said;
    }
    fake.act("drop", run);
    format!(
        "{freed} channel{} freed; {said}",
        if freed == 1 { "" } else { "s" }
    )
}

/// Whether a run is still set up: not undone.
fn going(run: u32) -> bool {
    scenarios::runs().iter().any(|kept| kept.id == run)
}

/// A command a run does, said if it went wrong.
fn done(fake: &Arc<dyn Fake>, story: &str, line: &str, run: u32) {
    if let Err(wrong) = crate::commands::run_in(fake, line, Some(run)) {
        crate::say!("scenario {story} #{run}: {line} -> {wrong}");
    }
}

/// A scenario from a file set up: its nodes brought, its steps on their
/// way, what it does when a client writes waited for.
fn start(
    fake: &Arc<dyn Fake>,
    story: &'static Story,
    scenario: &'static Scenario,
    line: &str,
) -> (Option<u32>, String) {
    let run = scenarios::next_run();
    let mut names = given(scenario, line);
    let mut wrong = Vec::new();
    let mut channels = 0;
    for table in &story.channel {
        let table: toml::Table = table
            .iter()
            .map(|(key, value)| (key.clone(), filled_value(value, &names)))
            .collect();
        match serde_json::to_value(toml::Value::Table(table))
            .map_err(|error| error.to_string())
            .and_then(|channel: Value| bring_channel(fake.as_ref(), run, channel))
        {
            Ok(_) => channels += 1,
            Err(error) => wrong.push(error),
        }
    }
    let mut brought = 0;
    for table in &story.node {
        let mut table: toml::Table = table
            .iter()
            .map(|(key, value)| (key.clone(), filled_value(value, &names)))
            .collect();
        let alias = table.remove("as");
        match serde_json::to_value(toml::Value::Table(table))
            .map_err(|error| error.to_string())
            .and_then(|node: Value| fake.add_node(node, Some(run)))
        {
            Ok(id) => {
                brought += 1;
                if let Some(toml::Value::String(alias)) = alias {
                    names.insert(alias, id);
                }
            }
            Err(error) => wrong.push(error),
        }
    }
    let channels_said = if story.channel.is_empty() {
        String::new()
    } else {
        format!(
            "{channels} channel{}, ",
            if channels == 1 { "" } else { "s" }
        )
    };
    let said = match wrong.first() {
        None => format!(
            "{channels_said}{brought} node{} brought, {} step{}",
            if brought == 1 { "" } else { "s" },
            story.step.len(),
            if story.step.len() == 1 { "" } else { "s" }
        ),
        Some(first) => format!(
            "{channels_said}{brought} nodes brought, {} not: {first}",
            wrong.len()
        ),
    };
    // Channels the radio's clients learn of as they read it anew.
    if channels > 0 {
        fake.act("drop", run);
    }
    scenarios::keep(Run {
        id: run,
        scenario: scenario.name.to_owned(),
        line: line.to_owned(),
        at: crate::now(),
        said: said.clone(),
    });
    let names = Arc::new(names);
    for step in &story.step {
        let (fake, names) = (Arc::clone(fake), Arc::clone(&names));
        let at = step.at.as_deref().map_or(Ok(Duration::ZERO), duration);
        let every = step.every.as_deref().map(duration).transpose();
        let (Ok(at), Ok(every)) = (at, every) else {
            continue;
        };
        let times = match every {
            Some(_) => step.times,
            None => Some(1),
        };
        let lines: Vec<String> = step.lines.all().iter().map(|l| filled(l, &names)).collect();
        let name = story.name.clone();
        tokio::spawn(async move {
            tokio::time::sleep(at).await;
            let mut done_times = 0;
            while going(run) && times.is_none_or(|times| done_times < times) {
                for line in &lines {
                    done(&fake, &name, line, run);
                }
                done_times += 1;
                match every {
                    Some(every) => tokio::time::sleep(every).await,
                    None => break,
                }
            }
        });
    }
    if !story.on.is_empty() {
        let (fake, names) = (Arc::clone(fake), Arc::clone(&names));
        let name = story.name.clone();
        let mut written = crate::chats::written();
        let mut connecting = crate::connecting();
        tokio::spawn(async move {
            loop {
                // What happened: a client wrote, its conversation and what it
                // wrote; or one connected, from where.
                let happened = tokio::select! {
                    one = written.recv() => one.ok().map(|one| (Some((one.chat, one.text)), None)),
                    from = connecting.recv() => from.ok().map(|from| (None, Some(from))),
                };
                if !going(run) {
                    break;
                }
                let Some((wrote, connected)) = happened else {
                    continue;
                };
                for on in &story.on {
                    let mut names = (*names).clone();
                    match (&on.heard, &wrote, &connected) {
                        (Some(heard), Some((chat, text)), _) => {
                            let heard = filled(heard, &names);
                            if crate::commands::chat_of(fake.as_ref(), &heard)
                                .ok()
                                .as_deref()
                                != Some(chat)
                            {
                                continue;
                            }
                            if on.contains.as_ref().is_some_and(|words| {
                                !text.to_lowercase().contains(&words.to_lowercase())
                            }) {
                                continue;
                            }
                            names.insert("text".into(), text.clone());
                        }
                        (None, _, Some(from)) if on.connected => {
                            names.insert("client".into(), from.clone());
                        }
                        _ => continue,
                    }
                    let lines: Vec<String> =
                        on.lines.all().iter().map(|l| filled(l, &names)).collect();
                    let after = on
                        .after
                        .as_deref()
                        .map_or(Ok(Duration::ZERO), duration)
                        .unwrap_or_default();
                    let (fake, name) = (Arc::clone(&fake), name.clone());
                    tokio::spawn(async move {
                        tokio::time::sleep(after).await;
                        if going(run) {
                            for line in &lines {
                                done(&fake, &name, line, run);
                            }
                        }
                    });
                }
            }
        });
    }
    (Some(run), said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_as_said() {
        assert_eq!(duration("1.5s").unwrap(), Duration::from_millis(1500));
        assert_eq!(duration("2m").unwrap(), Duration::from_secs(120));
        assert_eq!(duration("500ms").unwrap(), Duration::from_millis(500));
        assert_eq!(duration("3").unwrap(), Duration::from_secs(3));
        assert!(duration("soon").is_err());
        assert!(duration("1w").is_err());
    }

    #[test]
    fn a_story_is_declared_as_a_scenario() {
        let story: Story = toml::from_str(
            r##"
name = "hello"
help = "Two nodes greet each other."

[[arg]]
name = "slot"
type = "slot"

[[node]]
as = "ana"
long_name = "Ana"

[[step]]
at = "1.5s"
do = "say #{slot} as {ana} hola"

[[on]]
heard = "#{slot}"
do = ["reply #{slot} as {ana} ¿{text}?"]
"##,
        )
        .unwrap();
        let scenario = story.declared().unwrap();
        assert_eq!(scenario.usage(), "hello <slot>");
        assert!(matches!(scenario.undo, Undo::Yes("what it brought")));
        let names = BTreeMap::from([
            ("slot".to_owned(), "2".to_owned()),
            ("ana".to_owned(), "!0e000001".to_owned()),
        ]);
        assert_eq!(
            filled("say #{slot} as {ana} hola", &names),
            "say #2 as !0e000001 hola"
        );
        assert_eq!(given(&scenario, "hello 2")["slot"], "2");
        let bad: Story =
            toml::from_str("name = \"x\"\nhelp = \"\"\n[[step]]\nat = \"soon\"\ndo = \"drop\"")
                .unwrap();
        assert!(bad.declared().is_err());
        // Each [[on]], heard or connected; contains, only with heard.
        let on = |what: &str| {
            toml::from_str::<Story>(&format!(
                "name = \"x\"\nhelp = \"\"\n[[on]]\n{what}\ndo = \"drop\""
            ))
            .unwrap()
            .declared()
        };
        assert!(on("heard = \"#1\"\ncontains = \"hola\"").is_ok());
        assert!(on("connected = true\nafter = \"3s\"").is_ok());
        assert!(on("heard = \"#1\"\nconnected = true").is_err());
        assert!(on("connected = true\ncontains = \"hola\"").is_err());
        assert!(on("connected = false").is_err());
    }
}
