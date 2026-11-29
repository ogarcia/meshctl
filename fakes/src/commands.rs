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
use utoipa::ToSchema;

/// A command of its own: its name, how it is written, what it does.
struct Command {
    name: &'static str,
    usage: &'static str,
    what: &'static str,
}

const COMMANDS: &[Command] = &[
    Command {
        name: "say",
        usage: "say <chat> [as <node>] <text>",
        what: "a node says something in a conversation: #slot, #channel or @node",
    },
    Command {
        name: "react",
        usage: "react <chat> <emoji> [as <node>]",
        what: "a node reacts to the last message there",
    },
    Command {
        name: "set",
        usage: "set <nodes> <field>=<value>…",
        what: "changes those nodes, only the fields given; null takes one away",
    },
    Command {
        name: "add",
        usage: "add <field>=<value>…",
        what: "makes a node",
    },
    Command {
        name: "forget",
        usage: "forget <nodes>",
        what: "forgets those nodes",
    },
    Command {
        name: "nodes",
        usage: "nodes [<nodes>]",
        what: "the nodes, or those picked",
    },
    Command {
        name: "node",
        usage: "node name <long> [<short>] | pos <lat> <lon> [<alt>] | <path>=<value>…",
        what: "changes the node it is",
    },
    Command {
        name: "radio",
        usage: "radio <field>=<value>…",
        what: "changes how it goes; null, left to wander",
    },
    Command {
        name: "clear",
        usage: "clear <chat>",
        what: "forgets what was said in a conversation",
    },
    Command {
        name: "run",
        usage: "run <scenario> …",
        what: "sets a scenario up, given what it takes in order",
    },
    Command {
        name: "undo",
        usage: "undo [<run>]",
        what: "undoes one set up, the last if none is given",
    },
    Command {
        name: "help",
        usage: "help",
        what: "these, and the scenarios",
    },
];

/// How nodes are picked, as `set`, `forget` and `nodes` take them.
const PICKED: &str = "<nodes>: a node by its id, short name or name; a glob (C0*); \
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
}

/// Words split as a shell would, quotes keeping what has spaces.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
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
fn chat(fake: &dyn Fake, word: &str) -> Result<String, String> {
    if let Some(channel) = word.strip_prefix('#') {
        if channel.parse::<u8>().is_ok_and(|slot| slot < 8) {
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
        let node = one(fake, node)?;
        return Ok(format!("node-{}", node["id"].as_str().unwrap_or_default()));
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

/// Whether the radio is a Meshtastic one, as its file says.
fn meshtastic(fake: &dyn Fake) -> bool {
    fake.node(false).get("owner").is_some()
}

/// Does a line; what it did, in words, or what is wrong with it.
pub fn run(fake: &dyn Fake, line: &str) -> Result<String, String> {
    let words = words(line);
    let Some((first, rest)) = words.split_first() else {
        return Err("nothing to do".into());
    };
    let said = match first.as_str() {
        "help" => Ok(help(fake)),
        "undo" => undo(fake, rest),
        "say" => say(fake, rest),
        "react" => react(fake, rest),
        "set" => set(fake, rest),
        "add" => {
            let given = fields(rest, false)?;
            fake.add_node(Value::Object(given))
                .map(|id| format!("made {id}"))
        }
        "forget" => forget(fake, rest),
        "nodes" => Ok(list(fake, rest)),
        "node" => node(fake, rest),
        "radio" => {
            let given = fields(rest, false)?;
            fake.change_radio(Value::Object(given))
                .map(|()| "changed".into())
        }
        "clear" => {
            let [word] = rest else {
                return Err("clear <chat>".into());
            };
            let id = chat(fake, word)?;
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
            return set_up(fake, scenario, rest);
        }
        name => {
            if let Some(command) = scenarios::find(fake.commands(), name) {
                let line = written_line(command, rest)?;
                // A run of its own, which nothing keeps: no undo.
                Ok(fake.act(&line, scenarios::next_run()))
            } else if scenarios::find(fake.scenarios(), name).is_some() {
                Err(format!("{name} is a scenario: run {name} …"))
            } else {
                Err(format!("no command {name}; try help"))
            }
        }
    }?;
    // Told as done, but what only shows.
    if !matches!(first.as_str(), "help" | "nodes") {
        crate::say!("command: {line} -> {said}");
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
fn written_line(scenario: &Scenario, rest: &[String]) -> Result<String, String> {
    let mut given = Map::new();
    for (at, arg) in scenario.args.iter().enumerate() {
        let raw = if matches!(arg.kind, Kind::Text) {
            (at < rest.len()).then(|| rest[at..].join(" "))
        } else {
            rest.get(at).cloned()
        };
        let Some(raw) = raw.filter(|raw| !raw.is_empty()) else {
            continue;
        };
        let typed = match arg.kind {
            Kind::Slot | Kind::Integer { .. } | Kind::Decimal { .. } => value(&raw),
            _ => Value::String(raw),
        };
        given.insert(arg.name.to_owned(), typed);
    }
    if rest.len() > scenario.args.len()
        && !scenario.args.iter().any(|a| matches!(a.kind, Kind::Text))
    {
        return Err(format!("{}: takes {}", scenario.name, scenario.usage()));
    }
    scenario.line(&given)
}

/// A scenario, given what it takes in order, as the API sets it up.
fn set_up(fake: &dyn Fake, scenario: &Scenario, rest: &[String]) -> Result<String, String> {
    let line = written_line(scenario, rest)?;
    let (run, said) = scenarios::set_up(fake.scenarios(), &line, |line, run| fake.act(line, run));
    crate::say!("scenario: {line} -> {said}");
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
    let said = fake.undo(id);
    crate::say!("scenario undone: {} -> {said}", run.line);
    Ok(format!("{}: {said}", run.line))
}

fn say(fake: &dyn Fake, rest: &[String]) -> Result<String, String> {
    let [word, rest @ ..] = rest else {
        return Err("say <chat> [as <node>] <text>".into());
    };
    let id = chat(fake, word)?;
    let mut saying = Saying {
        from: None,
        name: None,
        text: String::new(),
        reply_to: None,
        emoji: false,
    };
    let text = match rest {
        [r#as, node, text @ ..] if r#as == "as" => {
            who(fake, node, &mut saying)?;
            text
        }
        text => text,
    };
    saying.text = text.join(" ");
    if id.starts_with("channel-") && saying.from.is_none() && saying.name.is_none() {
        return Err(format!(
            "who says it, on a channel: say {word} as <node> <text>"
        ));
    }
    if saying.text.trim().is_empty() {
        return Err("say what?".into());
    }
    let said = fake.say(&id, saying).map_err(refused)?;
    Ok(format!("{} said in {id}", said.name))
}

fn react(fake: &dyn Fake, rest: &[String]) -> Result<String, String> {
    let [word, emoji, rest @ ..] = rest else {
        return Err("react <chat> <emoji> [as <node>]".into());
    };
    let id = chat(fake, word)?;
    let last = fake
        .chat(&id)
        .and_then(|c| {
            c["messages"].as_array().and_then(|messages| {
                messages
                    .iter()
                    .rev()
                    .find(|m| m["emoji"] != true)
                    .and_then(|m| m["id"].as_u64())
            })
        })
        .ok_or_else(|| format!("nothing said in {id} to react to"))?;
    let mut saying = Saying {
        from: None,
        name: None,
        text: emoji.clone(),
        reply_to: u32::try_from(last).ok(),
        emoji: true,
    };
    match rest {
        [] => {}
        [r#as, node] if r#as == "as" => who(fake, node, &mut saying)?,
        _ => return Err("react <chat> <emoji> [as <node>]".into()),
    }
    let said = fake.say(&id, saying).map_err(refused)?;
    Ok(format!("{} reacted {emoji} in {id}", said.name))
}

fn set(fake: &dyn Fake, rest: &[String]) -> Result<String, String> {
    let [picked, rest @ ..] = rest else {
        return Err("set <nodes> <field>=<value>…".into());
    };
    let given = fields(rest, false)?;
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
        return Err("forget <nodes>".into());
    };
    let nodes = pick(fake, picked);
    if nodes.is_empty() {
        return Err(format!("no node {picked}"));
    }
    for node in &nodes {
        fake.remove_node(node["id"].as_str().unwrap_or_default())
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
            format!("{} {name}", handle(node))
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

fn node(fake: &dyn Fake, rest: &[String]) -> Result<String, String> {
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
                _ => return Err("node pos <lat> <lon> [<alt>]".into()),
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
        given => fields(given, true)?,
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
                    args(scenario, rest.len(), &mut options);
                }
            }
            ("say" | "react" | "clear", []) => chats(fake, &mut options),
            ("say", [_]) => {
                options.push(("as".into(), "as <node>".into(), "who says it".into()));
                options.push(hint("<text>", "what is said"));
            }
            ("say", [_, r#as]) if r#as == "as" => nodes(fake, &mut options),
            ("say", _) => options.push(hint("<text>", "what is said")),
            ("react", [_]) => {
                for emoji in ["👍", "❤️", "😂", "😮", "🙏", "👋"] {
                    options.push((emoji.into(), emoji.into(), "the reaction".into()));
                }
            }
            ("react", [_, _]) => {
                options.push(("as".into(), "as <node>".into(), "who reacts".into()))
            }
            ("react", [_, _, r#as]) if r#as == "as" => nodes(fake, &mut options),
            ("set" | "forget" | "nodes", []) => {
                options.push(("*".into(), "*".into(), "every node".into()));
                for origin in ["made", "crowd", "added"] {
                    options.push((
                        format!("origin:{origin}"),
                        format!("origin:{origin}"),
                        "those of that origin".into(),
                    ));
                }
                nodes(fake, &mut options);
                options.push(hint("<nodes>", PICKED));
            }
            ("set", [_, ..]) => keys(&fake.node_schema(), &partial, &mut options),
            ("add", _) => keys(&fake.node_schema(), &partial, &mut options),
            ("radio", _) => keys(&fake.radio_schema(), &partial, &mut options),
            ("node", []) => {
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
                options.push(hint(
                    "<path>=<value>",
                    "any of its file, as config.lora.hopLimit=5",
                ));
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
                    args(command, rest.len(), &mut options);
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
        .map(|(word, shown, what)| Suggestion {
            line: if word.is_empty() {
                line.to_owned()
            } else if word.ends_with(['=', '#', '@', ':']) {
                format!("{before}{word}")
            } else {
                format!("{before}{word} ")
            },
            shown,
            what,
        })
        .collect()
}

/// What the argument there of a scenario or command takes: its slots or
/// its words, or what it is.
fn args(scenario: &Scenario, at: usize, options: &mut Vec<(String, String, String)>) {
    let Some(arg) = scenario.args.get(at) else {
        return;
    };
    match arg.kind {
        Kind::Slot => {
            for slot in 0..8 {
                options.push((slot.to_string(), slot.to_string(), arg.help.into()));
            }
        }
        Kind::Choice { values } => {
            for v in values {
                options.push(((*v).into(), (*v).into(), arg.help.into()));
            }
        }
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
            words(r#"say #1 as "Un salto" hola  a todos"#),
            ["say", "#1", "as", "Un salto", "hola", "a", "todos"]
        );
        assert_eq!(words("node name ''"), ["node", "name", ""]);
    }

    #[test]
    fn globs_match_as_a_shell_would() {
        assert!(glob("C0*", "c012"));
        assert!(glob("*monte", "Repetidor del monte"));
        assert!(glob("a*b*c", "aXXbYYc"));
        assert!(!glob("C0*", "XC01"));
        assert!(!glob("abc", "abcd"));
    }

    #[test]
    fn fields_nest_by_dots_and_read_json() {
        let given = fields(
            &["config.lora.hopLimit=5".into(), "owner=Nodo nuevo".into()],
            true,
        )
        .unwrap();
        assert_eq!(given["config"]["lora"]["hopLimit"], 5);
        assert_eq!(given["owner"], "Nodo nuevo");
        let flat = fields(&["answers=always".into(), "snr=null".into()], false).unwrap();
        assert_eq!(flat["answers"], "always");
        assert!(flat["snr"].is_null());
        assert!(fields(&["oops".into()], false).is_err());
    }
}
