// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! meshctl, the command line: a client of the daemon's API, as the panel
//! is, never of the radios themselves. It shares the daemon's link to them,
//! and what it kept, with every other client.
//!
//! Its help comes in the system's language (see [`i18n`]), its commands and
//! options always in English.

mod client;
mod commands;
mod config;
mod i18n;
mod pick;
mod show;

use clap::{ArgAction, CommandFactory, FromArgMatches, Parser, Subcommand};
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "meshctl",
    version,
    disable_help_flag = true,
    disable_version_flag = true,
    disable_help_subcommand = true
)]
pub struct Cli {
    #[arg(long, env = "MESHCTL_URL", hide_env_values = true, global = true)]
    url: Option<String>,

    // The daemon's own variable: on its machine, the same token for both.
    #[arg(long, env = "MESHCTL_TOKEN", hide_env_values = true, global = true)]
    token: Option<String>,

    #[arg(
        short,
        long,
        env = "MESHCTL_RADIO",
        hide_env_values = true,
        global = true
    )]
    radio: Option<String>,

    #[arg(long, global = true)]
    json: bool,

    #[arg(short, long, action = ArgAction::Help, global = true)]
    help: Option<bool>,

    #[arg(short = 'V', long, action = ArgAction::Version)]
    version: Option<bool>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Radios,
    Chats,
    Nodes {
        filter: Option<String>,
    },
    Messages {
        to: String,
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: u32,
    },
    Search {
        #[arg(required = true, num_args = 1..)]
        text: Vec<String>,
        #[arg(short = 'i', long = "in")]
        chat: Vec<String>,
        #[arg(short, long)]
        by: Option<String>,
        #[arg(long)]
        relevance: bool,
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: u32,
    },
    Send {
        to: String,
        #[arg(required = true, num_args = 1..)]
        text: Vec<String>,
        #[arg(short, long)]
        wait: bool,
    },
    Follow,
    Trace {
        node: String,
    },
}

fn run(cli: Cli) -> anyhow::Result<()> {
    let settings = config::Settings::new(cli.url, cli.token, cli.radio, config::read()?);
    let context = commands::Context {
        client: client::Client::new(&settings),
        radio: settings.radio.clone(),
        json: cli.json,
    };
    match cli.command {
        Command::Radios => commands::radios(&context),
        Command::Chats => commands::chats(&context),
        Command::Nodes { filter } => commands::nodes(&context, filter.as_deref()),
        Command::Messages { to, limit } => commands::messages(&context, &to, limit),
        Command::Search {
            text,
            chat,
            by,
            relevance,
            limit,
        } => commands::search(
            &context,
            &commands::Search {
                text: &text.join(" "),
                chats: &chat,
                by: by.as_deref(),
                relevance,
                limit,
            },
        ),
        Command::Send { to, text, wait } => commands::send(&context, &to, &text.join(" "), wait),
        Command::Follow => commands::follow(&context),
        Command::Trace { node } => commands::trace(&context, &node),
    }
}

fn main() -> ExitCode {
    // The event stream's TLS, when the daemon is reached so, with ring as
    // the API's own requests have it: deprecated by rustls for lacking
    // post-quantum key exchange, and kept on purpose, as `tls_config` in
    // core's mqtt_proxy.rs tells, with what to change should rustls drop it.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let matches = i18n::localize(Cli::command()).get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => err.exit(),
    };
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let causes: Vec<String> = err.chain().map(ToString::to_string).collect();
            anstream::eprintln!(
                "{} {}",
                show::paint("meshctl:", show::style::BAD.bold()),
                causes.join(": ")
            );
            ExitCode::FAILURE
        }
    }
}
