// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What the command line says, in the language the system speaks: its help
//! and its own messages. The commands and options keep their names. clap's
//! own errors, a command mistyped, stay in English: they would take
//! rewriting one by one.

use clap::Command;
use std::collections::HashMap;
use std::sync::OnceLock;

/// The languages there are texts in, English first: what any other falls
/// back to.
const LOCALES: &[(&str, &str)] = &[
    ("en", include_str!("../locales/en.json")),
    ("es", include_str!("../locales/es.json")),
    ("gl", include_str!("../locales/gl.json")),
];

static TEXTS: OnceLock<HashMap<String, String>> = OnceLock::new();

/// The system's language, as `LC_ALL`, `LC_MESSAGES` or `LANG` say, in that
/// order: `es_ES.UTF-8` is `es`.
fn system() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .map(|value| {
            value
                .split(['_', '.', '@'])
                .next()
                .unwrap_or_default()
                .to_lowercase()
        })
        .unwrap_or_default()
}

/// A language's texts, those it lacks in English.
fn texts(language: &str) -> HashMap<String, String> {
    let read = |json: &str| -> HashMap<String, String> {
        serde_json::from_str(json).expect("the locales are JSON objects of strings")
    };
    let mut texts = read(LOCALES[0].1);
    if let Some((_, json)) = LOCALES.iter().find(|(name, _)| *name == language) {
        texts.extend(read(json));
    }
    texts
}

/// A text, by its key; the key itself if there is none, which a test keeps
/// from happening.
pub fn t(key: &str) -> String {
    TEXTS
        .get_or_init(|| texts(&system()))
        .get(key)
        .cloned()
        .unwrap_or_else(|| key.to_owned())
}

/// A text with its `{name}`s filled in.
pub fn tf(key: &str, values: &[(&str, &str)]) -> String {
    values.iter().fold(t(key), |text, (name, value)| {
        text.replace(&format!("{{{name}}}"), value)
    })
}

/// The command line, its help in the system's language: each command's by
/// the key of its path (`meshctl`, `send`), each argument's by its path and
/// id (`send.text`), and what an argument takes by that and `.value`.
pub fn localize(command: Command) -> Command {
    localize_with(command, "meshctl", &t)
}

fn localize_with(command: Command, path: &str, t: &dyn Fn(&str) -> String) -> Command {
    let template = format!(
        "{{about-with-newline}}\n{}: {{usage}}\n\n{{all-args}}{{after-help}}",
        t("heading.usage")
    );
    // In the order they are declared, a command's own before those every
    // command has: clap sorts those with a heading of their own otherwise.
    let order = std::cell::Cell::new(if path == "meshctl" { 1000 } else { 0 });
    let mut command = command
        .about(t(&format!("{path}.about")))
        .help_template(template)
        .subcommand_help_heading(t("heading.commands"))
        .subcommand_value_name(t("value.command"))
        .mut_args(|arg| {
            let id = arg.get_id().as_str().to_owned();
            // Global arguments are the root's, wherever they show.
            let key = format!("meshctl.{id}");
            let key = if path != "meshctl" && arg.is_global_set() {
                key
            } else {
                format!("{path}.{id}")
            };
            let heading = if arg.is_positional() {
                "heading.arguments"
            } else {
                "heading.options"
            };
            order.set(order.get() + 1);
            let arg = arg
                .help(t(&key))
                .help_heading(t(heading))
                .display_order(order.get());
            if arg.is_positional() || arg.get_action().takes_values() {
                arg.value_name(t(&format!("{key}.value")))
            } else {
                arg
            }
        });
    let names: Vec<String> = command
        .get_subcommands()
        .map(|sub| sub.get_name().to_owned())
        .collect();
    for name in names {
        command = command.mut_subcommand(&name, |sub| localize_with(sub, &name, t));
    }
    let usage = usage(&command, path, t);
    command.override_usage(usage)
}

/// How a command is used, its words in the system's language: clap's own
/// says `[OPTIONS]` and `<COMMAND>` in English.
fn usage(command: &Command, path: &str, t: &dyn Fn(&str) -> String) -> String {
    let mut words = vec![if path == "meshctl" {
        "meshctl".to_owned()
    } else {
        format!("meshctl {path}")
    }];
    if command.get_arguments().any(|arg| !arg.is_positional()) {
        words.push(format!("[{}]", t("value.options")));
    }
    for arg in command.get_positionals() {
        let name = arg
            .get_value_names()
            .and_then(|names| names.first())
            .map_or_else(|| arg.get_id().to_string(), ToString::to_string);
        let many = arg.get_num_args().is_some_and(|n| n.max_values() > 1);
        let name = if many { format!("{name}...") } else { name };
        words.push(if arg.is_required_set() {
            format!("<{name}>")
        } else {
            format!("[{name}]")
        });
    }
    if command.has_subcommands() {
        words.push(format!("<{}>", t("value.command")));
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use std::cell::RefCell;

    /// Every key the help asks for, of a command given its texts.
    fn asked(texts: &HashMap<String, String>) -> Vec<String> {
        let missing = RefCell::new(Vec::new());
        let t = |key: &str| {
            texts.get(key).cloned().unwrap_or_else(|| {
                missing.borrow_mut().push(key.to_owned());
                key.to_owned()
            })
        };
        let mut command = localize_with(crate::Cli::command(), "meshctl", &t);
        command.build();
        missing.into_inner()
    }

    #[test]
    fn every_language_has_every_text() {
        let read = |json: &str| -> HashMap<String, String> { serde_json::from_str(json).unwrap() };
        let english = read(LOCALES[0].1);
        assert_eq!(asked(&english), Vec::<String>::new());
        for (name, json) in &LOCALES[1..] {
            let texts = read(json);
            let lacking: Vec<&String> =
                english.keys().filter(|k| !texts.contains_key(*k)).collect();
            let extra: Vec<&String> = texts.keys().filter(|k| !english.contains_key(*k)).collect();
            assert!(lacking.is_empty(), "{name} lacks {lacking:?}");
            assert!(extra.is_empty(), "{name} has more than English: {extra:?}");
        }
    }

    #[test]
    fn every_text_the_code_says_is_there() {
        let english: HashMap<String, String> = serde_json::from_str(LOCALES[0].1).unwrap();
        let sources = [
            include_str!("main.rs"),
            include_str!("client.rs"),
            include_str!("config.rs"),
            include_str!("pick.rs"),
            include_str!("show.rs"),
            include_str!("commands.rs"),
        ];
        let mut missing = Vec::new();
        for source in sources {
            for call in ["t(\"", "tf(\""] {
                for (at, _) in source.match_indices(call) {
                    // `expect("` is no call of `t`.
                    let before = source[..at].chars().next_back();
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let rest = &source[at + call.len()..];
                    let key = &rest[..rest.find('"').unwrap()];
                    if !english.contains_key(key) {
                        missing.push(key.to_owned());
                    }
                }
            }
        }
        assert_eq!(missing, Vec::<String>::new());
    }
}
