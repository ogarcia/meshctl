// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Commands: what a radio can be had do in a line, as its panel's command
//! line writes them and `POST /command` takes them, the same for both
//! radios, through what the API does: one of a few words of their own
//! (`say`, `react`, `set`, `add`, `forget`, `nodes`, `node`, `radio`,
//! `clear`, `help`), one of the radio's own commands, done at once (as
//! `crowd 60`), or `run` and a scenario and what it takes, in order, which
//! `undo` undoes. What has spaces goes in quotes. `/command/complete` says
//! how a line may go on.

use crate::api::{Fake, Refusal, change_some};
use crate::chats::Saying;
use crate::scenarios::{self, Kind, Scenario};
use serde::Serialize;
use serde_json::{Map, Value};
use std::sync::Arc;
use utoipa::ToSchema;

/// A command of its own: its name, how it is written, what it does, and
/// lines that use it.
struct Command {
    name: &'static str,
    usage: &'static str,
    what: &'static str,
    examples: &'static [&'static str],
}

const COMMANDS: &[Command] = &[
    Command {
        name: "say",
        usage: "say <chat> [as <node>] [at=-3d] [via=<repeaters>] <text>",
        what: "a node says something in a conversation: #slot, #channel or @node; on a channel, as \
               who (on MeshCore, any name); on Meshtastic, as me, typed on the radio itself, or \
               as the id of a node it does not know, heard for the first time; at=, heard so \
               long ago; via=, on MeshCore, the repeaters it passes, none \
               if heard straight from its sender",
        examples: &[
            "say #1 as OSCR hello, everyone",
            "say #1 as me typed on the radio",
            "say #1 as !1234abcd first time heard",
            "say @OSCR do you read me?",
            "say #1 as OSCR at=-3d from three days ago",
            "say #1 as Pepe via=REP1,REP2 hello",
        ],
    },
    Command {
        name: "reply",
        usage: "reply <chat> [as <node>] <text>",
        what: "a node answers the last message there, quoting it",
        examples: &["reply #1 as OSCR I read you"],
    },
    Command {
        name: "react",
        usage: "react <chat> <emoji> [as <node>]",
        what: "a node reacts to the last message there",
        examples: &["react #1 👍 as OSCR"],
    },
    Command {
        name: "node",
        usage: "node <nodes> <field>=<value>… | add <field>=<value>… | forget <nodes> | list [<nodes>]",
        what: "the nodes it sees: changes those picked (only the fields given; null takes one away; \
               route= by names, by commas), makes one, forgets or lists them",
        examples: &[
            "node Ana* answers=always",
            "node role:ROUTER hops_away=2",
            "node AGUS route=HERC,CRIS",
            "node add long_name=Ana short_name=ANA hops_away=1",
            "node forget origin:crowd",
            "node list origin:made",
        ],
    },
    Command {
        name: "radio",
        usage: "radio name <long> [<short>] | pos <lat> <lon> [<alt>] | <field>=<value>…",
        what: "the node it is: its names, where it is, how it goes (battery=55; null, left to \
               wander) or any of its file by its path; the two mixed if wished",
        examples: &[
            "radio name \"Test node\" TEST",
            "radio pos 43.36 -8.41 20",
            "radio battery=40",
            "radio config.lora.hopLimit=5",
        ],
    },
    Command {
        name: "clear",
        usage: "clear <chat>",
        what: "forgets what was said in a conversation",
        examples: &["clear #1"],
    },
    Command {
        name: "run",
        usage: "run <scenario> …",
        what: "sets a scenario up, given what it takes in order",
        examples: &["run chat 1"],
    },
    Command {
        name: "undo",
        usage: "undo [<run>]",
        what: "undoes one set up, the last if none is given: all it brought goes",
        examples: &["undo", "undo 3"],
    },
    Command {
        name: "reset",
        usage: "reset",
        what: "empty again, as it starts, but for its own settings and channels: every scenario undone, \
               every node and conversation forgotten, how it goes as by default; its clients dropped",
        examples: &["reset"],
    },
    Command {
        name: "reboot",
        usage: "reboot [<seconds>]",
        what: "reboots, as a real radio does: every client's link drops, its port closes, and it is \
               back after so many seconds (its own if none), its uptime from then",
        examples: &["reboot", "reboot 2"],
    },
    Command {
        name: "power",
        usage: "power off|on",
        what: "powers it off, every client's link dropped and its port closed, until it is on again",
        examples: &["power off", "power on"],
    },
    Command {
        name: "help",
        usage: "help",
        what: "these, and the scenarios",
        examples: &["help"],
    },
];

/// How nodes are picked, as `node` takes them.
const PICKED: &str = "<nodes>: a node by its id, short name or name; a glob (Ana*); \
                      a field:value (role:ROUTER, origin:crowd); or * for all";

/// A way for a line to go on.
#[derive(Debug, Serialize, ToSchema)]
pub struct Suggestion {
    /// The line, gone on so, ready for what follows.
    pub line: String,
    /// What it is, as shown.
    pub shown: String,
    /// What it does.
    pub what: String,
    /// Whether the line, gone on so, can be done as it is: nothing more it
    /// must be given. Not so for one that only says what comes.
    pub ready: bool,
}

/// Whether a line has all it must be given to be done, by how each command
/// is written; not whether what it is given is right.
pub fn ready(fake: &dyn Fake, line: &str) -> bool {
    let all = words(line);
    let Some((first, rest)) = all.split_first() else {
        return false;
    };
    // Its words that are not `as <node>` nor `key=value`.
    let plain = |rest: &[String]| {
        let mut out = 0;
        let mut skip = false;
        for word in rest {
            if skip {
                skip = false;
            } else if word == "as" {
                skip = true;
            } else if !word.contains('=') {
                out += 1;
            }
        }
        out
    };
    let set = |rest: &[String]| rest.iter().any(|w| w.contains('='));
    let wanted = |scenario: &Scenario| scenario.args.iter().filter(|a| !a.optional).count();
    match (first.as_str(), rest) {
        ("help" | "?" | "undo" | "reset", _) => true,
        ("say" | "reply" | "react", _) => plain(rest) >= 2,
        ("clear", _) => !rest.is_empty(),
        ("node", []) => true,
        ("node", [what, more @ ..]) => match what.as_str() {
            "add" => set(more),
            "forget" => !more.is_empty(),
            "list" => true,
            _ => set(more),
        },
        ("radio", [what, more @ ..]) if what == "name" => !more.is_empty(),
        ("radio", [what, more @ ..]) if what == "pos" => more.len() >= 2,
        ("radio", _) => set(rest),
        ("run", [name, more @ ..]) => {
            scenarios::find(fake.scenarios(), name).is_some_and(|s| more.len() >= wanted(s))
        }
        (name, _) => {
            scenarios::find(fake.commands(), name).is_some_and(|c| rest.len() >= wanted(c))
        }
    }
}

/// Words split as a shell would, quotes keeping what has spaces; out of
/// single quotes, a backslash writes what can't be typed: `\a`, the bell
/// Meshtastic alerts with, `\n`, `\t`, `\xHH`, `\u{HHHH}`, or the
/// character after it as it is (`\\`, `\"`, `\ `). Any other
/// backslash is kept.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some('"') | None if c == '\\' => {
                word.push_str(&escaped(&mut chars));
                started = true;
            }
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(word);
    }
    out
}

/// What a backslash and the characters after it write.
fn escaped(chars: &mut std::iter::Peekable<std::str::Chars>) -> String {
    let code = |digits: &str| {
        u32::from_str_radix(digits, 16)
            .ok()
            .and_then(char::from_u32)
    };
    let Some(&next) = chars.peek() else {
        return "\\".into();
    };
    let out = match next {
        'a' => '\u{7}',
        'n' => '\n',
        't' => '\t',
        '\\' | '"' | '\'' | ' ' => next,
        'x' => {
            let digits: String = chars.clone().skip(1).take(2).collect();
            match code(&digits).filter(|_| digits.len() == 2) {
                Some(c) => {
                    chars.nth(2);
                    return c.to_string();
                }
                None => return "\\".into(),
            }
        }
        'u' => {
            let rest: String = chars.clone().skip(1).take(10).collect();
            let digits = rest
                .strip_prefix('{')
                .and_then(|r| r.split_once('}'))
                .map(|(d, _)| d);
            match digits.filter(|d| !d.is_empty()).and_then(code) {
                Some(c) => {
                    let used = 3 + digits.map_or(0, str::len);
                    chars.nth(used - 1);
                    return c.to_string();
                }
                None => return "\\".into(),
            }
        }
        _ => return "\\".into(),
    };
    chars.next();
    out.to_string()
}

/// A word as written in a line: in quotes if it has spaces.
fn written(word: &str) -> String {
    if word.contains(char::is_whitespace) || word.is_empty() {
        format!("\"{word}\"")
    } else {
        word.to_owned()
    }
}

/// A value as written after `=`: JSON if it reads as such (numbers, true,
/// false, null, quoted text), the word as it is if not.
fn value(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_owned()))
}

/// `field=value` words, as an object; nested by dots if `nested`.
fn fields(given: &[String], nested: bool) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    if given.is_empty() {
        return Err("give <field>=<value>".into());
    }
    for word in given {
        let (key, raw) = word
            .split_once('=')
            .filter(|(key, _)| !key.is_empty())
            .ok_or_else(|| format!("{word}: not <field>=<value>"))?;
        if !nested {
            out.insert(key.to_owned(), value(raw));
            continue;
        }
        let mut at = &mut out;
        let path: Vec<&str> = key.split('.').collect();
        for part in &path[..path.len() - 1] {
            let inner = at
                .entry((*part).to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if !inner.is_object() {
                *inner = Value::Object(Map::new());
            }
            at = inner.as_object_mut().expect("an object");
        }
        at.insert(path[path.len() - 1].to_owned(), value(raw));
    }
    Ok(out)
}

/// The fields only its file or API change, never a command: how it goes,
/// by their keys, and its file's, by their paths, as `fake.mqtt_uplink`.
fn api_only(fake: &dyn Fake) -> Vec<String> {
    let marked = |f: &&Value| f["api_only"].as_bool() == Some(true);
    let mut keys: Vec<String> = fake.radio_schema()["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(marked)
        .filter_map(|f| f["key"].as_str().map(str::to_owned))
        .collect();
    for section in fake.schema()["sections"].as_array().into_iter().flatten() {
        let path: Vec<&str> = section["path"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        for field in section["fields"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(marked)
        {
            if let Some(key) = field["key"].as_str() {
                keys.push(
                    path.iter()
                        .copied()
                        .chain([key])
                        .collect::<Vec<_>>()
                        .join("."),
                );
            }
        }
    }
    keys
}

/// Whether a text matches a glob, `*` for anything, ignoring case.
fn glob(pattern: &str, text: &str) -> bool {
    let (pattern, text) = (pattern.to_lowercase(), text.to_lowercase());
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut rest = text.as_str();
    for (at, part) in parts.iter().enumerate() {
        if at == 0 {
            let Some(after) = rest.strip_prefix(part) else {
                return false;
            };
            rest = after;
        } else if at == parts.len() - 1 {
            return rest.ends_with(part);
        } else if let Some(found) = rest.find(part) {
            rest = &rest[found + part.len()..];
        } else {
            return false;
        }
    }
    rest.is_empty()
}

/// What a node is called by: its id, short name and name.
fn names(node: &Value) -> Vec<&str> {
    ["id", "short_name", "long_name", "name"]
        .iter()
        .filter_map(|key| node[key].as_str())
        .collect()
}

/// A node as a line names it best: its short name, or its name, or its id.
fn handle(node: &Value) -> String {
    let name = node["short_name"]
        .as_str()
        .or(node["name"].as_str())
        .filter(|name| !name.is_empty())
        .or(node["id"].as_str())
        .unwrap_or_default();
    written(name)
}

/// The nodes a word picks.
fn pick(fake: &dyn Fake, picked: &str) -> Vec<Value> {
    let nodes = fake.nodes();
    if picked == "*" {
        return nodes;
    }
    if let Some((key, wanted)) = picked.split_once(':') {
        return nodes
            .into_iter()
            .filter(|node| match &node[key] {
                Value::String(text) => text.eq_ignore_ascii_case(wanted),
                Value::Null => false,
                // A number or true or false, as JSON reads what is wanted.
                other => *other == value(wanted),
            })
            .collect();
    }
    if picked.contains('*') {
        return nodes
            .into_iter()
            .filter(|node| names(node).iter().any(|name| glob(picked, name)))
            .collect();
    }
    nodes
        .into_iter()
        .filter(|node| {
            names(node)
                .iter()
                .any(|name| name.eq_ignore_ascii_case(picked))
        })
        .collect()
}

/// The one node a word picks, or why it is not one.
fn one(fake: &dyn Fake, picked: &str) -> Result<Value, String> {
    let mut found = pick(fake, picked);
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(format!("no node {picked}")),
        n => Err(format!("{n} nodes are {picked}: one, by its id")),
    }
}

/// A conversation as a word names it: `#2` by its slot, `#Lab` by its
/// channel's name, `@HOP1` with a node, or by its id.
pub fn chat_of(fake: &dyn Fake, word: &str) -> Result<String, String> {
    if let Some(channel) = word.strip_prefix('#') {
        if channel
            .parse::<u8>()
            .is_ok_and(|slot| slot < crate::slots())
        {
            return Ok(format!("channel-{channel}"));
        }
        return fake
            .chats()
            .into_iter()
            .find(|c| {
                c["kind"] == "channel"
                    && c["title"]
                        .as_str()
                        .is_some_and(|t| t.eq_ignore_ascii_case(channel))
            })
            .and_then(|c| c["id"].as_str().map(str::to_owned))
            .ok_or_else(|| format!("no channel {channel}"));
    }
    if let Some(node) = word.strip_prefix('@') {
        let id = match one(fake, node) {
            Ok(node) => node["id"].as_str().unwrap_or_default().to_owned(),
            Err(wrong) => unknown(fake, node).ok_or(wrong)?,
        };
        return Ok(format!("node-{id}"));
    }
    if word.starts_with("channel-") || word.starts_with("node-") {
        return Ok(word.to_owned());
    }
    Err(format!(
        "{word}: a conversation is #slot, #channel or @node"
    ))
}

/// Who says something, as `as` gives them: a node it sees, or, on a
/// MeshCore channel, any name.
fn who(fake: &dyn Fake, word: &str, saying: &mut Saying) -> Result<(), String> {
    match one(fake, word) {
        Ok(node) => saying.from = node["id"].as_str().map(str::to_owned),
        // On Meshtastic, the radio itself, as typed on it.
        Err(_) if word == "me" && meshtastic(fake) => saying.from = Some("me".into()),
        // A Meshtastic node's id the radio does not know: heard for the
        // first time.
        Err(_) if unknown(fake, word).is_some() => saying.from = unknown(fake, word),
        // Not a node: a name, which only a MeshCore channel takes.
        Err(_) if !meshtastic(fake) => saying.name = Some(word.to_owned()),
        Err(wrong) => return Err(wrong),
    }
    Ok(())
}

fn refused(refusal: Refusal) -> String {
    match refusal {
        Refusal::NotFound(what) | Refusal::Invalid(what) => what,
    }
}

/// A Meshtastic node's id, `!1234abcd`, of one the radio does not know: it
/// may be heard all the same, for the first time.
fn unknown(fake: &dyn Fake, word: &str) -> Option<String> {
    let hex = word.strip_prefix('!')?;
    (meshtastic(fake) && hex.len() == 8 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("!{}", hex.to_ascii_lowercase()))
}

/// Whether the radio is a Meshtastic one, as its file says.
fn meshtastic(fake: &dyn Fake) -> bool {
    fake.node(false).get("owner").is_some()
}

/// Everything a line can do, as `GET /commands` says it: the commands every
/// radio has, the radio's own, its scenarios, and how nodes and
/// conversations are named.
pub fn listed(fake: &dyn Fake) -> Value {
    let args = |scenario: &Scenario| -> Value {
        scenario
            .args
            .iter()
            .map(|arg| {
                serde_json::json!({
                    "name": arg.name,
                    "kind": serde_json::to_value(arg.kind).unwrap_or_default(),
                    "optional": arg.optional,
                    "help": arg.help,
                })
            })
            .collect()
    };
    serde_json::json!({
        "common": COMMANDS.iter().map(|c| serde_json::json!({
            "name": c.name,
            "usage": c.usage,
            "help": c.what,
            "examples": c.examples,
        })).collect::<Vec<_>>(),
        "radio": fake.commands().iter().map(|c| serde_json::json!({
            "name": c.name,
            "usage": c.usage(),
            "help": c.help,
            "args": args(c),
        })).collect::<Vec<_>>(),
        "scenarios": fake.scenarios().iter().map(|s| serde_json::json!({
            "name": s.name,
            "usage": format!("run {}", s.usage()),
            "help": s.help,
            "undo": match s.undo { scenarios::Undo::Yes(what) | scenarios::Undo::No(what) => what },
            "own": crate::stories::own(s.name),
            "args": args(s),
        })).collect::<Vec<_>>(),
        "nodes": PICKED,
        "chats": "<chat>: #slot (#1), #channel by its name (#Lab), @node (@OSCR) for a direct one",
        "values": "<field>=<value>: JSON if it reads as such (5, true, null, \"text\"), the word if not; \
                   what has spaces goes in quotes",
    })
}

/// Whether a word is one of the commands of their own, which every radio
/// has.
pub fn known(word: &str) -> bool {
    COMMANDS.iter().any(|command| command.name == word)
}

/// Does a line; what it did, in words, or what is wrong with it.
pub fn run(fake: &Arc<dyn Fake>, line: &str) -> Result<String, String> {
    run_in(fake, line, None)
}

/// Does a line as part of a run, if one: what it brings, nodes and what is
/// said, marked as the run's, to go with it when it is undone.
pub fn run_in(shared: &Arc<dyn Fake>, line: &str, run: Option<u32>) -> Result<String, String> {
    let fake = shared.as_ref();
    let words = words(line);
    let Some((first, rest)) = words.split_first() else {
        return Err("nothing to do".into());
    };
    let said = match first.as_str() {
        "help" => Ok(help(fake)),
        "undo" => undo(fake, rest),
        "reset" => {
            if !rest.is_empty() {
                return Err("reset takes nothing".into());
            }
            // What each run brought, undone first, as `undo` does it.
            let runs = scenarios::runs();
            for run in &runs {
                if scenarios::take(run.id).is_some() {
                    crate::stories::undo(fake, run.id);
                }
            }
            let said = fake.reset();
            crate::tell!(
                StateChanged,
                {"via": "command", "line": "reset", "said": said},
                "reset: {said}"
            );
            Ok(format!("{} undone; {said}", runs.len()))
        }
        "reboot" => {
            let down = match rest {
                [] => fake.reboot_down(),
                [seconds] => seconds
                    .parse::<f64>()
                    .ok()
                    .filter(|s| (0.0..=3600.0).contains(s))
                    .map(std::time::Duration::from_secs_f64)
                    .ok_or_else(|| format!("seconds, 0 to 3600, not {seconds}"))?,
                _ => return Err("reboot [<seconds>]".into()),
            };
            fake.going_down();
            crate::reboot(down);
            Ok(format!("rebooting, back in {:.1} s", down.as_secs_f64()))
        }
        "power" => match rest {
            [what] if what == "off" => {
                fake.going_down();
                crate::power_off();
                Ok("powered off".into())
            }
            [what] if what == "on" => Ok(if crate::power_on() {
                "on again".into()
            } else {
                "on already".into()
            }),
            _ => Err("power off|on".into()),
        },
        "say" => say(fake, rest, run),
        "react" => react(fake, rest, run),
        "reply" => reply(fake, rest, run),
        "node" => match rest {
            [what, rest @ ..] if what == "add" => {
                let given = routed(fake, fields(rest, false)?)?;
                fake.add_node(Value::Object(given), run)
                    .map(|id| format!("made {id}"))
            }
            [what, rest @ ..] if what == "forget" => forget(fake, rest),
            [what, rest @ ..] if what == "list" => Ok(list(fake, rest)),
            [] => Err("node <nodes> <field>=<value>… | add … | forget <nodes> | list".into()),
            rest => set(fake, rest),
        },
        "radio" => radio(fake, rest),
        "clear" => {
            let [word] = rest else {
                return Err("clear <chat>".into());
            };
            let id = chat_of(fake, word)?;
            if fake.forget_chat(&id) {
                Ok(format!("{id} forgotten"))
            } else {
                Err(format!("nothing said in {id}"))
            }
        }
        "run" => {
            let [name, rest @ ..] = rest else {
                return Err("run <scenario> …".into());
            };
            let scenario = scenarios::find(fake.scenarios(), name)
                .ok_or_else(|| format!("no scenario {name}"))?;
            return set_up(shared, scenario, rest);
        }
        name => {
            if let Some(command) = scenarios::find(fake.commands(), name) {
                let line = written_line(fake, command, rest)?;
                // Its run, or one of its own, which nothing keeps: no undo.
                Ok(fake.act(&line, run.unwrap_or_else(scenarios::next_run)))
            } else if scenarios::find(fake.scenarios(), name).is_some() {
                Err(format!("{name} is a scenario: run {name} …"))
            } else {
                Err(format!("no command {name}; try help"))
            }
        }
    }?;
    // Told as done, but what only shows.
    if first != "help" && !(first == "node" && rest.first().is_some_and(|w| w == "list")) {
        crate::tell!(
            StateChanged,
            {"via": "command", "line": line, "said": said},
            "command: {line} -> {said}"
        );
    }
    Ok(said)
}

fn help(fake: &dyn Fake) -> String {
    let mut lines: Vec<String> = COMMANDS.iter().map(|c| c.usage.to_owned()).collect();
    lines.extend(fake.commands().iter().map(Scenario::usage));
    let scenarios: Vec<String> = fake.scenarios().iter().map(Scenario::usage).collect();
    format!(
        "{}; and run, a scenario: {}",
        lines.join("; "),
        scenarios.join(", ")
    )
}

/// The line `act` does for a scenario or a command of the radio's, given
/// what it takes in order; or what is wrong with it.
fn written_line(fake: &dyn Fake, scenario: &Scenario, rest: &[String]) -> Result<String, String> {
    let last = |kind: Kind| matches!(kind, Kind::Text | Kind::Nodes);
    let mut given = Map::new();
    // Where in the words each goes: a choice left out, its word one of
    // another's after it, takes none.
    let mut at = 0;
    for (place, arg) in scenario.args.iter().enumerate() {
        if let (true, Kind::Choice { values }, Some(word)) = (arg.optional, arg.kind, rest.get(at))
            && !values.contains(&word.as_str())
            && scenario.args[place + 1..]
                .iter()
                .any(|later| matches!(later.kind, Kind::Choice { values } if values.contains(&word.as_str())))
        {
            continue;
        }
        let raw = match arg.kind {
            Kind::Text => (at < rest.len()).then(|| rest[at..].join(" ")),
            // Its nodes, each a word of its own, `via` in between if wished.
            Kind::Nodes => (at < rest.len())
                .then(|| {
                    rest[at..]
                        .iter()
                        .filter(|w| *w != "via")
                        .map(|w| {
                            one(fake, w).map(|n| n["id"].as_str().unwrap_or_default().to_owned())
                        })
                        .collect::<Result<Vec<_>, _>>()
                        .map(|ids| ids.join(" "))
                })
                .transpose()?,
            Kind::Node => rest
                .get(at)
                .map(|w| one(fake, w).map(|n| n["id"].as_str().unwrap_or_default().to_owned()))
                .transpose()?,
            _ => rest.get(at).cloned(),
        };
        at += 1;
        let Some(raw) = raw.filter(|raw| !raw.is_empty()) else {
            continue;
        };
        let typed = match arg.kind {
            Kind::Slot | Kind::Integer { .. } | Kind::Decimal { .. } => value(&raw),
            _ => Value::String(raw),
        };
        given.insert(arg.name.to_owned(), typed);
    }
    if rest.len() > scenario.args.len() && !scenario.args.iter().any(|a| last(a.kind)) {
        return Err(format!("{}: takes {}", scenario.name, scenario.usage()));
    }
    scenario.line(&given)
}

/// A scenario, given what it takes in order, as the API sets it up.
fn set_up(shared: &Arc<dyn Fake>, scenario: &Scenario, rest: &[String]) -> Result<String, String> {
    let fake = shared.as_ref();
    let line = written_line(fake, scenario, rest)?;
    let (run, said) = crate::stories::set_up(shared, &line);
    crate::tell!(
        StateChanged,
        {"via": "scenario", "line": line, "said": said},
        "scenario: {line} -> {said}"
    );
    Ok(match run {
        Some(run) => format!("#{run} {said}"),
        None => said,
    })
}

fn undo(fake: &dyn Fake, rest: &[String]) -> Result<String, String> {
    let id = match rest.first() {
        Some(word) => word
            .trim_start_matches('#')
            .parse()
            .map_err(|_| format!("{word}: a run's number"))?,
        None => scenarios::runs()
            .last()
            .map(|run| run.id)
            .ok_or("nothing set up to undo")?,
    };
    let run = scenarios::take(id).ok_or_else(|| format!("no run {id}"))?;
    let said = crate::stories::undo(fake, id);
    crate::tell!(
        StateChanged,
        {"via": "scenario", "line": run.line, "undone": true, "said": said},
        "scenario undone: {} -> {said}",
        run.line
    );
    Ok(format!("{}: {said}", run.line))
}

fn say(fake: &dyn Fake, rest: &[String], run: Option<u32>) -> Result<String, String> {
    let [word, rest @ ..] = rest else {
        return Err("say <chat> [as <node>] <text>".into());
    };
    let id = chat_of(fake, word)?;
    let mut saying = Saying {
        from: None,
        name: None,
        text: String::new(),
        reply_to: None,
        emoji: false,
        at: None,
        via: None,
    };
    let text = match rest {
        [r#as, node, text @ ..] if r#as == "as" => {
            who(fake, node, &mut saying)?;
            text
        }
        text => text,
    };
    // When, if said: at= and a time back (-3d) or since the epoch; on a
    // MeshCore channel, via= and the repeaters it passes, by commas.
    let mut text = text;
    loop {
        match text {
            [when, rest @ ..] if when.starts_with("at=") => {
                saying.at = Some(when_said(&when[3..])?);
                text = rest;
            }
            [via, rest @ ..] if via.starts_with("via=") => {
                let ids = via[4..]
                    .split(',')
                    .filter(|name| !name.is_empty())
                    .map(|name| {
                        one(fake, name)
                            .map(|node| node["id"].as_str().unwrap_or_default().to_owned())
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                saying.via = Some(ids);
                text = rest;
            }
            _ => break,
        }
    }
    saying.text = text.join(" ");
    if id.starts_with("channel-") && saying.from.is_none() && saying.name.is_none() {
        return Err(format!(
            "who says it, on a channel: say {word} as <node> <text>"
        ));
    }
    if saying.text.trim().is_empty() {
        return Err("say what?".into());
    }
    let said = fake.say(&id, saying, run).map_err(refused)?;
    Ok(format!("{} said in {id}", said.name))
}

/// The last message said in a conversation, not a reaction: its id.
fn last(fake: &dyn Fake, id: &str) -> Option<u32> {
    fake.chat(id).and_then(|c| {
        c["messages"].as_array().and_then(|messages| {
            messages
                .iter()
                .rev()
                .find(|m| m["emoji"] != true)
                .and_then(|m| m["id"].as_u64())
                .and_then(|id| u32::try_from(id).ok())
        })
    })
}

fn reply(fake: &dyn Fake, rest: &[String], run: Option<u32>) -> Result<String, String> {
    let [word, rest @ ..] = rest else {
        return Err("reply <chat> [as <node>] <text>".into());
    };
    let id = chat_of(fake, word)?;
    let to = last(fake, &id).ok_or_else(|| format!("nothing said in {id} to reply to"))?;
    let mut saying = Saying {
        from: None,
        name: None,
        text: String::new(),
        reply_to: Some(to),
        emoji: false,
        at: None,
        via: None,
    };
    let text = match rest {
        [r#as, node, text @ ..] if r#as == "as" => {
            who(fake, node, &mut saying)?;
            text
        }
        text => text,
    };
    saying.text = text.join(" ");
    if saying.text.trim().is_empty() {
        return Err("reply what?".into());
    }
    if id.starts_with("channel-") && saying.from.is_none() && saying.name.is_none() {
        return Err(format!(
            "who replies, on a channel: reply {word} as <node> <text>"
        ));
    }
    let said = fake.say(&id, saying, run).map_err(refused)?;
    Ok(format!("{} replied in {id}", said.name))
}

fn react(fake: &dyn Fake, rest: &[String], run: Option<u32>) -> Result<String, String> {
    let [word, emoji, rest @ ..] = rest else {
        return Err("react <chat> <emoji> [as <node>]".into());
    };
    let id = chat_of(fake, word)?;
    let last = last(fake, &id).ok_or_else(|| format!("nothing said in {id} to react to"))?;
    let mut saying = Saying {
        from: None,
        name: None,
        text: emoji.clone(),
        reply_to: Some(last),
        emoji: true,
        at: None,
        via: None,
    };
    match rest {
        [] => {}
        [r#as, node] if r#as == "as" => who(fake, node, &mut saying)?,
        _ => return Err("react <chat> <emoji> [as <node>]".into()),
    }
    let said = fake.say(&id, saying, run).map_err(refused)?;
    Ok(format!("{} reacted {emoji} in {id}", said.name))
}

/// When something was said, as `at=` gives it: a time back, as `-3d`, or
/// seconds since the epoch.
fn when_said(given: &str) -> Result<u32, String> {
    if let Some(back) = given.strip_prefix('-') {
        let back = crate::stories::duration(back)?;
        let back = u32::try_from(back.as_secs()).unwrap_or(u32::MAX);
        return Ok(crate::now().saturating_sub(back));
    }
    given
        .parse()
        .map_err(|_| format!("at={given}: a time back, as -3d, or seconds since the epoch"))
}

/// A node's `route` as a line gives it, nodes by their names, by commas,
/// as the API takes it: their ids.
fn routed(fake: &dyn Fake, mut given: Map<String, Value>) -> Result<Map<String, Value>, String> {
    for key in ["route", "route_back"] {
        let Some(Value::String(route)) = given.get(key).cloned() else {
            continue;
        };
        // By name or id; `?`, a hop not known; on Meshtastic, the id of a
        // node it does not know.
        let ids = route
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(|name| match name {
                "?" => Ok(Value::from("!ffffffff")),
                _ => match one(fake, name) {
                    Ok(node) => Ok(node["id"].clone()),
                    Err(wrong) => unknown(fake, name).map(Value::from).ok_or(wrong),
                },
            })
            .collect::<Result<Vec<Value>, String>>()?;
        given.insert(key.into(), Value::Array(ids));
    }
    Ok(given)
}

fn set(fake: &dyn Fake, rest: &[String]) -> Result<String, String> {
    let [picked, rest @ ..] = rest else {
        return Err("node <nodes> <field>=<value>…".into());
    };
    let given = routed(fake, fields(rest, false)?)?;
    let nodes = pick(fake, picked);
    if nodes.is_empty() {
        return Err(format!("no node {picked}"));
    }
    let mut failed = Vec::new();
    for node in &nodes {
        let id = node["id"].as_str().unwrap_or_default();
        if let Err(refusal) = change_some(fake, id, given.clone()) {
            failed.push(format!("{id}: {}", refused(refusal)));
        }
    }
    match failed.as_slice() {
        [] => Ok(format!("{} changed", plural(nodes.len()))),
        [first, ..] if failed.len() == nodes.len() => Err(first.clone()),
        [first, ..] => Ok(format!(
            "{} changed, {} not: {first}",
            nodes.len() - failed.len(),
            failed.len()
        )),
    }
}

fn forget(fake: &dyn Fake, rest: &[String]) -> Result<String, String> {
    let [picked] = rest else {
        return Err("node forget <nodes>".into());
    };
    let nodes = pick(fake, picked);
    if nodes.is_empty() {
        return Err(format!("no node {picked}"));
    }
    for node in &nodes {
        fake.remove_node(node["id"].as_str().unwrap_or_default(), false)
            .map_err(refused)?;
    }
    Ok(format!("{} forgotten", plural(nodes.len())))
}

fn list(fake: &dyn Fake, rest: &[String]) -> String {
    let nodes = match rest.first() {
        Some(picked) => pick(fake, picked),
        None => fake.nodes(),
    };
    let shown: Vec<String> = nodes
        .iter()
        .take(20)
        .map(|node| {
            let name = node["long_name"]
                .as_str()
                .or(node["name"].as_str())
                .unwrap_or_default();
            // Its short name, then its name; a name alone if it has none.
            match node["short_name"].as_str() {
                Some(_) => format!("{} {name}", handle(node)),
                None => handle(node),
            }
        })
        .collect();
    let more = nodes.len().saturating_sub(shown.len());
    format!(
        "{}: {}{}",
        plural(nodes.len()),
        shown.join(", "),
        if more > 0 {
            format!(", and {more} more")
        } else {
            String::new()
        }
    )
}

/// The node it is: its names, where it is, or fields, each of how it goes
/// if its state has it, of its file if not, by its path.
fn radio(fake: &dyn Fake, rest: &[String]) -> Result<String, String> {
    let file = match rest {
        [what, long, short @ ..] if what == "name" => {
            let mut file = Map::new();
            if meshtastic(fake) {
                file.insert("owner".into(), Value::String(long.clone()));
                if let [short] = short {
                    file.insert("owner_short".into(), Value::String(short.clone()));
                }
            } else {
                file.insert("name".into(), Value::String(long.clone()));
            }
            file
        }
        [what, numbers @ ..] if what == "pos" => {
            let numbers: Vec<f64> = numbers
                .iter()
                .map(|n| n.parse().map_err(|_| format!("{n}: a number")))
                .collect::<Result<_, _>>()?;
            let (lat, lon, alt) = match numbers.as_slice() {
                [lat, lon] => (*lat, *lon, None),
                [lat, lon, alt] => (*lat, *lon, Some(*alt)),
                _ => return Err("radio pos <lat> <lon> [<alt>]".into()),
            };
            let mut place = Map::new();
            place.insert("lat".into(), lat.into());
            place.insert("lon".into(), lon.into());
            if meshtastic(fake) {
                if let Some(alt) = alt {
                    place.insert("alt".into(), (alt.round() as i64).into());
                }
                let mut file = Map::new();
                file.insert("location".into(), Value::Object(place));
                file
            } else {
                place
            }
        }
        given => {
            // How it goes, as its state says, apart from its file.
            let schema = fake.radio_schema();
            let state: Vec<&str> = schema["fields"]
                .as_array()
                .map(|f| f.iter().filter_map(|f| f["key"].as_str()).collect())
                .unwrap_or_default();
            // What only its file or API changes, never a command, as a
            // file's start or a scenario runs them.
            let api_only = api_only(fake);
            if let Some(key) = given.iter().find_map(|word| {
                let key = word.split_once('=')?.0;
                api_only.iter().any(|k| k == key).then_some(key)
            }) {
                return Err(format!("{key}: only through its file or API"));
            }
            let (goes, file): (Vec<String>, Vec<String>) =
                given.iter().cloned().partition(|word| {
                    word.split_once('=')
                        .is_some_and(|(key, _)| state.contains(&key))
                });
            if !goes.is_empty() {
                fake.change_radio(Value::Object(fields(&goes, false)?))?;
            }
            if file.is_empty() {
                return Ok("changed".into());
            }
            fields(&file, true)?
        }
    };
    fake.change(Value::Object(file), false)
        .map(|()| "changed".into())
}

fn plural(n: usize) -> String {
    format!("{n} node{}", if n == 1 { "" } else { "s" })
}

/// How a line may go on: the word being written, completed, or what
/// comes next.
pub fn complete(fake: &dyn Fake, line: &str) -> Vec<Suggestion> {
    // The word being written, raw, and the line before it.
    let raw = if line.ends_with(char::is_whitespace) || line.is_empty() {
        ""
    } else {
        line.rsplit(char::is_whitespace).next().unwrap_or_default()
    };
    let before = &line[..line.len() - raw.len()];
    let partial = raw.trim_start_matches(['"', '\'']).to_lowercase();
    let done = words(before);
    // Each a word to write, as shown, and what it does.
    let mut options: Vec<(String, String, String)> = Vec::new();
    let hint = |shown: &str, what: &str| (String::new(), shown.to_owned(), what.to_owned());
    match done.split_first() {
        None => {
            for c in COMMANDS {
                options.push((c.name.into(), c.usage.into(), c.what.into()));
            }
            for c in fake.commands() {
                options.push((c.name.into(), c.usage(), c.help.into()));
            }
        }
        Some((first, rest)) => match (first.as_str(), rest) {
            ("run", []) => {
                for s in fake.scenarios() {
                    let undo = if matches!(s.undo, scenarios::Undo::Yes(_)) {
                        ""
                    } else {
                        " (no undo)"
                    };
                    options.push((s.name.into(), s.usage(), format!("{}{undo}", s.help)));
                }
            }
            ("run", [name, rest @ ..]) => {
                if let Some(scenario) = scenarios::find(fake.scenarios(), name) {
                    args(fake, scenario, rest.len(), &mut options);
                }
            }
            ("say" | "reply" | "react" | "clear", []) => chats(fake, &mut options),
            ("say" | "reply", [_]) => {
                options.push(("as".into(), "as <node>".into(), "who says it".into()));
                options.push(hint("<text>", "what is said"));
            }
            ("say" | "reply", [_, r#as]) if r#as == "as" => nodes(fake, &mut options),
            ("say" | "reply", _) => options.push(hint("<text>", "what is said")),
            ("react", [_]) => {
                for emoji in ["👍", "❤️", "😂", "😮", "🙏", "👋"] {
                    options.push((emoji.into(), emoji.into(), "the reaction".into()));
                }
            }
            ("react", [_, _]) => {
                options.push(("as".into(), "as <node>".into(), "who reacts".into()))
            }
            ("react", [_, _, r#as]) if r#as == "as" => nodes(fake, &mut options),
            ("node", []) => {
                options.push((
                    "add".into(),
                    "add <field>=<value>…".into(),
                    "makes a node".into(),
                ));
                options.push((
                    "forget".into(),
                    "forget <nodes>".into(),
                    "forgets those".into(),
                ));
                options.push(("list".into(), "list [<nodes>]".into(), "lists them".into()));
                picks(fake, &mut options);
            }
            ("node", [what]) if what == "forget" || what == "list" => picks(fake, &mut options),
            ("node", [what, ..]) if what == "add" => {
                keys(&fake.node_schema(), &partial, &mut options);
            }
            ("node", [_, ..]) => keys(&fake.node_schema(), &partial, &mut options),
            ("radio", []) => {
                options.push((
                    "name".into(),
                    "name <long> [<short>]".into(),
                    "its names".into(),
                ));
                options.push((
                    "pos".into(),
                    "pos <lat> <lon> [<alt>]".into(),
                    "where it is".into(),
                ));
                keys(&fake.radio_schema(), &partial, &mut options);
                options.push(hint(
                    "<path>=<value>",
                    "any of its file, as config.lora.hopLimit=5",
                ));
            }
            ("radio", [what, ..]) if what != "name" && what != "pos" => {
                keys(&fake.radio_schema(), &partial, &mut options);
            }
            ("undo", []) => {
                for run in scenarios::runs().iter().rev() {
                    options.push((
                        run.id.to_string(),
                        format!("{} {}", run.id, run.line),
                        run.said.clone(),
                    ));
                }
            }
            (name, rest) => {
                if let Some(command) = scenarios::find(fake.commands(), name) {
                    args(fake, command, rest.len(), &mut options);
                }
            }
        },
    }
    options
        .into_iter()
        .filter(|(word, _, _)| {
            word.is_empty()
                || word
                    .to_lowercase()
                    .trim_start_matches('"')
                    .starts_with(&partial)
        })
        .take(40)
        .map(|(word, shown, what)| {
            let gone_on = if word.is_empty() {
                line.to_owned()
            } else if word.ends_with(['=', '#', '@', ':']) {
                format!("{before}{word}")
            } else {
                format!("{before}{word} ")
            };
            // A word half written, as `key=` or `#`, is not done.
            let ready =
                !word.is_empty() && !word.ends_with(['=', '#', '@', ':']) && ready(fake, &gone_on);
            Suggestion {
                line: gone_on,
                shown,
                what,
                ready,
            }
        })
        .collect()
}

/// What the argument there of a scenario or command takes: its slots or
/// its words, or what it is.
fn args(
    fake: &dyn Fake,
    scenario: &Scenario,
    at: usize,
    options: &mut Vec<(String, String, String)>,
) {
    // Nodes, the last of them, go on as long as wished.
    let arg = scenario.args.get(at).or_else(|| {
        scenario
            .args
            .last()
            .filter(|arg| matches!(arg.kind, Kind::Nodes))
    });
    let Some(arg) = arg else {
        return;
    };
    match arg.kind {
        Kind::Slot => {
            for slot in 0..crate::slots() {
                options.push((slot.to_string(), slot.to_string(), arg.help.into()));
            }
        }
        Kind::Choice { values } => {
            for v in values {
                options.push(((*v).into(), (*v).into(), arg.help.into()));
            }
        }
        Kind::Node | Kind::Nodes => nodes(fake, options),
        _ => options.push((String::new(), format!("<{}>", arg.name), arg.help.into())),
    }
}

/// The conversations, as a line names them.
fn chats(fake: &dyn Fake, options: &mut Vec<(String, String, String)>) {
    for c in fake.chats() {
        let id = c["id"].as_str().unwrap_or_default();
        let title = c["title"].as_str().unwrap_or_default();
        let word = match id.strip_prefix("channel-") {
            Some(slot) => format!("#{slot}"),
            None => match id.strip_prefix("node-") {
                Some(node) => format!("@{}", written(node)),
                None => continue,
            },
        };
        options.push((
            word.clone(),
            format!("{word} {title}"),
            format!("{} messages", c["count"]),
        ));
    }
}

/// The ways nodes are picked: all, by origin, or one by one.
fn picks(fake: &dyn Fake, options: &mut Vec<(String, String, String)>) {
    options.push(("*".into(), "*".into(), "every node".into()));
    for origin in ["made", "crowd", "added"] {
        options.push((
            format!("origin:{origin}"),
            format!("origin:{origin}"),
            "those of that origin".into(),
        ));
    }
    nodes(fake, options);
    options.push((String::new(), "<nodes>".into(), PICKED.into()));
}

/// The nodes, as a line names them, the first of them.
fn nodes(fake: &dyn Fake, options: &mut Vec<(String, String, String)>) {
    for node in fake.nodes().iter().take(200) {
        let name = node["long_name"]
            .as_str()
            .or(node["name"].as_str())
            .unwrap_or_default();
        let word = handle(node);
        options.push((
            word.clone(),
            format!("{word} {name}"),
            node["id"].as_str().unwrap_or_default().into(),
        ));
    }
}

/// A schema's fields as `field=`, or, once one is written, its values.
fn keys(schema: &Value, partial: &str, options: &mut Vec<(String, String, String)>) {
    let Some(fields) = schema["fields"].as_array() else {
        return;
    };
    for field in fields {
        let key = field["key"].as_str().unwrap_or_default();
        if key.is_empty() || key == "id" {
            continue;
        }
        let label = field["label"].as_str().unwrap_or(key);
        if let Some(written) = partial.strip_prefix(&format!("{key}=")) {
            let values: Vec<String> = match field["type"].as_str() {
                Some("boolean") => vec!["true".into(), "false".into()],
                Some("enum") => field["values"]
                    .as_array()
                    .map(|v| {
                        v.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            for v in values
                .into_iter()
                .filter(|v| v.to_lowercase().starts_with(written))
            {
                options.push((format!("{key}={v}"), format!("{key}={v}"), label.into()));
            }
        } else {
            options.push((
                format!("{key}="),
                format!("{key}=<{}>", field["type"].as_str().unwrap_or("value")),
                label.into(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_split_as_a_shell_would() {
        assert_eq!(
            words(r#"say #1 as "One hop" hello  everyone"#),
            ["say", "#1", "as", "One hop", "hello", "everyone"]
        );
        assert_eq!(words("node name ''"), ["node", "name", ""]);
    }

    #[test]
    fn a_backslash_writes_what_cannot_be_typed() {
        assert_eq!(words(r"say #1 hi\a"), ["say", "#1", "hi\u{7}"]);
        assert_eq!(
            words(r#"say #1 "ding \x07 \u{1F514}""#),
            ["say", "#1", "ding \u{7} \u{1F514}"]
        );
        assert_eq!(words(r#"a\ b \\ \"q"#), ["a b", "\\", "\"q"]);
        // Kept as written where it means nothing, and in single quotes.
        assert_eq!(
            words(r"C:\dir \xZZ \u{} end\"),
            ["C:\\dir", "\\xZZ", "\\u{}", "end\\"]
        );
        assert_eq!(words(r"'\a'"), ["\\a"]);
        // A bell sent as is through the API stays.
        assert_eq!(words("say #1 hi\u{7}"), ["say", "#1", "hi\u{7}"]);
    }

    #[test]
    fn globs_match_as_a_shell_would() {
        assert!(glob("C0*", "c012"));
        assert!(glob("*repeater", "Hill repeater"));
        assert!(glob("a*b*c", "aXXbYYc"));
        assert!(!glob("C0*", "XC01"));
        assert!(!glob("abc", "abcd"));
    }

    #[test]
    fn fields_nest_by_dots_and_read_json() {
        let given = fields(
            &["config.lora.hopLimit=5".into(), "owner=New node".into()],
            true,
        )
        .unwrap();
        assert_eq!(given["config"]["lora"]["hopLimit"], 5);
        assert_eq!(given["owner"], "New node");
        let flat = fields(&["answers=always".into(), "snr=null".into()], false).unwrap();
        assert_eq!(flat["answers"], "always");
        assert!(flat["snr"].is_null());
        assert!(fields(&["oops".into()], false).is_err());
    }
}
