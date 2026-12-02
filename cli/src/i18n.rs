// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What the command line says, in the language the system speaks: its help
//! and its own messages, from `locales/cli/`. The commands and options keep
//! their names. clap's own errors, a command mistyped, stay in English: they
//! would take rewriting one by one.

use clap::Command;
use meshctl_api::Language;
use std::sync::OnceLock;

/// The language the texts are in, once read.
static LANGUAGE: OnceLock<Language> = OnceLock::new();

/// The system's language, as `LC_ALL`, `LC_MESSAGES` or `LANG` say, in that
/// order: `es_ES.UTF-8` is Spanish. English if meshctl does not speak it.
fn system() -> Language {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .and_then(|value| meshctl_locales::from_tag(&value))
        .unwrap_or(Language::En)
}

/// A text, by its key, English's where the language lacks it; the key itself
/// if there is none, which a test keeps from happening.
pub fn t(key: &str) -> String {
    let language = *LANGUAGE.get_or_init(system);
    meshctl_locales::cli()
        .said(language, key)
        .map_or_else(|| key.to_owned(), str::to_owned)
}

/// A text with its `{name}`s filled in.
pub fn tf(key: &str, values: &[(&str, &str)]) -> String {
    meshctl_locales::fill(&t(key), values)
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
    use std::collections::HashSet;

    /// Every key English has.
    fn english() -> HashSet<&'static str> {
        meshctl_locales::cli().keys(Language::En).collect()
    }

    /// Every key the help asks for that English lacks; that every other
    /// language has what English has is the `locales` crate's to test.
    #[test]
    fn the_help_has_every_text() {
        let english = english();
        let missing = RefCell::new(Vec::new());
        let t = |key: &str| {
            if !english.contains(key) {
                missing.borrow_mut().push(key.to_owned());
            }
            key.to_owned()
        };
        let mut command = localize_with(crate::Cli::command(), "meshctl", &t);
        command.build();
        assert_eq!(missing.into_inner(), Vec::<String>::new());
    }

    #[test]
    fn every_text_the_code_says_is_there() {
        let english = english();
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
                    if !english.contains(key) {
                        missing.push(key.to_owned());
                    }
                }
            }
        }
        assert_eq!(missing, Vec::<String>::new());
    }
}
