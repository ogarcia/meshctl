// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A pretend Meshtastic radio on TCP, for working on meshctl without one, or
//! without risking one: it sends every part of the configuration and every
//! module these protobufs know, answers admin requests with a passkey, and
//! takes in what it is told to change, so that reading it back shows it.
//! Its one neighbour answers what it is asked for. It transmits nothing,
//! anywhere.
//!
//!     cargo run -p meshctl-fakes --bin fake-meshtastic -- [--config <file>] [--stable] [--clock <offset>] [port] [api port]
//!
//! What it does, its node's file and its API are in the crate's README; the
//! API's reference, at `/docs` on its port.

mod api;
mod behaviour;
mod control;
mod crowd;
mod file;
mod link;
mod mqtt;
mod nodes;
mod radio;
mod scenarios;
mod schema;
mod syslog;
mod talk;

use crate::file::NodeFile;
use crate::radio::{Radio, me};
use meshctl_fakes::scenarios::Start;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

/// Where its API is when nothing else says, for its command line.
const DEFAULT_API: u16 = 4404;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A client of one running, if so started.
    if let Some(code) = meshctl_fakes::command_line(DEFAULT_API) {
        std::process::exit(code);
    }
    let started = meshctl_fakes::started()?;
    let file: NodeFile = match &started.config {
        Some(path) => meshctl_fakes::read(path)?,
        None => NodeFile::default(),
    };
    // Its scenarios from files: those it brings, and those in a directory
    // its file names, by where the file is.
    let dir = file
        .fake
        .scenarios
        .as_ref()
        .map(|dir| match &started.config {
            Some(config) if dir.is_relative() => config.parent().unwrap_or(config).join(dir),
            _ => dir.clone(),
        });
    meshctl_fakes::stories::load(crate::scenarios::STORIES, dir.as_deref())?;
    let scenarios = meshctl_fakes::stories::scenarios(crate::scenarios::SCENARIOS);
    let start =
        meshctl_fakes::scenarios::lines(scenarios, crate::scenarios::COMMANDS, &file.fake.start)?;
    // What it was started with, over its file, over a real radio's port.
    let port = started.port.or(file.fake.port).unwrap_or(4403);
    let api_port = meshctl_fakes::api_port(started.api, file.fake.api, port);
    // Who it is: its number first, as everything reads it, then its name,
    // its ship's, its file's, or one at random.
    let at_random = file.at_random()?;
    radio::set_me(file.starting_num(started.stable_on(port))?);
    let mut radio = Radio::new();
    radio.at_random = at_random;
    file.apply(&mut radio)?;
    if let Some(clock) = started.clock {
        radio.clock.set(clock);
    }
    if at_random.name {
        let taken: std::collections::HashSet<String> = radio
            .nodes
            .iter()
            .filter_map(|peer| peer.info.user.as_ref().map(|u| u.long_name.clone()))
            .collect();
        let named = meshctl_fakes::names::a_name(&taken);
        radio.owner.long_name = named.long;
        radio.owner.short_name = named.short;
    }
    let radio = Arc::new(Mutex::new(radio));
    // Room for a history's packets told at once, for every client and what
    // learns from them.
    let (events, _) = broadcast::channel(1_024);
    // What it hears, learnt, whoever is connected, as the firmware's NodeDB
    // learns from every packet received.
    tokio::spawn(learn(Arc::clone(&radio), events.subscribe()));
    // Its broker read, as its MQTT module and channels are set.
    tokio::spawn(mqtt::run(Arc::clone(&radio), events.clone()));
    // Its log, by syslog, where its network settings say.
    tokio::spawn(syslog::run(Arc::clone(&radio)));
    // The radio as its API and commands reach it.
    let fake: Arc<dyn meshctl_fakes::api::Fake> = Arc::new(api::Api {
        radio: Arc::clone(&radio),
        events: events.clone(),
        ports: (port, api_port),
    });
    // Done before any client is there: what only tells clients goes nowhere.
    for start in &start {
        match start {
            Start::Scenario(line) => {
                let (_, said) = meshctl_fakes::stories::set_up(&fake, line);
                meshctl_fakes::say!("start: {line} -> {said}");
            }
            // Said as every command is.
            Start::Do(line) => {
                meshctl_fakes::commands::run(&fake, line)
                    .map_err(|wrong| format!("fake.start: {line}: {wrong}"))?;
            }
        }
    }
    let serve = {
        let (radio, events) = (Arc::clone(&radio), events.clone());
        move |stream| link::serve(stream, Arc::clone(&radio), events.clone())
    };
    let one_client = file.fake.one_client.unwrap_or(false);
    let api = api_port.map(|api_port| meshctl_fakes::Api {
        port: api_port,
        address: file.fake.listen.unwrap_or([127, 0, 0, 1].into()),
        router: meshctl_fakes::api::router(fake),
    });
    // As named, by its file or as it started: said as it listens; loud,
    // if it may publish.
    let (name, uplink) = {
        let radio = radio.lock().unwrap();
        (radio.owner.long_name.clone(), radio.mqtt_uplink.clone())
    };
    if uplink.is_some() {
        radio.lock().unwrap().say_uplink();
    }
    let name = match uplink {
        Some(broker) => format!("{name}, MAY PUBLISH TO {broker}"),
        None => name,
    };
    meshctl_fakes::run(
        port,
        api,
        &format!("fake radio !{:08x}, {name}", me()),
        one_client,
        started.ready_file.as_deref(),
        serve,
    )
    .await
}

/// Learns from every packet the radio hears what each node says, as the
/// firmware does from each it receives: in one place, for whatever made it
/// heard, a client there or not.
async fn learn(radio: Arc<Mutex<Radio>>, mut heard: broadcast::Receiver<radio::Event>) {
    loop {
        match heard.recv().await {
            Ok(radio::Event::Heard(packet)) => radio
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .heard(&packet),
            Ok(_) => {}
            // Behind: what it missed is lost to it, as to a radio too busy.
            Err(broadcast::error::RecvError::Lagged(missed)) => {
                meshctl_fakes::say!("{missed} packets heard too fast to learn from");
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}
