// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What each command does: asks the daemon, and prints what it answered,
//! for people or, with `--json`, for programs. What only reads goes to
//! every radio when none is said; what sends, to the one said, or the only
//! one.

use crate::client::Client;
use crate::i18n::{t, tf};
use crate::pick::{self, To};
use crate::show::{self, Cell, Names, paint, style};
use anstream::{eprintln, print, println};
use anyhow::{Result, bail};
use meshctl_api::events::ServerMessage;
use meshctl_api::{
    Channel, Conversation, Hop, LinkState, Message, MessageHit, MessageStatus, NewMessage,
    NewRequest, Node, Peer, Radio, RadioId, RadioKind, Request, RequestKind, RequestReply,
    RequestStatus, Status,
};
use serde::Serialize;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long `send --wait` waits for a message to go.
const SEND_WAIT: Duration = Duration::from_secs(120);

/// How long a traceroute is waited for: the daemon gives up at two minutes.
const TRACE_WAIT: Duration = Duration::from_secs(150);

/// What the command line was given that every command may use.
pub struct Context {
    pub client: Client,
    pub radio: Option<String>,
    pub json: bool,
}

impl Context {
    fn radios(&self) -> Result<Vec<Radio>> {
        self.client.get("/radios")
    }

    /// The radio meant, as given or the only one.
    fn radio(&self) -> Result<Radio> {
        let radios = self.radios()?;
        pick::radio(&radios, self.radio.as_deref()).cloned()
    }

    /// The radios meant, for what only reads: the one given, or all.
    fn radios_meant(&self) -> Result<Vec<Radio>> {
        let radios = self.radios()?;
        Ok(pick::radios(&radios, self.radio.as_deref())?
            .into_iter()
            .cloned()
            .collect())
    }

    /// A radio's channels, those of a Meshtastic radio with no name of their
    /// own named as the panel and the radio name them: by its modem preset.
    fn channels(&self, radio: &Radio) -> Result<Vec<Channel>> {
        let mut channels: Vec<Channel> =
            self.client.get(&format!("/radios/{}/channels", radio.id))?;
        if radio.kind == RadioKind::Meshtastic && channels.iter().any(|c| c.name.is_empty()) {
            let status: Status = self.client.get(&format!("/radios/{}/status", radio.id))?;
            if let Some(local) = status.local {
                let name = meshctl_api::unnamed_channel(local.modem_preset.as_deref());
                for channel in channels.iter_mut().filter(|c| c.name.is_empty()) {
                    channel.name.clone_from(&name);
                }
            }
        }
        Ok(channels)
    }

    fn nodes(&self, radio: RadioId) -> Result<Vec<Node>> {
        self.client.get(&format!("/radios/{radio}/nodes"))
    }

    fn names(&self, radio: &Radio) -> Result<(Names, Vec<Channel>, Vec<Node>)> {
        let channels = self.channels(radio)?;
        let nodes = self.nodes(radio.id)?;
        Ok((Names::new(nodes.clone(), &channels), channels, nodes))
    }
}

/// Something as JSON, for programs.
fn json<T: Serialize>(value: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn link(state: LinkState) -> Cell {
    let (key, style) = match state {
        LinkState::Disabled => ("link.disabled", style::DIM),
        LinkState::Disconnected => ("link.disconnected", style::BAD),
        LinkState::Connecting => ("link.connecting", style::WAITING),
        LinkState::Syncing => ("link.syncing", style::WAITING),
        LinkState::Ready => ("link.ready", style::GOOD),
    };
    Cell::new(t(key), style)
}

fn battery(level: Option<u32>) -> Cell {
    match level {
        Some(level) if level > 100 => Cell::new(t("show.plugged"), style::DIM),
        Some(level) if level <= 20 => Cell::new(format!("{level}%"), style::BAD),
        Some(level) => Cell::new(format!("{level}%"), style::PLAIN),
        None => String::new().into(),
    }
}

fn unread(count: u32, muted: bool) -> Cell {
    match (count, muted) {
        (0, _) => String::new().into(),
        (n, false) => Cell::new(n.to_string(), style::UNREAD),
        (n, true) => Cell::new(
            tf("show.muted_unread", &[("count", &n.to_string())]),
            style::DIM,
        ),
    }
}

/// `radios`: every radio, by its number in the list, and how its link is.
pub fn radios(context: &Context) -> Result<()> {
    let radios = context.radios()?;
    if context.json {
        return json(&radios);
    }
    if radios.is_empty() {
        println!("{}", t("error.no_radios"));
        return Ok(());
    }
    let heading = [
        t("column.number"),
        t("column.name"),
        t("column.kind"),
        t("column.link"),
        t("column.battery"),
        t("column.unread"),
        t("column.address"),
    ];
    let rows: Vec<Vec<Cell>> = radios
        .into_iter()
        .enumerate()
        .map(|(at, radio)| {
            vec![
                Cell::new((at + 1).to_string(), style::RADIO),
                Cell::new(radio.name, style::RADIO),
                match radio.kind {
                    RadioKind::Meshtastic => "Meshtastic".to_owned().into(),
                    RadioKind::Meshcore => "MeshCore".to_owned().into(),
                },
                link(radio.link),
                battery(radio.battery_level),
                unread(radio.unread, false),
                Cell::new(radio.address, style::DIM),
            ]
        })
        .collect();
    print!("{}", show::table(&heading, &rows));
    Ok(())
}

/// A conversation's name, in its colour: a channel's, or a node's.
fn chat_cell(peer: Peer, names: &Names) -> Cell {
    match peer {
        Peer::Channel { channel } => Cell::new(names.channel(channel), style::CHANNEL),
        Peer::Node { node } => Cell::new(names.node(node), show::node_style(node)),
    }
}

/// `chats`: the conversations, the newest first; of every radio if none
/// is said, each with its radio.
pub fn chats(context: &Context) -> Result<()> {
    let radios = context.radios_meant()?;
    let several = radios.len() > 1;
    let mut found = Vec::new();
    for radio in radios {
        let chats: Vec<Conversation> = context
            .client
            .get(&format!("/radios/{}/conversations", radio.id))?;
        found.push((radio, chats));
    }
    if context.json {
        return match found.as_slice() {
            [(_, chats)] => json(chats),
            _ => json(
                &found
                    .iter()
                    .map(|(radio, chats)| {
                        serde_json::json!({ "radio": radio.id, "conversations": chats })
                    })
                    .collect::<Vec<_>>(),
            ),
        };
    }
    let mut rows = Vec::new();
    for (radio, chats) in found {
        let (names, _, _) = context.names(&radio)?;
        for chat in chats {
            let at = chat.last.as_ref().map_or(0, |m| m.at);
            let (when, last) = chat.last.as_ref().map_or_else(
                || (String::new(), String::new()),
                |m| (show::when(m.at), shorten(&text(m), 50)),
            );
            let mut row = vec![
                chat_cell(chat.peer, &names),
                unread(chat.unread, chat.muted),
                Cell::new(when, style::DIM),
                last.into(),
            ];
            if several {
                row.insert(0, Cell::new(radio.name.clone(), style::RADIO));
            }
            rows.push((at, row));
        }
    }
    rows.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut heading = vec![
        t("column.chat"),
        t("column.unread"),
        t("column.when"),
        t("column.last"),
    ];
    if several {
        heading.insert(0, t("column.radio"));
    }
    let rows: Vec<Vec<Cell>> = rows.into_iter().map(|(_, row)| row).collect();
    print!("{}", show::table(&heading, &rows));
    Ok(())
}

/// A text cut to so many characters, with an ellipsis if it was.
fn shorten(text: &str, most: usize) -> String {
    let text = text.replace('\n', " ");
    if text.chars().count() <= most {
        text
    } else {
        format!("{}…", text.chars().take(most - 1).collect::<String>())
    }
}

/// `nodes`: those the radios know, the last heard first; those whose name
/// or id has the filter in it, if one is given. Of every radio if none is
/// said, each with its radio.
pub fn nodes(context: &Context, filter: Option<&str>) -> Result<()> {
    let radios = context.radios_meant()?;
    let several = radios.len() > 1;
    let filter = filter.map(str::to_lowercase);
    let mut found = Vec::new();
    for radio in radios {
        let mut nodes = context.nodes(radio.id)?;
        if let Some(filter) = &filter {
            nodes.retain(|n| {
                [Some(&n.id), n.short_name.as_ref(), n.long_name.as_ref()]
                    .into_iter()
                    .flatten()
                    .any(|s| s.to_lowercase().contains(filter))
            });
        }
        nodes.sort_by_key(|n| std::cmp::Reverse(n.last_heard.unwrap_or(0)));
        found.push((radio, nodes));
    }
    if context.json {
        return match found.as_slice() {
            [(_, nodes)] => json(nodes),
            _ => json(
                &found
                    .iter()
                    .map(|(radio, nodes)| serde_json::json!({ "radio": radio.id, "nodes": nodes }))
                    .collect::<Vec<_>>(),
            ),
        };
    }
    let now = show::now();
    let mut rows = Vec::new();
    for (radio, nodes) in found {
        for node in nodes {
            let heard = node.last_heard.unwrap_or(0);
            let mut row = node_row(node, now);
            if several {
                row.insert(0, Cell::new(radio.name.clone(), style::RADIO));
            }
            rows.push((heard, row));
        }
    }
    rows.sort_by_key(|(heard, _)| std::cmp::Reverse(*heard));
    let mut heading = vec![
        t("column.id"),
        t("column.short"),
        t("column.name"),
        t("column.hops"),
        t("column.heard"),
        t("column.battery"),
        t("column.marks"),
    ];
    if several {
        heading.insert(0, t("column.radio"));
    }
    let rows: Vec<Vec<Cell>> = rows.into_iter().map(|(_, row)| row).collect();
    print!("{}", show::table(&heading, &rows));
    Ok(())
}

/// A node, as a row of `nodes`.
fn node_row(node: Node, now: i64) -> Vec<Cell> {
    let hops = match (node.hops_away.or(node.advert_hops), node.via_mqtt) {
        (_, true) => Cell::new("MQTT", style::DIM),
        (Some(0), _) => Cell::new(t("show.direct"), style::GOOD),
        (Some(hops), _) => hops.to_string().into(),
        (None, _) => String::new().into(),
    };
    let marks = [
        (node.favorite, "★"),
        (node.muted, "🔕"),
        (node.ignored, "⊘"),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, mark)| *mark)
    .collect::<String>();
    vec![
        Cell::new(node.id, style::DIM),
        Cell::new(
            node.short_name.unwrap_or_default(),
            show::node_style(node.num),
        ),
        node.long_name.unwrap_or_default().into(),
        hops,
        node.last_heard
            .map(|at| show::ago(i64::from(at), now))
            .unwrap_or_default()
            .into(),
        battery(node.battery_level),
        Cell::new(marks, style::MARK),
    ]
}

/// A message's text as it reads: a position's place, a reaction's emoji.
fn text(message: &Message) -> String {
    if let Some(position) = &message.position {
        return tf(
            "show.position",
            &[
                ("lat", &format!("{:.5}", position.latitude)),
                ("lon", &format!("{:.5}", position.longitude)),
            ],
        );
    }
    if message.emoji {
        return tf("show.reacted", &[("emoji", &message.text)]);
    }
    message.text.clone()
}

/// Who wrote a message, in their colour.
fn sender(message: &Message, names: &Names, radio: &Radio) -> String {
    if message.outgoing {
        let me = radio
            .node
            .map_or_else(|| t("show.me"), |num| names.node(num));
        return paint(&me, style::ME);
    }
    let (name, num) = if let Some(author) = message.author {
        (names.node(author), author)
    } else if message.from == 0 {
        (message.sender_name.clone().unwrap_or_else(|| "?".into()), 0)
    } else {
        (
            message
                .sender_name
                .clone()
                .unwrap_or_else(|| names.node(message.from)),
            message.from,
        )
    };
    // A MeshCore channel's senders have no number: told apart by name.
    let num = if num == 0 {
        name.bytes()
            .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)))
    } else {
        num
    };
    paint(&name, show::node_style(num))
}

/// How a message sent is doing, as a mark after it.
fn status(message: &Message) -> String {
    if !message.outgoing {
        return String::new();
    }
    match message.status {
        MessageStatus::Received => String::new(),
        MessageStatus::Queued | MessageStatus::Sending => {
            format!(" {}", paint("…", style::WAITING))
        }
        MessageStatus::Sent => format!(" {}", paint("✓", style::GOOD)),
        MessageStatus::Delivered => format!(" {}", paint("✓✓", style::GOOD)),
        MessageStatus::Failed => format!(
            " {}",
            paint(
                &format!("✗ {}", message.error.as_deref().unwrap_or_default()),
                style::BAD
            )
        ),
    }
}

/// A message on a line of its own.
fn line(message: &Message, names: &Names, radio: &Radio) -> String {
    let body = text(message);
    let body = if message.emoji || message.position.is_some() {
        paint(&body, style::DIM)
    } else {
        body
    };
    format!(
        "{}  {}: {}{}",
        paint(&show::when(message.at), style::DIM),
        sender(message, names, radio),
        body,
        status(message)
    )
}

/// `messages`: the last messages of a channel, or with a node; looked for
/// in every radio if none is said, those of each radio that has it.
pub fn messages(context: &Context, to: &str, limit: u32) -> Result<()> {
    let radios = context.radios_meant()?;
    let several = radios.len() > 1;
    let mut found = Vec::new();
    let mut refused = None;
    for radio in radios {
        let (names, channels, nodes) = context.names(&radio)?;
        match pick::to(to, &channels, &nodes) {
            Ok(which) => found.push((radio, names, which)),
            // Alone, why it is not there; among several, only if none has it.
            Err(err) if !several => return Err(err),
            Err(err) => {
                refused.get_or_insert(err);
            }
        }
    }
    if found.is_empty() {
        match refused {
            Some(err) => return Err(err),
            None => bail!(tf("error.nothing_named", &[("what", to)])),
        }
    }
    let mut read = Vec::new();
    for (radio, names, which) in found {
        let query = match which {
            To::Channel(slot) => format!("channel={slot}"),
            To::Node(node) => format!("node={node}"),
        };
        let messages: Vec<Message> = context.client.get(&format!(
            "/radios/{}/messages?{query}&limit={limit}",
            radio.id
        ))?;
        read.push((radio, names, which, messages));
    }
    // Among several, those that have said nothing there are left out.
    if several && read.iter().any(|(_, _, _, messages)| !messages.is_empty()) {
        read.retain(|(_, _, _, messages)| !messages.is_empty());
    }
    if context.json {
        return match read.as_slice() {
            [(_, _, _, messages)] if !several => json(messages),
            _ => json(
                &read
                    .iter()
                    .map(|(radio, _, _, messages)| {
                        serde_json::json!({ "radio": radio.id, "messages": messages })
                    })
                    .collect::<Vec<_>>(),
            ),
        };
    }
    for (at, (radio, names, which, messages)) in read.iter().enumerate() {
        if several {
            if at > 0 {
                println!();
            }
            let peer = match *which {
                To::Channel(channel) => Peer::Channel { channel },
                To::Node(node) => Peer::Node { node },
            };
            let chat = chat_cell(peer, names);
            println!(
                "{} · {}",
                paint(&radio.name, style::RADIO),
                paint(&chat.text, chat.style)
            );
        }
        for message in messages {
            println!("{}", line(message, names, radio));
        }
    }
    Ok(())
}

/// What to look for in a radio's messages, and where.
pub struct Search<'a> {
    pub text: &'a str,
    /// Only in these conversations; in any, if none.
    pub chats: &'a [String],
    /// Only those this node wrote, or, on MeshCore, whoever gave this name.
    pub by: Option<&'a str>,
    /// The most relevant first, instead of the newest.
    pub relevance: bool,
    pub limit: u32,
}

/// `search`: the messages with every word looked for, by conversation,
/// each first where one of its messages first came, the newest or the most
/// relevant first; in every radio if none is said, those of each radio
/// where what narrows it is.
pub fn search(context: &Context, search: &Search) -> Result<()> {
    let radios = context.radios_meant()?;
    let several = radios.len() > 1;
    let mut read = Vec::new();
    let mut refused = None;
    for radio in radios {
        let (names, channels, nodes) = context.names(&radio)?;
        let query = match search_query(search, &radio, &channels, &nodes) {
            Ok(query) => query,
            // Alone, why it is not there; among several, only if none has it.
            Err(err) if !several => return Err(err),
            Err(err) => {
                refused.get_or_insert(err);
                continue;
            }
        };
        let hits: Vec<MessageHit> = context
            .client
            .get_query(&format!("/radios/{}/messages/search", radio.id), &query)?;
        read.push((radio, names, hits));
    }
    if read.is_empty()
        && let Some(err) = refused
    {
        return Err(err);
    }
    // Among several, those where nothing was found are left out.
    if several {
        read.retain(|(_, _, hits)| !hits.is_empty());
    }
    if context.json {
        return match read.as_slice() {
            [(_, _, hits)] if !several => json(hits),
            _ => json(
                &read
                    .iter()
                    .map(|(radio, _, hits)| serde_json::json!({ "radio": radio.id, "hits": hits }))
                    .collect::<Vec<_>>(),
            ),
        };
    }
    if read.iter().all(|(_, _, hits)| hits.is_empty()) {
        println!("{}", paint(&t("search.none"), style::DIM));
        return Ok(());
    }
    let mut first = true;
    for (radio, names, hits) in &read {
        let mut peers: Vec<Peer> = Vec::new();
        for hit in hits {
            if !peers.contains(&hit.peer) {
                peers.push(hit.peer);
            }
        }
        for peer in peers {
            if !first {
                println!();
            }
            first = false;
            let chat = chat_cell(peer, names);
            if several {
                println!(
                    "{} · {}",
                    paint(&radio.name, style::RADIO),
                    paint(&chat.text, chat.style)
                );
            } else {
                println!("{}", paint(&chat.text, chat.style));
            }
            for hit in hits.iter().filter(|hit| hit.peer == peer) {
                println!("{}", line(&hit.message, names, radio));
            }
        }
    }
    Ok(())
}

/// A search's query for a radio: the conversations and the author by what
/// that radio has.
fn search_query(
    search: &Search,
    radio: &Radio,
    channels: &[Channel],
    nodes: &[Node],
) -> Result<Vec<(&'static str, String)>> {
    let mut query = vec![
        ("q", search.text.to_owned()),
        ("limit", search.limit.to_string()),
    ];
    let (mut picked_channels, mut picked_nodes) = (Vec::new(), Vec::new());
    for chat in search.chats {
        match pick::to(chat, channels, nodes)? {
            To::Channel(slot) => picked_channels.push(slot.to_string()),
            To::Node(node) => picked_nodes.push(node.to_string()),
        }
    }
    if !picked_channels.is_empty() {
        query.push(("channels", picked_channels.join(",")));
    }
    if !picked_nodes.is_empty() {
        query.push(("nodes", picked_nodes.join(",")));
    }
    if let Some(by) = search.by {
        match pick::node(by, nodes) {
            Ok(node) => query.push(("author", node.to_string())),
            // On a MeshCore channel, a name is all a sender may have.
            Err(_) if radio.kind == RadioKind::Meshcore => query.push(("sender", by.to_owned())),
            Err(err) => return Err(err),
        }
    }
    if search.relevance {
        query.push(("order", "relevance".to_owned()));
    }
    Ok(query)
}

/// `send`: a message to a channel or a node; with `wait`, until it went,
/// or failed.
pub fn send(context: &Context, to: &str, text: &str, wait: bool) -> Result<()> {
    let radio = context.radio()?;
    let channels = context.channels(&radio)?;
    let nodes = context.nodes(radio.id)?;
    let (channel, node) = match pick::to(to, &channels, &nodes)? {
        To::Channel(slot) => (Some(slot), None),
        To::Node(node) => (None, Some(node)),
    };
    let new = NewMessage {
        text: text.to_owned(),
        channel,
        node,
        reply_id: None,
        emoji: false,
        scope: None,
    };
    // Listened to first, so that nothing it becomes is missed.
    let events = if wait {
        Some(context.client.events()?)
    } else {
        None
    };
    let sent: Message = context
        .client
        .post(&format!("/radios/{}/messages", radio.id), &new)?;
    let Some(events) = events else {
        if context.json {
            return json(&sent);
        }
        println!("{}", paint(&t("send.queued"), style::WAITING));
        return Ok(());
    };
    let deadline = Instant::now() + SEND_WAIT;
    let mut status = sent.status;
    let mut error = sent.error.clone();
    while matches!(status, MessageStatus::Queued | MessageStatus::Sending) {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(Ok(ServerMessage::MessageStatus {
                radio: r,
                id,
                status: now,
                error: why,
                ..
            })) if r == radio.id && id == sent.id => {
                status = now;
                error = why;
            }
            Ok(Ok(ServerMessage::Message { radio: r, message }))
                if r == radio.id && message.id == sent.id =>
            {
                status = message.status;
                error = message.error;
            }
            Ok(Ok(_)) => {}
            Ok(Err(err)) => return Err(err),
            Err(_) => bail!(t("send.not_yet")),
        }
    }
    if context.json {
        return json(&serde_json::json!({ "id": sent.id, "status": status, "error": error }));
    }
    match status {
        MessageStatus::Failed => bail!(tf(
            "send.failed",
            &[("error", error.as_deref().unwrap_or("?"))]
        )),
        MessageStatus::Delivered => println!("{}", paint(&t("send.delivered"), style::GOOD)),
        _ => println!("{}", paint(&t("send.sent"), style::GOOD)),
    }
    Ok(())
}

/// The conversation a message is in, in its colour.
fn chat_of(message: &Message, names: &Names) -> String {
    let peer = if message.to == meshctl_api::BROADCAST {
        Peer::Channel {
            channel: message.channel,
        }
    } else if message.outgoing {
        Peer::Node { node: message.to }
    } else {
        Peer::Node { node: message.from }
    };
    let chat = chat_cell(peer, names);
    paint(&chat.text, chat.style)
}

/// `follow`: the messages heard and sent, as they come, until stopped;
/// with `--json`, every event the daemon sends, one per line. Following
/// again when the daemon goes away, until it is back.
pub fn follow(context: &Context) -> Result<()> {
    let only = match &context.radio {
        Some(_) => Some(context.radio()?.id),
        None => None,
    };
    let mut known: HashMap<RadioId, (Radio, Names)> = HashMap::new();
    // A message sent comes as queued, and again as it goes: shown once.
    let mut shown: HashSet<(RadioId, meshctl_api::MessageId)> = HashSet::new();
    let mut pause = Duration::from_secs(1);
    let mut first = true;
    loop {
        let events = match context.client.events() {
            Ok(events) => events,
            // The first time, that it cannot is the answer.
            Err(err) if first => return Err(err),
            Err(_) => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_secs(30));
                continue;
            }
        };
        if !first {
            eprintln!("{}", paint(&t("follow.back"), style::GOOD));
        }
        first = false;
        pause = Duration::from_secs(1);
        // What was known of them is read again, as it may have changed.
        known.clear();
        for event in events {
            let Ok(event) = event else {
                eprintln!("{}", paint(&t("follow.lost"), style::WAITING));
                break;
            };
            if context.json {
                println!("{}", serde_json::to_string(&event)?);
                continue;
            }
            match event {
                ServerMessage::Message { radio, message } if only.is_none_or(|o| o == radio) => {
                    if !shown.insert((radio, message.id)) {
                        continue;
                    }
                    let (found, names) = match known.entry(radio) {
                        Entry::Occupied(entry) => entry.into_mut(),
                        Entry::Vacant(entry) => {
                            let radios = context.radios()?;
                            let Some(found) = radios.into_iter().find(|r| r.id == radio) else {
                                continue;
                            };
                            let (names, _, _) = context.names(&found)?;
                            entry.insert((found, names))
                        }
                    };
                    let prefix = if only.is_some() {
                        String::new()
                    } else {
                        format!("{} · ", paint(&found.name, style::RADIO))
                    };
                    println!(
                        "{prefix}{}  {}",
                        chat_of(&message, names),
                        line(&message, names, found)
                    );
                }
                ServerMessage::Node { radio, node } => {
                    if let Some((_, names)) = known.get_mut(&radio) {
                        names.learn(node);
                    }
                }
                ServerMessage::Radios | ServerMessage::Synced { .. } | ServerMessage::Lagged => {
                    known.clear();
                }
                _ => {}
            }
        }
    }
}

/// A route, hop by hop, with how well each heard the one before.
fn route(hops: &[Hop], names: &Names) -> String {
    hops.iter()
        .map(|hop| {
            let who = match (hop.node, &hop.hash) {
                (Some(node), _) => paint(&names.node(node), show::node_style(node)),
                (None, Some(hash)) => paint(hash, style::DIM),
                (None, None) => "?".into(),
            };
            let who = if hop.guess { format!("{who}?") } else { who };
            match hop.snr {
                Some(snr) => format!("{who} {}", paint(&format!("({snr:.1} dB)"), style::DIM)),
                None => who,
            }
        })
        .collect::<Vec<_>>()
        .join(&paint(" → ", style::DIM))
}

/// `trace`: the route to a node and back.
pub fn trace(context: &Context, wanted: &str) -> Result<()> {
    let radio = context.radio()?;
    let (names, _, nodes) = context.names(&radio)?;
    let node = pick::node(wanted, &nodes)?;
    let events = context.client.events()?;
    let mut request: Request = context.client.post(
        &format!("/radios/{}/requests", radio.id),
        &NewRequest {
            node,
            kind: RequestKind::Traceroute,
            channel: 0,
            seconds: None,
            route: None,
        },
    )?;
    if !context.json {
        let who = paint(&names.node(node), show::node_style(node));
        eprintln!("{}", tf("trace.waiting", &[("node", &who)]));
    }
    let deadline = Instant::now() + TRACE_WAIT;
    while request.status == RequestStatus::Pending {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(Ok(ServerMessage::Request {
                radio: r,
                request: now,
            })) if r == radio.id && now.id == request.id => {
                request = now;
            }
            Ok(Ok(_)) => {}
            Ok(Err(err)) => return Err(err),
            Err(_) => bail!(t("trace.not_yet")),
        }
    }
    if context.json {
        return json(&request);
    }
    if request.status == RequestStatus::Failed {
        bail!(tf(
            "trace.failed",
            &[("error", request.error.as_deref().unwrap_or("?"))]
        ));
    }
    match &request.reply {
        Some(RequestReply::Traceroute { towards, back }) => {
            println!("{} {}", paint("→", style::GOOD), route(towards, &names));
            if !back.is_empty() {
                println!("{} {}", paint("←", style::GOOD), route(back, &names));
            }
        }
        _ => println!("{}", t("trace.answered")),
    }
    Ok(())
}
