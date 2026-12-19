// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A pretend MeshCore companion radio on TCP, for working on meshctl without
//! one, or without risking one: it speaks the companion protocol as the
//! firmware does, keeps its contacts and channels, queues the messages it
//! hears to be pulled, and acknowledges direct messages sent to it. It
//! transmits nothing, anywhere.
//!
//!     cargo run -p meshctl-fakes --bin fake-meshcore -- [--config <file>] [--stable] [--clock <offset>] [port] [api port]
//!
//! What it does, its contacts, its node's file and its API are in the
//! crate's README; the API's reference, at `/docs` on its port.

mod api;
mod commands;
mod console;
mod control;
mod crowd;
mod file;
mod frames;
mod link;
mod made;
mod nodes;
mod radio;
mod remote;
mod scenarios;
mod talk;

use crate::file::NodeFile;
use crate::radio::Radio;
use meshctl_fakes::scenarios::Start;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

/// Where its API is when nothing else says, for its command line.
const DEFAULT_API: u16 = 5001;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A client of one running, if so started.
    if let Some(code) = meshctl_fakes::command_line(DEFAULT_API) {
        std::process::exit(code);
    }
    meshctl_fakes::set_slots(radio::MAX_CHANNELS);
    let started = meshctl_fakes::started()?;
    let file: NodeFile = match &started.config {
        Some(path) => meshctl_fakes::read(path)?,
        None => NodeFile::default(),
    };
    // What it was started with, over its file, over a real radio's port.
    let port = started.port.or(file.fake.port).unwrap_or(5000);
    let api_port = meshctl_fakes::api_port(started.api, file.fake.api, port);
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
    // Who it is: its key first, as everything reads it, then its name, its
    // ship's, its file's, or one at random.
    let at_random = file.at_random()?;
    radio::set_me(file.starting_key(started.stable_on(port))?);
    let mut radio = Radio::new();
    radio.at_random = at_random;
    file.apply(&mut radio)?;
    if let Some(clock) = started.clock {
        radio.clock.set(clock);
    }
    if at_random.name {
        let taken: std::collections::HashSet<String> =
            radio.contacts.iter().map(|c| c.name.clone()).collect();
        radio.name = meshctl_fakes::names::a_name(&taken).long;
    }
    let radio = Arc::new(Mutex::new(radio));
    let (events, _) = broadcast::channel(64);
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
    // Its repeaters and sensors read their sensors now and then, and send
    // what moved, as subscribed.
    tokio::spawn(nodes::read_sensors(Arc::clone(&radio), events.clone()));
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
    // As named, by its file or as it started: said as it listens.
    let name = radio.lock().unwrap().name.clone();
    meshctl_fakes::run(
        port,
        api,
        &format!(
            "fake MeshCore radio {}, {name}",
            meshctl_fakes::hex(&radio::me()[..6])
        ),
        one_client,
        started.ready_file.as_deref(),
        serve,
    )
    .await
}
