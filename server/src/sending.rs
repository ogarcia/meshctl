// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The messages each radio sends, one after another, whoever writes them:
//! the panel open in several places, its automatic replies, its reactions.
//! A Meshtastic radio drops a text, a reaction among them, sent within 2 s
//! of the last one its client sent, and answers it with a routing error;
//! so each waits its turn here, kept as waiting meanwhile, rather than go
//! together and one of them be lost. A MeshCore radio queues them itself:
//! there they go at once, but in turn all the same.
//!
//! A Meshtastic radio's queue to the air holds 16 packets. When it is full
//! it drops what it has no room for, and says so only in the QueueStatus
//! it answers with: so a message is not handed over while the radio last
//! said it had no room, until it says it has, and one it dropped waits for
//! room and goes again.

use crate::radios::{Change, Radios};
use meshctl_api::{MessageId, MessageStatus, RadioId};
use meshctl_core::mesh::Event;
use meshctl_core::radio::{Mesh, OutgoingText, Protocol, SendError};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

/// How long after the last text a Meshtastic radio takes another: 2 s, as
/// its firmware counts it, and a little more for the time it takes to get
/// there.
const TEXT_SPACING: Duration = Duration::from_millis(2_200);

/// The routing error a Meshtastic radio answers a text sent too soon with.
pub(crate) const TOO_SOON: &str = "RATE_LIMIT_EXCEEDED";

/// Why a message did not go, its radio's queue to the air full each time
/// it was handed over.
const QUEUE_FULL: &str = "TX_QUEUE_FULL";

/// How long a Meshtastic radio takes to say how it took a packet: at once,
/// as a rule; a radio that says nothing took it.
const QUEUE_ANSWER: Duration = Duration::from_secs(2);

/// How long a message waits for room in its radio's full queue to the air:
/// after that it is handed over all the same, and the radio says.
const ROOM_WAIT: Duration = Duration::from_secs(60);

/// How many times a message is handed over while its radio's queue to the
/// air has no room for it, before it is given up.
const QUEUE_TRIES: u32 = 3;

/// A message waiting its turn.
pub(crate) struct Waiting {
    /// As kept, waiting.
    pub message: MessageId,
    /// As it goes to the radio.
    pub outgoing: OutgoingText,
    /// Told whether it went, once it went or could not.
    pub done: Option<oneshot::Sender<bool>>,
}

/// Each radio's line of messages, and those sent again once already.
#[derive(Default)]
pub(crate) struct Lines {
    lines: Mutex<HashMap<RadioId, mpsc::UnboundedSender<Waiting>>>,
    again: Mutex<HashSet<MessageId>>,
}

impl Lines {
    /// Whether a message refused as too soon is to go again: once.
    pub fn once_more(&self, message: MessageId) -> bool {
        self.again
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(message)
    }
}

impl Radios {
    /// Puts a message, kept as waiting, in its radio's line: the line is
    /// made the first time, and goes on as long as meshctl does.
    pub(crate) fn queue(&self, radio: RadioId, waiting: Waiting) {
        let mut lines = self.lines().lines.lock().unwrap_or_else(|e| e.into_inner());
        let line = lines.entry(radio).or_insert_with(|| {
            let (line, taken) = mpsc::unbounded_channel();
            tokio::spawn(follow(self.clone(), radio, taken));
            line
        });
        if let Err(mpsc::error::SendError(waiting)) = line.send(waiting) {
            // Its line ended, as meshctl stops: what waited goes nowhere.
            drop(lines);
            let radios = self.clone();
            tokio::spawn(async move {
                radios.not_sent(radio, waiting.message, "NOT_SENT").await;
            });
        }
    }

    /// A message refused as too soon, by the packet id it went with: sent
    /// again, waiting its turn once more, if it was not already. True if so,
    /// and its refusal is not to be kept.
    pub(crate) async fn again_if_too_soon(&self, radio: RadioId, packet_id: u32) -> bool {
        let Ok(Some(message)) = self.store.message_by_packet(radio, packet_id).await else {
            return false;
        };
        if !message.outgoing
            || message.status == MessageStatus::Queued
            || !self.lines().once_more(message.id)
        {
            return false;
        }
        self.send_again(radio, &message).await
    }

    async fn send_again(&self, radio: RadioId, message: &meshctl_api::Message) -> bool {
        let outgoing = OutgoingText {
            to: message.to,
            channel: message.channel,
            text: message.text.clone(),
            reply_id: message.reply_id,
            emoji: message.emoji,
            scope: None,
            sent_at: None,
        };
        match self
            .store
            .set_message_status(message.id, MessageStatus::Queued, None)
            .await
        {
            Ok(true) => {}
            _ => return false,
        }
        tracing::info!(
            radio,
            message = message.id,
            "refused as too soon: sent again"
        );
        self.tell(Change::MessageStatus {
            radio,
            id: message.id,
            status: MessageStatus::Queued,
            error: None,
            via_mqtt: false,
        });
        // As long after its refusal as after any other, which it was last.
        self.queue(
            radio,
            Waiting {
                message: message.id,
                outgoing,
                done: None,
            },
        );
        true
    }

    /// Hands a message that waited its turn to its radio, keeps how it went,
    /// and tells whoever asked.
    async fn send_waiting(&self, radio: RadioId, mut waiting: Waiting) {
        let done = waiting.done.take();
        let went = self.hand_over(radio, waiting).await;
        if let Some(done) = done {
            let _ = done.send(went);
        }
    }

    /// Hands a message to its radio, and keeps how it went: true if it went.
    /// While the radio's queue to the air has no room for it, it waits for
    /// room and goes again, as waiting meanwhile, a few times at most.
    async fn hand_over(&self, radio: RadioId, waiting: Waiting) -> bool {
        let mut tries = 0;
        loop {
            tries += 1;
            let Some(mesh) = self.mesh(radio) else {
                self.not_sent(radio, waiting.message, "NOT_CONNECTED").await;
                return false;
            };
            room(&mesh).await;
            if self.link(radio) != meshctl_api::LinkState::Ready {
                self.not_sent(radio, waiting.message, "NOT_CONNECTED").await;
                return false;
            }
            // Followed before it goes, not to miss how the radio takes it.
            let mut events = mesh.subscribe();
            let Some(packet_id) = self.hand_over_once(radio, &mesh, &waiting).await else {
                return false;
            };
            if self.protocol(radio) != Some(Protocol::Meshtastic)
                || !dropped_for_room(&mut events, packet_id).await
            {
                return true;
            }
            if tries >= QUEUE_TRIES {
                self.not_sent(radio, waiting.message, QUEUE_FULL).await;
                return false;
            }
            tracing::info!(
                radio,
                message = waiting.message,
                "the radio's queue was full: sent again once it has room"
            );
            match self
                .store
                .set_message_status(waiting.message, MessageStatus::Queued, None)
                .await
            {
                Ok(true) => self.tell(Change::MessageStatus {
                    radio,
                    id: waiting.message,
                    status: MessageStatus::Queued,
                    error: None,
                    via_mqtt: false,
                }),
                // Gone meanwhile, or no longer to be sent.
                Ok(false) => return false,
                Err(err) => tracing::warn!(radio, error = format_args!("{err:#}"), "cannot store"),
            }
        }
    }

    /// Hands a message to its radio once, and keeps it as sent: the packet
    /// id it went with, or none if it could not go, kept as failed.
    async fn hand_over_once(&self, radio: RadioId, mesh: &Mesh, waiting: &Waiting) -> Option<u32> {
        let sent = match mesh.send_text(&waiting.outgoing).await {
            Ok(sent) => sent,
            Err(error) => {
                let why = match error {
                    SendError::NotConnected => "NOT_CONNECTED",
                    SendError::BadText | SendError::Refused | SendError::Unsupported => "REFUSED",
                };
                self.not_sent(radio, waiting.message, why).await;
                return None;
            }
        };
        // What cannot be acknowledged is as sent as it will ever be.
        let status = if sent.acknowledged {
            MessageStatus::Sending
        } else {
            MessageStatus::Sent
        };
        match self
            .store
            .message_sent(
                waiting.message,
                sent.packet_id,
                status,
                sent.sent_at.map(i64::from),
            )
            .await
        {
            Ok(Some(kept)) => self.tell(Change::Message(radio, kept)),
            Ok(None) => {}
            Err(err) => tracing::warn!(radio, error = format_args!("{err:#}"), "cannot store"),
        }
        Some(sent.packet_id)
    }

    /// A message that waited its turn and could not go, and why.
    async fn not_sent(&self, radio: RadioId, message: MessageId, why: &str) {
        tracing::warn!(radio, message, why, "message not sent");
        match self
            .store
            .set_message_status(message, MessageStatus::Failed, Some(why))
            .await
        {
            Ok(true) => self.tell(Change::MessageStatus {
                radio,
                id: message,
                status: MessageStatus::Failed,
                error: Some(why.to_owned()),
                via_mqtt: false,
            }),
            Ok(false) => {}
            Err(err) => tracing::warn!(radio, error = format_args!("{err:#}"), "cannot store"),
        }
    }
}

/// Waits, while a Meshtastic radio last said its queue to the air had no
/// room, until it says it has, its link drops, or long enough.
async fn room(mesh: &Mesh) {
    // Followed before it is asked, not to miss the room it may say.
    let mut events = mesh.subscribe();
    if mesh.read(|state| state.queue_free) != Some(0) {
        return;
    }
    let _ = tokio::time::timeout(ROOM_WAIT, async {
        loop {
            match events.recv().await {
                Ok(Event::Queue(queue)) if queue.free > 0 => return,
                Ok(Event::Link(_)) | Err(RecvError::Closed) => return,
                Ok(_) | Err(RecvError::Lagged(_)) => {}
            }
        }
    })
    .await;
}

/// Whether a Meshtastic radio says it dropped a packet sent, its queue to
/// the air without room for it.
async fn dropped_for_room(
    events: &mut tokio::sync::broadcast::Receiver<Event>,
    packet_id: u32,
) -> bool {
    tokio::time::timeout(QUEUE_ANSWER, async {
        loop {
            match events.recv().await {
                Ok(Event::Queue(queue)) if queue.packet_id == packet_id => return queue.full(),
                Ok(Event::Link(_)) | Err(RecvError::Closed) => return false,
                Ok(_) | Err(RecvError::Lagged(_)) => {}
            }
        }
    })
    .await
    .unwrap_or(false)
}

/// A radio's line: each message in turn, as long after the last as its
/// radio asks, until meshctl stops.
async fn follow(radios: Radios, radio: RadioId, mut taken: mpsc::UnboundedReceiver<Waiting>) {
    let mut last: Option<Instant> = None;
    loop {
        let waiting = tokio::select! {
            waiting = taken.recv() => waiting,
            () = radios.stopped() => None,
        };
        let Some(waiting) = waiting else {
            break;
        };
        let spacing = match radios.protocol(radio) {
            Some(Protocol::Meshcore) => Duration::ZERO,
            _ => TEXT_SPACING,
        };
        if let Some(last) = last {
            tokio::time::sleep_until(last + spacing).await;
        }
        radios.send_waiting(radio, waiting).await;
        last = Some(Instant::now());
    }
    // What still waits goes nowhere.
    taken.close();
    while let Some(waiting) = taken.recv().await {
        radios.not_sent(radio, waiting.message, "NOT_SENT").await;
        if let Some(done) = waiting.done {
            let _ = done.send(false);
        }
    }
}
