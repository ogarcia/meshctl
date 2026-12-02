// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What each command does: asks the daemon, and prints what it answered,
//! for people or, with `--json`, for programs.

use crate::client::Client;
use crate::i18n::{t, tf};
use crate::pick::{self, To};
use crate::show::{self, Names};
use anyhow::{Result, bail};
use meshctl_api::events::ServerMessage;
use meshctl_api::{
    Channel, Conversation, Hop, LinkState, Message, MessageStatus, NewMessage, NewRequest, Node,
    Peer, Radio, RadioId, RadioKind, Request, RequestKind, RequestReply, RequestStatus, Status,
};
use serde::Serialize;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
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

fn link(state: LinkState) -> String {
    t(match state {
        LinkState::Disabled => "link.disabled",
        LinkState::Disconnected => "link.disconnected",
        LinkState::Connecting => "link.connecting",
        LinkState::Syncing => "link.syncing",
        LinkState::Ready => "link.ready",
    })
}

fn battery(level: Option<u32>) -> String {
    match level {
        Some(level) if level > 100 => t("show.plugged"),
        Some(level) => format!("{level}%"),
        None => String::new(),
    }
}

/// `radios`: every radio, and how its link is.
pub fn radios(context: &Context) -> Result<()> {
    let radios = context.radios()?;
    if context.json {
        return json(&radios);
    }
    if radios.is_empty() {
        println!("{}", t("error.no_radios"));
        return Ok(());
    }
    let mut rows = vec![vec![
        t("column.id"),
        t("column.name"),
        t("column.kind"),
        t("column.link"),
        t("column.battery"),
        t("column.unread"),
        t("column.address"),
    ]];
    for radio in radios {
        rows.push(vec![
            radio.id.to_string(),
            radio.name,
            match radio.kind {
                meshctl_api::RadioKind::Meshtastic => "Meshtastic".into(),
                meshctl_api::RadioKind::Meshcore => "MeshCore".into(),
            },
            link(radio.link),
            battery(radio.battery_level),
            if radio.unread > 0 {
                radio.unread.to_string()
            } else {
                String::new()
            },
            radio.address,
        ]);
    }
    print!("{}", show::table(&rows));
    Ok(())
}

/// `chats`: a radio's conversations, the newest first.
pub fn chats(context: &Context) -> Result<()> {
    let radio = context.radio()?;
    let mut chats: Vec<Conversation> = context
        .client
        .get(&format!("/radios/{}/conversations", radio.id))?;
    if context.json {
        return json(&chats);
    }
    let (names, _, _) = context.names(&radio)?;
    chats.sort_by_key(|c| std::cmp::Reverse(c.last.as_ref().map_or(0, |m| m.at)));
    let mut rows = vec![vec![
        t("column.chat"),
        t("column.unread"),
        t("column.when"),
        t("column.last"),
    ]];
    for chat in chats {
        let who = match chat.peer {
            Peer::Channel { channel } => names.channel(channel),
            Peer::Node { node } => names.node(node),
        };
        let unread = match (chat.unread, chat.muted) {
            (0, _) => String::new(),
            (n, false) => n.to_string(),
            (n, true) => tf("show.muted_unread", &[("count", &n.to_string())]),
        };
        let (when, last) = chat.last.as_ref().map_or_else(Default::default, |m| {
            (show::when(m.at), shorten(&text(m), 50))
        });
        rows.push(vec![who, unread, when, last]);
    }
    print!("{}", show::table(&rows));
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

/// `nodes`: those a radio knows, the last heard first; those whose name or
/// id has the filter in it, if one is given.
pub fn nodes(context: &Context, filter: Option<&str>) -> Result<()> {
    let radio = context.radio()?;
    let mut nodes = context.nodes(radio.id)?;
    if let Some(filter) = filter {
        let filter = filter.to_lowercase();
        nodes.retain(|n| {
            [Some(&n.id), n.short_name.as_ref(), n.long_name.as_ref()]
                .into_iter()
                .flatten()
                .any(|s| s.to_lowercase().contains(&filter))
        });
    }
    nodes.sort_by_key(|n| std::cmp::Reverse(n.last_heard.unwrap_or(0)));
    if context.json {
        return json(&nodes);
    }
    let now = show::now();
    let mut rows = vec![vec![
        t("column.id"),
        t("column.short"),
        t("column.name"),
        t("column.hops"),
        t("column.heard"),
        t("column.battery"),
        t("column.marks"),
    ]];
    for node in nodes {
        let hops = match (node.hops_away.or(node.advert_hops), node.via_mqtt) {
            (_, true) => "MQTT".to_owned(),
            (Some(0), _) => t("show.direct"),
            (Some(hops), _) => hops.to_string(),
            (None, _) => String::new(),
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
        rows.push(vec![
            node.id,
            node.short_name.unwrap_or_default(),
            node.long_name.unwrap_or_default(),
            hops,
            node.last_heard
                .map(|at| show::ago(i64::from(at), now))
                .unwrap_or_default(),
            battery(node.battery_level),
            marks,
        ]);
    }
    print!("{}", show::table(&rows));
    Ok(())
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

/// Who wrote a message.
fn sender(message: &Message, names: &Names, radio: &Radio) -> String {
    if message.outgoing {
        return radio
            .node
            .map_or_else(|| t("show.me"), |num| names.node(num));
    }
    if let Some(author) = message.author {
        return names.node(author);
    }
    if message.from == 0 {
        return message.sender_name.clone().unwrap_or_else(|| "?".into());
    }
    message
        .sender_name
        .clone()
        .unwrap_or_else(|| names.node(message.from))
}

/// How a message sent is doing, as a mark after it.
fn status(message: &Message) -> String {
    if !message.outgoing {
        return String::new();
    }
    match message.status {
        MessageStatus::Received => String::new(),
        MessageStatus::Queued | MessageStatus::Sending => " …".into(),
        MessageStatus::Sent => " ✓".into(),
        MessageStatus::Delivered => " ✓✓".into(),
        MessageStatus::Failed => format!(" ✗ {}", message.error.as_deref().unwrap_or_default()),
    }
}

/// A message on a line of its own.
fn line(message: &Message, names: &Names, radio: &Radio) -> String {
    format!(
        "{}  {}: {}{}",
        show::when(message.at),
        sender(message, names, radio),
        text(message),
        status(message)
    )
}

/// `messages`: the last messages of a channel, or with a node.
pub fn messages(context: &Context, to: &str, limit: u32) -> Result<()> {
    let radio = context.radio()?;
    let (names, channels, nodes) = context.names(&radio)?;
    let which = match pick::to(to, &channels, &nodes)? {
        To::Channel(slot) => format!("channel={slot}"),
        To::Node(node) => format!("node={node}"),
    };
    let messages: Vec<Message> = context.client.get(&format!(
        "/radios/{}/messages?{which}&limit={limit}",
        radio.id
    ))?;
    if context.json {
        return json(&messages);
    }
    for message in &messages {
        println!("{}", line(message, &names, &radio));
    }
    Ok(())
}

/// `send`: a message to a channel or a node; with `wait`, until it went,
/// or failed.
pub fn send(context: &Context, to: &str, text: &str, wait: bool) -> Result<()> {
    let radio = context.radio()?;
    let channels = context.channels(&radio)?;
    let nodes = context.nodes(radio.id)?;
    let new = match pick::to(to, &channels, &nodes)? {
        To::Channel(slot) => NewMessage {
            text: text.to_owned(),
            channel: Some(slot),
            node: None,
            reply_id: None,
            emoji: false,
            scope: None,
        },
        To::Node(node) => NewMessage {
            text: text.to_owned(),
            channel: None,
            node: Some(node),
            reply_id: None,
            emoji: false,
            scope: None,
        },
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
        println!("{}", t("send.queued"));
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
        MessageStatus::Delivered => println!("{}", t("send.delivered")),
        _ => println!("{}", t("send.sent")),
    }
    Ok(())
}

/// The radio a message is for, by name, and its conversation.
fn chat_of(message: &Message, names: &Names) -> String {
    if message.to == meshctl_api::BROADCAST {
        names.channel(message.channel)
    } else if message.outgoing {
        names.node(message.to)
    } else {
        names.node(message.from)
    }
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
    let mut shown: std::collections::HashSet<(RadioId, meshctl_api::MessageId)> =
        std::collections::HashSet::new();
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
            eprintln!("{}", t("follow.back"));
        }
        first = false;
        pause = Duration::from_secs(1);
        // What was known of them is read again, as it may have changed.
        known.clear();
        for event in events {
            let Ok(event) = event else {
                eprintln!("{}", t("follow.lost"));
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
                        format!("[{}] ", found.name)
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
                (Some(node), _) => names.node(node),
                (None, Some(hash)) => hash.clone(),
                (None, None) => "?".into(),
            };
            let who = if hop.guess { format!("{who}?") } else { who };
            match hop.snr {
                Some(snr) => format!("{who} ({snr:.1} dB)"),
                None => who,
            }
        })
        .collect::<Vec<_>>()
        .join(" → ")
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
        },
    )?;
    if !context.json {
        eprintln!("{}", tf("trace.waiting", &[("node", &names.node(node))]));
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
            println!("→ {}", route(towards, &names));
            if !back.is_empty() {
                println!("← {}", route(back, &names));
            }
        }
        _ => println!("{}", t("trace.answered")),
    }
    Ok(())
}
